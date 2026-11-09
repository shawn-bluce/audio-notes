# AudioNotes

A macOS menu bar app for recording online meetings, transcribing them and writing AI summaries.

- **Recording.** One click in the menu bar records your microphone (left channel) and system audio (right channel) into a single stereo M4A. The recording follows device switches, survives crashes, and is saved automatically when the lid closes or the Mac goes to sleep.
- **Transcription.** Uses Doubao (Volcengine) file transcription, with speaker separation and hotwords.
- **AI summary.** DeepSeek writes a structured note addressed to you as "你": key points, conclusions, to-dos (yours first) and things worth your attention.
- **Proofreading, search and export.** You can name speakers, mark which one is "我", merge speakers the ASR split in two, restore speakers to the recognized result, step through one speaker's sentences, edit sentences, run a keyword search (⌘K) and export to Markdown.
- **Sync.** Data is plain files in iCloud Drive, shared across several Macs. There is no server and no database.

The app is pure Rust, with a GPUI + gpui-component interface. The design is in `openspec/changes/macos-audio-notes-app/`, and the development conventions are in `CLAUDE.md`.

## Install

Requirements:
- macOS 14.2 or later, with iCloud Drive turned on.
- Homebrew Rust 1.96 or later (`brew install rust`). The full Xcode is not needed.

```bash
make cert      # first time only: create the self-signed signing certificate "AudioNotes Dev"
make install   # build, sign and copy to /Applications/AudioNotes.app
open /Applications/AudioNotes.app
```

### Why a self-signed certificate

macOS stores microphone and system-audio permissions against the app's signing identity. An ad-hoc signature (`codesign -s -`) changes with every build, so you would be asked for permission again after each rebuild.

`make cert` (which runs `scripts/create-signing-cert.sh`) uses openssl to create a code-signing certificate named `AudioNotes Dev` and imports it into the login keychain. After that, every `make bundle` signs with it. The app's designated requirement is fixed to `identifier "dev.audionotes.app" and certificate leaf = H"…"`, and it does not change between builds.

Notes:
- The certificate is not trusted by the system. `security find-identity` shows it as `CSSMERR_TP_NOT_TRUSTED`. That is fine for local signing and does not need fixing.
- The first time you sign, the keychain may ask for your login password. Choose "始终允许" (Always Allow).
- Each Mac creates its own certificate. Permissions are granted per Mac anyway.
- To sign with a different identity, use `make bundle SIGN_IDENTITY="…"`.

### First launch

1. Open the app. The menu bar shows a waveform icon and the main window opens.
2. Go to **设置** (Settings: the gear at the bottom right of the sidebar, or ⌘,) and enter the Doubao speech API Key and the DeepSeek API Key. They are stored in this Mac's keychain (service `dev.audionotes.app`), never in iCloud. Each Mac needs its own keys.
3. Click the red record button for the first time and allow both permissions:
   - **Microphone.**
   - **Screen & System Audio Recording.** Choose "仅系统录音" (System Audio Recording Only).

   When a recording starts, the app plays a short, quiet chime. If the recording does not pick up the chime, the System Audio Recording permission is probably missing. If the microphone delivers pure digital silence for 5 seconds, the Microphone permission is probably missing. In either case the app shows a warning bar with a button that opens System Settings. A quiet system channel alone (you are recording a voice memo, or the meeting has not started) does not trigger a warning.
4. In Settings you can turn on "保存或导入后自动语音识别" (auto-transcribe after save or import) and "识别完成后自动 AI 总结" (auto-summarize after transcription). These run only on the Mac that recorded or imported the recording.
5. **Notifications.** The first time you start a transcription or a summary (or turn on an automation switch), macOS asks whether AudioNotes may send notifications. Allow it to get notified when a transcription or summary finishes or fails. Settings → 通知 shows the current permission and opens System Settings, where you can also turn notifications off.

## How to use

