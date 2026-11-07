//! Client for Volcengine's Doubao recording-file recognition (录音文件识别,
//! HTTP submit + query). Ported from the Go app's `internal/asr`.
//!
//! Facts about this API that the code depends on, several of which the docs
//! get wrong or leave out (each was checked against the live API):
//!
//! - Only resource id `volc.seedasr.auc` (model 2.0) is granted to the key;
//!   `volc.bigasr.auc` answers 403 / 45000030.
//! - Submit answers an empty body `{}`, not the documented `task_id`. The
//!   `X-Api-Request-Id` we choose for submit *is* the task id: query takes it
//!   in the same header.
//! - Audio can be sent inline as base64 in `audio.data`. The docs only
//!   describe `audio.url` (a publicly reachable link); inline is what lets the
//!   app transcribe without being exposed to the internet. The inline size cap
//!   is undocumented -- the documented file cap is 512 MB.
//! - Status lives in the `X-Api-Status-Code` header, not the body.
//! - Speaker separation needs `enable_speaker_info` + `show_utterances`, and
//!   `ssd_version` "300": with "200" (either `ssd_mode`) a two-voice test
//!   dialog came back as a single speaker; with no `ssd_version` speakers
//!   split but recognition was worse. The speaker id is
//!   `utterances[].additions.speaker`.
//! - Speaker info only applies when `language` is unset or zh-CN, so it is
//!   left unset (auto-detect).
//! - Hotwords go in `request.corpus.context`, a JSON document *serialised
//!   into a string*: `{"hotwords":[{"word":"…"}]}`. Without hotwords `corpus`
//!   is left out entirely.

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::json;

use crate::http;

/// Production endpoint.
pub const DEFAULT_BASE_URL: &str = "https://openspeech.bytedance.com";
/// "豆包录音文件识别模型 2.0", the only resource the key is granted.
pub const RESOURCE_SEED_ASR: &str = "volc.seedasr.auc";
/// The API's cap on hotwords per task; past it, the rest are silently
/// dropped by the API. `submit` sends at most this many.
pub const MAX_HOTWORDS: usize = 5000;

const SUBMIT_PATH: &str = "/api/v3/auc/bigmodel/submit";
const QUERY_PATH: &str = "/api/v3/auc/bigmodel/query";

// Status codes from X-Api-Status-Code (see the 录音文件识别 error table).
const CODE_OK: &str = "20000000";
const CODE_PROCESSING: &str = "20000001";
const CODE_QUEUED: &str = "20000002";
const CODE_SILENT: &str = "20000003";

/// Upper bound for one submit, upload included (the Go app's value): a
/// 500 MB recording over a slow uplink takes a while.
const SUBMIT_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// Upper bound for one query (the Go app's value).
const QUERY_TIMEOUT: Duration = Duration::from_secs(60);
/// Bounds a query response. Word-level timings make a result roughly 80
/// bytes per character spoken: an hour of talk is a few MB.
const MAX_RESULT_BYTES: u64 = 64 << 20;
/// How much of an error body is kept as the message.
const MAX_ERROR_BODY: usize = 512;

/// Raw bytes encoded per step of the streamed body. A multiple of 3, so
/// every chunk but the last encodes without padding.
const CHUNK: usize = 48 * 1024;

/// How an audio file is described to the API (`audio.format` / `audio.codec`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// `audio.format`: wav / mp3 / ogg / spx / amr / aac / m4a.
    pub name: &'static str,
    /// `audio.codec`: `None` (server default, raw) or `Some("opus")`.
    pub codec: Option<&'static str>,
}

const M4A: Format = Format {
    name: "m4a",
    codec: None,
};
const AAC: Format = Format {
    name: "aac",
    codec: None,
};
const MP3: Format = Format {
    name: "mp3",
    codec: None,
};
const WAV: Format = Format {
    name: "wav",
    codec: None,
};
const OGG_OPUS: Format = Format {
    name: "ogg",
    codec: Some("opus"),
};
const AMR: Format = Format {
    name: "amr",
    codec: None,
};
const SPX: Format = Format {
    name: "spx",
    codec: None,
};

