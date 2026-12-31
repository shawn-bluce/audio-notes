//! DeepSeek client used to summarize transcripts. Ported from the Go app's
//! `internal/llm` (semantic search was cut).
//!
//! It speaks DeepSeek's Responses API (`POST {base}/responses`, the OpenAI
//! Responses shape). Checked against the live API:
//!
//! - Base URL `https://api.deepseek.com` (the docs page leaves it out; `/v1`
//!   also works), auth `Authorization: Bearer <key>`.
//! - The API is stateless: every call carries the whole transcript.
//! - `text.format` json_schema is honoured, so the summary and title come
//!   back as one JSON object in the message's `output_text`, not prose.
//! - `reasoning.effort` sets how much the model thinks first. On a 3-minute,
//!   3-speaker meeting "none" took ~8 s and "low" ~15 s with twice the output
//!   tokens, but "low" caught subtler things worth the user's attention, so
//!   it is the default.

mod prompt;

use std::fmt;
use std::io::Read;
use std::time::Duration;

use an_core::SummaryTemplate;
use an_core::api::{DEFAULT_EFFORT, DEFAULT_MODEL, EFFORTS};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::http;

/// Production endpoint.
pub const DEFAULT_BASE_URL: &str = "https://api.deepseek.com";
/// Bounds one answer, reasoning included. A 3-minute meeting took ~2.5k
/// tokens with effort "low"; the headroom is for recordings of several hours
/// with effort "max". Only what is written costs money, not the limit.
const MAX_OUTPUT_TOKENS: u32 = 65536;
/// Bounds what is read back; a summary is a few KB.
const MAX_RESPONSE_BYTES: u64 = 4 << 20;
/// Upper bound for one summarize call: time for a very long answer. Giving
/// up early means paying for it again.
const CALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// `incomplete_details.reason` of an answer that got too long.
const TOO_LONG: &str = "max_output_tokens";
/// Name of the json_schema in `text.format`.
const SCHEMA_NAME: &str = "audio_note_summary";

/// The JSON schema the answer is constrained to: the Go app's, plus
/// `headings` and the to-dos' `at` (see [`prompt::LAYOUT`]).
fn summary_schema() -> Value {
    let string_array = json!({ "type": "array", "items": { "type": "string" } });
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["title", "summary", "headings", "key_points", "conclusions", "action_items", "attention"],
        "properties": {
            "title": { "type": "string" },
            "summary": { "type": "string" },
            "headings": string_array,
            "key_points": string_array,
            "conclusions": string_array,
            "action_items": { "type": "array", "items": {
                "type": "object",
                "additionalProperties": false,
                "required": ["task", "owner", "due", "mine", "at"],
                "properties": {
                    "task": { "type": "string" },
                    "owner": { "type": "string" },
                    "due": { "type": "string" },
                    "mine": { "type": "boolean" },
                    "at": { "type": "string" },
                },
            }},
            "attention": string_array,
        },
    })
}

/// A failed summarize call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmError {
    /// The API answered with a non-200 status.
    Api {
        http_status: u16,
        /// The API's `error.message`, else the start of the body.
        message: String,
    },
    /// No HTTP answer: connection, TLS, timeout.
    Network(String),
    /// The response (200) is not the expected Responses API JSON.
    BadResponse(String),
    /// The response status is "failed" with an error.
    Failed { code: String, message: String },
    /// The response status is "incomplete" (e.g. `max_output_tokens`).
    Incomplete { reason: String },
    /// Any other response status.
    UnexpectedStatus(String),
    /// The answer is not the requested JSON, or lacks a title or summary.
    BadAnswer(String),
}

impl LlmError {
    /// Whether trying again later could succeed. API errors: rate limits
    /// (429) and server errors (5xx) only; other 4xx (bad key, bad request,
    /// no balance) stay wrong, and an answer that got too long would again.
    /// Everything that is not an API error --
    /// network, and also a failed / incomplete / malformed answer -- is
    /// retryable, as in the Go app: the model is not deterministic.
    pub fn is_retryable(&self) -> bool {
        match self {
            LlmError::Api { http_status, .. } => *http_status == 429 || *http_status >= 500,
            LlmError::Incomplete { reason } => reason != TOO_LONG,
            _ => true,
        }
    }
}

