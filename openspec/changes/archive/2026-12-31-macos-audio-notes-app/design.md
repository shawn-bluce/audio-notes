# Design

## Context

动机见 proposal.md，行为要求见 `specs/`。这里只记录会影响实现方式的现状和约束：

- **arec**（`~/Workstation/audio_record_cli`，约 3.9k 行 Rust）：`coreaudio.rs`（process tap + 聚合设备）、`session.rs`（`Supervisor` 负责设备跟随和重连）、`writer.rs`（writer 线程做混音、重采样、AGC，再编码写 journal）、`journal.rs` / `m4a.rs` / `finalize.rs`（ADTS journal 转成 M4A，并恢复残留的 journal）、`power.rs`（阻止空闲睡眠，监听合盖和睡眠）、`encoder.rs` / `convert.rs` / `resample.rs` / `agc.rs`。和终端绑在一起的部分有：`main.rs` 里的主循环和 ctrlc、`ui.rs`、`meter.rs` 中的 `StatusLine`、`session.rs` / `power.rs` / `output.rs` 中直接调用 `ui::warning` 的地方。`silence.rs`、`finalize::compact`、`output::compact_path` 只为 `_c` 文件服务。
- **audio_notes**（Go + SvelteKit）：业务规则和外部 API 的踩坑知识都记在它的 `CLAUDE.md` 和 `backend/internal/{asr,llm,summarize,search,export,textfmt}` 里。这些只是**行为参考**：新项目全部用 Rust，没有 Go 代码，也不运行 Go 进程。范围按"重要的 80%"裁剪，不做 1:1 复刻（裁掉的内容见 proposal）。
- 运行环境：macOS 14.2+；不做 App Store / 公证（没有付费开发者账号），本机自签名；数据放在普通的 iCloud Drive 文件夹里，不用 ubiquity container。
- 本仓库目前是空的（只有 openspec），本次是从零开始的新项目。

## Goals / Non-Goals

**Goals:**
- 除了 `app`，其他 crate 都不依赖 GPUI，可以用 `cargo test` 单独测试；外部 API 用假服务器测试。
- 录音链路保留 arec 已经验证过的行为（防丢失、跟随设备、睡眠处理），尽量少改。
- 把资料库文件当作和多台 Mac 共享的协议来设计：格式写清楚，并且带版本号。

**Non-Goals:**
- 不做 App Store 分发、公证、自动更新、多用户。
- 不做声道拆分识别和本地 ASR。
- 不复刻 WebUI 的布局和组件；不支持 i18n 和自定义主题。
- 不做全局快捷键、麦克风选择、录音暂停。
- 不迁移旧数据。
- 不做语义搜索、zip 导出、系统通知、多 Mac 自动接管任务、总结过期检测。

## Decisions

### D1. Workspace 与 crate 划分

```
Cargo.toml (workspace)
crates/
  recorder/  arec 内核改造成库。只依赖 objc2 / core-foundation，不依赖 GPUI
  store/     资料库：路径、数据模型（serde）、原子写入、扫描、监听、冲突处理、按需下载
  services/  asr（豆包）、llm（DeepSeek 总结）。纯 HTTP，可以注入 base URL
  core/      纯逻辑：说话人编号和标签、textfmt、关键词搜索、Markdown 导出、校验规则
  pipeline/  阶段状态机、租约、worker 线程、自动化；依赖 store + services + core
  app/       GPUI 界面、菜单栏、播放、钥匙串、打包
```

比讨论阶段多拆了一个 `core`：audio_notes 里纯逻辑的部分（`summarize.Speakers`、`search`、`export`、`textfmt`）在 Go 版也是独立的纯包，单独拆出来以后，可以直接用 Go 版的测试用例对照验证。**备选方案**是只用一个 crate 加多个 module：编译最快，但 GPUI 的编译时间会拖慢所有测试，而且边界不够清楚，所以不采用。

### D2. 并发模型：阻塞式 HTTP + 专用线程，不用 tokio

GPUI 用自己的 executor（macOS 上基于 GCD），和 tokio 是两套运行时。`pipeline` 起一个调度线程（tick 循环，等价于 Go 版的 `step()` + `Wake()`），实际的 HTTP 请求在短生命周期的工作线程里用 `ureq` 阻塞执行。UI 和 pipeline 之间用 `async-channel` 通信：UI 发 `Command`（运行阶段、删除、热词变化等），pipeline 发 `Event`（阶段状态变化）。UI 端在 `cx.spawn` 里 `recv().await`，收到后更新 GPUI 的 Entity。

