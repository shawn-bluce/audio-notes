## 安装

需要 Apple 芯片的 Mac 和 macOS 14.2 或更高版本，并打开 iCloud 云盘。

1. 下载下面的 `AudioNotes-…-macos-arm64.zip` 并解压，把 `AudioNotes.app` 移到“应用程序”。
2. 打开 App。它没有经过 Apple 公证，第一次会被 macOS 拦下：到系统设置 → 隐私与安全性，点“仍要打开”。也可以在终端运行 `xattr -dr com.apple.quarantine /Applications/AudioNotes.app`，再打开。
3. 在 App 的设置里填写豆包语音识别和 DeepSeek 的 API Key。

每次换成新版本后，macOS 可能会重新询问麦克风和系统录音权限。
