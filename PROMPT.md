# ClipForge-RS — Especificación Completa, Prompt de Arranque para Antigravity y Changelog

> **Instrucción inmediata para Antigravity:** Lee este documento completo de principio a fin. **No escribas todo el proyecto de golpe.**
> 1. Confirma que entiendes la arquitectura en **Rust + Tauri v2** y todas las restricciones técnicas (cero Python, ejecución secuencial de etapas pesadas en GPU, `llama-server` Vulkan con flags verificables por *smoke test*, Silero VAD, Map-Reduce, anclaje por ID de segmento, JSON Schema / GBNF estricto, escape de rutas de Windows en `.ass` y FFmpeg con AMD AMF).
> 2. Propón un plan mínimo para la **Fase 1** (`Cargo.toml`, `models.rs`, `hash.rs`, `ingest.rs` y `signals.rs`).
> 3. Espera mi confirmación expresa antes de crear archivos o pasar a las siguientes fases.

---

## 1. Contexto y Objetivo del Proyecto
Construir una aplicación de escritorio nativa, **100% local** y de alto rendimiento llamada **ClipForge-RS** para detectar, seleccionar y exportar automáticamente los mejores clips virales (`9:16` y `16:9`) a partir de grabaciones largas de streams (VODs en MP4/MKV de 1 a 5 horas, por ejemplo partidas cooperativas o modos zombis/shooter).

- **Regla estricta de stack:** **Cero Python**. Todo el backend, ingesta, cálculo de señales, orquestación de transcripción, llamadas a IA local, gestión de trabajos y montaje de vídeo van en **Rust** sobre **Tauri v2**, con interfaz en **React + TypeScript + Tailwind**.
- **Comparativa de uso (por qué existe esta app):**
  - Enviar un VOD completo + chat a un agente en la nube para editar cada directo es lento, costoso en cuota/contexto o inviable para archivos grandes.
  - Usar Antigravity **una vez** para construir ClipForge-RS y luego procesar cada directo en local reduce el tiempo de espera a unos pocos minutos por VOD con coste de tokens prácticamente nulo en el día a día.
- **Compatibilidad con el flujo del creador:** Exportación directa a MP4 listos para publicar, manteniendo en mente marcadores/clips limpios fáciles de llevar a **CapCut** y perfiles de encuadre/overlays pensados para **OBS**.

---

## 2. Hardware y Entorno Objetivo
- **Sistema Operativo:** Windows (PC de escritorio).
- **GPU objetivo:** **AMD Radeon RX 9060 XT (16 GB GDDR6, RDNA 4)**.
- **Codificación y aceleración de vídeo:** **FFmpeg** con **AMD AMF** (`h264_amf`, `hevc_amf`, `av1_amf`) y decodificación acelerada cuando esté disponible.
- **Aceleración de IA local:** Backend **Vulkan** (evitando instalaciones complejas de ROCm en Windows).

---

## 3. Stack de IA Local Recomendado (16 GB VRAM)

| Rol | Motor / Herramienta | Modelo y Configuración Clave | Motivo Técnico |
| :--- | :--- | :--- | :--- |
| **Detección de Voz (VAD)** | **Silero VAD** | CPU (< 50 MB RAM) | Reduce alucinaciones de Whisper en silencios y recorta tiempos de transcripción (~30%–50% orientativo). |
| **Transcripción (STT)** | **`whisper.cpp` (Vulkan)** | `ggml-large-v3-turbo` cuantizado (ej. `q5_0` / `q8_0`, o `medium` si se prioriza velocidad) con *word timestamps* | Buen equilibrio entre precisión en español/jerga gamer y consumo de memoria. |
| **Selector Viral (LLM)** | **`llama-server` (`llama.cpp` Vulkan sidecar)** | Familia Qwen (`Qwen 3 14B Q4_K_M` / `Qwen 2.5 14B Instruct Q4_K_M`) | Evita depender de comportamientos opacos o *fallbacks* de terceros y permite control del ciclo de vida desde Rust. |
| **Alternativa Rápida** | **`llama-server` (Vulkan)** | `Qwen 3 8B` / `Qwen 3.5 9B` (`Q4_K_M`–`Q8_0`) o `Gemma 3/4 12B` (`Q4_K_M`) | Útil para VODs muy largos o mayor margen de contexto en VRAM. |