- 豆包提交需要把音频 base64 编码后放进 JSON。用 `ureq` 的流式 body（自定义 `Read`：先写 JSON 前缀，再边读文件边 base64 编码，最后写 JSON 后缀），内存占用不随文件大小增长，对应 Go 版的 `Submit`。
- **备选方案**：用 reqwest 加一个独立的 tokio runtime。功能足够，但多一个运行时和桥接层，而这个场景并发很低（单用户，同一时间只有几个任务），没有必要。

### D3. 资料库文件格式（库协议 v1）

```
AudioNotes/
  library.json      {"version":1}，App 只读写自己认识的版本
  settings.json     {"auto_transcribe":false,"auto_summarize":false,"model":"deepseek-flash","effort":"low"}
  hotwords.txt      一行一个，UTF-8
  recordings/<id>/  id = "20261106-143012-a1b2c3"（本地时间 + 6 位随机十六进制）
    audio.<ext>     m4a/mp3/wav/…，写入后不再修改
    meta.json       {title, title_manual, created_at(RFC3339 带时区), duration_ms, source:"recorded"|"imported",
                     mime, tags[], summary_context, origin_device}
    transcript.json {run_id, utterances[{start_ms,end_ms,speaker,text}], text, raw}  每次识别整个覆盖
    edits.json      {transcript_run, speaker_names{id:name}, me, overrides{index:text}}
    summary.json    {title, summary, key_points[], conclusions[], action_items[{task,owner,due,mine}],
                     attention[], model, transcript_run, created_at}
    job.json        {transcription: Stage, summary: Stage}
                    Stage = {state:"idle|queued|running|done|failed", error, run_id, holder{device_id,device_name},
                             heartbeat_at, attempts, next_at, task_id, submitted_at}
```

要点：
- **按写入方拆文件**：用户编辑只写 `meta.json` 和 `edits.json`；后台任务只写 `transcript.json`、`summary.json`、`job.json`。同一个文件很少会被两台 Mac 同时写。
- **`run_id` 用来防止过期结果写回**（对应 Go 版"所有 worker 写入都带上预期的 status 和 task id 作为条件"）：每次启动语音识别都生成新的 `transcript_run`，`edits.json` 和 `summary.json` 都记录自己属于哪一次识别。识别完成时，如果 `job.json` 里的 `run_id` 已经变了（被重跑或删除），这次结果就丢弃。`edits.json` 的 `transcript_run` 和当前识别对不上时，视为空的校对数据。这样一来，"重跑识别时清空校对"不需要再去写 `edits.json`。
- `created_at` 写成带时区的 RFC3339。按日期筛选、显示星期几都用本机时区换算。
- `meta.json.origin_device` 是保存或导入这条录音的设备 ID，自动化只在这台设备上触发（spec：processing-pipeline / 自动化）。

### D4. 内存索引 + 文件监听（不用 SQLite 缓存）

`store::Library` 启动时在后台线程扫描 `recordings/*/`，把 meta、job、summary、edits 和转写的纯文本载入内存，构建 `HashMap<RecordingId, Recording>`，然后用 `notify`（FSEvents）监听整个资料库。收到事件后防抖约 300ms，只重新读取变化的录音文件夹，再通知 UI 刷新。个人资料库规模在几千条以内，全部放内存（大约几十 MB 文本）可以接受。关键词搜索直接在内存里做。

**备选方案**：用本地 SQLite 做索引，见讨论阶段的方案 2。它要处理缓存和文件不一致的问题，现在的数据量用不上，所以不采用。

### D5. 原子写入与冲突处理

- 写入：在同一目录下写 `.<name>.tmp-<rand>`，`fsync` 之后 `rename` 过去。启动时清理残留的 `.tmp-*`。
- 冲突副本：iCloud 会生成 `meta 2.json` 这样的文件。扫描时，对每个已知文件名，把 `^<stem>( \d+)?\.json$` 这些候选都找出来，取 mtime 最新的一份 `rename` 成正式文件名，删掉其余的。
- 读改写（改标签、改句子等）都在 App 内用每条录音一把的互斥锁串行执行。跨 Mac 不加锁，依赖上面的冲突处理兜底；会丢的只是同一秒内两台 Mac 对同一个文件的编辑，单用户场景下可以接受。

### D6. 记录任务在哪台 Mac 执行（简化租约）

