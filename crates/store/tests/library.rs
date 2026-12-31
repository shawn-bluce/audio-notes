use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use an_store::*;

fn device(id: &str) -> DeviceInfo {
    DeviceInfo {
        id: id.into(),
        name: format!("Mac {id}"),
    }
}

fn open(root: &Path, dev: &str) -> std::sync::Arc<Library> {
    Library::open(LibraryPaths::new(root), device(dev)).unwrap()
}

fn audio_file(dir: &Path) -> std::path::PathBuf {
    let p = dir.join("src.m4a");
    fs::write(&p, b"fake audio").unwrap();
    p
}

fn meta(title: &str) -> Meta {
    Meta {
        title: title.into(),
        created_at: chrono::Local::now().fixed_offset(),
        duration_ms: 1000,
        mime: "audio/mp4".into(),
        ..Default::default()
    }
}

#[test]
fn create_list_and_folder_layout() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(&tmp.path().join("lib"), "A");
    let src = audio_file(tmp.path());
    let id = lib
        .create_recording(&src, "M4A", meta("录音 1"), false)
        .unwrap();
    assert!(src.exists(), "copy keeps the source");
    let rec = lib.get(&id).unwrap();
    assert_eq!(rec.meta.title, "录音 1");
    assert_eq!(rec.meta.origin_device, "A");
    assert_eq!(
        rec.audio.as_ref().unwrap().file_name().unwrap(),
        "audio.m4a"
    );
    assert!(!rec.dir.join(".owner").exists());
    assert_eq!(rec.job, JobFile::default());
    assert_eq!(lib.list().len(), 1);
    // id format: YYYYMMDD-HHMMSS-xxxxxx
    assert_eq!(id.len(), 22, "{id}");
}

#[test]
fn two_recordings_same_minute_get_distinct_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(&tmp.path().join("lib"), "A");
    let src = audio_file(tmp.path());
    let m = meta("x");
    let a = lib.create_recording(&src, "m4a", m.clone(), false).unwrap();
    let b = lib.create_recording(&src, "m4a", m, false).unwrap();
    assert_ne!(a, b);
    assert_eq!(lib.list().len(), 2);
}

#[test]
fn move_source_removes_it() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(&tmp.path().join("lib"), "A");
    let src = audio_file(tmp.path());
    lib.create_recording(&src, "m4a", meta("x"), true).unwrap();
    assert!(!src.exists());
}

#[test]
fn rename_keeps_folder_name() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(&tmp.path().join("lib"), "A");
    let id = lib
        .create_recording(&audio_file(tmp.path()), "m4a", meta("x"), false)
        .unwrap();
    lib.update_meta(&id, |m| {
        m.title = "周会".into();
        m.title_manual = true;
        Ok(())
    })
    .unwrap();
    let rec = lib.get(&id).unwrap();
    assert_eq!(rec.meta.title, "周会");
    assert!(rec.meta.title_manual);
    assert_eq!(rec.dir.file_name().unwrap().to_str().unwrap(), id);
}

#[test]
fn update_meta_validation_error_keeps_file() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(&tmp.path().join("lib"), "A");
    let id = lib
        .create_recording(&audio_file(tmp.path()), "m4a", meta("orig"), false)
        .unwrap();
    let r = lib.update_meta(&id, |_| Err("标题不能为空".into()));
    assert!(matches!(r, Err(StoreError::Invalid(_))));
    assert_eq!(lib.get(&id).unwrap().meta.title, "orig");
}

#[test]
fn delete_removes_folder_and_writes_do_not_resurrect() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(&tmp.path().join("lib"), "A");
    let id = lib
        .create_recording(&audio_file(tmp.path()), "m4a", meta("x"), false)
        .unwrap();
    let dir = lib.get(&id).unwrap().dir.clone();
    lib.delete(&id).unwrap();
    assert!(!dir.exists());
    assert!(lib.get(&id).is_none());
    let r = lib.transaction(&id, |t| t.write_job(&JobFile::default()));
    assert!(matches!(r, Err(StoreError::NotFound)));
    assert!(!dir.exists());
}

