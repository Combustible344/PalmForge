# PalmForge MVP 快速启动

> 这是抢先体验原型，不是完整产品。目标只有一个：尽快让手机真实控制电脑。
> 当前支持触控板、键盘文本/快捷键、手机麦克风实时传输、局域网自动发现主机，以及独立的共享剪贴板模块（文本 + 图片容器，经 clipboard broker 同步）；蓝牙中继、加密与指纹配对还没做。

## 当前能做什么

- 界面按 touchPane 布局：全屏触控板、顶部连接状态、右上角**统一手绘矢量图标**的圆形按钮（麦克风 / 键盘 / 设置）、居中手势说明卡片。麦克风录音时按钮变为红色高亮。Android 启动器图标已换成与主机一致的**蓝色渐变 + 白色麦克风**。
- 触控板：单指移动光标；轻点 = 左键；双指滚动；双指轻点 = 右键；**拖拽选中 = 轻点后紧接着按住滑动（双击拖动），或单指长按约 320ms 后滑动**。
- 设置弹层：光标速度 0.1–5.0、自然滚动（反向）、横屏模式、**麦克风按住阈值 150–800ms（默认 320ms，可拖动调整）**。
- 快捷键盘弹层：文本输入 + 发送；开始/完成组合键；Ctrl/Shift/Alt/Win 点击锁定；Esc/Tab/Enter/Bksp/Space/方向键；A–Z、0–9、F1–F12。
- 手机麦克风：按钮在右上角键盘图标左侧。**轻点一次开始持续录音（再点一次停止）；按住期间录音，松手立即停止**（按住达到阈值才判定为按住说话，默认 320ms，可在设置中调整）。16kHz 单声道语音实时发送到电脑。**配合 VB-CABLE 时，手机就是 PC 的系统麦克风**（PC 应用选择 `CABLE Output`）；没装 VB-CABLE 时只会从默认扬声器/耳机监听。
- 主机控制窗口：显示手机连接、麦克风录音状态、连接地址和虚拟麦克风状态；内置 VB-CABLE 安装包，可在未安装时一键启动官方安装向导；带**与程序同生命周期的系统托盘图标**。另有 **“共享剪贴板设置与容器…”** 窗口，可按需启用独立剪贴板模块、填写服务者地址/房间/设备名并查看容器。
- 连接：首次打开或连接失败时，手机会在局域网自动搜索 PalmForge 主机；找得到就列出（只有一台时自动连接），找不到或有多台时可手动选择/填写 IP + 端口作为保底。**无密码、无加密**，仅在可信局域网/USB 调试环境使用。
- 共享剪贴板：独立模块（可自建的 clipboard broker + Windows 客户端 + Fcitx5 输入法 fork 内的 Android 客户端）维护按房间共享的有序容器，支持文本与图片；先加入者在前、后来者追加在后，新复制压到最前，删除/清空同步，事件驱动不轮询；详情见下文。

## 现成文件

- [palmforge-host.exe](dist/palmforge-host.exe)：Windows 主机端（release，约 2.8 MB，内含 VB-CABLE Pack46 原始安装包、控制窗口/系统托盘和可选的剪贴板客户端库）
- [palmforge-clipboard-broker.exe](dist/palmforge-clipboard-broker.exe)：独立剪贴板服务者（云端或本机运行，默认 TCP 47810）
- [palmforge-clipboard-agent.exe](dist/palmforge-clipboard-agent.exe)：独立 Windows 剪贴板客户端（主机已内置同一模块；此文件用于脱离 PalmForge 单独运行）
- [palmforge-android-mvp.apk](dist/palmforge-android-mvp.apk)：Android 掌端（debug 签名，约 2.5 MB）
- [palmforge-fcitx5-ime.apk](dist/palmforge-fcitx5-ime.apk)：PalmForge 剪贴板同步输入法（Fcitx5 Android fork，debug 签名，约 67 MB，仅 arm64-v8a）

## 方式 A：USB 真机（最快最稳）

