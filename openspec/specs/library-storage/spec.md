# library-storage Specification

## Purpose
用 iCloud Drive 里的普通文件作为唯一的数据存储，不用数据库，多台 Mac 共用同一份资料库，并且在同步、冲突和文件被移到云端时都不丢数据。

## Requirements

### Requirement: 资料库位置
资料库 SHALL 位于 `iCloud Drive/AudioNotes/`（即 `~/Library/Mobile Documents/com~apple~CloudDocs/AudioNotes/`），首次启动时不存在就创建。iCloud Drive 不可用时，App MUST 显示明确的错误说明，并且不能把数据写到其他位置。

#### Scenario: 首次启动
- **WHEN** iCloud Drive 已开启，用户第一次启动 App
- **THEN** 自动创建 `AudioNotes/` 目录及其 `recordings/` 子目录

#### Scenario: iCloud Drive 未开启
- **WHEN** 用户没有开启 iCloud Drive 就启动 App
- **THEN** App 提示需要开启 iCloud Drive，录音和导入功能不可用

### Requirement: 每条录音一个文件夹
每条录音 SHALL 存为 `recordings/` 下的一个文件夹，文件夹名由创建时间和随机后缀组成，之后 MUST 不再改变（改标题也不改文件夹名）。文件夹内的音频、元数据、转写结果、校对内容、总结和任务状态 SHALL 分别存成独立文件，所有元数据文件都是可读的 JSON。

#### Scenario: 两台 Mac 同一分钟各录一条
- **WHEN** 两台 Mac 在同一分钟内各自保存了一条录音
- **THEN** 资料库里出现两个不同的文件夹，互不覆盖

#### Scenario: 改标题不动文件夹
- **WHEN** 用户把某条录音的标题改成"周会"
- **THEN** 只修改该录音的元数据文件，文件夹名不变

### Requirement: 写入原子性
资料库中的每个文件 SHALL 先写入同目录下的临时文件，再原子地替换为目标文件。读取方 MUST 永远看不到写了一半的文件。音频文件写入后 MUST 不再被修改。

#### Scenario: 写入时崩溃
- **WHEN** App 在写元数据文件的过程中崩溃
- **THEN** 原来的元数据文件保持完整可读，残留的临时文件在下次启动时被清理

### Requirement: 感知其他 Mac 的变更
App 运行期间 SHALL 监听资料库目录的变化。其他 Mac 通过 iCloud 同步过来的新增、修改、删除，MUST 在几秒内反映到界面上，不需要重启 App。

#### Scenario: 另一台 Mac 新增录音
- **WHEN** Mac A 保存了一条新录音，iCloud 把它同步到了正在运行 App 的 Mac B
- **THEN** Mac B 的录音列表自动出现这条录音

#### Scenario: 另一台 Mac 完成总结
- **WHEN** Mac A 完成了某条录音的 AI 总结，同步到 Mac B
- **THEN** Mac B 上该录音的总结阶段变为成功，标题更新为 AI 标题

### Requirement: 冲突副本处理
iCloud 产生的冲突副本（例如 `meta 2.json`）SHALL 被识别出来。同一个文件存在多个版本时，App MUST 采用修改时间最新的那份，把它放回原文件名，并删除其余副本。

#### Scenario: 两台 Mac 离线时都改了标签
- **WHEN** 两台 Mac 离线时都修改了同一条录音的标签，联网后 iCloud 生成了冲突副本
- **THEN** App 保留修改时间较新的那份标签，冲突副本被删除，界面只显示一份

### Requirement: 云端文件按需下载
当音频文件被 macOS"优化 Mac 存储"移到云端、本机只剩占位时，播放、转写或导出该音频前 App SHALL 先触发下载并等待完成，界面上 MUST 显示"下载中"状态。下载失败时 MUST 报错，不能把占位文件当作音频使用。

#### Scenario: 播放已被移到云端的录音
- **WHEN** 用户播放一条音频只在云端的录音
- **THEN** 界面显示下载中，下载完成后开始播放

#### Scenario: 离线时转写云端音频
- **WHEN** 网络断开时，用户对一条音频只在云端的录音开始语音识别
- **THEN** 该阶段失败，错误说明为音频无法下载

### Requirement: 资料库在启动时完整载入
App 启动时 SHALL 扫描整个资料库，把所有录音的元数据、任务状态、总结和转写文本载入内存。无法解析的文件 MUST 被跳过并在界面上标出，不能导致整个资料库无法打开。

#### Scenario: 某个元数据文件损坏
- **WHEN** 资料库中有一条录音的元数据文件不是合法的 JSON
- **THEN** 其他录音正常显示，这条录音显示为"数据损坏"，并给出文件路径

### Requirement: 本机专属数据不进 iCloud
录音中的 journal、本机设备标识和本机偏好 SHALL 存在 `~/Library/Application Support/` 下的 App 目录中，MUST 不写入 iCloud 资料库。API Key MUST 不出现在资料库的任何文件中。

#### Scenario: 检查资料库内容
- **WHEN** 用户浏览 `iCloud Drive/AudioNotes/` 目录
- **THEN** 看不到录音中的 journal 文件，任何文件里都没有 API Key
