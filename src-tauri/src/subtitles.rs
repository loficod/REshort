use crate::models::{SubtitleStylePreset, TranscriptSegment, WordTimestamp};
use crate::transcribe::normalize_word_timestamps_to_segment;
use std::collections::HashSet;
use std::path::Path;
use thiserror::Error;

/// Default embedded ASS header matching `presets/subs_viral.ass` (`1080x1920`).
pub const DEFAULT_ASS_PRESET: &str = include_str!("../../presets/subs_viral.ass");

#[derive(Debug, Clone)]
pub struct SubtitleConfig {
    /// Maximum words displayed together in a single viral caption chunk.
    pub max_words_per_group: usize,
    /// Maximum characters per caption group before forcing a split.
    pub max_chars_per_group: usize,
    /// Maximum time gap (ms) between consecutive words before splitting into a new group.
    pub max_gap_ms: u64,
    /// Uppercase captions for high-impact shorts readability.
    pub uppercase: bool,
    /// Visual preset controlling typography, glow/shadow, pop animation, and colors.
    pub preset: SubtitleStylePreset,
    /// ASS color override for the currently spoken word (BGR hex, e.g. `&H0000FFFF&`).
    pub active_word_color: String,
    /// ASS color override for AI-detected high-impact emphasis words (e.g. coral/gold).
    pub emphasis_word_color: String,
    /// Base ASS color for non-active words (BGR hex, e.g. `&H00FFFFFF&`).
    pub base_word_color: String,
    /// Enable snappy pop scale animation on active words (`\fscx` + `\t`).
    pub pop_animation: bool,
    /// Style name declared in the ASS `[V4+ Styles]` section.
    pub style_name: String,
    /// Optional list of emphasis words picked by the local LLM.
    pub emphasis_words: Vec<String>,
}

impl Default for SubtitleConfig {
    fn default() -> Self {
        Self::from_preset(SubtitleStylePreset::HormoziPop)
    }
}

impl SubtitleConfig {
    /// Builds a rich, ready-to-render subtitle style config from a visual preset.
    pub fn from_preset(preset: SubtitleStylePreset) -> Self {
        match preset {
            SubtitleStylePreset::HormoziPop => Self {
                max_words_per_group: 3,
                max_chars_per_group: 20,
                max_gap_ms: 480,
                uppercase: true,
                preset,
                active_word_color: "&H0018D4FF&".to_string(), // vibrant amber-yellow (BGR)
                emphasis_word_color: "&H00485BFF&".to_string(), // fiery coral-red
                base_word_color: "&H00FFFFFF&".to_string(),
                pop_animation: true,
                style_name: "HormoziPop".to_string(),
                emphasis_words: Vec::new(),
            },
            SubtitleStylePreset::AppleGlass => Self {
                max_words_per_group: 4,
                max_chars_per_group: 26,
                max_gap_ms: 520,
                uppercase: false,
                preset,
                active_word_color: "&H00FFE664&".to_string(), // luminous ice-cyan
                emphasis_word_color: "&H0078C8FF&".to_string(), // warm champagne gold
                base_word_color: "&H00F8F8FA&".to_string(),
                pop_animation: true,
                style_name: "AppleGlass".to_string(),
                emphasis_words: Vec::new(),
            },
            SubtitleStylePreset::NeonGamer => Self {
                max_words_per_group: 3,
                max_chars_per_group: 20,
                max_gap_ms: 450,
                uppercase: true,
                preset,
                active_word_color: "&H00B84DFF&".to_string(), // electric neon magenta-pink
                emphasis_word_color: "&H00FFD438&".to_string(), // cyber cyan
                base_word_color: "&H00FFFFFF&".to_string(),
                pop_animation: true,
                style_name: "NeonGamer".to_string(),
                emphasis_words: Vec::new(),
            },
            SubtitleStylePreset::FireHype => Self {
                max_words_per_group: 3,
                max_chars_per_group: 18,
                max_gap_ms: 450,
                uppercase: true,
                preset,
                active_word_color: "&H00387BFF&".to_string(), // blazing orange
                emphasis_word_color: "&H0026EEFF&".to_string(), // bright gold flash
                base_word_color: "&H00FFFFFF&".to_string(),
                pop_animation: true,
                style_name: "FireHype".to_string(),
                emphasis_words: Vec::new(),
            },
            SubtitleStylePreset::MinimalPro => Self {
                max_words_per_group: 5,
                max_chars_per_group: 30,
                max_gap_ms: 560,
                uppercase: false,
                preset,
                active_word_color: "&H00FFFFFF&".to_string(),
                emphasis_word_color: "&H0052C4FF&".to_string(),
                base_word_color: "&H00B8B8C0&".to_string(),
                pop_animation: false,
                style_name: "MinimalPro".to_string(),
                emphasis_words: Vec::new(),
            },
        }
    }

