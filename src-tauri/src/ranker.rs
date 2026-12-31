use crate::ai_provider::{
    call_external_json_schema, default_local_provider, save_usage_report, ProviderError,
};
use crate::models::{
    AiProviderConfig, AiProviderKind, AudioPeak, ClipCandidate, ClipSelectionResponse, EnergyLevel,
    ResolvedClip, SilenceRange, SubtitleStylePreset, TokenUsage, TokenUsageReport,
    TranscriptSegment, MAX_REEL_DURATION_MS, MIN_REEL_DURATION_MS,
};
use crate::proc_util::{configure_std_command, configure_tokio_command};
use crate::transcribe::format_segments_for_llm;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
use std::time::Duration;
use thiserror::Error;
use tokio::process::{Child, Command as TokioCommand};
use tokio::sync::watch;

pub const CLIPS_CACHE_FILE: &str = "clips.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlamaServerConfig {
    /// Path to `llama-server` (Vulkan build).
    pub server_bin: PathBuf,
    /// Path to GGUF model (e.g. `Qwen3-14B-Q4_K_M.gguf` or `Qwen2.5-14B-Instruct-Q4_K_M.gguf`).
    pub model_path: PathBuf,
    pub host: String,
    pub port: u16,
    pub ctx_size: u32,
    pub gpu_layers: i32,
    /// Optional Vulkan device selector (e.g. `"Vulkan0"` for discrete RX 9060 XT).
    pub device: Option<String>,
    /// Optional Flash Attention flag (`-fa on` / `-fa`), verified via smoke test before use.
    pub flash_attn: Option<String>,
    /// Optional KV cache K quantization (`-ctk q8_0`), verified via smoke test before use.
    pub cache_type_k: Option<String>,
    /// Optional KV cache V quantization (`-ctv q8_0`), verified via smoke test before use.
    pub cache_type_v: Option<String>,
    /// Disable long reasoning/thinking blocks during Map/Reduce JSON generation.
    pub disable_thinking: bool,
    /// Optional GBNF grammar file path if preferred alongside JSON Schema.
    pub extra_args: Vec<String>,
}

