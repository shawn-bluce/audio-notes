# AudioNotes

A macOS menu bar app for recording online meetings, transcribing them and writing AI summaries.

<img src="docs/screenshot.png" width="1180" alt="The main window: the list of recordings, and the AI summary of a meeting with to-dos and things worth attention (sample data)">

- **Recording.** One click in the menu bar records your microphone (left channel) and system audio (right channel) into a single stereo M4A. The recording follows device switches, survives crashes, and is saved automatically when the lid closes or the Mac goes to sleep.
- **Transcription.** Uses Doubao (Volcengine) file transcription, with speaker separation and hotwords.
- **AI summary.** DeepSeek writes a structured note addressed to you as "你": key points, conclusions, to-dos (yours first) and things worth your attention.
- **Proofreading, search and export.** You can name speakers, mark which one is "我", merge speakers the ASR split in two, restore speakers to the recognized result, step through one speaker's sentences, edit sentences, run a keyword search (⌘K) and export to Markdown.
- **AI tools.** A read-only MCP server lets Claude Code and similar tools list, search and read your recordings, summaries and transcripts.
- **Sync.** Data is plain files in iCloud Drive, shared across several Macs. There is no server and no database.

The interface is SwiftUI; everything else (recording, library, pipeline, API clients) is Rust, connected through UniFFI. The requirements are in `openspec/specs/`, the design of each step in `openspec/changes/archive/`, and the development conventions are in `CLAUDE.md`.

## Install

