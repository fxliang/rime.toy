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
  Web backend 是 DOM 呈现路径：业务适配校验 model/action，shell 持有 WebView2
  Composition，不把 DOM 强行转换成公共 scene，也不扩展 host↔UI 业务协议。
- 公共契约位于 `crates/ui-graphics`，包含 scene、文字布局、surface、
  图形能力及平台服务；`crates/ui/src/render.rs` 重新导出这些类型。
  `RendererServices` 只提供能力和测量，工作区与 DPI 来自独立平台服务。
- Lua/WASM 统一使用插件 ABI 2、`SceneOutput` 和显式 `measure_layout`。
  backend 适配层提供完整逻辑 model、独立 settings/environment，并校验业务动作。
  旧插件明确拒绝，主程序、UI、脚本、模块、清单和资源需成套更新。
- `ui-runtime` 启用具体 UI 模块、Wasmi、SDK、XAML 绑定和 WebView2 COM 适配；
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
| Web | HTML/CSS/JS 候选窗、独立 Web ABI 1、透明 WebView2 Composition、revision 绑定的点选/高亮/翻页及 CSS 尺寸回报、设置内嵌预览 | 需系统 WebView2 Runtime；单窗口；透明区域鼠标穿透及真实桌面验收待完成 |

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

### Web emoji 行高稳定（2026-12-29）

- Web 示例将默认 `normal` 行高改为字号的 1.5 倍，序号/注释继承主行高，减少
  emoji 回退字体改变候选行高度引起的窗口跳动；保留自然宽度和多行换行，不固定整窗尺寸。
- 本批仅修改 CSS，无需重新编译 Rust。尚未完成真实 WebView2 字体/emoji 组合验证；
  字形宽度、换行或候选数变化仍会正常改变窗口大小，特殊超高字形仍需桌面检查。
- 修改只在源码示例，未覆盖本地运行插件；更新使用目录的 `style.css` 后需重载 UI。

### Web 合入前脚本、CI 与文档核对（2026-12-29）

- 补齐 PowerShell 发布包的 Web 示例；对齐 xtask/PowerShell 的 WebView2 依赖边界检查，
  CI 上传前新增实际 ZIP 资源、默认配置来源、许可和 SHA256 检查。
- 本地构建/测试脚本固定输出目录，设置桌面套件通过 `-WebPreview` 可纳入 Web 场景；
  使用指南、异步预览、测试入口和旧 IPC/功能状态说明已同步。
- 实际验证：x64 三应用 Release 构建通过，完整原生测试 245 passed / 8 ignored，
  工具测试 12 passed / 1 ignored；两种打包入口和 ZIP 内容检查、脚本参数/语法、许可、
  x86/ARM64 依赖图检查通过。命令见[构建验证](build-validation.md)。
- 随后移除 Release 体积优化覆盖，恢复 Cargo 默认 profile；按要求仅做清单和静态检查，
  不重编译。上述产物来自调整前配置。下一步为推送后的 GitHub 完整矩阵和真实慢启动复测；
  未把本轮脚本/打包结果当作新的桌面验收，也未重跑 x86/ARM64 编译或完整桌面套件。

### 设置 Web 内嵌预览（2026-12-29）

- WebView2 创建前将 HWND 附着为预览区的禁用输入子窗口，不创建可见置顶弹窗；
  当前样例 model、草稿 settings、明暗主题沿用设置预览流程。DOM 画面以合成变换
  等比缩小和居中，保持 CSS 自然布局与 resize 语义，并由父窗口裁剪。
- 设置周期刷新消费页面尺寸/失败消息，丢弃网页动作；候选进程行为不变。使用独立
  `WebView2-preview` profile，收起/切换/关闭释放实例；尺寸变化通知预览底板重绘。
- 实际验证：真实 WebView2 测试覆盖透明背景、DOM 消息桥、连续重建及新增预览的
  父子关系、禁用输入、非置顶、尺寸变化、主题、隐藏和 HWND 销毁；分数 DPI 缩放
  几何测试通过，含字号设置传入 DOM。UI 库 133 passed / 2 ignored，设置模型
  5 passed；真实 WebView2 测试单独通过。设置程序和候选 UI x64 Release 构建、
  格式检查通过；产物在 `target/x86_64-pc-windows-msvc/release/`，未覆盖根目录 EXE。
- 新增 `scripts/test-settings.ps1 -WebPreview`，对独立配置做 Web→Legacy→Web
  切换、裁剪范围及初始/损坏后像素检查。本机执行被系统拒绝前台激活阻塞，尚未
  到达 Web 页面截图检查，不能记为桌面验收通过。

