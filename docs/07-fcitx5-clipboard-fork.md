# 07 · 剪贴板同步：Fcitx5 fork 与独立模块

> 状态：剪贴板同步已抽离为独立的 `clipboard-sync` 模块；Broker、Windows 客户端、主机可选集成和 Android Fcitx 客户端代码均已完成并构建。Rust 协议/Broker/客户端测试、Kotlin 协议单元测试、隔离 Windows 窗口站中的真实剪贴板与主机 GUI 集成测试已通过；Android 真机剪贴板行为留给用户调试。
> 所属：[快速启动](../QUICKSTART.md) · 模块：[clipboard-sync/README.md](../clipboard-sync/README.md) · 部署：[clipboard-sync/DEPLOY.md](../clipboard-sync/DEPLOY.md) · 相关：[连接与安全](03-connectivity-security.md)

## 1. 为什么 Android 客户端仍在输入法里

Android 10+ 只允许当前有焦点的 App 或系统默认输入法在后台读取/写入剪贴板。PalmForge 掌端普通 App 退到后台后不能可靠地自动同步，因此 Android 客户端逻辑放在开源输入法 [fcitx5-android](https://github.com/fcitx5-android/fcitx5-android) 里。它只是模块的一个宿主/适配器，不再承担主机直连同步协议。

- 上游基线：`cfafcc4d1a83cbef80314044a73e268249432885`
- 本地 fork 提交：
  - `18a8c1f`：初始文本剪贴板同步
  - `462eb27`：IME 被系统唤醒时确保同步服务启动
  - `7f1ce35`：图片同步、连接后隐藏通知
  - `dbac9ae`：上一轮 fork 构建说明
  - `0f4ef21`：改用独立 Broker 的共享容器客户端（当前 APK 的 versionName）
  - `36602b9`：更新 fork 说明
- 许可：LGPL-2.1-or-later；新增/修改文件沿用同一许可并带 SPDX 头
- 本地 fork 源码目录：`apps/fcitx5-android/`（保留上游 Git 历史，作为嵌套仓库）
- 主仓库存档补丁：[fcitx5-palmforge-clipboard.patch](../patches/fcitx5-palmforge-clipboard.patch)

调试 APK 的包名是 `org.fcitx.fcitx5.android.debug`，可与正式版 Fcitx5 并存；中文应用标签是 **PalmForge 输入法（Fcitx5）**。

## 2. 模块边界

剪贴板同步不是主机程序里的一个端口，而是一个独立 Cargo workspace：

```text
clipboard-sync/
  crates/protocol/        版本化消息与分帧（Rust）
  crates/broker/          云端/本机 Broker：房间容器、持久化、加入合并、事件广播
  crates/windows-agent/   Windows 剪贴板监听/本地历史/客户端库与独立 exe
```

角色关系：

- **Broker** 是唯一权威容器。默认 TCP 47810，客户端连接后先发 `hello`，收到一次 `snapshot`，之后只接收/发送增量事件。
- **Windows 客户端** 是独立模块；PalmForge 通过路径依赖内嵌其库，并根据主机设置决定是否启动。主机自身不再监听 47802，不再实现剪贴板协议。
- **Android 客户端** 位于 Fcitx fork 内，使用同一份线协议（Kotlin 实现）。设备之间的容器状态完全由 Broker 同步；输入法不是一个本地对等同步节点。
- 各设备也可以填写同一个云端 Broker 地址；Broker 在只有一台设备在线时照常保存房间，后续加入者直接收到快照。

容器规则详见 [clipboard-sync/README.md](../clipboard-sync/README.md)，这里只列关键点：新设备追加本地历史到队尾（加入顺序），已见设备重连把离线新复制插到队首，在线新复制插到队首，删除按 ID 广播并留下 tombstone；点击历史条目只写本机系统剪贴板，不新增条目。容器是 PalmForge 自己的历史列表，不是 Windows Win+V 或 Android 原生剪贴板历史。

## 3. Android 改动

- `SharedClipboardModels.kt`
  - `SharedClipboardEntry` / `SharedClipboardClient` / `SharedClipboardWireMessage`
  - snake_case 字段名，可忽略未知字段，空值不写出
  - 文本 UTF-8、图片 PNG/base64 都作为条目负载，类型字段与 MIME 为后续文件、富文本等保留扩展空间
- `SharedClipboardStore.kt`
  - 进程内状态和 UI 操作接口；Activity 只通过它读取容器、调用复制/删除
- `PalmForgeClipboardSync.kt`（已替换旧 47802 GET/SET 实现）
  - 连接 `服务者地址 host:port`，发送 `hello(history)`、处理 `snapshot`、`insert`、`delete`、`clear`、`presence`、`error`
  - 断线重连，离线本地历史持久化到 `files/palmforge-clipboard/history.json`
  - 手机本地复制后入队并维护待确认集合；收到自己条目的广播时只确认，不重复插入；远端条目按队首事件写入系统剪贴板，回环用剪贴板时间戳/来源 ID/待确认集合抑制
  - 图片从 `content://` 用 `ImageDecoder` 解码，长边最多 3072 px，PNG 编码；远端图片写入缓存并通过 `FileProvider` URI 写入剪贴板
  - 不设文本 64 KiB 或图片 12 MiB 的业务上限；旧协议的大小检查不再适用
  - 不再使用 UDP 自动发现，不再每 500 ms 轮询
- `SharedClipboardActivity.kt` 与剪贴板设置页底部的 **“共享剪贴板容器”** 入口
  - 显示房间状态和容器条目（最新在前），图片显示异步缩略图
  - 复制只会写入手机系统剪贴板，不新增/重排容器条目
  - 删除前确认，并同步到房间内所有设备；未连接时禁用删除
- 设置偏好（Fcitx → 剪贴板）：
  - `palmforge_sync_enabled` 启用（默认关闭）
  - `palmforge_sync_service` 服务者地址（`host:port`）
  - `palmforge_sync_room` 房间（默认 `default`）
  - `palmforge_sync_device` 设备名（留空用机型）
  - 旧 `palmforge_sync_host`、`palmforge_sync_port` 不再使用
- `PalmForgeClipboardService`
  - 连接/重试通知保留
  - 握手成功后移除通知并降级为普通已启动服务，断链重试时通知重新出现
  - `PalmForgeClipboardCoordinator` 监听服务的设置变化并重启；IME 被系统唤醒时确保服务启动
- 清单保留 `INTERNET`、`FOREGROUND_SERVICE`、`FOREGROUND_SERVICE_CONNECTED_DEVICE`、`CHANGE_NETWORK_STATE`，新增 `SharedClipboardActivity`；图片仍通过 `${applicationId}.palmforge.clipboard` FileProvider 暴露

Fcitx 原生剪贴板历史数据库/面板没有改动。同步服务写入文本时，Fcitx 自己的监听仍可能把该文本记入原生历史；共享容器应通过“共享剪贴板容器”入口查看。

## 4. 协议摘要

完整协议、消息顺序和房间规则以 [clipboard-sync/README.md](../clipboard-sync/README.md) 为准。每条 TCP 帧是 4 字节大端长度 + UTF-8 JSON。

```text
client → broker: hello / insert / delete / clear
broker → client: snapshot / insert(front=true|false) / delete / clear / presence / error
```

- `snapshot` 在 hello 后发送一次；`insert.front=true` 表示新复制或重连设备的离线新复制，接收端（非来源）写入系统剪贴板；`front=false` 表示新加入设备的历史追加，不变成当前剪贴板。
- Broker 在写入时覆盖条目的来源字段；记录每个房间的条目、tombstone、已见设备 ID 与版本号。
- 协议帧有 512 MiB 的传输安全上限，这不是产品配额；Broker 不设房间/条数/速率限制。
- Broker 端无认证、TLS 或流控；按自用原型要求只在可信网络运行。

## 5. 构建

已验证工具链：JDK 21、Android SDK 36、Build-Tools 36.1.0、NDK 27.0.12077973、CMake 3.22.1、MSYS2 的 extra-cmake-modules 与 gettext-tools。

从上游和主仓库补丁恢复：

```powershell
git clone https://github.com/fcitx5-android/fcitx5-android.git apps/fcitx5-android
Set-Location apps/fcitx5-android
git checkout cfafcc4d1a83cbef80314044a73e268249432885
git submodule update --init --recursive
git apply ..\..\patches\fcitx5-palmforge-clipboard.patch
Set-Location ..\..
```

构建：

```powershell
$env:JAVA_HOME='D:\Runtime\openjdk-21+35_windows-x64_bin\jdk-21'
$env:ANDROID_HOME='D:\Runtime\Android'
$env:ANDROID_SDK_ROOT='D:\Runtime\Android'
$env:ECM_DIR='D:/Runtime/msys64/ucrt64/share/ECM/cmake'
$env:GETTEXTDATADIR='D:/Runtime/msys64/ucrt64/share/gettext-1.0'
$env:Path = "D:\Runtime\openjdk-21+35_windows-x64_bin\jdk-21\bin;D:\Runtime\msys64\usr\bin;$env:Path"
Set-Location apps\fcitx5-android
.\gradlew.bat --no-daemon --console=plain :app:assembleDebug
```

输出文件名为 `org.fcitx.fcitx5.android-<git 短哈希>-arm64-v8a-debug.apk`。当前已构建的代码提交是 `0f4ef21`（之后的 `36602b9` 只是说明文档，不改变应用代码），输出为：

```text
app/build/outputs/apk/debug/org.fcitx.fcitx5.android-0f4ef21-arm64-v8a-debug.apk
```

复制到 `dist/palmforge-fcitx5-ime.apk`。

单元测试：

```powershell
.\gradlew.bat --no-daemon --console=plain :app:testDebugUnitTest --tests "org.fcitx.fcitx5.android.data.clipboard.palmforge.*"
```

本 fork 的 `settings.gradle.kts` 只保留主 app 与核心输入库，`gradle.properties` 固定本机的 arm64-v8a、NDK 27.0.12077973、CMake 3.22.1；如 `msgfmt` 报找不到 ITS 规则，需要安装 MSYS2 的 `mingw-w64-ucrt-x86_64-gettext-tools` 并设置 `GETTEXTDATADIR`。

## 6. 使用

1. 安装 APK：

   ```powershell
   adb install -r --no-streaming dist\palmforge-fcitx5-ime.apk
   ```

2. 启用 **PalmForge 输入法（Fcitx5）** 并设为当前键盘。
3. 打开 Fcitx → 设置 → 剪贴板：
   - 开启 **启用 PalmForge 剪贴板同步**；
   - 填 **剪贴板服务者地址**：`host:47810`（本机 Broker 可先 `adb reverse tcp:47810 tcp:47810`，填 `127.0.0.1:47810`）；
   - 填房间；设备名留空则使用机型；
   - 打开底部 **共享剪贴板容器** 可查看、复制、删除共享条目。
4. 允许通知权限。仅连接中、失败重试或断链重连时显示状态通知；握手成功后通知自动消失，断链时重新出现。连接期间要停止同步，请在设置页关闭开关。

Broker 启动、云服务器部署和 Windows 端配置见 [clipboard-sync/DEPLOY.md](../clipboard-sync/DEPLOY.md)。

## 7. 边界与隐私

- 支持文本与 PNG 图片；图片/文件/GIF 动画/富文本不保留原始格式。手机图片最长边缩到 3072 px；Windows 只支持 `PNG`/`CF_DIB` 来源，只提供 `CF_BITMAP` 的程序有兼容性限制。
- 容器不设产品级条数/长度/上传速率限制，但仍有 PNG 帧传输安全上限；Broker 端没有业务配额、认证或 TLS。
- 需要 Fcitx 为当前默认输入法、手机已解锁且同步服务存活；切回其他输入法、锁屏或系统阻止后台时不可用。连接后通知消失、服务降级为普通后台服务；若系统回收输入法进程，下次显示键盘或应用路径会重建服务并在重连期间显示通知。
- Broker/容器没有过滤密码、验证码或图片内容；Fcitx 的“掩码敏感数据”只影响原生历史显示，不影响本同步服务。自用时也请避免把不受信任设备接入同一个 Broker/房间。
- 同步到手机的是系统剪贴板中的图片；接收 App 是否支持把图片粘贴进输入框由该 App 自己决定，本输入法不实现 `commitContent` 图片插入。
- 主机侧本次已验证：`clipboard-sync` 的 Rust 单元/集成测试（协议、Broker 加入合并/持久化/增量广播、Windows 客户端摘要）、隔离 Windows 窗口站中的真实文本/PNG 双向同步与无回环、主机 GUI 两个窗口创建及其内嵌客户端连接。Android 侧已验证构建和 Kotlin 协议单元测试；真实手机剪贴板/图片读取、接收 App 粘贴与断链通知行为仍需用户真机调试。
- 旧的主机 TCP 47802 直连协议、V2 发现回复和 64 KiB/12 MiB 限制已从当前主机/输入法实现中移除。