1. 在电脑上运行 [palmforge-host.exe](dist/palmforge-host.exe)。会弹出“PalmForge 主机端 · 控制面板”窗口，并在系统托盘出现 PalmForge 图标；记住窗口里的“连接地址”（默认端口 `47800`）。关闭窗口只会隐藏到托盘，服务继续。
2. 手机开启“开发者选项 → USB 调试”，用数据线连接电脑，允许 USB 调试。
3. 电脑 PowerShell 执行：

   ```powershell
   adb reverse tcp:47800 tcp:47800
   adb install -r dist\palmforge-android-mvp.apk
   ```

4. 手机打开 `PalmForge 掌端`。首次会弹出“连接电脑”卡片并搜索同一 Wi-Fi 下的主机。**纯 USB 连接请手动填 `127.0.0.1`、端口 `47800`，点“连接”**（`adb reverse` 只转发 TCP，自动搜索走 Wi-Fi 广播）。之后打开 App 会按已保存地址自动连接。
5. 顶部显示 `Connected` 后，直接在深色全屏区域滑动即可控制光标；点右上角键盘图标打开快捷键盘。

> 手机重启、拔线或重新插拔后需重新执行 `adb reverse tcp:47800 tcp:47800`。

## 方式 B：同一 Wi-Fi

1. 手机与电脑连接同一个 Wi-Fi/路由器。
2. 运行主机端，等待窗口出现。首次打开手机 App 时会自动搜索；只找到一台主机会自动连接，多台时在列表中点击目标主机。已连接过再打开会按上次保存的地址自动连接。
3. 没搜到或想手动指定：在连接卡片里填主机窗口显示的“连接地址”（IP 和端口），点“连接”。连接成功后也可以随时在手机 `设置 → 搜索 / 切换主机` 重新搜索。
4. 如果连不上或搜不到：允许 Windows 防火墙中 `palmforge-host.exe` 的“专用网络”入站（手动连接需要 **TCP 47800**，自动发现需要 **UDP 47801**），或检查路由器是否开启了 AP 隔离。

> 当前无密码、无加密，不要在公共 Wi-Fi 或不受信任的网络开放端口 `47800`。

## 让手机成为 PC 的系统麦克风（VB-CABLE 桥接）

> 当前还没有自研签名的 PalmForge 虚拟声卡驱动；先用免费的 VB-CABLE 作为 Windows 虚拟音频端点，手机端和主机端协议之后不需要改。VB-CABLE Pack46 已内置在主机端 exe 里。

1. 运行主机端，在控制窗口查看“虚拟麦克风”状态：
   - 已显示 `虚拟麦克风：已就绪` 并列出 `CABLE Input`：直接跳到第 5 步。
   - 显示 `未检测到 CABLE Input`：继续下一步。
2. 点击窗口中的 **“一键安装虚拟麦克风 (VB-CABLE)”**。弹窗会请求管理员权限（UAC）。
3. 确认后，主机会把内置的原始安装包解压到 `%TEMP%\PalmForge\VBCABLE_Driver_Pack46`，并以管理员权限启动官方 **`VBCABLE_Setup_x64.exe`**。在官方向导里点击 `Install Driver`，安装完成后**重启电脑**。
4. 重启后重新运行 `palmforge-host.exe`，控制窗口的“虚拟麦克风”变为“已就绪”。主机也会自动寻找名称包含 `CABLE Input` 的播放设备。
5. 手机点右上角麦克风图标（键盘图标左边）并允许录音权限：
   - **轻点一次**：开始持续录音，顶部显示 `Mic Live`；再轻点一次停止。
   - **按住**：顶部显示 `Mic Hold`，松开即停止。
6. 在聊天/会议软件里把麦克风选为 **`CABLE Output (VB-Audio Virtual Cable)`**；或到 Windows“设置 → 系统 → 声音 → 输入”把它设为默认输入设备。也可以点控制窗口的“打开 Windows 声音输入设置”。

