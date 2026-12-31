# Design

## Context

动机见 proposal.md，行为见 `specs/notifications` 和 `specs/summary-templates`。和设计相关的现状如下。

**AI 总结：**
- 只有一套指令 `services/src/llm/prompt.rs::INSTRUCTIONS`，从 Go 版逐字搬来，经过生产验证。
- 输出 JSON schema 的字段是 title / summary / key_points / conclusions / action_items / attention，没有字段描述，各字段的含义完全由指令定义。
- 总结视图 `app/src/ui/transcript.rs` 和导出 `core/src/export.rs` 把分区名写死在代码里。

**Pipeline：**
- 自己不发事件。所有结果都通过 `Inner::commit` 写入：在事务里重读 `job.json`，用 run_id 和 holder 守卫，返回"闭包是否执行"。
- 写入后由 `Library` 广播 `LibraryEvent::Changed`。
- App 只监听这个事件，所以分不清变化来自本机 worker、iCloud 同步还是启动扫描。

**数据模型：**
- `Meta`、`Settings`、`SummaryFile` 都是 `#[serde(default)]` 的宽松解析，没有保留未知字段。
- `Settings::from_json` 遇到无法识别的值逐项回退默认值。

**App 现状：**
- 已有 objc2 0.6 / objc2-foundation 0.3 / objc2-app-kit 0.3。本机 registry 里有 `objc2-user-notifications 0.3.2`。
- `main.rs::open_main(cx, page)` 负责打开并激活主窗口。
- 开发运行（`scripts/dev-run.sh`）跑的是裸二进制，没有 bundle identifier。只有 `make bundle` / `make install` 产出的 .app 才有 bundle id。

## Goals / Non-Goals

**Goals:**
- 会议模板的请求体与现在逐字节相同，`prompt_is_the_go_prompt` 测试不改。
- 加模板不改输出结构，所以存储、总结视图结构、导出结构、`Summary` 类型都不动，只有分区名随模板变化。
- "阶段结束"的判定放在 pipeline 内部，和 run_id 守卫在同一处，可以用现有的假服务和假时钟做单元测试。
- 开发版没有 bundle id 时，通知功能自动降级为只写日志，不崩溃。

**Non-Goals:**
- 不做自定义模板、按标签自动选模板、模板级别的模型或推理强度。
- 不做 App 内的通知开关（交给系统设置按 App 管理），也不做通知的操作按钮。
- 不为其他 Mac 完成的任务发通知，也不为启动时已经结束的阶段补发。

## Decisions

### D1. 模板定义放在 `an-core`，指令放在 `an-services`

`core/src/template.rs`（纯逻辑，无 IO）：

```rust
pub enum SummaryTemplate { Meeting, Memo, Interview, Lecture }
impl SummaryTemplate {
    pub const ALL: [SummaryTemplate; 4];
    pub fn id(self) -> &'static str;              // "meeting" | "memo" | "interview" | "lecture"
    pub fn from_id(id: &str) -> Option<Self>;     // 精确匹配，trim 后比较
    pub fn name(self) -> &'static str;            // "会议" …
    pub fn description(self) -> &'static str;     // 一句说明，显示在对话框里
    pub fn labels(self) -> SectionLabels;         // attention / conclusions / actions / key_points
}
/// 本次总结用哪个模板：录音上的选择 > 默认模板 > 会议。
pub fn resolve(recording: &str, default: &str) -> SummaryTemplate;
```

`resolve` 的规则与 spec 一致：
- 录音字段非空且可识别：用它。
- 录音字段非空但无法识别：用会议。
- 录音字段为空：用默认模板；默认模板也无法识别时用会议。

指令在 `services/src/llm/prompt.rs` 中通过 `pub(crate) fn instructions(t: SummaryTemplate) -> &'static str` 取得，`Meeting` 返回原有的 `INSTRUCTIONS` 常量。

