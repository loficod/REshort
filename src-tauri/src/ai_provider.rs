use crate::models::{
    AiProviderConfig, AiProviderKind, ProviderTestResult, TokenUsage, TokenUsageReport,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use thiserror::Error;

pub const LOCAL_PROVIDER_ID: &str = "local";
pub const USAGE_CACHE_FILE: &str = "usage.json";
pub const GEMINI_DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com";
pub const GEMINI_DEFAULT_API_REVISION: &str = "2026-05-20";

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("Proveedor de IA no encontrado: `{0}`")]
    NotFound(String),
    #[error("Falta la API Key para el proveedor `{0}`. Agrégala en Ajustes → Proveedores de IA.")]
    MissingApiKey(String),
    #[error("URL base inválida para `{provider}`: {url}")]
    InvalidUrl { provider: String, url: String },
    #[error("Error de red/HTTP comunicando con `{provider}`: {source}")]
    Http {
        provider: String,
        #[source]
        source: reqwest::Error,
    },
    #[error("La API `{provider}` respondió HTTP {status}: {body}")]
    ApiStatus {
        provider: String,
        status: u16,
        body: String,
    },
    #[error("La API `{0}` devolvió una respuesta vacía o sin texto JSON")]
    EmptyResponse(String),
    #[error("Error validando JSON estructurado de `{provider}`: {source}")]
    InvalidJson {
        provider: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("Error de E/S guardando configuración de proveedores: {0}")]
    Io(#[from] std::io::Error),
    #[error("Error de serialización: {0}")]
    Serde(#[from] serde_json::Error),
}

/// Returns the default built-in local Vulkan provider entry.
pub fn default_local_provider() -> AiProviderConfig {
    AiProviderConfig {
        id: LOCAL_PROVIDER_ID.to_string(),
        name: "IA Local (RX 9060 XT · Vulkan)".to_string(),
        kind: AiProviderKind::LocalVulkan,
        base_url: "http://127.0.0.1:8088".to_string(),
        model: "Qwen3-14B-Q4_K_M".to_string(),
        api_key: None,
        input_cost_per_million: Some(0.0),
        output_cost_per_million: Some(0.0),
    }
}

/// Resolves `%APPDATA%\REshort\providers.json` (kept strictly outside the Git repo).
pub fn default_providers_config_path() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata).join("REshort").join("providers.json");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("reshort")
                .join("providers.json");
        }
    }
    PathBuf::from("data").join("_config").join("providers.json")
}

/// Loads all configured providers, always ensuring the built-in `local` provider is first.
pub fn load_ai_providers(path: &Path) -> Result<Vec<AiProviderConfig>, ProviderError> {
    let mut list = vec![default_local_provider()];
    if !path.exists() {
        return Ok(list);
    }
    let raw = std::fs::read_to_string(path)?;
    if raw.trim().is_empty() {
        return Ok(list);
    }
    let saved: Vec<AiProviderConfig> = serde_json::from_str(&raw)?;
    for item in saved {
        if item.id == LOCAL_PROVIDER_ID || item.kind == AiProviderKind::LocalVulkan {
            continue;
        }
        list.push(item);
    }
    Ok(list)
}

/// Saves external providers (excluding the built-in local entry) to `%APPDATA%\REshort\providers.json`.
pub fn save_ai_providers(path: &Path, providers: &[AiProviderConfig]) -> Result<(), ProviderError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let externals: Vec<&AiProviderConfig> = providers
        .iter()
        .filter(|p| p.id != LOCAL_PROVIDER_ID && p.kind != AiProviderKind::LocalVulkan)
        .collect();
    let json = serde_json::to_string_pretty(&externals)?;
    std::fs::write(path, json)?;
    Ok(())
}

