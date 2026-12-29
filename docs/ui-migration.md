# UI 迁移状态

本文汇总当前实现、验证边界和下一步，不保留逐批开发日志。
配置用法见[使用指南](guide.md)，模块职责见[架构说明](architecture.md)，
验证入口见[构建与验证](build-validation.md)，实机项目见[桌面清单](desktop-acceptance.md)。
`legacy` 表示 WeaselUI 兼容后端，不表示废弃。

## 设计与边界

- host 管理输入、引擎和权威 model；独立 UI 进程负责后端配置、布局和交互。
  host↔UI 使用 [Protobuf v1](ipc-ui-v1.md)，不携带后端样式。
- `rime.toy.toml` 管理 host/引擎，`rime.toy.ui.toml` 管理 UI 后端和样式。
  UI 自行校验、保存和热重载；未知 active backend 字段或非法值报错。
- backend 决定样式、布局、命中和动作，输出公共 scene 与呈现参数；runtime 负责
  有界执行及不透明载荷传输；shell 持有 renderer，管理窗口、DPI、资源和故障恢复。
  renderer 不解释预编辑、候选或模式。
- 公共图形契约位于 `crates/ui-graphics`；`RendererServices` 只提供能力和测量，
  工作区与 DPI 来自独立平台服务。Lua/WASM 使用 ABI 2、`SceneOutput` 和显式
  `measure_layout`，旧插件明确拒绝，程序、插件、清单与资源需成套更新。
- Web 使用独立 Web ABI 1 和 WebView2 Composition，DOM 不转换成公共 scene，
  不扩展 host↔UI 业务协议。插件发现和 renderer 可用性判断由 UI 管理。
- Lua 为受信任本地脚本，WASM 为不可信插件。`ui-runtime` 启用原生 UI、Wasmi、
  SDK、XAML 和 WebView2；`lua-ui` 另启用 Lua。默认 host 不引入这些依赖，
  UI-only 构建不链接 librime。
- 系统门槛由 renderer 声明并在创建前检查：DirectComposition 和 HWND Direct2D
  的 x86/x64 兼容目标为 Windows 10 1507，XAML Island 为 1903；DPI API 动态回退
  至 Per-Monitor V1，私有字体使用 DirectWrite 3。兼容目标不等于实机验收通过。
- 保留旧 YAML 字段名和有效语义，但不读取 `weasel.yaml` 或 schema YAML 中的 UI
  样式；librime 方案及词典仍使用引擎 YAML。

## 后端状态

| 后端 | 当前实现 | 主要限制 |
| --- | --- | --- |
| `legacy` | WeaselUI 兼容布局、样式和交互，含贴边逐角圆角；DirectComposition | 完整像素兼容及桌面组合验收待完成 |
| `win10` | 横向换行、编码/AUX、点选、翻页、滚轮及系统明暗；HWND Direct2D | 不追求 legacy 样式一致 |
| `abc` | 独立预编辑、候选和中英文提示窗口，文字测量伸缩、右对齐注释、经典边框与按钮 | 保留控件最小尺寸，超长单项裁切；仅显示中英文模式 AUX |
| `eleven` | XAML Island、横向换行、强调色短条、亚克力及纯色回退 | 仅显示中英文模式 AUX；无内部滚动，旧系统外框直角回退 |
| WASM | 清单发现、统一 Wasmi 适配器、多 surface、文字测量、资源键和平台服务 | 内部滚动由插件实现；真实桌面跨屏待验收 |
| Lua | UI 线程内 Lua VM，共用公共图形契约；普通和 ABC 示例自行布局、定位与处理手势 | 受信任脚本；真实点选、长期热重载和跨 DPI 待验收 |
| Web | HTML/CSS/JS、透明 WebView2、revision 绑定的动作、CSS 尺寸回报、设置内嵌预览 | 需系统 Runtime；单窗口，透明区域鼠标穿透及真实桌面验收待完成 |

Lua/WASM 均可选 `hwnd_direct2d` 或 `direct_composition`，按 renderer 能力校验场景；
XAML Island 当前仅供 eleven。eleven 按需初始化 XAML/亚克力，画刷失败回退并缓存失败，
Windows 11 使用 DWM 原生圆角，其他环境使用直角外框，内部高亮圆角独立处理。
接口见[公共图形契约](graphics-contract.md)、[Lua 后端](lua-backends.md)、
[WASM 后端](wasm-backends.md)及 [Web 后端](web-backends.md)。

## 已迁移的兼容功能