Requirements:
- macOS 14.2 or later, with iCloud Drive turned on.
- Xcode 27 or later, selected with `xcode-select` (the Command Line Tools alone cannot build SwiftUI). No paid developer account is needed.
- [mise](https://mise.jdx.dev). `mise install` installs the Rust version pinned in `mise.toml`.

```bash
mise install   # first time only: Rust
make cert      # first time only: create the self-signed signing certificate "AudioNotes Dev"
make install   # build, sign and copy to /Applications/AudioNotes.app; quits the running app, but not while it records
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
2. Go to **设置** (Settings: the sliders at the bottom right of the sidebar, or ⌘,) and enter the Doubao speech API Key and the DeepSeek API Key. They are stored on this Mac in `~/Library/Application Support/AudioNotes/keys.json`, as plain text that only your user account can read, never in iCloud. Keys that an older version saved in the keychain are moved there on the first start; macOS may ask for permission one last time. Each Mac needs its own keys.
3. Click the red record button for the first time and allow both permissions:
   - **Microphone.**
   - **Screen & System Audio Recording.** Choose "仅系统录音" (System Audio Recording Only).

   When a recording starts, the app plays a short, quiet chime. If the recording does not pick up the chime, the System Audio Recording permission is probably missing. If the microphone delivers pure digital silence for 5 seconds, the Microphone permission is probably missing. In either case the app shows a warning bar with a button that opens System Settings. A quiet system channel alone (you are recording a voice memo, or the meeting has not started) does not trigger a warning.
4. In Settings you can turn on "保存或导入后自动语音识别" (auto-transcribe after save or import) and "识别完成后自动 AI 总结" (auto-summarize after transcription). These run only on the Mac that recorded or imported the recording.
5. **Notifications.** The first time you start a transcription or a summary (or turn on an automation switch), macOS asks whether AudioNotes may send notifications. Allow it to get notified when a transcription or summary finishes or fails. Settings → 这台 Mac shows the current permission and opens System Settings, where you can also turn notifications off.

## How to use

| Action | How |
| --- | --- |
| Record | Menu bar → 开始/结束录音, the red button at the bottom of the sidebar, or ⌘⇧R. Pause and continue: the button next to the time, the menu bar, or ⌘⇧P; the paused time is not in the file |
| Import audio | The `+` button above the search field, ⌘O, or drag files into the window. Accepts m4a, aac, mp3, wav, ogg/opus, amr and spx up to 500 MB |
| Search | ⌘K. Every term must match. A result found in the transcript opens at the sentence. Scoring: title 3, summary 2, transcript 1. The tag icon in the search field filters by tag |
| Rename | Click the title, type, and press Enter. A title you set by hand is never overwritten by the AI |
| The list | ↑ ↓ to move, space to play. Right-click a recording: 重命名, 开始/重新识别, 生成总结/重跑, 删除. ⌃⌘S hides the list; while recording, the controls move to the top left |
| Proofread | 转写 → right-click a speaker (or click the ⌄, or the name above a sentence): name, 标记为我, 还原. Point at a sentence and click the pencil to edit it: saved when you click elsewhere, Esc cancels, empty deletes the sentence. Click a time to play from there |
| People | While naming a speaker, pick someone: type characters, pinyin or its first letters (老张: `lz`), ↑ ↓ and Enter. Names you have used are there by themselves; add others in 设置 → 参会人. Click a person there to merge them into another one, in all recordings. The same name is the same person |
| Merge speakers | Name a speaker like an existing one (e.g. a second 小明): they become one person, 撤销 takes it back. 还原 on a speaker clears its name, "我" and merges; 全部还原 restores every speaker to the recognized result (sentence edits stay) |
| One speaker's sentences | Click a speaker: only their sentences are shown, and marked on the timeline, with 上一句 / 下一句 and 只播放 TA 说的. Click again for everybody |
| Recognize and summarize | On a new recording choose a template, add a background note if it helps (participants, project, terms), and click 识别并总结. Later: 重跑 on the summary asks whether to redo only the summary or everything; 重新识别 on the transcript redoes only the recognition. What is there stays until the new result is. 全部识别 above the list recognizes all recordings that never were, one after another; 停止 cancels those that have not started |
| Export | The share button at the top right: a `.md` file, or the share sheet |
| Hotwords | 设置 → 热词. Recognition gets them as hints, and summaries as the right way to write names. Type to find or add (paste several lines to add several), × deletes, 批量编辑 edits all as text. Shared by all your Macs |
| To-dos | Tick them off in the summary; the time next to one plays what was said. Done is remembered until the summary is written again |
| Misheard names | Text that sounds like a hotword but is written differently has a wavy line. Click it to correct it everywhere in the recording, title and summary included. 还原 below the summary undoes it |
| Delete | The trash button at the top right, or the right-click menu. The recording's folder moves to the Trash (its name starts with the date and time); put it back to have it in the list again |

When you quit while recording, the app asks first and saves the recording before quitting.

### Summary templates

There are four templates. Each one changes how the AI writes the note and what the summary sections are called; the note always addresses you as "你".

A summary starts with your to-dos and what deserves your attention; then the paragraphs, each with a heading; then the rest.

| Template | For | Names of the sections |
| --- | --- | --- |
| 会议 (default) | Meetings, calls, 1:1s | 值得你关注 · 重要结论 · 待办 · 要点 |
| 语音备忘 | Your own dictated thoughts, reviews and plans | 还没想清楚的 · 已经想清楚的 · 下一步 · 主要想法 |
| 访谈 | Job interviews (strengths and concerns), user interviews, research | 需要追问 · 评估与判断 · 后续跟进 · 关键发现 |
| 课程分享 | Lectures, trainings, tech talks, podcasts | 对你的启发 · 核心观点 · 可以去做 · 知识点 |

The template you pick is remembered on the recording and preselected next time. Recordings you have never summarized, and automatic summaries, use Settings → AI 总结 → 默认模板 (shared by all Macs). A summary keeps showing the sections of the template it was written with until you summarize again. Older Macs that have not been updated drop the template choice when they rewrite a file, so update every Mac.

### Notifications

When a transcription or summary finishes on this Mac, you get a notification: 识别完成 (or "正在生成 AI 总结" when auto-summarize takes over), 没有识别到说话内容, AI 总结已生成, or the failure reason. Clicking it opens the main window at that recording (the summary, the transcript, or the failed stage). Automatic retries are silent; only the final result is notified. Other Macs that see the result through iCloud stay quiet, and so does this Mac when you are already looking at that recording in the front window.

## Use with AI tools (MCP)

The app contains `audionotes-mcp`, a [Model Context Protocol](https://modelcontextprotocol.io) server that AI tools start over stdio. It reads the library directly, so the app does not have to be running.

**设置 → AI** has instructions for Claude Code, Claude Desktop, Codex, Cursor, VS Code / Copilot, Antigravity CLI, opencode, pi, Zed and other tools, with commands and configurations to copy. For Claude Code:

```bash
claude mcp add --scope user audionotes -- /Applications/AudioNotes.app/Contents/Helpers/audionotes-mcp
claude mcp remove --scope user audionotes   # to disconnect
```

For other tools, add a stdio server with that path as the command and no arguments. Then ask things like "上周的预算会定了什么" or "老张说的方案是什么，给我原话".

| Tool | Returns |
| --- | --- |
| `list_recordings` | Recordings, newest first: id, title, time, duration, tags, processing status. Filter by date and tag |
| `search_recordings` | Recordings matching all keywords (same rules as ⌘K), with the matching sentences, their times and speakers |
| `get_recording` | One recording's facts and its full AI summary |
| `get_transcript` | The transcript with your proofreading applied, in pages. Filter by speaker and time range |

- **Read-only.** It cannot change the library, start transcriptions or summaries, record, or read the API keys.
- **Privacy.** What a tool reads is sent to the model behind it. Connect it only to tools you would paste a transcript into.
- **Permission.** macOS decides access to iCloud Drive by the app that starts the server (your terminal, Claude, …) and may ask once. If access is refused, the tools answer with where to allow it.
- After `make install`, sessions that are already open keep using the old server until they are restarted.

To try it on a scratch library, add `--env AUDIO_NOTES_LIBRARY=$PWD/target/dev-library` before `--`.

## Data layout

```
iCloud Drive/AudioNotes/             shared by all Macs
  library.json                       protocol version
  settings.json  hotwords.txt  people.txt
  recordings/<YYYYMMDD-HHMMSS-xxxxxx>/
    audio.m4a  meta.json  transcript.json  edits.json  summary.json  job.json
~/Library/Application Support/AudioNotes/   this Mac only: device.json, journal/ (recording in progress)
~/Library/Logs/AudioNotes/app.log            log (debug runs: target/dev-local/logs)
```

`CLAUDE.md` describes the file formats and the sync rules: atomic writes, conflict copies, `run_id` guards, and which Mac executes a task. You can edit the files by hand. The app watches the folder and picks up changes within a few seconds.

## Development

```bash
make test                        # unit + integration tests for every crate
make lint                        # clippy -D warnings, swift-format
make fmt                         # format Rust and Swift
make dev                         # debug build against target/dev-library (never touches iCloud)
python3 scripts/seed-dev-library.py   # fill the dev library with 20 sample recordings
```

You can script the app without clicking, and it writes pictures of its own window (no screen-recording permission needed; while the display is asleep they are drawn without blur). `AN_APPEARANCE=light|dark` overrides the system appearance.

```bash
scripts/build-app.sh debug
AUDIO_NOTES_DEV_KEYS=1 AN_APPEARANCE=light AN_SNAPSHOT_DIR=/tmp/snaps AN_SCRIPT="select:0;tab:transcript;snap:t;page:settings;snap:s;quit" scripts/dev-run.sh
```

Available steps (`macos/Sources/AudioNotes/Dev/DevScript.swift`):
- `snap:NAME` (also writes `NAME-sheet.png` or `NAME-popover.png` when one is open), `state` (prints what the app is showing), `wait:MS`
- `select:N`, `tab:summary|transcript`, `page:hotwords|people|ai|settings|recordings`, `agent:ID` (the AI tool shown on the AI page), `search:TEXT`, `result:N` (opens the N-th), `focussearch`, `filter:TAG`, `sidebar:on|off`, `size:W,H`, `fullscreen`
- `play`, `playfrom:N`, `seek:MS`, `speed`
- `record`, `pause` (both toggle), `import:a|b`
- `tag:X`, `rename:X`, `editsentence:N|TEXT`, `exportmd`, `copyall` (prints the start of the text to copy), `auto:on|off`
- `todo:N`, `fix:WRONG|RIGHT`, `undo` (what the message at the bottom offers)
- `hotwordquery:TEXT`, `addhotwords:a\nb`, `removehotword:X`, `bulk:a\nb` (without text only opens the editor)
- `personquery:TEXT`, `addpeople:a\nb`, `removeperson:X`, `mergeperson:X` (opens the popover)
- `dialog:summary|rerunall|delete|asr`, `press:BUTTON` (in an alert), `key:esc|space|up|down|return|cmd-return`
- `speaker:N` (focus the N-th speaker, from 1), `speakername:N|NAME` (without a name only opens the editor), `speakertype:TEXT`, `speakerleave` (close the editor), `speakerme:N`, `speakerstep:next|prev`, `speakeronly:on|off`, `speakerreset:N|all`
- `template:ID`, `next` (the button under the progress), `all`, `stopall` (the queue)
- `runasr`, `runsummary:TEMPLATE|CONTEXT` (start a stage on the selected recording)
- `type:TEXT` (pastes into the field that has the cursor, without using the clipboard)
- `focusfield` (puts the cursor into the field of an open popover, so that `key` works in the background), `windows` (where the focus is)
- `hit:X,Y` (which views are at a point, without clicking)
- `click:X,Y`, `rclick:X,Y` (window points from the top left; the first click on an inactive window may only activate it, so run `activate` before)
- `stage-end:summary|transcript` (pretend a stage ended, to check the "being viewed" rule), `notify-status`
- `menubar`, `menus`, `bench` (times re-reading and drawing), `open`, `close`, `quit`

In a debug run started from a terminal, macOS attributes the microphone to the terminal app and may ask for permission there. To test recording with the app's own permissions, run the bundle on scratch folders:

```bash
make bundle
open -n -g dist/AudioNotes.app --env AUDIO_NOTES_LIBRARY=$PWD/target/dev-library --env AUDIO_NOTES_LOCAL=$PWD/target/dev-local --env AUDIO_NOTES_DEV_KEYS=1
```

To run the real pipeline inside the debug app with keys from the environment (nothing is saved): `AUDIO_NOTES_DEV_KEYS=1 ASR_API_KEY=… DEEPSEEK_API_KEY=… scripts/dev-run.sh`. Add `AUDIO_NOTES_API_BASE=http://127.0.0.1:9` to click through "start" flows with fake keys and no real calls.

System notifications need a bundle identifier, so they only work in the bundled app (`make install`). The debug binary writes `notification (disabled): …` to the log instead.

To check the real external APIs (costs a little; keys come from environment variables and are never printed):

```bash
ASR_API_KEY=… DEEPSEEK_API_KEY=… cargo run -p an-services --example live -- some.m4a
# a summary template on a real summary input (the text the app sends), printing the whole note:
DEEPSEEK_API_KEY=… SUMMARY_TEMPLATE=memo SUMMARY_INPUT=input.txt cargo run -p an-services --example live -- -
```

## Known limitations (beta)

- **Not notarized; self-signed only.** On another Mac, run `make cert && make install` there. Do not copy the `.app` across.
- **No dual-channel speaker hint.** Audio is sent to Doubao as a whole. It does not use left = me / right = others to mark "我" automatically.
- **Conflicting edits.** If two Macs edit the same field of the same recording while offline, the newer one wins.
- **Interrupted tasks are not taken over.** If a task is interrupted on another Mac for more than 5 minutes, it shows as "已中断". Rerun it by hand on any Mac.
- **Large libraries load slowly.** The library is loaded fully into memory at startup. A few thousand recordings is fine.

## Verification status

The following have been verified with the SwiftUI app:
- **Tests and lint:** all Rust tests pass; clippy and swift-format report nothing.
- **Interface:** every page, dialog and editing operation was driven by script on a scratch library, in light and dark appearance; also with 1500 recordings and a 5000-sentence transcript, at the minimum window size and in full screen.
- **Recording (bundled app):** pause and continue with the redesigned window. With the first SwiftUI version: start, menu bar timer and levels, a device change while recording, stop and save, quit while recording, and recovery after `kill -9`. The permissions granted to the previous version still applied.
- **Signing:** the designated requirement is the same as that of the GPUI version.

Verified earlier: one real call each to Doubao and DeepSeek (since then the summary prompt also asks for headings and the times of to-dos), and downloading an evicted iCloud file.

The MCP server is tested by starting the real program and talking to it over stdio, with both the old and the new MCP handshake. A 1.6 GB library (1000 one-hour recordings) takes about 2 s on the first call and well under a second after that.

Still to be checked by hand: see the unchecked items in `openspec/changes/archive/*/tasks.md`. They are:
- one real summary, to see that headings and times come out right;
- dragging files into the window, and real notifications (delivery and click-through);
- lid close and sleep while recording;
- separating two speakers in a real conversation;
- two-Mac sync testing;
- installing on another Mac;
- the MCP server on the real iCloud library (macOS access prompt, evicted files).
