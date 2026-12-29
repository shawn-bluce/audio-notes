# Proposal

## Why

界面层原来用 GPUI + gpui-component。GPUI 自己绘制所有控件，菜单、列表、输入框、弹窗和辅助功能都要逐个模仿 macOS，长转写也没有懒加载。它的依赖还是 0.x 版本，升级成本高，本机占用约 130–320 MB 内存。App 只面向 macOS，用 SwiftUI 可以直接得到系统控件，录音、资料库和处理流水线这些 Rust 代码不需要重写。

## What Changes

- 界面层改用 SwiftUI（`macos/`，SwiftPM 工程，没有 `.xcodeproj`）。
- 新增 `crates/bridge`（`an-bridge`）：把资料库、流水线、录音会话、编辑、搜索、设置、钥匙串和通知文案通过 UniFFI 提供给 Swift。原来写在 GPUI crate 里的非界面逻辑都移到这里，并补上单元测试。
- 新增 `crates/bindgen`：生成 Swift 绑定的命令行工具。
- **BREAKING（开发环境）**：删除 `crates/app` 和全部 GPUI 依赖；构建需要完整的 Xcode；Rust 版本由 `mise.toml` 固定。
- 用户可见的变化：
  - 外观使用系统控件；边栏可以调宽和收起；
  - 菜单栏菜单里的电平由文字条改为电平表；
  - 长转写只渲染可见的句子；
  - 句子增加右键菜单（从这里播放、复制、修改）；
  - 总结启动失败时，对话框保留已填写的内容并显示原因。
- 不变：资料库协议 v1、API 调用、bundle id、签名身份、钥匙串条目、本机数据位置。

## Capabilities

### New Capabilities

- `app-shell`：App 的窗口与菜单栏生命周期、退出保护，以及界面层与 Rust 核心的边界。

### Modified Capabilities

（无。`openspec/specs/` 仍为空，已有 capability 的行为保持不变。）

## Impact

- 代码：删除 `crates/app`；新增 `crates/bridge`、`crates/bindgen`、`macos/`。`recorder`、`core`、`store`、`services`、`pipeline` 的源码不变，只删掉两个没用到的依赖声明。
- 构建：`scripts/build-app.sh`、`scripts/rust-env.sh`、`Makefile`、`mise.toml`。
- 数据：无迁移，新旧版本可以读写同一个资料库。
