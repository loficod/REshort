# REshort (ClipForge-RS)

Aplicación de escritorio nativa **100% local** en **Rust + Tauri v2 + React + TypeScript + Tailwind** para detectar, seleccionar y exportar clips virales (`9:16` y `16:9`) a partir de grabaciones largas de streams (VODs de OBS en MKV/MP4), optimizada para Windows con GPU **AMD Radeon RX 9060 XT (Vulkan + AMD AMF)** y **cero Python**.

## Arquitectura implementada

- **Ingesta y Señales (`hash.rs`, `ingest.rs`, `signals.rs`):** huella rápida parcial `BLAKE3` en `./data/<hash>/`, detección multipista de OBS con `ffprobe`, extracción WAV 16 kHz mono, picos RMS y silencios en Rust puro, y parser opcional de chat/marcadores JSON.
- **Transcripción Local (`transcribe.rs`):** Silero VAD opcional + `whisper-cli` (Vulkan) con *word timestamps*, segmentos numerados `#ID` y caché persistente.
- **Selector Viral Map-Reduce (`ranker.rs`):** sidecar `llama-server` (Vulkan) con *smoke test* de flags (`-fa`, `-ctk`, `-ctv`), troceado de 10–12 min con solapamiento, JSON Schema estricto compatible con `serde`, anclaje determinista por `#ID` y cierre automático del proceso al terminar.
- **Edición AMD AMF y Subtítulos (`subtitles.rs`, `editor.rs`):** subtítulos dinámicos `.ass` (`presets/subs_viral.ass`) con resaltado palabra a palabra y escape de rutas Windows, plantillas `9:16` (*Split Facecam* y *Fondo Difuminado*) y `16:9`, codificación `h264_amf` / `hevc_amf` / `av1_amf` y progreso IPC en vivo (`-progress pipe:1 -nostats`).
- **Previsualización y UI (`preview.rs`, `jobs.rs`, `commands.rs`, `src/`):** remux instantáneo (`-c copy`), servidor HTTP local con `HTTP Range` (`206 Partial Content`) para WebView2, cola secuencial GPU con cancelación por UUID, ajuste fino en timeline y editor de perfiles de *facecam* OBS (`profiles/`).

## Requisitos locales

1. **FFmpeg / FFprobe** con soporte AMD AMF en `PATH` (o ruta configurada en *Sidecars y Modelos*).
2. **Binarios sidecar Vulkan** en `src-tauri/binaries/` (ignorados por Git):
   - `whisper-cli.exe` (`whisper.cpp` Vulkan)
   - `llama-server.exe` (`llama.cpp` Vulkan)
3. **Modelos locales** (ej. en `./models/`, ignorados por Git):
   - Whisper: `ggml-large-v3-turbo-q5_0.bin` (+ opcional `ggml-silero-v5.1.2.bin`)
   - LLM: `Qwen3-14B-Q4_K_M.gguf` (o `Qwen2.5-14B-Instruct-Q4_K_M.gguf` / `Qwen3-8B-Q4_K_M.gguf`)

## Comandos de desarrollo

```powershell
# Instalar dependencias frontend
npm.cmd install

# Ejecutar aplicación de escritorio Tauri v2 en modo desarrollo
npm.cmd run tauri dev

# Ejecutar tests unitarios del backend Rust
cargo test --lib --manifest-path src-tauri/Cargo.toml

# Compilar build de producción
npm.cmd run tauri build
```
