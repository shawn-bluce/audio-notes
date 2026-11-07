# Tasks

## 1. 脚手架与技术验证

- [x] 1.1 在仓库根目录建 Cargo workspace（`crates/{recorder,core,store,services,pipeline,app}`），加 `.gitignore` 并 `git init`；验证：`cargo build --workspace` 通过
- [x] 1.2 在 `app` 中引入 `gpui` 和 `gpui-component`，选出能一起编译的版本并锁定；做一个空白主窗口加一个按钮；验证：`cargo run -p app` 能显示窗口，`Cargo.lock` 已提交
- [x] 1.3 在同一个进程里用 `objc2-app-kit` 创建 NSStatusItem 和菜单，点击菜单项通过 `async-channel` 通知 GPUI 打开或关闭主窗口，关闭窗口时切换为 Accessory 激活策略；验证：手动操作菜单可以打开、关闭窗口，关闭后 Dock 图标消失，App 不退出
- [x] 1.4 写 `Makefile` 的 `bundle` 和 `install` 目标及 `Info.plist`（包含麦克风和系统录音的用途说明），用 `SIGN_IDENTITY` 签名；README 写明怎么创建 `AudioNotes Dev` 自签名证书；验证：`make bundle` 生成的 `.app` 能启动，`codesign -dv` 显示的是该证书
- [ ] 1.5 验证 TCC 授权在重新编译后是否保留：在 `.app` 里请求麦克风权限，授权之后重新 `make bundle` 再启动；验证：第二次启动不再弹授权框（如果失效，按 design 的 Risks 调整签名方式后重测），结论写进 README

## 2. recorder：arec 内核改造成库

- [x] 2.1 把 arec 的 `coreaudio/session/writer/journal/m4a/finalize/power/encoder/convert/resample/agc/audio/meter(Levels)` 拷进 `crates/recorder`，删掉 `ui.rs`、`StatusLine`、`silence.rs`、`finalize::compact`、`output::compact_path` 和 clap/ctrlc 依赖；验证：`cargo test -p recorder` 通过（迁移 arec 原有的单元测试）
- [x] 2.2 原来所有 `ui::warning` / `eprintln!` 改成发 `RecEvent`（Started、DeviceSwitched、Reconnecting、Silent{mic,system}、PowerStop、Error），并为"录音开始 5 秒后某路仍是纯数字零 → 发 Silent"写单元测试；验证：`cargo test -p recorder` 覆盖 Silent 判定
- [x] 2.3 实现 `Recorder::start(journal_dir) -> RecordingHandle` 和 `RecordingHandle::stop() -> Saved`：控制线程跑原 `main.rs` 的 100ms tick，负责电源停止、设备 poll 和记录第一段音频时间；`stop` 保持原来的停止顺序（停 IO → writer 排空 → remux → 释放电源断言）；验证：写一个 `examples/rec.rs`，录 10 秒后停止，生成的 M4A 用 `afinfo` 检查为 AAC 24 kHz 双声道，时长约 10 秒
- [x] 2.4 实现 `Recorder::recover_orphans(journal_dir)`：把残留的 journal 转成 M4A，转换失败的保留原文件；验证：单元测试用一段截断的 journal fixture 恢复出合法 M4A；手动 `kill -9` 正在录音的 example 后运行 recover 能得到文件
- [ ] 2.5 手动验证设备跟随与电源：录音中切换默认输出设备不中断；录音中执行 `pmset sleepnow` 后录音被保存；验证：按 recording spec 的"录音中切换耳机""录音中合盖"两个场景各操作一次并记录结果

## 3. core：纯逻辑

- [x] 3.1 实现共享数据类型（Utterance、SpeakerNames、Summary、ActionItem 等，带 serde）和校验函数（标题 1–200 字符，标签规范化，说话人名 ≤32，句子 ≤2000，背景说明 ≤1000，热词规则）；验证：单元测试覆盖每条规则的边界（参照 Go 版 handlers 的测试）
- [x] 3.2 实现说话人编号与标签：按首次出现编号、跳过空句、"我" / "名字（我）" / 名字 / "说话人 N"；验证：从 Go 版 `summarize` 和 web 的 `transcript.ts` 测试中移植编号和标签相关的用例并通过
- [x] 3.3 实现 textfmt（日期时间、星期、`m:ss`/`h:mm:ss`、单行化）和转写全文（`[m:ss] 标签: 文字`）；验证：单元测试
- [x] 3.4 实现关键词搜索：拆词、去重、最多 8 个、全部命中，标题 3 / 总结 2 / 转写 1 计分，同分新的在前，最多 50 条，按字符折叠大小写的片段与高亮区间；验证：从 Go 版 `search` 测试移植用例并通过
- [x] 3.5 实现 Markdown 导出和默认文件名（`YYYY-MM-DD HHMM 标题`、清理非法字符、60 字符上限）；验证：对照 Go 版 `export` 测试的期望输出逐字比对

## 4. store：iCloud 资料库

