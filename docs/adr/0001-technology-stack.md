# ADR-0001：开发框架与运行时技术栈

> 状态：**已接受（Accepted）** · 日期：2026-12-31  
> 决策范围：PalmForge v1.0 与 v1.1 的框架/运行时基线  
> 关联：[系统架构](../02-architecture.md) · [扩展机制](../05-extensions.md) · [路线图](../06-roadmap-risks.md)  
> 变更规则：跨层更换框架/运行时需要新的 ADR；同一层内的小版本和经基准验证的库替换可在 P0/M1 锁定，不算更换框架。

## 1. 背景与目标

需要同时满足五个目标，且优先级明确：

1. **低延迟**：输入和音频热路径不能被 UI、扩展运行时、垃圾回收或无关排队拖慢。
2. **高性能**：同一份协议/会话/音频核心同时跑在 Windows 与 Android 上，热路径可预期、可测量。
3. **低资源占用**：常驻部分必须轻；界面不是常驻负担；手机不使用额外的跨平台运行时。
4. **跨平台**：Windows 首先，之后 macOS/Linux；Android 掌端首先，未来评估其他发射端。跨平台在核心和 UI 上实现，不假装系统驱动/权限可以跨平台。
5. **扩展性**：内部能力、协议和第三方扩展有清晰、版本化、受权限约束的边界。

已知方向：Android 掌端是采集/发射/QUIC 客户端；Windows 主机是被控接收/QUIC 服务端；v1.0 业务数据单向，反向只有控制与状态。

**评审修正：** 主机控制面板只承担配对、设备授权、状态、设置和诊断这类低频、简单界面，不需要富 Web 内容。为一个设置窗口引入 WebView、系统 WebView 依赖和 Web 技术栈不划算。因此主机 UI 采用**无 WebView 的 Rust 原生编译 UI（Slint）**；如果未来某平台必须使用系统自带控件，UI 壳可以替换，常驻 Agent 和核心不变。

## 2. 决定

### 2.1 技术栈总表

