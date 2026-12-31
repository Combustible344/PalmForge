# 07 · Fcitx5 剪贴板同步 fork

> 状态：本地已完成构建并安装到测试手机（2027-01-01）；自动化侧已验证主机剪贴板读写协议、APK 打包与安装。手机端输入法需要手动设为当前键盘后，剪贴板同步才能端到端工作。
> 所属：[快速启动](../QUICKSTART.md) · 相关：[蓝牙中继设计](04-bluetooth-relay.md)、[连接与安全](03-connectivity-security.md)

## 1. 为什么改 Fcitx5

Android 10+ 只允许当前有焦点的 App 或系统默认输入法读取/写入剪贴板。PalmForge 掌端作为一个普通 App，退到后台后无法可靠地自动同步剪贴板；因此选择在开源输入法
[fcitx5-android](https://github.com/fcitx5-android/fcitx5-android) 里加同步服务。

- 上游基线：`cfafcc4d1a83cbef80314044a73e268249432885`（2027-01-01）
- 本地 fork 提交：`18a8c1f`（剪贴板同步功能）、`462eb27`（IME 被系统唤醒时确保服务运行）
- 许可：LGPL-2.1-or-later；新增/修改文件沿用同一许可并带 SPDX 头
- 本地 fork 源码目录：`apps/fcitx5-android/`（保留上游 Git 历史，作为嵌套仓库）
- 主仓库存档补丁：[fcitx5-palmforge-clipboard.patch](../patches/fcitx5-palmforge-clipboard.patch)

调试 APK 的包名是 `org.fcitx.fcitx5.android.debug`，可与正式版 Fcitx5 并存；应用标签在中文环境显示为 **PalmForge 输入法（Fcitx5）**。

## 2. 改动内容

- 新增 `PalmForgeClipboardSync`：纯文本剪贴板同步线程，UDP V2 搜索主机，TCP 47802 请求/响应，最长 64 KiB，双向回环抑制。
- 新增 `PalmForgeClipboardService`：前台服务，常驻通知“PalmForge 剪贴板同步”，带“停止”操作；手机作为默认输入法时保持后台剪贴板监听与连接。
- 新增 `PalmForgeClipboardCoordinator`：监听 Fcitx 设置变化，启动/停止/重启服务；在 `FcitxApplication` 中初始化。
- Fcitx 的“剪贴板”设置页新增：
  - 启用 PalmForge 剪贴板同步（默认关闭）
  - PalmForge 主机地址（留空自动搜索；默认空）
  - PalmForge 剪贴板端口（默认 `47802`）
- 新增 `text()` 文本偏好和 `ManagedPreferenceUi.Text`。
- 清单增加 `INTERNET`、`FOREGROUND_SERVICE`、`FOREGROUND_SERVICE_CONNECTED_DEVICE`、`CHANGE_NETWORK_STATE`，以及 `connectedDevice` 类型服务。
- `settings.gradle.kts` 只保留主程序与核心输入库（fcitx5、fcitx5-lua、libime、fcitx5-chinese-addons），去掉未使用的插件 APK 工程。
- `gradle.properties` 固定本机可用的 `arm64-v8a`、NDK 27.0.12077973、CMake 3.22.1。

## 3. 主机端协议

主机输入/麦克风主通道仍是 TCP 47800；剪贴板文本走**独立** TCP 47802，因此默认输入法与 PalmForge 掌端可以同时在线。协议是单向请求/响应，主机不主动推送：

```text
HELLO_CLIP PalmForgeIME  -> OK / NO
PING                     -> PONG
GET                      -> CLIP <UTF-8 hex> / CLIP EMPTY / ERR ...
SET <UTF-8 hex>          -> OK / ERR ...
```

- `GET` 读取 Windows `CF_UNICODETEXT`；`SET` 写入 Windows 剪贴板。
- 仅纯文本；NUL、非法 UTF-8、超过 64 KiB 被拒绝。
- 手机端复制后立即 `SET`；电脑端变化通过约每 500 ms 一次 `GET` 轮询同步到手机。
- 发现：UDP 47801 的 `PALMFORGE_DISCOVER_V2` 返回 `PALMFORGE_HOST_V2 <tcp_port> <clipboard_port> <hostname>`；旧版掌端仍用 V1 回复，互不影响。
- 主机端对应源码：`apps/host-agent/src/clipboard.rs`；`--clipboard-port` 可改端口，`0` 关闭。

## 4. 构建

本机已验证的工具链：JDK 21、Android SDK 36、Build-Tools 36.1.0、NDK 27.0.12077973、CMake 3.22.1、MSYS2 的 extra-cmake-modules 与 gettext-tools（含 ITS 规则）。

```powershell
# 从补丁恢复（如果 apps/fcitx5-android 不存在）
git clone https://github.com/fcitx5-android/fcitx5-android.git apps/fcitx5-android
Set-Location apps/fcitx5-android
git checkout cfafcc4d1a83cbef80314044a73e268249432885
git submodule update --init --recursive
git apply ..\..\patches\fcitx5-palmforge-clipboard.patch
Set-Location ..\..

$env:JAVA_HOME='D:\Runtime\openjdk-21+35_windows-x64_bin\jdk-21'
$env:ANDROID_HOME='D:\Runtime\Android'
$env:ANDROID_SDK_ROOT='D:\Runtime\Android'
$env:ECM_DIR='D:/Runtime/msys64/ucrt64/share/ECM/cmake'
$env:GETTEXTDATADIR='D:/Runtime/msys64/ucrt64/share/gettext-1.0'
$env:Path = "D:\Runtime\openjdk-21+35_windows-x64_bin\jdk-21\bin;D:\Runtime\msys64\usr\bin;$env:Path"
Set-Location apps\fcitx5-android
.\gradlew.bat --no-daemon --console=plain :app:assembleDebug
```

输出文件名为 `org.fcitx.fcitx5.android-<git 短哈希>-arm64-v8a-debug.apk`（本次安装的版本为 `versionName=462eb27`）：

```text
app/build/outputs/apk/debug/org.fcitx.fcitx5.android-462eb27-arm64-v8a-debug.apk
```

复制到 `dist/palmforge-fcitx5-ime.apk`。如果 `msgfmt` 报 `cannot locate ITS rules`，说明 gettext-tools 未安装或不完整；MSYS2 上需要安装 `mingw-w64-ucrt-x86_64-gettext-tools` 并设置上面的 `GETTEXTDATADIR`。如果构建不需要 NDK/CMake 低于上游默认，请先恢复上游 `Versions.kt` 后再升级工具链；本 fork 的构建产物已验证基于当前覆盖版本。

## 5. 使用

详见 [QUICKSTART.md](../QUICKSTART.md) 的“剪贴板同步（Fcitx5 输入法）”一节：

1. 安装 `dist/palmforge-fcitx5-ime.apk`（小米如遇流式安装取消，使用 `adb install -r --no-streaming`）。
2. 在系统输入法设置里启用并**设为当前键盘**。调试版不会取代正式版 Fcitx5。
3. 首次打开输入法完成 Fcitx 设置并启用拼音等中文输入法。
4. 设置 → 剪贴板 → 启用“启用 PalmForge 剪贴板同步”；主机地址留空自动搜索，或填 PC IP/端口 47802。
5. 纯 USB：`adb reverse tcp:47802 tcp:47802`，主机填 `127.0.0.1`、端口 `47802`。
6. 允许通知权限，通知栏可查看状态并停止同步。

## 6. 边界与隐私

- 仅纯文本 UTF-8，最长 64 KiB；图片、文件、富文本格式不保留。
- 需要 Fcitx 为当前默认输入法、手机已解锁且前台服务运行；切回其他输入法、锁屏或系统阻止后台时不可用。
- 主机剪贴板通道 TCP 47802 是明文、无认证、监听 `0.0.0.0` 的原型；任何能访问该端口的设备都可能读/写主机剪贴板。仅在可信局域网开启，不使用时关闭同步或退出主机。
- 剪贴板中没有过滤密码、验证码等敏感内容；Fcitx 的历史记录“掩码敏感数据”只影响键盘历史显示，不影响本同步服务发送原文。
- 手机端尚未由自动化手势测试验证；用户需在真机上切换输入法、授权通知并测试双向复制。