/// How to describe a media type (base type, no parameters) to the API, or
/// `None` when the API cannot read it. This is the complete list of types
/// the API accepts (the Go app's `FormatFor` table, verbatim).
pub fn format_for_mime(media_type: &str) -> Option<Format> {
    Some(match media_type.trim().to_ascii_lowercase().as_str() {
        // MP4/AAC: what MediaRecorder / AVFoundation produce and what .m4a
        // files are. Verified: such a recording transcribes as m4a.
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => M4A,
        // Raw ADTS AAC streams.
        "audio/aac" | "audio/x-aac" => AAC,
        "audio/mpeg" | "audio/mp3" => MP3,
        "audio/wav" | "audio/wave" | "audio/x-wav" => WAV,
        // Ogg Opus. The API's only non-PCM codec is opus.
        "audio/ogg" | "audio/opus" => OGG_OPUS,
        "audio/amr" => AMR,
        "audio/speex" | "audio/x-speex" => SPX,
        _ => return None,
    })
}

/// How to describe a file with this extension (without the dot, any case)
/// to the API; the extension counterpart of [`format_for_mime`].
pub fn format_for_extension(ext: &str) -> Option<Format> {
    Some(match ext.to_ascii_lowercase().as_str() {
        "m4a" | "mp4" => M4A,
        "aac" => AAC,
        "mp3" => MP3,
        "wav" | "wave" => WAV,
        "ogg" | "opus" => OGG_OPUS,
        "amr" => AMR,
        "spx" => SPX,
        _ => return None,
    })
}

/// [`format_for_extension`] of a path's extension.
pub fn format_for_path(path: &Path) -> Option<Format> {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(format_for_extension)
}

/// A failed submit or query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AsrError {
    /// The API answered with a failure (or an HTTP failure on the way to it).
    Api {
        http_status: u16,
        /// `X-Api-Status-Code`, `None` when absent.
        code: Option<String>,
        /// `X-Api-Message`, else the start of the body.
        message: String,
    },
    /// No HTTP answer: connection, TLS, timeout, or reading the audio file
    /// mid-upload.
    Network(String),
    /// The audio file's type is not one the API reads.
    UnsupportedFormat(String),
    /// The audio file could not be opened.
    Audio(String),
    /// A "done" answer whose body is not the expected JSON.
    Decode(String),
}

impl AsrError {
    /// Whether trying again later could succeed: the API's own 55xxxxxx
    /// "server busy / internal" family, rate limiting and 5xx without a code,
    /// and anything that never got an HTTP answer. 45xxxxxx and auth failures
    /// mean the request itself is wrong and will stay wrong.
    pub fn is_retryable(&self) -> bool {
        match self {
            AsrError::Api {
                http_status, code, ..
            } => match code {
                Some(c) => c.starts_with("55"),
                None => *http_status >= 500 || *http_status == 429,
            },
            AsrError::Network(_) => true,
            // Go treats any non-API failure as retryable; a truncated or
            // garbled result may well parse on the next poll.
            AsrError::Decode(_) => true,
            AsrError::UnsupportedFormat(_) | AsrError::Audio(_) => false,
        }
    }

    /// The `X-Api-Status-Code` of an API error.
    pub fn code(&self) -> Option<&str> {
        match self {
            AsrError::Api { code, .. } => code.as_deref(),
            _ => None,
        }
    }
}

impl fmt::Display for AsrError {
    /// A message fit to show the user: what went wrong, in Chinese, plus the
    /// API's own code and message.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AsrError::Api {
                http_status,
                code,
                message,
            } => {
                let what = match http_status {
                    401 | 403 => "语音识别鉴权失败（API Key 无效或没有权限）",
                    429 => "语音识别请求过于频繁",
                    _ => "语音识别失败",
                };
                let code = code
                    .as_deref()
                    .map_or_else(|| format!("HTTP {http_status}"), str::to_string);
                if message.is_empty() {
                    write!(f, "{what}：{code}")
                } else {
                    write!(f, "{what}：{code} {message}")
                }
            }
            AsrError::Network(e) => write!(f, "无法连接语音识别服务：{e}"),
            AsrError::UnsupportedFormat(t) => write!(f, "语音识别不支持这种音频格式：{t}"),
            AsrError::Audio(e) => write!(f, "无法读取音频文件：{e}"),
            AsrError::Decode(e) => write!(f, "语音识别结果无法解析：{e}"),
        }
    }
}

impl std::error::Error for AsrError {}