- 为什么不放在一起：`core` 被 UI 和导出依赖，不需要几 KB 的 prompt 文本；prompt 属于"外部 API 约定"，和 schema 放在一起，改动时更容易注意到要人工验证。
- 备选方案：放进资料库，做成可同步、可编辑的 `templates/*.md`。否决：本次不做自定义模板，这样会引入协议和校验负担。

### D2. 所有模板共用一份 JSON schema

- 共用 schema 后，`SummaryOutcome`、`Summary`、`summary.json`、视图结构、导出结构、`action_items_mine_first` 全都不用动。
- 分区名差异通过 `SectionLabels` 处理。"我的待办"在语音备忘里永远是 mine=true，在课程分享里表示"建议你做的"，视图逻辑不变。
- 备选方案：每个模板一套 schema（例如访谈加 `quotes`、面试加 `strengths/concerns`）。否决：会把存储、视图、导出都分叉成四份，收益只是少量结构化字段。原话可以直接写进要点，优势和顾虑可以写进结论。

### D3. 新模板的指令写成完整、独立的字符串

- 三套新指令都沿用会议指令的骨架：角色、输入说明、写法、各字段要求、只写有依据的内容。
- 输入说明（录音信息、`<<< >>>` 背景说明、说话人与"我"的约定、识别错误的纠正）和"你"的称呼规则原样复制。
- 变化的只有：
  - 开头一句，交代场景；
  - "站在读者立场取舍"的侧重点；
  - 各字段要求（按 spec 中"各模板的输出约定"写）；
  - title 的要求（例如语音备忘的标题点明主题和打算）。
- 不做"公共段落 + 场景段落"的拼接：拼接会让会议指令不再是一整段原文，也会让每套指令不能作为整体阅读和人工调优。重复几段文字的代价可以接受。
- 测试覆盖：
  - `Meeting` 的指令等于 Go 原文（沿用现有测试）。
  - 每套新指令都包含关键约束：`"你"`、`<<<`、`"未明确"`、相对日期规则。
  - 四套指令互不相同。

### D4. 资料库字段（协议 v1 的向后兼容扩展）

| 文件 | 新字段 | 写入方 | 默认值 |
|---|---|---|---|
| `meta.json` | `summary_template: String` | 用户（总结对话框），和 `summary_context` 同一次写入 | `""`（使用默认模板） |
| `summary.json` | `template: String` | pipeline 总结结果写入 | `""`（显示时按会议处理） |
| `settings.json` | `default_template: String` | 用户（设置页） | `"meeting"` |

- 三个字段都存 id 字符串，不存枚举，这样以后新增模板时旧版本也不会解析失败。
- 解析到 `SummaryTemplate` 只发生在使用处：`resolve` 用于运行，`from_id(..).unwrap_or(Meeting)` 用于显示。
- `Settings::from_json` 遇到无法识别的 `default_template`，按现有习惯回退为 `"meeting"`，这样设置页显示的就是实际生效的值。
- `summary_template` 写在 `meta.json` 里，原因：
  - 它和 `summary_context` 一样，是"用户对这条录音的总结偏好"；
  - 按"用户编辑写 meta，后台写 job/summary"的分工，它属于用户编辑；
  - 重跑识别不会清掉 `meta.json`，正好满足"保留选择"的要求。
- 实际使用的模板写进 `summary.json`，使显示只依赖总结文件本身，满足"改模板不影响已有总结"。

### D5. Pipeline：模板参数与解析时机

- `Pipeline::run_summary(id, context, template: SummaryTemplate)`：
  - 在 `start_summary` 现有的那次 `meta.json` 写入里，一并保存 `summary_template = template.id()`，只在值有变化时才写；
  - 校验和拒绝逻辑不变。
- `Inner::summarize` 在执行时用 `resolve(&rec.meta.summary_template, &settings.default_template)` 解析模板，和读取 `model` / `effort` 的时机一致。
  - 因此自动总结和重试都按执行那一刻的设置运行。
  - 解析结果随 `Outcome::Summarized` 带到 `apply`，写进 `SummaryFile.template`。