impl LlamaServerConfig {
    pub fn new(server_bin: PathBuf, model_path: PathBuf) -> Self {
        Self {
            server_bin,
            model_path,
            host: "127.0.0.1".to_string(),
            port: 8088,
            ctx_size: 16384,
            gpu_layers: 99,
            device: Some("Vulkan0".to_string()),
            flash_attn: Some("on".to_string()),
            cache_type_k: Some("q8_0".to_string()),
            cache_type_v: Some("q8_0".to_string()),
            disable_thinking: true,
            extra_args: Vec::new(),
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LlamaFlagSupport {
    pub flash_attn: bool,
    pub flash_attn_takes_value: bool,
    pub cache_type_k: bool,
    pub cache_type_v: bool,
    pub ctx_size: bool,
    pub gpu_layers: bool,
    pub device: bool,
}

#[derive(Debug, Clone)]
pub struct MapReduceConfig {
    /// Target chunk window duration in ms (10–12 minutes recommended).
    pub chunk_duration_ms: u64,
    /// Overlap between consecutive chunks in ms (~60 seconds recommended).
    pub overlap_ms: u64,
    /// Maximum clip candidates requested per Map chunk.
    pub max_clips_per_chunk: usize,
    /// Maximum final clips selected in the Reduce phase.
    pub max_final_clips: usize,
    /// Safety margin prepended to each clip start when resolving segment IDs.
    pub padding_start_ms: u64,
    /// Safety margin appended to each clip end when resolving segment IDs.
    pub padding_end_ms: u64,
    /// Minimum reel/short duration in ms (global rule: 30 s).
    pub min_reel_duration_ms: u64,
    /// Maximum reel/short duration in ms (global rule: 90 s).
    pub max_reel_duration_ms: u64,
    /// Overlap threshold `[0.0..=1.0]` above which duplicate candidates are merged.
    pub dedupe_overlap_ratio: f64,
    pub temperature: f32,
    pub startup_timeout_secs: u64,
    pub request_timeout_secs: u64,
}

impl Default for MapReduceConfig {
    fn default() -> Self {
        Self {
            chunk_duration_ms: 10 * 60 * 1000,
            overlap_ms: 60 * 1000,
            max_clips_per_chunk: 5,
            max_final_clips: 12,
            padding_start_ms: 300,
            padding_end_ms: 300,
            min_reel_duration_ms: MIN_REEL_DURATION_MS,
            max_reel_duration_ms: MAX_REEL_DURATION_MS,
            dedupe_overlap_ratio: 0.5,
            temperature: 0.2,
            startup_timeout_secs: 60,
            request_timeout_secs: 180,
        }
    }
}

#[derive(Debug, Error)]
pub enum RankerError {
    #[error("Failed to spawn `llama-server`: {0}")]
    Spawn(#[source] std::io::Error),
    #[error("Viral ranking cancelled by user")]
    Cancelled,
    #[error("`llama-server` smoke test failed (exit {code:?}): {stderr}")]
    SmokeTestFailed { code: Option<i32>, stderr: String },
    #[error("`llama-server` did not become healthy within {0} seconds")]
    StartupTimeout(u64),
    #[error("HTTP request to `llama-server` failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("`llama-server` returned non-success status {status}: {body}")]
    ServerStatus { status: u16, body: String },
    #[error("`llama-server` returned empty or malformed completion payload")]
    EmptyCompletion,
    #[error("Failed to parse strict JSON clip response: {0}")]
    InvalidJson(#[from] serde_json::Error),
    #[error("{0}")]
    Provider(#[from] ProviderError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Parses `llama-server --help` output to detect which optimization flags are supported
/// by the concrete `llama.cpp` Vulkan build installed on the user's machine.
pub fn parse_llama_help_flags(help_text: &str) -> LlamaFlagSupport {
    let has_fa = help_text.contains("--flash-attn") || help_text.contains("-fa");
    // Newer llama.cpp builds accept `-fa [on|off|auto]`, older builds use boolean `-fa`.
    let fa_takes_value = help_text.contains("--flash-attn [")
        || help_text.contains("-fa [")
        || help_text.contains("--flash-attn <")
        || help_text.contains("-fa, --flash-attn [");

    LlamaFlagSupport {
        flash_attn: has_fa,
        flash_attn_takes_value: fa_takes_value,
        cache_type_k: help_text.contains("--cache-type-k") || help_text.contains("-ctk"),
        cache_type_v: help_text.contains("--cache-type-v") || help_text.contains("-ctv"),
        ctx_size: help_text.contains("--ctx-size") || help_text.contains("-c,"),
        gpu_layers: help_text.contains("--n-gpu-layers") || help_text.contains("-ngl"),
        device: help_text.contains("--device") || help_text.contains("-dev,"),
    }
}

/// Runs a non-invasive CLI smoke test (`llama-server --help`) without invoking a shell
/// and returns both the detected flag support and a sanitized `LlamaServerConfig`.
pub fn smoke_test_llama_flags(
    config: &LlamaServerConfig,
) -> Result<(LlamaFlagSupport, LlamaServerConfig), RankerError> {
    let mut cmd = StdCommand::new(&config.server_bin);
    configure_std_command(&mut cmd);
    let output = cmd
        .arg("--help")
        .output()
        .map_err(RankerError::Spawn)?;

    // Some builds print help to stdout, others to stderr.
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    if !output.status.success() && combined.trim().is_empty() {
        return Err(RankerError::SmokeTestFailed {
            code: output.status.code(),
            stderr: combined,
        });
    }

    let support = parse_llama_help_flags(&combined);
    let sanitized = apply_flag_support(config, &support);
    Ok((support, sanitized))
}

/// Strips unsupported optional flags from `LlamaServerConfig` based on smoke-test results.
pub fn apply_flag_support(
    config: &LlamaServerConfig,
    support: &LlamaFlagSupport,
) -> LlamaServerConfig {
    let mut out = config.clone();
    if !support.flash_attn {
        out.flash_attn = None;
    } else if !support.flash_attn_takes_value && out.flash_attn.is_some() {
        // Empty string signals a bare boolean `-fa` flag.
        out.flash_attn = Some(String::new());
    }
    if !support.cache_type_k {
        out.cache_type_k = None;
    }
    if !support.cache_type_v {
        out.cache_type_v = None;
    }
    if !support.device {
        out.device = None;
    }
    out
}

/// Builds `llama-server` CLI arguments without a shell.
pub fn build_llama_server_args(config: &LlamaServerConfig) -> Vec<String> {
    let mut args = vec![
        "-m".to_string(),
        config.model_path.to_string_lossy().into_owned(),
        "--host".to_string(),
        config.host.clone(),
        "--port".to_string(),
        config.port.to_string(),
        "-c".to_string(),
        config.ctx_size.to_string(),
        "-ngl".to_string(),
        config.gpu_layers.to_string(),
    ];

    if let Some(dev) = &config.device {
        if !dev.trim().is_empty() {
            args.push("-dev".to_string());
            args.push(dev.clone());
        }
    }

    if let Some(fa) = &config.flash_attn {
        args.push("-fa".to_string());
        if !fa.is_empty() {
            args.push(fa.clone());
        }
    }

    if let Some(ctk) = &config.cache_type_k {
        args.push("-ctk".to_string());
        args.push(ctk.clone());
    }

    if let Some(ctv) = &config.cache_type_v {
        args.push("-ctv".to_string());
        args.push(ctv.clone());
    }

    args.extend(config.extra_args.iter().cloned());
    args
}

/// Managed lifecycle handle for the local `llama-server` (Vulkan) sidecar process.
///
/// Dropping this handle kills the child process so VRAM and driver queues are freed
/// before subsequent stages (e.g. FFmpeg AMF export).
pub struct LlamaServerHandle {
    child: Child,
    base_url: String,
    client: reqwest::Client,
}

impl LlamaServerHandle {
    pub async fn start(
        config: &LlamaServerConfig,
        startup_timeout_secs: u64,
        request_timeout_secs: u64,
    ) -> Result<Self, RankerError> {
        let args = build_llama_server_args(config);
        let mut cmd = TokioCommand::new(&config.server_bin);
        configure_tokio_command(&mut cmd);
        let child = cmd
            .args(&args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(RankerError::Spawn)?;

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(request_timeout_secs))
            .build()?;

        let handle = Self {
            child,
            base_url: config.base_url(),
            client,
        };

        handle.wait_until_healthy(startup_timeout_secs).await?;
        Ok(handle)
    }

    async fn wait_until_healthy(&self, timeout_secs: u64) -> Result<(), RankerError> {
        let url = format!("{}/health", self.base_url);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);

        while tokio::time::Instant::now() < deadline {
            if let Ok(resp) = self.client.get(&url).send().await {
                if resp.status().is_success() {
                    return Ok(());
                }
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }

        Err(RankerError::StartupTimeout(timeout_secs))
    }

    pub async fn request_clip_selection(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        disable_thinking: bool,
        temperature: f32,
    ) -> Result<ClipSelectionResponse, RankerError> {
        let payload = build_chat_completion_request(
            system_prompt,
            user_prompt,
            disable_thinking,
            temperature,
        );

        let url = format!("{}/v1/chat/completions", self.base_url);
        let resp = self.client.post(&url).json(&payload).send().await?;
        let status = resp.status();
        let body = resp.text().await?;

        if !status.is_success() {
            return Err(RankerError::ServerStatus {
                status: status.as_u16(),
                body,
            });
        }

        parse_chat_completion_clips(&body)
    }

    pub async fn request_json_schema<T: for<'de> Deserialize<'de>>(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        schema_name: &str,
        schema: Value,
        disable_thinking: bool,
        temperature: f32,
    ) -> Result<T, RankerError> {
        let (parsed, _usage) = self
            .request_json_schema_with_usage(
                system_prompt,
                user_prompt,
                schema_name,
                schema,
                disable_thinking,
                temperature,
            )
            .await?;
        Ok(parsed)
    }

    pub async fn request_json_schema_with_usage<T: for<'de> Deserialize<'de>>(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        schema_name: &str,
        schema: Value,
        disable_thinking: bool,
        temperature: f32,
    ) -> Result<(T, TokenUsage), RankerError> {
        let mut payload = json!({
            "model": "local",
            "temperature": temperature,
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_prompt }
            ],
            "response_format": {
                "type": "json_schema",
                "json_schema": {
                    "name": schema_name,
                    "strict": true,
                    "schema": schema
                }
            }
        });
        if disable_thinking {
            payload["chat_template_kwargs"] = json!({ "enable_thinking": false });
        }

        let url = format!("{}/v1/chat/completions", self.base_url);
        let resp = self.client.post(&url).json(&payload).send().await?;
        let status = resp.status();
        let body = resp.text().await?;

        if !status.is_success() {
            return Err(RankerError::ServerStatus {
                status: status.as_u16(),
                body,
            });
        }

        let completion: ChatCompletionResponse = serde_json::from_str(&body)?;
        let content = completion
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .ok_or(RankerError::EmptyCompletion)?;

        let usage = match completion.usage {
            Some(u) => TokenUsage {
                input_tokens: u.prompt_tokens,
                output_tokens: u.completion_tokens,
                thought_tokens: 0,
                cached_tokens: 0,
                total_tokens: if u.total_tokens > 0 {
                    u.total_tokens
                } else {
                    u.prompt_tokens.saturating_add(u.completion_tokens)
                },
            },
            None => TokenUsage::default(),
        };

        let trimmed = strip_markdown_code_fence(content.trim());
        let parsed: T = serde_json::from_str(trimmed)?;
        Ok((parsed, usage))
    }

    pub async fn stop(mut self) -> Result<(), RankerError> {
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
        Ok(())
    }
}

impl Drop for LlamaServerHandle {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

/// Strict JSON Schema matching `ClipSelectionResponse` for `llama-server` structured outputs.
pub fn clip_selection_json_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["clips"],
        "properties": {
            "clips": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": [
                        "id",
                        "title",
                        "hook",
                        "reason",
                        "viral_score",
                        "start_seg_id",
                        "end_seg_id",
                        "aspect_ratio"
                    ],
                    "properties": {
                        "id": { "type": "string", "minLength": 1 },
                        "title": { "type": "string", "minLength": 1 },
                        "hook": { "type": "string", "minLength": 1 },
                        "reason": { "type": "string", "minLength": 1 },
                        "viral_score": { "type": "integer", "minimum": 0, "maximum": 100 },
                        "start_seg_id": { "type": "integer", "minimum": 1 },
                        "end_seg_id": { "type": "integer", "minimum": 1 },
                        "aspect_ratio": { "type": "string", "enum": ["9:16", "16:9"] }
                    }
                }
            }
        }
    })
}

/// Builds an OpenAI-compatible `/v1/chat/completions` body enforcing the strict JSON Schema.
pub fn build_chat_completion_request(
    system_prompt: &str,
    user_prompt: &str,
    disable_thinking: bool,
    temperature: f32,
) -> Value {
    let mut body = json!({
        "model": "local",
        "temperature": temperature,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_prompt }
        ],
        "response_format": {
            "type": "json_schema",
            "json_schema": {
                "name": "clip_selection",
                "strict": true,
                "schema": clip_selection_json_schema()
            }
        }
    });

    if disable_thinking {
        body["chat_template_kwargs"] = json!({ "enable_thinking": false });
    }

    body
}

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
    usage: Option<ChatUsage>,
}

