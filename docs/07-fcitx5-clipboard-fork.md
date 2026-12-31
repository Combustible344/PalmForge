# 07 · Fcitx5 剪贴板同步 fork

> 状态：本地已完成构建并安装到测试手机（2027-01-01）；自动化侧已验证主机文本/图片剪贴板协议、APK 打包与安装，并确认连接后通知会被移除。手机端的图片读写与接收 App 粘贴行为需要真机继续调试。
> 所属：[快速启动](../QUICKSTART.md) · 相关：[蓝牙中继设计](04-bluetooth-relay.md)、[连接与安全](03-connectivity-security.md)

## 1. 为什么改 Fcitx5

Android 10+ 只允许当前有焦点的 App 或系统默认输入法读取/写入剪贴板。PalmForge 掌端作为一个普通 App，退到后台后无法可靠地自动同步剪贴板；因此选择在开源输入法
[fcitx5-android](https://github.com/fcitx5-android/fcitx5-android) 里加同步服务。

- 上游基线：`cfafcc4d1a83cbef80314044a73e268249432885`（2027-01-01）
- 本地 fork 提交：`18a8c1f`（剪贴板同步）、`462eb27`（IME 被唤醒时确保服务运行）、`7f1ce35`（图片同步与连接后隐藏通知）
- 许可：LGPL-2.1-or-later；新增/修改文件沿用同一许可并带 SPDX 头
- 本地 fork 源码目录：`apps/fcitx5-android/`（保留上游 Git 历史，作为嵌套仓库）
- 主仓库存档补丁：[fcitx5-palmforge-clipboard.patch](../patches/fcitx5-palmforge-clipboard.patch)

调试 APK 的包名是 `org.fcitx.fcitx5.android.debug`，可与正式版 Fcitx5 并存；应用标签在中文环境显示为 **PalmForge 输入法（Fcitx5）**。

## 2. 改动内容

- 新增 `PalmForgeClipboardSync`：文本 + PNG 图片剪贴板同步线程，UDP V2 搜索主机，TCP 47802 请求/响应，双向回环抑制。文本上限 64 KiB，PNG 上限 12 MiB；手机图片会按长边 3072 px 等比缩小。
- 新增 `PalmForgeClipboardService`：搜索/连接/断链重连时以前台服务显示“PalmForge 剪贴板同步”通知（带“停止”）；握手成功后移除通知并降级为普通已启动服务（由默认输入法进程保活），断链时重新显示通知。
- 新增 `PalmForgeClipboardCoordinator`：监听 Fcitx 设置变化，启动/停止/重启服务；在 `FcitxApplication` 中初始化。
- Fcitx 的“剪贴板”设置页新增：
  - 启用 PalmForge 剪贴板同步（默认关闭）
  - PalmForge 主机地址（留空自动搜索；默认空）
  - PalmForge 剪贴板端口（默认 `47802`）
- 新增 `text()` 文本偏好和 `ManagedPreferenceUi.Text`。
- 清单增加 `INTERNET`、`FOREGROUND_SERVICE`、`FOREGROUND_SERVICE_CONNECTED_DEVICE`、`CHANGE_NETWORK_STATE`、`connectedDevice` 类型服务，以及用于接收电脑图片的 `FileProvider`（`${applicationId}.palmforge.clipboard`）。
- `settings.gradle.kts` 只保留主程序与核心输入库（fcitx5、fcitx5-lua、libime、fcitx5-chinese-addons），去掉未使用的插件 APK 工程。
- `gradle.properties` 固定本机可用的 `arm64-v8a`、NDK 27.0.12077973、CMake 3.22.1。

## 3. 主机端协议

主机输入/麦克风主通道仍是 TCP 47800；剪贴板文本走**独立** TCP 47802，因此默认输入法与 PalmForge 掌端可以同时在线。协议是单向请求/响应，主机不主动推送：

```text
HELLO_CLIP PalmForgeIME  -> OK / NO
PING                     -> PONG
GET                      -> CLIP <UTF-8 hex> / CLIP EMPTY / ERR ...
SET <UTF-8 hex>          -> OK / ERR ...
IMG_BEGIN <len>          -> IMG_READY / ERR CLIP_TOO_LARGE
IMG_CHUNK <base64> ...   (phone -> host, then IMG_END -> OK / ERR)
```

- `GET` 有文本时返回 `CLIP <hex>`，无文本时尝试 `PNG` custom format 或 `CF_DIB` 并返回 `IMG_BEGIN <len>` + `IMG_CHUNK` 行 + `IMG_END`；手机不需要再发请求。Host 写图时生成 24 位 `CF_DIB` 并保留原始 PNG 格式。
- 手机图片来自剪贴板的 `content://` URI：用 `ImageDecoder` 解码为位图、按需缩至长边 3072 px、重编码 PNG，再分 48 KiB 原始块（base64 编码）上传。主机图片写成缓存 PNG 文件，通过 `FileProvider` 的 `content://` URI 放入手机系统剪贴板。
- 文本上限 64 KiB；NUL、非法 UTF-8、超限文本会被拒绝。图片上限 12 MiB；非法图片被拒绝。
- 手机端复制文本或图片后立即上传；电脑端变化通过约每 500 ms 一次 `GET` 轮询同步到手机。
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

输出文件名为 `org.fcitx.fcitx5.android-<git 短哈希>-arm64-v8a-debug.apk`（本次安装的版本为 `versionName=7f1ce35`）：

```text
app/build/outputs/apk/debug/org.fcitx.fcitx5.android-7f1ce35-arm64-v8a-debug.apk
```

复制到 `dist/palmforge-fcitx5-ime.apk`。如果 `msgfmt` 报 `cannot locate ITS rules`，说明 gettext-tools 未安装或不完整；MSYS2 上需要安装 `mingw-w64-ucrt-x86_64-gettext-tools` 并设置上面的 `GETTEXTDATADIR`。如果构建不需要 NDK/CMake 低于上游默认，请先恢复上游 `Versions.kt` 后再升级工具链；本 fork 的构建产物已验证基于当前覆盖版本。

## 5. 使用

详见 [QUICKSTART.md](../QUICKSTART.md) 的“剪贴板同步（Fcitx5 输入法）”一节：

1. 安装 `dist/palmforge-fcitx5-ime.apk`（小米如遇流式安装取消，使用 `adb install -r --no-streaming`）。
2. 在系统输入法设置里启用并**设为当前键盘**。调试版不会取代正式版 Fcitx5。
3. 首次打开输入法完成 Fcitx 设置并启用拼音等中文输入法。
4. 设置 → 剪贴板 → 启用“启用 PalmForge 剪贴板同步”；主机地址留空自动搜索，或填 PC IP/端口 47802。
5. 纯 USB：`adb reverse tcp:47802 tcp:47802`，主机填 `127.0.0.1`、端口 `47802`。
6. 允许通知权限。仅搜索、连接中或断链重连时显示状态通知；握手成功后通知自动消失，断链时重新出现。连接期间要停止同步，请在输入法设置的“剪贴板”页关闭开关。

## 6. 边界与隐私

- 支持文本（UTF-8，最长 64 KiB）与 PNG 图片（最长 12 MiB，长边按需缩到 3072 px）；文件、GIF 多帧动画、富文本格式不保留。主机只提供 `CF_BITMAP` 而没有 `PNG`/`CF_DIB` 的旧程序可能无法作为图片来源。
- 需要 Fcitx 为当前默认输入法、手机已解锁且同步服务存活；切回其他输入法、锁屏或系统阻止后台时不可用。连接期间通知被移除、服务降级为普通后台服务，若系统回收输入法进程，需要等下次弹键盘时重建连接并在重连期间显示通知。
- 主机剪贴板通道 TCP 47802 是明文、无认证、监听 `0.0.0.0` 的原型；任何能访问该端口的设备都可能读/写主机剪贴板。仅在可信局域网开启，不使用时关闭同步或退出主机。
- 剪贴板中没有过滤密码、验证码或图片内容；Fcitx 的历史记录“掩码敏感数据”只影响键盘历史显示，不影响本同步服务发送原文。
- 同步到手机的图片只是系统剪贴板内容；某 App 能否把图片粘贴进输入框由该 App 自己决定，本输入法不实现 `commitContent` 图片插入。
- 手机端的图片 URI 读取和接收端粘贴行为尚未完成真机验证；主机端图片协议已在隔离的 Windows 剪贴板中完成 PNG 往返测试。