### Reglas Operativas de Inferencia Local
1. **Flags como configuración verificable:** Tratar flags como `-fa on`, `-ctk q8_0`, `-ctv q8_0` y tamaño de contexto (`16384`, etc.) como parámetros configurables y validables mediante *smoke test* contra la build concreta de `llama.cpp` antes de fijarlos por defecto.
2. **Map-Reduce contra *Lost in the Middle*:** Dividir VODs largos en bloques de 10–12 minutos (con solapamiento de ~60 s). Fase *Map* con candidatos por bloque (desactivando *thinking* largo si aplica para no multiplicar latencia ni romper gramática). Fase *Reduce* para ranking global, deduplicación y hooks.
3. **Structured Outputs (JSON Schema / GBNF):** Exigir salida estricta compatible con `serde` en Rust, no solo un modo JSON genérico.
4. **Anclaje por ID de segmento:** El LLM nunca debe inventar segundos decimales (`start_sec`). Recibe líneas numeradas (`#142 [20:45] [RMS:ALTO] ...`) y devuelve `start_seg_id` y `end_seg_id`; Rust resuelve los milisegundos exactos y aplica márgenes (ej. `+0.3s` / clamp a duración real).

---

## 4. Rúbrica Viral para el Prompt del Selector
- Exigir arco narrativo completo (contexto -> tensión -> remate o reacción).
- Exigir gancho claro en los primeros 3 segundos.
- Descartar saludos al chat o conversaciones sin contexto.
- Penalizar silencios muertos largos (p. ej. > 1.5 s) o marcarlos para recorte.

---

## 5. Contrato JSON del Selector Viral (`serde`)
```json
{
  "clips": [
    {
      "id": "clip_01",
      "title": "Título corto y llamativo",
      "hook": "Frase de gancho para los primeros 3 segundos",
      "reason": "Arco narrativo: contexto -> tensión -> remate",
      "viral_score": 92,
      "start_seg_id": 142,
      "end_seg_id": 158,
      "aspect_ratio": "9:16"
    }
  ]
}
```

---

## 6. Pipeline Híbrido y Detalles Críticos de Ingeniería
1. **Ingesta y Señales (CPU/Rust):**
   - Huella rápida `BLAKE3` en `./data/<hash>/` usando tamaño en bytes + duración de `ffprobe` + 64 KB iniciales + 64 KB centrales + 64 KB finales (evita hashear archivos de decenas de GB completos).
   - Detección multipista de OBS con `ffprobe`: pista de micrófono limpia -> WAV 16 kHz mono; pista de juego/mezcla -> RMS y silencios en Rust puro; ingesta opcional de chat JSON o marcadores.
2. **Transcripción (Vulkan -> liberar proceso):**
   - Silero VAD + `whisper-cli` (Vulkan) con *word timestamps* y segmentos numerados (`#ID`), guardando caché local.
3. **Selección Viral Map-Reduce (Vulkan -> liberar proceso):**
   - `ranker.rs` gestiona el *sidecar* `llama-server`, chunking con solapamiento, validación estricta con `serde` y clamp de rangos.
4. **Montaje, Subtítulos y Exportación (FFmpeg + AMD AMF):**
   - Plantillas `9:16`: *split-screen* gamer (región superior configurable para *facecam* + inferior para *gameplay*) y fondo difuminado (`16:9` centrado).
   - Subtítulos `.ass` dinámicos agrupando palabras desde *word timestamps*, con escape obligatorio de rutas de Windows en el filtro `ass=` (ej. `C\\:/ruta/sub.ass`) cubierto por tests unitarios.
   - Invocación segura con `std::process::Command` (sin shells) y `-progress pipe:1 -nostats` emitiendo eventos `ffmpeg-progress` por IPC.
   - **Previsualización en WebView2:** `preview.rs` con *remux* rápido (`-c copy`) del segmento o servidor HTTP local con soporte `HTTP Range` para evitar problemas de MKV/seek en archivos gigantes.

---