- 设备 ID：首次启动时生成 UUID，存在 `~/Library/Application Support/AudioNotes/device.json`，同时记录 `Host::localizedName` 作为显示名。
- 某台 Mac 开始执行一个阶段时，写入 `job.json`：`state=running, holder=本机, heartbeat_at=now, run_id=新值`。运行期间每 30 秒刷新一次 `heartbeat_at`。
- 状态判断（纯函数，放在 `pipeline`）：
  - holder 是本机 → 本机调度线程继续执行。重启后，语音识别有 `task_id` 的只查询、不重新提交；总结没有远程任务，直接重跑。
  - holder 是别的 Mac，且心跳在 5 分钟内 → 显示"正在 <设备名> 上进行"，本机不执行。
  - holder 是别的 Mac，且心跳超过 5 分钟 → 显示"已中断（<设备名>）"，等用户手动重跑。重跑就是一次普通的启动：生成新的 `run_id`，holder 改成本机。
- **不做自动接管**，所以没有多台 Mac 同时接管的竞争。剩下的边界情况是：用户在 B 上手动重跑后，A 又上线并完成了旧任务。这时靠 `run_id` 守卫把 A 的旧结果丢掉，数据不会错。

### D7. Recorder 库的接口

```rust
pub struct Recorder;               // 进程内单例
impl Recorder {
    pub fn recover_orphans(journal_dir) -> Vec<Result<Saved>>;     // 启动时调用
    pub fn start(journal_dir) -> Result<RecordingHandle>;
}
pub struct RecordingHandle { pub levels: Arc<Levels>, pub events: Receiver<RecEvent> /* Started, DeviceSwitched, Reconnecting, Silent{mic,system}, PowerStop(reason), Error */ }
impl RecordingHandle { pub fn elapsed(&self) -> Duration; pub fn stop(self) -> Result<Saved>; }
pub struct Saved { pub m4a_path: PathBuf, pub started_at: DateTime<Local>, pub frames: u64 }
```

改造步骤：
1. 去掉 `ui.rs`、`StatusLine`、`silence.rs`、`compact` 相关代码和 clap/ctrlc。原来调用 `ui::warning` 的地方改成发 `RecEvent`。
2. 把 `main.rs` 的主循环（100ms tick：轮询 `power.stop_reason()`、`devices.poll()`、检测第一段音频）搬进 recorder 自己的控制线程。
3. `stop()` 按原来的停止顺序执行：先停 IO，再让 writer 排空，然后 remux 成 M4A，最后 `power.release()`。

remux 生成的 M4A 先放在本机 journal 目录，由 `app` 调用 `store` 移进 `recordings/<id>/audio.m4a`。先写元数据，后放音频，会让其他 Mac 看到一条"没有音频"的录音，所以顺序是：先把音频拷进新文件夹，再写 `meta.json`。扫描时，没有 `meta.json` 的文件夹视为"同步中或未完成"，不显示；如果它在本机存在超过 1 小时，就作为孤儿文件夹清理掉。

### D8. 界面结构（GPUI + gpui-component）

- **菜单栏**：`objc2-app-kit` 的 `NSStatusItem`，菜单项通过 `define_class!` 定义的 target 发 `Command` 到 GPUI。录音中每秒更新标题（`● 12:34`）。菜单内的电平用一个自定义 `NSView` 绘制，或者先用文字简化显示，见 Risks。
- **激活策略**：没有窗口时是 `Accessory`（不显示 Dock 图标），打开主窗口时切到 `Regular`，关闭最后一个窗口时切回去。关闭窗口不会退出 App。
- **主窗口**：左右两栏。左栏顶部是搜索框（⌘K）和录音按钮，下面是标签筛选和录音列表。右栏是详情：标题（可编辑）、标签、播放器、三个阶段的状态和操作，再下面是"总结 / 转写"两个页签。热词和设置放在独立的窗口或面板里，通过菜单栏和主窗口的按钮打开（⌘,）。
- **播放**：用 `objc2-av-foundation` 的 `AVAudioPlayer`，`app` 里放一个全局的 `Player` Entity，保证同一时间只有一个在播放。只提供播放/暂停、拖动进度条和点句跳播。用 GPUI 定时器（约 100ms）读取 `currentTime`，驱动进度条和当前句高亮。
- **钥匙串**：`security-framework` 的 generic password（service 为 `dev.audionotes.app`，account 为 `asr` / `deepseek`）。

### D9. 外部 API 行为照搬 Go 版

`services::asr` 和 `services::llm` 的请求格式、header、状态码判断、`ssd_version:"300"`、热词以 JSON 字符串形式放进 `corpus.context`，以及 Responses API 的 `json_schema` 约束，都逐条对照 Go 源码和 `CLAUDE.md` 实现。总结的 instructions（中文提示词）**原文照搬**，因为它们是在线上验证过的。两个 client 都允许注入 base URL，测试时用 `tiny_http` 起假服务器，对应 Go 版 `pipeline_test.go` 的做法。