/// Upserts a provider config. If `api_key` is omitted/empty while updating an existing provider,
/// the previously saved API key is preserved so editing model/cost never wipes the key.
pub fn upsert_provider(
    path: &Path,
    mut incoming: AiProviderConfig,
) -> Result<AiProviderConfig, ProviderError> {
    incoming.id = incoming.id.trim().to_string();
    incoming.name = incoming.name.trim().to_string();
    incoming.base_url = incoming.base_url.trim().trim_end_matches('/').to_string();
    incoming.model = incoming.model.trim().to_string();

    if incoming.id.is_empty() {
        incoming.id = format!("ext_{}", uuid::Uuid::new_v4().simple());
    }
    if incoming.kind == AiProviderKind::Gemini && incoming.base_url.is_empty() {
        incoming.base_url = GEMINI_DEFAULT_BASE_URL.to_string();
    }

    let mut all = load_ai_providers(path)?;
    if let Some(existing) = all.iter_mut().find(|p| p.id == incoming.id) {
        let keeps_old_key = incoming
            .api_key
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty);
        if keeps_old_key {
            incoming.api_key = existing.api_key.clone();
        }
        *existing = incoming.clone();
    } else {
        all.push(incoming.clone());
    }

    save_ai_providers(path, &all)?;
    Ok(incoming)
}

/// Deletes an external provider by ID (the built-in `local` provider cannot be deleted).
pub fn delete_provider(path: &Path, id: &str) -> Result<bool, ProviderError> {
    if id == LOCAL_PROVIDER_ID {
        return Ok(false);
    }
    let mut all = load_ai_providers(path)?;
    let before = all.len();
    all.retain(|p| p.id != id);
    let removed = all.len() < before;
    if removed {
        save_ai_providers(path, &all)?;
    }
    Ok(removed)
}

pub fn find_provider(path: &Path, id: &str) -> Result<AiProviderConfig, ProviderError> {
    let all = load_ai_providers(path)?;
    all.into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| ProviderError::NotFound(id.to_string()))
}

/// Strips markdown ```json ... ``` fences that some third-party models occasionally emit.
pub fn strip_code_fences(text: &str) -> &str {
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

/// Builds the REST request payload for the Gemini Interactions API (`POST /v1beta/interactions`).
pub fn build_gemini_interactions_payload(
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    schema: &Value,
    temperature: f32,
) -> Value {
    json!({
        "model": model,
        "system_instruction": system_prompt,
        "input": user_prompt,
        "generation_config": {
            "temperature": temperature
        },
        "response_format": {
            "type": "text",
            "mime_type": "application/json",
            "schema": schema
        }
    })
}

/// Parses text output and exact token usage from a Gemini Interactions REST API response.
pub fn parse_gemini_interactions_response(
    provider_name: &str,
    raw_body: &str,
) -> Result<(String, TokenUsage), ProviderError> {
    let val: Value = serde_json::from_str(raw_body).map_err(|source| ProviderError::InvalidJson {
        provider: provider_name.to_string(),
        source,
    })?;

    // Extract output text from `output_text`, `outputs[-1].text`, or `steps[].content[].text`.
    let text = val
        .get("output_text")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            val.get("outputs")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter()
                        .rev()
                        .find_map(|item| item.get("text").and_then(Value::as_str))
                })
                .map(str::to_string)
        })
        .or_else(|| {
            val.get("steps")
                .and_then(Value::as_array)
                .and_then(|steps| {
                    steps.iter().rev().find_map(|step| {
                        step.get("content")
                            .and_then(Value::as_array)
                            .and_then(|parts| {
                                parts
                                    .iter()
                                    .rev()
                                    .find_map(|p| p.get("text").and_then(Value::as_str))
                            })
                    })
                })
                .map(str::to_string)
        })
        .ok_or_else(|| ProviderError::EmptyResponse(provider_name.to_string()))?;

    let usage = if let Some(u) = val.get("usage") {
        let input_tokens = u.get("total_input_tokens").and_then(Value::as_u64).unwrap_or(0);
        let output_tokens = u.get("total_output_tokens").and_then(Value::as_u64).unwrap_or(0);
        let thought_tokens = u.get("total_thought_tokens").and_then(Value::as_u64).unwrap_or(0);
        let cached_tokens = u.get("total_cached_tokens").and_then(Value::as_u64).unwrap_or(0);
        let total_tokens = u
            .get("total_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(input_tokens + output_tokens + thought_tokens);
        TokenUsage {
            input_tokens,
            output_tokens,
            thought_tokens,
            cached_tokens,
            total_tokens,
        }
    } else {
        TokenUsage::default()
    };

    Ok((text, usage))
}