### 设置 Web 切换卡顿修复（2026-12-29）

- 设置预览的 environment、controller 和页面加载改为同一 STA 上按周期帧轮询的
  异步初始化，不再在设置回调内同步等待或运行嵌套消息循环；等待时显示加载提示。
  切换后端、收起预览或关闭窗口会取消尚未完成的初始化，释放部分创建的 HWND/controller，
  迟到回调不能恢复旧预览；每阶段仍保留 15 秒超时。
- 实际验证：Windows x64 UI 库 133 passed / 2 ignored，设置模型 5 passed；真实
  WebView2 测试单独通过，新增异步启动不消费外层消息、连续取消及 HWND 清理覆盖。
  设置与候选 UI Release 构建、格式检查通过。
- 桌面脚本改为等待异步预览出现，而非假定选择页面后 800ms 内已加载。本机最终
  `test-settings.ps1 -WebPreview` 通过 Web→Legacy→Web、裁剪及初始/损坏重绘像素检查。
  产物记录在 `target/settings-smoke-d4d8ce27aafa4f13ac29058ca40f54e1/`。
- 限制与下一步：本轮较早一次桌面运行仍遇到页面导航 15 秒超时，界面可报告失败；
  后续重跑通过不代表已消除 WebView2 偶发冷启动失败。草稿设置变化仍会重建页面，
  需继续验证慢启动、滚动/收起、主题底板及跨 DPI。

### Web 示例翻页位置调整（2026-12-29）

- 示例页码和上一页/下一页按钮移到面板右上角，与预编辑/AUX 区域并排，
  候选列表位于其下；移除底部独立翻页行，保留原动作及页边界逻辑。
- 翻页区继承预编辑字号，并采用相同上下留白，使单行文字中线对齐；多行预编辑
  时翻页区保持在首行右侧。示例与本地运行副本已同步，桌面视觉对齐尚待确认。
- 本批为 HTML/CSS 调整；真实桌面超长预编辑、窄工作区及分数 DPI 布局待验收。

### Web 候选窗首版（2026-12-29）

- 新增 `web:*` 插件发现、独立 ABI 1、严格 settings 校验和后端切换；HTML/CSS/JS
  示例与构建/打包复制入口位于 `examples/web-backends/example.web/`。
- WebView2 Composition + DirectComposition 提供透明原生底板，浏览器默认背景
  alpha=0；CSS 自绘圆角、阴影和不规则视觉形状，文字不受整窗透明度影响。
- 完整逻辑 model、settings、dark、environment 发送给页面；revision 用字符串，
  原生端校验旧 revision、候选索引、翻页边界和尺寸。浏览器回调仅入队，动作走既有 IPC。