| 层 | 决定 | 说明 |
| --- | --- | --- |
| 共享核心 | **Rust**（Cargo workspace） | 协议、会话、权限、QUIC、输入模型、音频帧与编解码状态机都在共享 crate 中；不依赖 UI 或具体 OS API |
| 异步/网络运行时 | **Tokio** 多线程运行时 | 负责 QUIC 驱动、会话与网络 I/O；热路径的音频采集/编码、注入、驱动馈送使用专用线程 + 有界队列，不依赖可能被网络任务拖住的共享异步队列 |
| 主机常驻 Agent | **Rust `palmforge-agent`**，无 WebView、无主窗口 | 当前用户会话运行；常驻核心 + 轻量原生托盘（Rust 托盘库/平台适配器）；拥有主机身份、QUIC 监听、会话、能力代理、租约、音频馈送和本地控制接口 |
| 主机控制面板 | **Rust + Slint** 的独立二进制 `palmforge-ui` | 编译式声明 UI，不依赖 WebView/浏览器引擎；按需启动、可关闭；只做配对、设备/授权、状态、设置、诊断和扩展管理。关闭 UI 不影响 Agent 与活动会话 |
| 主机 UI 与 Agent 的边界 | 同用户本地 IPC（Windows 命名管道；未来 Unix domain socket） | UI 不能直接注入、写驱动或直连手机；所有动作经 Agent 的能力/授权路径。IPC 不在输入/音频热路径上 |
| 掌端 UI 与服务 | **Kotlin + Android SDK + Jetpack Compose**（常规页面） | 会话前台服务、输入法桥、麦克风、蓝牙/指针捕获使用 Android 原生 API；触控板和捕获页热路径使用原生 `View`/`MotionEvent`/`KeyEvent`，不经过 Compose 重组 |
| 掌端与共享核之间 | **Rust 核心 + UniFFI 生成 Kotlin 绑定**（NDK 库） | 协议、会话、音频编码等保持单一 Rust 实现；Kotlin 只做平台 UI/生命周期/硬件桥；音视频缓冲经有界接口传递 |
| 传输 | **QUIC v1：Quinn + rustls（TLS 1.3）** | 可靠有序流承载离散输入/控制；QUIC 数据报承载连续移动与音频；v1.0 先用一条连接，P0 测试音频拥塞耦合，必要时在传输层拆音频连接 |
| 控制/离散输入编码 | **Protocol Buffers + prost** | 版本化 schema；音频与连续输入不走 JSON/Protobuf 二次封装，使用紧凑定长/二进制头 |
| 音频编码 | **Opus（libopus，经 Rust FFI）** | 48 kHz 单声道，默认 10 ms 低延迟帧，VBR/带内 FEC/PLC；Rust 核心两侧共用同一帧语义 |
| Android 音频采集 | 原生 **AudioRecord**（低延迟路径），作为可替换适配器 | P0 先实测 AudioRecord；只有实测不足且收益明确时，才在同一适配器内评估 Oboe，不改核心架构/协议 |
| Windows 输入注入 | 最小 Rust 进程 **`palmforge-input-worker`**，经 `windows` crate 调用 Win32 `SendInput` | 独占合成按键/鼠标状态，按租约释放；无 UI、无网络、无扩展、无音频 |
| Windows 虚拟麦克风 | **C++ + Windows 驱动开发工具链（WDK）** 的内核音频驱动 | 独立构建、签名、安装/升级流水线；用户态 PCM 馈送由 Agent 完成。具体驱动模型在 P0 选定，但语言/工具链层已定 |
| 扩展运行时（v1.1） | **独立进程 `palmforge-ext` + Wasmtime Component Model + WIT** | 不强加原生库/动态原生代码；只导入宿主授权的能力，不授予默认文件/网络/进程权限；按需启动，不在输入/音频热路径上 |
| 扩展 UI（v1.1） | 由 `palmforge-ui` 按 schema 渲染 Slint 声明式控件 | 不运行第三方 HTML/WebView/脚本；E1 无任意文件系统、网络、原始音频、蓝牙、进程 API（仅有扩展自有隔离存储） |
| 身份/密钥存储 | OS 能力适配器：Windows DPAPI/凭据保护存储；Android Keystore | Rust 核心定义接口，平台适配器落实保护；不把私钥交给 UI、日志或扩展 |
| 构建 | Cargo（Agent/UI/Worker/扩展宿主/共享 crate）；Gradle（Android）；MSVC + WDK（驱动） | 主机侧不再需要 Node/pnpm，Android 与驱动各自 CI；统一版本锁定、发布签名和产物校验 |

### 2.2 进程边界

```text
Windows 当前用户会话

  palmforge-ui            Rust + Slint 原生控制面板（按需启动、可关闭；无 WebView）
        │  同用户本地 IPC（版本化控制消息）
        ▼
  palmforge-agent         Rust 常驻核心 + 原生托盘（无 WebView、无主窗口）
        ├── 类型化 IPC + 租约续期 ──► palmforge-input-worker（最小 Rust 注入进程）
        ├── PCM 馈送（IOCTL/驱动接口）──► PalmForge Microphone（C++/WDK 内核驱动）
        └── WIT/能力 IPC（v1.1，按需）──► palmforge-ext（Wasmtime 独立扩展进程）

Android 掌端

  Jetpack Compose 页面 / 原生触控与捕获 View（Activity）
        │  Binder
        ▼
  前台会话服务（Kotlin；系统硬件桥 + 生命周期）
        │  UniFFI
        ▼
  会话本地 Rust 核心（NDK；与 Agent 共用协议/会话/音频 crate）
```

关键点：**没有 WebView/Chromium；Slint 面板、扩展运行时和 UI 进程都不在数据面热路径上。** Agent 即使从未打开控制面板，也能完成配对、连接、触控、键盘、麦克风与蓝牙捕获；关闭 UI 只释放界面资源。

## 3. 如何对应五个目标

