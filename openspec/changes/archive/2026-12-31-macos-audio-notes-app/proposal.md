# Proposal

## Why

现在"录会议"和"整理录音"分在两个工具里：`arec`（Rust CLI）负责录麦克风 + 系统声音，`audio_notes`（Go + SvelteKit，部署在服务器）负责转写、总结、检索。录完要手动上传，权限还绑在终端 App 上。用户是纯单机用户，不需要远程访问，所以把两者合成一个 macOS 原生 App（GPUI，**全部用 Rust，只有一套技术栈**），数据以普通文件放在 iCloud Drive，多台 Mac 共用。

## What Changes

- 新建一个 Cargo workspace，产出一个 macOS `.app`：菜单栏常驻图标负责开始/停止录音，主窗口负责浏览、校对、搜索、设置。
- 把 `arec` 的录音内核（CoreAudio 采集、双声道、AGC、AAC 编码、崩溃恢复 journal、设备跟随、睡眠管理）拷进来改成库；**不再保留 arec CLI**，也**不再生成 `_c` 静音压缩版**。
- 用 Rust 重新实现 `audio_notes` 中**最重要的那部分功能**（不是 1:1 复刻）：豆包录音文件识别（说话人分离、热词）、DeepSeek 总结（背景说明、自动改标题）、转写校对、关键词搜索、标签、单条 Markdown 导出、自动化。audio_notes 的 Go 代码只作为行为和 API 踩坑知识的参考，新项目里没有任何 Go 代码。界面不复刻 WebUI，以简洁为准。
- **不用数据库**：每条录音一个文件夹，存在 `iCloud Drive/AudioNotes/` 下；多台 Mac 通过 iCloud 同步，记录每个任务在哪台 Mac 上执行，避免重复执行。
- API Key 存 macOS 钥匙串，不进 iCloud。
- **不做**的 audio_notes 功能：
  - 账号/登录/限流、API Key 与 base64 上传接口、服务器备份、浏览器录音与麦克风选择、多语言（只用简体中文）、自定义主题（跟随系统明暗）
  - AI 语义搜索、全部导出 zip、完成时的系统通知、按日期区间筛选、"使用 AI 标题"按钮
  - 总结过期检测，以及把后来起的说话人名字替换进旧总结（改了之后想更新就重新总结）
  - 播放器的 ±5/10/60 秒跳转按钮
  - 多 Mac 之间自动接管中断的任务（中断的任务由用户手动重跑）
- 不迁移现有 audio_notes 的数据。旧录音需要的话用"导入音频"重新导入。
- 双声道录音直接交给 ASR，不做声道拆分识别（豆包是否支持以后再验证）。

## Capabilities

### New Capabilities

- `recording`：在菜单栏开始/停止录音；把麦克风（左声道）和系统声音（右声道）录成双声道 M4A；崩溃恢复、跟随默认设备、睡眠与合盖处理；权限缺失提示。
- `library-storage`：iCloud Drive 中的资料库目录与文件布局、原子写入、多台 Mac 间的变更感知、冲突副本处理、云端文件按需下载。
- `recording-management`：录音列表、导入外部音频、播放、重命名、标签与按标签筛选、删除。
- `processing-pipeline`：每条录音的"录制/导入 → 语音识别 → AI 总结"阶段状态机、运行规则、自动化、记录任务在哪台 Mac 执行、中断后续跑。
- `transcription`：调用豆包录音文件识别（说话人分离 + 热词），结果保存、重试与轮询策略；热词管理。
- `transcript-review`：转写稿查看与校对：说话人命名、标记"我"、逐句修改、点句跳播、复制全文。
- `ai-summary`：调用 DeepSeek 生成写给用户的结构化总结、背景说明、自动改标题。
- `search`：本地关键词搜索。
- `export`：单条录音导出 Markdown。
- `app-settings`：钥匙串中的 API Key、同步的偏好设置（自动化开关、模型、推理强度）、界面外观。

### Modified Capabilities

无（项目里还没有现成的 spec）。

## Impact

- **新代码**：本仓库（`learn-and-think`）新建 Cargo workspace，包括 `recorder`、`core`、`store`、`services`、`pipeline`、`app` 六个 crate，以及打包签名脚本。
- **复用来源**：`~/Workstation/audio_record_cli`（Rust，代码拷贝后改造，原仓库可归档）；`~/Workstation/audio_notes` 的 `CLAUDE.md` 和源码只作参考（提示词、ASR 参数、搜索打分、导出格式），不复用代码。
- **外部服务**：Volcengine `openspeech.bytedance.com`（`volc.seedasr.auc`）、DeepSeek Responses API。音频会发给 Volcengine，转写稿会发给 DeepSeek 做总结。
- **系统依赖**：macOS 14.2+（Core Audio process tap）；麦克风与"仅系统录音"TCC 权限；iCloud Drive 已开启；本机自签名代码签名证书（保证重新编译后 TCC 授权不失效）。
- **主要 Rust 依赖**：`gpui`、`gpui-component`、`objc2` 系列（AppKit / AVFoundation / Foundation）、`ureq`、`serde_json`、`security-framework`、`notify`（FSEvents）。
