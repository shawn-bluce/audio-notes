//! `LibraryReader` sees what `Library` sees and never changes the disk.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use an_store::*;
use serde_json::json;

const A: &str = "20261101-090000-aaaaaa";
const B: &str = "20261102-090000-bbbbbb";
const CONFLICT: &str = "20261103-090000-cccccc";
const ORPHAN: &str = "20260101-090000-dddddd";

fn write(root: &Path, id: &str, name: &str, v: serde_json::Value) -> PathBuf {
    let dir = root.join("recordings").join(id);
    fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    fs::write(&p, serde_json::to_vec(&v).unwrap()).unwrap();
    p
}

fn age(p: &Path, secs: u64) {
    let f = fs::File::options().write(true).open(p).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(secs))
        .unwrap();
}

/// A library with everything `Library` would tidy up.
fn messy(root: &Path) {
    fs::create_dir_all(root.join("recordings")).unwrap();
    fs::write(root.join("library.json"), br#"{"version":1}"#).unwrap();

    write(
        root,
        A,
        "meta.json",
        json!({"title": "预算会", "created_at": "2026-11-01T09:00:00+08:00"}),
    );
    write(
        root,
        A,
        "job.json",
        json!({
            "transcription": {"state": "done", "run_id": "t1"},
            "summary": {"state": "done", "run_id": "s1"},
        }),
    );
    write(
        root,
        A,
        "transcript.json",
        json!({"run_id": "t1", "utterances": [
            {"start_ms": 0, "end_ms": 900, "speaker": "1", "text": "你好"},
            {"start_ms": 1000, "end_ms": 1900, "speaker": "2", "text": "再见"},
        ]}),
    );
    write(
        root,
        A,
        "edits.json",
        json!({"transcript_run": "t1", "speaker_names": {"2": "老张"}}),
    );
    write(
        root,
        A,
        "summary.json",
        json!({"title": "总结", "transcript_run": "t1", "run_id": "s1"}),
    );

    // Results of an earlier run: treated as absent.
    write(
        root,
        B,
        "meta.json",
        json!({"title": "重跑过", "created_at": "2026-11-02T09:00:00+08:00"}),
    );
    write(
        root,
        B,
        "job.json",
        json!({"transcription": {"state": "running", "run_id": "t2"}}),
    );
    write(
        root,
        B,
        "transcript.json",
        json!({"run_id": "old", "utterances": []}),
    );
    write(
        root,
        B,
        "summary.json",
        json!({"title": "旧", "transcript_run": "old", "run_id": "s0"}),
    );

    let old = write(
        root,
        CONFLICT,
        "meta.json",
        json!({"title": "旧标题", "created_at": "2026-11-03T09:00:00+08:00"}),
    );
    write(
        root,
        CONFLICT,
        "meta 2.json",
        json!({"title": "新标题", "created_at": "2026-11-03T09:00:00+08:00"}),
    );
    age(&old, 100);
    let temp = root
        .join("recordings")
        .join(CONFLICT)
        .join(".tmp-left-behind");
    fs::write(&temp, b"x").unwrap();
    age(&temp, 100_000);

    // Never finished by this device: `Library` removes it.
    write(root, ORPHAN, "audio.m4a", json!(0));
    let owner = root.join("recordings").join(ORPHAN).join(".owner");
    fs::write(&owner, b"me").unwrap();
    age(&owner, 100_000);
    age(
        &root.join("recordings").join(ORPHAN).join("audio.m4a"),
        100_000,
    );
}

/// Every path with its content and modification time.
fn tree(root: &Path) -> BTreeMap<PathBuf, (Option<Vec<u8>>, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(p) = todo.pop() {
        let m = fs::metadata(&p).unwrap();
        let content = if m.is_dir() {
            todo.extend(fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
            None
        } else {
            Some(fs::read(&p).unwrap())
        };
        out.insert(p, (content, m.modified().unwrap()));
    }
    out
}

fn reader(root: &Path) -> LibraryReader {
    LibraryReader::new(LibraryPaths::new(root))
}

/// What a recording shows, for comparing the two readers.
fn shown(r: &Recording) -> impl PartialEq + std::fmt::Debug + use<> {
    (
        r.id.clone(),
        r.meta.clone(),
        r.job.clone(),
        r.transcript_view(),
        r.summary.clone(),
        r.corrupt.clone(),
    )
}

#[test]
fn reads_the_same_as_library_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    messy(dir.path());
    let before = tree(dir.path());

    let r = reader(dir.path());
    let recs = r.list().unwrap();
    for rec in &recs {
        r.get(&rec.id).unwrap().unwrap();
    }
    assert!(r.get(ORPHAN).unwrap().is_none());
    assert_eq!(tree(dir.path()), before);

    assert_eq!(
        recs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        [CONFLICT, B, A]
    );
    assert_eq!(recs[0].meta.title, "新标题");
    assert!(recs[1].transcript.is_none() && recs[1].summary.is_none());
    assert_eq!(
        recs[2].transcript_view().unwrap().labels(),
        ["说话人 1", "老张"]
    );
    assert!(recs[2].summary.is_some());

    let me = DeviceInfo {
        id: "me".into(),
        name: "Mac".into(),
    };
    let lib = Library::open(LibraryPaths::new(dir.path()), me).unwrap();
    assert_ne!(
        tree(dir.path()),
        before,
        "the fixture has nothing to tidy up"
    );
    let same: Vec<_> = lib.list().iter().map(|r| shown(r)).collect();
    assert_eq!(recs.iter().map(|r| shown(r)).collect::<Vec<_>>(), same);
}

#[test]
fn sees_changes_and_reuses_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    messy(dir.path());
    let r = reader(dir.path());
    let first = r.list().unwrap();

    write(
        dir.path(),
        A,
        "meta.json",
        json!({"title": "改名了", "created_at": "2026-11-01T09:00:00+08:00"}),
    );
    let second = r.list().unwrap();
    assert_eq!(second[2].meta.title, "改名了");
    assert_eq!(r.get(A).unwrap().unwrap().meta.title, "改名了");
    assert!(
        Arc::ptr_eq(&first[1], &second[1]),
        "unchanged: not parsed again"
    );

    fs::remove_dir_all(dir.path().join("recordings").join(B)).unwrap();
    assert!(r.get(B).unwrap().is_none());
    assert_eq!(r.list().unwrap().len(), 2);
}

