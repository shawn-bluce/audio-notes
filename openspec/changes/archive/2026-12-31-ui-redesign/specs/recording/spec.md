# Spec Delta

## Purpose

规定录音过程中的暂停。

## ADDED Requirements

### Requirement: 暂停和继续
录音 SHALL 可以暂停和继续，结果 MUST 是一个连续的文件，不含暂停的时间。暂停期间 MUST NOT 采集声音。

#### Scenario: 暂停一分钟
- **WHEN** 录了 10 秒，暂停 60 秒，再录 10 秒，然后结束
- **THEN** 得到一条约 20 秒的录音

#### Scenario: 暂停时合盖
- **WHEN** 录音已暂停，用户合上盖子
- **THEN** 已录的内容正常保存
