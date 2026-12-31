# AudioNotes

macOS 菜单栏应用：录下线上会议，转成文字，再写出 AI 总结。

<img src="docs/screenshot.png" width="1180" alt="主窗口：左边是录音列表，右边是一场会议的 AI 总结，有待办和值得关注的事（示例数据）">

- **录音。** 在菜单栏点一下，就把麦克风（左声道）和系统声音（右声道）录进同一个立体声 M4A。切换音频设备时录音会跟着切换，App 崩溃也不会丢录音，合上盖子或 Mac 进入睡眠时会自动保存。
- **语音识别。** 使用豆包（火山引擎）的录音文件识别，支持区分说话人和热词。
- **AI 总结。** 由 DeepSeek 写成一份给你看的笔记，直接用“你”称呼你：要点、结论、待办（你的排在前面）和值得你关注的事。
- **校对、搜索和导出。** 可以给说话人起名字、标记哪个是“我”、合并被识别成两个人的同一位说话人、还原成识别结果、逐句听某一个人说的话、修改句子、用关键词搜索（⌘K），以及导出 Markdown。
- **AI 工具。** 自带只读的 MCP 服务，Claude Code 等工具可以用它列出、搜索和阅读你的录音、总结和转写。
- **同步。** 数据是 iCloud 云盘里的普通文件，几台 Mac 共用。没有服务器，也没有数据库。

界面用 SwiftUI 写，其余部分（录音、资料库、处理流程、API 客户端）都是 Rust，两边通过 UniFFI 连接。功能要求在 `openspec/specs/`，每一步的设计在 `openspec/changes/archive/`，开发约定在 `CLAUDE.md`。

## 安装