#[derive(Debug, Deserialize)]
struct ChatUsage {
    #[serde(default)]
    prompt_tokens: u64,
    #[serde(default)]
    completion_tokens: u64,
    #[serde(default)]
    total_tokens: u64,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

#[derive(Debug, Deserialize)]
struct ChatMessage {
    content: Option<String>,
}

/// Extracts and validates `ClipSelectionResponse` from `llama-server`'s completion JSON.
pub fn parse_chat_completion_clips(raw_http_body: &str) -> Result<ClipSelectionResponse, RankerError> {
    let completion: ChatCompletionResponse = serde_json::from_str(raw_http_body)?;
    let content = completion
        .choices
        .into_iter()
        .next()
        .and_then(|c| c.message.content)
        .ok_or(RankerError::EmptyCompletion)?;

    let trimmed = strip_markdown_code_fence(content.trim());
    let parsed: ClipSelectionResponse = serde_json::from_str(trimmed)?;
    Ok(parsed)
}

fn strip_markdown_code_fence(text: &str) -> &str {
    let s = text.trim();
    if let Some(rest) = s.strip_prefix("```json") {
        if let Some(inner) = rest.strip_suffix("```") {
            return inner.trim();
        }
    }
    if let Some(rest) = s.strip_prefix("```") {
        if let Some(inner) = rest.strip_suffix("```") {
            return inner.trim();
        }
    }
    s
}

/// Splits transcript segments into 10–12 minute chunks with ~60 s overlap to prevent
/// "Lost in the Middle" degradation on long VODs.
pub fn build_transcript_chunks(
    segments: &[TranscriptSegment],
    chunk_duration_ms: u64,
    overlap_ms: u64,
) -> Vec<Vec<TranscriptSegment>> {
    if segments.is_empty() {
        return Vec::new();
    }
    if chunk_duration_ms == 0 {
        return vec![segments.to_vec()];
    }

    let safe_overlap = overlap_ms.min(chunk_duration_ms / 2);
    let step_ms = chunk_duration_ms.saturating_sub(safe_overlap).max(1);
    let mut chunks = Vec::new();
    let mut start_idx = 0usize;

    while start_idx < segments.len() {
        let window_start_ms = segments[start_idx].start_ms;
        let window_end_ms = window_start_ms.saturating_add(chunk_duration_ms);

        let mut end_idx = start_idx;
        while end_idx < segments.len() && segments[end_idx].start_ms <= window_end_ms {
            end_idx += 1;
        }
        if end_idx == start_idx {
            end_idx += 1;
        }

        chunks.push(segments[start_idx..end_idx].to_vec());

        if end_idx >= segments.len() {
            break;
        }

        let next_threshold_ms = window_start_ms.saturating_add(step_ms);
        let mut next_start = start_idx + 1;
        while next_start < segments.len() && segments[next_start].start_ms < next_threshold_ms {
            next_start += 1;
        }
        if next_start <= start_idx {
            next_start = start_idx + 1;
        }
        start_idx = next_start;
    }

    chunks
}

/// Builds the Map-phase system prompt enforcing the viral rubric, `#ID` anchoring,
/// and the strict 30 s – 90 s reel duration rule.
pub fn build_map_system_prompt(max_clips: usize) -> String {
    format!(
        "Eres un editor profesional de clips virales (Shorts/Reels/TikTok) para streams de videojuegos.\n\
         Reglas estrictas:\n\
         1. Selecciona hasta {max_clips} clips de este bloque con arco narrativo completo (contexto -> tensión -> remate o reacción).\n\
         2. REGLA PRINCIPAL DE DURACIÓN: cada clip DEBE durar entre 30 y 90 segundos (mínimo 30 s, máximo 90 s). No elijas frases aisladas de 5–15 segundos ni tramos mayores a 90 s; agrupa varios segmentos `#ID` consecutivos.\n\
         3. Exige un gancho claro en los primeros 3 segundos.\n\
         4. Descarta saludos al chat, pausas técnicas o conversaciones sin contexto.\n\
         5. Penaliza silencios muertos largos (> 1.5 s) y prioriza segmentos con [RMS:ALTO] o reacciones auténticas.\n\
         6. NUNCA inventes segundos ni timestamps. Usa EXCLUSIVAMENTE los números de segmento `#ID` presentes en el texto para `start_seg_id` y `end_seg_id` (con `start_seg_id <= end_seg_id`).\n\
         7. Responde únicamente con JSON válido acorde al esquema estricto."
    )
}

/// Builds the Reduce-phase system prompt for global ranking, deduplication, hook polish,
/// and the 30 s – 90 s duration rule.
pub fn build_reduce_system_prompt(max_final_clips: usize) -> String {
    format!(
        "Eres el director de montaje final de clips virales.\n\
         Recibirás candidatos de varios bloques con posible solapamiento.\n\
         1. Selecciona los mejores {max_final_clips} clips globales ordenados de mayor a menor `viral_score`.\n\
         2. REGLA PRINCIPAL DE DURACIÓN: conserva únicamente clips entre 30 y 90 segundos (mínimo 30 s, máximo 90 s).\n\
         3. Elimina duplicados o rangos solapados, conservando la mejor versión.\n\
         4. Mejora `title` y `hook` para retención en los primeros 3 segundos sin cambiar ni inventar IDs fuera de los rangos válidos.\n\
         5. Mantén `start_seg_id` y `end_seg_id` exactamente como IDs de segmento existentes.\n\
         6. Responde únicamente con JSON válido acorde al esquema estricto."
    )
}

/// Builds the user prompt for a single Map chunk, including silence hints inside the chunk.
pub fn build_map_user_prompt(
    chunk_index: usize,
    total_chunks: usize,
    chunk_segments: &[TranscriptSegment],
    peaks: &[AudioPeak],
    silences: &[SilenceRange],
) -> String {
    let transcript_block = format_segments_for_llm(chunk_segments, peaks);
    let chunk_start = chunk_segments.first().map(|s| s.start_ms).unwrap_or(0);
    let chunk_end = chunk_segments.last().map(|s| s.end_ms).unwrap_or(0);

    let long_silences: Vec<String> = silences
        .iter()
        .filter(|s| s.duration_ms >= 1500 && s.end_ms >= chunk_start && s.start_ms <= chunk_end)
        .take(25)
        .map(|s| format!("{:.1}s-{:.1}s ({:.1}s)", s.start_ms as f64 / 1000.0, s.end_ms as f64 / 1000.0, s.duration_ms as f64 / 1000.0))
        .collect();

    let silence_note = if long_silences.is_empty() {
        "Sin silencios muertos >1.5s detectados en este bloque.".to_string()
    } else {
        format!("Silencios largos (>1.5s) a evitar/recortar: {}", long_silences.join(", "))
    };

    format!(
        "Bloque {}/{}.\n{}\n\nTranscripción numerada:\n{}",
        chunk_index + 1,
        total_chunks,
        silence_note,
        transcript_block
    )
}

/// Deterministically resolves LLM `#ID` anchors into clamped millisecond boundaries.
///
/// Candidates referencing non-existent IDs or inverted ranges (`start_seg_id > end_seg_id`)
/// are safely discarded instead of producing broken FFmpeg cuts.
pub fn resolve_clip_candidates(
    candidates: &[ClipCandidate],
    segments: &[TranscriptSegment],
    vod_duration_ms: u64,
    padding_start_ms: u64,
    padding_end_ms: u64,
) -> Vec<ResolvedClip> {
    let by_id: HashMap<u32, &TranscriptSegment> = segments.iter().map(|s| (s.id, s)).collect();
    let mut resolved = Vec::new();

    for cand in candidates {
        if cand.start_seg_id > cand.end_seg_id {
            continue;
        }
        let Some(start_seg) = by_id.get(&cand.start_seg_id) else {
            continue;
        };
        let Some(end_seg) = by_id.get(&cand.end_seg_id) else {
            continue;
        };

        let raw_start = start_seg.start_ms.saturating_sub(padding_start_ms);
        let raw_end = end_seg.end_ms.saturating_add(padding_end_ms);

        let clamped_start = if vod_duration_ms > 0 {
            raw_start.min(vod_duration_ms)
        } else {
            raw_start
        };
        let clamped_end = if vod_duration_ms > 0 {
            raw_end.min(vod_duration_ms)
        } else {
            raw_end
        };

        if clamped_end <= clamped_start {
            continue;
        }

        resolved.push(ResolvedClip {
            candidate: cand.clone(),
            start_ms: clamped_start,
            end_ms: clamped_end,
        });
    }

    resolved
}

/// Deduplicates overlapping resolved clips (e.g. from chunk overlap zones), keeping the
/// highest `viral_score` first, and sorts the final list descending by `viral_score`.
pub fn deduplicate_overlapping_clips(
    mut clips: Vec<ResolvedClip>,
    overlap_ratio_threshold: f64,
    max_final_clips: usize,
) -> Vec<ResolvedClip> {
    clips.sort_by(|a, b| {
        b.candidate
            .viral_score
            .cmp(&a.candidate.viral_score)
            .then_with(|| a.start_ms.cmp(&b.start_ms))
    });

    let mut kept: Vec<ResolvedClip> = Vec::new();
    for clip in clips {
        let overlaps_existing = kept.iter().any(|existing| {
            temporal_overlap_ratio(existing.start_ms, existing.end_ms, clip.start_ms, clip.end_ms)
                >= overlap_ratio_threshold
        });
        if !overlaps_existing {
            kept.push(clip);
            if kept.len() >= max_final_clips {
                break;
            }
        }
    }

    // Re-number IDs cleanly (`clip_01`, `clip_02`, ...) for export friendliness.
    for (idx, item) in kept.iter_mut().enumerate() {
        item.candidate.id = format!("clip_{:02}", idx + 1);
    }

    kept
}

fn temporal_overlap_ratio(a_start: u64, a_end: u64, b_start: u64, b_end: u64) -> f64 {
    let inter_start = a_start.max(b_start);
    let inter_end = a_end.min(b_end);
    if inter_end <= inter_start {
        return 0.0;
    }
    let intersection = (inter_end - inter_start) as f64;
    let min_len = (a_end.saturating_sub(a_start)).min(b_end.saturating_sub(b_start)) as f64;
    if min_len <= 0.0 {
        0.0
    } else {
        intersection / min_len
    }
}

fn segment_energy_score(seg: &TranscriptSegment, peaks: &[AudioPeak]) -> u32 {
    let mut score = 0u32;
    for peak in peaks {
        if peak.end_ms < seg.start_ms {
            continue;
        }
        if peak.start_ms > seg.end_ms {
            break;
        }
        score += match peak.level {
            EnergyLevel::High => 4,
            EnergyLevel::Medium => 2,
            EnergyLevel::Low => 1,
        };
    }
    score.max(1)
}

/// Deterministically enforces the global reel duration rule (`min_ms..=max_ms`, default 30s..=90s):
/// - If a clip is shorter than `min_ms`, expands using neighboring segments (favoring higher RMS
///   context before/after) and then clamps within `[0, vod_duration_ms]`.
/// - If a clip is longer than `max_ms`, trims to the highest-energy contiguous sub-window `<= max_ms`.
/// - Only discards a clip if the entire VOD itself cannot satisfy a non-empty range.
pub fn enforce_reel_duration_bounds(
    clips: Vec<ResolvedClip>,
    segments: &[TranscriptSegment],
    peaks: &[AudioPeak],
    vod_duration_ms: u64,
    padding_start_ms: u64,
    padding_end_ms: u64,
    min_ms: u64,
    max_ms: u64,
) -> Vec<ResolvedClip> {
    if segments.is_empty() || max_ms == 0 {
        return clips;
    }

    let safe_min = min_ms.min(max_ms);
    let effective_vod_end = if vod_duration_ms > 0 {
        vod_duration_ms
    } else {
        segments.last().map(|s| s.end_ms).unwrap_or(0)
    };
    let idx_by_id: HashMap<u32, usize> = segments
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id, i))
        .collect();

    let mut adjusted = Vec::with_capacity(clips.len());

    for mut clip in clips {
        let Some(&orig_start_idx) = idx_by_id.get(&clip.candidate.start_seg_id) else {
            continue;
        };
        let Some(&orig_end_idx) = idx_by_id.get(&clip.candidate.end_seg_id) else {
            continue;
        };
        let mut s_idx = orig_start_idx.min(orig_end_idx);
        let mut e_idx = orig_start_idx.max(orig_end_idx);

        // 1. Trim overly long clips (> max_ms) to highest-energy contiguous segment window.
        let current_dur = segments[e_idx]
            .end_ms
            .saturating_add(padding_end_ms)
            .min(effective_vod_end)
            .saturating_sub(segments[s_idx].start_ms.saturating_sub(padding_start_ms));

        if current_dur > max_ms && s_idx < e_idx {
            let mut best_range = (s_idx, s_idx);
            let mut best_score = 0u32;
            let mut best_dur = 0u64;

            for i in s_idx..=e_idx {
                let mut acc_score = 0u32;
                let w_start = segments[i].start_ms.saturating_sub(padding_start_ms);
                for j in i..=e_idx {
                    let w_end = segments[j]
                        .end_ms
                        .saturating_add(padding_end_ms)
                        .min(effective_vod_end);
                    let dur = w_end.saturating_sub(w_start);
                    if dur > max_ms {
                        break;
                    }
                    acc_score += segment_energy_score(&segments[j], peaks);
                    if acc_score > best_score || (acc_score == best_score && dur > best_dur) {
                        best_score = acc_score;
                        best_dur = dur;
                        best_range = (i, j);
                    }
                }
            }
            s_idx = best_range.0;
            e_idx = best_range.1;
        }

        // 2. Expand overly short clips (< safe_min) with neighboring segments.
        loop {
            let cur_start = segments[s_idx].start_ms.saturating_sub(padding_start_ms);
            let cur_end = segments[e_idx]
                .end_ms
                .saturating_add(padding_end_ms)
                .min(effective_vod_end);
            if cur_end.saturating_sub(cur_start) >= safe_min {
                break;
            }

            let can_left = s_idx > 0 && {
                let ls = segments[s_idx - 1].start_ms.saturating_sub(padding_start_ms);
                cur_end.saturating_sub(ls) <= max_ms
            };
            let can_right = e_idx + 1 < segments.len() && {
                let re = segments[e_idx + 1]
                    .end_ms
                    .saturating_add(padding_end_ms)
                    .min(effective_vod_end);
                re.saturating_sub(cur_start) <= max_ms
            };

            if !can_left && !can_right {
                break;
            }
            match (can_left, can_right) {
                (true, true) => {
                    let l_score = segment_energy_score(&segments[s_idx - 1], peaks);
                    let r_score = segment_energy_score(&segments[e_idx + 1], peaks);
                    if l_score > r_score {
                        s_idx -= 1;
                    } else {
                        e_idx += 1;
                    }
                }
                (true, false) => s_idx -= 1,
                (false, true) => e_idx += 1,
                (false, false) => unreachable!(),
            }
        }

        let mut start_ms = segments[s_idx].start_ms.saturating_sub(padding_start_ms);
        let mut end_ms = segments[e_idx]
            .end_ms
            .saturating_add(padding_end_ms)
            .min(effective_vod_end);

        // 3. Final exact millisecond clamp so every reel respects [safe_min, max_ms]
        // even when sparse speech leaves gaps around the chosen segments.
        if end_ms.saturating_sub(start_ms) > max_ms {
            end_ms = start_ms.saturating_add(max_ms).min(effective_vod_end);
        }
        if effective_vod_end >= safe_min && end_ms.saturating_sub(start_ms) < safe_min {
            let deficit = safe_min - end_ms.saturating_sub(start_ms);
            let add_back = deficit / 2;
            let new_start = start_ms.saturating_sub(add_back);
            let used_back = start_ms - new_start;
            let remaining = deficit - used_back;
            let mut new_end = end_ms.saturating_add(remaining).min(effective_vod_end);
            let still_short = safe_min.saturating_sub(new_end.saturating_sub(new_start));
            let final_start = new_start.saturating_sub(still_short);
            if new_end.saturating_sub(final_start) > max_ms {
                new_end = final_start.saturating_add(max_ms).min(effective_vod_end);
            }
            start_ms = final_start;
            end_ms = new_end;
        }

        if end_ms <= start_ms {
            continue;
        }

        clip.candidate.start_seg_id = segments[s_idx].id;
        clip.candidate.end_seg_id = segments[e_idx].id;
        clip.start_ms = start_ms;
        clip.end_ms = end_ms;
        adjusted.push(clip);
    }

    adjusted
}

