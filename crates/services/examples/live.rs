//! Manual check against the real services (costs a little):
//!   ASR_API_KEY=… DEEPSEEK_API_KEY=… cargo run -p an-services --example live -- <audio>
//! Summary only, with a template and a real summary input (the text the app
//! sends; see `an_core::summary_input`):
//!   DEEPSEEK_API_KEY=… SUMMARY_TEMPLATE=memo SUMMARY_INPUT=input.txt \
//!     cargo run -p an-services --example live -- -
//! Keys are read from the environment and never printed.
use std::time::{Duration, Instant};

use an_services::{asr, llm};

fn main() {
    let audio = std::env::args().nth(1).expect("audio path");
    if let Ok(key) = std::env::var("ASR_API_KEY")
        && audio != "-"
    {
        let c = asr::Client::new(asr::DEFAULT_BASE_URL, key);
        let task = format!("live-{}", std::process::id());
        let t = Instant::now();
        match c.submit(&task, std::path::Path::new(&audio), &["鲲穹".to_string()]) {
            Ok(()) => println!("ASR submit ok in {:?}", t.elapsed()),
            Err(e) => {
                println!("ASR submit failed: {e} (retryable={})", e.is_retryable());
                return;
            }
        }
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            std::thread::sleep(Duration::from_secs(3));
            match c.query(&task) {
                Ok(asr::QueryOutcome::Pending) if Instant::now() < deadline => continue,
                Ok(asr::QueryOutcome::Pending) => {
                    println!("ASR still pending after 5 min");
                    break;
                }
                Ok(asr::QueryOutcome::Silent { .. }) => {
                    println!("ASR done: silence");
                    break;
                }
                Ok(asr::QueryOutcome::Done(tr)) => {
                    let speakers: std::collections::BTreeSet<_> =
                        tr.utterances.iter().map(|u| u.speaker.clone()).collect();
                    println!(
                        "ASR done: {} utterances, {} speakers, {} chars",
                        tr.utterances.len(),
                        speakers.len(),
                        tr.text.chars().count()
                    );
                    break;
                }
                Err(e) => {
                    println!("ASR query error: {e} (retryable={})", e.is_retryable());
                    if !e.is_retryable() {
                        break;
                    }
                }
            }
        }
    }
    if let Ok(key) = std::env::var("DEEPSEEK_API_KEY") {
        let c = llm::Client::new(llm::DEFAULT_BASE_URL, key, "", "low");
        let template = an_core::SummaryTemplate::from_id_or_default(
            &std::env::var("SUMMARY_TEMPLATE").unwrap_or_default(),
        );
        let sample = "录音时间：2026-11-06 14:30（星期五）\n时长：约 3 分钟\n说话人：我、老张\n\n[0:00] 我: 今天我们过一下鲲穹项目第四季度的预算安排。\n[0:05] 老张: GPU 训练资源的预算偏紧，至少要再加两台训练机。\n[0:12] 我: 那你下周一之前给我一个详细的采购方案，我们周三再碰一次。\n[0:18] 老张: 没问题，我顺便和财务确认一下额度。";
        let input = match std::env::var("SUMMARY_INPUT") {
            Ok(path) => std::fs::read_to_string(path).expect("read SUMMARY_INPUT"),
            Err(_) => sample.to_string(),
        };
        println!("template: {}", template.name());
        let t = Instant::now();
        match c.summarize(template, &input) {
            Ok(o) => {
                let s = &o.summary;
                println!(
                    "LLM ok in {:?}: model={} title={:?} paragraphs={} key_points={} conclusions={} action_items={} attention={}",
                    t.elapsed(),
                    o.model,
                    s.title,
                    s.paragraphs().len(),
                    s.key_points.len(),
                    s.conclusions.len(),
                    s.action_items.len(),
                    s.attention.len()
                );
                for a in &s.action_items {
                    println!(
                        "  todo: {} | owner={:?} due={:?} mine={}",
                        a.task, a.owner, a.due, a.mine
                    );
                }
                let text = format!("{} {}", s.summary, s.attention.join(" "));
                println!(
                    "  uses 你: {}  uses 读者: {}",
                    text.contains('你'),
                    text.contains("读者")
                );
                if std::env::var("SUMMARY_INPUT").is_ok() {
                    println!("{}", serde_json::to_string_pretty(s).unwrap_or_default());
                }
            }
            Err(e) => println!("LLM failed: {e} (retryable={})", e.is_retryable()),
        }
    }
}