| 目标 | 这套选择如何实现 | 不能只靠框架保证的部分 |
| --- | --- | --- |
| 低延迟 | Rust 无 GC 停顿；触控热路径用原生 Android View；Slint UI 与扩展全部移出关键路径；连续移动与音频走 QUIC 数据报不重传；音频用 10 ms 帧和自适应小抖动缓冲；Input Worker 独立且无网络/插件牵制；二进制热路径头减少解析开销 | p95/p99 必须由 P0/M1/M2 实测；线程优先级、队列深度、Windows 音频栈和 Wi-Fi 省电仍需工程调优 |
| 高性能 | 同一份 Rust 核心运行在两端，不重复实现协议/音频；Tokio 处理网络；热路径线程专用、缓冲区预分配、队列有界；Opus/libopus；Protobuf 只用于控制/离散事件 | 不在核心路径上做无意义微优化；先测量再定位瓶颈 |
| 低占用 | 常驻 Agent 不含 WebView；Slint 是编译式原生 UI，按需进程关闭即释放界面资源；扩展宿主单独按需启动；Android 不嵌入 Flutter/JS 引擎；主机侧无需 Node/pnpm/Chromium | 具体内存、安装体积、CPU/耗电预算需在 P0 记录基线并设回归上限；不能宣称未经测量的数值 |
| 跨平台 | Rust 核心、Slint 控制面板和协议跨平台复用；Windows/macOS/Linux 只替换输入注入、虚拟音频、托盘/权限适配器；iOS 等新掌端可复用 Rust 核心子集并写原生壳 | 输入注入、虚拟麦克风、驱动签名和权限系统仍是分平台工作；Slint 在目标平台上的 IME/无障碍/托盘需 P0 验证 |
| 扩展性 | 共享契约 crate + 能力代理；Protobuf/UniFFI/WIT 三种明确接口；Wasmtime 组件沙箱与权限清单；声明式扩展 UI 由 Slint 宿主渲染；扩展宿主和热路径隔离 | E1 扩展运行时在 M4 验收；v1.0 不加载第三方代码；扩展权限不能变成绕过内核/OS 的通道 |

## 4. 未选择的方案与理由

| 未选方案 | 主要原因 |
| --- | --- |
| Tauri 2 / 任何 WebView 桌面 UI | 控制面板只是低频、简单的配对/设置/状态界面；WebView 会带来额外内存、系统 WebView 依赖（Windows WebView2、Linux WebKitGTK）、Web 前端工具链和 UI 与核心的 IPC 复杂度，收益不足 |
| Electron / 自带 Chromium 的桌面壳 | 比 WebView 方案更重；托盘常驻工具不需要随包携带浏览器引擎 |
| 三个平台各写一套系统原生 UI（WinUI 3、SwiftUI、GTK 等） | 能得到最贴近系统的控件与体验，但为几个简单设置页维护三份 UI 代码，跨平台成本高。作为 Slint 不可用时的**UI 层备选**，而不是默认方案 |
| Flutter 同时做主机与掌端 | 仍需为 Android 输入法、指针捕获、前台服务、蓝牙、Keystore 写原生通道；引擎增加占用；热路径没有收益，核心也无法与主机共享一套 Rust 实现 |
| React Native 做掌端 | JS 桥/运行时不适合 10 ms 级热路径与复杂原生生命周期；原生模块最终仍要写 |
| Avalonia/.NET 主机 UI + Rust 核心 | 引入第二套运行时/FFI 边界，常驻和体积没有优势；核心仍要 Rust，因此没有减少系统层工作 |
| egui（Rust 即时模式 UI） | 许可证宽松、体积小，是 UI 层的备选；但它更偏即时模式自绘控件，复杂设置/无障碍/IME 的成熟度需要额外工作。首选 Slint 的声明式表单能力 |
| Qt Widgets / wxWidgets | 跨平台成熟且可用系统风格控件，但分别引入 C++/Qt 运行库或较旧的 UI 开发范式；Qt 还需核对 LGPL/商业许可。我们有 C++/WDK 驱动边界，但没有必要把 UI 也变成第二个 C++ 技术栈 |
| Go 作为共享核心 | GC 与 C/Android/Windows FFI 边界对低延迟、内存可控和移动集成不利 |
| C++ 作为共享核心 | 能高性能，但跨平台内存安全、并发安全和人才迭代成本不如 Rust；Windows 音频驱动仍用 C++/WDK，因为它属于必须贴近 WDK 的单独边界 |
| WebRTC 作为传输层 | v1.0 是本地单向音频 + 可靠输入流，WebRTC 的会话/NAT/媒体栈过重；QUIC 流+数据报足够。未来跨公网时另行评估 |
| gRPC/HTTP2/纯可靠 TCP 承载全部数据 | 队头阻塞/连接语义不适配实时音频与连续移动；控制接口用本地 IPC 即可，不需要引入重框架 |
| 扩展直接用原生 DLL/脚本运行时或任意 WebView | 原生库没有沙箱且容易拖垮/攻破核心；Lua/JS 的能力隔离和工具链不如 Wasmtime 组件模型；任意 WebView 会在主机 UI 里运行不可信代码。Wasmtime + WIT 能表达显式权限并在独立进程隔离 |
| Rust 编写 Windows 内核音频驱动 | 语言可行，但 WDK/音频驱动模型、签名和调试生态仍以 C/C++ 为中心；风险与收益不匹配，驱动保持独立 C++/WDK |