### D10. 打包与签名

用 `Makefile` 加脚本组装 `.app`：`target/release/audio-notes` → `AudioNotes.app/Contents/MacOS/`，并放入 `Info.plist`（`LSUIElement` 不设置，靠运行时切换激活策略；包含 `NSMicrophoneUsageDescription`、`NSAudioCaptureUsageDescription`、`CFBundleIdentifier=dev.audionotes.app`）和图标。用 `codesign --force --deep --sign "$SIGN_IDENTITY"` 签名，`SIGN_IDENTITY` 默认是本机钥匙串里一个名为 `AudioNotes Dev` 的自签名代码签名证书。README 写明怎么创建这个证书。签名身份不变，TCC 授权在重新编译后就不会失效。

### D11. 测试策略

- `core`：纯函数单元测试，用例从 Go 版测试移植（说话人编号、标签、搜索打分和片段、Markdown 渲染、文件名）。
- `store`：用临时目录测试原子写入、扫描、冲突副本合并、损坏文件跳过，以及监听事件的防抖。
- `services`：用假服务器测试状态码分支、重试分类，以及流式 base64 body 是否正确（解码后和原文件逐字节一致）。
- `pipeline`：用假服务 + 临时资料库 + 可注入的时钟，覆盖状态机、运行规则、心跳与"进行中 / 已中断"的判定、重启续跑、`run_id` 守卫、自动化只在源设备触发。用两个不同设备 ID 的 pipeline 实例共享同一个目录，模拟两台 Mac。
- `recorder`：沿用 arec 已有的单元测试（journal 解析、m4a、resample、agc）。真实录音链路靠手动验证，没法自动化。
- `app`：不写 UI 自动化测试，每个任务组都列出手动验证步骤。真实的 ASR 和 DeepSeek 调用要花钱，只在明确需要时手动跑一次。

## Risks / Trade-offs

- [GPUI 和 gpui-component 都是 0.x，API 变动频繁、文档少] → 版本锁死在 `Cargo.lock`。第一个任务组先做一个最小窗口加菜单栏的验证，确认 GPUI 版本和 gpui-component 版本兼容，确认 NSStatusItem 能和 GPUI 的 NSApplication 共存，确认能切换激活策略。
- [菜单栏里的实时电平需要自定义 NSView，用 objc2 实现成本较高] → 先用文字或 Unicode 方块显示电平（`▮▮▮▯▯`，每秒刷新），主窗口里再用 GPUI 画完整的电平条。
- [iCloud 同步有延迟：用户在 B 上重跑时，A 可能还没看到新的 `run_id`，于是写回了旧结果] → 读取时以 `job.json` 的 `run_id` 为准，`transcript.json` / `summary.json` 的 run 和它对不上就视为不存在，等 B 的结果覆盖。最坏情况是多花一次 API 费用，数据不会损坏。
- [iCloud 冲突时采用"最新 mtime 胜出"，可能丢掉一次编辑] → 单用户同时在两台 Mac 编辑同一条录音的概率很低。冲突时只记日志，不提示用户。
- [占位文件：在 macOS 14+ 的 FileProvider 下，读取 dataless 文件会自动触发下载，可能阻塞扫描线程] → 扫描在后台线程进行。对音频文件只做 `metadata` 检查，不读内容；需要读音频时，先 `startDownloadingUbiquitousItem` 然后轮询下载状态，加超时。
- [豆包内联 base64 的大小上限没有文档] → 和 Go 版一样，上限设为 500 MB；超出时由接口报错。
- [自签名证书的 TCC 行为] → 第一个任务组里就验证：重新编译并重新签名后，麦克风和系统录音权限是否还在。如果失效，退而用"固定 designated requirement"的方式签名。
- [内存索引在资料库很大时变慢] → 可以接受。以后如果需要，再在 store 内部加本机缓存，不改变库协议。

## Migration Plan

不涉及数据迁移。上线步骤：在每台 Mac 上 `make bundle && make install`（复制到 `/Applications`），首次打开时授予麦克风和系统录音权限，填写 API Key。确认新 App 稳定后，归档 `audio_record_cli` 仓库，停掉 audio_notes 的服务器部署（停服务前先用 audio_notes 自己的"全部导出"留一份备份）。回滚方式：新 App 不修改旧系统，直接回到旧工具即可。

## Open Questions

- 豆包 `volc.seedasr.auc` 能不能按声道分开识别，用来自动标记"我"？用户已决定以后再看，不影响本次范围。