#[derive(Debug, Clone)]
pub struct RankerProgressEvent {
    pub percent: f32,
    pub message: String,
}

/// Runs the Map-Reduce viral selection pipeline using either the local `llama-server` (Vulkan)
/// OR any configured external API (`Gemini` / `OpenAiCompatible`), enforces the global 30–90 s
/// duration rule, tracks exact token consumption, and persists `clips.json` + `usage.json`.
pub async fn rank_clips_with_provider_streaming<F>(
    provider: &AiProviderConfig,
    server_config: &LlamaServerConfig,
    mr_config: &MapReduceConfig,
    vod_hash: &str,
    segments: &[TranscriptSegment],
    peaks: &[AudioPeak],
    silences: &[SilenceRange],
    vod_duration_ms: u64,
    cache_dir: &Path,
    force_rerun: bool,
    cancel_rx: Option<watch::Receiver<bool>>,
    mut on_progress: F,
) -> Result<(Vec<ResolvedClip>, TokenUsageReport), RankerError>
where
    F: FnMut(RankerProgressEvent),
{
    let cache_path = cache_dir.join(CLIPS_CACHE_FILE);
    let mut usage_report = TokenUsageReport::new(vod_hash.to_string(), provider);

    if !force_rerun && cache_path.exists() {
        let cached_clips = load_clips_cache(&cache_path)?;
        let saved_usage = crate::ai_provider::load_usage_report(cache_dir).unwrap_or(usage_report);
        on_progress(RankerProgressEvent {
            percent: 100.0,
            message: "Clips virales cargados desde caché local (clips.json).".to_string(),
        });
        return Ok((cached_clips, saved_usage));
    }

    if segments.is_empty() {
        return Ok((Vec::new(), usage_report));
    }

    let chunks = build_transcript_chunks(segments, mr_config.chunk_duration_ms, mr_config.overlap_ms);
    let total_chunks = chunks.len().max(1);
    let map_sys = build_map_system_prompt(mr_config.max_clips_per_chunk);
    let schema = clip_selection_json_schema();
    let mut map_candidates: Vec<ClipCandidate> = Vec::new();

    if provider.kind == AiProviderKind::LocalVulkan {
        on_progress(RankerProgressEvent {
            percent: 5.0,
            message: "Verificando flags de llama-server (smoke test Vulkan)...".to_string(),
        });
        let (_support, sanitized_config) = smoke_test_llama_flags(server_config)?;

        if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
            return Err(RankerError::Cancelled);
        }

        on_progress(RankerProgressEvent {
            percent: 12.0,
            message: "Cargando modelo LLM en llama-server (Vulkan0 · RX 9060 XT)...".to_string(),
        });
        let handle = LlamaServerHandle::start(
            &sanitized_config,
            mr_config.startup_timeout_secs,
            mr_config.request_timeout_secs,
        )
        .await?;

        for (idx, chunk) in chunks.iter().enumerate() {
            if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
                let _ = handle.stop().await;
                return Err(RankerError::Cancelled);
            }
            let pct = 15.0 + ((idx as f32) / (total_chunks as f32)) * 68.0;
            on_progress(RankerProgressEvent {
                percent: pct,
                message: format!(
                    "Map-Reduce [Local]: bloque {}/{} ({} candidatos · {} tokens)...",
                    idx + 1,
                    total_chunks,
                    map_candidates.len(),
                    usage_report.total.total_tokens
                ),
            });

            let user_prompt = build_map_user_prompt(idx, total_chunks, chunk, peaks, silences);
            let (resp, step_usage) = handle
                .request_json_schema_with_usage::<ClipSelectionResponse>(
                    &map_sys,
                    &user_prompt,
                    "clip_selection",
                    schema.clone(),
                    sanitized_config.disable_thinking,
                    mr_config.temperature,
                )
                .await?;
            usage_report.record_stage("map", step_usage, provider, false);
            map_candidates.extend(resp.clips);
        }

        let final_candidates = if chunks.len() > 1 && map_candidates.len() > 1 {
            if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
                let _ = handle.stop().await;
                return Err(RankerError::Cancelled);
            }
            on_progress(RankerProgressEvent {
                percent: 88.0,
                message: format!(
                    "Fase Reduce [Local]: ranking global de {} candidatos...",
                    map_candidates.len()
                ),
            });
            let reduce_sys = build_reduce_system_prompt(mr_config.max_final_clips);
            let reduce_user = format!(
                "Candidatos recolectados en fase Map:\n{}",
                serde_json::to_string_pretty(&ClipSelectionResponse {
                    clips: map_candidates.clone(),
                })?
            );
            match handle
                .request_json_schema_with_usage::<ClipSelectionResponse>(
                    &reduce_sys,
                    &reduce_user,
                    "clip_selection",
                    schema.clone(),
                    sanitized_config.disable_thinking,
                    mr_config.temperature,
                )
                .await
            {
                Ok((reduced, r_usage)) => {
                    usage_report.record_stage("reduce", r_usage, provider, false);
                    if !reduced.clips.is_empty() {
                        reduced.clips
                    } else {
                        map_candidates
                    }
                }
                Err(_) => map_candidates,
            }
        } else {
            map_candidates
        };

        on_progress(RankerProgressEvent {
            percent: 96.0,
            message: "Liberando llama-server (VRAM) y ajustando duración 30–90 s...".to_string(),
        });
        handle.stop().await?;

        let resolved = resolve_clip_candidates(
            &final_candidates,
            segments,
            vod_duration_ms,
            mr_config.padding_start_ms,
            mr_config.padding_end_ms,
        );
        let bounded = enforce_reel_duration_bounds(
            resolved,
            segments,
            peaks,
            vod_duration_ms,
            mr_config.padding_start_ms,
            mr_config.padding_end_ms,
            mr_config.min_reel_duration_ms,
            mr_config.max_reel_duration_ms,
        );
        let deduped = deduplicate_overlapping_clips(
            bounded,
            mr_config.dedupe_overlap_ratio,
            mr_config.max_final_clips,
        );

        save_clips_cache(&cache_path, &deduped)?;
        save_usage_report(cache_dir, &usage_report)?;
        on_progress(RankerProgressEvent {
            percent: 100.0,
            message: format!(
                "Selección finalizada: {} clips (30–90 s) · {} tokens totales.",
                deduped.len(),
                usage_report.total.total_tokens
            ),
        });
        return Ok((deduped, usage_report));
    }

    // External API path (Gemini Interactions API / OpenAI-compatible)
    for (idx, chunk) in chunks.iter().enumerate() {
        if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
            return Err(RankerError::Cancelled);
        }
        let pct = 12.0 + ((idx as f32) / (total_chunks as f32)) * 70.0;
        on_progress(RankerProgressEvent {
            percent: pct,
            message: format!(
                "Map-Reduce [{}]: bloque {}/{} ({} candidatos · {} tokens)...",
                provider.name,
                idx + 1,
                total_chunks,
                map_candidates.len(),
                usage_report.total.total_tokens
            ),
        });

        let user_prompt = build_map_user_prompt(idx, total_chunks, chunk, peaks, silences);
        let (resp, step_usage) = call_external_json_schema::<ClipSelectionResponse>(
            provider,
            &map_sys,
            &user_prompt,
            "clip_selection",
            &schema,
            mr_config.temperature,
            mr_config.request_timeout_secs,
        )
        .await?;
        usage_report.record_stage("map", step_usage, provider, false);
        map_candidates.extend(resp.clips);
    }

    let final_candidates = if chunks.len() > 1 && map_candidates.len() > 1 {
        if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
            return Err(RankerError::Cancelled);
        }
        on_progress(RankerProgressEvent {
            percent: 88.0,
            message: format!(
                "Fase Reduce [{}]: ranking global de {} candidatos...",
                provider.name,
                map_candidates.len()
            ),
        });
        let reduce_sys = build_reduce_system_prompt(mr_config.max_final_clips);
        let reduce_user = format!(
            "Candidatos recolectados en fase Map:\n{}",
            serde_json::to_string_pretty(&ClipSelectionResponse {
                clips: map_candidates.clone(),
            })?
        );
        match call_external_json_schema::<ClipSelectionResponse>(
            provider,
            &reduce_sys,
            &reduce_user,
            "clip_selection",
            &schema,
            mr_config.temperature,
            mr_config.request_timeout_secs,
        )
        .await
        {
            Ok((reduced, r_usage)) => {
                usage_report.record_stage("reduce", r_usage, provider, false);
                if !reduced.clips.is_empty() {
                    reduced.clips
                } else {
                    map_candidates
                }
            }
            Err(_) => map_candidates,
        }
    } else {
        map_candidates
    };

    let resolved = resolve_clip_candidates(
        &final_candidates,
        segments,
        vod_duration_ms,
        mr_config.padding_start_ms,
        mr_config.padding_end_ms,
    );
    let bounded = enforce_reel_duration_bounds(
        resolved,
        segments,
        peaks,
        vod_duration_ms,
        mr_config.padding_start_ms,
        mr_config.padding_end_ms,
        mr_config.min_reel_duration_ms,
        mr_config.max_reel_duration_ms,
    );
    let deduped = deduplicate_overlapping_clips(
        bounded,
        mr_config.dedupe_overlap_ratio,
        mr_config.max_final_clips,
    );

    save_clips_cache(&cache_path, &deduped)?;
    save_usage_report(cache_dir, &usage_report)?;
    on_progress(RankerProgressEvent {
        percent: 100.0,
        message: format!(
            "Selección finalizada [{}]: {} clips (30–90 s) · {} tokens totales.",
            provider.name,
            deduped.len(),
            usage_report.total.total_tokens
        ),
    });
    Ok((deduped, usage_report))
}