| 范围 | 已实现 |
| --- | --- |
| 布局 | 横排、竖排、竖排文字及对应全屏布局；工作区约束、候选换行/换列、单条文字折行、全屏字号试算、注释列对齐 |
| 放置 | 负坐标和 DPI 命中、sticky 上翻、上翻反序及物理方向键映射、竖排角色左右排列、固定位置 |
| 字体与文字 | 角色字号/修饰、零字号隐藏、字体回退/别名/私有文件、行高/基线、外伸保护、UTF-16 序号、长候选缩写、编码/AUX 选区和静态光标、三种 preedit 模式 |
| 配色与装饰 | 主题预设、颜色格式/透明色、明暗切换、角色继承、背景/边框、贴边逐角及半球形圆角、阴影、候选标记和翻页指示器 |
| 指针 | 按下高亮、同控件释放提交、取消、滚轮导航、hover 引擎高亮、本地半高亮、可选点击截图 |
| 配置 | UI/host 热重载、schema 样式覆盖、按应用引擎选项与 UI 样式、负 margin 隐藏普通候选并保留提示例外 |
| 图标与通知 | 程序/托盘/方案图标、图文/纯文字/纯图标模式、选项及部署 AUX、部署气泡 |
| 托盘与生命周期 | 启停、方案/选项、位置、目录、语言、调试、同步、部署、UI/整程序重启、Explorer 重启后恢复 |
| 引擎与定位 | 文件监视去抖部署、Weasel 部署互斥、焦点代数与提交前复核、可选 x86/x64 caret 探针、IMM 关闭与恢复 |

托盘「UI 后端」列表按内置、插件分组，组间加分割线；各组按显示名称排序
（忽略大小写，同名按 ID），不可用项保留错误提示。「刷新后端列表」仍独立在末尾。

原版功能对照见[差异复核](migration-audit.md)。`display_tray_icon` 不迁移，host 固定持有
托盘。应用内预编辑与 TSF 尚未实现，不能通过 UI 配置模拟支持。

### Legacy 兼容细节

- 首/中/末/唯一候选、编码选区、换行/换列、左右镜像及上翻反序共用逐角规则；
  填充、描边和阴影共用角标，Hemispherical 使用面板半径及边框扣减。
- 默认 `corner_style = "legacy"` 使用原版 0.382 控制点 Bézier；显式 `circular`
  和 `continuous` 可选。短条使用高亮半径，间距不重复叠加 padding；普通/全屏
  窗口保留阴影、边框与截图裁剪留白。