/// One finished transcription.
#[derive(Debug, Clone, PartialEq)]
pub struct Transcript {
    pub utterances: Vec<an_core::Utterance>,
    /// The full text as the API joined it.
    pub text: String,
    /// `audio_info.duration` in ms, when the API reported it.
    pub duration_ms: Option<i64>,
    /// The complete response body, kept so word-level timings and anything
    /// else the API returns are not lost.
    pub raw: serde_json::Value,
}

/// Where a task stands after a query.
#[derive(Debug, Clone, PartialEq)]
pub enum QueryOutcome {
    /// Queued or processing: ask again later.
    Pending,
    /// Finished with a result.
    Done(Transcript),
    /// Finished, but no speech was found: a success with no utterances.
    /// `raw` is the response body (`Null` when it was not JSON).
    Silent { raw: serde_json::Value },
}

/// The Doubao ASR client. Cheap to share between threads by reference.
pub struct Client {
    base_url: String,
    api_key: String,
    agent: ureq::Agent,
}

impl fmt::Debug for Client {
    // Never print the key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// A client for `base_url` (use [`DEFAULT_BASE_URL`] in production).
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        Client {
            base_url: base_url.into(),
            api_key: api_key.into(),
            agent: http::agent(),
        }
    }

    fn post(
        &self,
        path: &str,
        task_id: &str,
        timeout: Duration,
    ) -> ureq::RequestBuilder<ureq::typestate::WithBody> {
        self.agent
            .post(http::join(&self.base_url, path))
            .config()
            .timeout_global(Some(timeout))
            .build()
            .header("Content-Type", "application/json")
            .header("X-Api-Key", &self.api_key)
            .header("X-Api-Resource-Id", RESOURCE_SEED_ASR)
            .header("X-Api-Request-Id", task_id)
    }

    /// Starts a task for the audio file at `audio`. `task_id` (a fresh UUID
    /// per attempt) becomes the id to [`query`](Self::query) with. `hotwords`
    /// (may be empty) are words the recogniser should prefer -- names,
    /// jargon -- a hint, not a guarantee. The format is derived from the
    /// file's extension.
    ///
    /// The body is streamed: the audio is base64-encoded into the request as
    /// it is read, so memory does not grow with the file size.
    pub fn submit(&self, task_id: &str, audio: &Path, hotwords: &[String]) -> Result<(), AsrError> {
        let format = format_for_path(audio).ok_or_else(|| {
            AsrError::UnsupportedFormat(audio.extension().map_or_else(
                || "（无扩展名）".to_string(),
                |e| e.to_string_lossy().into_owned(),
            ))
        })?;
        let file = File::open(audio).map_err(|e| AsrError::Audio(e.to_string()))?;
        let body = SubmitBody::new(file, format, hotwords);

        let res = self
            .post(SUBMIT_PATH, task_id, SUBMIT_TIMEOUT)
            .header("X-Api-Sequence", "-1")
            .send(ureq::SendBody::from_owned_reader(body))
            .map_err(|e| AsrError::Network(e.to_string()))?;
        api_error(res).map(|_| ())
    }

    /// Asks where task `task_id` stands.
    pub fn query(&self, task_id: &str) -> Result<QueryOutcome, AsrError> {
        let res = self
            .post(QUERY_PATH, task_id, QUERY_TIMEOUT)
            .send("{}")
            .map_err(|e| AsrError::Network(e.to_string()))?;
        let (code, mut res) = api_error(res)?;

        match code.as_str() {
            CODE_PROCESSING | CODE_QUEUED => return Ok(QueryOutcome::Pending),
            _ => {}
        }
        let raw = res
            .body_mut()
            .with_config()
            .limit(MAX_RESULT_BYTES)
            .read_to_vec()
            .map_err(|e| AsrError::Network(format!("读取识别结果失败：{e}")))?;
        if code == CODE_SILENT {
            return Ok(QueryOutcome::Silent {
                raw: serde_json::from_slice(&raw).unwrap_or(serde_json::Value::Null),
            });
        }
        parse_result(&raw).map(QueryOutcome::Done)
    }
}