/// Backwards-compatible wrapper using the default local Vulkan provider.
pub async fn rank_clips_with_cache_streaming<F>(
    server_config: &LlamaServerConfig,
    mr_config: &MapReduceConfig,
    segments: &[TranscriptSegment],
    peaks: &[AudioPeak],
    silences: &[SilenceRange],
    vod_duration_ms: u64,
    cache_dir: &Path,
    force_rerun: bool,
    cancel_rx: Option<watch::Receiver<bool>>,
    on_progress: F,
) -> Result<Vec<ResolvedClip>, RankerError>
where
    F: FnMut(RankerProgressEvent),
{
    let local = default_local_provider();
    let (clips, _usage) = rank_clips_with_provider_streaming(
        &local,
        server_config,
        mr_config,
        "",
        segments,
        peaks,
        silences,
        vod_duration_ms,
        cache_dir,
        force_rerun,
        cancel_rx,
        on_progress,
    )
    .await?;
    Ok(clips)
}

/// Convenience wrapper without streaming callback.
pub async fn rank_clips_with_cache(
    server_config: &LlamaServerConfig,
    mr_config: &MapReduceConfig,
    segments: &[TranscriptSegment],
    peaks: &[AudioPeak],
    silences: &[SilenceRange],
    vod_duration_ms: u64,
    cache_dir: &Path,
    force_rerun: bool,
) -> Result<Vec<ResolvedClip>, RankerError> {
    rank_clips_with_cache_streaming(
        server_config,
        mr_config,
        segments,
        peaks,
        silences,
        vod_duration_ms,
        cache_dir,
        force_rerun,
        None,
        |_| {},
    )
    .await
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubtitleSegmentPatch {
    pub id: u32,
    pub text: String,
}

/// Structured AI subtitle polish output returned by local `llama-server`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubtitleEnhancementResponse {
    pub corrected_segments: Vec<SubtitleSegmentPatch>,
    pub emphasis_words: Vec<String>,
    pub recommended_preset: SubtitleStylePreset,
    pub style_reason: String,
}

