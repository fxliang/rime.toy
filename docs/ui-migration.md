# UI 迁移状态

本文汇总当前实现、限制和下一步。配置用法见[使用指南](guide.md)，
模块职责见[架构说明](architecture.md)，构建验证见[构建与验证](build-validation.md)，
真实应用验收见[桌面清单](desktop-acceptance.md)。
`legacy` 表示 WeaselUI 兼容后端，不表示废弃。

## 设计与边界

- 主程序管理输入、引擎和权威 model；独立 UI 进程负责后端配置、布局和交互。
  host↔UI 使用 [Protobuf v1](ipc-ui-v1.md)，不携带后端样式。
- `rime.toy.toml` 管理 host/引擎，`rime.toy.ui.toml` 管理 UI 选择和样式。
  UI 自行校验、保存和热重载；未知 active backend 字段或非法值报错。
- backend 决定样式、布局、命中和动作，输出公共 scene 与呈现参数；
  runtime 负责有界执行及不透明载荷传输；shell 持有 renderer，统一管理窗口、
  DPI、资源和故障恢复。renderer 不解释预编辑、候选或模式。
- 公共契约位于 `crates/ui-graphics`，包含 scene、文字布局、surface、
  图形能力及平台服务；`crates/ui/src/render.rs` 重新导出这些类型。
  `RendererServices` 只提供能力和测量，工作区与 DPI 来自独立平台服务。
- Lua/WASM 统一使用插件 ABI 2、`SceneOutput` 和显式 `measure_layout`。
  backend 适配层提供完整逻辑 model、独立 settings/environment，并校验业务动作。
  旧插件明确拒绝，主程序、UI、脚本、模块、清单和资源需成套更新。
- `ui-runtime` 启用具体 UI 模块、Wasmi、SDK 和 XAML 绑定；
  `lua-ui` 另启用 Lua，构建任务默认包含它。默认 host 不引入这些依赖，
  UI-only 构建不链接 librime。
- 插件发现、renderer 可用性判断和后端目录由 UI 管理，host 仅消费返回的目录。
  Lua 是受信任本地脚本后端，WASM 用于不可信插件。
- 系统门槛由 renderer 声明并在创建前检查。DirectComposition 和 HWND Direct2D
  的 x86/x64 兼容目标为 Windows 10 1507，XAML Island 为 1903。
  DPI API 动态回退至 Per-Monitor V1，私有字体使用 DirectWrite 3；
  这些声明不代表旧系统或 ARM64 已通过实机验收。
- 保留旧 YAML 字段名和有效语义，但不自动读取 `weasel.yaml` 或 schema YAML
  中的 UI 样式；librime 方案及词典仍使用引擎 YAML。

## 后端状态

| 后端 | 当前实现 | 主要限制 |
| --- | --- | --- |
| `legacy` | WeaselUI 兼容布局、样式和交互，含贴边逐角圆角，使用 DirectComposition | 完整像素兼容及桌面组合验收仍待完成 |
| `win10` | 横向换行候选栏、编码/AUX、点选、翻页、滚轮及系统明暗，使用 HWND Direct2D | 不追求 legacy 样式一致 |
| `abc` | 独立预编辑、候选和中英文提示窗口，按文字测量伸缩、右对齐注释、经典边框与按钮 | 保留控件最小尺寸，超长单项裁切；仅显示中英文模式 AUX |
| `eleven` | XAML Island、横向换行、强调色短条、亚克力及纯色回退 | 仅显示中英文模式 AUX；无内部滚动，旧系统外框使用直角回退 |
| WASM | 清单发现、统一 Wasmi 适配器、公共多 surface 场景、文字布局、资源键和平台服务 | 内部滚动由插件实现；真实桌面跨屏行为待验收 |
| Lua | UI 线程内 Lua VM，与 WASM 共用图形契约；普通和 ABC 示例自行实现布局、定位与手势 | 受信任本地扩展；真实桌面点选、长期热重载和跨 DPI 尚未验收 |

Lua/WASM 均可选择 `hwnd_direct2d` 或 `direct_composition`，按 renderer 能力校验场景；
XAML Island 当前仅供 eleven。多窗口、完整字体、裁剪、caret、资源键和执行预算见
[公共图形契约](graphics-contract.md)，使用方法见
[Lua 后端](lua-backends.md)和[WASM 后端](wasm-backends.md)。