#[derive(Debug, Deserialize)]
struct OpenAiCompatResponse {
    #[serde(default)]
    choices: Vec<OpenAiChoice>,
    usage: Option<OpenAiUsage>,
}

#[derive(Debug, Deserialize)]
struct OpenAiChoice {
    message: OpenAiMessage,
}

#[derive(Debug, Deserialize)]
struct OpenAiMessage {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenAiUsage {
    #[serde(default)]
    prompt_tokens: u64,
    #[serde(default)]
    completion_tokens: u64,
    #[serde(default)]
    total_tokens: u64,
}

/// Parses text output and exact token usage from an OpenAI-compatible `/chat/completions` JSON response.
pub fn parse_openai_compat_response(
    provider_name: &str,
    raw_body: &str,
) -> Result<(String, TokenUsage), ProviderError> {
    let parsed: OpenAiCompatResponse =
        serde_json::from_str(raw_body).map_err(|source| ProviderError::InvalidJson {
            provider: provider_name.to_string(),
            source,
        })?;

    let content = parsed
        .choices
        .into_iter()
        .next()
        .and_then(|c| c.message.content)
        .ok_or_else(|| ProviderError::EmptyResponse(provider_name.to_string()))?;

    let usage = match parsed.usage {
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

    Ok((content, usage))
}

/// Normalizes an OpenAI-compatible base URL into `<base>/chat/completions`.
pub fn openai_chat_completions_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else if trimmed.ends_with("/v1") || trimmed.contains("/openai/v1") {
        format!("{trimmed}/chat/completions")
    } else {
        format!("{trimmed}/v1/chat/completions")
    }
}

/// Executes a structured JSON Schema request against an external provider (`Gemini` or `OpenAiCompatible`).
pub async fn call_external_json_schema<T: for<'de> Deserialize<'de>>(
    provider: &AiProviderConfig,
    system_prompt: &str,
    user_prompt: &str,
    schema_name: &str,
    schema: &Value,
    temperature: f32,
    timeout_secs: u64,
) -> Result<(T, TokenUsage), ProviderError> {
    let api_key = provider
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty());

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|source| ProviderError::Http {
            provider: provider.name.clone(),
            source,
        })?;

    let (raw_text, mut usage) = match provider.kind {
        AiProviderKind::Gemini => {
            let key = api_key.ok_or_else(|| ProviderError::MissingApiKey(provider.name.clone()))?;
            let base = if provider.base_url.trim().is_empty() {
                GEMINI_DEFAULT_BASE_URL
            } else {
                provider.base_url.trim().trim_end_matches('/')
            };
            let url = format!("{base}/v1beta/interactions");
            let payload = build_gemini_interactions_payload(
                &provider.model,
                system_prompt,
                user_prompt,
                schema,
                temperature,
            );

            let resp = client
                .post(&url)
                .header("x-goog-api-key", key)
                .header("Api-Revision", GEMINI_DEFAULT_API_REVISION)
                .json(&payload)
                .send()
                .await
                .map_err(|source| ProviderError::Http {
                    provider: provider.name.clone(),
                    source,
                })?;

            let status = resp.status();
            let body = resp.text().await.map_err(|source| ProviderError::Http {
                provider: provider.name.clone(),
                source,
            })?;
            if !status.is_success() {
                return Err(ProviderError::ApiStatus {
                    provider: provider.name.clone(),
                    status: status.as_u16(),
                    body: truncate_error_body(&body),
                });
            }
            parse_gemini_interactions_response(&provider.name, &body)?
        }
        AiProviderKind::OpenAiCompatible => {
            let base = provider.base_url.trim();
            if !base.starts_with("http://") && !base.starts_with("https://") {
                return Err(ProviderError::InvalidUrl {
                    provider: provider.name.clone(),
                    url: base.to_string(),
                });
            }
            let url = openai_chat_completions_url(base);

            let mut req_body = json!({
                "model": provider.model,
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

            let mut req = client.post(&url);
            if let Some(key) = api_key {
                req = req.bearer_auth(key);
            }
            let resp = req
                .json(&req_body)
                .send()
                .await
                .map_err(|source| ProviderError::Http {
                    provider: provider.name.clone(),
                    source,
                })?;

            let status = resp.status();
            let body = resp.text().await.map_err(|source| ProviderError::Http {
                provider: provider.name.clone(),
                source,
            })?;

            // Fallback to `json_object` if a third-party OpenAI-compatible server rejects strict `json_schema`.
            let final_body = if status.as_u16() == 400
                && (body.contains("response_format") || body.contains("json_schema"))
            {
                req_body["response_format"] = json!({ "type": "json_object" });
                let mut retry = client.post(&url);
                if let Some(key) = api_key {
                    retry = retry.bearer_auth(key);
                }
                let retry_resp = retry
                    .json(&req_body)
                    .send()
                    .await
                    .map_err(|source| ProviderError::Http {
                        provider: provider.name.clone(),
                        source,
                    })?;
                let r_status = retry_resp.status();
                let r_body = retry_resp.text().await.map_err(|source| ProviderError::Http {
                    provider: provider.name.clone(),
                    source,
                })?;
                if !r_status.is_success() {
                    return Err(ProviderError::ApiStatus {
                        provider: provider.name.clone(),
                        status: r_status.as_u16(),
                        body: truncate_error_body(&r_body),
                    });
                }
                r_body
            } else if !status.is_success() {
                return Err(ProviderError::ApiStatus {
                    provider: provider.name.clone(),
                    status: status.as_u16(),
                    body: truncate_error_body(&body),
                });
            } else {
                body
            };

            parse_openai_compat_response(&provider.name, &final_body)?
        }
        AiProviderKind::LocalVulkan => {
            return Err(ProviderError::NotFound(
                "LocalVulkan debe ejecutarse mediante LlamaServerHandle".to_string(),
            ));
        }
    };

    // Fallback estimation only when a third-party server omits usage metadata completely.
    if usage.total_tokens == 0 && usage.input_tokens == 0 && usage.output_tokens == 0 {
        usage.input_tokens = estimate_tokens_from_text(system_prompt)
            .saturating_add(estimate_tokens_from_text(user_prompt));
        usage.output_tokens = estimate_tokens_from_text(&raw_text);
        usage.total_tokens = usage.input_tokens.saturating_add(usage.output_tokens);
    }

    let cleaned = strip_code_fences(&raw_text);
    let parsed: T = serde_json::from_str(cleaned).map_err(|source| ProviderError::InvalidJson {
        provider: provider.name.clone(),
        source,
    })?;

    Ok((parsed, usage))
}

fn truncate_error_body(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.chars().count() > 400 {
        let head: String = trimmed.chars().take(400).collect();
        format!("{head}...")
    } else {
        trimmed.to_string()
    }
}

/// Rough ~4 chars/token fallback when a server omits `usage`.
pub fn estimate_tokens_from_text(text: &str) -> u64 {
    ((text.chars().count() as f64) / 4.0).ceil() as u64
}

/// Performs a lightweight structured-output connectivity ping against an external provider.
pub async fn test_external_provider(provider: &AiProviderConfig) -> ProviderTestResult {
    let start = Instant::now();
    let schema = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["ok"],
        "properties": {
            "ok": { "type": "boolean" }
        }
    });

    #[derive(Deserialize)]
    struct PingResp {
        ok: bool,
    }

    match call_external_json_schema::<PingResp>(
        provider,
        "Responde únicamente con JSON válido.",
        "Devuelve {\"ok\": true}.",
        "ping_check",
        &schema,
        0.0,
        25,
    )
    .await
    {
        Ok((resp, usage)) => ProviderTestResult {
            ok: resp.ok,
            latency_ms: start.elapsed().as_millis() as u64,
            message: format!(
                "Conexión exitosa con {} ({}) · {} tokens",
                provider.name, provider.model, usage.total_tokens
            ),
            usage: Some(usage),
        },
        Err(err) => ProviderTestResult {
            ok: false,
            latency_ms: start.elapsed().as_millis() as u64,
            message: err.to_string(),
            usage: None,
        },
    }
}