/// Strict JSON Schema for AI subtitle correction, emphasis detection, and preset recommendation.
pub fn subtitle_enhancement_json_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["corrected_segments", "emphasis_words", "recommended_preset", "style_reason"],
        "properties": {
            "corrected_segments": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["id", "text"],
                    "properties": {
                        "id": { "type": "integer", "minimum": 1 },
                        "text": { "type": "string", "minLength": 1 }
                    }
                }
            },
            "emphasis_words": {
                "type": "array",
                "items": { "type": "string", "minLength": 1 }
            },
            "recommended_preset": {
                "type": "string",
                "enum": ["hormozi_pop", "apple_glass", "neon_gamer", "fire_hype", "minimal_pro"]
            },
            "style_reason": { "type": "string", "minLength": 1 }
        }
    })
}

/// Uses either the local `llama-server` (Vulkan0) or any configured external API
/// to polish Spanish/gamer transcription typos, add punchy punctuation, pick emphasis words,
/// and return exact `TokenUsage`.
pub async fn enhance_subtitles_with_provider(
    provider: &AiProviderConfig,
    server_config: &LlamaServerConfig,
    clip_segments: &[TranscriptSegment],
) -> Result<(SubtitleEnhancementResponse, TokenUsage), RankerError> {
    if clip_segments.is_empty() {
        return Ok((
            SubtitleEnhancementResponse {
                corrected_segments: Vec::new(),
                emphasis_words: Vec::new(),
                recommended_preset: SubtitleStylePreset::HormoziPop,
                style_reason: "Sin texto en el rango seleccionado.".to_string(),
            },
            TokenUsage::default(),
        ));
    }

    let sys = "Eres un director creativo de subtítulos virales para Shorts/Reels/TikTok.\n\
               1. Corrige errores obvios de transcripción o jerga gamer sin cambiar el sentido ni inventar frases nuevas.\n\
               2. Añade signos de exclamación/interrogación en español (¡!, ¿?) donde aporten fuerza visual.\n\
               3. Selecciona entre 4 y 12 palabras clave emocionales o de remate en `emphasis_words` para resaltarlas con color y animación pop.\n\
               4. Recomienda el mejor preset visual (`hormozi_pop`, `apple_glass`, `neon_gamer`, `fire_hype`, `minimal_pro`) según el tono del clip.\n\
               5. Responde únicamente con JSON válido acorde al esquema estricto.";

    let mut lines = String::new();
    for seg in clip_segments {
        lines.push_str(&format!("#{} {}\n", seg.id, seg.text));
    }
    let user = format!("Segmentos del clip a pulir:\n{lines}");
    let schema = subtitle_enhancement_json_schema();

    if provider.kind == AiProviderKind::LocalVulkan {
        let (_support, sanitized) = smoke_test_llama_flags(server_config)?;
        let handle = LlamaServerHandle::start(&sanitized, 60, 120).await?;
        let res = handle
            .request_json_schema_with_usage::<SubtitleEnhancementResponse>(
                sys,
                &user,
                "subtitle_enhancement",
                schema,
                sanitized.disable_thinking,
                0.2,
            )
            .await;
        let _ = handle.stop().await;
        return res;
    }

    call_external_json_schema::<SubtitleEnhancementResponse>(
        provider,
        sys,
        &user,
        "subtitle_enhancement",
        &schema,
        0.2,
        120,
    )
    .await
    .map_err(RankerError::Provider)
}

/// Uses local `llama-server` (Vulkan0) to polish clip captions.
pub async fn enhance_subtitles_with_ai(
    server_config: &LlamaServerConfig,
    clip_segments: &[TranscriptSegment],
) -> Result<SubtitleEnhancementResponse, RankerError> {
    let local = default_local_provider();
    let (resp, _usage) = enhance_subtitles_with_provider(&local, server_config, clip_segments).await?;
    Ok(resp)
}