- STA 有界初始化、工作区定位/DPI 通知、非激活窗口、关闭/重载及浏览器失败回退已接入。
  修复 WebView2 虚拟目录不接受 Windows `\\?\` 规范化路径前缀的问题。
- 实际验证：Windows `cargo.exe` UI 库测试 132 passed、2 ignored；单独运行真实
  WebView2 隐藏窗口测试 1 passed，覆盖页面/JS 加载、alpha=0 背景参数、DOM 透明样式、
  model 更新、CSS 尺寸回报、JS 点选、文本按字面显示、前台窗口不变及 HWND 销毁。
  设置模型 5 passed、xtask 11 passed/1 ignored；候选 UI 与设置程序 x64 Release
  构建、依赖边界、格式和许可证检查通过。这不是桌面像素合成或真实鼠标点选验收。
  命令与初始化问题记录见[构建验证](build-validation.md#web-候选窗首版2026-12-29windows-x64)。
- 限制：原生命中仍为矩形，透明像素不自动鼠标穿透；不支持多窗口、
  触摸/笔、原生截图和自定义方向键映射。设置内嵌预览已在后续批次实现，见上文。
  下一步为真实输入、透明像素、鼠标点选不抢焦点、
  分数 DPI/跨屏、锁屏、冷启动及 x86/ARM64 验收。接口详见 [Web 后端](web-backends.md)。

### Web 启动与重启排查（2026-12-29）

- host 的重启 UI 改为先发 Shutdown、最多等待 1.5 秒，再由既有进程管理清理超时子进程；
  避免每次重启都直接终止持有 WebView2 controller 的 UI。需要成套更新 host/UI。
- 首次 model 等待条件从完整导航完成提前为 `DOMContentLoaded`，不等待图片等资源。
  仍保留每个初始化阶段的超时与导航失败处理；不声称消除了浏览器冷启动成本。
- `E_ACCESSDENIED` 呈现错误隐藏窗口并保留 Web 后端，后续刷新重试；
  浏览器进程失败及其他永久呈现错误仍走现有回退。新增 API/阶段耗时诊断日志，
  保存于 `%LOCALAPPDATA%/rime.toy/webview-startup.log`，不记录输入文本。
- 实测旧等待路径一次 4.9 秒（controller 1.4 秒、导航 3.2 秒），立即重建约 2.2 秒；
  隐藏窗口测试曾出现访问拒绝，尚不能将其归因于用户现场。测试改用独立用户数据目录
  及固定锚点，不与运行应用共享浏览器 profile 或依赖安全桌面上的鼠标查询。
- 最终 UI 库回归 132 passed、2 ignored，真实浏览器连续重建及临时拒绝访问恢复测试
  单独通过；host 生命周期测试 4 passed、1 ignored。完整 x64 Release 三应用构建、
  发布名复制及 Web 示例复制通过，根目录运行文件未覆盖。
  命令与耗时见构建验证记录；真实首帧、冷启动与跨进程重启仍需独立验收。

### Web 虚拟域名导航延迟（2026-12-29）

- 现场日志确认多次回退发生在 page navigation 等待超过 15 秒，controller 已创建；
  成功导航也常固定耗时约 2.03 秒。尚未证明立即输入是超时的触发条件。
- 虚拟目录域名从 `rime-toy.local` 改为 `rime-toy.localhost`，URI、来源校验和
  映射使用同一 host；避免 `.local` 的解析等待。不修改系统 DNS 或 hosts 文件。
  依据：[WebView2 #2381](https://github.com/MicrosoftEdge/WebView2Feedback/issues/2381)。
- 实际验证：Windows 真实浏览器隐藏窗口/消息桥/连续重建测试通过；独立新 profile
  首次初始化 3.55 秒，三次重建 0.64/0.30/0.28 秒，对应导航 509/146/145ms。
  中间尝试 `.invalid` 仍有 1～2 秒等待，最终采用 Chromium 本地解析的 `.localhost`。
  x64 Release 候选 UI 构建、格式检查通过。
- 限制与下一步：首次新 profile 导航仍约 2.51 秒，以上不等于操作系统冷启动或真实
  首帧验收。需用新 UI 复测完全退出后立即输入、菜单整程序重启及 UI 单独重启，
  确认现场 15 秒超时是否消失；当前保持原有超时及失败回退策略。

### Web 初始化继续排查（2026-12-29）

- 更新后的现场日志仍出现导航 14991ms 及 15 秒超时，不能将域名修改视为冷启动问题
  已解决。新增 NavigationStarting、ContentLoading、DOMContentLoaded 分段日志以定位停顿。
- STA 等待在回调结果到达后立即结束当前消息排空，不再额外等待 20ms 或继续处理
  无关繁忙消息队列；保留阶段超时及外层线程消息恢复。
- Web 控制请求成功保存/应用配置后，5 秒内内容完全相同的首个文件监视重载合并，
  避免菜单切换/应用设置再完整创建一次浏览器。内容不同、读取失败、超期及后续重载
  仍正常处理；此优化针对切换/设置，不消除首次进程启动成本。
- 实验未保留：初始化期间 controller 可见但 HWND 隐藏的 A/B 测试没有稳定提速；
  HTTP/HTTPS 本地域名对照受波动影响，未修改既有 HTTPS origin。
- 实际验证：候选应用 1 passed，UI 库 132 passed / 2 ignored；独立真实 WebView2
  测试通过，本次新 profile 初始化 1.43 秒、重建 0.70/0.67/0.21 秒。不同轮次首次
  初始化波动明显，不将此单次结果当作冷启动提升比例。修正浏览器测试中示例
  ResizeObserver 与测试 resize 消息到达顺序不固定的断言。
- x64 Release 候选 UI 构建及格式检查通过，发布名产物位于
  `target/x86_64-pc-windows-msvc/release/rime.toy.ui.exe`，未覆盖根目录运行文件。
- 下一步：新版本真实完整退出启动、立即输入、菜单切换的日志对照，特别确认
  ContentLoading 前后的 15 秒停顿和重复重建消失情况；隐藏窗口测试不是桌面验收。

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
| Release profile | 已撤销依赖 `opt-level="z"`、full LTO 和符号剥离，恢复 Cargo 默认配置以缩短开发迭代；此前体积优化数据仅为历史实验，新 profile 未专门重编译测量 |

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
