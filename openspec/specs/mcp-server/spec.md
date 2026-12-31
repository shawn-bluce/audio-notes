# mcp-server Specification

## Purpose
规定 AI 工具通过 MCP 查询录音时能看到什么，并保证查询不会改动资料库。

## Requirements

### Requirement: 只读
MCP server MUST NOT 创建、修改、重命名或删除资料库里的任何文件，MUST NOT 调用语音识别或 AI 总结服务，MUST NOT 读取钥匙串。

#### Scenario: 资料库里有待整理的文件
- **WHEN** 资料库里有冲突副本、临时文件和没有 `meta.json` 的残留目录，AI 工具依次调用全部工具
- **THEN** 资料库的文件列表、内容和修改时间都与调用前相同

#### Scenario: 资料库不存在
- **WHEN** 资料库目录还没有创建
- **THEN** 工具返回中文说明，并且不创建目录

### Requirement: 内容与 App 一致
返回的内容 SHALL 与 App 里看到的一致：应用说话人名字、"我"、合并和逐句修改；不属于当前运行编号的转写、校对和总结视为没有；存在冲突副本时使用修改时间最新的一份。每次调用 MUST 反映磁盘上的最新内容。

#### Scenario: 校对过的转写
- **WHEN** 用户把说话人 2 命名为"老张"，并改了其中一句
- **THEN** 转写里显示"老张"和修改后的句子

#### Scenario: 会话期间有变化
- **WHEN** server 已在运行，此时录音的标题被修改
- **THEN** 下一次调用返回新标题

### Requirement: 列出录音
`list_recordings` SHALL 按时间从新到旧列出录音的编号、标题、时间、时长、标签和处理状态，支持按日期范围和标签筛选，并支持分页。

#### Scenario: 按日期筛选
- **WHEN** 参数为 `from=2026-11-01`、`to=2026-11-07`
- **THEN** 只返回这几天（含首尾两天，按本机时区）的录音

#### Scenario: 还有更多
- **WHEN** 符合条件的录音超过一页
- **THEN** 结果写明总数和下一页的 `offset`

### Requirement: 搜索录音
`search_recordings` SHALL 使用与 App 相同的匹配和排序规则，返回匹配的录音、匹配的位置和片段；转写里匹配的句子 SHALL 带时间和说话人。

#### Scenario: 转写里匹配
- **WHEN** 关键词出现在某条录音的一句话里
- **THEN** 结果包含录音编号、这句话的时间、说话人和文字

### Requirement: 读取一条录音
`get_recording` SHALL 返回录音的基本信息、处理状态和完整总结。没有总结时 SHALL 说明原因（未开始、进行中、已中断或失败）。

#### Scenario: 编号不存在
- **WHEN** 编号不存在，或者包含路径字符
- **THEN** 返回"录音不存在"的错误，不读取资料库以外的文件

### Requirement: 读取转写
`get_transcript` SHALL 按时间顺序返回带时间和说话人的句子，支持按说话人和时间段筛选，并支持分页。

#### Scenario: 长转写
- **WHEN** 转写超过一页
- **THEN** 只在句子之间分页，结果写明下一页的 `offset`，逐页读取可以得到全部句子，没有重复

#### Scenario: 说话人不存在
- **WHEN** 筛选的说话人不在这条录音里
- **THEN** 返回错误，并列出这条录音的说话人

### Requirement: 出错时说明原因
资料库无法读取时，工具 SHALL 返回中文说明，区分 iCloud Drive 未开启、没有访问权限、资料库版本过新和文件无法读取。出错后 server MUST 继续运行。

#### Scenario: 没有访问权限
- **WHEN** macOS 拒绝启动 server 的程序访问 iCloud Drive
- **THEN** 工具说明需要在系统设置里允许哪一类访问

#### Scenario: 单个文件损坏
- **WHEN** 某条录音的 `meta.json` 无法解析
- **THEN** 其他录音照常返回，这条录音标明数据损坏

### Requirement: 随 App 提供
`audionotes-mcp` SHALL 随 App 打包并使用相同的签名身份，且 MUST NOT 带有 App 的麦克风权限声明。

#### Scenario: 接入
- **WHEN** 用户把 `/Applications/AudioNotes.app/Contents/Helpers/audionotes-mcp` 添加为 stdio MCP server
- **THEN** AI 工具能列出四个工具，且全部标记为只读
