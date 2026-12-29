# 当前架构与数据流

本文描述当前 Windows 应用实现。主程序与候选 UI 已分为两个进程，通过 Windows named pipe 交换 model 和意图；引擎仍在主程序内同步调用。

UI 接口保持后端独立。WASM 插件通过统一适配器生成布局和交互结果，文字测量、
场景校验与绘制由原生 UI 提供，见 [WASM 后端](wasm-backends.md)。
受信任本地脚本使用 [Lua 后端](lua-backends.md)，同样由原生 UI 测量和绘制。
HTML/CSS/JS 二开使用 [Web 后端](web-backends.md)：业务适配位于
`backends/web.rs`，shell 的 `webview.rs` 拥有透明 WebView2 Composition 呈现层。
该路径使用 DOM 和 revision 绑定的消息桥，不输出公共 `RenderScene`；
WebView2 不作为 Lua/WASM scene 的可选 renderer。
候选 UI 的业务 model/action 通道与 backend 控制通道分离：Host 只发送 backend ID
和通用控制操作，UI 进程负责 backend 配置、校验、保存和 reload。设置 schema/value
使用 `google.protobuf.Struct` 传递 backend settings payload，Host 不读取 backend
专属 TOML 字段；控制消息不再嵌套 JSON 字节串。
后端列表的 `BackendEntry` 属于通用控制协议；host 仅消费 UI 返回的列表，
不扫描清单、不判断 renderer 可用性。具体 UI 模块由 `ui-runtime` feature 启用，
默认 host 构建不包含 Wasmi、UI SDK 或 XAML 绑定生成依赖。
最低系统版本由 renderer 声明并在创建前检查，Lua/WASM 按所选 renderer 检查门槛。

通用设置窗口是 `apps/settings` 中的独立 Win32 程序，其 UI 库依赖启用 `settings-ui` 预览支持，
读取 UI registry/schema，在内存中编辑 TOML 草稿，校验修改页和选中后端后原子保存。
默认 Win32 前端启动及重新载入时，由后台线程读取/解析配置、发现插件并生成分页数据，
同一份解析快照批量解析字段；UI 消息循环用非阻塞通道取回结果并创建/刷新控件。
加载期间关闭不等待 worker；重载失败保留原草稿，HWND、COM 和真实预览仍只在 UI STA 使用。
预览在设置窗口同一 UI STA 使用同一 `BackendConfig` 和原生 renderer，只消费本地样例 model，
不连接 host、不产生引擎动作；保存后的运行时更新沿用文件监视通道。
设置应用不进入常规 host/候选 UI 构建，界面与验证边界见[设置窗口](ui-settings.md)。

TSF、多客户端输入、服务化和未来双向异步扩展统一见
[首版 IPC 协议总体规划](ipc-protocol-v1.md)，阶段产物与验收见 [实施计划](ipc-service-plan.md)。其中 host↔UI 子集已按 [UI Protobuf v1 契约](ipc-ui-v1.md) 接入，输入/TSF/建议流仍为后续规划。
编码与分用途文本规则见 [编码决策](ipc-encoding-decision.md)；当前 UI 传 UTF-8，尚未启用可选 UTF-16 表示。

## 模块关系图