| Action | How |
| --- | --- |
| Start or stop recording | Menu bar → 开始/停止录音, the red button at the bottom of the sidebar, or ⌘⇧R |
| Import audio | The `+` button at the top of the sidebar, ⌘O, or drag files into the window. Accepts m4a, aac, mp3, wav, ogg/opus, amr and spx up to 500 MB |
| Search | ⌘K. Every term must match. Scoring: title 3, summary 2, transcript 1 |
| Rename | Click the title, type, and press Enter. A title you set by hand is never overwritten by the AI |
| Right-click menu | Right-click a recording in the list: 重命名, 开始/重新识别, 生成/重新总结, 删除 |
| Proofread | Transcript tab → 命名 to name a speaker, 是我 to mark yourself; hover a sentence and click the pencil to edit it (leave it empty to delete). Click a sentence to play from there |
| Merge speakers | Name a speaker like an existing one (e.g. a second 小明): the app asks whether to merge them into one person. 还原 on a speaker clears its name, "我" and merges; 全部还原 restores every speaker to the recognized result (sentence edits stay) |
| One speaker's sentences | Click a speaker (chip or the name above a turn): the others fade, the player shows their sentences as marks on the timeline, with 上一句 / 下一句 and "只播放 TA 的话" to skip everyone else |
| Summarize | Click 生成总结. Pick a template, optionally add a background note (participants, project, terms), and press ⌘↩ to start |
| Export | The share icon at the top right of the detail view saves a `.md` file |
| Hotwords | The book icon at the bottom left of the sidebar. One per line; ⌘S to save. Shared by all your Macs |

When you quit while recording, the app asks first and saves the recording before quitting.

### Summary templates

The summary dialog offers four templates. Each one changes how the AI writes the note and what the summary sections are called; the note always addresses you as "你".

| Template | For | Sections after the paragraphs |
| --- | --- | --- |
| 会议 (default) | Meetings, calls, 1:1s. The original prompt | 值得你关注 · 重要结论 · 待办 · 要点 |
| 语音备忘 | Your own dictated thoughts, reviews and plans | 还没想清楚的 · 已经想清楚的 · 下一步 · 主要想法 |
| 访谈 | Job interviews (strengths and concerns), user interviews, research | 需要追问 · 评估与判断 · 后续跟进 · 关键发现 |
| 课程分享 | Lectures, trainings, tech talks, podcasts | 对你的启发 · 核心观点 · 可以去做 · 知识点 |

The template you pick is remembered on the recording and preselected next time. Recordings you have never summarized, and automatic summaries, use Settings → AI 总结 → 默认模板 (shared by all Macs). A summary keeps showing the sections of the template it was written with until you summarize again. Older Macs that have not been updated drop the template choice when they rewrite a file, so update every Mac.

### Notifications

When a transcription or summary finishes on this Mac, you get a notification: 识别完成 (or "正在生成 AI 总结" when auto-summarize takes over), 没有识别到说话内容, AI 总结已生成, or the failure reason. Clicking it opens the main window at that recording (the summary, the transcript, or the failed stage). Automatic retries are silent; only the final result is notified. Other Macs that see the result through iCloud stay quiet, and so does this Mac when you are already looking at that recording in the front window.

## Data layout

```
iCloud Drive/AudioNotes/             shared by all Macs
  library.json                       protocol version
  settings.json  hotwords.txt
  recordings/<YYYYMMDD-HHMMSS-xxxxxx>/
    audio.m4a  meta.json  transcript.json  edits.json  summary.json  job.json
~/Library/Application Support/AudioNotes/   this Mac only: device.json, journal/ (recording in progress)
~/Library/Logs/AudioNotes/app.log            log
```

`CLAUDE.md` describes the file formats and the sync rules: atomic writes, conflict copies, `run_id` guards, and which Mac executes a task. You can edit the files by hand. The app watches the folder and picks up changes within a few seconds.

## Development

```bash
make test                        # unit + integration tests for every crate
make lint                        # clippy -D warnings
make dev                         # debug build against target/dev-library (never touches iCloud)
python3 scripts/seed-dev-library.py   # fill the dev library with 20 sample recordings
```

You can script the debug build without clicking, and it writes snapshots of its own window. Build it with the `snapshot` feature (`make dev` does): frames are then rendered offscreen, so snapshots work even when the window is covered or the display is asleep, and need no screen-recording permission. `AN_APPEARANCE=light|dark` overrides the system appearance. Snapshots contain only what GPUI draws: the native traffic-light buttons are not in them, and translucent areas (the sidebar) appear over black instead of the blurred desktop.

