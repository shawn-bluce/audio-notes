# Tasks

## 1. 通知可行性验证（先做，不通过就停下报告）

- [x] 1.1 在 `crates/app/Cargo.toml` 加 `objc2-user-notifications = "0.3"` 及所需 feature，写一个最小的 `notify.rs`：
  - 检测 bundle id；
  - 有 bundle id 时，申请权限并发一条固定的测试通知（通过临时的 `AN_SCRIPT` 步骤 `notify-test` 触发）。

  验证：
  - `cargo build -p audio-notes` 通过；
  - `make install` 后运行，系统弹出权限申请并显示测试通知，日志记下授权结果；
  - 用 `scripts/dev-run.sh` 运行开发版时不崩溃，只写一行 `notification (disabled)` 日志。

## 2. 模板定义（an-core）

- [x] 2.1 新增 `crates/core/src/template.rs`：
  - `SummaryTemplate`（Meeting / Memo / Interview / Lecture）及其 `id`、`from_id`、`name`、`description`、`labels`、`ALL`；
  - `resolve(recording, default)`。

  在 `lib.rs` 导出。验证：单元测试覆盖
  - id 往返；
  - `from_id` 对空串、未知值、带空格的处理；
  - `resolve` 的四种情况（录音可识别 / 录音未知 → 会议 / 录音为空用默认 / 默认也未知 → 会议）；
  - 会议的分区名等于"值得你关注 / 重要结论 / 待办 / 要点"。
- [x] 2.2 `export.rs`：`ExportNote` 增加模板，分区标题改用模板的 `labels()`，底部改为"由 {model} 按「{name}」模板生成"。验证：
  - 现有导出测试更新为新文字（会议模板下"值得关注"变为"值得你关注"）；
  - 新增一条访谈模板的导出测试，断言四个分区标题。

## 3. 资料库字段（an-store）

- [x] 3.1 `Meta.summary_template`、`SummaryFile.template`、`Settings.default_template` 三个字段，带 serde 默认值；`Settings::from_json` 把无法识别的 `default_template` 回退为 `"meeting"`。验证 store 单元测试覆盖：
  - 旧 JSON 缺字段时取默认值；
  - 未知模板 id 回退；
  - 序列化往返。
- [x] 3.2 更新 CLAUDE.md 的 "Library protocol v1" 一节：`meta.json` 的字段列表加上 `summary_template`，`summary.json` 加上 `template`，`settings.json` 加上 `default_template`。说明这三个字段都是向后兼容的扩展，多台 Mac 要一起升级。验证：文档里字段和代码一致。

## 4. 总结指令（an-services）

- [x] 4.1 在 `llm/prompt.rs` 新增 `MEMO`、`INTERVIEW`、`LECTURE` 三套完整指令，按 spec「各模板的输出约定」和 design D3 编写。新增 `instructions(SummaryTemplate)`，其中 `Meeting` 返回原 `INSTRUCTIONS`。验证：
  - `prompt_is_the_go_prompt` 不改且通过；
  - 新测试断言每套新指令都包含"你"、`<<<`、"未明确"和相对日期规则；
  - 四套指令两两不同。
- [x] 4.2 `Client::summarize(template, input)` 改用 `instructions(template)`。验证：fake server 测试分别断言会议模板请求体的 `instructions` 等于 Go 原文、访谈模板等于 `INTERVIEW`，schema 两次都相同。

## 5. Pipeline：模板传递

- [x] 5.1 `LlmService::summarize` 增加 `template` 参数；`Pipeline::run_summary(id, context, template)` 把 `summary_template` 和 `summary_context` 放在同一次 `meta.json` 写入，值不变时不写。验证 pipeline 测试：
  - 运行后 `meta.summary_template` 等于所选 id；
  - 只改模板也会写入；
  - 重跑语音识别后模板保留。
- [x] 5.2 `Inner::summarize` 在执行时用 `resolve(meta, settings)` 解析模板，交给 LLM，并写进 `SummaryFile.template`。验证 fake LLM 记录的模板，覆盖：
  - 录音上的模板生效；
  - 录音为空时用默认模板；
  - 自动总结用默认模板；
  - 未知 id 走会议；
  - `summary.json` 的 `template` 与实际所用一致。

## 6. Pipeline：阶段结束事件

- [x] 6.1 新增 `StageEvent` / `StageEnd` 和 `Pipeline::subscribe()`（async_channel）。按 design D6 在 `apply` 的各个提交闭包里设置事件，`commit` 返回 `Ok(true)` 后才发出。`maybe_auto_summarize` 改为返回是否启动了总结。验证 pipeline 测试分别断言：
  - 识别完成发 `TranscriptionDone`，`speech` 和 `summary_started` 正确；
  - 静音发 `speech=false`；
  - 总结完成发 `SummaryDone`；
  - 最终失败发 `Failed`，并带错误文字；
  - 可重试错误安排重试时不发；
  - 重跑后的旧结果不发；
  - 录音删除后的结果不发；
  - 旧转写的总结结果不发。