#[test]
fn a_broken_file_does_not_hide_the_others() {
    let dir = tempfile::tempdir().unwrap();
    messy(dir.path());
    let meta = dir.path().join("recordings").join(A).join("meta.json");
    fs::write(&meta, b"{not json").unwrap();
    let r = reader(dir.path());
    let rec = r.get(A).unwrap().unwrap();
    assert!(rec.is_corrupt());
    assert_eq!(rec.meta.title, A);
    assert_eq!(r.list().unwrap().len(), 3);
}

#[test]
fn an_unreadable_file_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    messy(dir.path());
    let t = dir
        .path()
        .join("recordings")
        .join(A)
        .join("transcript.json");
    fs::set_permissions(&t, fs::Permissions::from_mode(0o000)).unwrap();
    let r = reader(dir.path());
    let rec = r.get(A).unwrap().unwrap();
    assert!(rec.transcript.is_none());
    assert!(
        rec.corrupt[0].error.starts_with("无法读取"),
        "{:?}",
        rec.corrupt
    );
    fs::set_permissions(&t, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(r.get(A).unwrap().unwrap().transcript.is_some());
}

#[test]
fn ids_cannot_leave_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lib");
    messy(&root);
    // A valid recording next to the library.
    fs::create_dir(dir.path().join("outside")).unwrap();
    fs::write(dir.path().join("outside/meta.json"), b"{}").unwrap();
    let r = reader(&root);
    for id in [
        "",
        ".",
        "..",
        "../../outside",
        "/etc",
        "a/b",
        "20261101-090000-aaaaaa/",
    ] {
        assert!(r.get(id).unwrap().is_none(), "{id}");
    }
}

#[test]
fn problems_with_the_library_itself() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("AudioNotes");
    assert!(matches!(
        reader(&missing).list(),
        Err(ReadError::Missing(_))
    ));
    assert!(!missing.exists());

    // Not synced yet: no recordings/ and no library.json.
    assert!(reader(dir.path()).list().unwrap().is_empty());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);

    fs::write(dir.path().join("library.json"), br#"{"version":2}"#).unwrap();
    assert!(matches!(
        reader(dir.path()).list(),
        Err(ReadError::Open(OpenError::TooNew { found: 2, .. }))
    ));
    fs::remove_file(dir.path().join("library.json")).unwrap();

    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o000)).unwrap();
    let denied = reader(dir.path()).list();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(denied, Err(ReadError::Denied(_))));
}