```bash
cargo build -p audio-notes --features snapshot
AUDIO_NOTES_DEV_KEYS=1 AN_APPEARANCE=light AN_SNAPSHOT_DIR=/tmp/snaps AN_SCRIPT="select:0;tab:transcript;snap:t;page:settings;snap:s;quit" scripts/dev-run.sh
```

Available steps:
- `snap:NAME`, `wait:MS`
- `select:N`, `tab:summary|transcript`, `page:hotwords|settings|recordings`
- `search:TEXT`, `play`
- `record` (toggles recording), `import:a|b`
- `click:X,Y`, `rclick:X,Y` (left/right click at window points, e.g. to open the list's context menu), `scroll:X,Y,DY` (negative DY scrolls down)
- `tag:X`, `rename:X`, `dialog:summary|delete|asr`, `exportmd`
- `speaker:N` (focus the N-th speaker chip, 1-based), `speakername:N|NAME` (name it as if typed; a duplicate name opens the merge dialog), `speakerstep:next|prev`, `speakeronly:on|off`, `speakerreset:N|all`
- `runasr`, `runsummary:TEMPLATE|CONTEXT` (start a stage on the selected recording)
- `stage-end:ID|selected:summary|transcription|auto|silent|fail` (pretend a stage ended on this Mac, to check notification content and the "being viewed" rule; the dev build only logs notifications), `notify-status`
- `menubar`, `quit`

To run the real pipeline inside the debug app with keys from the environment (the Keychain is not touched): `AUDIO_NOTES_DEV_KEYS=1 ASR_API_KEY=… DEEPSEEK_API_KEY=… scripts/dev-run.sh`. Add `AUDIO_NOTES_API_BASE=http://127.0.0.1:9` to click through "start" flows with fake keys and no real calls.

System notifications need a bundle identifier, so they only work in the bundled app (`make install`). The debug binary writes `notification (disabled): …` to the log instead.

To check the real external APIs (costs a little; keys come from environment variables and are never printed):

```bash
ASR_API_KEY=… DEEPSEEK_API_KEY=… cargo run -p an-services --example live -- some.m4a
# a summary template on a real summary input (the text the app sends), printing the whole note:
DEEPSEEK_API_KEY=… SUMMARY_TEMPLATE=memo SUMMARY_INPUT=input.txt cargo run -p an-services --example live -- -
```

## Known limitations (beta)

- **Not notarized; self-signed only.** On another Mac, run `make cert && make install` there. Do not copy the `.app` across.
- **Menu bar levels are text.** The levels in the menu bar are shown as text bars (`▮▮▮▯▯`).
- **No dual-channel speaker hint.** Audio is sent to Doubao as a whole. It does not use left = me / right = others to mark "我" automatically.
- **Conflicting edits.** If two Macs edit the same field of the same recording while offline, the newer one wins.
- **Interrupted tasks are not taken over.** If a task is interrupted on another Mac for more than 5 minutes, it shows as "已中断". Rerun it by hand on any Mac.
- **Long transcripts may stutter.** Transcripts of several hours render as one long list. Scrolling may stutter.
- **Large libraries load slowly.** The library is loaded fully into memory at startup. A few thousand recordings is fine.

## Verification status

The following have been verified:
- **Tests and lint:** all automated tests (about 165) pass, and clippy reports no warnings.
- **Recording:** the full recording path was exercised in the debug build: start, menu bar timer and levels, stop, saving into the library, and the silence warning. Recovery after `kill -9` was also verified.
- **Library:** importing (including rejection of unsupported formats and of files over 500 MB), playback and seeking, search highlighting, Markdown export, and hotword validation all work.
- **Real APIs:** Doubao (authentication, inline upload, polling) and DeepSeek (structured summary) were each called once.
- **iCloud download:** downloading an evicted iCloud placeholder file works.
- **Signing:** the designated requirement stays the same across rebuilds.

Still to be checked by hand: see the unchecked items in `openspec/changes/macos-audio-notes-app/tasks.md`. They are:
- whether the permission prompt stays away after a rebuild;
- device switching, lid close and sleep;
- separating two speakers in a real conversation;
- two-Mac sync testing;
- installing on another Mac.