fn set_done_transcription(lib: &Library, id: &str, run: &str) {
    lib.transaction(id, |t| {
        let mut j = t.read_job()?;
        j.transcription.state = StageState::Done;
        j.transcription.run_id = run.into();
        t.write_job(&j)?;
        t.write_transcript(&TranscriptFile {
            run_id: run.into(),
            utterances: vec![an_core::Utterance {
                start_ms: 0,
                end_ms: 1000,
                speaker: "1".into(),
                text: "你好".into(),
            }],
            text: "你好".into(),
            raw: serde_json::json!({"x":1}),
        })
    })
    .unwrap();
}

#[test]
fn edits_apply_only_to_their_run() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(&tmp.path().join("lib"), "A");
    let id = lib
        .create_recording(&audio_file(tmp.path()), "m4a", meta("x"), false)
        .unwrap();
    // Editing before transcription is refused.
    assert!(lib.update_edits(&id, |_| Ok(())).is_err());
    set_done_transcription(&lib, &id, "r1");
    lib.update_edits(&id, |e| {
        e.speaker_names.insert("1".into(), "老张".into());
        e.overrides.insert(0, "您好".into());
        Ok(())
    })
    .unwrap();
    let rec = lib.get(&id).unwrap();
    assert_eq!(rec.transcript.as_ref().unwrap().utterances.len(), 1);
    assert_eq!(rec.edits.speaker_names["1"], "老张");
    assert_eq!(rec.edits.transcript_run, "r1");
    // A new run makes the old edits (and the old transcript) invisible.
    lib.transaction(&id, |t| {
        let mut j = t.read_job()?;
        j.transcription.run_id = "r2".into();
        j.transcription.state = StageState::Running;
        t.write_job(&j)
    })
    .unwrap();
    let rec = lib.get(&id).unwrap();
    assert!(rec.transcript.is_none());
    assert_eq!(rec.edits, EditsFile::default());
    // Raw answer stays on disk.
    let full = lib.read_transcript_file(&id).unwrap().unwrap();
    assert_eq!(full.raw["x"], 1);
}

#[test]
fn summary_visible_only_for_current_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(&tmp.path().join("lib"), "A");
    let id = lib
        .create_recording(&audio_file(tmp.path()), "m4a", meta("x"), false)
        .unwrap();
    set_done_transcription(&lib, &id, "r1");
    lib.transaction(&id, |t| {
        let mut j = t.read_job()?;
        j.summary.state = StageState::Done;
        j.summary.run_id = "s1".into();
        t.write_job(&j)?;
        t.write_summary(&SummaryFile {
            summary: an_core::Summary {
                title: "T".into(),
                ..Default::default()
            },
            model: "m".into(),
            transcript_run: "r1".into(),
            run_id: "s1".into(),
            created_at: None,
            template: String::new(),
        })
    })
    .unwrap();
    assert_eq!(
        lib.get(&id)
            .unwrap()
            .summary
            .as_ref()
            .unwrap()
            .summary
            .title,
        "T"
    );
    lib.transaction(&id, |t| {
        let mut j = t.read_job()?;
        j.summary.run_id = "s2".into();
        t.write_job(&j)
    })
    .unwrap();
    assert!(lib.get(&id).unwrap().summary.is_none());
}

