//! What the outside services accept, where more than one crate has to know it:
//! the summarizer's models and efforts, and the audio formats that can be
//! recognized (and therefore imported).

/// Model used when none is configured.
pub const DEFAULT_MODEL: &str = "deepseek-flash";
/// `reasoning.effort` used when none (or an unknown one) is configured.
pub const DEFAULT_EFFORT: &str = "low";
/// The `reasoning.effort` values the summarizer accepts, weakest first.
pub const EFFORTS: [&str; 4] = ["none", "low", "high", "max"];

/// An audio file type the speech recognizer reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    /// File extension, lowercase, without the dot.
    pub ext: &'static str,
    pub mime: &'static str,
    /// What the ASR API calls it (`audio.format`).
    pub name: &'static str,
    /// `audio.codec`: `None` (server default, raw) or `Some("opus")`, the
    /// API's only other one.
    pub codec: Option<&'static str>,
}

/// Every type that can be imported and recognized.
pub const AUDIO_FORMATS: [AudioFormat; 8] = [
    format("m4a", "audio/mp4", "m4a", None),
    format("aac", "audio/aac", "aac", None),
    format("mp3", "audio/mpeg", "mp3", None),
    format("wav", "audio/wav", "wav", None),
    format("ogg", "audio/ogg", "ogg", Some("opus")),
    format("opus", "audio/ogg", "ogg", Some("opus")),
    format("amr", "audio/amr", "amr", None),
    format("spx", "audio/ogg", "spx", None),
];

const fn format(
    ext: &'static str,
    mime: &'static str,
    name: &'static str,
    codec: Option<&'static str>,
) -> AudioFormat {
    AudioFormat {
        ext,
        mime,
        name,
        codec,
    }
}

impl AudioFormat {
    /// The format of a file with this extension (without the dot, any case).
    pub fn from_extension(ext: &str) -> Option<AudioFormat> {
        AUDIO_FORMATS
            .into_iter()
            .find(|f| f.ext.eq_ignore_ascii_case(ext))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_by_extension() {
        for (ext, name, codec) in [
            ("m4a", "m4a", None),
            ("MP3", "mp3", None),
            ("ogg", "ogg", Some("opus")),
            ("Opus", "ogg", Some("opus")),
            ("spx", "spx", None),
        ] {
            let f = AudioFormat::from_extension(ext).unwrap();
            assert_eq!((f.name, f.codec), (name, codec), "{ext}");
        }
        for ext in ["webm", "flac", "caf", ""] {
            assert_eq!(AudioFormat::from_extension(ext), None, "{ext}");
        }
    }

    #[test]
    fn default_effort_is_accepted() {
        assert!(EFFORTS.contains(&DEFAULT_EFFORT));
    }
}