- [x] 4.1 实现资料库根目录定位（`~/Library/Mobile Documents/com~apple~CloudDocs/AudioNotes`，可通过参数覆盖以便测试）、iCloud 不可用检测、`library.json` 版本检查，以及本机数据目录（device.json、journal）；验证：单元测试用临时目录覆盖首次创建和版本不符两种情况
- [x] 4.2 实现库协议 v1 的 serde 类型（meta/transcript/edits/summary/job/settings）和原子写入（同目录临时文件 → fsync → rename，启动时清理残留的 `.tmp-*`）；验证：单元测试确认写入中途失败时旧文件完整、残留临时文件被清理
- [x] 4.3 实现录音文件夹操作：创建（先放音频，后写 meta）、id 生成、删除、清理没有 meta 且超过 1 小时的孤儿文件夹；以及按录音加锁的读改写（改标题、标签、背景说明、说话人、句子、热词、设置）；验证：单元测试覆盖每个操作，以及 `transcript_run` 不匹配时 edits 视为空
- [x] 4.4 实现启动扫描生成内存索引（坏文件跳过并标记"数据损坏"）和冲突副本合并（`<stem> N.json` 取 mtime 最新的一份）；验证：单元测试构造带冲突副本和损坏 JSON 的目录，检查合并结果和损坏标记
- [x] 4.5 实现 FSEvents 监听：用 `notify`，防抖 300ms，只重读变化的录音文件夹，对外发 LibraryEvent；验证：集成测试在临时目录里由"另一个写入者"修改文件，订阅方在 2 秒内收到对应录音的更新事件
- [x] 4.6 实现云端音频按需下载（`NSFileManager startDownloadingUbiquitousItemAtURL` + 轮询下载状态，带超时）以及导入音频的格式和大小校验（≤500 MB，格式白名单，用 AVFoundation 读取时长）；验证：单元测试覆盖格式和大小校验；手动在 Finder 对一个音频执行"移除下载"后调用下载函数能拿回文件

## 5. services：外部 API 客户端

- [x] 5.1 实现 `asr` 客户端：submit（`X-Api-Key`、自生成的 `X-Api-Request-Id` 作为任务号、`volc.seedasr.auc`、流式 base64 body、`enable_speaker_info` + `show_utterances` + `ssd_version:"300"`、热词以 JSON 字符串放进 `corpus.context`）和 query（读 `X-Api-Status-Code` header 区分完成 / 进行中 / 静音 / 永久错误 / 可重试错误）；验证：用 `tiny_http` 假服务器测试每种状态码分支，并确认服务器收到的 base64 解码后与原文件逐字节一致、没有热词时不带 `corpus`
- [x] 5.2 实现 `llm` 客户端的总结调用：Responses API（Bearer、`reasoning.effort`、`text.format: json_schema`，从 `message` 的 `output_text` 解析，缺失的列表补成空），提示词原文照搬 Go 版，错误分为可重试（429/5xx/网络）和永久两类；验证：假服务器测试成功解析、缺失列表、429 可重试、401 永久这几种情况
- [x] 5.3 实现总结输入构建：录音时间含星期、时长、说话人列表、没人标"我"时的说明、用 `<<<` / `>>>` 包起来的背景说明、校对后的转写；验证：单元测试对照 Go 版 `BuildInput` 的期望输出
- [ ] 5.4 （手动，花费额度）用真实 Key 各跑一次：用 `say` 生成一段双人对话音频做识别，再对结果做总结；验证：识别结果分出 2 个说话人，总结的 JSON 字段齐全，结果记录在 PR 描述里

## 6. pipeline：阶段调度

- [ ] 6.1 实现阶段状态机与运行规则：进行中不能再启动、总结需要非空转写、总结进行中不能重跑识别、缺 Key 不能启动、重跑识别删除总结，每种不满足的情况都返回具体原因；验证：单元测试覆盖 processing-pipeline spec 中"运行规则"的每个场景
- [ ] 6.2 实现调度线程和工作线程（可注入时钟，Command/Event 通道），包括语音识别轮询节奏（3s/10s/30s，6h 超时）、识别重试（10s/30s/2m/10m）和总结重试（10s/1m/5m）；验证：用假服务 + 假时钟的测试覆盖成功、静音、可重试后成功、永久失败、超时
- [ ] 6.3 实现简化租约：写入 holder 和心跳、30 秒刷新、"进行中 / 已中断"判定；本机重启后续跑（有 task_id 只查询不重新提交）；`run_id` 守卫（过期结果丢弃，已删除的录音不会被重新创建）；验证：两个不同设备 ID 的 pipeline 实例共享一个临时资料库，测试"别人心跳有效时不执行""心跳过期显示已中断且不自动执行""手动重跑后旧结果被丢弃"
- [ ] 6.4 实现总结完成时一起生效（写 summary.json，标题不是手动时同时改 meta 标题，按 run_id 守卫）以及自动化（只在 `origin_device` 是本机时触发，空转写不自动总结）；验证：测试覆盖手动标题保留、自动改标题、另一设备不触发自动化

## 7. app：外壳与录音

