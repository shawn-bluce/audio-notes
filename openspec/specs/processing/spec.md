# processing Specification

## Purpose
规定识别和总结怎样连着做、怎样排队。

## Requirements

### Requirement: 识别并总结
用户 SHALL 能用一次操作完成识别和总结。识别成功且有人声时 MUST 自动开始总结；识别失败或没有人声时 MUST NOT 调用总结服务。

#### Scenario: 识别失败
- **WHEN** 用户点“识别并总结”，识别最终失败
- **THEN** 识别显示失败；总结回到未开始，原来有总结的保留原来的

### Requirement: 全部识别
“全部识别” SHALL 把所有未识别的录音排队，本机一次只识别其中一条。退出后再打开 SHALL 继续。用户 SHALL 能停止还没开始的。

#### Scenario: 排队
- **WHEN** 有 3 条未识别的录音，用户点“全部识别”
- **THEN** 最新的一条显示“识别中”，另外两条显示“排队中”，并显示“正在识别 1 / 3”

#### Scenario: 前一条失败
- **WHEN** 正在识别的一条失败
- **THEN** 下一条照常开始