eleven 的 XAML 和亚克力按需初始化；画刷失败回退并缓存失败结果。
Windows 11 可使用 DWM 原生圆角，其他环境使用直角外框，内部高亮圆角独立处理。

## 已迁移的兼容功能

以下记录实现范围；桌面视觉和组合交互的验收状态见[桌面清单](desktop-acceptance.md)。

| 范围 | 已实现 |
| --- | --- |
| 布局 | 普通横排、竖排、竖排文字及对应全屏布局；工作区约束、候选换行/换列、单条文字折行、全屏字号试算、注释列对齐 |
| 放置 | 负坐标和 DPI 命中、sticky 上翻、上翻自动反序及物理方向键映射、竖排角色左右排列、固定位置 |
| 字体 | 角色字号和修饰、序号/注释零字号隐藏、字体回退范围、字体别名、私有字体文件与热重载 |
| 文字 | 行高/基线、字形外伸保护、UTF-16 序号格式、长候选缩写、编码/AUX 选区和静态光标、composition/preview/preview_all |
| 配色与装饰 | 主题预设、颜色格式及透明色、明暗切换、角色继承、背景/边框、贴边逐角与半球形圆角、原版 Bézier/圆弧/连续曲率、阴影、候选标记和翻页指示器 |
| 指针 | 按下高亮、同控件释放提交、取消按压、滚轮导航、hover 引擎高亮、本地半高亮、可选点击截图 |
| 配置 | UI/host 热重载、schema 样式覆盖、按应用引擎选项与 UI 样式、负 margin 隐藏普通候选并保留提示例外 |
| 图标与提示 | 程序/托盘图标、方案图标、图文/纯文字/纯图标模式、选项及部署 AUX、部署气泡 |
| 托盘与生命周期 | 启停、方案/选项、位置、目录、语言、调试、同步、部署、UI/整程序重启、Explorer 重启后恢复 |
| 引擎与定位协作 | 文件监视去抖部署、Weasel 部署互斥、焦点代数与提交前复核、可选 x86/x64 caret 探针、IMM 状态关闭与恢复 |

配置细节见[使用指南](guide.md)及 [UI 示例](../rime.toy.ui.toml.example)，
原版功能对照见[差异复核](migration-audit.md)。
`display_tray_icon` 不迁移，本项目固定持有 host 托盘。
应用内预编辑与 TSF 尚未实现，不能通过 UI 配置模拟支持。

## 已修复的关键异常路径

- DirectComposition 重建先解除并释放旧 HWND target，再创建新 target。
- pointer 输出同步完整窗口集合、尺寸、原点和 scale，两种插件 renderer
  均支持多窗口创建、更新与移除。旧窗口队列事件由实例 token 拒绝。
- 文字测量与绘制统一点数字号、折行、基线及显式行距，保留请求字体和范围；
  legacy 精确布局服务继续提供 ink/caret 等数据。
- 图标资源保留 revision，同路径内容更新可使缓存失效；插件只能引用注册资源键。
- 平台 DPI、显示器及工作区变化触发 backend 重布局，普通绘制可复用场景。
- 启动配置或插件加载失败回退 legacy；重载失败保留当前后端。
  运行或呈现失败由 shell 尝试恢复 legacy，保留保存的选择，同一故障不无限重试。
- 锁屏切换期间的 Lua 平台环境查询失败不再将脚本标为永久故障；
  Lua/WASM 呈现遇到访问拒绝、target 重建、设备移除/重置或 DXGI 暂不可用时，
  隐藏窗口并保留当前后端，由后续刷新重试。脚本异常、非法场景和其他呈现错误
  仍走故障回退。此路径按故障注入验证，真实锁屏/解锁仍待桌面验收。
- controller 区分本地装饰待重绘和未成功呈现的新 model，快速释放及 Cancel 可清理按压。
  legacy/win10 保留同一组字高亮响应期间的按压，eleven 避免布局与呈现重复借用 renderer。
- legacy 按压绑定原始 preedit，页面、候选或目标变化取消；滚轮覆盖可见面板的
  编码/AUX、空白和候选间隙。

历史 legacy 问题的源码依据与复现边界见 [Legacy 复核](legacy-review.md)。

### Legacy 对标修复（2026-12-29）

- 对照相邻 `rime.toy/WeaselUI` 和 `weasel/WeaselUI`，补齐首/中/末/唯一候选、
  编码选区、横排换行、竖排换列及左右镜像的逐角规则；上翻反序同步翻转角标。
  填充、描边和阴影共用角标，Hemispherical 按原版使用面板半径及边框扣减。