- [ ] 7.1 把 store、pipeline 接进 GPUI：启动时载入资料库（iCloud 不可用时显示错误页），订阅 LibraryEvent 和 pipeline Event 更新 Entity；验证：手动在 Finder 里删除一个录音文件夹，主窗口列表随之更新
- [ ] 7.2 接入 recorder：菜单栏和主窗口共用一个录音会话，支持开始/停止；菜单栏标题显示 `● mm:ss`，菜单里用文字显示两路电平；收到 Silent 事件时提示权限，并能打开对应的系统设置页；验证：按 recording spec 的"从菜单栏开始/停止录音""两处入口状态一致""主窗口关闭不影响录音"手动验证
- [ ] 7.3 实现停止后入库（M4A 移进新录音文件夹、默认标题、来源"录制"、时长；没有音频时不入库并提示）、启动时恢复孤儿 journal 并标记"已恢复"，以及录音中退出时先确认再保存；验证：手动录一条入库；手动 `kill -9` 后重新打开能看到恢复的录音

## 8. app：资料库管理界面

- [ ] 8.1 实现录音列表（倒序，显示标题、标签、时间、时长、三段状态点、"正在 <设备> 上进行 / 已中断"）和标签筛选（标签按使用次数排序）；验证：手动构造 20 条录音，按 recording-management spec 的"选择标签"场景验证
- [ ] 8.2 实现导入：文件选择框加拖拽，多文件逐个报告结果，格式和大小错误要提示；验证：按 spec 的 mp3 导入、webm 拒绝、600 MB 拒绝、混合多文件四个场景手动验证
- [ ] 8.3 实现全局唯一的播放器（AVAudioPlayer，播放/暂停、可拖动的进度条、时间显示、切换录音时暂停前一条、云端音频先下载）；验证：手动验证"切换播放""拖动进度"和播放云端音频
- [ ] 8.4 实现详情中的重命名（校验、手动标记）、标签编辑器（提示已有标签、规范化去重）和删除（二次确认，进行中的录音额外提示）；验证：按 spec 中重命名、标签、删除的场景手动各走一遍

## 9. app：处理流程、转写校对与总结视图

- [ ] 9.1 在详情中显示三个阶段的状态、错误、不能运行的原因，以及运行 / 重试 / 重跑操作（重跑识别前要确认）；总结前弹出背景说明对话框（预填上次内容，⌘Enter 开始）；验证：在缺 Key、空转写、总结进行中、已中断四种情况下手动检查按钮状态和提示文字
- [ ] 9.2 实现转写视图：说话人标签与颜色、点句跳播、播放时高亮当前句、说话人栏（命名、"我"切换且至多一个）、逐句就地编辑（Enter 保存、Esc 取消、空串删句）、复制全文；验证：按 transcript-review spec 的各场景手动验证，并确认修改后关键词搜索能搜到新文字
- [ ] 9.3 实现总结视图：正文 → 值得你关注 → 重要结论 → 待办（我的在前）→ 要点 → 模型名，加上复制全文；验证：手动对一条已有总结的录音检查显示顺序和"我的待办在前"

## 10. app：热词与设置

- [ ] 10.1 实现热词编辑器：实时计数；过长或过多时不能保存并指出行号；内容没变时不能保存；⌘S 保存；保存后显示规范化后的列表；离开时如有未保存修改要提醒；验证：按 transcription spec 的"保存热词""热词过长"手动验证
- [ ] 10.2 实现设置页：钥匙串中的 API Key（遮挡、显示、修改、清除），同步设置（自动化开关、模型、推理强度，无法识别的值回退为默认）；验证：`security find-generic-password -s dev.audionotes.app` 能查到 Key，用 `grep -r` 搜资料库目录找不到 Key 的内容

## 11. app：搜索与导出

- [ ] 11.1 实现搜索界面：⌘K 聚焦，输入防抖 250ms 且只采用最新结果，显示命中字段和高亮片段，点击结果打开对应页签；验证：按 search spec 的"多词搜索""标题命中排在前面""只有转写命中"手动验证
- [ ] 11.2 实现单条导出 Markdown（保存对话框，默认文件名由 core 生成）；验证：导出一条完整录音，用 Markdown 预览检查结构符合 export spec

## 12. 集成验证与文档

- [ ] 12.1 两台 Mac 联调，逐条记录结果：A 录音并自动识别和总结，B 实时看到状态和结果；A 在识别进行中退出 App 并超过 5 分钟，B 显示"已中断"，在 B 上手动重跑能成功；两台离线时修改同一条录音的标签，联网后只剩一份
- [ ] 12.2 完成 README（安装、证书创建、权限、资料库目录结构、已知限制）和仓库根目录的 `CLAUDE.md`（crate 边界、库协议 v1、测试约定、外部 API 的注意事项）；验证：按 README 的步骤在另一台 Mac 上从零完成安装，并成功录一条

## Workflow follow-up

- 实现完成并通过 review 后，归档这个变更（`/opsx:archive`）。
- 新 App 稳定后，归档 `~/Workstation/audio_record_cli` 仓库，并停掉 audio_notes 的服务器部署（停之前先用它自己的"全部导出"留一份备份）。
