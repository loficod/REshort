use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Sample window size at the start, middle, and end of the VOD (64 KiB each).
pub const SAMPLE_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug, Error)]
pub enum HashError {
    #[error("Failed to open file for hashing: {0}")]
    Io(#[from] std::io::Error),
}

/// Computes a fast partial BLAKE3 fingerprint without reading multi-GB VODs in full.
///
/// The digest mixes:
/// 1. Exact file size in bytes (u64 little-endian)
/// 2. Container duration in milliseconds from `ffprobe` (u64 little-endian)
/// 3. First 64 KiB
/// 4. Middle 64 KiB (centered around `file_size / 2`)
/// 5. Last 64 KiB
pub fn compute_vod_hash(path: &Path, duration_sec: f64) -> Result<String, HashError> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();
    let duration_ms = if duration_sec.is_finite() && duration_sec > 0.0 {
        (duration_sec * 1000.0).round() as u64
    } else {
        0
    };

    let mut hasher = blake3::Hasher::new();
    hasher.update(&file_size.to_le_bytes());
    hasher.update(&duration_ms.to_le_bytes());

    let mut buf = vec![0u8; SAMPLE_CHUNK_BYTES];

    // 1. Start chunk
    let start_len = read_at(&mut file, 0, &mut buf)?;
    hasher.update(&buf[..start_len]);

    // 2. Middle chunk
    if file_size > SAMPLE_CHUNK_BYTES as u64 {
        let mid_offset = (file_size / 2).saturating_sub((SAMPLE_CHUNK_BYTES as u64) / 2);
        let mid_len = read_at(&mut file, mid_offset, &mut buf)?;
        hasher.update(&buf[..mid_len]);

        // 3. End chunk
        let end_offset = file_size.saturating_sub(SAMPLE_CHUNK_BYTES as u64);
        let end_len = read_at(&mut file, end_offset, &mut buf)?;
        hasher.update(&buf[..end_len]);
    } else {
        // For tiny files already covered by the start chunk, hash markers remain deterministic.
        hasher.update(&[0u8; 0]);
    }

    Ok(hasher.finalize().to_hex().to_string())
}

fn read_at(file: &mut File, offset: u64, buf: &mut [u8]) -> Result<usize, std::io::Error> {
    file.seek(SeekFrom::Start(offset))?;
    let mut total = 0;
    while total < buf.len() {
        let read = file.read(&mut buf[total..])?;
        if read == 0 {
            break;
        }
        total += read;
    }
    Ok(total)
}

/// Returns the local cache directory `./data/<hash>/` for a given VOD hash.
pub fn cache_dir_for_hash(data_root: &Path, hash: &str) -> PathBuf {
    data_root.join(hash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn small_file_hash_is_deterministic_and_duration_sensitive() {
        let mut tmp = NamedTempFile::new().unwrap();
        tmp.write_all(b"hello clipforge-rs").unwrap();
        tmp.flush().unwrap();

        let h1 = compute_vod_hash(tmp.path(), 120.5).unwrap();
        let h2 = compute_vod_hash(tmp.path(), 120.5).unwrap();
        let h3 = compute_vod_hash(tmp.path(), 121.0).unwrap();

        assert_eq!(h1, h2);
        assert_ne!(h1, h3);
        assert_eq!(h1.len(), 64);
    }

    #[test]
    fn large_file_hash_detects_middle_and_end_changes() {
        let size = SAMPLE_CHUNK_BYTES * 5;
        let data = vec![0xAAu8; size];

        let mut f1 = NamedTempFile::new().unwrap();
        f1.write_all(&data).unwrap();
        f1.flush().unwrap();
        let h_base = compute_vod_hash(f1.path(), 3600.0).unwrap();

        let mut mid_changed = data.clone();
        mid_changed[size / 2] = 0x55;
        let mut f2 = NamedTempFile::new().unwrap();
        f2.write_all(&mid_changed).unwrap();
        f2.flush().unwrap();
        let h_mid = compute_vod_hash(f2.path(), 3600.0).unwrap();

        let mut end_changed = data;
        end_changed[size - 10] = 0x33;
        let mut f3 = NamedTempFile::new().unwrap();
        f3.write_all(&end_changed).unwrap();
        f3.flush().unwrap();
        let h_end = compute_vod_hash(f3.path(), 3600.0).unwrap();

        assert_ne!(h_base, h_mid);
        assert_ne!(h_base, h_end);
        assert_ne!(h_mid, h_end);
    }

    #[test]
    fn cache_dir_appends_hash() {
        let dir = cache_dir_for_hash(Path::new("./data"), "abc123");
        assert_eq!(dir, PathBuf::from("./data").join("abc123"));
    }
}
