//! Validation of audio files the user imports.

use std::path::Path;

pub const MAX_IMPORT_BYTES: u64 = 500 * 1024 * 1024;

/// Extensions the speech recognizer can read, with their MIME types.
pub const SUPPORTED: [(&str, &str); 8] = [
    ("m4a", "audio/mp4"),
    ("aac", "audio/aac"),
    ("mp3", "audio/mpeg"),
    ("wav", "audio/wav"),
    ("ogg", "audio/ogg"),
    ("opus", "audio/ogg"),
    ("amr", "audio/amr"),
    ("spx", "audio/ogg"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct ImportInfo {
    /// Lowercase extension without the dot.
    pub ext: String,
    pub mime: String,
    pub size: u64,
    /// 0 when the duration cannot be read.
    pub duration_ms: u64,
    /// Default title: the file name without extension.
    pub title: String,
}

/// Checks format and size; reads the duration. Errors are user-facing.
pub fn inspect_import(path: &Path) -> Result<ImportInfo, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let Some((_, mime)) = SUPPORTED.iter().find(|(e, _)| *e == ext) else {
        let shown = if ext.is_empty() {
            "无扩展名".to_string()
        } else {
            format!(".{ext}")
        };
        return Err(format!(
            "不支持 {shown} 格式，语音识别只能处理 m4a、aac、mp3、wav、ogg/opus、amr、spx"
        ));
    };
    let meta = std::fs::metadata(path).map_err(|e| format!("无法读取文件：{e}"))?;
    if !meta.is_file() {
        return Err("不是文件".into());
    }
    let size = meta.len();
    if size > MAX_IMPORT_BYTES {
        return Err(format!(
            "文件大小 {} MB，超过 500 MB 上限",
            size / (1024 * 1024)
        ));
    }
    if size == 0 {
        return Err("文件是空的".into());
    }
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "导入的音频".to_string());
    let title: String = title
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    Ok(ImportInfo {
        ext,
        mime: mime.to_string(),
        size,
        duration_ms: audio_duration_ms(path).unwrap_or(0),
        title,
    })
}

/// Duration through AudioToolbox; None when the format is not readable.
pub fn audio_duration_ms(path: &Path) -> Option<u64> {
    use core_foundation::base::TCFType;
    use core_foundation::url::{CFURL, CFURLRef};
    use std::ffi::c_void;

    type AudioFileID = *mut c_void;
    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {
        fn AudioFileOpenURL(url: CFURLRef, perms: i8, type_hint: u32, out: *mut AudioFileID)
        -> i32;
        fn AudioFileGetProperty(f: AudioFileID, id: u32, size: *mut u32, data: *mut c_void) -> i32;
        fn AudioFileClose(f: AudioFileID) -> i32;
    }
    const READ: i8 = 1;
    const ESTIMATED_DURATION: u32 = u32::from_be_bytes(*b"edur");

    let url = CFURL::from_path(path, false)?;
    let mut f: AudioFileID = std::ptr::null_mut();
    // SAFETY: valid URL, out pointer; closed below.
    let st = unsafe { AudioFileOpenURL(url.as_concrete_TypeRef(), READ, 0, &mut f) };
    if st != 0 || f.is_null() {
        return None;
    }
    let mut secs: f64 = 0.0;
    let mut size = std::mem::size_of::<f64>() as u32;
    let st = unsafe {
        AudioFileGetProperty(
            f,
            ESTIMATED_DURATION,
            &mut size,
            (&mut secs as *mut f64).cast(),
        )
    };
    unsafe { AudioFileClose(f) };
    (st == 0 && secs.is_finite() && secs > 0.0).then(|| (secs * 1000.0).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsupported_format() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.webm");
        std::fs::write(&p, b"x").unwrap();
        let e = inspect_import(&p).unwrap_err();
        assert!(e.contains(".webm"), "{e}");
    }

    #[test]
    fn rejects_too_large() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.wav");
        let f = std::fs::File::create(&p).unwrap();
        f.set_len(MAX_IMPORT_BYTES + 1).unwrap(); // sparse
        let e = inspect_import(&p).unwrap_err();
        assert!(e.contains("500 MB"), "{e}");
    }

    #[test]
    fn accepts_at_limit_and_uses_stem_as_title() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("访谈.MP3");
        let f = std::fs::File::create(&p).unwrap();
        f.set_len(MAX_IMPORT_BYTES).unwrap();
        let info = inspect_import(&p).unwrap();
        assert_eq!(info.title, "访谈");
        assert_eq!(info.ext, "mp3");
        assert_eq!(info.mime, "audio/mpeg");
        assert_eq!(info.duration_ms, 0); // not real audio
    }

    #[test]
    fn reads_wav_duration() {
        // 1 second of 8 kHz mono 16-bit silence.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("one.wav");
        let rate = 8000u32;
        let data_len = rate * 2;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data_len.to_le_bytes());
        b.resize(b.len() + data_len as usize, 0);
        std::fs::write(&p, b).unwrap();
        assert_eq!(audio_duration_ms(&p), Some(1000));
    }
}
