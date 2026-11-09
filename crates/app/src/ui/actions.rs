//! Shared user operations used from several views.

use std::path::PathBuf;
use std::sync::Arc;

use an_store::{Library, Recording, StoreError};
use gpui_kit::*;

use crate::state::{NoticeKind, model};

pub const PRIVACY_MIC_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";
pub const PRIVACY_AUDIO_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture";

pub fn notice(cx: &mut App, kind: NoticeKind, text: impl Into<String>) {
    let text = text.into();
    model(cx).update(cx, |m, cx| m.notify_user(kind, text, cx));
}

/// Runs a library write on a background thread; errors become notices.
pub fn lib_write(
    cx: &mut App,
    what: &'static str,
    f: impl FnOnce(&Library) -> Result<(), StoreError> + Send + 'static,
) {
    let Some(lib) = model(cx).read(cx).library().cloned() else {
        notice(cx, NoticeKind::Error, "资料库不可用");
        return;
    };
    cx.spawn(async move |cx| {
        let r = cx.background_executor().spawn(async move { f(&lib) }).await;
        if let Err(e) = r {
            cx.update(|cx| notice(cx, NoticeKind::Error, format!("{what}失败：{e}")));
        }
    })
    .detach();
}

pub fn prompt_import(cx: &mut App) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some("导入".into()),
    });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = rx.await {
            cx.update(|cx| model(cx).update(cx, |m, cx| m.import_files(paths, cx)));
        }
    })
    .detach();
}

pub fn copy_text(cx: &mut App, text: String, what: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    notice(cx, NoticeKind::Success, format!("已复制{what}"));
}

fn downloads_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let d = home.join("Downloads");
    if d.is_dir() { d } else { home }
}

/// Markdown text and default file name for one recording.
pub fn markdown_for(rec: &Recording) -> (String, String) {
    let speakers = rec.edits.speakers();
    let view = rec
        .transcript
        .as_ref()
        .map(|t| an_core::TranscriptView::new(&t.utterances, &speakers, &rec.edits.overrides));
    let summary = rec
        .summary
        .as_ref()
        .map(|s| (&s.summary, s.model.as_str(), s.template()));
    let note = an_core::export::ExportNote {
        title: &rec.meta.title,
        recorded_at: rec
            .meta
            .created_at
            .with_timezone(&chrono::Local)
            .fixed_offset(),
        duration_ms: rec.meta.duration_ms as i64,
        source: rec.meta.source,
        tags: &rec.meta.tags,
        context: &rec.meta.summary_context,
        summary,
        transcript: view.as_ref(),
    };
    let md = an_core::export::markdown(&note);
    let name = an_core::export::default_file_name(&note.recorded_at, &rec.meta.title);
    (md, name)
}

/// Exports one recording as Markdown through a save dialog.
pub fn export_markdown(rec: Arc<Recording>, cx: &mut App) {
    let (md, name) = markdown_for(&rec);
    let rx = cx.prompt_for_new_path(&downloads_dir(), Some(&name));
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(path))) = rx.await {
            let p2 = path.clone();
            let r = cx
                .background_executor()
                .spawn(async move { std::fs::write(&p2, md) })
                .await;
            cx.update(|cx| match r {
                Ok(()) => notice(
                    cx,
                    NoticeKind::Success,
                    format!("已导出到 {}", path.display()),
                ),
                Err(e) => notice(cx, NoticeKind::Error, format!("导出失败：{e}")),
            });
        }
    })
    .detach();
}

/// Plain text of the summary view, in display order.
pub fn summary_text(rec: &Recording) -> Option<String> {
    let s = rec.summary.as_ref()?;
    let sum = &s.summary;
    let mut out = String::new();
    out.push_str(&sum.title);
    out.push_str("\n\n");
    for p in sum.paragraphs() {
        out.push_str(p);
        out.push_str("\n\n");
    }
    let section = |out: &mut String, title: &str, items: Vec<String>| {
        if items.is_empty() {
            return;
        }
        out.push_str(title);
        out.push('\n');
        for i in items {
            out.push_str("- ");
            out.push_str(&i);
            out.push('\n');
        }
        out.push('\n');
    };
    section(&mut out, "值得你关注", sum.attention.clone());
    section(&mut out, "重要结论", sum.conclusions.clone());
    section(
        &mut out,
        "待办",
        sum.action_items_mine_first()
            .into_iter()
            .map(todo_line)
            .collect(),
    );
    section(&mut out, "要点", sum.key_points.clone());
    out.push_str(&format!("由 {} 生成\n", s.model));
    Some(out)
}

pub fn todo_line(a: &an_core::ActionItem) -> String {
    let mut extra = Vec::new();
    if a.mine {
        extra.push("我的".to_string());
    }
    if let Some(o) = a.display_owner() {
        extra.push(format!("负责人：{o}"));
    }
    if let Some(d) = a.display_due() {
        extra.push(format!("截止：{d}"));
    }
    if extra.is_empty() {
        a.task.clone()
    } else {
        format!("{}（{}）", a.task, extra.join("，"))
    }
}
