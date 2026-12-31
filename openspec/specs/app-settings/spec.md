# app-settings Specification

## Purpose
集中管理 App 的配置：API Key 只存在本机，需要在多台 Mac 间保持一致的偏好跟着资料库同步。

## Requirements

### Requirement: API Key 只存在本机
豆包 ASR Key 和 DeepSeek Key SHALL 在设置中填写，保存在本机数据目录的 `keys.json` 里（只有当前用户可读），MUST 不写入资料库、日志或导出文件。界面只显示是否已保存，可以更换或清除，不显示 Key 本身。每台 Mac 各自填写。旧版本存在钥匙串里的 Key SHALL 在第一次启动时移到该文件，确认写入成功后才从钥匙串删除。

#### Scenario: 保存 Key
- **WHEN** 用户在设置里填入 DeepSeek Key 并保存
- **THEN** Key 存入本机的 `keys.json`，AI 总结变为可用

#### Scenario: 新 Mac 未填 Key
- **WHEN** 用户在另一台还没填 Key 的 Mac 上打开 App
- **THEN** 能正常浏览资料库，语音识别和 AI 总结显示需要先填写 Key

### Requirement: 同步的偏好设置
以下设置 SHALL 保存在资料库的设置文件中，所有 Mac 共用：两个自动化开关（默认关闭）、DeepSeek 模型名（默认 `deepseek-flash`）、推理强度（`none` / `low` / `high` / `max`，默认 `low`）。设置文件缺失或某项无法识别时 MUST 使用默认值（自动化视为关闭）。

#### Scenario: 一台 Mac 修改，另一台生效
- **WHEN** 用户在 Mac A 上打开自动语音识别
- **THEN** 同步完成后，Mac B 的设置页也显示该开关已打开

#### Scenario: 无法识别的推理强度
- **WHEN** 设置文件里的推理强度是 `extreme`
- **THEN** App 按 `low` 运行，设置页显示 `low`

### Requirement: 版本
设置里 SHALL 显示正在运行的版本和它对应的代码提交，启动时也写进日志，以便确认各台 Mac 是否一致。

#### Scenario: 核对版本
- **WHEN** 用户在两台 Mac 上打开设置
- **THEN** “版本”一行显示各自的版本号和提交，例如“0.1.0（83a3f0a）”

### Requirement: 界面外观
界面 SHALL 只使用简体中文，并跟随系统的浅色/深色外观自动切换。

#### Scenario: 切换到深色模式
- **WHEN** 用户在系统设置里切换为深色外观
- **THEN** App 界面立即变为深色配色，不需要重启