    pub fn with_emphasis_words(mut self, words: Vec<String>) -> Self {
        self.emphasis_words = words;
        self
    }

    /// Generates the ASS `[Script Info]` + `[V4+ Styles]` header tailored to the active preset.
    pub fn build_ass_header(&self) -> String {
        let style_line = match self.preset {
            SubtitleStylePreset::HormoziPop => {
                "Style: HormoziPop,Arial Black,84,&H00FFFFFF,&H0018D4FF,&H00000000,&H90000000,-1,0,0,0,100,100,0,0,1,8,4,2,60,60,360,1"
            }
            SubtitleStylePreset::AppleGlass => {
                "Style: AppleGlass,Segoe UI Semibold,74,&H00F8F8FA,&H00FFE664,&H3010141C,&H70000000,-1,0,0,0,100,100,0.5,0,1,4,3,2,70,70,370,1"
            }
            SubtitleStylePreset::NeonGamer => {
                "Style: NeonGamer,Impact,88,&H00FFFFFF,&H00B84DFF,&H001A0826,&H96280044,-1,0,0,0,100,100,1,0,1,7,4,2,60,60,360,1"
            }
            SubtitleStylePreset::FireHype => {
                "Style: FireHype,Arial Black,86,&H00FFFFFF,&H00387BFF,&H00080814,&H96001038,-1,0,0,0,100,100,0,0,1,8,5,2,56,56,355,1"
            }
            SubtitleStylePreset::MinimalPro => {
                "Style: MinimalPro,Segoe UI Semibold,64,&H00FFFFFF,&H00FFFFFF,&HAA0A0C12,&HAA0A0C12,-1,0,0,0,100,100,0,0,3,16,0,2,80,80,360,1"
            }
        };

        format!(
            "[Script Info]\n\
             ; ClipForge-RS (REshort) — Styled 9:16 Dynamic Subtitles\n\
             ScriptType: v4.00+\n\
             PlayResX: 1080\n\
             PlayResY: 1920\n\
             WrapStyle: 2\n\
             ScaledBorderAndShadow: yes\n\n\
             [V4+ Styles]\n\
             Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
             {style_line}\n\n\
             [Events]\n\
             Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
        )
    }
}

