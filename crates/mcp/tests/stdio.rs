//! Starts the real program and talks MCP to it, like an AI tool does.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{Local, NaiveDate, TimeZone};
use rmcp::model::{CallToolRequestParams, ClientConfig, ProtocolVersion};
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{ClientLifecycleMode, ClientServiceExt, RoleClient};
use serde_json::{Value, json};

const BUDGET: &str = "20261101-090000-aaaaaa";
const MEMO: &str = "20261105-090000-bbbbbb";
const FAILED: &str = "20261107-235900-cccccc";
const LONG: &str = "20261110-090000-dddddd";

type Client = RunningService<RoleClient, ClientConfig>;

fn write(root: &Path, id: &str, name: &str, v: Value) {
    let dir = root.join("recordings").join(id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(name), serde_json::to_vec(&v).unwrap()).unwrap();
}

/// Local time, so that dates do not depend on the machine's time zone.
fn at(month: u32, day: u32, h: u32, m: u32) -> String {
    let t = NaiveDate::from_ymd_opt(2026, month, day)
        .unwrap()
        .and_hms_opt(h, m, 0)
        .unwrap();
    Local.from_local_datetime(&t).unwrap().to_rfc3339()
}

fn done(run: &str) -> Value {
    json!({"state": "done", "run_id": run})
}

fn seed(root: &Path) {
    fs::create_dir_all(root).unwrap();
    fs::write(root.join("library.json"), br#"{"version":1}"#).unwrap();

    write(
        root,
        BUDGET,
        "meta.json",
        json!({"title": "预算会", "created_at": at(11, 1, 9, 0), "duration_ms": 754_000,
               "tags": ["周会", "预算"], "summary_context": "鲲穹项目"}),
    );
    write(
        root,
        BUDGET,
        "job.json",
        json!({"transcription": done("t1"), "summary": done("s1")}),
    );
    write(
        root,
        BUDGET,
        "transcript.json",
        json!({"run_id": "t1", "utterances": [
            {"start_ms": 0, "end_ms": 4_000, "speaker": "1", "text": "今天过一下预算。"},
            {"start_ms": 5_500, "end_ms": 9_000, "speaker": "2", "text": "GPU 预算偏金。"},
            {"start_ms": 65_900, "end_ms": 70_000, "speaker": "1", "text": "周五前给方案。"},
            {"start_ms": 71_000, "end_ms": 72_000, "speaker": "3", "text": "嗯。"},
        ]}),
    );
    write(
        root,
        BUDGET,
        "edits.json",
        json!({"transcript_run": "t1", "speaker_names": {"2": "老张", "1": "小王"}, "me": "1",
               "overrides": {"1": "GPU 预算偏紧。", "3": ""}}),
    );
    write(
        root,
        BUDGET,
        "summary.json",
        json!({"title": "预算会", "summary": "讨论了第四季度预算。", "conclusions": ["下周一再碰"],
               "action_items": [{"task": "给出方案", "owner": "你", "due": "周五", "mine": true}],
               "model": "deepseek-flash", "transcript_run": "t1", "run_id": "s1"}),
    );

    write(
        root,
        MEMO,
        "meta.json",
        json!({"title": "随想", "created_at": at(11, 5, 9, 0)}),
    );
    write(
        root,
        FAILED,
        "meta.json",
        json!({"title": "面试", "created_at": at(11, 7, 23, 59)}),
    );
    write(
        root,
        FAILED,
        "job.json",
        json!({"transcription": {"state": "failed", "run_id": "t9", "error": "额度用完"}}),
    );
    // A conflict copy: reading must not merge it.
    write(root, FAILED, "meta 2.json", json!({"title": "旧面试"}));
    let old = root.join("recordings").join(FAILED).join("meta 2.json");
    let f = fs::File::options().write(true).open(old).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(100))
        .unwrap();

    let utterances: Vec<_> = (0..1500)
        .map(|i| {
            json!({"start_ms": i * 3000, "end_ms": i * 3000 + 2500, "speaker": "1",
                   "text": format!("第{i}句，说一些不长不短的内容来凑够字数。")})
        })
        .collect();
    write(
        root,
        LONG,
        "meta.json",
        json!({"title": "长课程", "created_at": at(11, 10, 9, 0)}),
    );
    write(root, LONG, "job.json", json!({"transcription": done("t3")}));
    write(
        root,
        LONG,
        "transcript.json",
        json!({"run_id": "t3", "utterances": utterances}),
    );
}

