//! Bounded reads and replace-after-write for the client's local TOML files.
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;

const MAX_BYTES: u64 = 1024 * 1024;
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(crate) fn read(path: &Path) -> io::Result<Option<String>> {
    let file = match File::options()
        .read(true)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "通常の設定ファイルではありません",
        ));
    }
    let oversized = || {
        io::Error::new(
            ErrorKind::InvalidData,
            "設定ファイルが1MiBの上限を超えています",
        )
    };
    if metadata.len() > MAX_BYTES {
        return Err(oversized());
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(oversized());
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))
}

pub(crate) fn load<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    match read(path).map_err(|error| error.to_string())? {
        Some(text) => toml::from_str(&text).map_err(|error| error.to_string()),
        None => Ok(T::default()),
    }
}

pub(crate) fn replace(path: &Path, text: &str) -> io::Result<()> {
    if text.len() as u64 > MAX_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "設定ファイルが1MiBの上限を超えています",
        ));
    }
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "設定ファイルの名前がありません"))?;
    let (temporary, mut file) = loop {
        let mut unique = name.to_os_string();
        unique.push(format!(
            ".{}.{}.tmp",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let temporary = path.with_file_name(unique);
        match File::create_new(&temporary) {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    };

    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    let replaced = written.and_then(|()| fs::rename(&temporary, path));
    if replaced.is_err() {
        let _ = fs::remove_file(temporary);
    }
    replaced
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_replace_leaves_the_destination_and_cleans_up_the_temporary_file() {
        let dir = std::env::temp_dir().join(format!("mio-settings-replace-{}", std::process::id()));
        let path = dir.join("original.toml");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("kept"), "keep").unwrap();
        assert!(replace(&path, "new = true").is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(fs::read_to_string(path.join("kept")).unwrap(), "keep");
        fs::remove_file(path.join("kept")).unwrap();
        fs::remove_dir(&path).unwrap();
        replace(&path, "initial = true").unwrap();
        replace(&path, "new = true").unwrap();
        assert_eq!(read(&path).unwrap().as_deref(), Some("new = true"));
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn reads_exact_limit_and_rejects_oversized_and_invalid_text_files() {
        let dir = std::env::temp_dir().join(format!("mio-settings-limit-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.toml");
        assert_eq!(read(&path).unwrap(), None);
        let body = "a".repeat(MAX_BYTES as usize);
        replace(&path, &body).unwrap();
        assert_eq!(read(&path).unwrap().as_deref(), Some(body.as_str()));
        fs::write(&path, "a".repeat(MAX_BYTES as usize + 1)).unwrap();
        assert_eq!(read(&path).unwrap_err().kind(), ErrorKind::InvalidData);
        fs::write(&path, [0xff, 0xfe]).unwrap();
        assert_eq!(read(&path).unwrap_err().kind(), ErrorKind::InvalidData);
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&dir).unwrap();
    }
}