- [x] 6.2 双 Mac 测试：两个 pipeline 实例共享临时资料库，A 完成总结时只有 A 的订阅者收到事件，B 重新扫描后不收到。验证：新测试通过，`make test` 全绿。

## 7. App：通知

- [x] 7.1 完善 `notify.rs`：
  - `Notifier`（Enabled / Disabled）；
  - `ensure_authorized`；
  - 缓存的 `authorization_status`；
  - `post(recording, title, target, body)`，identifier 为 `{recording}:{stage}`；
  - 纯函数 `content(title, &StageEvent)`，失败原因截断到 80 字。

  去掉 1.1 的临时步骤。验证：`content` 的单元测试覆盖
  - 识别完成；
  - 识别完成并自动开始总结；
  - 没有说话内容；
  - 总结完成；
  - 两种失败；
  - 截断；
  - 不包含转写或总结正文。
- [ ] 7.2 delegate：
  - `willPresentNotification` 返回 Banner | List | Sound；
  - `didReceiveNotificationResponse` 把 `{recording, target}` 发到 GPUI 侧；GPUI 侧调用 `open_main`，选中录音并切到总结页、转写页或阶段卡片，录音不存在时只打开窗口。

  验证（安装版，人工）：
  - 关掉主窗口后点击通知，窗口打开并定位到这条录音；
  - 删除录音后点击旧通知，不报错。
- [x] 7.3 `state.rs` 订阅 `StageEvent`：取录音当前标题；主窗口 active 且选中的就是这条录音时跳过，其余交给 `Notifier::post`。新增 `AN_SCRIPT` 步骤 `stage-end:<id>:<summary|transcription|silent|fail>`。验证：开发版用脚本分别在"选中该录音"和"选中别的录音"两种状态下触发，日志里前者显示跳过，后者显示 `notification (disabled): …`，内容正确。
- [ ] 7.4 在以下调用点接上权限申请：
  - `ops::run_transcription` 确认处；
  - 总结对话框确认处；
  - 设置页打开自动化开关时；
  - 启动时任一自动化开关已打开。

  设置页新增「通知」卡片：显示权限状态 capsule（已允许 / 未允许 / 尚未询问 / 开发版不支持），未允许时显示"打开系统设置"按钮。验证：
  - 开发版截图（`snap`）看到「通知」卡片显示"开发版不支持"；
  - 安装版人工确认首次手动识别时弹出权限申请，拒绝后卡片显示"未允许"，按钮能打开系统设置的通知页。
- [x] 7.5 文档：README 的使用说明加入通知（何时弹、点击跳转、在系统设置里关闭）；CLAUDE.md 加一段说明：通知只在 bundle 版可用，开发版降级为日志，`stage-end` 脚本步骤怎么用。验证：文档描述与实际行为一致。

## 8. App：模板 UI

- [x] 8.1 总结对话框：在背景说明上方加模板 `segmented`，下面一行显示模板说明。预选 `resolve(meta, settings)`，确认时传给 `run_summary`。右键菜单和详情页都打开同一个对话框，不用另外改。验证：开发版用假 Key 打开对话框截图（浅色、深色各一张），确认四个选项和说明文字没有溢出；切到"访谈"并确认后，`meta.json` 的 `summary_template` 为 `interview`（不实际调用 API：确认前停在对话框，或用 `AUDIO_NOTES_DEV_KEYS` 加不可达的 base URL）。
- [x] 8.2 设置页「AI 总结」卡片加"默认模板"行，写入 `settings.json`。验证：截图看到这一行；切换后 `target/dev-library/settings.json` 里的 `default_template` 随之变化。
- [x] 8.3 总结视图按 `summary.json.template` 显示分区名，底部改为"由 {model} 按「{name}」模板生成"。验证：用 `scripts/seed-dev-library.py` 造出会议、语音备忘、访谈、课程分享和无模板字段的旧总结各一份，截图确认分区名符合 spec 的对照表，无模板字段的那份与会议相同。
- [x] 8.4 README 的使用说明加入场景模板（四套模板各适合什么、在哪里选、默认模板）。验证：文档与界面一致。

## 9. 整体验证

- [x] 9.1 `make test`、`make lint`（workspace all-targets，以及 `--features snapshot`）全部通过，`make bundle` 成功。
- [ ] 9.2 人工（花钱，需要用户参与）：用真实录音分别跑语音备忘、访谈、课程分享模板各一次，检查：
  - 输出是否符合 spec 的取向；
  - 用"你"称呼；
  - 没有编造内容。

  必要时调整 `prompt.rs` 里对应的指令，但不改会议指令。
- [ ] 9.3 人工：在安装版上走一遍完整流程：开着自动总结录一段音 → 收到"识别完成，正在生成总结" → 收到"AI 总结已生成" → 点击后跳到总结页；在前台看着这条录音重跑总结时不弹通知。

## Workflow follow-up

- 先归档 `macos-audio-notes-app`（它还有 5 个人工任务），再归档本 change。
- 归档后检查 `openspec/specs/notifications` 和 `openspec/specs/summary-templates` 的内容。