#[test]
fn scan_merges_conflicts_and_flags_corrupt() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("lib");
    let id_ok;
    let id_bad;
    {
        let lib = open(&root, "A");
        id_ok = lib
            .create_recording(&audio_file(tmp.path()), "m4a", meta("old"), false)
            .unwrap();
        id_bad = lib
            .create_recording(&audio_file(tmp.path()), "m4a", meta("bad"), false)
            .unwrap();
    }
    let rec_dir = root.join("recordings");
    // Conflict copy with newer mtime and different tags.
    let main = rec_dir.join(&id_ok).join("meta.json");
    let mut m: Meta = serde_json::from_slice(&fs::read(&main).unwrap()).unwrap();
    m.tags = vec!["新".into()];
    let copy = rec_dir.join(&id_ok).join("meta 2.json");
    fs::write(&copy, serde_json::to_vec(&m).unwrap()).unwrap();
    fs::File::options()
        .write(true)
        .open(&main)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(100))
        .unwrap();
    // Corrupt meta in the other.
    fs::write(rec_dir.join(&id_bad).join("meta.json"), b"{not json").unwrap();
    // A leftover temp file.
    fs::write(
        rec_dir.join(&id_ok).join(".meta.json.tmp-0000beef"),
        b"half",
    )
    .unwrap();
    fs::File::options()
        .write(true)
        .open(rec_dir.join(&id_ok).join(".meta.json.tmp-0000beef"))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(600))
        .unwrap();

    let lib = open(&root, "A");
    let ok = lib.get(&id_ok).unwrap();
    assert_eq!(ok.meta.tags, vec!["新"]);
    assert!(!copy.exists());
    assert!(
        !rec_dir
            .join(&id_ok)
            .join(".meta.json.tmp-0000beef")
            .exists()
    );
    assert!(!ok.is_corrupt());
    let bad = lib.get(&id_bad).unwrap();
    assert!(bad.is_corrupt());
    assert!(bad.corrupt[0].path.ends_with("meta.json"));
    assert_eq!(bad.meta.title, id_bad);
    assert_eq!(lib.list().len(), 2);
}

#[test]
fn orphan_folders_are_cleaned_only_by_their_owner_after_an_hour() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("lib");
    let rec_dir = root.join("recordings");
    fs::create_dir_all(&rec_dir).unwrap();
    let old = SystemTime::now() - Duration::from_secs(7200);
    let mk = |name: &str, owner: &str, t: SystemTime| {
        let d = rec_dir.join(name);
        fs::create_dir(&d).unwrap();
        fs::write(d.join(".owner"), owner).unwrap();
        fs::write(d.join("audio.m4a"), b"x").unwrap();
        for f in [".owner", "audio.m4a"] {
            fs::File::options()
                .write(true)
                .open(d.join(f))
                .unwrap()
                .set_modified(t)
                .unwrap();
        }
        d
    };
    let mine_old = mk("20260101-000000-aaaaaa", "A", old);
    let mine_new = mk("20260101-000000-bbbbbb", "A", SystemTime::now());
    let theirs_old = mk("20260101-000000-cccccc", "B", old);
    let lib = open(&root, "A");
    assert!(lib.list().is_empty());
    assert!(!mine_old.exists());
    assert!(mine_new.exists());
    assert!(theirs_old.exists());
}

#[test]
fn settings_and_hotwords_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(&tmp.path().join("lib"), "A");
    assert_eq!(lib.settings(), Settings::default());
    lib.update_settings(|s| s.auto_transcribe = true).unwrap();
    assert!(lib.settings().auto_transcribe);
    lib.set_hotwords(&["鲲穹".into(), "栖梧".into()]).unwrap();
    assert_eq!(lib.hotwords(), vec!["鲲穹", "栖梧"]);
    let again = open(&tmp.path().join("lib"), "B");
    assert!(again.settings().auto_transcribe);
    assert_eq!(again.hotwords().len(), 2);
    lib.set_people(&["老张".into(), "小李".into()]).unwrap();
    again.reload_people();
    assert_eq!(again.people(), ["老张", "小李"]);
}

