# app-shell Specification

## Purpose
规定 App 在窗口、菜单栏和退出时的行为，以及界面层与 Rust 核心的分工，保证换界面框架时不丢录音、不改变数据。

## Requirements

### Requirement: 关闭窗口后常驻菜单栏
关闭主窗口后 App SHALL 继续在菜单栏运行，并隐藏 Dock 图标。从菜单栏、通知或再次打开 App 时，SHALL 重新显示主窗口。

#### Scenario: 关闭再打开
- **WHEN** 用户关闭主窗口，再从菜单栏选"打开主窗口"
- **THEN** 主窗口恢复，并保留之前选中的录音

#### Scenario: 窗口关闭时出错
- **WHEN** 主窗口已关闭，此时录音保存失败
- **THEN** App 打开主窗口显示错误，错误提示一直保留到用户关掉它

### Requirement: 菜单栏显示录音状态
录音时菜单栏 SHALL 显示已录时长，菜单里 SHALL 显示麦克风和系统声音的电平，菜单打开期间也 MUST 持续更新。

#### Scenario: 录音中打开菜单
- **WHEN** 用户在录音时打开菜单栏菜单
- **THEN** 时长和两路电平继续变化，第一项是"停止录音"

### Requirement: 退出不丢录音
正在录音时退出，App SHALL 先询问；用户确认后 SHALL 停止并把录音保存进资料库再退出。录音正在保存时退出，SHALL 等保存完成。界面上有打开的对话框时，菜单栏的"退出"MUST 仍然有效。

#### Scenario: 录音中退出
- **WHEN** 用户在录音时退出并选择"停止录音并退出"
- **THEN** 录音出现在资料库里之后 App 才退出

#### Scenario: 取消退出
- **WHEN** 用户在询问中选择"取消"
- **THEN** App 继续运行，录音不中断

#### Scenario: 录音还没真正开始
- **WHEN** 系统正在等用户回答麦克风授权，用户此时退出
- **THEN** App 在几秒内退出

### Requirement: 界面层不直接读写资料库
界面层 SHALL 只通过 `an-bridge` 读写资料库、任务和钥匙串。资料库协议 v1、bundle id 和签名身份 MUST 保持不变。

#### Scenario: 覆盖安装
- **WHEN** 用户用 SwiftUI 版覆盖安装 GPUI 版
- **THEN** 原有录音、设置、API Key 都可用，不需要重新授予麦克风和系统录音权限

### Requirement: 一台 Mac 上只运行一个
使用同一份本机数据的第二个 App MUST NOT 打开资料库，也不能录音，并 SHALL 说明另一个正在运行。正在退出的 App SHALL 有 3 秒时间让出。

#### Scenario: 打开第二个
- **WHEN** App 正在运行，用户又启动了一个（例如从另一个文件夹）
- **THEN** 第二个显示“另一个 AudioNotes 正在运行”，不会重复提交识别