impl fmt::Display for LlmError {
    /// A message fit to show the user, including the API's own message.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LlmError::Api {
                http_status,
                message,
            } => {
                let what = match http_status {
                    401 => "DeepSeek 鉴权失败（API Key 无效）",
                    402 => "DeepSeek 账户余额不足",
                    429 => "DeepSeek 请求过于频繁",
                    s if *s >= 500 => "DeepSeek 服务暂时不可用",
                    _ => "DeepSeek 请求失败",
                };
                if message.is_empty() {
                    write!(f, "{what}：HTTP {http_status}")
                } else {
                    write!(f, "{what}：HTTP {http_status} {message}")
                }
            }
            LlmError::Network(e) => write!(f, "无法连接 DeepSeek：{e}"),
            LlmError::BadResponse(e) => write!(f, "DeepSeek 的响应无法解析：{e}"),
            LlmError::Failed { code, message } => write!(f, "DeepSeek 生成失败：{code} {message}"),
            LlmError::Incomplete { reason } if reason == TOO_LONG => write!(
                f,
                "思考和总结加起来超过了长度上限，没有写完。可以在设置里降低“推理强度”再重试"
            ),
            LlmError::Incomplete { reason } => write!(f, "DeepSeek 的回答不完整（{reason}）"),
            LlmError::UnexpectedStatus(s) => write!(f, "DeepSeek 返回了未知状态 {s:?}"),
            LlmError::BadAnswer(e) => write!(f, "DeepSeek 的回答不符合要求：{e}"),
        }
    }
}

impl std::error::Error for LlmError {}

/// What one summarization produced.
#[derive(Debug, Clone, PartialEq)]
pub struct SummaryOutcome {
    pub summary: an_core::Summary,
    /// The model that wrote it, as the response reports it.
    pub model: String,
    /// The API's full response, kept verbatim.
    pub raw: Value,
}

/// The DeepSeek client. Cheap to share between threads by reference.
pub struct Client {
    base_url: String,
    api_key: String,
    model: String,
    effort: String,
    agent: ureq::Agent,
}

impl fmt::Debug for Client {
    // Never print the key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// A client for `base_url` (use [`DEFAULT_BASE_URL`] in production). An
    /// empty `model` falls back to [`DEFAULT_MODEL`]; an empty or unknown
    /// `effort` falls back to [`DEFAULT_EFFORT`] rather than failing every
    /// summary on a bad setting.
    pub fn new(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        model: &str,
        effort: &str,
    ) -> Self {
        let model = model.trim();
        let effort = effort.trim();
        Client {
            base_url: base_url.into(),
            api_key: api_key.into(),
            model: if model.is_empty() {
                DEFAULT_MODEL
            } else {
                model
            }
            .to_string(),
            effort: if EFFORTS.contains(&effort) {
                effort
            } else {
                DEFAULT_EFFORT
            }
            .to_string(),
            agent: http::agent(),
        }
    }

    /// The model requested.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The `reasoning.effort` requested.
    pub fn effort(&self) -> &str {
        &self.effort
    }

    /// Asks the model for a note on `input` (the recording facts and
    /// "[m:ss] 说话人: text" lines built by `an_core`'s summary input),
    /// written as `template` prescribes. Every template shares one schema.
    pub fn summarize(
        &self,
        template: SummaryTemplate,
        input: &str,
    ) -> Result<SummaryOutcome, LlmError> {
        let (text, model, raw) = self.respond(
            &prompt::instructions(template),
            input,
            SCHEMA_NAME,
            summary_schema(),
        )?;
        let bad = |e: serde_json::Error| LlmError::BadAnswer(format!("回答不是要求的 JSON（{e}）"));
        let mut answer: Value = serde_json::from_str(&text).map_err(bad)?;
        // A null list counts as a missing one.
        if let Some(obj) = answer.as_object_mut() {
            obj.retain(|_, v| !v.is_null());
        }
        let mut summary: an_core::Summary = serde_json::from_value(answer).map_err(bad)?;
        summary.title = summary.title.trim().to_string();
        summary.summary = summary.summary.trim().to_string();
        if summary.title.is_empty() || summary.summary.is_empty() {
            return Err(LlmError::BadAnswer("标题或正文为空".to_string()));
        }
        // Missing lists are already empty (an_core::Summary is serde(default)).
        Ok(SummaryOutcome {
            summary,
            model,
            raw,
        })
    }