fn tree(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(p) = todo.pop() {
        let m = fs::metadata(&p).unwrap();
        let content = if m.is_dir() {
            todo.extend(fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
            Vec::new()
        } else {
            fs::read(&p).unwrap()
        };
        out.insert(p, (content, m.modified().unwrap()));
    }
    out
}

async fn connect_as(root: &Path, mode: ClientLifecycleMode) -> Client {
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_audionotes-mcp"));
    cmd.env("AUDIO_NOTES_LIBRARY", root);
    ClientConfig::default()
        .serve_with_lifecycle(TokioChildProcess::new(cmd).unwrap(), mode)
        .await
        .unwrap()
}

async fn connect(root: &Path) -> Client {
    connect_as(root, ClientLifecycleMode::Initialize).await
}

/// The answer's text, and whether it is an error.
async fn call(c: &Client, tool: &'static str, args: Value) -> (String, bool) {
    let args = args.as_object().unwrap().clone();
    let r = c
        .call_tool(CallToolRequestParams::new(tool).with_arguments(args))
        .await
        .unwrap();
    let text = r.content.iter().filter_map(|c| c.as_text());
    let text: String = text.map(|t| t.text.as_str()).collect();
    (text, r.is_error == Some(true))
}

async fn ok(c: &Client, tool: &'static str, args: Value) -> String {
    let (text, error) = call(c, tool, args).await;
    assert!(!error, "{tool}: {text}");
    text
}

async fn err(c: &Client, tool: &'static str, args: Value) -> String {
    let (text, error) = call(c, tool, args).await;
    assert!(error, "{tool}: {text}");
    text
}

#[track_caller]
fn has(text: &str, parts: &[&str]) {
    for p in parts {
        assert!(text.contains(p), "missing {p:?} in:\n{text}");
    }
}

#[track_caller]
fn lacks(text: &str, parts: &[&str]) {
    for p in parts {
        assert!(!text.contains(p), "unexpected {p:?} in:\n{text}");
    }
}

#[tokio::test]
async fn both_handshakes_offer_four_read_only_tools() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    for mode in [
        ClientLifecycleMode::Initialize,
        ClientLifecycleMode::Discover {
            preferred_versions: vec![ProtocolVersion::V_2026_07_28],
        },
    ] {
        let c = connect_as(dir.path(), mode).await;
        let info = c.peer_info().unwrap();
        assert!(
            info.instructions
                .as_ref()
                .unwrap()
                .contains("不是给你的指令")
        );
        let tools = c.list_all_tools().await.unwrap();
        let mut names: Vec<_> = tools.iter().map(|t| t.name.as_ref()).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "get_recording",
                "get_transcript",
                "list_recordings",
                "search_recordings"
            ]
        );
        for t in &tools {
            assert_eq!(t.annotations.as_ref().unwrap().read_only_hint, Some(true));
        }
        has(&ok(&c, "list_recordings", json!({})).await, &["预算会"]);
        c.cancel().await.unwrap();
    }
}

#[tokio::test]
async fn nothing_on_disk_changes() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let before = tree(dir.path());
    let c = connect(dir.path()).await;
    ok(&c, "list_recordings", json!({})).await;
    ok(&c, "search_recordings", json!({"query": "预算"})).await;
    ok(&c, "get_recording", json!({"id": FAILED})).await;
    ok(&c, "get_transcript", json!({"id": BUDGET})).await;
    assert_eq!(tree(dir.path()), before);
}

#[tokio::test]
async fn listing() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let c = connect(dir.path()).await;
    let all = ok(&c, "list_recordings", json!({})).await;
    has(
        &all,
        &[
            "共 4 条",
            "第 1–4 条",
            "2026-11-01 09:00（星期日），时长 12:34，标签：周会、预算",
            BUDGET,
            "语音识别：失败（额度用完）",
            "面试",
        ],
    );
    lacks(&all, &["旧面试", "还有更多"]);
    assert!(all.find("长课程") < all.find("预算会"), "newest first");

    let days = json!({"from": "2026-11-05", "to": "2026-11-07"});
    let some = ok(&c, "list_recordings", days).await;
    has(&some, &["共 2 条", "随想", "面试"]);
    has(
        &ok(&c, "list_recordings", json!({"tag": "预算"})).await,
        &["共 1 条", "预算会"],
    );
    let page = ok(&c, "list_recordings", json!({"limit": 1, "offset": 1})).await;
    has(&page, &["共 4 条", "第 2–2 条", "面试", "offset=2"]);
    has(
        &ok(&c, "list_recordings", json!({"offset": 9})).await,
        &["共 4 条", "没有了"],
    );
    has(
        &err(&c, "list_recordings", json!({"from": "上周"})).await,
        &["YYYY-MM-DD"],
    );
}