pub fn load_usage_report(cache_dir: &Path) -> Option<TokenUsageReport> {
    let path = cache_dir.join(USAGE_CACHE_FILE);
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_usage_report(cache_dir: &Path, report: &TokenUsageReport) -> Result<(), ProviderError> {
    std::fs::create_dir_all(cache_dir)?;
    let path = cache_dir.join(USAGE_CACHE_FILE);
    let json = serde_json::to_string_pretty(report)?;
    std::fs::write(path, json)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{estimate_cost_usd, mask_api_key, AiProviderPublic};

    #[test]
    fn parses_gemini_interactions_usage_and_json() {
        let sample = r#"{
            "output_text": "{\"clips\":[]}",
            "usage": {
                "total_input_tokens": 12450,
                "total_output_tokens": 380,
                "total_thought_tokens": 120,
                "total_cached_tokens": 2000,
                "total_tokens": 12950
            }
        }"#;
        let (text, usage) = parse_gemini_interactions_response("Gemini", sample).unwrap();
        assert_eq!(text, r#"{"clips":[]}"#);
        assert_eq!(usage.input_tokens, 12_450);
        assert_eq!(usage.output_tokens, 380);
        assert_eq!(usage.thought_tokens, 120);
        assert_eq!(usage.cached_tokens, 2_000);
        assert_eq!(usage.total_tokens, 12_950);
    }

    #[test]
    fn parses_openai_compatible_usage_and_urls() {
        assert_eq!(
            openai_chat_completions_url("https://openrouter.ai/api/v1"),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        assert_eq!(
            openai_chat_completions_url("https://api.groq.com/openai/v1/"),
            "https://api.groq.com/openai/v1/chat/completions"
        );
        assert_eq!(
            openai_chat_completions_url("http://localhost:11434"),
            "http://localhost:11434/v1/chat/completions"
        );

        let sample = r#"{
            "choices": [{ "message": { "content": "```json\n{\"ok\":true}\n```" } }],
            "usage": { "prompt_tokens": 500, "completion_tokens": 45, "total_tokens": 545 }
        }"#;
        let (text, usage) = parse_openai_compat_response("OpenRouter", sample).unwrap();
        assert_eq!(strip_code_fences(&text), r#"{"ok":true}"#);
        assert_eq!(usage.input_tokens, 500);
        assert_eq!(usage.output_tokens, 45);
        assert_eq!(usage.total_tokens, 545);
    }

    #[test]
    fn masks_api_keys_and_computes_cost_estimate() {
        assert_eq!(mask_api_key("AIzaSyABC123456789XYZ"), "••••9XYZ");
        assert_eq!(mask_api_key("short"), "••••");

        let provider = AiProviderConfig {
            id: "gem_1".to_string(),
            name: "Gemini".to_string(),
            kind: AiProviderKind::Gemini,
            base_url: GEMINI_DEFAULT_BASE_URL.to_string(),
            model: "gemini-3.8-flash".to_string(),
            api_key: Some("AIzaSySecretKey9999".to_string()),
            input_cost_per_million: Some(0.50),
            output_cost_per_million: Some(3.00),
        };
        let public = AiProviderPublic::from(&provider);
        assert!(public.has_api_key);
        assert_eq!(public.api_key_preview.as_deref(), Some("••••9999"));

        let usage = TokenUsage {
            input_tokens: 1_000_000,
            output_tokens: 100_000,
            thought_tokens: 0,
            cached_tokens: 200_000,
            total_tokens: 1_100_000,
        };
        // billable input: 800k * $0.50/M = $0.40; output: 100k * $3.00/M = $0.30 -> $0.70
        let cost = estimate_cost_usd(usage, &provider).unwrap();
        assert!((cost - 0.70).abs() < 0.0001);
    }
}