#[derive(Debug, Error)]
pub enum SubtitleError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Escapes a file path for use inside single quotes in FFmpeg's `ass=filename='...'`
/// filtergraph syntax on Windows and Unix.
///
/// Inside FFmpeg's two-level filtergraph parser (`-filter_complex`), single-quoting
/// protects spaces, brackets, commas, and semicolons at Level 1 while `\:` escapes
/// Windows drive-letter colons (`C:\...` -> `C\:/...`) for Level 2 option parsing.
pub fn escape_ffmpeg_ass_path(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let mut escaped = String::with_capacity(normalized.len() + 8);
    for ch in normalized.chars() {
        match ch {
            ':' => escaped.push_str(r"\:"),
            '\'' => escaped.push_str(r"'\''"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// Formats milliseconds into ASS timestamp syntax `H:MM:SS.cc` (centiseconds).
pub fn format_ass_timestamp(ms: u64) -> String {
    let total_cs = ms / 10;
    let cs = total_cs % 100;
    let total_sec = total_cs / 100;
    let secs = total_sec % 60;
    let total_min = total_sec / 60;
    let mins = total_min % 60;
    let hours = total_min / 60;
    format!("{hours}:{mins:02}:{secs:02}.{cs:02}")
}

/// Escapes ASS dialogue special characters (`{`, `}`, `\`) and normalizes newlines.
pub fn escape_ass_text(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('{', "(")
        .replace('}', ")")
        .replace('\n', "\\N")
}

/// Extracts word timestamps overlapping `[clip_start_ms, clip_end_ms]` and shifts them
/// to clip-relative coordinates `[0, clip_duration_ms]`.
pub fn collect_clip_words(
    segments: &[TranscriptSegment],
    clip_start_ms: u64,
    clip_end_ms: u64,
) -> Vec<WordTimestamp> {
    let clip_duration_ms = clip_end_ms.saturating_sub(clip_start_ms);
    if clip_duration_ms == 0 {
        return Vec::new();
    }

    let mut out = Vec::new();
    for seg in segments {
        if seg.end_ms <= clip_start_ms || seg.start_ms >= clip_end_ms {
            continue;
        }

        if !seg.words.is_empty() {
            // Remap VAD-compressed token offsets onto the real segment timeline
            // (also transparently repairs already-cached transcript.json files).
            let aligned_words =
                normalize_word_timestamps_to_segment(seg.words.clone(), seg.start_ms, seg.end_ms);
            for w in &aligned_words {
                if w.end_ms <= clip_start_ms || w.start_ms >= clip_end_ms {
                    continue;
                }
                let rel_start = w.start_ms.saturating_sub(clip_start_ms).min(clip_duration_ms);
                let rel_end = w
                    .end_ms
                    .saturating_sub(clip_start_ms)
                    .min(clip_duration_ms)
                    .max(rel_start.saturating_add(40).min(clip_duration_ms));
                let trimmed = w.word.trim();
                if !trimmed.is_empty() && rel_end > rel_start {
                    out.push(WordTimestamp {
                        word: trimmed.to_string(),
                        start_ms: rel_start,
                        end_ms: rel_end,
                    });
                }
            }
        } else {
            let raw_words: Vec<&str> = seg.text.split_whitespace().collect();
            if raw_words.is_empty() {
                continue;
            }
            let s_start = seg.start_ms.max(clip_start_ms) - clip_start_ms;
            let s_end = seg.end_ms.min(clip_end_ms) - clip_start_ms;
            let span = s_end.saturating_sub(s_start);
            if span == 0 {
                continue;
            }
            let count = raw_words.len() as u64;
            for (idx, word) in raw_words.into_iter().enumerate() {
                let w_start = s_start + (span * idx as u64) / count;
                let w_end = s_start + (span * (idx as u64 + 1)) / count;
                if w_end > w_start {
                    out.push(WordTimestamp {
                        word: word.to_string(),
                        start_ms: w_start,
                        end_ms: w_end,
                    });
                }
            }
        }
    }

    out.sort_by_key(|w| (w.start_ms, w.end_ms));
    out
}

/// Groups words into short dynamic phrases suitable for 9:16 retention captions.
pub fn group_words<'a>(words: &'a [WordTimestamp], cfg: &SubtitleConfig) -> Vec<&'a [WordTimestamp]> {
    if words.is_empty() {
        return Vec::new();
    }
    let max_words = cfg.max_words_per_group.max(1);
    let max_chars = cfg.max_chars_per_group.max(4);

    let mut groups = Vec::new();
    let mut start = 0usize;
    let mut char_len = 0usize;

    for i in 0..words.len() {
        let word_len = words[i].word.chars().count();
        let gap_exceeded = i > start
            && words[i].start_ms.saturating_sub(words[i - 1].end_ms) > cfg.max_gap_ms;
        let would_exceed_words = (i - start) >= max_words;
        let would_exceed_chars = i > start && (char_len + 1 + word_len) > max_chars;

        if gap_exceeded || would_exceed_words || would_exceed_chars {
            groups.push(&words[start..i]);
            start = i;
            char_len = word_len;
        } else {
            char_len = if i == start {
                word_len
            } else {
                char_len + 1 + word_len
            };
        }
    }

    if start < words.len() {
        groups.push(&words[start..]);
    }
    groups
}

fn normalize_word_key(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Generates a complete `.ass` document with active-word highlighting, pop animations,
/// and AI-chosen emphasis styling for a clip range.
pub fn generate_ass_for_clip(
    segments: &[TranscriptSegment],
    clip_start_ms: u64,
    clip_end_ms: u64,
    cfg: &SubtitleConfig,
    custom_preset_header: Option<&str>,
) -> String {
    let generated_header;
    let header = match custom_preset_header {
        Some(h) => h,
        None => {
            generated_header = cfg.build_ass_header();
            &generated_header
        }
    };
    let mut out = String::from(header);
    if !out.ends_with('\n') {
        out.push('\n');
    }

    let emphasis_set: HashSet<String> = cfg
        .emphasis_words
        .iter()
        .map(|w| normalize_word_key(w))
        .filter(|w| !w.is_empty())
        .collect();

    let words = collect_clip_words(segments, clip_start_ms, clip_end_ms);
    let groups = group_words(&words, cfg);

    for group in groups {
        for (active_idx, active_word) in group.iter().enumerate() {
            let line_start = active_word.start_ms;
            let line_end = if active_idx + 1 < group.len() {
                group[active_idx + 1].start_ms.max(active_word.end_ms)
            } else {
                active_word.end_ms
            };
            if line_end <= line_start {
                continue;
            }

            let mut rendered = String::new();
            // Subtle spring pop on the first frame of each new group
            if cfg.pop_animation && active_idx == 0 {
                rendered.push_str(r"{\fscx92\fscy92\t(0,90,\fscx100\fscy100)}");
            }

            for (idx, w) in group.iter().enumerate() {
                if idx > 0 {
                    rendered.push(' ');
                }
                let display = if cfg.uppercase {
                    escape_ass_text(&w.word.to_uppercase())
                } else {
                    escape_ass_text(&w.word)
                };

                let is_emphasis = emphasis_set.contains(&normalize_word_key(&w.word));

                if idx == active_idx {
                    let color = if is_emphasis {
                        &cfg.emphasis_word_color
                    } else {
                        &cfg.active_word_color
                    };
                    if cfg.pop_animation {
                        let scale = if is_emphasis { 118 } else { 110 };
                        rendered.push_str(&format!(
                            "{{\\c{color}\\fscx{scale}\\fscy{scale}}}{display}{{\\c{}\\fscx100\\fscy100}}",
                            cfg.base_word_color
                        ));
                    } else {
                        rendered.push_str(&format!(
                            "{{\\c{color}}}{display}{{\\c{}}}",
                            cfg.base_word_color
                        ));
                    }
                } else if is_emphasis {
                    rendered.push_str(&format!(
                        "{{\\c{}}}{display}{{\\c{}}}",
                        cfg.emphasis_word_color, cfg.base_word_color
                    ));
                } else {
                    rendered.push_str(&display);
                }
            }

            out.push_str(&format!(
                "Dialogue: 0,{},{},{},,0,0,0,,{}\n",
                format_ass_timestamp(line_start),
                format_ass_timestamp(line_end),
                cfg.style_name,
                rendered
            ));
        }
    }

    out
}

/// Writes the generated `.ass` file to disk, creating parent directories if needed.
pub fn write_ass_file(
    output_path: &Path,
    segments: &[TranscriptSegment],
    clip_start_ms: u64,
    clip_end_ms: u64,
    cfg: &SubtitleConfig,
    custom_preset_header: Option<&str>,
) -> Result<(), SubtitleError> {
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let content = generate_ass_for_clip(
        segments,
        clip_start_ms,
        clip_end_ms,
        cfg,
        custom_preset_header,
    );
    std::fs::write(output_path, content)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn escapes_windows_paths_and_filter_metacharacters_for_ffmpeg_ass() {
        let p1 = Path::new(r"C:\Users\contr\Downloads\dev\REshort\data\abc\clip_01.ass");
        assert_eq!(
            escape_ffmpeg_ass_path(p1),
            r"C\:/Users/contr/Downloads/dev/REshort/data/abc/clip_01.ass"
        );

        let p2 = PathBuf::from(r"D:\VODs [OBS]\it's,clip;01.ass");
        assert_eq!(
            escape_ffmpeg_ass_path(&p2),
            r"D\:/VODs [OBS]/it'\''s,clip;01.ass"
        );
    }

    #[test]
    fn formats_ass_timestamps_accurately() {
        assert_eq!(format_ass_timestamp(0), "0:00:00.00");
        assert_eq!(format_ass_timestamp(1_250), "0:00:01.25");
        assert_eq!(format_ass_timestamp(3_661_990), "1:01:01.99");
    }

    #[test]
    fn generates_dynamic_word_highlighted_ass_with_ai_emphasis_and_presets() {
        let segments = vec![TranscriptSegment {
            id: 1,
            start_ms: 10_000,
            end_ms: 12_000,
            text: "No puede ser".to_string(),
            words: vec![
                WordTimestamp {
                    word: "No".to_string(),
                    start_ms: 10_000,
                    end_ms: 10_400,
                },
                WordTimestamp {
                    word: "puede".to_string(),
                    start_ms: 10_400,
                    end_ms: 11_000,
                },
                WordTimestamp {
                    word: "ser".to_string(),
                    start_ms: 11_000,
                    end_ms: 11_800,
                },
            ],
        }];

        let cfg = SubtitleConfig::from_preset(SubtitleStylePreset::HormoziPop)
            .with_emphasis_words(vec!["ser".to_string()]);
        let ass = generate_ass_for_clip(&segments, 10_000, 12_000, &cfg, None);
        assert!(ass.contains("[V4+ Styles]"));
        assert!(ass.contains("Style: HormoziPop"));
        assert!(ass.contains(r"\fscx110\fscy110}NO"));
        assert!(ass.contains(r"\fscx118\fscy118}SER"));

        let glass = SubtitleConfig::from_preset(SubtitleStylePreset::AppleGlass);
        let glass_ass = generate_ass_for_clip(&segments, 10_000, 12_000, &glass, None);
        assert!(glass_ass.contains("Style: AppleGlass"));
        assert!(glass_ass.contains("puede")); // preserves natural case
    }

    #[test]
    fn remaps_vad_compressed_word_offsets_to_real_vod_timeline() {
        // Real bug reproduction from whisper.cpp --vad:
        // Segment is at 3,522,310..3,524,870 ms, but token offsets are in VAD time 849,200..850,200 ms.
        let segments = vec![TranscriptSegment {
            id: 536,
            start_ms: 3_522_310,
            end_ms: 3_524_870,
            text: "Me mata, wey.".to_string(),
            words: vec![
                WordTimestamp {
                    word: "Me".to_string(),
                    start_ms: 849_200,
                    end_ms: 849_340,
                },
                WordTimestamp {
                    word: "mata,".to_string(),
                    start_ms: 849_340,
                    end_ms: 849_760,
                },
                WordTimestamp {
                    word: "wey.".to_string(),
                    start_ms: 849_760,
                    end_ms: 850_200,
                },
            ],
        }];

        let ass = generate_ass_for_clip(
            &segments,
            3_522_010,
            3_525_170,
            &SubtitleConfig::from_preset(SubtitleStylePreset::NeonGamer),
            None,
        );
        assert!(ass.contains("Dialogue: 0,0:00:00.30,"));
        assert!(ass.contains("ME"));
        assert!(ass.contains("MATA,"));
        assert!(ass.contains("WEY."));
    }

    #[test]
    fn fallback_splits_segment_text_when_word_timestamps_missing() {
        let segments = vec![TranscriptSegment {
            id: 1,
            start_ms: 5_000,
            end_ms: 7_000,
            text: "Cuidado detrás".to_string(),
            words: Vec::new(),
        }];

        let words = collect_clip_words(&segments, 5_000, 7_000);
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].start_ms, 0);
        assert_eq!(words[0].end_ms, 1_000);
        assert_eq!(words[1].start_ms, 1_000);
        assert_eq!(words[1].end_ms, 2_000);
    }
}