- 默认 `corner_style = "legacy"` 采用原版 0.382 半径控制点 Bézier；显式
  `circular` 与 `continuous` 继续可选。原文档将原版曲线称作圆弧不准确，已更正。
- 短条尺寸使用 `hilited_corner_radius`；移除 margin、候选间距中重复叠加的
  padding；修正候选行右边界及描边路径，恢复普通窗口阴影/边框留白、全屏背景
  内缩和字号试算的阴影空间。保留工作区限制、字号试算预算及零字号角色隐藏。
- 点击截图保留高亮项局部截图，并恢复面板阴影透明时按 margin/padding/偏移
  裁去外围留白；全屏也使用对应裁剪边界。
- 公共 scene 增加受 `per_corner_rounding` 能力约束的 `RoundedCorners`，仅允许
  单个填充/描边/阴影 primitive，校验子节点与节点预算。DirectComposition 支持，
  HWND/XAML 拒绝；设置预览可缩放该节点，renderer 不解释候选角色。
- 实际验证：`lua-ui,settings-ui` 的完整库测试 197 passed、6 ignored；公共图形
  契约 6 passed。原生隐藏窗口覆盖 16 种角组合、三种曲线和 100%/125%/150% DPI，
  包含路径内外点判断及 144 次填充/描边/阴影呈现。UI 和设置程序 x64 Release
  构建通过。命令见[构建验证](build-validation.md)。
- 限制：以上不是新旧截图像素验收；仍需特殊字体、分数 DPI 整数取整边界、
  极窄窗口、真实全屏/上翻/跨屏及截图/hover 组合验证。应用内预编辑和可拖动
  脱离式预览未纳入此次候选外观修复。

## 验证状态

### Workspace 目录调整（2026-12-29）

- 根目录改为虚拟 workspace，三个应用分别位于 `apps/host`、`apps/candidate`、
  `apps/settings`；共享协议、transport、UI、平台能力和测试夹具迁入 `crates/`。
- backend 装配与 renderer 所有权移到 `crates/ui/src/shell/`；设置预览归设置应用，
  候选应用和设置应用共同复用 shell。Lua/WASM runtime 与业务 backend 分目录，
  插件 registry、设置 schema 和配置解析统一在 `crates/ui/src/config/`。
- 三个应用各自嵌入资源；host 构建探针，UI 库生成 XAML 绑定。
  XAML 构建输入集中到 `resource/xaml/`；CPUI 原型和历史复现源码归 `tools/`。
- 构建、打包、协议代码生成、跨进程测试和 CI 的 package/path 已随拆分更新；
  完整测试入口默认选择全部原生应用和业务库，显式 `-p` 保留单包测试。
- Windows x64 完整原生测试 241 passed / 7 ignored，三个应用 Release 构建通过。
  三应用 normal/build 依赖边界、格式、许可证、测试脚本参数转发和协议生成一致性检查通过。
  独立 UI 快照/重载/切换/退出及真实 WASM 模块回归通过；本批复用既有 WASM 产物。