- `LlmService::summarize(key, model, effort, template, input)` 增加参数，`Client::summarize` 用 `prompt::instructions(template)` 取指令。fake LLM 记录收到的模板，供测试断言。

### D6. Pipeline 新增"阶段结束"事件

```rust
pub enum StageEnd {
    TranscriptionDone { speech: bool, summary_started: bool },
    SummaryDone,
    Failed { error: String },
}
pub struct StageEvent { pub id: String, pub stage: StageKind, pub end: StageEnd }
impl Pipeline { pub fn subscribe(&self) -> async_channel::Receiver<StageEvent>; }
```

- **判定位置：** 在 `Inner::apply` 里，由各个 `commit` 闭包在真正把阶段状态改成 `Done` / `Failed` 的地方，把事件写进闭包外的 `Option<StageEvent>`。
- **发出时机：** `commit` 返回 `Ok(true)` 后才发出，也就是事务已经提交，内存索引已经刷新。

这样自然满足 spec 的几条：
- 重试分支只改 `next_at` / `attempts`，不设事件。
- run_id 或 holder 不匹配、录音已删除时 `commit` 返回 `Ok(false)`，不发。
- 识别结果对应的 `task_id` 已变化时，闭包会直接 `return Ok(())`，事件不会被设置，所以 `Ok(true)` 也不代表一定有事件。
- 总结结果对应旧转写时返回 `Stale`，被转成 `Ok(false)`，不发。
- 只有本机 worker 会走到这里，所以别的 Mac 的变化、启动扫描都不会产生事件。

**事件里的两个附加字段：**
- `summary_started` 取自同一事务里 `maybe_auto_summarize` 是否真的新建了总结阶段（把它改为返回 bool）。
- `speech` 区分"没有识别到说话内容"。

**选型：**
- 事件通道用 `async_channel`（store 已经在用，pipeline 只需要声明依赖），和 `Library::subscribe` 的用法一致，App 侧用同样的方式监听。
- 备选方案：在 App 里对比前后两次 `LibraryEvent::Changed` 的 job 状态。否决：分不清来源是本机、同步还是启动，也看不到"被丢弃的过期结果"。

### D7. App 通知模块 `app/src/notify.rs`

**依赖：** 新增 `objc2-user-notifications = "0.3"`，开启 `UNUserNotificationCenter`、`UNNotificationRequest`、`UNMutableNotificationContent`、`UNNotificationSettings`、`UNNotificationResponse` 等 feature。另外用 `objc2::define_class!` 定义一个 delegate 类。

**降级：**
- 启动时 `NSBundle.mainBundle.bundleIdentifier` 为 nil（开发版裸二进制）时，`Notifier` 进入 `Disabled` 模式：只写日志 `notification (disabled): <标题> — <正文>`，权限状态显示"开发版不支持通知"。
- 原因：没有 bundle id 时调用 `currentNotificationCenter` 会抛出 ObjC 异常。

**delegate 的两个方法：**
- `willPresentNotification`：返回 Banner | List | Sound。菜单栏 App 常处于"激活"状态，不实现这个方法的话，前台时系统会吞掉通知。"正在看时不打扰"在发送前就已判断过，这里无条件展示。
- `didReceiveNotificationResponse`：从 `userInfo` 取出 `recording` 和 `target`（`summary` / `transcript` / `stage`），通过 `async_channel` 发给 GPUI 侧的监听任务，然后立即调用 completion handler。
  - 在 delegate 里不碰 GPUI：它可能在 GPUI 回调之外被调用，拿不到 `App` 上下文。
  - GPUI 侧收到后调用 `open_main(cx, None)`，再让主视图 `select(id)` 并切换到对应的 tab；录音不存在时只打开窗口。

**发送规则：**
- 请求 identifier 为 `"{recording}:{stage}"`。同一录音同一阶段的新通知会替换旧的，避免"失败→重跑成功"留下两条。
- 声音用系统默认声音。