找不到 `CABLE Input` 时主机会回退到默认扬声器/耳机监听。不要手动把系统默认播放设备改成 CABLE Input（本程序会直接写入 CABLE Input，不影响你扬声器播放）。

说明：

- 手机 App 需要保持在前台/亮屏；切到后台或锁屏会停止麦克风。
- 轻点模式下再点一次麦克风图标即停止发送；按住模式下松手即停止。
- 主机在手机停止录音时会先播放完已收到的帧，再补一段约 **160ms 静音尾部**才关闭虚拟输出，避免 `CABLE Output` 停在最后一个响的声音上；停止指令本身不阻塞鼠标/键盘。该流程已用主机侧合成音频在真实 `CABLE Output` 上采集验证。
- 一键按钮启动的是 VB-Audio 的**官方交互式安装向导**（不是静默安装），驱动安装与 UAC 由 Windows 和官方向导完成。
- 若想手动指定输出设备：`.\dist\palmforge-host.exe --mic-device "CABLE Input"`（参数是设备名子串）。
- 在没有安装 VB-CABLE 时测试麦克风会从默认扬声器播放；建议戴耳机，避免啸叫。
- **分发提示**：内置包来自 [VB-Audio 官网](https://vb-audio.com/Cable/)，`readme.txt` 允许原样复制/分发整个包，但不允许未经作者同意把 VB-CABLE 并入其他软件的安装流程。若要将本 exe 公开分发，请先确认 VB-Audio 的授权，或改为让用户自行下载安装；自研签名虚拟麦克风驱动仍是后续方案。

## 主机控制窗口与系统托盘

- 托盘图标随主机程序启动创建、随程序退出移除，与程序同一个生命周期。
- **左键单击 / 双击托盘图标**：恢复并激活控制面板。
- **右键托盘图标**：菜单中有“打开控制面板”和“退出 PalmForge”。
- **关闭控制窗口（X）**：隐藏到系统托盘，主机服务继续监听，手机连接不中断；第一次会弹出气泡提示。
- **彻底退出**：点控制窗口的“退出程序”，或右键托盘图标选“退出 PalmForge”。退出后托盘图标消失、TCP 监听关闭。
- 鼠标停在托盘图标上可看到手机连接状态和麦克风是否正在录音。
- 控制窗口底部有 **“共享剪贴板设置与容器…”** 按钮和模块状态；旧的主机直连剪贴板端口已移除。

## 共享剪贴板（独立模块 + clipboard broker）

剪贴板同步已经抽离为独立项目 [clipboard-sync](clipboard-sync/README.md)：协议、Broker、Windows 客户端和 Android 客户端不再依赖旧的主机 TCP 47802 直连协议。PalmForge 主机只保存开关和配置，并按需启动 Windows 客户端库。Android 因为系统只允许默认输入法在后台读写剪贴板，客户端仍由 **Fcitx5 fork** 承载，但容器逻辑已与 Fcitx 原生剪贴板历史分开。

```text
PC（PalmForge 可选启动 Windows 客户端）──┐
手机（Fcitx5 fork 内 Android 客户端）──┼── TCP 47810 ──► clipboard broker（房间容器）
其他设备 ─────────────────────────────┘                  （云端 / 本机均可）
```

- Broker 为每个房间保存一份有序容器并持久化；即使只有一台设备在线也会保存，第二台设备之后加入可直接收到快照。
- 首次加入的新设备把自己的本地历史追加在容器末尾（先加入的在前，所以先 PC 后手机就是 PC 段在前、手机段在后）；已加入过的设备重连时，把它离线期间的新复制插到最前；在线时的每次新复制都插到最前。
- 删除/清空按条目 ID 广播，并保留 tombstone；断线设备重连后不能把已删除条目复活。
- 新复制和删除都由服务者通过长连接推送事件；**客户端不轮询容器**。新连接收到一次完整快照，之后只处理增量事件。图片作为条目负载传输。
- 点击容器里的历史条目只会把它写入本机系统剪贴板，不会新增或重排条目。Windows/Android 的系统剪贴板本身仍只有一个当前内容，容器是 PalmForge 自己的历史列表。
- 容器支持文本与 PNG 图片，不设产品级条数/文本长度限制。手机复制图片会转为 PNG 并按长边最多 3072 px 缩小；Windows 读取来源仍只支持 `PNG`/`CF_DIB`，只提供旧式 `CF_BITMAP` 的程序有兼容性限制。GIF 动画、文件和富文本不保留。接收 App 是否支持把图片粘贴进输入框仍由该 App 自己决定。

### 启动 Broker（本机测试或云服务器）

本机快速启动：

```powershell
.\dist\palmforge-clipboard-broker.exe --port 47810 --data .\clipboard-sync\data\broker.json
```

云服务器部署（Docker / systemd）见 [clipboard-sync/DEPLOY.md](clipboard-sync/DEPLOY.md)。按当前自用原型的选择，Broker **不做认证、TLS、限流或业务配额**，TCP 明文传输剪贴板内容；请只在可信网络中运行，不要直接暴露给不受信任的公网，至少用防火墙/VPN 限制来源。

### Windows 配置

1. 打开 PalmForge 主机窗口，点 **“共享剪贴板设置与容器…”**。
2. 勾选 **“随主机启动剪贴板模块”**，填写：
   - **服务者地址**：`host:47810`（本机 Broker 可填 `127.0.0.1:47810`）；
   - **房间**：同一房间的设备才会同步；
   - **设备名**：默认电脑名。
3. 点“保存并应用”。状态显示已连接后，下面的列表就是房间共享容器；可以复制选中条目到本机剪贴板、删除条目或清空容器。
4. 未勾选启用时，主机不会启动剪贴板模块，也不会访问系统剪贴板。关闭控制窗口隐藏到托盘时模块继续运行；彻底退出主机后客户端停止。
5. 设置保存在 `%LOCALAPPDATA%\PalmForge\host-settings.json`，Windows 客户端本地历史在 `%LOCALAPPDATA%\PalmForge\clipboard-agent\`。`--headless` 启动时也使用这份已保存设置。

### Android（Fcitx5 输入法）配置

1. 安装 [palmforge-fcitx5-ime.apk](dist/palmforge-fcitx5-ime.apk)（Fcitx5 for Android fork，LGPL-2.1-or-later；小米可能需要确认安装，streaming 失败时可加 `--no-streaming`）：

   ```powershell
   adb install -r --no-streaming dist\palmforge-fcitx5-ime.apk
   ```

2. 在系统输入法设置里启用 **PalmForge 输入法（Fcitx5）** 并设为当前输入法。调试版包名是 `org.fcitx.fcitx5.android.debug`，不会覆盖正式版 Fcitx5。
3. 首次打开输入法完成 Fcitx5 初始设置，按需启用拼音等中文输入法，并允许通知权限。
4. 打开输入法的 **设置 → 剪贴板**：
   - 启用 **“启用 PalmForge 剪贴板同步”**；
   - 填 **剪贴板服务者地址**（`host:port`，例如 `192.168.1.10:47810` 或云服务器地址）；
   - 填 **房间**（默认 `default`）；设备名留空则自动使用机型；
   - 点设置页底部的 **“共享剪贴板容器”** 可查看、复制或删除容器条目。
5. 纯 USB 调试（没有同一 Wi-Fi）：

   ```powershell
   adb reverse tcp:47810 tcp:47810
   ```

   然后把服务者地址设为 `127.0.0.1:47810`。Broker 必须是电脑或云上的独立进程；剪贴板不再走 47802，也不使用主机 UDP 自动发现。
6. 本机 Broker 需要在 Windows 防火墙放行 **TCP 47810**；云服务器需要放行并在安全组限制来源。

### 行为与限制

- 文本以 UTF-8 存储；手机复制 HTML 时会退化为纯文本。容器不修剪被移除的 tombstone，也不做产品级条数/长度/速率限制。
- 图片：手机读取剪贴板图片 URI，解码后以 PNG 传输，长边按需缩到 3072 px；Windows 写入时同时提供 24 位 `CF_DIB` 和原始 PNG 格式，读取时支持 `PNG`/`CF_DIB`；只提供旧式 `CF_BITMAP` 的程序可能有兼容性问题。
- 同步到手机的是**系统剪贴板中的图片**，某个 App 是否支持把它粘贴进输入框由该 App 自己决定；不支持的应用仍需使用自己的图片/附件入口。
- 手机在 Fcitx5 为当前输入法时，复制文字/图片会记录到本地历史并触发插入；连接成功后各端通过事件推送同步，不再有 500 ms 轮询。回环通过来源 ID、待确认集合和 Windows 剪贴板序列号抑制。
- **通知行为**：连接中、失败重试或断链时，通知栏显示“PalmForge 剪贴板同步”（带“停止”操作）。**与服务者握手成功后通知自动消失，连接期间不再占位；断链时重新出现，重连后再消失。** 连上后服务会降级为普通后台服务，其存活依赖 Fcitx 输入法进程；如果系统回收了进程，下次弹出键盘时会重新启动并在重连期间显示通知。请允许 Fcitx5 通知权限。
- 连接期间如果要关闭同步，请在 `PalmForge 输入法（Fcitx5）→ 设置 → 剪贴板` 里关闭开关；连接期间没有通知可点“停止”。
- 普通 App 后台访问剪贴板被 Android 10+ 限制；切回其他输入法、锁屏或 Android 限制后台时剪贴板访问可能不可用。需要手机已解锁并处于 Fcitx5 当前输入法状态。
- **隐私警告**：Broker 是明文 TCP、无认证、无配额的自用原型；任何能访问其端口的设备都可能读取或写入房间容器，密码、验证码等复制内容也会被同步。请只在可信网络/VPN/受限防火墙后使用，不用时关闭输入法开关或退出 Broker。
- 这仍是一个原型输入法：建议先完成 Fcitx5 初始化并确认能正常输入中文，再启用剪贴板同步。Android 侧源码/构建说明见 [docs/07-fcitx5-clipboard-fork.md](docs/07-fcitx5-clipboard-fork.md)，模块协议与部署见 [clipboard-sync/README.md](clipboard-sync/README.md) 和 [clipboard-sync/DEPLOY.md](clipboard-sync/DEPLOY.md)。

## 局域网自动发现

- 主机端启动后会自动监听 **UDP 47801**；PalmForge 掌端在首次进入或连接失败时会广播 `PALMFORGE_DISCOVER_V1` 并收集主机回复。
- 主机回复内容只有 TCP 端口和电脑名（例如 `PALMFORGE_HOST_V1 47800 DESKTOP-XXXX`）；手机显示为一台可点击的主机，点击后自动填入地址并连接，同时保存为下次优先地址。剪贴板模块不使用这个主机发现，它连接独立的 Broker（手动填写服务者地址，如 `host:47810`）。
- 自动发现失败或有多台主机时，手动填写 IP + 端口始终可用；手动连接不依赖 UDP。
- USB 调试的 `adb reverse` 只转发 TCP，不会转发发现用的 UDP，因此纯 USB 首次连接请手动填 `127.0.0.1:47800`。
- 发现端口可用 `--discovery-port` 调整（`0` 为关闭）；Android 端当前固定搜索 UDP `47801`，所以改端口仅用于主机侧调试。

## 主机端命令行

```powershell
.\dist\palmforge-host.exe
.\dist\palmforge-host.exe --port 47800
.\dist\palmforge-host.exe --discovery-port 47801
.\dist\palmforge-host.exe --discovery-port 0   # 关闭局域网自动发现
.\dist\palmforge-host.exe --sensitivity 1.8
.\dist\palmforge-host.exe --mic-device "CABLE Input"
.\dist\palmforge-host.exe --dry-run       # 不真正注入，仅打印收到的离散指令，用于联调
.\dist\palmforge-host.exe --headless      # 不显示控制窗口，只在控制台运行服务
```

默认显示控制窗口并监听 `0.0.0.0:47800`（输入/麦克风主通道）和 UDP 47801（局域网发现），无配对码。剪贴板模块是否启动由控制窗口里保存的设置决定；`--headless` 也读取 `%LOCALAPPDATA%\PalmForge\host-settings.json`。关闭控制窗口只会隐藏到托盘；真正退出请用“退出程序”按钮或托盘菜单“退出 PalmForge”。

## 已知原型限制

- 主机端重启后，手机可能仍短暂显示 `Connected`；下一次操作失败时会变为 `Disconnected` 并弹出“连接”卡片，直接点“连接”即可。
- 连接主机：`设置 → 搜索 / 切换主机` 可随时重新搜索；连接卡片里也始终可以手动填 IP + 端口。搜索依赖手机与主机在同一 Wi-Fi 且路由器允许广播；部分路由器 AP 隔离、VPN 或 Windows 防火墙未放行 UDP 47801 时会搜不到，但手动连接不受影响。
- 手机输入法组词时，必须先选定候选词让文字进入输入框，再点“发送”。组词过程不会发送到电脑。
- 键盘文本是“发送整段并清空”，不是逐键同步；快捷键盘里的组合与锁定修饰键按上表工作。
- 双指滚动、双指轻点右键、双击拖动与长按后的实际移动手感需要以你的真机测试为准。
- 麦克风目前是 16kHz 单声道、20ms 帧的明文 TCP 传输；仅在前台/亮屏工作，没有回声消除。
- “系统麦克风”目前依赖 VB-CABLE 等虚拟音频线；自研签名的 `PalmForge Microphone` 驱动尚未实现。
- 轻点/按住两种麦克风模式默认按 320ms 阈值区分（设置里可调 150–800ms）；启动时立即采集并以 5ms 渐入避免爆音，按手势事件时间判定。装好后请真机确认手感与录音权限。
- 剪贴板同步已抽离为独立模块（Broker + Windows 客户端 + Fcitx5 fork 内 Android 客户端）：容器条目不设产品级上限；手机图片长边最多 3072 px；主机仅支持 `PNG`/`CF_DIB` 来源图片，只提供 `CF_BITMAP` 的旧程序有兼容性限制；文件、GIF 多帧和富文本不保留。需要 Fcitx 为当前输入法；连接期间不显示常驻通知，断线重连显示通知。剪贴板连接自动重连，输入连接仍无主动重连检测。
- 输入与剪贴板通道都无认证、无加密；主程序不属于工业化安全产品，仅在可信环境使用。

## 源码位置

- [主机端源码](apps/host-agent/src/main.rs)
- [主机控制窗口与托盘源码](apps/host-agent/src/gui.rs)
- [剪贴板模块（独立 Cargo workspace）](clipboard-sync/README.md)
- [剪贴板 Broker 云端部署](clipboard-sync/DEPLOY.md)
- [Android 掌端源码](apps/android/app/src/main/java/com/palmforge/mvp/MainActivity.kt)
- [手机局域网搜索源码](apps/android/app/src/main/java/com/palmforge/mvp/LanDiscovery.kt)
- [手机矢量图标按钮源码](apps/android/app/src/main/java/com/palmforge/mvp/CircleIconButton.kt)
- [Fcitx5 剪贴板 fork 补丁](patches/fcitx5-palmforge-clipboard.patch)
- [Fcitx5 剪贴板 fork 构建说明](docs/07-fcitx5-clipboard-fork.md)

重新构建：

```powershell
cargo build --release --manifest-path clipboard-sync\Cargo.toml
cargo build --release --manifest-path apps\host-agent\Cargo.toml
```

```powershell
gradle -p apps\android assembleDebug
```