    /// Makes one Responses API call whose answer is constrained to `schema`,
    /// and returns the answer's JSON text, the model that wrote it and the
    /// raw response.
    fn respond(
        &self,
        instructions: &str,
        input: &str,
        schema_name: &str,
        schema: Value,
    ) -> Result<(String, String, Value), LlmError> {
        let body = json!({
            "model": self.model,
            "instructions": instructions,
            "input": input,
            "reasoning": { "effort": self.effort },
            "max_output_tokens": MAX_OUTPUT_TOKENS,
            "text": { "format": { "type": "json_schema", "name": schema_name, "schema": schema } },
        });
        let mut res = self
            .agent
            .post(http::join(&self.base_url, "/responses"))
            .config()
            .timeout_global(Some(CALL_TIMEOUT))
            .build()
            .header("Content-Type", "application/json")
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send(body.to_string())
            .map_err(|e| LlmError::Network(e.to_string()))?;

        let status = res.status().as_u16();
        let mut raw = Vec::new();
        res.body_mut()
            .as_reader()
            .take(MAX_RESPONSE_BYTES)
            .read_to_end(&mut raw)
            .map_err(|e| LlmError::Network(format!("读取响应失败：{e}")))?;
        if status != 200 {
            return Err(LlmError::Api {
                http_status: status,
                message: error_message(&raw),
            });
        }

        let raw: Value =
            serde_json::from_slice(&raw).map_err(|e| LlmError::BadResponse(e.to_string()))?;
        let rb =
            ResponseBody::deserialize(&raw).map_err(|e| LlmError::BadResponse(e.to_string()))?;
        if rb.status != "completed" {
            if let Some(e) = rb.error {
                return Err(LlmError::Failed {
                    code: e.code,
                    message: e.message,
                });
            }
            if let Some(d) = rb.incomplete_details {
                return Err(LlmError::Incomplete { reason: d.reason });
            }
            return Err(LlmError::UnexpectedStatus(rb.status));
        }
        let text: String = rb
            .output
            .iter()
            .filter(|o| o.kind == "message")
            .flat_map(|o| &o.content)
            .filter(|c| c.kind == "output_text")
            .map(|c| c.text.as_str())
            .collect();
        // The response normally names the model; fall back to the requested
        // one so the summary can always say what produced it.
        let model = if rb.model.is_empty() {
            self.model.clone()
        } else {
            rb.model
        };
        Ok((text, model, raw))
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ResponseBody {
    #[serde(deserialize_with = "crate::http::nullable")]
    model: String,
    #[serde(deserialize_with = "crate::http::nullable")]
    status: String,
    error: Option<ResponseError>,
    incomplete_details: Option<IncompleteDetails>,
    #[serde(deserialize_with = "crate::http::nullable")]
    output: Vec<OutputItem>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ResponseError {
    #[serde(deserialize_with = "crate::http::nullable")]
    code: String,
    #[serde(deserialize_with = "crate::http::nullable")]
    message: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct IncompleteDetails {
    #[serde(deserialize_with = "crate::http::nullable")]
    reason: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OutputItem {
    #[serde(rename = "type", deserialize_with = "crate::http::nullable")]
    kind: String,
    #[serde(deserialize_with = "crate::http::nullable")]
    content: Vec<ContentPart>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ContentPart {
    #[serde(rename = "type", deserialize_with = "crate::http::nullable")]
    kind: String,
    #[serde(deserialize_with = "crate::http::nullable")]
    text: String,
}

/// Pulls a readable message out of an error body, which is usually
/// `{"error":{"message":...}}` but may be anything.
fn error_message(raw: &[u8]) -> String {
    #[derive(Deserialize)]
    struct Body {
        error: Inner,
    }
    #[derive(Deserialize)]
    struct Inner {
        message: String,
    }
    if let Ok(b) = serde_json::from_slice::<Body>(raw)
        && !b.error.message.is_empty()
    {
        return b.error.message;
    }
    let msg = String::from_utf8_lossy(raw);
    http::truncate(msg.trim(), 300).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_server::{FakeServer, Reply, dead_url};

    const KEY: &str = "sk-fake-test";

    fn client(server: &FakeServer) -> Client {
        Client::new(&server.url, KEY, "", "")
    }

    /// Wraps a JSON text in a Responses API envelope.
    fn answer(status: &str, text: &str) -> String {
        json!({
            "model": "deepseek-flash", "status": status,
            "output": [
                { "type": "reasoning", "content": [{ "type": "reasoning_text", "text": "thinking" }] },
                { "type": "message", "content": [{ "type": "output_text", "text": text }] },
            ],
        })
        .to_string()
    }

    #[test]
    fn summarize_request_and_parse() {
        let server = FakeServer::start(|_| {
            Reply::new(
                200,
                answer(
                    "completed",
                    r#"{"title":"  问候  ","summary":"打招呼。","headings":["开场"],"key_points":["你好"],"conclusions":["要打招呼"],
                    "action_items":[{"task":"回复","owner":"你","due":"明天（11 月 3 日）","mine":true,"at":"0:00"}]}"#,
                ),
            )
        });
        let out = client(&server)
            .summarize(SummaryTemplate::Meeting, "[0:00] 说话人 1: 你好")
            .unwrap();

        let req = server.last();
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/responses");
        assert_eq!(
            req.header("Authorization"),
            Some(format!("Bearer {KEY}").as_str())
        );
        assert_eq!(req.header("Content-Type"), Some("application/json"));
        let body = req.json();
        assert_eq!(body["model"], DEFAULT_MODEL);
        assert_eq!(body["input"], "[0:00] 说话人 1: 你好");
        let instructions = body["instructions"].as_str().unwrap();
        assert!(instructions.starts_with(prompt::INSTRUCTIONS));
        assert!(instructions.contains(prompt::LAYOUT));
        assert!(instructions.ends_with(prompt::HOTWORDS));
        assert_eq!(body["reasoning"]["effort"], DEFAULT_EFFORT);
        assert_eq!(body["max_output_tokens"], MAX_OUTPUT_TOKENS);
        let format = &body["text"]["format"];
        assert_eq!(format["type"], "json_schema");
        assert_eq!(format["name"], SCHEMA_NAME);
        assert_eq!(format["schema"], summary_schema());

        let s = &out.summary;
        assert_eq!(s.title, "问候", "title is trimmed");
        assert_eq!(s.summary, "打招呼。");
        assert_eq!(s.sections(), [(Some("开场"), "打招呼。")]);
        assert_eq!(s.key_points, vec!["你好"]);
        assert_eq!(s.conclusions, vec!["要打招呼"]);
        assert!(
            s.attention.is_empty(),
            "omitted by the model: still an empty list"
        );
        assert_eq!(
            s.action_items,
            vec![an_core::ActionItem {
                task: "回复".into(),
                owner: "你".into(),
                due: "明天（11 月 3 日）".into(),
                mine: true,
                at: "0:00".into(),
            }]
        );
        assert_eq!(out.model, "deepseek-flash");
        assert_eq!(
            out.raw["output"][0]["type"], "reasoning",
            "raw is the whole response"
        );
    }

    #[test]
    fn missing_and_null_lists_are_empty() {
        let server = FakeServer::start(|_| {
            Reply::new(
                200,
                answer(
                    "completed",
                    r#"{"title":"t","summary":"s","key_points":null}"#,
                ),
            )
        });
        let out = client(&server)
            .summarize(SummaryTemplate::Meeting, "x")
            .unwrap();
        let s = out.summary;
        assert!(
            s.key_points.is_empty()
                && s.conclusions.is_empty()
                && s.action_items.is_empty()
                && s.attention.is_empty()
        );
    }

    #[test]
    fn model_and_effort_are_sent_and_model_falls_back() {
        // No "model" in the response: the requested one is reported.
        let server = FakeServer::start(|_| {
            let mut v: Value =
                serde_json::from_str(&answer("completed", r#"{"title":"t","summary":"s"}"#))
                    .unwrap();
            v.as_object_mut().unwrap().remove("model");
            Reply::new(200, v.to_string())
        });
        let c = Client::new(format!("{}/", server.url), KEY, "deepseek-v4-pro", "none");
        let out = c.summarize(SummaryTemplate::Meeting, "x").unwrap();
        let body = server.last().json();
        assert_eq!(
            server.last().path,
            "/responses",
            "trailing slash on the base is tolerated"
        );
        assert_eq!(body["model"], "deepseek-v4-pro");
        assert_eq!(body["reasoning"]["effort"], "none");
        assert_eq!(out.model, "deepseek-v4-pro");
    }

    #[test]
    fn summarize_failures() {
        let cases: Vec<(&str, u16, String, bool, &str)> = vec![
            (
                "bad key",
                401,
                r#"{"error":{"message":"Authentication Fails"}}"#.into(),
                false,
                "Authentication Fails",
            ),
            (
                "no balance",
                402,
                r#"{"error":{"message":"Insufficient Balance"}}"#.into(),
                false,
                "Insufficient Balance",
            ),
            (
                "bad request",
                400,
                r#"{"error":{"message":"Invalid model"}}"#.into(),
                false,
                "Invalid model",
            ),
            (
                "rate limited",
                429,
                r#"{"error":{"message":"slow down"}}"#.into(),
                true,
                "slow down",
            ),
            ("server error", 503, "oops".into(), true, "oops"),
            (
                "incomplete",
                200,
                r#"{"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"}}"#
                    .into(),
                false,
                "推理强度",
            ),
            (
                "stopped",
                200,
                r#"{"status":"incomplete","incomplete_details":{"reason":"other"}}"#.into(),
                true,
                "other",
            ),
            (
                "failed + error",
                200,
                r#"{"status":"failed","error":{"code":"x","message":"boom"}}"#.into(),
                true,
                "boom",
            ),
            (
                "odd status",
                200,
                r#"{"status":"queued"}"#.into(),
                true,
                "queued",
            ),
            ("not json body", 200, "<html>".into(), true, "无法解析"),
            (
                "not json text",
                200,
                answer("completed", "not json"),
                true,
                "不是要求的 JSON",
            ),
            (
                "empty title",
                200,
                answer(
                    "completed",
                    r#"{"title":"","summary":"x","key_points":[],"action_items":[]}"#,
                ),
                true,
                "标题或正文为空",
            ),
            (
                "no message",
                200,
                json!({"status":"completed","output":[]}).to_string(),
                true,
                "不是要求的 JSON",
            ),
        ];
        for (name, status, body, retryable, contains) in cases {
            let server = FakeServer::start(move |_| Reply::new(status, body.clone()));
            let err = client(&server)
                .summarize(SummaryTemplate::Meeting, "x")
                .unwrap_err();
            let shown = err.to_string();
            assert!(
                shown.contains(contains),
                "{name}: {shown:?} should mention {contains:?}"
            );
            assert_eq!(err.is_retryable(), retryable, "{name}: {err:?}");
            assert!(
                !shown.contains(KEY) && !format!("{err:?}").contains(KEY),
                "{name}"
            );
        }
    }

    #[test]
    fn auth_failure_says_the_key_is_wrong() {
        let server = FakeServer::start(|_| {
            Reply::new(401, r#"{"error":{"message":"Authentication Fails"}}"#)
        });
        let err = client(&server)
            .summarize(SummaryTemplate::Meeting, "x")
            .unwrap_err();
        assert_eq!(
            err,
            LlmError::Api {
                http_status: 401,
                message: "Authentication Fails".into()
            }
        );
        assert!(err.to_string().contains("API Key"));
    }

    #[test]
    fn network_error_is_retryable() {
        let err = Client::new(dead_url(), KEY, "", "")
            .summarize(SummaryTemplate::Meeting, "x")
            .unwrap_err();
        assert!(
            matches!(err, LlmError::Network(_)) && err.is_retryable(),
            "{err:?}"
        );
    }

    #[test]
    fn new_defaults_and_effort() {
        let c = Client::new(DEFAULT_BASE_URL, "k", "", "");
        assert_eq!((c.model(), c.effort()), (DEFAULT_MODEL, DEFAULT_EFFORT));
        let c = Client::new(DEFAULT_BASE_URL, "k", "deepseek-v4-pro", "max");
        assert_eq!((c.model(), c.effort()), ("deepseek-v4-pro", "max"));
        let c = Client::new(DEFAULT_BASE_URL, "k", "", "medium");
        assert_eq!(c.effort(), DEFAULT_EFFORT, "an unknown effort falls back");
    }

    #[test]
    fn prompt_is_the_go_prompt() {
        let p = prompt::INSTRUCTIONS;
        assert!(p.starts_with(r#"你是"我"的私人助理。"#));
        assert!(p.ends_with(r#"只写转写稿里有依据的内容；信息不明确时写"未明确"，不要猜测。"#));
        for needle in [
            "<<< 和 >>>",
            "用第二人称\"你\"称呼读者",
            "summary：写给读者的详尽概述",
            "attention：最值得你关注的事",
        ] {
            assert!(p.contains(needle), "{needle}");
        }
        assert_eq!(p.chars().count(), 1488);
    }

    #[test]
    fn template_selects_the_instructions_and_keeps_the_schema() {
        let server = FakeServer::start(|_| {
            Reply::new(200, answer("completed", r#"{"title":"t","summary":"s"}"#))
        });
        let c = client(&server);
        c.summarize(SummaryTemplate::Meeting, "x").unwrap();
        let meeting = server.last().json();
        assert_eq!(
            meeting["instructions"],
            prompt::instructions(SummaryTemplate::Meeting)
        );
        c.summarize(SummaryTemplate::Interview, "x").unwrap();
        let interview = server.last().json();
        assert_eq!(
            interview["instructions"],
            prompt::instructions(SummaryTemplate::Interview)
        );
        assert_eq!(interview["text"]["format"], meeting["text"]["format"]);
        assert_eq!(interview["text"]["format"]["schema"], summary_schema());
    }

    #[test]
    fn template_prompts_keep_the_shared_rules() {
        let all: Vec<String> = SummaryTemplate::ALL
            .iter()
            .map(|t| prompt::instructions(*t))
            .collect();
        assert!(
            all[0].starts_with(prompt::INSTRUCTIONS),
            "Meeting starts with the Go prompt"
        );
        for (i, p) in all.iter().enumerate() {
            for needle in [
                r#"你是"我"的私人助理。"#,
                "<<< 和 >>>",
                "用第二人称\"你\"称呼读者",
                "不要用\"我\"指代读者",
                "在括号里补上具体日期",
                "用转写稿的语言输出",
                r#"只写转写稿里有依据的内容；信息不明确时写"未明确"，不要猜测。"#,
            ] {
                assert!(p.contains(needle), "template {i}: {needle}");
            }
            for field in [
                "title：",
                "summary：",
                "key_points：",
                "conclusions：",
                "action_items：",
                "attention：",
                "headings：",
                " at：",
            ] {
                assert!(p.contains(field), "template {i}: {field}");
            }
            for q in &all[i + 1..] {
                assert_ne!(p, q);
            }
        }
    }

    #[test]
    fn debug_hides_the_key() {
        let c = Client::new("http://x", KEY, "", "");
        assert!(!format!("{c:?}").contains(KEY));
    }
}