/// Strict JSON Schema for planning a 10–20 minute edited YouTube video from numbered segments.
pub fn long_video_plan_json_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["video_title", "video_description", "chapters"],
        "properties": {
            "video_title": { "type": "string", "minLength": 1 },
            "video_description": { "type": "string", "minLength": 1 },
            "chapters": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["id", "title", "summary", "role", "start_seg_id", "end_seg_id"],
                    "properties": {
                        "id": { "type": "string", "minLength": 1 },
                        "title": { "type": "string", "minLength": 1 },
                        "summary": { "type": "string", "minLength": 1 },
                        "role": { "type": "string", "enum": ["intro_hook", "main_act", "highlight", "outro"] },
                        "start_seg_id": { "type": "integer", "minimum": 1 },
                        "end_seg_id": { "type": "integer", "minimum": 1 }
                    }
                }
            }
        }
    })
}

/// Plans a cohesive 10–20 minute YouTube rough cut using either local `llama-server`
/// or an external API (`Gemini` / `OpenAiCompatible`), anchored strictly to `#ID` segments,
/// returning resolved chapters compiled with silence jump-cuts plus exact `TokenUsage`.
pub async fn plan_long_video_with_provider(
    provider: &AiProviderConfig,
    server_config: &LlamaServerConfig,
    vod_path: &Path,
    segments: &[TranscriptSegment],
    peaks: &[AudioPeak],
    silences: &[SilenceRange],
    vod_duration_ms: u64,
    settings: &crate::timeline::LongVideoSettings,
) -> Result<(crate::timeline::LongVideoPlan, TokenUsage), RankerError> {
    if segments.is_empty() {
        let empty = crate::timeline::compile_long_video_timeline(
            vod_path,
            "Vídeo Largo".to_string(),
            "Sin segmentos transcritos.".to_string(),
            Vec::new(),
            silences,
            settings,
        );
        return Ok((empty, TokenUsage::default()));
    }

    // Build a compact outline if the VOD transcript is very long so it fits comfortably in context.
    let compact_lines = build_compact_long_transcript(segments, peaks, 180);
    let min_min = (settings.min_duration_ms / 60_000).max(1);
    let max_min = (settings.max_duration_ms / 60_000).max(min_min);

    let sys = format!(
        "Eres un editor profesional de YouTube especializado en transformar streams largos en vídeos editados de {min_min} a {max_min} minutos.\n\
         Reglas estrictas:\n\
         1. Construye un arco narrativo claro: 1 `intro_hook` breve al inicio, varios capítulos `main_act`/`highlight` con los mejores momentos en orden cronológico y 1 `outro` de cierre.\n\
         2. La suma total de los capítulos DEBE apuntar a entre {min_min} y {max_min} minutos.\n\
         3. Descarta tiempos muertos, menús, pausas técnicas y saludos irrelevantes.\n\
         4. NUNCA inventes segundos ni timestamps. Usa EXCLUSIVAMENTE números `#ID` presentes en el texto para `start_seg_id` y `end_seg_id` (con `start_seg_id <= end_seg_id`).\n\
         5. Responde únicamente con JSON válido acorde al esquema estricto."
    );
    let user = format!(
        "Duración total del VOD: {:.1} minutos.\nObjetivo del vídeo editado: {min_min}–{max_min} min.\n\nTranscripción numerada:\n{compact_lines}",
        vod_duration_ms as f64 / 60_000.0
    );

    let schema = long_video_plan_json_schema();
    let (resp, usage) = if provider.kind == AiProviderKind::LocalVulkan {
        let (_support, sanitized) = smoke_test_llama_flags(server_config)?;
        let handle = LlamaServerHandle::start(&sanitized, 60, 180).await?;
        let res = handle
            .request_json_schema_with_usage::<crate::timeline::LongVideoPlanResponse>(
                &sys,
                &user,
                "long_video_plan",
                schema,
                sanitized.disable_thinking,
                0.25,
            )
            .await;
        let _ = handle.stop().await;
        res?
    } else {
        call_external_json_schema::<crate::timeline::LongVideoPlanResponse>(
            provider,
            &sys,
            &user,
            "long_video_plan",
            &schema,
            0.25,
            180,
        )
        .await
        .map_err(RankerError::Provider)?
    };

    let resolved_chapters = crate::timeline::resolve_long_chapters(
        &resp.chapters,
        segments,
        vod_duration_ms,
        300,
        300,
    );
    let compiled = crate::timeline::compile_long_video_timeline(
        vod_path,
        resp.video_title,
        resp.video_description,
        resolved_chapters,
        silences,
        settings,
    );
    Ok((compiled, usage))
}

/// Samples segments evenly when a multi-hour VOD exceeds `max_lines`, prioritizing
/// high-energy segments so the long-video planner keeps full coverage in one prompt.
fn build_compact_long_transcript(
    segments: &[TranscriptSegment],
    peaks: &[AudioPeak],
    max_lines: usize,
) -> String {
    if segments.len() <= max_lines {
        return format_segments_for_llm(segments, peaks);
    }
    let step = segments.len() as f64 / max_lines as f64;
    let mut picked = Vec::with_capacity(max_lines);
    for i in 0..max_lines {
        let idx = ((i as f64) * step).floor() as usize;
        picked.push(segments[idx.min(segments.len() - 1)].clone());
    }
    // Always include the final segment so the outro anchor exists.
    if let Some(last) = segments.last() {
        if picked.last().map(|s| s.id) != Some(last.id) {
            picked.push(last.clone());
        }
    }
    format_segments_for_llm(&picked, peaks)
}

pub fn load_clips_cache(cache_path: &Path) -> Result<Vec<ResolvedClip>, RankerError> {
    let raw = std::fs::read_to_string(cache_path)?;
    let clips: Vec<ResolvedClip> = serde_json::from_str(&raw)?;
    Ok(clips)
}

