# Proposal

## Why

录音、转写和总结现在只能在 App 里看。用户想在 Claude Code 这类 AI 工具里直接问"上周的预算会定了什么""老张那次说的方案是什么"，不想先导出再粘贴。

## What Changes

- 新增命令行程序 `audionotes-mcp`（`crates/mcp`）：一个 stdio 方式的 MCP server，由 AI 工具启动，直接读取资料库。App 没有运行也能用。
- 提供四个工具：列出录音、搜索、读取一条录音的信息和总结、读取转写。
- 只读：不写资料库，不调用付费 API，不读取钥匙串，不联网监听。
- `an-store` 新增只读的读取方式。现有的 `Library` 打开资料库时会整理文件（清理临时文件、合并冲突副本、删除残留目录），不能用于只读程序。
- 程序随 App 一起打包，位于 `AudioNotes.app/Contents/Helpers/audionotes-mcp`。

## Capabilities

### New Capabilities

- `mcp-server`：让 AI 工具只读地查询录音、总结和转写。

### Modified Capabilities

（无。App 的行为和资料库协议 v1 都不变。）

## Impact

- 代码：新增 `crates/mcp`；`crates/store` 增加只读读取，并收下原来在 `an-pipeline` 里的阶段状态判断（`StageView`），两边共用。
- 依赖：`rmcp`（MCP 官方 Rust SDK）和 `tokio`，只有 `crates/mcp` 使用。
- 构建：`scripts/build-app.sh`、`scripts/bundle.sh`、`Makefile`。
- 隐私：AI 工具读到的内容会发给它背后的模型服务。是否接入由用户自己决定。
