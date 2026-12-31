# Design

## Context

Rust 部分（录音、资料库、流水线、外部 API）已经稳定并有测试，且不依赖 GPUI。需要替换的只有 `crates/app`，但里面混有不少非界面逻辑：录音会话、权限提示音检测、导入与恢复、退出保存、各种校验。

## Goals / Non-Goals

**Goals:** 功能与 GPUI 版对齐；数据、权限授权和钥匙串条目原样沿用；非界面逻辑留在 Rust 并可测试。

**Non-Goals:** 用 Swift 重写录音或流水线；上架 App Store、公证；增加新功能。

## Decisions

1. **UniFFI 连接 Rust 与 Swift。** 接口用过程宏声明，自动生成 Swift 类型、错误和回调。手写 C 接口要自己管内存；swift-bridge 的异步和集合支持较弱。
2. **接口给出"可以直接显示的数据"。** `RecordingRow`、`StageInfo`、`SentenceInfo` 等结构里已经是中文文案、按钮状态和颜色序号，规则只在 Rust 里写一份。Swift 不解析资料库文件。
3. **Rust 只通知"变了"，Swift 重新读取。** `AppEvent` 不带数据（通知和提示除外），`AppModel` 收到后重读并只替换有变化的部分，避免两边各存一份状态。
4. **耗时调用不上主线程。** 写操作经过一个串行队列，保持用户操作的顺序；不使用 Swift 并发的协作线程池，因为个别调用会阻塞几分钟（iCloud 下载）。
5. **菜单栏用 NSStatusItem，不用 MenuBarExtra。** 菜单打开时时间和电平要继续更新。
6. **SwiftPM，不建 Xcode 工程。** 源码列表即目录，差异可读；打包仍由 `scripts/bundle.sh` 完成。SwiftUI 的宏插件只随 Xcode 提供，所以需要完整 Xcode，只装 Command Line Tools 编译不了。
7. **绑定在构建时生成，不入库**（`macos/Generated`）。内容不变就不改写文件，保持增量编译。
8. **显式指定 Rust 工具链。** `mise exec -- cargo` 在 PATH 中先有 Homebrew Rust 时会调用后者的 `rustc`，因此 `scripts/rust-env.sh` 把固定版本放到 PATH 最前面。

## Risks / Trade-offs

- [UniFFI 是 0.x，升级可能改变生成代码] → 版本锁在 `Cargo.lock`，生成器与库使用同一版本。
- [SwiftPM 不知道静态库变了] → 构建脚本发现库比可执行文件新时，先删掉可执行文件再链接。
- [每次刷新重读整个列表] → 3000 条录音、调试版约 95 ms；如果资料库再大一个数量级，再改为增量更新。
- [退出时录音器还在启动（系统授权弹窗未回答）] → 最多等 3 秒后退出；此时还没有音频会丢失。

## Migration Plan

`make install` 覆盖安装即可，资料库不需要转换。签名要求（designated requirement）与旧版相同，麦克风和系统录音授权沿用。回退：检出旧提交后重新 `make install`。