pub fn save_clips_cache(cache_path: &Path, clips: &[ResolvedClip]) -> Result<(), RankerError> {
    if let Some(parent) = cache_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_string_pretty(clips)?;
    std::fs::write(cache_path, json)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AspectRatio;
    use tempfile::tempdir;

    fn sample_segments(count: u32, step_ms: u64) -> Vec<TranscriptSegment> {
        (1..=count)
            .map(|id| TranscriptSegment {
                id,
                start_ms: (id as u64 - 1) * step_ms,
                end_ms: (id as u64) * step_ms,
                text: format!("Linea de dialogo #{id}"),
                words: Vec::new(),
            })
            .collect()
    }

    #[test]
    fn smoke_test_parser_detects_new_and_legacy_llama_flags() {
        let modern_help = r#"
          -c, --ctx-size N
          -ngl, --n-gpu-layers N
          -fa, --flash-attn [on|off|auto]
          -ctk, --cache-type-k TYPE
          -ctv, --cache-type-v TYPE
        "#;
        let support = parse_llama_help_flags(modern_help);
        assert!(support.flash_attn);
        assert!(support.flash_attn_takes_value);
        assert!(support.cache_type_k);
        assert!(support.cache_type_v);

        let cfg = LlamaServerConfig::new(
            PathBuf::from("llama-server.exe"),
            PathBuf::from("qwen3-14b.gguf"),
        );
        let args = build_llama_server_args(&apply_flag_support(&cfg, &support));
        assert!(args.windows(2).any(|w| w == ["-fa", "on"]));
        assert!(args.windows(2).any(|w| w == ["-ctk", "q8_0"]));
        assert!(args.windows(2).any(|w| w == ["-ctv", "q8_0"]));

        // Legacy build without `-ctv` and boolean-only `-fa`
        let legacy_help = "-c, --ctx-size N\n-ngl, --n-gpu-layers N\n-fa, --flash-attn\n";
        let legacy_support = parse_llama_help_flags(legacy_help);
        assert!(legacy_support.flash_attn);
        assert!(!legacy_support.flash_attn_takes_value);
        assert!(!legacy_support.cache_type_k);
        assert!(!legacy_support.cache_type_v);

        let legacy_args = build_llama_server_args(&apply_flag_support(&cfg, &legacy_support));
        assert!(legacy_args.contains(&"-fa".to_string()));
        assert!(!legacy_args.contains(&"on".to_string()));
        assert!(!legacy_args.contains(&"-ctk".to_string()));
        assert!(!legacy_args.contains(&"-ctv".to_string()));
    }

    #[test]
    fn chunks_long_transcript_with_overlap() {
        // 30 segments of 60 seconds each = 30 minutes total
        let segs = sample_segments(30, 60_000);
        // 10 min chunks, 1 min overlap -> step 9 min
        let chunks = build_transcript_chunks(&segs, 10 * 60_000, 60_000);
        assert!(chunks.len() >= 3);
        // Verify overlap between chunk 0 and chunk 1
        let c0_last_id = chunks[0].last().unwrap().id;
        let c1_first_id = chunks[1].first().unwrap().id;
        assert!(c1_first_id <= c0_last_id);
        // Verify coverage of the final segment
        assert_eq!(chunks.last().unwrap().last().unwrap().id, 30);
    }

    #[test]
    fn resolves_segment_ids_clamps_bounds_and_deduplicates_overlaps() {
        let segs = sample_segments(20, 5_000); // total 100_000 ms
        let candidates = vec![
            // Valid high-score clip (segments 2..=6 -> 5000..=30000 ms)
            ClipCandidate {
                id: "raw_1".to_string(),
                title: "Clutch imposible".to_string(),
                hook: "No te vas a creer esto".to_string(),
                reason: "Arco completo".to_string(),
                viral_score: 94,
                start_seg_id: 2,
                end_seg_id: 6,
                aspect_ratio: AspectRatio::Vertical9x16,
            },
            // Overlapping lower-score duplicate (segments 3..=6)
            ClipCandidate {
                id: "raw_2".to_string(),
                title: "Duplicado solapado".to_string(),
                hook: "Mira esto".to_string(),
                reason: "Solapado del bloque siguiente".to_string(),
                viral_score: 78,
                start_seg_id: 3,
                end_seg_id: 6,
                aspect_ratio: AspectRatio::Vertical9x16,
            },
            // Valid clip at end of VOD to test clamping (segments 19..=20 -> 90000..=100000 ms)
            ClipCandidate {
                id: "raw_3".to_string(),
                title: "Final épico".to_string(),
                hook: "Al último segundo".to_string(),
                reason: "Remate".to_string(),
                viral_score: 88,
                start_seg_id: 19,
                end_seg_id: 20,
                aspect_ratio: AspectRatio::Vertical9x16,
            },
            // Invalid inverted IDs -> must be discarded
            ClipCandidate {
                id: "bad_1".to_string(),
                title: "Invertido".to_string(),
                hook: "x".to_string(),
                reason: "x".to_string(),
                viral_score: 99,
                start_seg_id: 10,
                end_seg_id: 8,
                aspect_ratio: AspectRatio::Horizontal16x9,
            },
            // Invalid missing ID -> must be discarded
            ClipCandidate {
                id: "bad_2".to_string(),
                title: "No existe".to_string(),
                hook: "x".to_string(),
                reason: "x".to_string(),
                viral_score: 99,
                start_seg_id: 1,
                end_seg_id: 999,
                aspect_ratio: AspectRatio::Horizontal16x9,
            },
        ];

        let resolved = resolve_clip_candidates(&candidates, &segs, 100_000, 300, 300);
        assert_eq!(resolved.len(), 3);
        // Check padding and clamping
        assert_eq!(resolved[0].start_ms, 4_700);
        assert_eq!(resolved[0].end_ms, 30_300);
        assert_eq!(resolved[2].start_ms, 89_700);
        assert_eq!(resolved[2].end_ms, 100_000); // clamped to VOD duration

        let deduped = deduplicate_overlapping_clips(resolved, 0.5, 10);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].candidate.id, "clip_01");
        assert_eq!(deduped[0].candidate.viral_score, 94);
        assert_eq!(deduped[1].candidate.id, "clip_02");
        assert_eq!(deduped[1].candidate.viral_score, 88);
    }

    #[test]
    fn enforces_30_to_90_second_reel_bounds() {
        // 30 segments of 6s each = 180s total VOD
        let segs = sample_segments(30, 6_000);
        let peaks = vec![AudioPeak {
            start_ms: 90_000,
            end_ms: 110_000,
            rms_db: -8.0,
            peak_db: -1.0,
            level: EnergyLevel::High,
        }];

        let short_and_long = vec![
            // Too short: 1 segment (6s) -> must expand to >= 30s
            ResolvedClip {
                candidate: ClipCandidate {
                    id: "short".to_string(),
                    title: "Corto".to_string(),
                    hook: "Mira".to_string(),
                    reason: "Reacción".to_string(),
                    viral_score: 90,
                    start_seg_id: 5,
                    end_seg_id: 5,
                    aspect_ratio: AspectRatio::Vertical9x16,
                },
                start_ms: 24_000,
                end_ms: 30_000,
            },
            // Too long: 25 segments (150s) -> must trim to <= 90s keeping high RMS window
            ResolvedClip {
                candidate: ClipCandidate {
                    id: "long".to_string(),
                    title: "Largo".to_string(),
                    hook: "Historia".to_string(),
                    reason: "Arco".to_string(),
                    viral_score: 88,
                    start_seg_id: 3,
                    end_seg_id: 27,
                    aspect_ratio: AspectRatio::Vertical9x16,
                },
                start_ms: 12_000,
                end_ms: 162_000,
            },
        ];

        let bounded = enforce_reel_duration_bounds(
            short_and_long,
            &segs,
            &peaks,
            180_000,
            300,
            300,
            MIN_REEL_DURATION_MS,
            MAX_REEL_DURATION_MS,
        );
        assert_eq!(bounded.len(), 2);

        let short_dur = bounded[0].end_ms - bounded[0].start_ms;
        assert!(
            short_dur >= MIN_REEL_DURATION_MS && short_dur <= MAX_REEL_DURATION_MS,
            "expected short clip expanded into 30-90s, got {short_dur}ms"
        );

        let long_dur = bounded[1].end_ms - bounded[1].start_ms;
        assert!(
            long_dur >= MIN_REEL_DURATION_MS && long_dur <= MAX_REEL_DURATION_MS,
            "expected long clip trimmed into 30-90s, got {long_dur}ms"
        );
        // Should retain the high-RMS peak window (90s..110s)
        assert!(bounded[1].start_ms <= 95_000 && bounded[1].end_ms >= 105_000);
    }

    #[test]
    fn parses_strict_chat_completion_and_roundtrips_cache() {
        let http_response = r#"{
            "choices": [
                {
                    "message": {
                        "content": "{\"clips\":[{\"id\":\"clip_01\",\"title\":\"Ronda 30\",\"hook\":\"¡Cuidado atrás!\",\"reason\":\"Contexto -> tensión -> remate\",\"viral_score\":92,\"start_seg_id\":142,\"end_seg_id\":158,\"aspect_ratio\":\"9:16\"}]}"
                    }
                }
            ]
        }"#;

        let parsed = parse_chat_completion_clips(http_response).unwrap();
        assert_eq!(parsed.clips.len(), 1);
        assert_eq!(parsed.clips[0].start_seg_id, 142);
        assert_eq!(parsed.clips[0].end_seg_id, 158);
        assert_eq!(parsed.clips[0].aspect_ratio, AspectRatio::Vertical9x16);

        let req = build_chat_completion_request("sys", "user", true, 0.2);
        assert_eq!(req["chat_template_kwargs"]["enable_thinking"], json!(false));
        assert_eq!(req["response_format"]["type"], json!("json_schema"));

        let dir = tempdir().unwrap();
        let cache_path = dir.path().join(CLIPS_CACHE_FILE);
        let resolved = vec![ResolvedClip {
            candidate: parsed.clips[0].clone(),
            start_ms: 120_000,
            end_ms: 155_000,
        }];
        save_clips_cache(&cache_path, &resolved).unwrap();
        let loaded = load_clips_cache(&cache_path).unwrap();
        assert_eq!(loaded, resolved);
    }
}