## 7. Estructura de Carpetas
```text
clipforge-rs/
├── src-tauri/
│   ├── Cargo.toml
│   ├── binaries/              # Sidecars opcionales (llama-server, whisper-cli, ffmpeg, ffprobe)
│   └── src/
│       ├── main.rs            # Arranque de Tauri v2 y registro de comandos
│       ├── commands.rs        # IPC: analyze_vod, export_clips, cancel_job, get_cache
│       ├── models.rs          # Structs serde: ClipCandidate, TranscriptSegment, AudioPeak, ExportConfig
│       ├── hash.rs            # Huella parcial ultrarrápida con BLAKE3
│       ├── ingest.rs          # ffprobe (multipista OBS) y extracción WAV 16kHz mono
│       ├── signals.rs         # Picos RMS, silencios e ingesta opcional de chat/marcadores
│       ├── transcribe.rs      # Runner Silero VAD + whisper-cli (Vulkan) con word timestamps
│       ├── ranker.rs          # Gestor de llama-server (Vulkan), Map-Reduce y JSON Schema / GBNF
│       ├── subtitles.rs       # Generador dinámico de .ass + escape de rutas Windows
│       ├── editor.rs          # Filtros FFmpeg (split facecam 9:16, AMF) y progreso en vivo
│       ├── preview.rs         # Remux rápido (-c copy) / servidor HTTP Range para WebView2
│       ├── timeline.rs      # Futuro: modelo de timeline no destructivo multipista
│       └── jobs.rs            # Gestor concurrente (tokio + UUID), cancelación y ejecución secuencial
├── src/
│   ├── App.tsx                # Layout principal, selector de VOD y cola de clips
│   └── components/
│       ├── Timeline.tsx       # Ajuste fino de inicio/fin antes de exportar
│       ├── ClipCard.tsx       # Hook, título, puntuación viral y previsualización
│       ├── ProfileEditor.tsx  # Coordenadas de facecam por perfil de OBS
│       └── ProgressBar.tsx    # Progreso en vivo escuchando eventos Tauri
├── presets/
│   └── subs_viral.ass         # Estilos base para subtítulos dinámicos 9:16
├── profiles/                # Futuro: presets de ritmo/estilo por canal (*.json)
├── tests/                     # Tests unitarios (IDs a timestamps, escape Windows, args FFmpeg)
└── data/                      # Caché local (ignorado en git)
```

---

## 8. Plan de Implementación por Fases
1. **Fase 1 — Base Rust, Ingesta y Señales:** Tauri v2, `models.rs`, `hash.rs` (`BLAKE3`), `ingest.rs` (multipista OBS + WAV 16 kHz), `signals.rs` (RMS + silencios + chat/marcadores opcionales).
2. **Fase 2 — Transcripción Local:** `transcribe.rs` (Silero VAD + `whisper.cpp` Vulkan + *word timestamps* + caché en `data/`).
3. **Fase 3 — Selector Viral Map-Reduce:** `ranker.rs` (`llama-server` sidecar, chunks con solapamiento, anclaje por `#ID`, JSON Schema / GBNF).
4. **Fase 4 — Motor de Edición AMF y Subtítulos:** `subtitles.rs` (escape de rutas Windows) + `editor.rs` (plantillas 9:16, `h264_amf`/`hevc_amf`/`av1_amf`, progreso IPC).
5. **Fase 5 — Interfaz React y Previsualización:** `preview.rs`, cola de clips, ajuste fino de inicio/fin, editor de perfiles de *facecam* y exportación por lotes.

---

## 9. Hoja de Ruta Modular Futura (Sin Reescribir el Núcleo)
- **Vídeos largos (~20 minutos):** Esquema JSON de *timeline* no destructivo multipista en `timeline.rs` (vídeo principal, B-roll/gameplay, voz, SFX, música, subtítulos, *fades*), procesamiento jerárquico (Map-Reduce por capítulos), recorte de silencios con margen, *ducking* de audio y normalización LUFS.
- **Referencias de otros canales:** Analizador de métricas de estilo (cortes por minuto, duración media de plano, curva de energía/silencios, posición y estilo de subtítulos) guardado como presets en `profiles/*.json`.
- **Edición automática (borrador):** Planificador LLM con esquema estricto sobre un catálogo local indexado de SFX/B-roll/overlays + validador determinista en Rust (solapes, límites, duración) + control básico de calidad antes de compilar a FFmpeg.

---

## 10. Changelog y Motivo de las Correcciones Aplicadas
- **Etiquetado de GPU en montaje (Fase 4):** Se corrigió la expresión "liberar VRAM del LLM para la Etapa 3" por aislamiento secuencial de procesos y prevención de contención de E/S, PCIe y colas del driver, ya que AMF reside principalmente en el bloque multimedia.
- **Flags de `llama-server`:** Se movieron a configuración verificable mediante *smoke test* en vez de fijarlos como dogma, evitando fallos si cambia la CLI o el soporte de KV/Flash Attention en la build de `llama.cpp` Vulkan.
- **Conservación de mejoras técnicas:** Se mantuvieron el anclaje por `#ID`, Map-Reduce, multipista OBS, huella parcial `BLAKE3`, `preview.rs` y el escape de rutas `.ass` en Windows.
- **Integración del prompt y la hoja de ruta:** Se unificó en un solo archivo el prompt de arranque para Antigravity, las especificaciones completas y las fases futuras (`timeline.rs` y `profiles/`).