发布的版本在 [Releases](https://github.com/shawn-bluce/audio-notes/releases)：下载 zip，解压后把 `AudioNotes.app` 移到“应用程序”。只支持 Apple 芯片的 Mac。App 没有公证，第一次打开会被拦下，需要到系统设置 → 隐私与安全性点“仍要打开”；每次更新后，macOS 可能会重新询问麦克风和系统录音权限。

想自己编译，或想让权限在更新后一直有效，按下面的步骤安装。

需要：
- macOS 14.2 或更高版本，并打开 iCloud 云盘。
- Xcode 27 或更高版本，并用 `xcode-select` 选中（只有 Command Line Tools 无法编译 SwiftUI）。不需要付费的开发者账号。
- [mise](https://mise.jdx.dev)。`mise install` 会安装 `mise.toml` 里指定版本的 Rust。

```bash
mise install   # 只需第一次：安装 Rust
make cert      # 只需第一次：创建自签名证书“AudioNotes Dev”
make install   # 编译、签名并复制到 /Applications/AudioNotes.app；会退出正在运行的 App，但正在录音时会拒绝安装
open /Applications/AudioNotes.app
```

### 为什么要自签名证书

macOS 按 App 的签名身份记录麦克风和系统录音权限。临时签名（`codesign -s -`）每次编译都会变，所以每次重新编译后都要重新授权。

`make cert`（运行 `scripts/create-signing-cert.sh`）用 openssl 创建一个名为 `AudioNotes Dev` 的代码签名证书，并导入登录钥匙串。之后每次 `make bundle` 都用它签名。App 的签名要求固定为 `identifier "dev.audionotes.app" and certificate leaf = H"…"`，重新编译也不会变。

说明：
- 系统不信任这个证书，`security find-identity` 会显示 `CSSMERR_TP_NOT_TRUSTED`。本机签名不受影响，不用处理。
- 第一次签名时，钥匙串可能会要求输入登录密码，选“始终允许”。
- 每台 Mac 各自创建证书。权限本来也是每台 Mac 分别授予的。
- 想用别的身份签名，运行 `make bundle SIGN_IDENTITY="…"`。

### 第一次启动

1. 打开 App。菜单栏出现波形图标，同时打开主窗口。
2. 进入**设置**（侧边栏右下角的滑块图标，或 ⌘,），填写豆包语音识别和 DeepSeek 的 API Key。Key 以明文存在本机的 `~/Library/Application Support/AudioNotes/keys.json`，只有你的用户账号能读，不会放进 iCloud。旧版本存在钥匙串里的 Key 会在第一次启动时移过来，macOS 可能会最后询问一次权限。每台 Mac 都要各自填写。
3. 第一次点红色的录音按钮时，允许两项权限：
   - **麦克风。**
   - **录屏与系统录音。** 选“仅系统录音”。

   开始录音时，App 会播放一声很轻的提示音。如果录音里没有收到它，多半是缺少系统录音权限；如果麦克风连续 5 秒完全没有信号，多半是缺少麦克风权限。这两种情况下，App 都会显示警告和打开系统设置的按钮。只是系统声音安静（比如在录语音备忘，或会议还没开始）不会警告。
4. 在设置里可以打开“保存或导入后自动语音识别”和“识别完成后自动 AI 总结”。它们只在录音或导入的那台 Mac 上执行。
5. **通知。** 第一次开始识别或总结（或打开自动化开关）时，macOS 会询问是否允许 AudioNotes 发送通知。允许后，识别或总结完成、失败时都会通知你。设置 → 这台 Mac 会显示当前的权限，并能打开系统设置，在那里也可以关掉通知。

## 使用

| 操作 | 方法 |
| --- | --- |
| 录音 | 菜单栏 → 开始/结束录音，侧边栏底部的红色按钮，或 ⌘⇧R。暂停和继续：时间旁边的按钮、菜单栏，或 ⌘⇧P；暂停的时间不会录进文件 |
| 导入音频 | 搜索框上方的 `+`、⌘O，或把文件拖进窗口。支持 m4a、aac、mp3、wav、ogg/opus、amr 和 spx，最大 500 MB |
| 搜索 | ⌘K。每个词都必须命中。转写命中的结果会直接打开到那一句。计分：标题 3、总结 2、转写 1。搜索框里的标签图标可以按标签筛选 |
| 改标题 | 点标题，输入后按回车。手动改过的标题不会被 AI 覆盖 |
| 录音列表 | ↑ ↓ 移动，空格播放。右键一条录音：重命名、开始/重新识别、生成总结/重跑、删除。⌃⌘S 隐藏列表；录音时，控制按钮会移到左上角 |
| 校对 | 转写 → 右键说话人（或点 ⌄，或点句子上方的名字）：起名字、标记为我、还原。把指针移到句子上，点铅笔修改：点别处保存，Esc 取消，清空就是删除这一句。点时间从那里播放 |
| 参会人 | 给说话人起名字时可以直接选人：输入汉字、拼音或首字母（老张：`lz`），用 ↑ ↓ 和回车选择。用过的名字会自动出现，其他人在设置 → 参会人里添加。在那里点一个人，可以把 TA 合并到另一个人，所有录音一起改。名字相同就是同一个人 |
| 合并说话人 | 起一个和别的说话人相同的名字（比如第二个小明），两位就合并成一个人，可以撤销。对说话人点“还原成识别结果”会清除名字、“我”的标记和合并；“全部还原”把所有说话人恢复成识别结果（句子的修改会保留） |
| 只听一个人 | 点说话人：只显示 TA 说的句子，并在时间轴上标出，可以用“上一句 / 下一句”跳转，或打开“只播放 TA 说的”。再点一次显示所有人 |
| 识别和总结 | 新录音先选模板，需要时补充背景（参与者、项目、术语），再点“识别并总结”。之后在总结页点“重跑”，可以选只重跑总结还是全部重跑；转写页的“重新识别”只重做识别。新结果出来之前，原来的内容都保留。列表上方的“全部识别”会逐条识别所有还没识别过的录音，“停止”取消还没开始的 |
| 导出 | 右上角的分享按钮：导出 `.md` 文件，或打开系统分享菜单 |
| 热词 | 设置 → 热词。识别时会优先用这些写法，总结时用来纠正人名。输入可以查找或添加（粘贴多行会添加多个），× 删除，“批量编辑”把全部热词当文本编辑。所有 Mac 共用 |
| 待办 | 在总结里勾选；点旁边的时间，播放当时说的话。勾选状态会一直保留，直到重新生成总结 |
| 听错的名字 | 读音和热词一样但写法不同的文字会有波浪线。点一下，整条录音里全部改正，包括标题和总结。总结下方可以还原 |
| 删除 | 右上角的垃圾桶按钮，或右键菜单。录音的文件夹会移到废纸篓（名字以日期和时间开头），放回原处就会重新出现在列表里 |

录音时退出 App，会先询问，保存录音后再退出。

### 总结模板

一共四种模板，决定 AI 怎样写这份笔记，以及总结里各部分叫什么。不管用哪种，都用“你”称呼你。

总结先列出你的待办和值得你关注的事，然后是带小标题的正文，最后是其他部分。

| 模板 | 适合 | 各部分的名称 |
| --- | --- | --- |
| 会议（默认） | 会议、通话、1:1 | 值得你关注 · 重要结论 · 待办 · 要点 |
| 语音备忘 | 自己口述的想法、复盘和计划 | 还没想清楚的 · 已经想清楚的 · 下一步 · 主要想法 |
| 访谈 | 招聘面试（优势和顾虑）、用户访谈、调研 | 需要追问 · 评估与判断 · 后续跟进 · 关键发现 |
| 课程分享 | 讲座、培训、技术分享、播客 | 对你的启发 · 核心观点 · 可以去做 · 知识点 |

选过的模板会记在录音上，下次自动选中。从没总结过的录音和自动总结使用设置 → AI 总结 → 默认模板（所有 Mac 共用）。已有的总结一直按生成时的模板显示，直到重新总结。没有升级的 Mac 改写文件时会丢掉模板选择，所以请把每台 Mac 都升级。

### 通知

识别或总结在这台 Mac 上完成时，你会收到通知：识别完成（自动总结接着开始时，会说明正在生成 AI 总结）、没有识别到说话内容、AI 总结已生成，或失败的原因。点通知会打开主窗口并定位到那条录音的总结、转写或失败的阶段。自动重试时不通知，只通知最终结果。通过 iCloud 看到结果的其他 Mac 不会通知；你正在前台看这条录音时，这台 Mac 也不会通知。

## 接入 AI 工具（MCP）

App 里带有 `audionotes-mcp`，这是一个 [Model Context Protocol](https://modelcontextprotocol.io) 服务，由 AI 工具通过 stdio 启动。它直接读取资料库，不需要 App 在运行。

**设置 → AI** 里有 Claude Code、Claude Desktop、Codex、Cursor、VS Code / Copilot、Antigravity CLI、opencode、pi、Zed 等工具的接入步骤，命令和配置可以直接复制。以 Claude Code 为例：

```bash
claude mcp add --scope user audionotes -- /Applications/AudioNotes.app/Contents/Helpers/audionotes-mcp
claude mcp remove --scope user audionotes   # 断开
```

其他工具：添加一个 stdio 服务，命令填上面的路径，不带参数。然后就可以问“上周的预算会定了什么”，或“老张说的方案是什么，给我原话”。

| 工具 | 返回 |
| --- | --- |
| `list_recordings` | 录音列表，新的在前：编号、标题、时间、时长、标签、处理状态。可以按日期和标签筛选 |
| `search_recordings` | 命中所有关键词的录音（规则和 ⌘K 相同），以及命中的句子、时间和说话人 |
| `get_recording` | 一条录音的基本信息和完整的 AI 总结 |
| `get_transcript` | 校对后的转写，分页返回。可以按说话人和时间范围筛选 |

- **只读。** 它不能修改资料库、开始识别或总结、录音，也读不到 API Key。
- **隐私。** 工具读到的内容会发给它背后的模型。只接入你愿意把转写贴进去的工具。
- **权限。** macOS 按启动服务的 App（你的终端、Claude 等）决定能否访问 iCloud 云盘，可能会询问一次。被拒绝时，工具的回答会说明去哪里允许。
- `make install` 之后，已经打开的会话仍在用旧的服务，重启会话后才会更新。

想用测试资料库试一下，在 `--` 前面加上 `--env AUDIO_NOTES_LIBRARY=$PWD/target/dev-library`。

## 数据存放

```
iCloud Drive/AudioNotes/             所有 Mac 共用
  library.json                       协议版本
  settings.json  hotwords.txt  people.txt
  recordings/<YYYYMMDD-HHMMSS-xxxxxx>/
    audio.m4a  meta.json  transcript.json  edits.json  summary.json  job.json
~/Library/Application Support/AudioNotes/   只在这台 Mac：device.json、keys.json、journal/（正在录的音）
~/Library/Logs/AudioNotes/app.log            日志（开发时在 target/dev-local/logs）
```

文件格式和同步规则见 `CLAUDE.md`：原子写入、冲突副本、`run_id` 校验，以及任务由哪台 Mac 执行。这些文件可以手动修改，App 会监视文件夹，几秒内就能反映出来。

## 开发

```bash
make test                        # 所有 crate 的单元测试和集成测试
make lint                        # clippy -D warnings、swift-format
make fmt                         # 格式化 Rust 和 Swift
make dev                         # 用 target/dev-library 运行调试版（不会碰 iCloud）
python3 scripts/seed-dev-library.py   # 往开发资料库里放 20 条示例录音
```

每次推送到 `master`，GitHub Actions 都会在 macOS 上运行 `make test`（`.github/workflows/test.yml`）。

发布新版本：先改 `Cargo.toml` 里的 `version` 并推送，再推送同名的 tag。只有 `v` 开头的 tag 会触发发布（`.github/workflows/release.yml`）：测试通过后编译，把 App 的压缩包放到 Releases。tag 和版本号不一致时会直接失败。

```bash
git tag v0.1.0 && git push origin v0.1.0
```

不用点击，也能用脚本操作 App，并让它给自己的窗口截图（不需要录屏权限；显示器睡眠时，截图没有模糊效果）。`AN_APPEARANCE=light|dark` 可以指定外观，不跟随系统。

```bash
scripts/build-app.sh debug
AUDIO_NOTES_DEV_KEYS=1 AN_APPEARANCE=light AN_SNAPSHOT_DIR=/tmp/snaps AN_SCRIPT="select:0;tab:transcript;snap:t;page:settings;snap:s;quit" scripts/dev-run.sh
```

可用的步骤（`macos/Sources/AudioNotes/Dev/DevScript.swift`）：
- `snap:NAME`（有对话框或弹窗时，还会写出 `NAME-sheet.png` 或 `NAME-popover.png`）、`state`（打印 App 正在显示的内容）、`wait:MS`
- `select:N`、`tab:summary|transcript`、`page:hotwords|people|ai|settings|recordings`、`agent:ID`（AI 页面上显示的工具）、`search:TEXT`、`result:N`（打开第 N 条结果，从 0 开始）、`focussearch`、`filter:TAG`、`sidebar:on|off`、`size:W,H`、`fullscreen`
- `play`、`playfrom:N`、`seek:MS`、`speed`
- `record`、`pause`（都是切换）、`import:a|b`
- `tag:X`、`rename:X`、`editsentence:N|TEXT`、`exportmd`、`copyall`（打印要复制的文字的开头）、`auto:on|off`
- `todo:N`、`fix:WRONG|RIGHT`、`undo`（执行底部消息里的操作）
- `hotwordquery:TEXT`、`addhotwords:a\nb`、`removehotword:X`、`bulk:a\nb`（不带文字时只打开编辑器）
- `personquery:TEXT`、`addpeople:a\nb`、`removeperson:X`、`mergeperson:X`（打开弹窗）
- `dialog:summary|rerunall|delete|asr`、`press:BUTTON`（点对话框里的按钮）、`key:esc|space|up|down|return|cmd-return`
- `speaker:N`（只看第 N 位说话人，从 1 开始）、`speakername:N|NAME`（不带名字时只打开编辑框）、`speakertype:TEXT`、`speakerleave`（关闭编辑框）、`speakerme:N`、`speakerstep:next|prev`、`speakeronly:on|off`、`speakerreset:N|all`
- `template:ID`、`next`（进度下方的按钮）、`all`、`stopall`（全部识别的队列）
- `runasr`、`runsummary:TEMPLATE|CONTEXT`（对选中的录音开始识别或总结）
- `type:TEXT`（粘贴到光标所在的输入框，不占用剪贴板）
- `focusfield`（把光标放进弹窗的输入框，这样 `key` 在后台也能用）、`windows`（打印焦点在哪里）
- `hit:X,Y`（打印某个位置上有哪些视图，不点击）
- `click:X,Y`、`rclick:X,Y`（从窗口左上角算起的坐标；窗口不在最前面时，第一次点击可能只会激活它，所以先运行 `activate`）
- `stage-end:summary|transcript`（假装某个阶段结束，用来检查“正在查看时不通知”的规则）、`notify-status`
- `menubar`、`menus`、`bench`（测量重新读取和绘制的耗时）、`open`、`close`、`quit`

从终端启动调试版时，macOS 会把麦克风算在终端名下，可能会在那里询问权限。要用 App 自己的权限测试录音，请让打包好的 App 使用测试目录：

```bash
make bundle
open -n -g dist/AudioNotes.app --env AUDIO_NOTES_LIBRARY=$PWD/target/dev-library --env AUDIO_NOTES_LOCAL=$PWD/target/dev-local --env AUDIO_NOTES_DEV_KEYS=1
```

要在调试版里用环境变量里的 Key 跑真实流程（不会保存任何 Key）：`AUDIO_NOTES_DEV_KEYS=1 ASR_API_KEY=… DEEPSEEK_API_KEY=… scripts/dev-run.sh`。加上 `AUDIO_NOTES_API_BASE=http://127.0.0.1:9`，就能用假 Key 走一遍“开始”流程，而不发出真实请求。

系统通知需要应用标识，所以只有打包后的 App（`make install`）能发送。调试版会在日志里写 `notification (disabled): …`。

检查真实的外部 API（会产生少量费用；Key 从环境变量读取，不会打印出来）：

```bash
ASR_API_KEY=… DEEPSEEK_API_KEY=… cargo run -p an-services --example live -- some.m4a
# 用真实的总结输入（App 发送的文本）测试某个模板，并打印完整的笔记：
DEEPSEEK_API_KEY=… SUMMARY_TEMPLATE=memo SUMMARY_INPUT=input.txt cargo run -p an-services --example live -- -
```

## 已知限制（测试版）

- **没有公证。** 从 Releases 下载的 App 是临时签名，第一次打开要手动允许，更新后可能要重新授权。自己编译的用自签名证书；在另一台 Mac 上请运行 `make cert && make install`，不要直接复制 `.app`。
- **不用声道判断说话人。** 音频整体发给豆包，不会根据“左声道是我、右声道是别人”自动标记“我”。
- **编辑冲突。** 两台 Mac 离线时改了同一条录音的同一项内容，以较新的为准。
- **中断的任务不会自动接手。** 另一台 Mac 上的任务中断超过 5 分钟后显示“已中断”，可以在任意一台 Mac 上手动重跑。
- **资料库很大时启动较慢。** 启动时会把整个资料库读进内存，几千条录音没有问题。

## 验证情况

SwiftUI 版本已经验证过：
- **测试和检查：** Rust 测试全部通过，clippy 和 swift-format 没有报告问题。
- **界面：** 用脚本在测试资料库上操作过每个页面、对话框和编辑功能，包括浅色和深色外观；还测过 1500 条录音、5000 句的转写、最小窗口和全屏。
- **录音（打包后的 App）：** 新界面下的暂停和继续。第一个 SwiftUI 版本测过：开始录音、菜单栏的计时和音量、录音时切换设备、停止并保存、录音时退出，以及 `kill -9` 之后的恢复。之前版本得到的权限仍然有效。
- **签名：** 签名要求和 GPUI 版本相同。

更早验证过：豆包和 DeepSeek 各一次真实调用（之后总结的提示词又增加了小标题和待办的时间），以及下载被 iCloud 移出本机的文件。

MCP 服务的测试会启动真实程序，通过 stdio 和它通信，新旧两种 MCP 握手都测过。1.6 GB 的资料库（1000 条一小时的录音）第一次调用大约 2 秒，之后远不到 1 秒。

还需要手动检查的，见 `openspec/changes/archive/*/tasks.md` 里没有勾选的项目：
- 一次真实的总结，确认小标题和时间正确；
- 把文件拖进窗口，以及真实的通知（送达和点击跳转）；
- 录音时合上盖子和进入睡眠；
- 在真实对话中区分两位说话人；
- 两台 Mac 之间的同步；
- 在另一台 Mac 上安装；
- MCP 服务读取真实的 iCloud 资料库（macOS 的权限询问、被移出本机的文件）。

## 许可证

[MIT](LICENSE)
