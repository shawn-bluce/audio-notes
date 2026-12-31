# Proposal

## Why

语音识别和 AI 总结都要跑几分钟到几十分钟，现在用户只能自己记着回来看；失败了（Key 失效、余额不足、识别超时）可能好几天都没发现。另外 AI 总结只有一套"会议"指令，用来整理一个人的语音备忘、面试/用户访谈或课程分享时，"参会人""结论""待办分配"这些结构并不合适，笔记的价值打了折扣。

beta 版刻意没做"完成时的系统通知"（见 `macos-audio-notes-app` 的 proposal）。用户在日常使用中明确提出需要它，所以本次推翻这一项。

## What Changes

- **处理完成通知**：
  - 语音识别或 AI 总结在本机跑完（成功或最终失败）时，发一条 macOS 系统通知，点击通知打开主窗口并定位到这条录音。
  - 只在实际执行任务的那台 Mac 上通知；中途自动重试不通知。
  - 用户正看着这条录音时不再弹通知。
  - 通知权限在第一次开始识别或总结时申请；设置页显示通知权限状态，没有授权时提供跳转系统设置的入口。
- **场景模板**：
  - 内置 4 套 AI 总结模板：会议（默认，沿用现有指令，一字不改）、语音备忘、访谈（面试 / 用户访谈 / 调研）、课程分享（讲座 / 培训 / 技术分享）。
  - 每套模板有自己的指令和总结视图分区名，输出结构（JSON schema）保持不变。
  - 总结对话框里可以选择模板，所选模板保存在录音上，下次总结时预选。
  - 设置页新增"默认模板"，自动总结和没有选过模板的录音使用它。
  - 总结结果记录生成时使用的模板。总结视图和 Markdown 导出按这个模板显示分区名，之后改模板不会影响已有总结的显示。
- **资料库协议 v1 的向后兼容扩展**：
  - `meta.json` 新增 `summary_template`；
  - `summary.json` 新增 `template`；
  - `settings.json` 新增 `default_template`。
  - 字段缺失或取值无法识别时都按"会议"处理，不升级协议版本。

## Capabilities

### New Capabilities

- `notifications`：本机处理完成（成功 / 最终失败）时的系统通知：触发条件、通知内容、点击跳转、免打扰规则、权限申请与状态展示。
- `summary-templates`：AI 总结的场景模板：内置模板列表、模板的选择与保存（录音级 + 默认）、各模板的输出约定、总结视图与导出按模板显示分区名、资料库中的模板字段。

### Modified Capabilities

（无）

`openspec/specs/` 目前为空：beta 的 capability（`ai-summary`、`app-settings`、`library-storage` 等）还在未归档的 `macos-audio-notes-app` change 里，无法写 MODIFIED delta。本次改动的行为全部放在上面两个新 capability 中，并在其中写明对 `ai-summary` 的扩展：

- 总结对话框增加模板选择；
- 总结视图的分区名由固定文字改为由模板决定（会议模板下与现在完全相同）。

归档顺序：先归档 `macos-audio-notes-app`，再归档本 change。

## Impact

- **`crates/core`**：
  - 新增模板定义：id、中文名、说明、视图分区名。
  - `export` 改为按模板输出分区标题。
- **`crates/services`**：
  - `llm/prompt.rs` 新增 3 套指令，现有 `INSTRUCTIONS` 保持原样。
  - `Client::summarize` 接收模板参数。
- **`crates/store`**：`Meta`、`SummaryFile`、`Settings` 新增字段，宽松解析。
- **`crates/pipeline`**：
  - `run_summary` 增加模板参数。
  - `LlmService::summarize` 增加模板参数。
  - 新增"阶段结束"事件订阅，只在本机提交成功的最终结果时发出。
  - 测试覆盖：事件时机、重试不发事件、过期结果不发事件、模板传递与回退。
- **`crates/app`**：
  - 新增 `notify.rs`（UNUserNotificationCenter）和对应的 delegate。
  - 新增依赖 `objc2-user-notifications`。
  - 总结对话框、设置页、总结视图要改动。
  - 新增 debug 脚本步骤，用来模拟阶段结束。
- **兼容性**：
  - 旧版本 App 读到新字段会忽略。
  - 但旧版本重写 `meta.json` / `settings.json` 时会丢掉新字段，模板退回默认。
  - 多台 Mac 应同时升级。
- **成本**：没有新增 API 调用。模板只改变指令文本，非会议模板的指令需要用真实录音人工验证效果（花钱，手动跑）。