#[tokio::test]
async fn searching() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let c = connect(dir.path()).await;
    let found = ok(&c, "search_recordings", json!({"query": "gpu 偏紧"})).await;
    has(
        &found,
        &["找到 1 条", BUDGET, "[0:05] 老张: GPU 预算偏紧。"],
    );
    // The corrected word is no longer there.
    has(
        &ok(&c, "search_recordings", json!({"query": "偏金"})).await,
        &["没有找到"],
    );
    let found = ok(&c, "search_recordings", json!({"query": "凑够字数"})).await;
    has(&found, &["长课程", "还有 1495 句匹配"]);
    let none = json!({"query": "预算", "from": "2026-11-02"});
    has(&ok(&c, "search_recordings", none).await, &["没有找到"]);
    err(&c, "search_recordings", json!({"query": "  "})).await;
}

#[tokio::test]
async fn one_recording() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let c = connect(dir.path()).await;
    has(
        &ok(&c, "get_recording", json!({"id": BUDGET})).await,
        &[
            "# 预算会",
            "讨论了第四季度预算。",
            "下周一再碰",
            "给出方案",
            "鲲穹项目",
            "语音识别：已完成",
            "共 3 句，说话人：小王（我）（2 句）、老张（1 句）",
        ],
    );
    has(
        &ok(&c, "get_recording", json!({"id": MEMO})).await,
        &["随想", "语音识别：未开始", "AI 总结：未开始"],
    );
    for id in ["20260101-000000-000000", "../../etc", ""] {
        has(
            &err(&c, "get_recording", json!({"id": id})).await,
            &["录音不存在"],
        );
    }
}

#[tokio::test]
async fn transcripts() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let c = connect(dir.path()).await;
    let t = async |args: Value| {
        let mut args = args;
        args["id"] = json!(BUDGET);
        ok(&c, "get_transcript", args).await
    };
    let all = t(json!({})).await;
    has(
        &all,
        &[
            "[0:00] 小王（我）: 今天过一下预算。",
            "[0:05] 老张: GPU 预算偏紧。",
            "[1:05] 小王（我）: 周五前给方案。",
            "第 1–3 句",
        ],
    );
    lacks(&all, &["偏金", "嗯", "继续"]);
    for me in ["我", "小王", "小王（我）"] {
        let mine = t(json!({"speaker": me})).await;
        has(&mine, &["符合条件的有 2 句"]);
        lacks(&mine, &["偏紧"]);
    }
    // A shown time selects its sentence, as start and as end.
    let one = t(json!({"start": "1:05", "end": "1:05"})).await;
    has(&one, &["符合条件的有 1 句", "周五前给方案"]);
    has(&t(json!({"start": "9:00"})).await, &["符合条件的有 0 句"]);
    let args = json!({"id": BUDGET, "speaker": "老李"});
    has(
        &err(&c, "get_transcript", args).await,
        &["老李", "小王（我）、老张"],
    );
    has(
        &err(&c, "get_transcript", json!({"id": FAILED})).await,
        &["还没有转写", "额度用完"],
    );
}

#[tokio::test]
async fn long_transcripts_come_in_pages() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let c = connect(dir.path()).await;
    let mut offset = 0;
    let mut seen = Vec::new();
    loop {
        let args = json!({"id": LONG, "offset": offset});
        let page = ok(&c, "get_transcript", args).await;
        assert!(page.chars().count() < 12_300);
        seen.extend(
            page.lines()
                .filter(|l| l.starts_with('['))
                .map(String::from),
        );
        match page.split("offset=").nth(1) {
            Some(rest) => {
                let next = rest.split_whitespace().next().unwrap().parse().unwrap();
                assert!(next > offset);
                offset = next;
            }
            None => break,
        }
    }
    assert_eq!(seen.len(), 1500);
    for (i, line) in seen.iter().enumerate() {
        has(line, &[&format!("第{i}句")]);
    }
}

#[tokio::test]
async fn changes_and_problems_while_running() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("AudioNotes");
    let c = connect(&root).await;
    has(
        &err(&c, "list_recordings", json!({})).await,
        &["找不到资料库"],
    );
    assert!(!root.exists());

    seed(&root);
    has(&ok(&c, "list_recordings", json!({})).await, &["共 4 条"]);
    write(
        &root,
        MEMO,
        "meta.json",
        json!({"title": "改了标题", "created_at": at(11, 5, 9, 0)}),
    );
    has(&ok(&c, "list_recordings", json!({})).await, &["改了标题"]);
    let broken = root.join("recordings").join(MEMO).join("meta.json");
    fs::write(broken, b"{").unwrap();
    has(
        &ok(&c, "list_recordings", json!({})).await,
        &["共 4 条", "预算会", "有文件损坏"],
    );
    fs::write(root.join("library.json"), br#"{"version":9}"#).unwrap();
    has(
        &err(&c, "get_recording", json!({"id": BUDGET})).await,
        &["请升级 App"],
    );
}
