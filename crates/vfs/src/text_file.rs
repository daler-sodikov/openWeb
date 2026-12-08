//! Reading and writing text files.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use ferrule_buffer::{LineEnding, normalize_line_endings};
use tempfile::NamedTempFile;

/// Files larger than this are refused in M1 (large-file paging is M2).
pub const MAX_FILE_SIZE: u64 = 20 * 1024 * 1024;

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// How long [`write_atomic`] retries a rename that Windows refuses.
const RENAME_RETRY: Duration = Duration::from_secs(1);

/// Errors from file operations.
#[derive(Debug, thiserror::Error)]
pub enum VfsError {
    /// Underlying IO error.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// The file is larger than [`MAX_FILE_SIZE`].
    #[error("file is too large to open ({size} bytes, limit {MAX_FILE_SIZE})")]
    TooLarge {
        /// File size in bytes.
        size: u64,
    },
    /// The file is binary or not valid UTF-8.
    #[error("file is binary or not UTF-8 encoded")]
    Unsupported,
}

/// A decoded text file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFile {
    /// Text with `\n` line endings.
    pub text: String,
    /// Original line ending style, restored on save.
    pub line_ending: LineEnding,
    /// Whether the file started with a UTF-8 BOM, restored on save.
    pub bom: bool,
}

/// Decodes file bytes. Rejects files containing NUL bytes (treated as binary)
/// and invalid UTF-8.
pub fn decode(bytes: &[u8]) -> Result<TextFile, VfsError> {
    let (bom, body) = match bytes.strip_prefix(UTF8_BOM) {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    if body.contains(&0) {
        return Err(VfsError::Unsupported);
    }
    let raw = std::str::from_utf8(body).map_err(|_| VfsError::Unsupported)?;
    let (text, line_ending) = normalize_line_endings(raw);
    Ok(TextFile {
        text,
        line_ending,
        bom,
    })
}

/// Encodes normalized text with the given line ending and BOM.
pub fn encode(text: &str, line_ending: LineEnding, bom: bool) -> Vec<u8> {
    let body = line_ending.apply(text);
    let mut out = Vec::with_capacity(body.len() + if bom { 3 } else { 0 });
    if bom {
        out.extend_from_slice(UTF8_BOM);
    }
    out.extend_from_slice(body.as_bytes());
    out
}

/// Reads and decodes a text file.
pub fn read_text(path: &Path) -> Result<TextFile, VfsError> {
    let size = fs::metadata(path)?.len();
    if size > MAX_FILE_SIZE {
        return Err(VfsError::TooLarge { size });
    }
    decode(&fs::read(path)?)
}

/// Writes `bytes` to `path` atomically: a temporary file in the same
/// directory is written, flushed to disk and renamed over the target, so a
/// crash leaves either the old or the new content. Permissions of an
/// existing file are preserved. On Windows it can block for about a second
/// while another handle holds the target.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "path has no parent directory")
    })?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".ferrule-save-")
        .tempfile_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    if let Ok(meta) = fs::metadata(path) {
        tmp.as_file().set_permissions(meta.permissions())?;
    }
    rename_over(tmp, path)
}

/// Renames `tmp` over `path`. Windows refuses to replace a file that is open
/// (by a virus scanner, a search service or our own project indexer),
/// usually only for a moment, so that refusal is retried with a growing
/// pause. A file that stays open fails with the last error.
fn rename_over(mut tmp: NamedTempFile, path: &Path) -> io::Result<()> {
    let deadline = Instant::now() + RENAME_RETRY;
    let mut pause = Duration::from_millis(5);
    loop {
        match tmp.persist(path) {
            Ok(_) => return Ok(()),
            Err(err) if is_held_open(&err.error) && Instant::now() < deadline => {
                tmp = err.file;
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(100));
            }
            Err(err) => return Err(err.error),
        }
    }
}

/// Windows `ERROR_ACCESS_DENIED` (5) or `ERROR_SHARING_VIOLATION` (32).
fn is_held_open(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_bom_and_crlf_and_round_trips() {
        let bytes = b"\xEF\xBB\xBFa\r\nb\r\n";
        let file = decode(bytes).unwrap();
        assert_eq!(file.text, "a\nb\n");
        assert_eq!(file.line_ending, LineEnding::CrLf);
        assert!(file.bom);
        assert_eq!(encode(&file.text, file.line_ending, file.bom), bytes);
    }

    #[test]
    fn rejects_binary_and_invalid_utf8() {
        assert!(matches!(decode(b"ab\0cd"), Err(VfsError::Unsupported)));
        assert!(matches!(decode(b"\xff\xfe"), Err(VfsError::Unsupported)));
    }

    #[test]
    fn atomic_write_replaces_content_and_leaves_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.ts");
        fs::write(&path, "old").unwrap();
        write_atomic(&path, b"new").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("file.ts")]);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_preserves_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("script.sh");
        fs::write(&path, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        write_atomic(&path, b"#!/bin/sh\necho hi\n").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
    }

    /// Opens `path` for reading without delete sharing, so that it cannot be
    /// replaced while the handle lives.
    #[cfg(windows)]
    fn hold_open(path: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)
            .unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn atomic_write_waits_for_a_reader_to_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.ts");
        fs::write(&path, "old").unwrap();
        let reader = hold_open(&path);
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(reader);
        });
        write_atomic(&path, b"new").unwrap();
        release.join().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    }

    #[cfg(windows)]
    #[test]
    fn atomic_write_gives_up_on_a_file_that_stays_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.ts");
        fs::write(&path, "old").unwrap();
        let reader = hold_open(&path);
        let error = write_atomic(&path, b"new").unwrap_err();
        assert!(is_held_open(&error), "{error}");
        drop(reader);
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    }

    #[test]
    fn read_text_reports_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            read_text(&dir.path().join("nope")),
            Err(VfsError::Io(_))
        ));
    }
}