- schema/app 原始字段合并后按原版规则归一化负长度、角色字号、主字号回退、
  `border` 优先级和全屏布局约束；保留严格类型、枚举、未知字段及预算校验。
  margin/阴影偏移的符号语义不变，细则见[使用指南](guide.md#legacy-参数容错)。
- 设置表单显示有效值，编辑已有优先字段并保留注释；查看和预览不改写手工配置。
  故障机制及原版源码依据见 [Legacy 复核](legacy-review.md)。

## 故障恢复与交互约束

- DirectComposition 重建先解除并释放旧 HWND target；pointer 输出同步完整窗口集合、
  尺寸、原点和 scale，旧窗口事件按实例 token 拒绝。
- 文字测量与绘制统一字号、折行、基线和显式行距；保留字体请求/范围、ink/caret。
  图标资源带 revision，同路径更新可失效缓存；插件只引用注册资源键。
- 显示器、工作区及 DPI 变化触发重布局；启动配置/插件失败回退 legacy，重载失败
  保留当前后端。永久运行/呈现错误尝试恢复 legacy，保留保存的选择且不无限重试。
- 锁屏期间临时平台查询失败不永久禁用 Lua；访问拒绝、target 重建、设备移除/重置及
  DXGI 暂不可用时隐藏并保留后端，后续刷新重试。脚本异常及非法场景仍走故障回退。
- controller 区分本地装饰待重绘和未成功呈现的新 model，使快速释放/Cancel 可清状态。
  legacy 按压绑定原始 preedit，页面、候选或目标变化取消；滚轮覆盖可见面板空白及间隙。
- Web 初始化在同一 STA 异步推进，可取消，阶段超时 15 秒；独立 profile、`.localhost`
  虚拟域名、阶段诊断和相同配置短期重载合并已接入。偶发导航超时仍未证明消除，
  冷启动和跨进程重启需实测；排查方法见 [Web 文档](web-backends.md#启动慢或重启后回退排查)。

## 通用设置窗口

[独立 Win32 设置程序](ui-settings.md)提供原生侧栏、动态表单、内存草稿、保留注释的
校验/原子保存及外部编辑冲突检测；设置与预览不连接 host 或输入引擎。

- 固定外框优选 1120×800 逻辑像素，启动/DPI 变化按当前工作区收小，禁用最大化和
  拖动缩放；重建字体、布局与预览资源。通用说明按可用宽度换行并测量高度。
- 左右 GroupBox 自行清理背景，列表保留底部间距；仅表单子树启用双缓冲。
- 左侧“通用”置顶，内置在前、插件在后，各组按显示名称排序（忽略大小写，同名按 ID）；
  不显示分割线或分组标题，排序不改变草稿页的身份映射。
  字段单行对齐、tooltip 说明、数值滑条和精确输入共用草稿校验及联动。
- 首次加载/重新载入在后台读取、解析和发现插件，失败保留草稿；关闭不等待 worker。
  保存校验和原生/Lua/WASM 执行仍在 UI 线程，可能增加单帧耗时。
- 具体后端页提供固定样例预览，可折叠和调整高度，空间不足时缩小；通用页不创建
  后端预览。完整 surface 组等比缩放、裁剪、禁用输入；收起/禁用释放旧实例。
  Web 初始化异步推进，切换/关闭可取消，不出现独立置顶预览窗。
- 保存后沿用文件监视重载，不提供运行中重载确认；表单不编辑完整 schema/app 覆盖。

## 验证状态

以下为已执行的自动化范围，不代表所有后端已完成桌面验收；构建与跨架构边界见
[构建验证](build-validation.md#已验证范围)。

| 范围 | 已验证内容 |
| --- | --- |
| Legacy/图形 | 参数归一化、六布局、16 种逐角组合、三种曲线、100%/125%/150% DPI 路径及隐藏窗口呈现；字体/折行/基线、资源 revision、过期事件与故障恢复 |
| Lua | 实际脚本/清单、settings、完整 model、测量/布局/手势、预算与非法输出；两种 renderer 的多窗口、输入来源和资源释放 |
| WASM | 当前 ABI 2 横排/竖排模块在 x86/x64、两种 renderer 下的切换、点选、翻页、取消、重载和坏模块处理；多 surface/服务负向检查 |
| Web | 实际 HTML/CSS/JS、透明参数、revision 消息桥、尺寸、销毁及连续重建；设置预览父子关系、禁用输入、非置顶、主题与分数 DPI 几何 |
| IPC/独立 UI | x86/x64 transport、双向跨位数通信、Release UI 快照/重载/退出及带候选的后端切换 |
| Win32 设置 | 此前 x64 Release、原生 HWND 编辑/滚动/保存、异步加载、说明换行、GroupBox 完整边线/残影、工作区上限及 Legacy 预览可见性；合成 96/120/144/192 DPI。侧栏排序变更后 x64 Windows 库测试 15 项通过，含同名排序、分页映射及无额外分组行；本次未做桌面验收 |
| 托盘后端菜单 | x64 Windows 定向单元测试 3 项通过：内置/插件分组、组内排序、同名 ID 次序、不可用提示与勾选状态、空组分割线；未做可见桌面验收 |

Win32 绘制回归覆盖通用/Legacy 两页 60 次展开/收起；使用隔离配置和截图检查，不修改
运行配置。旧设置前端的历史测试不计作当前前端通过。所有隐藏窗口、故障注入和合成
DPI 结果均不能替代真实跨屏、焦点、透明像素、显卡掉线或长期运行验收。

## 限制与下一步

- 按[桌面清单](desktop-acceptance.md)复核真实输入、点选/释放/hover/截图组合、焦点、
  负坐标、多屏 DPI、重载和重启；设置窗口另验收中文 IME、键盘导航和无障碍。
  托盘后端分组与排序另需实测多语言菜单显示、插件刷新和切换。
  设置侧栏另需实测多插件排序、鼠标/键盘切页、无效输入阻止切页与重载后选中页保持。
- 旧版 Windows 的启动、候选切换、私有字体和定位需实测；eleven 另验收亚克力、
  透明/节能回退。legacy 仍需新旧像素对比、特殊字体、极窄窗口、全屏和上翻组合验收。
- 真实设备丢失后的主动重绘/恢复、Lua/WASM 复杂脚本、资源热更新及长期运行待验收。
- caret 探针需真实应用、跨位数/跨 DPI/provider 超时验收；ARM64 普通定位回退。
  IMM 替身测试不证明 TSF-only 兼容，异常退出不保证恢复系统 IME。
- 完整虚拟控件 target/session token、内容/位置 revision 拆分、动作确认/去重尚未实现。
  ARM64 当前变更需远端 CI 确认；严格 Clippy 尚未通过。

## 源码入口

| 职责 | 入口 |
| --- | --- |
| 候选进程与消息循环 | `apps/candidate/src/` |
| shell/后端装配 | `crates/ui/src/shell/` |
| 发现、配置和设置 schema | `crates/ui/src/config/{registry,mod,schema}.rs` |
| 设置应用与本地预览 | `apps/settings/src/settings/` |
| 公共图形契约 | `crates/ui-graphics/`、`crates/ui/src/render.rs` |
| legacy 布局/解析/序号 | `crates/ui/src/backends/legacy/{layout,settings,label}.rs` |
| renderer/文字/定位/捕获 | `crates/ui/src/renderers/` |
| WASM | `crates/ui/src/runtime/wasm.rs`、`crates/ui/src/backends/wasm.rs`、`crates/ui-wasm-sdk/`、`examples/wasm-backends/` |
| Lua | `crates/ui/src/runtime/lua.rs`、`crates/ui/src/backends/lua/`、`examples/lua-backends/` |
| UI 协议与传输 | `proto/ui.proto`、`crates/protocol/src/`、`crates/transport/src/` |
