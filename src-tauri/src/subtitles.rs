use crate::models::{TranscriptSegment, WordTimestamp};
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
    /// ASS color override for the currently spoken word (BGR hex, e.g. `&H0000FFFF&` = yellow).
    pub active_word_color: String,
    /// Base ASS color for non-active words (BGR hex, e.g. `&H00FFFFFF&` = white).
    pub base_word_color: String,
    /// Style name declared in the ASS `[V4+ Styles]` section.
    pub style_name: String,
}

impl Default for SubtitleConfig {
    fn default() -> Self {
        Self {
            max_words_per_group: 4,
            max_chars_per_group: 24,
            max_gap_ms: 500,
            uppercase: true,
            active_word_color: "&H0000FFFF&".to_string(),
            base_word_color: "&H00FFFFFF&".to_string(),
            style_name: "Viral".to_string(),
        }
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
            for w in &seg.words {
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
            // Fallback: evenly distribute segment words across the clipped segment window.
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

/// Generates a complete `.ass` document with active-word highlighting for a clip range.
pub fn generate_ass_for_clip(
    segments: &[TranscriptSegment],
    clip_start_ms: u64,
    clip_end_ms: u64,
    cfg: &SubtitleConfig,
    custom_preset_header: Option<&str>,
) -> String {
    let header = custom_preset_header.unwrap_or(DEFAULT_ASS_PRESET);
    let mut out = String::from(header);
    if !out.ends_with('\n') {
        out.push('\n');
    }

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
            for (idx, w) in group.iter().enumerate() {
                if idx > 0 {
                    rendered.push(' ');
                }
                let display = if cfg.uppercase {
                    escape_ass_text(&w.word.to_uppercase())
                } else {
                    escape_ass_text(&w.word)
                };

                if idx == active_idx {
                    rendered.push_str(&format!(
                        "{{\\c{}}}{display}{{\\c{}}}",
                        cfg.active_word_color, cfg.base_word_color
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
    fn generates_dynamic_word_highlighted_ass_with_shifted_clip_times() {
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

        let ass = generate_ass_for_clip(&segments, 10_000, 12_000, &SubtitleConfig::default(), None);
        assert!(ass.contains("[V4+ Styles]"));
        assert!(ass.contains("Dialogue: 0,0:00:00.00,0:00:00.40,Viral,,0,0,0,,{\\c&H0000FFFF&}NO{\\c&H00FFFFFF&} PUEDE SER"));
        assert!(ass.contains("Dialogue: 0,0:00:00.40,0:00:01.00,Viral,,0,0,0,,NO {\\c&H0000FFFF&}PUEDE{\\c&H00FFFFFF&} SER"));
        assert!(ass.contains("Dialogue: 0,0:00:01.00,0:00:01.80,Viral,,0,0,0,,NO PUEDE {\\c&H0000FFFF&}SER{\\c&H00FFFFFF&}"));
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