/// Splits a response into success (its status code and the response, when
/// it reports success or a still-running task) or an [`AsrError`].
fn api_error(
    mut res: ureq::http::Response<ureq::Body>,
) -> Result<(String, ureq::http::Response<ureq::Body>), AsrError> {
    let header = |name: &str| {
        res.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let code = header("X-Api-Status-Code");
    let status = res.status().as_u16();
    if status == 200
        && matches!(
            code.as_deref(),
            Some(CODE_OK | CODE_PROCESSING | CODE_QUEUED | CODE_SILENT)
        )
    {
        return Ok((code.unwrap_or_default(), res));
    }
    let message = match header("X-Api-Message") {
        Some(m) => m,
        None => {
            let mut buf = Vec::new();
            let _ = res
                .body_mut()
                .as_reader()
                .take(MAX_ERROR_BODY as u64)
                .read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).trim().to_string()
        }
    };
    Err(AsrError::Api {
        http_status: status,
        code,
        message,
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct QueryResponse {
    audio_info: Option<AudioInfo>,
    #[serde(deserialize_with = "crate::http::nullable")]
    result: QueryResult,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AudioInfo {
    duration: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct QueryResult {
    #[serde(deserialize_with = "crate::http::nullable")]
    text: String,
    #[serde(deserialize_with = "crate::http::nullable")]
    utterances: Vec<RawUtterance>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawUtterance {
    #[serde(deserialize_with = "crate::http::nullable")]
    start_time: i64,
    #[serde(deserialize_with = "crate::http::nullable")]
    end_time: i64,
    #[serde(deserialize_with = "crate::http::nullable")]
    text: String,
    #[serde(deserialize_with = "crate::http::nullable")]
    additions: Additions,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Additions {
    #[serde(deserialize_with = "crate::http::nullable")]
    speaker: String,
}

fn parse_result(raw: &[u8]) -> Result<Transcript, AsrError> {
    let value: serde_json::Value =
        serde_json::from_slice(raw).map_err(|e| AsrError::Decode(e.to_string()))?;
    let qr = QueryResponse::deserialize(&value).map_err(|e| AsrError::Decode(e.to_string()))?;
    Ok(Transcript {
        utterances: qr
            .result
            .utterances
            .into_iter()
            .map(|u| an_core::Utterance {
                start_ms: u.start_time,
                end_ms: u.end_time,
                speaker: u.additions.speaker,
                text: u.text,
            })
            .collect(),
        text: qr.result.text,
        duration_ms: qr.audio_info.and_then(|a| a.duration),
        raw: value,
    })
}

/// The `request` part of the submit body.
fn request_options(hotwords: &[String]) -> serde_json::Value {
    let mut req = json!({
        "model_name": "bigmodel",
        "enable_itn": true,
        "enable_punc": true,
        "enable_speaker_info": true,
        "show_utterances": true,
        "ssd_version": "300",
    });
    if !hotwords.is_empty() {
        // corpus.context is a JSON document serialised into a string (the
        // API's choice). Console-managed tables (boosting_table_id,
        // correct_table_id) are not used.
        let words: Vec<_> = hotwords
            .iter()
            .take(MAX_HOTWORDS)
            .map(|w| json!({ "word": w }))
            .collect();
        let context = json!({ "hotwords": words }).to_string();
        req["corpus"] = json!({ "context": context });
    }
    req
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Audio,
    Suffix,
    Done,
}

/// The submit body as a stream:
/// `{"user":{...},"audio":{<format fields>,"data":"<base64>"},"request":{...}}`
/// where the base64 is produced chunk by chunk while the file is read, so
/// memory stays at a couple of chunks whatever the file size.
struct SubmitBody<R> {
    audio: R,
    phase: Phase,
    /// Bytes ready to hand out, and how many were handed out already.
    out: Vec<u8>,
    pos: usize,
    /// Raw audio waiting to be encoded.
    raw: Vec<u8>,
    suffix: Vec<u8>,
}

impl<R: Read> SubmitBody<R> {
    fn new(audio: R, format: Format, hotwords: &[String]) -> Self {
        let mut head = json!({ "format": format.name });
        if let Some(codec) = format.codec {
            head["codec"] = json!(codec);
        }
        let head = head.to_string();
        // Reopen the audio object to append "data": drop its closing brace.
        let prefix = format!(
            r#"{{"user":{{"uid":"audio-notes"}},"audio":{},"data":""#,
            &head[..head.len() - 1]
        );
        let suffix = format!(r#""}},"request":{}}}"#, request_options(hotwords));
        SubmitBody {
            audio,
            phase: Phase::Audio,
            out: prefix.into_bytes(),
            pos: 0,
            raw: Vec::with_capacity(CHUNK),
            suffix: suffix.into_bytes(),
        }
    }

    /// Produces the next piece of output into `out` (which is drained).
    fn refill(&mut self) -> io::Result<()> {
        self.out.clear();
        self.pos = 0;
        match self.phase {
            Phase::Audio => {
                // Fill a whole chunk (or hit EOF) so only the last chunk can
                // need padding.
                let mut eof = false;
                while self.raw.len() < CHUNK {
                    let start = self.raw.len();
                    self.raw.resize(CHUNK, 0);
                    match self.audio.read(&mut self.raw[start..]) {
                        Ok(0) => {
                            self.raw.truncate(start);
                            eof = true;
                            break;
                        }
                        Ok(n) => self.raw.truncate(start + n),
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                            self.raw.truncate(start)
                        }
                        Err(e) => {
                            self.raw.truncate(start);
                            return Err(e);
                        }
                    }
                }
                let len =
                    base64::encoded_len(self.raw.len(), true).expect("chunk length fits usize");
                self.out.resize(len, 0);
                let n = STANDARD
                    .encode_slice(&self.raw, &mut self.out)
                    .expect("buffer sized by encoded_len");
                self.out.truncate(n);
                self.raw.clear();
                if eof {
                    self.phase = Phase::Suffix;
                }
            }
            Phase::Suffix => {
                self.out = std::mem::take(&mut self.suffix);
                self.phase = Phase::Done;
            }
            Phase::Done => {}
        }
        Ok(())
    }
}

impl<R: Read> Read for SubmitBody<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.pos >= self.out.len() {
            if self.phase == Phase::Done {
                return Ok(0);
            }
            self.refill()?;
        }
        let n = (self.out.len() - self.pos).min(buf.len());
        buf[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::io::Write as _;
    use std::sync::{Arc, Mutex};

    use rand::RngCore as _;

    use super::*;
    use crate::fake_server::{FakeServer, Reply, dead_url};

    const KEY: &str = "fake-asr-key";

    fn client(server: &FakeServer) -> Client {
        Client::new(&server.url, KEY)
    }

    /// Writes `data` to a temp file named `audio.<ext>`.
    fn audio_file(dir: &tempfile::TempDir, ext: &str, data: &[u8]) -> std::path::PathBuf {
        let path = dir.path().join(format!("audio.{ext}"));
        File::create(&path).unwrap().write_all(data).unwrap();
        path
    }

    fn ok() -> Reply {
        Reply::new(200, "{}").header("X-Api-Status-Code", CODE_OK)
    }

    #[test]
    fn submit_streams_inline_audio_and_speaker_options() {
        let mut audio = vec![0u8; 300 * 1024 + 7]; // not a multiple of 3 or of CHUNK
        rand::thread_rng().fill_bytes(&mut audio);
        let dir = tempfile::tempdir().unwrap();
        let path = audio_file(&dir, "m4a", &audio);

        let server = FakeServer::start(|_| ok());
        client(&server).submit("task-1", &path, &[]).unwrap();

        let req = server.last();
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, SUBMIT_PATH);
        for (k, want) in [
            ("X-Api-Key", KEY),
            ("X-Api-Resource-Id", RESOURCE_SEED_ASR),
            ("X-Api-Request-Id", "task-1"),
            ("X-Api-Sequence", "-1"),
            ("Content-Type", "application/json"),
        ] {
            assert_eq!(req.header(k), Some(want), "header {k}");
        }
        // Streamed (chunked), not buffered to compute a length.
        assert_eq!(req.header("Transfer-Encoding"), Some("chunked"));
        let body = req.json();
        let data = STANDARD
            .decode(body["audio"]["data"].as_str().unwrap())
            .unwrap();
        assert!(
            data == audio,
            "decoded audio differs from the file ({} vs {} bytes)",
            data.len(),
            audio.len()
        );
        assert_eq!(body["audio"]["format"], "m4a");
        assert!(body["audio"].get("codec").is_none());
        assert_eq!(body["user"]["uid"], "audio-notes");
        let r = &body["request"];
        assert_eq!(r["enable_speaker_info"], true);
        assert_eq!(r["show_utterances"], true);
        assert_eq!(r["ssd_version"], "300");
        assert_eq!(r["model_name"], "bigmodel");
        assert_eq!(r["enable_itn"], true);
        assert_eq!(r["enable_punc"], true);
        assert!(r.get("language").is_none(), "language must stay unset: {r}");
        assert!(
            r.get("corpus").is_none(),
            "no hotwords must send no corpus: {r}"
        );
    }

    #[test]
    fn submit_format_follows_file_type() {
        let dir = tempfile::tempdir().unwrap();
        let server = FakeServer::start(|_| ok());
        let c = client(&server);
        for (ext, format, codec) in [
            ("ogg", "ogg", Some("opus")),
            ("opus", "ogg", Some("opus")),
            ("mp3", "mp3", None),
            ("WAV", "wav", None),
        ] {
            c.submit("t", &audio_file(&dir, ext, b"x"), &[]).unwrap();
            let audio = &server.last().json()["audio"];
            assert_eq!(audio["format"], format, "{ext}");
            assert_eq!(audio["codec"].as_str(), codec, "{ext}");
        }
    }

    /// Hotwords travel as corpus.context: a JSON document serialised into a
    /// string, capped at MAX_HOTWORDS.
    #[test]
    fn submit_sends_hotwords_as_json_string() {
        let dir = tempfile::tempdir().unwrap();
        let path = audio_file(&dir, "m4a", b"x");
        let server = FakeServer::start(|_| ok());
        let c = client(&server);

        c.submit("a", &path, &["鲲穹".to_string(), "Fluxora".to_string()])
            .unwrap();
        let context = server.last().json()["request"]["corpus"]["context"]
            .as_str()
            .unwrap()
            .to_string();
        let parsed: serde_json::Value = serde_json::from_str(&context).unwrap();
        assert_eq!(
            parsed,
            json!({ "hotwords": [{ "word": "鲲穹" }, { "word": "Fluxora" }] })
        );

        let many: Vec<String> = (0..MAX_HOTWORDS + 10).map(|i| format!("w{i}")).collect();
        c.submit("b", &path, &many).unwrap();
        let context = server.last().json()["request"]["corpus"]["context"]
            .as_str()
            .unwrap()
            .to_string();
        let parsed: serde_json::Value = serde_json::from_str(&context).unwrap();
        assert_eq!(parsed["hotwords"].as_array().unwrap().len(), MAX_HOTWORDS);
    }

    #[test]
    fn submit_errors_and_retryability() {
        let cases: [(u16, Option<&str>, &str, bool); 8] = [
            (
                403,
                Some("45000030"),
                "requested resource not granted",
                false,
            ),
            (401, Some("45000010"), "invalid api key", false),
            (401, None, "", false),
            (200, Some("45000151"), "bad format", false),
            (200, Some("55000031"), "busy", true),
            (502, None, "", true),
            (429, None, "slow down", true),
            (400, None, "bad request", false),
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = audio_file(&dir, "m4a", b"x");
        for (status, code, msg, retryable) in cases {
            let server = FakeServer::start(move |_| {
                let mut r = Reply::new(status, "");
                if let Some(code) = code {
                    r = r.header("X-Api-Status-Code", code);
                }
                if !msg.is_empty() {
                    r = r.header("X-Api-Message", msg);
                }
                r
            });
            let err = client(&server).submit("r", &path, &[]).unwrap_err();
            assert_eq!(err.code(), code, "{status}/{code:?}: {err:?}");
            assert_eq!(err.is_retryable(), retryable, "{status}/{code:?}: {err:?}");
            let shown = err.to_string();
            assert!(
                shown.contains(msg),
                "{shown:?} should include the API message {msg:?}"
            );
            if let Some(code) = code {
                assert!(shown.contains(code), "{shown:?} should include {code}");
            }
            if status == 401 || status == 403 {
                assert!(
                    shown.contains("API Key"),
                    "{shown:?} should say the key is the problem"
                );
            }
            assert!(!shown.contains(KEY) && !format!("{err:?}").contains(KEY));
        }
    }

    #[test]
    fn error_message_falls_back_to_body() {
        let dir = tempfile::tempdir().unwrap();
        let path = audio_file(&dir, "m4a", b"x");
        let server = FakeServer::start(|_| Reply::new(500, "  upstream exploded  "));
        let err = client(&server).submit("r", &path, &[]).unwrap_err();
        assert_eq!(
            err,
            AsrError::Api {
                http_status: 500,
                code: None,
                message: "upstream exploded".into()
            }
        );
        assert!(err.is_retryable());
    }

    #[test]
    fn network_errors_are_retryable() {
        let dir = tempfile::tempdir().unwrap();
        let path = audio_file(&dir, "m4a", b"x");
        let c = Client::new(dead_url(), KEY);
        let err = c.submit("r", &path, &[]).unwrap_err();
        assert!(
            matches!(err, AsrError::Network(_)) && err.is_retryable(),
            "{err:?}"
        );
        let err = c.query("r").unwrap_err();
        assert!(
            matches!(err, AsrError::Network(_)) && err.is_retryable(),
            "{err:?}"
        );
    }

    #[test]
    fn unreadable_or_unsupported_audio_is_permanent_and_sends_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let server = FakeServer::start(|_| ok());
        let c = client(&server);

        let err = c
            .submit("r", &audio_file(&dir, "webm", b"x"), &[])
            .unwrap_err();
        assert!(
            matches!(err, AsrError::UnsupportedFormat(ref e) if e == "webm") && !err.is_retryable(),
            "{err:?}"
        );
        let err = c
            .submit("r", &dir.path().join("missing.m4a"), &[])
            .unwrap_err();
        assert!(
            matches!(err, AsrError::Audio(_)) && !err.is_retryable(),
            "{err:?}"
        );
        assert!(server.received().is_empty());
    }

    #[test]
    fn query_states() {
        let body = r#"{"audio_info":{"duration":6312},"result":{"text":"你好。再见。","utterances":[
            {"start_time":480,"end_time":1200,"text":"你好。","additions":{"speaker":"1"},"words":[{"text":"你"}]},
            {"start_time":1500,"end_time":2200,"text":"再见。","additions":{"speaker":"2"}}]}}"#;
        let code = Arc::new(Mutex::new(CODE_PROCESSING));
        let server = {
            let code = Arc::clone(&code);
            FakeServer::start(move |_| {
                let code = *code.lock().unwrap();
                let reply = match code {
                    CODE_OK => Reply::new(200, body),
                    CODE_SILENT => Reply::new(200, "{}"),
                    _ => Reply::new(200, ""),
                };
                reply.header("X-Api-Status-Code", code)
            })
        };
        let c = client(&server);

        for pending in [CODE_PROCESSING, CODE_QUEUED] {
            *code.lock().unwrap() = pending;
            assert_eq!(
                c.query("task-9").unwrap(),
                QueryOutcome::Pending,
                "{pending}"
            );
        }
        let req = server.last();
        assert_eq!(req.path, QUERY_PATH);
        assert_eq!(req.header("X-Api-Request-Id"), Some("task-9"));
        assert_eq!(req.header("X-Api-Key"), Some(KEY));
        assert_eq!(req.header("X-Api-Resource-Id"), Some(RESOURCE_SEED_ASR));
        assert_eq!(req.body, b"{}");

        *code.lock().unwrap() = CODE_SILENT;
        assert_eq!(
            c.query("task-9").unwrap(),
            QueryOutcome::Silent { raw: json!({}) }
        );

        *code.lock().unwrap() = CODE_OK;
        let QueryOutcome::Done(t) = c.query("task-9").unwrap() else {
            panic!("not done")
        };
        let u = |start_ms, end_ms, speaker: &str, text: &str| an_core::Utterance {
            start_ms,
            end_ms,
            speaker: speaker.into(),
            text: text.into(),
        };
        assert_eq!(
            t.utterances,
            vec![u(480, 1200, "1", "你好。"), u(1500, 2200, "2", "再见。")]
        );
        assert_eq!(t.text, "你好。再见。");
        assert_eq!(t.duration_ms, Some(6312));
        assert_eq!(
            t.raw["result"]["utterances"][0]["words"][0]["text"], "你",
            "raw keeps everything"
        );
    }

    #[test]
    fn query_errors() {
        for (code, retryable) in [("45000001", false), ("55000000", true)] {
            let server = FakeServer::start(move |_| {
                Reply::new(200, "")
                    .header("X-Api-Status-Code", code)
                    .header("X-Api-Message", "nope")
            });
            let err = client(&server).query("t").unwrap_err();
            assert_eq!(err.code(), Some(code));
            assert_eq!(err.is_retryable(), retryable, "{code}");
        }
        // Done, but the body is not the result JSON.
        let server =
            FakeServer::start(|_| Reply::new(200, "not json").header("X-Api-Status-Code", CODE_OK));
        let err = client(&server).query("t").unwrap_err();
        assert!(matches!(err, AsrError::Decode(_)), "{err:?}");
    }

    #[test]
    fn query_done_tolerates_missing_and_null_fields() {
        let server = FakeServer::start(|_| {
            Reply::new(200, r#"{"result":{"text":null,"utterances":[{"start_time":1,"end_time":2,"text":"嗯"}]}}"#)
                .header("X-Api-Status-Code", CODE_OK)
        });
        let QueryOutcome::Done(t) = client(&server).query("t").unwrap() else {
            panic!("not done")
        };
        assert_eq!(t.text, "");
        assert_eq!(t.duration_ms, None);
        assert_eq!(
            t.utterances,
            vec![an_core::Utterance {
                start_ms: 1,
                end_ms: 2,
                speaker: String::new(),
                text: "嗯".into()
            }]
        );
    }

    /// The streamed body is exactly the JSON document, at every size around
    /// the chunk and padding boundaries, whatever the reader's buffer size.
    #[test]
    fn submit_body_is_exact_at_boundaries() {
        for len in [
            0,
            1,
            2,
            3,
            4,
            CHUNK - 1,
            CHUNK,
            CHUNK + 1,
            CHUNK + 2,
            3 * CHUNK + 2,
        ] {
            let audio: Vec<u8> = (0..len).map(|i| (i * 7 % 251) as u8).collect();
            for buf_len in [1, 7, 64 * 1024] {
                let mut body = SubmitBody::new(Cursor::new(&audio), OGG_OPUS, &["词".to_string()]);
                let mut out = Vec::new();
                let mut buf = vec![0u8; buf_len];
                loop {
                    let n = body.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    out.extend_from_slice(&buf[..n]);
                }
                let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
                assert_eq!(
                    v["audio"]["data"].as_str().unwrap(),
                    STANDARD.encode(&audio),
                    "len {len} buf {buf_len}"
                );
                assert_eq!(v["audio"]["codec"], "opus");
                assert_eq!(v["request"], request_options(&["词".to_string()]));
            }
        }
    }

    /// A read error from the audio surfaces as an I/O error (the upload
    /// fails) rather than a silently truncated body.
    #[test]
    fn submit_body_propagates_read_errors() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("disk gone"))
            }
        }
        let mut body = SubmitBody::new(Broken, M4A, &[]);
        let mut out = Vec::new();
        assert!(body.read_to_end(&mut out).is_err());
    }

    #[test]
    fn format_tables() {
        for (mt, want) in [
            ("audio/mp4", "m4a"),
            ("audio/aac", "aac"),
            ("audio/mpeg", "mp3"),
            ("audio/wav", "wav"),
            ("audio/ogg", "ogg"),
            ("Audio/X-M4A", "m4a"),
        ] {
            assert_eq!(format_for_mime(mt).map(|f| f.name), Some(want), "{mt}");
        }
        for mt in ["audio/webm", "audio/flac", "video/mp4", "text/html"] {
            assert_eq!(format_for_mime(mt), None, "{mt}");
        }
        assert_eq!(format_for_mime("audio/opus"), Some(OGG_OPUS));
        for (ext, want) in [
            ("m4a", "m4a"),
            ("MP4", "m4a"),
            ("aac", "aac"),
            ("mp3", "mp3"),
            ("wav", "wav"),
            ("ogg", "ogg"),
            ("amr", "amr"),
            ("spx", "spx"),
        ] {
            assert_eq!(
                format_for_extension(ext).map(|f| f.name),
                Some(want),
                "{ext}"
            );
        }
        for ext in ["webm", "flac", "caf", ""] {
            assert_eq!(format_for_extension(ext), None, "{ext}");
        }
        assert_eq!(format_for_path(Path::new("/x/audio.m4a")), Some(M4A));
        assert_eq!(format_for_path(Path::new("/x/audio")), None);
    }

    #[test]
    fn debug_hides_the_key() {
        let c = Client::new("http://x", KEY);
        assert!(!format!("{c:?}").contains(KEY));
    }
}