- host 集成测试发现原用例仍把 `font_point=0` 当非法值，与当前 legacy 容错规则不符；
  已改用非法类型验证配置重载回滚，三个真实 librime 集成测试复测通过。
  逐项结果和命令见[构建验证记录](build-validation.md#workspace-拆分验证2026-12-29windows-x64)。
- 限制与下一步：目录迁移及自动化测试不代表新增桌面验收；真实输入、焦点、多屏 DPI、
  锁屏恢复、旧版 Windows 和 ARM64 仍按原验收清单推进。
- CI 入口复核：x86/ARM64 依赖边界及 x64 打包检查通过；release 已增加对 ui-protocol 的依赖。
  x86 完整原生测试复核通过：241 passed、7 ignored。
  x86/x64 Release 候选 UI、独立 UI smoke 及双向跨位数协议往返均通过。
  本机 ARM64 C 编译器与 WASM target 下载阻塞、托管 CI 待验证范围见构建验证记录。
- 现有设置窗口桌面 smoke 全套 15/15 场景通过（含 Native、Scroll/Overlap、预览样式与生命周期）；
  测试脚本的 UIA 坐标、前台激活和 Unicode 输入注入已修正。完整桌面验收仍按原清单执行。
- 脚本和文档收尾：补齐 shell/config 目录索引、独立设置包及 feature 语义、xtask 帮助与
  PowerShell 入口对应表；全部 scripts/tests PS1 语法解析、README/文档本地链接和格式检查通过。

### Legacy 参数读取对标（2026-12-29）

- 对照 `../weasel/RimeWithWeasel/RimeWithWeasel.cpp::LoadWeaselUIStyle`，补齐
  负长度/角色字号取绝对值、主字号不大于零回退 12、原始主字号的角色回退顺序、
  `border` 优先级、全屏竖写最终布局纠正、全屏轴上限清零和六布局间距比较分支。
- 在 schema/app 原始字段合并后归一化；设置表单显示有效数值，边框编辑更新已有
  优先字段并保留注释，不因查看或预览改写手工配置。
- 保留严格类型/枚举/未知字段校验，非有限数及超预算值拒绝；有效非零 max 小于
  min 仍报错。margin/阴影偏移的符号语义不变。具体规则见使用指南。
- 实际验证：完整 `lua-ui,settings-ui` 库测试 202 passed、6 ignored；包含负数、
  六布局、字号读取顺序、schema/app 合并、重载及表单编辑/保存回归。UI 与设置程序
  x64 Release 构建通过，产物位于 `target/x86_64-pc-windows-msvc/release/`。
- 下一步仍为真实桌面全屏与主题组合验收；本批不代表像素一致性或 x86/ARM64 验收。

截至 2026-12-28，当前 ABI 2 已完成以下自动化验证。
具体命令、测试数量、打包及 CI 状态统一见[构建验证](build-validation.md#已验证范围)。

| 范围 | 已验证内容 |
| --- | --- |
| Lua | 实际脚本/清单、settings、完整 model、显式测量、布局和手势、预算与非法输出；两种 renderer 的多窗口、输入来源和资源释放 |
| WASM | 当前源码重编译的横排/竖排模块在 x86/x64、两种 renderer 下的切换、点选、翻页、取消、重载与坏模块处理；服务与多 surface 协议负向检查 |
| IPC 与独立 UI | x86/x64 transport、双向跨位数通信、独立 Release UI 快照/重载/退出，含带候选的后端切换 |
| 图形与生命周期 | 字体/字号/折行/基线/行距、窗口参数替换、图标 revision、过期窗口事件拒绝及一次性故障回退 |

隐藏窗口、合成环境和自动化测试不等于真实跨屏、焦点、透明像素或设备丢失验收。
ARM64 当前变更仍需远端 CI 确认，严格 Clippy 检查尚未通过。

## 限制与下一步

- 按[桌面清单](desktop-acceptance.md)验收真实应用输入、点选/释放/hover/截图组合、
  焦点切换、负坐标、多屏 DPI、重载和重启。
- 在旧版 Windows 验证启动、候选切换、私有字体和定位；eleven 另验收亚克力、
  透明效果/节能策略回退与外框。
- 验收 legacy 贴边高亮的逐角圆角和半球形规则，进行新旧像素比对；
  复核特殊字体 shaping、分段边界、极窄间距和超长无断点内容。
- 验收真实设备丢失后的主动重绘与恢复；连续重建测试不模拟显卡掉线。
- caret 探针需验收真实应用、跨位数、跨 DPI 和 provider 超时；ARM64 使用普通定位回退。
  IMM 替身测试不证明 TSF-only IME 兼容，异常终止不保证恢复。
- 完整虚拟控件 target/session token、内容与位置 revision 拆分、
  动作执行确认/去重以及完整桌面验收仍为后续工作。
- 补充 Lua/WASM 复杂脚本、资源热更新、极端字体和长期运行验收。
- CPUI [通用设置窗口](ui-settings.md)提供侧栏、原生/插件动态表单、内存草稿、
  保留注释的校验保存、外部编辑冲突检测及独立原生预览；设置应用为独立 package，
  其 UI 库依赖启用 `settings-ui` 预览支持，
  独立程序按需启动，xtask 默认构建并纳入三架构 CI 发布包。预览不连接 host 或输入引擎。
  保存后沿用文件监视重载，未提供运行中重载确认。多屏 DPI、旧版 Windows、
  中文输入、键盘导航、屏幕阅读器及锁屏恢复仍需桌面验收。

## 通用设置窗口

当前实现：

- 固定窗口优选 1120×760 逻辑像素，按屏幕工作区收小并居中；
  保留标题拖动、明暗切换、最小化和关闭，移动结束时纠正超出工作区的边界。
- 表单使用原配置键，支持配色下拉、三种字体/字号继承、布局开关与枚举联动。
  Legacy `layout.align_type` 独立对齐文字矩形，与行高及基线设置独立。
- 底部预览使用固定编码和候选样例，可折叠和调整高度；完整 surface 组等比缩放、
  裁剪且禁用输入。预览与设置窗在同一 UI STA 创建、更新和销毁。
- 缓存 surface 在首次显示和遮盖后重绘；呈现前完整重画底板，
  包含半透明面板下方，避免旧内容残留。切换后端时清理脱离的 XAML 窗口。

已验证范围（2026-12-28）：

| 范围 | 实际结果 |
| --- | --- |
| 构建与单元测试 | x64 Release 设置程序和 UI-only 构建通过；x86/ARM64 设置程序曾通过 `cargo check`；最近完整 UI 测试 189 passed、6 ignored，设置模型 4 项通过 |
| 发布构建 | xtask 默认构建 host/UI/settings；本地 x64 Release 完整构建及打包通过，工具测试 11 passed、1 ignored，CI 的 `lua-ui,settings-ui` 组合下设置模型 4 项通过；实际 ZIP 含三个 EXE、CPUI 依赖许可；x86/ARM64 完整构建与新增 CI 测试结果待 Actions 确认 |
| 编辑与保存 | 临时配置验证内置/Lua 表单、分页保留草稿、保存前不写盘、注释保留、继承字号和布局联动 |
| 滚轮 | 五轮切页、控件点击及重新激活后的表单滚动通过，包含大字号横排预览 |
| 生命周期 | 三轮共 21 次原生/Lua/WASM 切页及实际标题拖动通过，无额外可见顶层窗口 |
| 窗口及预览布局 | `-FixedWindow` 固定尺寸、禁用最大化及工作区边界通过；`-PreviewLayout` 九次高度调整、折叠/展开及底板绘制通过 |
| 预览绘制 | `-PluginPaint` Lua、横竖 WASM、双 surface Lua 的首次显示和损坏后恢复通过；`-PreviewBackground` 五后端深/浅/深底板采样通过 |
| 半透明预览 | 移除编码输入栏后的 x64 Release 通过 `-TransparentPreview`：由临时插件设置显示/隐藏固定样例文字，深/浅/深三轮均无残留；同一产物 `-PreviewLayout` 通过，临时配置未写盘 |
| Release 体积 | 依赖 `opt-level="z"`、full LTO、符号剥离后，x64 settings EXE 由 11,031,552 字节降至 8,801,280 字节（约 20%）；`-TransparentPreview` 回归通过 |

上述桌面回归使用独立临时配置，不修改运行配置；像素采样结果限于受测机器和流程。
固定样例不覆盖方案/应用样式、通知及完整交互状态；同线程插件执行可能增加单帧耗时。
下一步为多屏 DPI/工作区变化、显示器热插拔、旧版 Windows、中文输入、无障碍和长期运行验收。
构建、窗口行为和检查脚本见[设置窗口](ui-settings.md)；
依赖兼容性依据见 [CPUI 评估](cpui-evaluation.md)。

## 源码入口

| 职责 | 入口 |
| --- | --- |
| 候选进程入口与消息循环 | `apps/candidate/src/` |
| UI shell 与后端装配 | `crates/ui/src/shell/` |
| 后端发现、配置及设置 | `crates/ui/src/config/{registry,mod,schema}.rs` |
| 设置应用与本地预览 | `apps/settings/src/settings/` |
| 公共图形与服务契约 | `crates/ui-graphics/`、`crates/ui/src/render.rs` |
| legacy 布局、字段解析和序号 | `crates/ui/src/backends/legacy/{layout,settings,label}.rs` |
| 原生渲染、文字、定位与捕获 | `crates/ui/src/renderers/` |
| WASM runtime / 业务适配 / SDK / 示例 | `crates/ui/src/runtime/wasm.rs`、`crates/ui/src/backends/wasm.rs`、`crates/ui-wasm-sdk/`、`examples/wasm-backends/` |
| Lua runtime / 业务适配 / 示例 | `crates/ui/src/runtime/lua.rs`、`crates/ui/src/backends/lua/`、`examples/lua-backends/` |
| UI 协议与传输 | `proto/ui.proto`、`crates/protocol/src/`、`crates/transport/src/` |