代码按 `apps/`（三个应用）和 `crates/`（复用库）组织，完整目录与包名见
[仓库说明](repository.md#workspace-结构)。普通依赖方向为：

```text
apps/host      → protocol + transport + platform
apps/candidate → ui + protocol + transport + platform
apps/settings  → ui + protocol + platform + Win32
ui             → protocol + ui-graphics + ui-wasm-sdk + platform
transport      → protocol + platform
protocol       → ui-graphics（基础几何）
```

测试可通过 dev-dependency 组合 host 和 UI；transport 的独立单元测试不反向依赖应用。
完整 UI 进程 smoke test 归 host 的 `ui_process` 测试，跨位数 pipe fixture 归 transport。

```mermaid
flowchart TD
    subgraph Main["主程序 rime.toy.exe"]
        Windows["Windows 事件循环<br/>键盘 hook、坐标、托盘、commit 注入"]
        Host["AppHost<br/>输入结果、引擎调度、权威 model"]
        RimePort["RimePort<br/>RimeRequest / RimeResponse"]
        Engine["LocalRimePort → RimeEngine → librime"]
        Owner["UiProcess / Job Object"]
    end
    Link["named pipe / 后台收发线程<br/>HostUiPort / ViewHostPort"]
    Control["UI control plane<br/>backend/settings requests"]
    subgraph Child["候选 UI rime.toy.ui.exe"]
        Base["UiSession + UiController<br/>本地 model 镜像、刷新、意图回传"]
        View["UiBackend<br/>绑定 UiModel / 生成场景"]
        Scene["RenderScene<br/>平台无关绘制描述"]
        Renderer["UiRenderer<br/>宿主提供"]
        Mouse["候选窗口鼠标消息"]
    end

    Windows -->|"按键 / 基础位置"| Host
    Host <-->|"请求 / 响应"| RimePort
    RimePort <--> Engine
    Host -->|"UiModel 快照"| Link
    Host -->|"ControlRequest"| Control
    Control -->|"ControlResponse"| Host
    Link -->|"UiModel 快照"| Base
    Base -->|"UiIntent：revision + UiAction"| Link
    Link -->|"UiIntent"| Host
    Control -->|"backend registry/config service"| Base
    Base -->|"flush 最新 model"| View
    View -->|"用户意图，经基座回传"| Base
    View --> Scene
    Scene --> Renderer
    Mouse -->|"指针事件"| Base
    Windows --> Owner
    Owner -->|"暂停创建 → Job → 恢复 / 退出清理"| Base
    Host -->|"consumed / commit"| Windows
```

## 按键时序图

```mermaid
sequenceDiagram
    participant W as Windows 应用层
    participant H as AppHost
    participant R as RimePort / 引擎
    participant L as UI 通道
    participant U as UiSession / UiController
    participant V as 具体 view

    W->>H: update_input_position(Rect)
    W->>H: process_key(KeyEvent)
    H->>R: RimeRequest::ProcessKey
    R-->>H: consumed / commit / context / status / 可选通知
    Note over H: 合并引擎状态，保留位置，递增 revision
    H-->>W: consumed / commit
    Note over W: 注入 commit，返回按键拦截结果
    W->>W: 稍后处理 UI 刷新消息
    W->>H: publish_model()
    H->>L: UiModel 快照
    L-->>U: 唤醒 UI 子进程消息循环
    U->>U: flush_ui()
    U->>L: try_model()
    L-->>U: 最新快照
    U->>V: update(UiModel)
    Note over V: 自己决定样式、布局、绘制
```

## 1. 两处通信边界

| 边界 | 方向和载荷 | 当前实现 | 未来替换方式 |
| --- | --- | --- | --- |
| 应用宿主与引擎 | `RimeRequest` / `RimeResponse` / `RimePortError` | `LocalRimePort` 直接调用 librime | IPC client 实现 `RimePort`，服务端转交引擎 adapter |
| 应用宿主与 UI | 宿主发 `UiModel`；UI 回 `UiIntent` | `PipeHostPort` / `PipeViewPort`，后台 named pipe 收发 | 可用其他 transport 实现相同两端接口；保留 `local_ui_link()` 供嵌入和测试 |

独立候选 UI 进程不需要拥有 `RimePort`，不接收 consumed/commit，也不接管物理按键或文本注入。它接收 model 和配置重载控制指令，回传意图。

宿主 FileWatcher 按 watch_files 加宿主配置本身监视文件，每秒主循环合并变化并延迟至少 300ms 处理。UI TOML 变化发送独立 ReloadConfig 信号；local/named pipe 各有单槽合并标志，不依赖 model revision。UI 收到后自行校验 EXE 旁配置，成功才替换样式并将 controller 标记 dirty，沿用 model/revision 重绘；非法或缺失文件保留原样式并记录错误。宿主文件变化则使用不回退默认值的 load_existing，校验启动参数差异，预先准备新 caret tracker/watcher 后替换语言、提示时长、定位、app_options 和监听列表。数据目录、rime、use_caret_hook 或未知字段改变时拒绝整次热重载并提示重启。引擎选项暂时设置失败不回滚已接受配置，而是保留步骤等待重试；删除全部规则也要恢复原快照。语言/时长更新只移除宿主限时提示，保留引擎上下文。其他明确监视的文件交给 watch_deploy::Pending，所有事件静默至少 300ms 后在启用且空闲时开始一次部署；维护期变化保留到下一批，删除监听取消待处理项，不监视部署输出。协议已迁移为 UI Protobuf v1，host/UI 应成套更新。

schema 级覆盖也只在 UI 侧处理：`backends.legacy.schema_styles.<schema_id>` 的原始字段合入全局 style 后统一解析，生成一份全局样式及按 ID 索引的已校验样式表。LegacyBackend 在每次 model 的 schema_id 改变时选择对应表项，无匹配时恢复全局，即使 context 为空也更新选择。主题/字体别名/本地字体集仍由全局提供，切换无需 I/O 或字体资源重建。整份配置重载时先校验所有方案并构建共享字体资源，成功后才替换表并按当前 ID 生效；不携带 backend 样式到 host/engine，也不读取 schema YAML 样式。

应用身份 `ApplicationInfo { executable }` 位于通用 model 字段 `application`，可为 None。host 根据前景 HWND 的 PID，使用有限查询权限取得进程 EXE 文件名并规范化为小写，不传完整路径/句柄。启动及 PID 改变时查询，失败置为未知；同 PID 内焦点移动复用身份，不做逐键进程查询。UWP/托管窗口仅识别 HWND 所属进程。

宿主 TOML 的 `app_options.<exe>` 管布尔 Rime 选项，`host/app_options.rs` 管进入前值的保存、离开恢复及新应用覆盖。相同应用不反复覆盖手动修改；schema 变化重新应用并保留原进入快照，完整 session 重建丢弃旧快照，按新 session 默认值重取。维护期间延后，按键/候选操作前和刷新时重试；失败步骤保留进度，不覆盖尚未恢复的基线，状态读取失败也保留重试。frontend 的 inline_preedit/preedit_type 作为布尔引擎选项明确拒绝；preedit_type 在 UI 配置实现，inline_preedit 尚未实现。其他布尔选项可传给 Rime，但无法验证方案是否消费自定义名称。

UI TOML 的 `backends.legacy.app_styles.<exe>` 管样式，按全局原始字段→schema 原始字段→应用原始字段合并后才补默认/解析角色继承。启动/重载预先解析所有应用及 schema×应用组合，资源仍全局共享；backend 根据 schema_id 和 application 选择内存中的样式，不调用引擎。配置未知字段、类型和组合约束错误均拒绝整份新配置。宿主 app_options 与 UI app_styles 分别启用，互不要求配置对应规则；应用名精确匹配且忽略大小写，不支持路径/通配符。完整 target/session token 仍未实现。

UI action 和 model 可序列化。协议本身不包含 DirectComposition 样式、显示列表、窗口句柄或引擎指针。

## 2. 模块职责

| 模块 / 文件 | 负责内容 | 不依赖 / 不负责 |
| --- | --- | --- |
| `apps/host/src/main.rs`、`apps/candidate/src/main.rs` | 主程序与候选 UI 的薄入口 | 引擎和绘制细节 |
| `crates/protocol/src/key.rs` | 按键和修饰键数据 | Windows API、librime |
| `crates/protocol/src/model.rs` | 上下文、状态、位置与 `UiModel` | 具体样式、窗口和绘制 |
| `crates/protocol/src/rime.rs` | 引擎请求/响应、端口、输入结果 | UI、librime |
| `apps/host/src/rime/mod.rs`、`apps/host/src/rime/engine.rs`、`apps/host/src/rime/notifications.rs` | 本地引擎 adapter、librime 调用、通知回调与资源生命周期 | UI 基座、布局和绘制 |
| `apps/host/src/host/controller.rs`、`apps/host/src/host/notifications.rs` | `AppHost`：按键/操作调度、权威 model、输入结果、限时 AUX 提示 | `UiBackend`、具体 view、HWND |
| `crates/protocol/src/view.rs` | 宿主与 view 两端端口、意图和通道错误 | 引擎调用、具体 view |
| `crates/transport/src/local.rs` | 进程内 UI transport，供嵌入和测试 | Rime、布局和绘制 |
| `crates/transport/src/named_pipe.rs`、`overlapped.rs`、`ui_protocol.rs` | Protobuf framing/适配、握手、epoch、并行挂起读写、消息唤醒和有界邮箱 | 引擎、布局和绘制 |
| `apps/host/src/host/ui_process.rs` | 暂停创建 UI、Job Object、有限等待及清理 | 引擎、候选交互 |
| `apps/candidate/src/lib.rs` | UI 子进程消息循环、指针事件分派、连接宿主 | 引擎、commit 注入 |
| `crates/ui/src/shell/backend_host.rs` | 原生、Lua/WASM backend 装配、切换与重载、shell renderer 所有权、多 surface scene 校验与呈现 | 引擎、IPC 样式、backend 内部 renderer 所有权 |
| `crates/ui/src/session.rs` | `UiSession`：收 model、刷新、发意图 | `RimePort`、`RimeEngine`、commit 注入 |
| `crates/ui/src/controller.rs` | view 侧 model 镜像、待刷新状态、view 转发 | 引擎调用、具体布局、样式和 renderer 所有权 |
| `crates/ui/src/lib.rs` | `UiBackend` 和可选指针输入接口 | 强制的共享布局或显示列表 |
| `crates/ui/src/render.rs` | 公共图形契约的重新导出入口 | HWND、D2D、DirectWrite、窗口消息 |
| `crates/ui-graphics/` | 原生/Lua/WASM 共用 scene、文字布局、surface、能力、图形/平台服务契约和校验；`render.rs` 重新导出 | 输入法 model/action、Windows、Lua/Wasmi |
| `crates/ui/src/runtime/lua.rs`、`crates/ui/src/runtime/wasm.rs` | 有界脚本执行、通用消息传输、文字测量等图形服务；调用数据对 runtime 不透明 | UiModel、候选/预编辑定义、动作语义及显示策略 |
| `crates/ui/src/backends/lua/`、`crates/ui/src/backends/wasm.rs` | 输入法 model/action 与脚本 backend 协议适配、业务校验；脚本拥有具体布局 | renderer 所有权、引擎调用 |
| `crates/ui/src/backends/web.rs` | Web ABI 1 的 model/settings 消息、revision/索引/翻页/尺寸校验 | HWND、浏览器和图形资源所有权 |
| `crates/ui/src/shell/webview.rs` | WebView2 Composition 生命周期、透明原生窗口、网页加载、消息队列、定位与鼠标转发 | 引擎调用、键盘接管、把 DOM 转为公共 scene |
| `crates/ui/src/environment.rs`、`crates/ui/src/shell/environment.rs` | UI shell 平台窗口环境、工作区与 DPI 查询，独立于 renderer services | Rime context、候选数据、样式 |
| `crates/ui/src/backends/legacy/` | WeaselUI 兼容布局直接产出 RenderScene；`services.rs` 提供精确测量、锚点和平台查询 | Rime API、文本注入、renderer 呈现与显隐 |
| `crates/ui/src/backends/win10/` | 独立 Windows 10 风格横向候选栏、配置、交互和 `RenderScene`；只持有平台服务代理 | renderer 呈现、legacy 样式/布局、Rime API |
| `crates/ui/src/backends/abc/` | 仿智能 ABC 风格：独立预编辑框、按候选及 comment 测量的候选窗和模式提示窗；保留底部控件最小宽度；多 surface `RenderScene`、配置与交互，只持有平台服务代理 | renderer/HWND 所有权、legacy 样式/布局、Rime API |
| `crates/ui/src/backends/eleven/` | Windows 11 风格横向换行、强调色短条、翻页及中英文模式提示；生成单 Main scene，只持有测量/环境服务代理 | renderer/HWND 所有权、Rime API |
| `crates/ui/src/requirements.rs` | 各 backend 的最低 Windows 版本声明、真实系统版本查询、切换前校验与控制面 requirements | backend 样式、引擎 |
| `crates/ui/src/config/registry.rs` | 插件清单发现、设置 schema 与值校验 | 引擎、执行插件 |
| `crates/ui-wasm-sdk/` | 通用图形类型和消息导出宏；`input_method` 模块单独定义输入法 backend 协议 | Windows、WASI、主程序 crate |
| `crates/ui/src/renderers/` | 共享 Windows renderer 层：`DirectCompositionRenderer`、按 `SurfaceId` 管理多个 HWND/target 的 `HwndDirect2DRenderer`，以及 text/placement/capture 支持 | backend 样式与布局、Rime API |
| `crates/ui/src/theme.rs` | 共享系统明暗检测、设置变化唤醒 | 后端配色和布局 |
| `crates/ui/src/backends/legacy/mod.rs` | 样式、布局调度、候选命中和动作解释 | 引擎调用 |
| `crates/ui/src/config/mod.rs`、`crates/ui/src/backends/legacy/settings.rs` | 独立 UI TOML、后端选择、legacy 配置解析与范围校验 | host 配置、Rime API、IPC 样式传输 |
| `crates/ui/src/renderers/direct_composition/fonts.rs` | 进程私有 DirectWrite font collection、资源替换和格式缓存失效 | 字体安装、系统注册、引擎或 IPC 样式字段 |
| `apps/host/src/host/event_loop.rs` | 主程序装配、消息循环、键盘 hook、位置获取 |
| `apps/host/src/host/keyboard.rs` | 按键状态和 keysym 转换 | view 样式 |
| `apps/host/src/host/focus.rs` | WinEvent 焦点/前景变化唤醒、当前前景/焦点 HWND 与线程/进程身份 | 引擎、候选样式、accessibility 文本查询 |
| `apps/host/src/host/tray.rs` | 托盘图标、退出及重启 UI 入口、Explorer 恢复请求与 Shell 注册重试 | Rime、候选命中 |
| `apps/host/src/host/injection.rs` | Unicode commit 注入 | model 和渲染 |
| `apps/host/src/host/runtime.rs` | 线程本地组件所有权、刷新消息调度 | 候选布局 |
| `apps/host/src/host/config.rs`、`apps/host/src/host/file_watch.rs` | 宿主配置与文件监视 | UI 基座和绘制 |

## 3. 所有权与 model 更新

- `LocalRimePort` 拥有 `RimeEngine`，后者拥有 librime session。
- `AppHost` 拥有引擎端口、UI 宿主端口和权威 `UiModel`。
- `UiSession` 拥有 UI 通道的 view 端和 `UiController`。
- `UiController` 拥有接收到的 model 镜像和具体 view。
- Web 路径中 shell 的 `Backend::Web` 分别持有业务 `WebBackend` 与 `WebPresenter`。
  后者独占浏览器/controller/DirectComposition/HWND；DOM 由页面排版和命中，
  JS 消息经有界队列回到 UI 外层循环，再校验 revision 并走既有 `dispatch_action`。
  设置预览将 Web HWND 提前附着到禁用输入的预览子窗口，使用独立浏览器 profile；
  以合成变换缩放/居中 DOM 画面，保留自然 CSS 布局，设置周期刷新消费尺寸及错误
  消息并丢弃动作。初始化 future 在同一 STA 按周期帧轮询，切换/收起/关闭取消加载，
  不在设置回调内嵌套消息循环。候选进程仍使用原来的非激活顶层窗口和消息循环。
  以下公共 scene/present 流程用于原生及 Lua/WASM 后端。
- backend 拥有样式、布局、场景、呈现意图和命中区域；UI shell
  (`crates/ui/src/shell/backend_host.rs`) 拥有当前 renderer，并在 backend 更新成功后统一执行
  `RenderScene::validate` 与逐 `SurfaceId` 的 `UiRenderer::present` / `hide`。
   legacy / win10 使用 `Main` 单 surface，abc 为预编辑/候选/模式提示分配 backend-local
   数字 surface ID；这些角色只定义在 abc backend 中，不进入 renderer 契约。
   backend 不拥有 renderer、HWND 或图形资源。
  `HwndDirect2DRenderer` 为每个 surface 持有独立 HWND、D2D render target 和窗口矩形；
  backend 计算多窗口原点时通过 `RenderPresentation.explicit_origin` 传入物理像素，
   renderer 仍负责 DPI、呈现与显隐。
   自定义后端也可使用不带业务含义的 `SurfaceId::Custom(u16)`；
   Lua 的多 surface table 映射同一通用契约。HWND Direct2D 与 DirectComposition
   均支持独立窗口及显式原点；移除 custom surface 时释放对应窗口资源。
   UI shell 的独立平台服务提供 `WindowEnvironment`（屏幕参考矩形、工作区和 scale），
   不经 `UiRenderer` / `RendererServices` 查询。backend 从输入 model 选择参考矩形，
   决定布局与翻转；renderer 不接收或解释输入法 context。
   原生输入队列保留来源 surface，shell 使用其实际窗口原点转换局部 DIP 坐标，
   并把 surface ID 随 leave/cancel 等事件传到后端；host IPC 不增加样式或窗口信息。
   完整脚本/WASM 场景使用同一 `SceneOutput`，由 shell 同步整个窗口集合；
   pointer 输出可以改变 geometry、scale、origin 和窗口集合，不能降格为仅绘图。
    插件使用 ABI 2，接口及使用例见[公共图形契约](graphics-contract.md)。
   legacy layout 直接产出 `RenderScene` 与命中信息，不保留旧绘制缓存；scene capability
  由 shell renderer 声明并用于边界校验。legacy 的精确 DirectWrite 测量作为布局 service
   扩展保留以提供 ink/caret 等精确布局数据；通用测量统一为 `TextLayoutRequest`。
  具体 renderer 位于共享 `crates/ui/src/renderers/`：`DirectCompositionRenderer`
  (DirectComposition + Direct2D) 与 `HwndDirect2DRenderer` (D2D HWND target)，命名按
   渲染技术而非后端风格。
   自定义后端通过通用 `RendererServices` 查询能力和测量文字；其 weak adapter
   复用 `UiRenderer`，不延长 renderer 生命周期，也不提供呈现方法。
   Lua 和 WASM 测量装配复用该 adapter；Lua 的 `renderer` table 仅暴露只读图形服务。
   `lua.rs` / `wasm.rs` runtime 接收不透明 JSON/序列化载荷，不定义预编辑、候选或翻页动作。
   `backends/lua` 和 `backends/wasm` 将 `UiModel` 适配为输入法 backend 请求，
    并校验返回的业务动作；WASM SDK 的 `graphics` 重新导出公共图形类型，
    `scene` 提供泛型 `PointerInput` / `PointerOutput`，
    `input_method` 定义完整 model/settings 请求及业务 `Action`。
   Lua 脚本仍可获取输入上下文；这是 backend 的数据通道，与 renderer 能力通道分离。
   legacy 的状态图标角色、方案图标路径及内置图标回退映射也位于 backend。
   DirectComposition 接收 `IconResource` 资源注册表，按不透明键解码和缓存图像，
   不识别 `status:Ascii` 等业务资源名，也不依赖 `SchemaIcons` 或 `StatusIcon`。
   裁剪、文字对齐、caret 和抗锯齿复用 scene/presentation 契约；
   ABC 的边框、行号、翻页控件与模式提示全部留在 backend。
   renderer 不解释候选、模式等业务意图，Lua adapter 不决定样式或补做业务布局。
  `eleven` 使用 `XamlIslandRenderer`：通过 `DesktopWindowXamlSource` 托管
  WinRT XAML 视觉树，由系统维护 DirectComposition 合成树。UI 入口以 MTA 引导，
  持有 COM 生命周期并等待专用 STA 消息线程退出；
  `WindowsXamlManager` 在线程级共享至退出，避免切换后无法重新初始化；source、
  事件订阅和窗口则归 shell renderer 所有。根节点在场景更新时保留，以维持指针捕获；
  文本通过 XAML Measure 获取 DesiredSize。生成绑定只写入 OUT_DIR。
  eleven 在 RenderScene.background_material 中描述 Acrylic 染色参数，以 background
  作为不透明回退色；renderer 声明 acrylic_background 能力，其他原生 renderer 拒绝该材质。
  XAML renderer 在呈现时延迟创建 HostBackdrop AcrylicBrush，并按背景参数缓存；
  系统策略回退交由画刷处理，创建/配置/挂载失败则记录诊断并换为 SolidColorBrush。
  缓存的画刷在窗口和 XAML source 之前释放；不改变引擎/IPC model，不新增进程启动静态依赖。
  外框优先使用 DWM 原生圆角；不可用时采用直角，不安装 window region。
  renderer 通过环境服务向 backend 提供外框半径，使背景、候选窗与模式提示窗描边一致；
  内部高亮/强调条的圆角仍由 backend 描述，不增加离屏绘制和逐像素上传路径。
  UI 和原生测试 EXE 嵌入系统兼容 manifest。legacy/win10/abc 声明最低
  Windows 10 1507（Rust 标准 target 基线；本地字体使用 DirectWrite 3），eleven 声明最低
  Windows 10 1903；host/UI 共用 DPI 初始化，动态查询 PMv2 API，不可用时回退 PMv1；
  manifest 同时声明 PMv2/PMv1。可选 caret probe 的新版 API 动态解析，缺失时回退普通定位。
  以上是兼容目标，旧版 Windows 实机尚待验收；切换前校验版本，失败通过
  control response 返回 host，由托盘显示原因。
- `SceneOutput::validate` 校验外部窗口集合和总预算，`RenderScene::validate`
  校验文字、几何、命中区与能力声明，不支持的请求明确报错。
  图片通过 shell 注册的不透明资源键查找，renderer 按 `IconResource` 解码与缓存，
  资源 revision 或 target 变化使相应缓存失效。
  HWND Direct2D 的 shadow 使用多层 alpha 轮廓近似软阴影；
  两种插件 renderer 支持裁剪、完整字体与文字布局，透明窗口和竖排能力有所不同。
  scene 契约和隐藏窗口测试不代替真实桌面视觉或跨屏 DPI 验收。
- Windows runtime 持有宿主、UI 子进程与 Job Object；UI 子进程拥有基座和 view。

`UiModel` 包含 context、status、schema_icons、application、input_position、panel_position 和 revision。宿主合并引擎状态、通用应用身份和平台位置，每次改变递增 revision；UI 基座接收后保留该序号，不重新编号。`panel_position` 为通用面板对齐偏好，不携带 backend 样式；UI 用实际尺寸和鼠标锚点所在屏幕工作区解析固定位置。固定位置停用 sticky 上翻；全屏继续居中，纯图标跟随设置可覆盖固定对齐。当前 IPC 为 UI Protobuf v1；context.commit_preview 是引擎提供的通用提交预览文本，legacy 的 preedit.rs 在本地副本上处理 composition/preview/preview_all，样式及拼接结果不写回引擎或 host model。领域 Text 仍以 UTF-8 byte offsets 表达范围，wire 适配器显式映射并校验 UTF-16 code-unit offsets。

同一连接内基座只接受比已接收版本更新的快照。基座只在快照成功呈现后接受交互；
同一已呈现内容的 hover/press 装饰等待重绘时，仍允许释放/取消；新 model、
样式/主题或绘制失败造成的 dirty 状态拒绝动作，释放/取消仅清理旧按压。
发出的 `UiIntent` 附带当前 model 的 revision。宿主发现 revision 不匹配时直接丢弃，避免旧页面操作到新候选。

宿主通过 `EVENT_SYSTEM_FOREGROUND` / `EVENT_OBJECT_FOCUS` 唤醒消息循环；回调不借用 runtime，只筛选相关窗口、递增原子焦点事件代数并投递消息。前景事件及活动窗口自身/子窗口焦点事件推进代数，后台窗口焦点事件忽略。消息分派前及键盘 hook 输入前，以前景 HWND、焦点 HWND、前景线程/进程 ID 和事件代数核对输入目标。发现变化即调用 `AppHost::input_target_changed()`，清空 context、组字标志、提示截止时间和旧位置，并递增 revision 作废排队点击；同时 invalidate caret 的缓存、请求序号和待返回结果。调用 `ClearComposition` 取消引擎组字，丢弃旧目标返回的 commit/通知，保留方案与模式。清理失败时 UI 仍发布空状态，候选操作被拒绝，新按键先重试清理；维护期间不调用引擎，由重建 session 清理。

键盘/候选操作在引擎调用前保存目标，返回后再次同步以处理引擎调用中交付的焦点变化；提交仅在保存的身份完整且与当前目标（含代数）一致时注入。已收到 WinEvent 的快速切走又切回即使 HWND 相同也会失效；同 HWND 内部焦点事件也保守取消组字。未上报/未交付的虚拟控件事件仍无法识别，尚无跨所有输入控件的完整 target/session token；比较与 SendInput 之间也不是原子操作，不宣称解决所有跨应用注入竞态。

部署托盘气泡由 runtime 在开始/结束/失败时单次请求，文案使用宿主语言解析，NIF_INFO 数据临时复制而不写回持久图标，NIIF_NOSOUND 禁止通知声音。系统可以抑制通知，shell 不可用只记录日志，不积压或在 Explorer 恢复时重放。失败通知不再在持有 runtime 借用时运行 MessageBox；DLL 的 DeployFailure 单独保留到部署完成判断，不能将成功重建 session 误认为方案部署成功。AUX 时长设为 0 不影响这项系统通知。

每次启动 UI 创建新的 pipe 名称和全新的 UI session；主程序保持 model revision，向新连接发布最新 model。两端检查对方 OS 进程 ID，拒绝其他进程；新连接不会继承旧连接排队的意图。UI 重启不重放意图，动作确认/可靠投递尚未实现。

## 4. 输入与刷新分离

UI 成功呈现后，通过独立合并槽回传 `UiPresentation { revision, navigation }`。`NavigationMap` 是屏幕四方向到引擎四方向的排列，backend 默认返回恒等映射；legacy 仅在实际反序的帧交换上下方向。host 不读取布局类型或 vertical_auto_reverse，不重排引擎 context。反馈只访问 transport 内存邮箱，键盘路径不等待绘制或 pipe I/O。

`host/navigation.rs` 检查 revision 范围、顺序及排列合法性；允许同一有效输入目标内反馈略落后于引擎高亮/页面更新，避免每次按键递增 revision 后丢失当前画面的导航。焦点、schema/应用、固定定位、维护、候选清空及端口替换会失效旧映射；旧目标反馈不能恢复它。UI 重载不改变 model revision，重绘后可在同 revision 更新映射。UI 重启使用新连接，默认映射等待新帧。

仅有候选时转换无修饰方向键（Caps/Num Lock 不视作快捷键）；按下时锁存映射，重复和释放复用，避免重绘/隐藏使成对按键方向不同。焦点切换或维护开始清理锁存。无匹配按下的释放保持原方向。UI 的滚轮/点击意图已经是引擎方向/索引，不再经过这段键盘转换。反馈异步传递，尚未到达时使用上一有效画面映射或恒等映射，不承诺显示与按键之间的原子同步。

1. 平台将按键转换为 `KeyEvent`，交给 `AppHost`。
2. 宿主通过 `RimePort` 请求引擎，合并返回的上下文/状态。
3. 宿主立即返回 consumed/commit，不访问 UI 通道，也不绘制。
4. 平台注入 commit，并根据 consumed 返回按键拦截结果。
5. 独立刷新消息稍后调用宿主 `publish_model()`。
6. UI 通道保留最新快照，未读取的中间快照会被替换。
7. UI 后台收发线程通知自己的消息循环，`UiSession::flush_ui()` 接收快照并调用 view 呈现。

键盘状态在每次 hook 事件前，通过 `GetAsyncKeyState` 高位清除已松开的左右
Shift/Ctrl/Alt/Win，补偿 Win+L 锁屏等情况下桌面 hook 漏掉的释放。当前事件对应的
修饰键不读取旧异步状态，由 hook 事件更新；被本程序拦截的修饰键按下不使用系统
异步状态判定释放，避免将没有传给系统的按下误当成已经松开。这里只修正本地状态，
不向 Rime 补发释放；被拦截修饰键自身丢失释放的恢复仍有限制。
通用 VK_SHIFT/VK_CONTROL/VK_MENU 根据扫描码/extended 位统一到左右键。
仅绕过 VK_PACKET Unicode 文本及带本程序 commit 标记的注入事件；其他软件生成的
虚拟键照常进入 Rime，以支持改键工具。commit 的 SendInput 结果检查实际事件数。
具体排查与待验收项见 [键盘输入排查](keyboard-input.md)。

通信发送失败时宿主保留待发送 model；绘制失败时基座保留待刷新 model。重试这些操作不重新执行引擎请求，也不重复 commit。

commit 从不存入 UI model 或 UI 通道。意图队列保持 FIFO；成功消费一次后不会因重绘重放。

### 选项与部署通知

`RimeEngine` 在创建 session 并设置启动选项后注册 `set_notification_handler`。回调仅存储当前 session 的选项变化和全量维护结果；部署线程不会持有引擎或窗口对象。宿主线程读取状态时调用 `get_state_label`，将一次性 `RimeNotification` 随 `RimeResponse::Updated` 返回。重新部署和退出时先由 `finalize` 等待维护线程退出，再解除回调；重建 session 后重新注册。

`AppHost` 只在未组字且上下文为空时，把提示文字写进 `UiModel.context.auxiliary`，并用 `auxiliary_kind` 标识中英文、全半角、其他选项或部署中的消息。宿主读取 `show_notifications_time`，通过线程定时器到期后发布清空提示的新快照。空的后续更新保留原截止时间，开始组字就取消提示。UI 重启沿用宿主当前快照和剩余时间。

在首次刷新、方案切换和重新部署后，宿主通过 `GetSchemaIcons` 请求读取当前已部署方案的资源引用。文件查找发生在刷新消息中，键盘 hook 不读图标。`schema_icons` 携带解析到的图标路径和用于刷新同名文件的版本号。托盘和 UI 分别拥有图标资源。提示模式、布局、显示尺寸和绘制命令只在 UI 中处理；UI 不加载 librime，不解析方案 YAML。

## 5. 基础位置

1. Windows 键盘 hook 只处理输入并投递刷新消息，不查询跨进程 accessibility。
2. Host 消息循环在刷新时解析 `position_type`：`mouse` 取得鼠标位置；`auto` 优先使用 `GetGUIThreadInfo`，否则向独立 MTA worker 提交 MSAA/UIA 查询。
3. Worker 只保留最新待处理请求；旧序号、前景窗口/焦点变更或超过 500ms 的结果被丢弃。查询期间可暂用同一目标的短期缓存，否则回退到鼠标。无可用 caret 时也回退到鼠标。
4. 平台调用 `AppHost::update_input_position`，经 model 发送物理屏幕坐标的锚点矩形。非零高度表示文字游标；零高度表示鼠标等点状锚点。不传 HWND 或候选窗尺寸。
5. DirectComposition backend 用实际绘制尺寸决定候选窗位置：文字游标下方优先、底部空间不足时翻到上方、按目标显示器工作区调整边界。点状锚点的 20px 偏移也在 backend 内。随后调用 `SetWindowPos`。

legacy 的 margin 在配置解析中保留符号、按绝对值夹取到至少高亮 padding；输入值允许 -256..=256。UI 根据当前样式决定可见性：任一 margin 为负时隐藏普通 composition，纯 AUX/状态提示与 schema_id 为 `.default` 的方案菜单例外。显示例外的布局按 margin 绝对值计算。隐藏复用空 context 的窗口隐藏与交互清理路径，递增本地呈现序号使排队截图失效，不修改 host model 或调用引擎取消组字；键盘选择照常。schema 覆盖和热重载只改变这项 UI 策略。

legacy 用 UI 本地 `placement::Sticky` 记录非全屏候选的上翻状态：第一次按含阴影留白的物理窗口高度判断下方空间，此后候选变短也保持上方。候选消失、上下文为空或因负 margin 隐藏、锚点 x/底部相对上一帧移动超过 50 个物理像素、工作区/DPI 或锚点种类变化时重置；方案切换和成功替换配置也重置。全屏和无候选提示不保留 sticky。呈现成功后才保存新状态。

`vertical_auto_reverse`（默认 false）复用这次最终上下方判断，仅普通非全屏 `vertical` 生效。触发时再布局一次，按完整文本块/候选行平移，命中保持原页面索引。逐项滚轮方向反转，直接翻页方向不变。backend 把最终方向写入
`RenderPresentation::placement_above`，Windows renderer 据此定位，不再独立根据缩短后的高度改回下方。不新增配置或 IPC 样式。

Host 与 UI 在创建窗口前启用 per-monitor V2 DPI awareness。view 不查询目标应用的光标，host 不查询 view 的布局尺寸。use_caret_hook 默认关闭；启用后 worker 在外部 accessibility 失败时使用构建期汇编、校验并嵌入 host 的 x86/x64 探针，不发布辅助 EXE/DLL。主程序直接识别目标、写入探针、创建远端线程，并读取返回矩形。探针在目标 UI 线程安装临时 `WH_CALLWNDPROC` hook，通过原版 TSF COM 编辑会话读取 caret，不实现 TSF 输入服务。ARM/ARM64EC 与 ARM 主机仿真场景、权限或模块查询失败均普通回退。宿主远端线程等待 150ms；未完成时保留单个 pending 分配。远端返回 3 表示内部 200ms 消息等待失败，UI callback 可能仍运行，因此即使远端线程已结束，也保留页面并停止探测至目标退出；未知退出状态同样处理。worker 退出不释放状态不确定的执行页面，目标退出时回收。源码、ABI 与 SHA-256 见 resource/caret-hook-origin.md；真实应用、跨位数、provider 卡住和跨 DPI 仍待桌面验收。

## 6. 候选点击和翻页

1. 候选窗口自行处理鼠标消息（不安装全局 mouse hook）。`ui::renderers::input` 由两个 renderer 的窗口过程共用：`WM_NCHITTEST` 返回 `HTCLIENT`（`STATIC` 类默认 `HTTRANSPARENT` 会把输入交给下层窗口），`WM_MOUSEACTIVATE` 返回 `MA_NOACTIVATE`，移动时 `TrackMouseEvent(TME_LEAVE)`，按下 `SetCapture`，`WM_MOUSELEAVE` 转为 `PointerEvent::Leave`，`WM_CAPTURECHANGED/WM_CANCELMODE` 转为 `Cancel`。坐标统一用 `ClientToScreen` 换成屏幕坐标。
2. 事件进入线程局部队列（连续移动合并为最新坐标，按下/抬起顺序保留），队列由空变非空时投递一次线程消息；UI 消息循环取尽队列交给 `UiSession`。renderer 不反向依赖 `candidate`。legacy 的 `hover_type = "hilite"` 命中非当前高亮候选后发送 `HighlightCandidate`，不提交文字。
   `semi_hilite` 只更新 backend 本地 hover，通过 `take_repaint_request` 让 controller 标记 dirty；事件循环随后 `flush_ui`，沿用原 model/revision 绘制。渲染失败时 dirty 保留供重试，本地装饰不进入 IPC 或引擎。
   `click_to_capture` 开启时，有候选的面板点击附带本地截图任务；指针分派保存矩形、revision、呈现帧序号、origin 和原动作，消息循环确认仍有效后执行屏幕截图写剪贴板，再发送原选择/翻页意图。截图与剪贴板不进入 IPC，默认关闭。
3. 具体 view 自己判断命中并返回 `UiAction`。
   LeftPress 高亮并保存页面候选，LeftRelease 只在同候选命中时提交；页/候选/应用/方案/锚点/样式变化或 Cancel 使按压失效。高亮响应携带的 `highlighted`、`commit_preview` 等临时字段变化不取消按压；win10 与 legacy 采用相同的取消范围。按压短条缩小至 0.8，一秒定时器只恢复装饰，不取消仍按住的按钮。LeftClick 保留供脚本直接选择。基座在处理本地装饰前保存本帧是否允许交互，拒绝未成功呈现或已有 dirty 状态的动作；不会因为本次按压标脏而误拒绝高亮。截图任务先按捕获 revision 发意图，再读新 model 重绘。
4. 基座发送 `UiIntent { revision, action }`。
5. pipe worker 收到意图后唤醒主程序消息循环，后者调用 `process_ui_action()`。
6. 宿主验证 revision，经 Rime 协议执行候选选择、移动高亮或翻页。legacy 在 UI 端解释 `paging_on_scroll`：默认发送 `MoveCandidate`，页内调用 librime 高亮 API，越界使用上下键；启用时发送 `ScrollCandidates`，调用 librime `change_page`。配置不跨 IPC 传递。
7. 宿主返回 commit 给平台；新的 model 稍后再发给 UI。

脚本或其他 view 可以直接调用 `UiSession::dispatch_action()`，无需模拟鼠标。该方法只向后台发送队列写入意图，不调用引擎、不在窗口过程内等待 pipe。候选窗口只接收落在自身上的鼠标消息，不再拦截其他窗口的输入；旧 revision 的操作仍可能被宿主拒绝。

## 7. IPC 和进程生命周期

托盘的 `tray_menu::Snapshot` 在主循环读取方案/选项后生成。`tray.rs` 只构造原生菜单并返回命令，`TrackPopupMenu` 期间不持有 runtime 借用；打开前取消组字，菜单内按键绕过引擎，关闭或取消后重建键盘状态并重新安排刷新。`runtime::execute_menu` 统一执行命令并复核维护/启用状态；选项命令还携带 schema ID，adapter 拒绝过时菜单。

`rime/options.rs` 读取 schema switches、互斥组和 default save_options；用户菜单选择只保存声明的值到 librime user 配置。`StartSync` 调用 sync_user_data，沿用维护轮询和 session 重建生命周期，单独显示同步结果。停用状态在 AppHost 拦截按键及 UI 意图并清空显示，Tray 单独保存停用图标状态，Explorer 恢复仍使用当前状态。调试开关只控制宿主逐键诊断。

位置/语言命令读取现有 TOML、保留其他值、校验 live-update 差异，以临时文件替换后立即进入正常 reload 路径；序列化会移除注释并重新排版。`relaunch.rs` 启动当前 EXE 的 `--restart <pid>` 实例，子进程在单实例 mutex 之前等待旧进程退出（15 秒上限），旧进程走正常清理；启动新进程失败时旧进程继续运行。真实整程序交接尚待桌面验收。

托盘由 host 固定持有，不采用 Weasel 算法服务器的 `display_tray_icon` 开关。隐藏顶层窗口接收 Explorer 的 `TaskbarCreated` 后仅设置原子待恢复标志并投递 host 线程消息；主循环取走标志，用当前 NOTIFYICONDATAW 重新注册。独立标志避免右键菜单模态循环消费线程消息后丢失恢复请求。Shell 注册/修改失败由一秒 watchdog 重试，注册失败不终止 host 启动。重复注册以相同 HWND/uID 做 ADD/MODIFY 协调，恢复不改变 engine、UI 进程或 model revision。

- 主程序先取得 `Local\rime.toy.single-instance` mutex，再加载配置、创建消息队列与 pipe 并启动 UI；之后才初始化宿主 COM、托盘与 Rime。UI 不等待宿主 COM，两边的 COM 初始化可并行；第二个实例直接退出。
- 加载配置后、引擎初始化前取得原版 WeaselDeployerExclusiveMutex；启用持有、停用释放，停用时手动维护临时持有至结束。冲突拒绝启动/启用/维护，退出/重启走 RAII。该对象按原版检查命名对象是否存在，不作为可等待的线程锁。
- SystemIme 在延后刷新阶段用每次上限 10ms 的 IMM 消息查询/关闭当前焦点对应的系统 IME，记录自己关闭的 HWND/线程/PID；切目标、停用、维护和正常退出恢复。键盘 hook 不发送 IMM 消息。Win32 消息替身测试不证明 TSF-only IME、首键竞争或真实应用兼容；异常终止不保证恢复。
- 使用相邻的 `rime.toy.ui.exe`，通过显式 executable 路径启动。子进程先暂停创建，加入设置 `KILL_ON_JOB_CLOSE` 的 Job Object 后恢复；不继承主程序句柄。
- UI 恢复执行后，宿主才在原线程初始化 Rime；UI 的连接和图形资源初始化可与引擎并行，不等待首份 model。正常启动调用 `start_maintenance(false)`，确需维护时 join，完成配置部署与 session 创建后才安装 keyboard hook、进入宿主消息循环。初始化失败时局部子进程 owner 负责清理，不留孤立 UI。尚未提供独立的 UI-ready 握手或启动期间的宿主消息泵。
- pipe 使用 owner-only DACL，只接收本机客户端，首个实例独占；两端核对 OS 进程 ID。连接名称包含主程序 PID、时间与连接序号，每次重启换新连接。
- 帧为 4 字节 little-endian 长度加 Protobuf body，最大 2MiB，控制消息最多 4KiB；首轮 Hello/Welcome 协商 v1/UTF-8 能力及连接 epoch。随后传 Snapshot、ReloadConfig、Intent、Presentation、Shutdown 或 RequestSnapshot，所有帧校验方向和 epoch。与旧 JSON v6 不互通。
- byte pipe 使用 overlapped I/O，同一个 worker 同时挂起独立 read/write，通过完成事件与邮箱事件唤醒；端口方法只访问内存邮箱。model 保留最新快照，意图 FIFO 上限为 64；发送队列满时拒绝新意图，接收队列溢出时断开。重连自动发送最新 model，不重放旧意图。
- 子进程连接等待最多 5 秒。连接关闭后 UI 退出。主程序每秒检查子进程，异常退出至少间隔 3 秒重启；连续失败最多 3 次，稳定运行 30 秒后恢复预算。托盘可手动重启并重置预算。
- 托盘「退出」或系统结束会话走统一清理：停止消息循环、移除键盘 hook、发送 Shutdown、等待 UI 750ms、终止仍存活的 UI，然后释放引擎、pipe worker、托盘等资源，最后释放 mutex。
- 主程序退出导致 Job Object 的最后一个句柄关闭时，系统清理已加入 job 的 UI 子进程，包括主程序被终止的情况。

```mermaid
sequenceDiagram
    participant H as 主程序
    participant J as Job Object
    participant U as UI 子进程
    H->>H: 获取单实例 mutex，读取配置并创建消息队列 / pipe
    H->>U: CreateProcessW(CREATE_SUSPENDED)
    H->>J: AssignProcessToJobObject(UI)
    H->>U: ResumeThread
    par UI 预热
        U->>H: 连接 pipe worker，双方检查 PID
        U->>H: Hello：版本范围 / UI_UTF8 能力
        H-->>U: Welcome：v1 / 新 epoch
        U->>U: 初始化窗口与图形资源，进入 UI 消息循环
    and 引擎初始化
        H->>H: 初始化宿主 COM、托盘
        H->>H: Rime 快速维护检查，必要时等待部署
        H->>H: 创建 session，安装 keyboard hook
    end
    H->>U: 最新 UiModel
    alt 正常退出
        H->>H: 卸载 keyboard hook
        H->>U: Shutdown
        U-->>H: 退出并关闭 pipe
        H->>H: 有限等待，清理剩余资源
    else 主程序异常退出
        H->>J: 最后一个 job 句柄关闭
        J->>U: 系统终止
    end
```

## 8. 当前限制与验证

- 当前 Windows 装配固定选择 `LocalRimePort` 和 named pipe；候选进程自行读取
  `rime.toy.ui.toml`，可选 `legacy`（DirectComposition）、`win10` 或 `abc`
  （D2D HWND render target，多窗口）。`Backend` 枚举在候选进程分派 `UiBackend`，
  配置重载时先解析活动后端并准备资源，成功后替换。配置段按后端隔离，
  不加入 `UiModel`。IPC v1 已接入，迁移明细与待办见 [UI 迁移进度](ui-migration.md)。
- 绘制已离开主程序；同步 `RimePort` 仍可能阻塞键盘 hook。候选窗口鼠标消息与绘制共用 UI 线程。
- worker 已使用 overlapped I/O 和有界握手/半帧/写超时；不在超时内强制重启仍活跃但不绘制的 UI，可从托盘手动重启。
- IPC 已有版本/能力协商和连接 epoch，仍没有动作确认或自动重发；断线时未执行的意图可能丢失。过期操作直接丢弃，UI 暂时卡住时点击可能无效果。
- 请求执行后响应丢失的结果不确定性，仍需请求编号与去重协议处理。
- 协议、transport、UI 基座已拆成 workspace crates；具体后端仍是 UI 库内部模块，尚未独立发布。
- 已有 model revision 防过期 action；目标窗口/输入会话 token 尚未实现，无法证明窗口切换后延迟 commit 一定投向原窗口。不能把 revision 测试当作焦点隔离验收。
- UI 与设置应用均不依赖 librime；host 禁用默认 feature 可测试无引擎接口，但不生成 host EXE。
  四个原生 UI 后端均随 UI runtime 编译，
  DirectComposition 尚未成为独立可选编译依赖。win10 只支持精简字体/宽度/明暗配置，
  不继承 legacy 样式，编码无选区/光标，超长单项和超高面板裁切；abc 字体族/字号与
  抗锯齿可配，窗口按测量文字自动宽高并保留最小尺寸，中英文模式提示复用 AsciiMode
  AUX 超时，其他 AUX 不绘制窗口；两者桌面视觉均待验收。

测试覆盖宿主/view 双向交互、最新快照合并、绘制失败后重试、UI 断开仍返回输入结果、引擎断开不改 model、旧版本意图丢弃、真实 pipe 大帧分块与跨进程往返；单实例跨进程竞争/释放、owner 进程被杀后的 mutex 释放、重启冷却/上限/手动重启/稳定恢复策略、UI 启动与替换、Shutdown 超时强杀及 Job Object 清理。`apps/host/tests/notifications.rs` 在独立进程和临时目录中用真实 librime 验证选项切换、部署及 AUX 快照。另有宿主配置拒绝/规则恢复、监听替换、焦点代数提交拒绝、caret 缓存失效和气泡数据测试。测试不安装桌面 hooks；真实 WinEvent 交付、托盘/候选交互及跨窗口输入仍需按 `desktop-acceptance.md` 验收，不能将策略测试当作完整 target/session 隔离通过。