**关于“直接用原生控件”：** 如果“原生”特指操作系统自带 WinUI/SwiftUI/GTK 控件，那就应在每个平台用各自系统工具包写一个很小的 UI 壳，代价是三份 UI 代码和未来的扩展 UI 也要各写一遍。本项目的取舍是：**用 Slint 的编译式原生 UI 统一三个桌面平台的简单控制面板，把系统相关精力留给输入注入、虚拟麦克风、驱动和权限。** Slint 自带控件由其原生渲染器绘制，不是 WinUI 原生控件，也不是 WebView；这个区别在选型时明确记录。若 Slint 的许可证、IME 或无障碍在 P0 无法接受，只替换 `palmforge-ui` 层为系统原生控件（或 egui），Agent/核心/协议全部不动。

## 5. 后果与约束

1. **多进程带来安装/更新/版本协商成本。** Agent、UI、Input Worker、扩展宿主和驱动都需要签名；二进制和本地 IPC 协议要版本匹配。换来的是热路径隔离、UI 可关闭和扩展崩溃不拖垮核心。
2. **Slint 不是零成本。** 需要核对许可证路径（开源、桌面免版税署名或商业许可，以官方条款和产品分发方式为准），并在 P0 验证中文输入法、无障碍、高 DPI、多显示器、托盘协作和 Windows 10 兼容目标。P0 将这些作为 UI 选型门槛，不把“能编译”当作“可发布”。
3. **Rust/UniFFI 增加构建链复杂度。** 需要 Android NDK、Rust 交叉编译与 UniFFI 绑定生成；这是有意的代价，用于消除两端协议和音频逻辑漂移。Kotlin 侧只暴露必要且有界的 FFI 接口。
4. **Wasmtime 会增大扩展宿主的磁盘/运行时体积。** 因此它不进入 Agent；只在 v1.1 使用扩展时启动。E1 没有网络/文件/原始音频权限，扩展 UI 只用 Slint 声明式 schema。
5. **C++/WDK 驱动需要独立技能与签名流程。** 不能因为其他部分用 Rust 就低估驱动成本；P0 必须先做 Go/No-Go，并保留合格供应方案。
6. **框架不保证指标。** Rust、Slint、QUIC、Opus 都不能替代实测；延迟、耗电、UI 占用、驱动稳定性按 P0/M1/M2 门槛验收。
7. **替换边界是刻意保留的。** 若 Slint 许可证/IME/无障碍不达标，只把 `palmforge-ui` 换成系统原生 UI 壳（WinUI 3 等）或 egui，Agent、核心与协议不动；若 Quinn 在传输层不达标，可在同一 Rust 传输边界内评估其他 QUIC 实现；若 Wasmtime 在 E1 组件工具链上受限，可退回同一权限模型下的核心 Wasm/WASI，而不是放开原生插件。跨层更换语言/运行时仍需新 ADR。