**权限：**
- `Notifier::ensure_authorized()`：状态为 `NotDetermined` 时才调用 `requestAuthorizationWithOptions(Alert | Sound)`。
- 调用点：
  - `ops::run_transcription` 和 `open_summary_dialog` 的确认处；
  - 设置页打开自动化开关时；
  - 启动时任一自动化开关已打开。
- `authorization_status()` 通过 `getNotificationSettingsWithCompletionHandler` 异步取得，结果缓存在 `Notifier` 里。设置页打开时和 App 激活时刷新。
- "打开系统设置"按钮执行 `open x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=<bundle id>`。

**内容：** 正文模板放在 `notify.rs` 的纯函数 `fn content(title, &StageEvent) -> (String, String)` 里，单元测试覆盖。失败原因截断到 80 个字符。

### D8. App 的接线

`state.rs` 在创建 pipeline 后订阅 `StageEvent`。收到事件时：
1. 从 `Library` 取录音的**当前**标题。事件在提交之后发出，所以总结改写后的标题已经生效。
2. 如果主窗口是 active，且主视图选中的就是这条录音，就跳过（spec："正在看时不打扰"）。
3. 否则交给 `Notifier::post`。

**UI 改动：**
- **总结对话框（`ops::open_summary_dialog`）：** 在背景说明上方加一个 `style::segmented`（会议 | 语音备忘 | 访谈 | 课程分享），下方一行灰字显示所选模板的说明。预选 `resolve(meta, settings)`。确认时把模板传给 `run_summary`。
- **设置页「AI 总结」卡片：** 新增"默认模板"行，同样用 `segmented`，写入 `settings.json.default_template`。新增「通知」卡片：权限状态 capsule + "打开系统设置"按钮。
- **总结视图（`transcript.rs`）和导出（`export.rs`）：** 改用 `SummaryTemplate::from_id(&sf.template).unwrap_or(Meeting).labels()`。底部改为"由 {model} 按「{name}」模板生成"。`ExportNote` 增加模板字段。

**调试：** `AN_SCRIPT` 新增 `stage-end:<recording-id>:<summary|transcription|silent|fail>` 步骤，构造 `StageEvent` 走 D8 的完整流程。在开发版里可以通过日志验证内容和"正在看时不打扰"，弹出效果只能在安装版里人工验证。

## Risks / Trade-offs

- **[自签名 App 的通知授权]** UNUserNotificationCenter 只需要 bundle id，不要求开发者证书，但没在本机验证过。
  → 实现第一步先做一个最小验证：`make install` 后申请权限并发一条测试通知（tasks 1.x），不通过就停下来报告。备选是 `NSUserNotification`：已废弃，但在 macOS 14+ 上仍可用。
- **[旧版本丢字段]** 还没升级的 Mac 重写 `meta.json` / `settings.json` 时会丢掉 `summary_template` / `default_template`，结果退回默认或会议模板，不会损坏数据。
  → 在 README 里说明多台 Mac 同时升级。不升级协议版本，因为这个后果可以接受，而升级会让旧版本直接拒绝打开资料库。
- **[新指令的质量]** 三套新指令没有像会议指令那样经过生产验证。
  → 指令的单元测试只保证结构约束。每套模板至少用一条真实录音人工跑一次并调整，这一步会花钱，作为人工任务列出。
- **[事件与界面竞争]** 事件在提交后发出，App 收到时 `LibraryEvent::Changed` 也已经发出，所以通知里的标题和界面状态一致。如果两个事件处理先后交错，最坏情况是"正在看时不打扰"按旧的选中状态判断，影响只是多弹或少弹一条通知。
- **[通知过多]** 开着自动总结时，一条录音会依次收到"识别完成，正在生成总结"和"总结已生成"两条通知。这是用户明确要求的行为。identifier 按阶段区分，两条都会保留在通知中心。

## Migration Plan

- 不需要数据迁移。旧录音和旧总结没有模板字段，按会议处理，显示与现在相同。
- 归档顺序：先归档 `macos-audio-notes-app`，再归档本 change。
- 回滚：回到旧版本即可。新字段会被忽略，下次重写时被丢弃。