#[test]
fn watcher_sees_other_writer() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("lib");
    let a = open(&root, "A");
    a.start_watching().unwrap();
    let rx = a.subscribe();
    // "Mac B" is a second library instance on the same folder.
    let b = open(&root, "B");
    std::thread::sleep(Duration::from_millis(200));
    let id = b
        .create_recording(&audio_file(tmp.path()), "m4a", meta("from B"), false)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut seen = false;
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(LibraryEvent::Changed(x)) if x == id => {
                seen = true;
                break;
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    assert!(seen, "A should see B's new recording");
    assert_eq!(a.get(&id).unwrap().meta.title, "from B");
    // And a deletion.
    b.delete(&id).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut removed = false;
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(LibraryEvent::Removed(x)) if x == id => {
                removed = true;
                break;
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    assert!(removed);
    assert!(a.get(&id).is_none());
}

#[test]
fn update_settings_reads_disk_state() {
    let tmp = tempfile::tempdir().unwrap();
    let a = open(&tmp.path().join("lib"), "A");
    let b = open(&tmp.path().join("lib"), "B");
    a.update_settings(|s| s.auto_transcribe = true).unwrap();
    // B's cache is stale, but its update starts from the file.
    b.update_settings(|s| s.effort = "high".into()).unwrap();
    let s = b.settings();
    assert!(s.auto_transcribe);
    assert_eq!(s.effort, "high");
}

#[test]
fn fixes_apply_on_read_and_leave_files_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(tmp.path(), "A");
    let id = lib
        .create_recording(&audio_file(tmp.path()), "m4a", meta("和祁燕开会"), false)
        .unwrap();
    set_done_transcription(&lib, &id, "r1");
    lib.transaction(&id, |t| {
        let mut tr = lib.read_transcript_file(&id)?.unwrap();
        tr.utterances[0].text = "祁燕说可以。".into();
        t.write_transcript(&tr)?;
        let mut j = t.read_job()?;
        j.summary.state = StageState::Done;
        j.summary.run_id = "s1".into();
        t.write_job(&j)?;
        t.write_summary(&SummaryFile {
            summary: an_core::Summary {
                summary: "祁燕同意了。".into(),
                ..Default::default()
            },
            transcript_run: "r1".into(),
            run_id: "s1".into(),
            ..Default::default()
        })
    })
    .unwrap();
    let transcript = lib.paths().recording(&id).join("transcript.json");
    let before = std::fs::read(&transcript).unwrap();
    let shown = || {
        let r = lib.get(&id).unwrap();
        [
            r.meta.title.clone(),
            r.transcript_view().unwrap().plain_text(),
            r.summary.as_ref().unwrap().summary.summary.clone(),
        ]
    };
    lib.update_edits(&id, |e| {
        e.fixes.insert("祁燕".into(), "祁砚".into());
        Ok(())
    })
    .unwrap();
    assert_eq!(shown(), ["和祁砚开会", "祁砚说可以。", "祁砚同意了。"]);
    // A title the user typed is theirs.
    lib.update_meta(&id, |m| {
        assert_eq!(m.title, "和祁燕开会");
        m.title_manual = true;
        Ok(())
    })
    .unwrap();
    assert_eq!(shown()[0], "和祁燕开会");
    lib.update_edits(&id, |e| {
        e.fixes.clear();
        Ok(())
    })
    .unwrap();
    assert_eq!(shown(), ["和祁燕开会", "祁燕说可以。", "祁燕同意了。"]);
    assert_eq!(std::fs::read(&transcript).unwrap(), before);
}

#[test]
fn untitled_until_named() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = open(tmp.path(), "A");
    let mut m = meta("x");
    m.title = an_store::time_title(&m.created_at);
    let id = lib
        .create_recording(&audio_file(tmp.path()), "m4a", m, false)
        .unwrap();
    assert!(lib.get(&id).unwrap().is_untitled());
    lib.update_meta(&id, |m| {
        m.title = "周会".into();
        Ok(())
    })
    .unwrap();
    assert!(!lib.get(&id).unwrap().is_untitled());
}