## 6. P0/M1 必须验证的选型假设

| 假设 | 验证 | 若失败 |
| --- | --- | --- |
| 无 WebView 的常驻 Agent + 按需 Slint UI 达到低占用 | 测 Agent 空载与活动时内存/CPU；打开/关闭 UI 的资源变化；托盘在 UI 未启动时可用；本地 IPC 时延不影响控制 | 保留 Agent，替换或简化 UI 层；核心不变 |
| Slint 满足简单设置面板的实际需要 | P0 原型验证配对二维码/状态/设备/设置、中文 IME、无障碍、高 DPI、多显示器、Windows 10 兼容目标；完成许可证合规确认 | 替换 `palmforge-ui` 为系统原生 UI（Windows 首版可直接 WinUI 3）或 egui；不采用 WebView 作为退路 |
| Rust/UniFFI 在 Android 上满足触摸/音频回调频率与时延 | Kotlin→Rust 交叉调用基准；P0 触控/音频打样；确认回调线程与缓冲区生命周期 | 缩小 FFI 面或把热逻辑下移到 NDK；协议/会话仍在 Rust |
| Quinn 的可靠流 + 数据报满足低延迟且不互相拖累 | 参考局域网 + 1% 丢包/20 ms 抖动；P0 音频拥塞耦合测量；必要时拆音频 QUIC 连接 | 先调整传输层设计；仍不达标时在同一 Rust 接口下评估 s2n-quic/quiche，必要时修订 ADR |
| Wasmtime 组件模型 + WIT 能承载 E1 扩展 | 到 M4 前做小型组件/权限/超时隔离试验，版本和工具链冻结 | 优先回落同权限模型的核心 Wasm/WASI；不放开原生 DLL |
| C++/WDK 虚拟麦克风驱动可交付 | P0 驱动原型、端点/静音/安装、签名路径 | 换合格授权/供应方案；不改框架基线中“独立签名内核驱动”的边界 |

## 7. 实施纪律

- 热路径不经过 Slint UI 主线程、扩展宿主、日志磁盘写或同步网络请求；业务数据不经过 `palmforge-ui`。
- `palmforge-agent` 中不依赖任何 GUI 窗口/Web 引擎；窗口只存在于 `palmforge-ui`。Agent 退出/升级与 UI 生命周期解耦。
- 核心 crate 不得依赖 OS/UI 库；平台 API 只在适配器/Worker/驱动边界中。
- 离散输入/控制使用可靠有序流；连续移动/音频使用有界、可丢、可观测的路径；队列长度、缓冲与丢帧策略显式定义并进性能测试。
- 框架/API 版本锁定；新增依赖需说明是否进入 Agent 常驻体积或热路径。Cargo/Gradle 锁文件入库。
- 对外契约分别由 Protobuf schema、UniFFI 接口和 WIT world 管理；不允许 UI/扩展直接依赖内部 Rust 类型或系统句柄。
- Slint UI 只调用受限的本地控制 API；不把网络、密钥、驱动句柄或原始输入/音频数据暴露给 UI 进程。

## 8. 结论

采用 **Rust 共享核心 + 无 WebView 的常驻主机 Agent + 按需 Rust/Slint 控制面板 + Android 原生 Kotlin/Compose（热路径原生 View）+ Quinn/rustls + Opus + Wasmtime/WIT 独立扩展宿主 + C++/WDK 虚拟麦克风驱动**。

主机侧不再使用 Tauri/WebView/Svelte/Node：控制面板简单，不需要浏览器引擎；跨平台 UI 复用交给 Rust/Slint，无法满足时只替换 UI 壳。低延迟和低占用放在常驻核心与热路径，跨平台和扩展性放在共享契约与可替换边界上。这是本项目当前的正式框架基线。
