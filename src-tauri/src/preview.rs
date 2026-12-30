use crate::proc_util::configure_tokio_command;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;
use tokio::fs::File;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader, SeekFrom};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;
use tokio::sync::RwLock;

#[derive(Debug, Error)]
pub enum PreviewError {
    #[error("Invalid preview range: start ({start_ms} ms) >= end ({end_ms} ms)")]
    InvalidRange { start_ms: u64, end_ms: u64 },
    #[error("Failed to spawn `ffmpeg` for preview remux: {0}")]
    Spawn(#[source] std::io::Error),
    #[error("`ffmpeg` preview remux failed (status {code:?}): {stderr}")]
    NonZeroExit { code: Option<i32>, stderr: String },
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Builds fast `-c copy` remux arguments for instant WebView2 previewing without re-encoding.
pub fn build_preview_remux_args(
    vod_path: &Path,
    start_ms: u64,
    end_ms: u64,
    output_mp4: &Path,
) -> Result<Vec<String>, PreviewError> {
    if end_ms <= start_ms {
        return Err(PreviewError::InvalidRange { start_ms, end_ms });
    }
    let start_sec = start_ms as f64 / 1000.0;
    let duration_sec = (end_ms - start_ms) as f64 / 1000.0;

    Ok(vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-ss".to_string(),
        format!("{start_sec:.3}"),
        "-i".to_string(),
        vod_path.to_string_lossy().into_owned(),
        "-t".to_string(),
        format!("{duration_sec:.3}"),
        "-map".to_string(),
        "0:v:0".to_string(),
        "-map".to_string(),
        "0:a:0?".to_string(),
        "-c".to_string(),
        "copy".to_string(),
        "-movflags".to_string(),
        "+faststart".to_string(),
        output_mp4.to_string_lossy().into_owned(),
    ])
}

/// Creates a fast stream-copied MP4 preview clip in `<cache_dir>/previews/`.
pub async fn remux_preview_segment(
    ffmpeg_bin: &Path,
    vod_path: &Path,
    start_ms: u64,
    end_ms: u64,
    cache_dir: &Path,
    clip_id: &str,
) -> Result<PathBuf, PreviewError> {
    let preview_dir = cache_dir.join("previews");
    tokio::fs::create_dir_all(&preview_dir).await?;
    let output_mp4 = preview_dir.join(format!("{clip_id}_{start_ms}_{end_ms}.mp4"));

    if output_mp4.exists() {
        return Ok(output_mp4);
    }

    let args = build_preview_remux_args(vod_path, start_ms, end_ms, &output_mp4)?;
    let mut cmd = Command::new(ffmpeg_bin);
    configure_tokio_command(&mut cmd);
    let output = cmd
        .args(&args)
        .output()
        .await
        .map_err(PreviewError::Spawn)?;

    if !output.status.success() {
        return Err(PreviewError::NonZeroExit {
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    Ok(output_mp4)
}

/// Builds fast `-frames:v 1` arguments to grab a preview JPEG frame at `time_sec`
/// so the user can visually position their facecam BEFORE running full AI analysis.
pub fn build_frame_extract_args(
    vod_path: &Path,
    time_sec: f64,
    output_jpg: &Path,
) -> Vec<String> {
    let safe_sec = if time_sec.is_finite() && time_sec >= 0.0 {
        time_sec
    } else {
        0.0
    };
    vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-ss".to_string(),
        format!("{safe_sec:.3}"),
        "-i".to_string(),
        vod_path.to_string_lossy().into_owned(),
        "-frames:v".to_string(),
        "1".to_string(),
        "-vf".to_string(),
        "scale=1280:-2".to_string(),
        "-q:v".to_string(),
        "3".to_string(),
        output_jpg.to_string_lossy().into_owned(),
    ]
}

/// Extracts a single JPEG frame from a VOD at `time_sec` into `<cache_dir>/previews/`.
pub async fn extract_vod_frame(
    ffmpeg_bin: &Path,
    vod_path: &Path,
    time_sec: f64,
    cache_dir: &Path,
) -> Result<PathBuf, PreviewError> {
    let preview_dir = cache_dir.join("previews");
    tokio::fs::create_dir_all(&preview_dir).await?;
    let sec_key = (time_sec.max(0.0) * 10.0).round() as u64;
    let output_jpg = preview_dir.join(format!("frame_{sec_key}.jpg"));

    if output_jpg.exists() {
        return Ok(output_jpg);
    }

    let args = build_frame_extract_args(vod_path, time_sec, &output_jpg);
    let mut cmd = Command::new(ffmpeg_bin);
    configure_tokio_command(&mut cmd);
    let output = cmd
        .args(&args)
        .output()
        .await
        .map_err(PreviewError::Spawn)?;

    if !output.status.success() {
        return Err(PreviewError::NonZeroExit {
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    Ok(output_jpg)
}

/// Parses an HTTP `Range: bytes=start-end` header against a file of `total_len` bytes.
pub fn parse_byte_range(header_val: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = header_val.trim().strip_prefix("bytes=")?;
    let first_range = spec.split(',').next()?.trim();
    let (start_str, end_str) = first_range.split_once('-')?;

    if start_str.is_empty() {
        // Suffix range: bytes=-N
        let suffix: u64 = end_str.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }

    let start: u64 = start_str.parse().ok()?;
    if start >= total_len {
        return None;
    }

    let end = if end_str.is_empty() {
        total_len - 1
    } else {
        end_str.parse::<u64>().ok()?.min(total_len - 1)
    };

    if end < start {
        return None;
    }
    Some((start, end))
}

/// Local HTTP server bound to `127.0.0.1` serving registered MP4 preview files with full
/// `HTTP Range` (`206 Partial Content`) support for smooth WebView2 `<video>` seeking.
#[derive(Clone)]
pub struct PreviewServer {
    port: u16,
    routes: Arc<RwLock<HashMap<String, PathBuf>>>,
}

impl PreviewServer {
    pub async fn start() -> Result<Self, PreviewError> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let routes: Arc<RwLock<HashMap<String, PathBuf>>> = Arc::new(RwLock::new(HashMap::new()));
        let server_routes = routes.clone();

        tokio::spawn(async move {
            while let Ok((stream, _addr)) = listener.accept().await {
                let map = server_routes.clone();
                tokio::spawn(async move {
                    let _ = handle_http_connection(stream, map).await;
                });
            }
        });

        Ok(Self { port, routes })
    }

    /// Registers a file under `/media/<key>` and returns its playable localhost URL.
    pub async fn register_file(&self, key: String, path: PathBuf) -> String {
        let mut guard = self.routes.write().await;
        guard.insert(key.clone(), path);
        format!("http://127.0.0.1:{}/media/{}", self.port, key)
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

async fn handle_http_connection(
    mut stream: TcpStream,
    routes: Arc<RwLock<HashMap<String, PathBuf>>>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(&mut stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).await? == 0 {
        return Ok(());
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut range_header: Option<String> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range_header = Some(v.trim().to_string());
            }
        }
    }

    if method != "GET" && method != "HEAD" {
        stream
            .write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n")
            .await?;
        return Ok(());
    }

    let key = path.strip_prefix("/media/").unwrap_or("").trim();
    let file_path = {
        let guard = routes.read().await;
        guard.get(key).cloned()
    };

    let Some(file_path) = file_path else {
        stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
            .await?;
        return Ok(());
    };

    let mut file = match File::open(&file_path).await {
        Ok(f) => f,
        Err(_) => {
            stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                .await?;
            return Ok(());
        }
    };

    let total_len = file.metadata().await?.len();
    let (status_line, start, end, content_range_hdr) = if let Some(ref rh) = range_header {
        match parse_byte_range(rh, total_len) {
            Some((s, e)) => (
                "HTTP/1.1 206 Partial Content",
                s,
                e,
                format!("Content-Range: bytes {s}-{e}/{total_len}\r\n"),
            ),
            None => {
                let err_resp = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total_len}\r\nContent-Length: 0\r\n\r\n"
                );
                stream.write_all(err_resp.as_bytes()).await?;
                return Ok(());
            }
        }
    } else {
        (
            "HTTP/1.1 200 OK",
            0,
            total_len.saturating_sub(1),
            String::new(),
        )
    };

    let content_type = match file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("png") => "image/png",
        _ => "video/mp4",
    };

    let content_len = if total_len == 0 { 0 } else { end - start + 1 };
    let headers = format!(
        "{status_line}\r\n\
         Content-Type: {content_type}\r\n\
         Accept-Ranges: bytes\r\n\
         Access-Control-Allow-Origin: *\r\n\
         {content_range_hdr}\
         Content-Length: {content_len}\r\n\
         Connection: close\r\n\r\n"
    );
    stream.write_all(headers.as_bytes()).await?;

    if method == "GET" && content_len > 0 {
        file.seek(SeekFrom::Start(start)).await?;
        let mut remaining = content_len;
        let mut buf = vec![0u8; 64 * 1024];
        while remaining > 0 {
            let to_read = (remaining as usize).min(buf.len());
            let read = file.read(&mut buf[..to_read]).await?;
            if read == 0 {
                break;
            }
            stream.write_all(&buf[..read]).await?;
            remaining -= read as u64;
        }
    }

    stream.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn parses_http_byte_ranges() {
        assert_eq!(parse_byte_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_byte_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_byte_range("bytes=0-5000", 1000), Some((0, 999)));
        assert_eq!(parse_byte_range("bytes=1000-1100", 1000), None);
        assert_eq!(parse_byte_range("bytes=500-200", 1000), None);
    }

    #[test]
    fn builds_fast_stream_copy_remux_args() {
        let args = build_preview_remux_args(
            Path::new("C:/VODs/stream.mkv"),
            10_000,
            45_000,
            Path::new("C:/data/h/previews/clip_01.mp4"),
        )
        .unwrap();
        assert!(args.windows(2).any(|w| w == ["-c", "copy"]));
        assert!(args.windows(2).any(|w| w == ["-movflags", "+faststart"]));
    }

    #[tokio::test]
    async fn preview_server_serves_206_partial_content() {
        let mut tmp = NamedTempFile::new().unwrap();
        tmp.write_all(b"0123456789ABCDEF").unwrap();
        tmp.flush().unwrap();

        let server = PreviewServer::start().await.unwrap();
        let url = server
            .register_file("test_clip".to_string(), tmp.path().to_path_buf())
            .await;

        let client = reqwest::Client::new();
        let resp = client
            .get(&url)
            .header("Range", "bytes=4-9")
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(
            resp.headers().get("content-range").unwrap().to_str().unwrap(),
            "bytes 4-9/16"
        );
        let body = resp.bytes().await.unwrap();
        assert_eq!(&body[..], b"456789");
    }
}
