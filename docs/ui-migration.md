# WeaselUI → Legacy UI 迁移进度

更新日期：2026-12-26。本文是新 session 的接续入口，完成每批迁移后同步维护。

## WASM 动态后端

已接入 EXE 旁 `backend/` 清单发现、托盘刷新/切换、统一 Wasmi 适配器及横排/竖排
Rust 示例；原生 UI 提供文字测量、场景校验、DPI 和绘制。加载失败保留当前后端，
运行失败隐藏插件面板；配置、ABI 和构建方式见 [WASM 后端](wasm-backends.md)。
CI 已配置三架构构建打包及 x86/x64 模块测试，尚未在远端运行。

验证：x64 完整回归 194 项通过、7 项预期忽略，3 项 librime 集成测试通过；
真实 WASM 在 x86/x64 的显示、点选、翻页、设置重载及坏模块失败保留通过；
六个 backend 在 x86/x64 的独立 UI 进程测试通过，两向跨位数协议回归通过；
x86/x64 Release 构建、EXE/DLL 架构、插件内容及许可校验通过。
x64 开发 ZIP 已重新生成，完整性、SHA256 和包内 EXE/DLL/插件与当前产物一致性通过。
竖排宽度按内容动态收缩，`max_width` 仅作上限；x64 真实模块测试覆盖短内容、长注释限宽和内容缩短后恢复。
布局与指针使用独立必需入口，场景和动作分离；无变化指针响应不重绘。
示例缓存布局，高亮、按压不重新测量；宿主缓存函数句柄、消息缓冲和有界文字测量结果。
按压离开、移出及 revision 变化会取消，末页滚轮不产生越界翻页。
x86/x64 真实模块回归已覆盖无变化移动不重绘、按压视觉变化、取消与翻页边界。
Release 隐藏窗口基准中，140 次同位置移动由 140 次重绘降为 0 次，
单次处理约 13–18 μs；不含引擎、IPC 或远程传输，普通布局未测得稳定的整体提速。
后端列表类型位于通用控制协议，host 的列表与当前后端均由 UI 响应建立；
具体 UI 模块及 Wasmi/SDK/XAML 绑定生成依赖由 `ui-runtime` feature 隔离。
系统门槛由共享 renderer 声明并在创建前检查，WASM 不再借用 `win10` 后端声明。
host-only 回归 101 项通过、4 项预期忽略；三架构依赖边界检查通过，
CI 持续校验 host 不引入 UI runtime/codegen、UI 不引入 librime。
ARM64 `cargo check --all-targets` 通过；本机未安装 ARM64 MSVC 构建链，
不将此检查记为 ARM64 链接或运行验收。
限制：单候选面板、无图片资源和内部滚动；下一步验收真实应用输入、焦点及混合 DPI。

2026-12-26 eleven 亚克力背景及兼容回退：参考 weasel-rs eleven 的
HostBackdrop AcrylicBrush，补齐候选窗和中英文模式提示的系统材质背景。
backend 仅输出 RenderScene.background_material 的平台无关染色参数，
background 为不透明回退色；renderer 以 acrylic_background capability 明确声明支持，
不支持的 renderer 拒绝材质，其他 backend 不生成该请求。引擎和 IPC model 不增加样式。
浅色默认 tint opacity 0 / luminosity 0.9，深色 0.75 / 0.92；
显式 RGBA 背景的 alpha 转为 tint opacity，RGB 用作染色及不透明回退色。
XAML renderer 在 eleven 场景呈现时才激活画刷，缓存相同参数的画刷并在窗口/source
之前释放；候选/hover 更新不重复创建材质。系统透明效果/性能策略的回退由 AcrylicBrush
处理，创建、接口查询、配置或挂载失败均记录诊断并切换 SolidColorBrush；
失败结果缓存到背景参数改变，避免反复触发失败。纯色回退设置自身失败仍上报。
不引入离屏绘制、逐像素上传、外部 XAML/PRI 文件或 WinUI 运行库；
eleven 仍最低 1903，legacy/win10/abc 及 UI EXE 的 1507 兼容目标不提高，
不用 eleven 时不初始化 XAML/亚克力，manifest 的 maxversiontested 不表示最低系统版本。
新增材质能力/数值/不透明回退校验及明暗/自定义 RGBA 测试；
扩充真实隐藏 Island 测试，验证 Acrylic 参数、AlwaysUseFallback、强制 API 失败后的
实际纯色画刷、候选更新时复用、去除材质及事件根保留。
x64 完整回归 178 项通过、6 项预期忽略，3 项真实 librime 集成测试通过；
x64 host/UI Release 构建通过，产物在 `target/x86_64-pc-windows-msvc/release/`；
协议回归 18 项通过、2 项预期忽略，四个后端 standalone smoke 通过，含有候选时
win10→eleven 切换。对比亚克力改动前的本地 UI EXE 导入表，无新增 DLL，
只增加旧版 Windows 已支持的 oleaut32!SetErrorInfo，不增加高版本静态 API 依赖；
格式与 diff 空白检查通过。
尚未完成桌面磨砂像素、系统透明开关/节能策略切换、Windows 10 1903 实机或性能基准验收；
下一步进行上述桌面验收。根目录 EXE 和用户配置不覆盖。

2026-12-26 降低旧后端的 Windows 基线：legacy/win10/abc 的兼容目标从
Windows 10 1703 build 15063 降至 Windows 10 1507 build 10240（x86/x64）；
eleven 保持 1903 build 18362。当前标准 Rust Windows target 不承诺 Win7/8，
本批不更换工具链或 librime。ARM64 仍受其系统平台可用范围约束，不表示存在 1507 ARM64 支持。
不能只放宽版本表：此前 host/UI 静态导入 SetProcessDpiAwarenessContext，host 还
静态导入 GetDpiForWindow 和 IsWow64Process2，可使旧系统在版本检查之前加载失败。
host/UI 现在共用 DPI 初始化：动态解析 context API，优先 PMv2、再 PMv1，
API 缺失/不接受时调用 Windows 8.1 起提供的 SetProcessDpiAwareness；已被 manifest
固定 awareness 的 ACCESS_DENIED 视为无需修改，其他最终错误仍上报。
manifest 增加 true/pm 和 PerMonitorV2, PerMonitor 回退声明，保留 XAML 的 maxversiontested。
可选 caret probe 动态解析架构和窗口 DPI 查询，缺失时回退普通定位，不阻止 host 加载。
本地字体改用 Windows 10 初版的 IDWriteFactory3 / FontSetBuilder，Analyze 后逐 face
加入 collection，避免 IDWriteFactory5 / AddFontFile 将配置本地字体的最低版本提高到 1703；
保留非法字体报错、事务式重载和进程私有字体语义。
新增 DPI 回退决策和版本边界覆盖，扩充真实字体测试检查 Cambria TTC 多 face
（按实际 face index 验证，不能把 DirectWrite 生成的粗体/斜体模拟项数当作文件 face 数）。
x64 完整回归 176 项通过、6 项预期忽略，3 项真实 librime 集成测试通过；
首轮 x64 UI-only 回归 152 项通过、5 项预期忽略。
x64 host/UI Release 构建通过，产物在 `target/x86_64-pc-windows-msvc/release/`，
根目录 EXE 和用户配置未覆盖。最终发布 EXE 导入表确认
SetProcessDpiAwarenessContext / GetDpiForWindow / IsWow64Process2 均无静态导入，
PMv1 和 monitor DPI 的较旧接口仍可用；同时复核随包 rime.dll 的导入表，未发现上述新 API。
协议回归 18 项通过、2 项预期忽略，四个后端独立进程启动/重载/退出 smoke 通过，
包含带候选的 win10→eleven 切换。格式与 diff 空白检查通过。
下一步在 1507/1511/1607 实机或 VM 验证启动、有候选切换、本地字体、光标定位及混合 DPI；
当前验证环境无法代替旧系统验收，不宣称整体输入法已在这些版本通过验收。
API 依据：[PMv2](https://learn.microsoft.com/en-us/windows/win32/hidpi/dpi-awareness-context)、
[SetProcessDpiAwareness](https://learn.microsoft.com/en-us/windows/win32/api/shellscalingapi/nf-shellscalingapi-setprocessdpiawareness)、
[IDWriteFactory3](https://learn.microsoft.com/en-us/windows/win32/api/dwrite_3/nn-dwrite_3-idwritefactory3)、
[Rust Windows target](https://doc.rust-lang.org/rustc/platform-support/windows-msvc.html)。

2026-12-26 eleven 有候选时退出修复：用户反馈切换到 eleven 后候选窗不显示，
其他 backend 正常。已用非空候选复现 `eleven/windows.rs` 的
`RefCell already mutably borrowed` panic：低开销边框批次让场景构造通过 services
读取 renderer 的外框半径，而 shell 的 eleven update/repaint 在构造场景前已取得
renderer 的 RefMut，触发重复借用并导致 UI 线程退出。现在与其他 backend 一致，
先构造全部 surfaces，再取得 renderer 的独占借用执行 present/repaint。
原生切换测试增加候选、重绘、失败设置后继续呈现、切走切回及中英文模式提示；
修复前稳定失败，修复后通过。独立进程 fixture 改名为
`standalone_ui_snapshot_reload_switch_and_shutdown`，在 eleven 中发送真实候选并通过
控制面切到 win10、再切回 eleven，要求每次返回成功呈现反馈，再验证隐藏及退出；
旧空快照 smoke 不覆盖此回归。x64 UI-only 151 项通过、5 项预期忽略，协议回归
18 项通过、2 项预期忽略，四个后端 standalone smoke（含上述带候选切换）通过。
x64 host/UI Release 构建通过，发布产物位于 `target/x86_64-pc-windows-msvc/release/`；
格式与 diff 空白检查通过，未覆盖根目录 EXE 和用户配置。本批验证未做桌面像素、
真实应用输入和多屏 DPI 验收；下一步实际试用切换、点选及模式提示。

2026-12-26 eleven 低开销边框回退：用户反馈 Windows 10 的 region 圆角锯齿明显，
并要求控制性能开销。移除圆角 window region 及随尺寸/DPI 重建 region 的路径；
DWM 原生圆角可用时继续使用 8 DIP 圆角，否则外框、XAML 背景、候选窗和模式提示窗
描边统一为直角，内部候选高亮/强调条圆角保持原样。外框半径由 renderer 的环境服务
提供给 backend，避免背景与描边形状不一致。保留 XAML/DirectComposition 直接呈现，
不引入离屏栅格化、逐像素窗口上传或额外绘制窗口；未做性能基准，不宣称已测得耗时改善。
更新现有测试验证直角 fallback 的背景、描边及原生 HWND 无 region。
x64 UI-only 回归 151 项通过、5 项预期忽略，包含隐藏 XAML 原生测试；
x64 host/UI Release 构建通过，产物位于 `target/x86_64-pc-windows-msvc/release/`。
格式与 diff 空白检查通过；本批未做桌面外观和实际性能验收。
下一步桌面核对 Windows 10 直角外框和 Windows 11 原生圆角。根目录 EXE、用户配置未覆盖。

2026-12-26 eleven 外层圆角修正：用户反馈内部背景有圆角、外部窗口仍是矩形。
原实现只设置 XAML Border.CornerRadius，没有设置宿主 HWND 形状。现在创建宿主时
请求 Windows 11 的 DWM `DWMWCP_ROUND`；系统不支持或拒绝时，使用与 XAML 同为
8 DIP 半径的圆角 window region，同时裁切宿主及 XAML 子窗口。回退 region 按
窗口尺寸和 DPI 更新并缓存，成功设置后所有权交给 Windows，失败时释放 GDI 资源。
扩充隐藏原生测试，读取 DWM 属性，并在 Windows 11 上强制覆盖 Windows 10 回退，
检查 100%/150%/200% DPI、尺寸变化时 HWND region 的角部排除和中心保留。
本批隐藏原生测试通过，已验证 DWM 属性及上述实际 HWND region；
格式与 diff 空白检查通过，x64 host/UI Release 构建通过，产物位于
`target/x86_64-pc-windows-msvc/release/`；传输测试 18 项通过、2 项预期忽略，
legacy/win10/abc/eleven 四个独立 UI 快照、重载和退出 smoke 均通过。
尚未桌面验收抗锯齿和真实跨屏切换。
下一步在 Windows 10/11 桌面核对外层轮廓与内部背景一致。根目录 EXE、用户配置未覆盖。

2026-12-26 Windows 11 风格后端：新增 `eleven`，参考相邻 weasel-rs
`themes/eleven`，接入现有 backend→RenderScene→shell renderer 架构。
`XamlIslandRenderer` 使用 WinRT `DesktopWindowXamlSource` 和 XAML 视觉树，
由系统维护 DirectComposition 合成树。支持横向换行候选、序号、注释、强调色短条、
点选、翻页、滚轮和中英文模式提示；`[backends.eleven]` 提供字体、字号、宽度、
明暗及颜色配置，接入 schema、control patch、托盘选择和热重载。
UI 入口保留 MTA 引导，消息循环在专用 STA 线程执行，线程级 XAML manager 保留到退出；
场景替换保留事件根和
指针捕获。文本使用 XAML Measure；生成绑定位于 OUT_DIR，依赖统一为 windows 0.101。
原生测试发现测试 EXE 缺少 maxversiontested 导致 XAML 初始化失败，补齐兼容 manifest
后，真实隐藏 Island 创建、混合中文/特殊字符测量、场景替换、隐藏、销毁重建测试通过。
此前 eleven 布局/交互/配置/scene 定向测试 6 项通过。x64 最终完整回归
175 项单元测试通过、6 项忽略，3 项真实 librime 集成测试通过，包含 STA 下
legacy/win10/abc/eleven 原生切换与失败保留、配置 patch 持久化及非法值保留。
鼠标输入过滤右键，Island 子窗口设置 NOACTIVATE，STATIC 宿主显式返回 HTCLIENT
防止鼠标穿透，隐藏原生测试验证命中返回值。x64 host/UI Release 构建通过，
产物位于 `target/x86_64-pc-windows-msvc/release/`。独立进程 smoke 曾发现入口主线程
`CoInitializeEx(STA)` 阻塞，缓冲诊断确认阻塞发生在 IPC/renderer 创建前；改为 MTA
引导后启动专用 UI STA，移除临时诊断代码后 legacy/win10/abc/eleven 四个独立 UI
快照、重载、优雅退出 smoke 连续两轮通过。传输回归 18 项通过、2 项预期忽略。
第三方许可校验、格式与 diff 空白检查通过。

所有后端声明最低系统要求：legacy/win10/abc 为 Windows 10 1703 build 15063，
eleven 为 Windows 10 1903 build 18362；通过 RtlGetVersion 查询，在创建、重载及
控制面切换前校验。失败保留旧 backend，并通过响应交由 host 托盘气泡提示，
菜单状态按 UI 响应更新；系统抑制气泡时查看日志。`list_backends` 返回 requirements。
不支持的 active backend 字段或非法值拒绝加载。

限制：尚未实现 AcrylicBrush、表情入口、独立预编辑或非中英文 AUX；背景为半透明
纯色。超高候选列表按工作区高度裁切，无内部滚动；极窄工作区仍受面板最小控件宽度
约束。尚未做真实输入法桌面像素、点击、焦点、多屏 DPI、Windows 10 1903 实机或
x86/ARM64 验收。根目录 EXE 和用户配置未覆盖。下一步做真实桌面输入、点击、焦点及多屏 DPI 验收。

2026-12-26 ABC 高亮改为字体换色：当前高亮候选不再绘制浅紫背景，保留经典灰色窗口底，
仅将高亮候选正文改为蓝色（默认 `#0000ff`）；按压态仍优先绘制灰色按钮底。新增
`[backends.abc] highlight_color` 配置，复用 legacy `ColorValue` 颜色写法（整数或带
`#` / `0x` / `0X` 前缀的 3/4/6/8 位十六进制，按 RGBA 通道顺序解释，8 位含 alpha），
接入设置 schema、控制面读取/patch 校验、示例配置和热重载，非法颜色拒绝并保留旧配置。
新增/更新测试覆盖默认颜色、多种合法/非法写法、配置 roundtrip/patch、schema 字段、
场景中高亮正文换色与热重载自定义颜色。x64 `scripts/test.ps1 -Target
x86_64-pc-windows-msvc` 通过：**166 项通过、6 项忽略**，3 项真实 librime 集成测试通过；
格式与 diff 空白检查通过；x64 host/UI Release 构建通过，产物位于
`target/x86_64-pc-windows-msvc/release/`，未覆盖根目录 EXE 或用户配置。
用户此前已确认蓝色字体高亮效果良好；本次新增配置项及热重载尚未做桌面验收，
下一步在桌面用 `highlight_color` 切换颜色并验证非法值保留旧样式。

2026-12-26 ABC 行高修正：原先候选行高仅按字号 em 高度计算，小于部分字体的
DirectWrite 实际行高，按行矩形裁剪时可能截断 j/y 等下伸部。现在候选和已显示的
comment 分别测量，统一取最大实测行高向上取整并加 2 DIP 余量；底部标签同步按
实测高度扩展，预编辑框保证实测文字高度及上下内边距。最小尺寸继续保留。
x64 ABC 定向测试 **9 项通过**，包含隐藏原生窗口中混合中文和 j/g/y 的候选及注释，
校验文字框容纳实测行高与余量、右对齐、间距、关闭注释和字号重载。
格式、diff 空白检查与 x64 host/UI Release 构建通过，产物位于
`target/x86_64-pc-windows-msvc/release/`；未覆盖根目录 EXE 和用户配置。
用户实际试用反馈显示效果正常，确认本次行高修正可用；未做系统性桌面像素与多屏
DPI 验收，下一步继续验证各字体下伸部、行间距及底部标签外观。

2026-12-26 仿智能 ABC 后端：新增独立 `abc` backend（`src/ui/backends/abc/`），
按相邻 weasel-rs `themes/abc` 的经典样式重新实现三个独立 HWND：预编辑输入框、
候选窗（底部“数字”标签、两组翻页箭头）和正方形中英文模式提示窗。窗口按实际文字
测量自动计算宽高：候选窗宽取最长候选、高按当前候选数，输入框随编码文本和字号
伸缩，行高/输入高度/模式提示随字号缩放；保留最小尺寸（候选宽≥104 DIP、输入框
宽≥40/高≥26 DIP、行高≥16 DIP、模式提示≥40 DIP），宽度仍受工作区约束，超长单项
裁切。配置 `[backends.abc]` 支持 `font_face`（默认 SimSun）、`font_point`
（6..=72 pt，默认 12）和 `antialiasing`（默认 true）；底部标签使用 0.75 倍字号；
经典三层凸起边框、硬边按钮，候选按压灰色状态并在释放同一控件时提交/翻页，支持
滚轮逐项导航。配置已接入托盘 UI backend 菜单、UI control plane 列表/设置
schema/patch 校验和热重载，字体、字号或抗锯齿变化同步重配渲染器与 backend，
未知字段或非法值拒绝且保留旧 backend。
本批修正单字候选底部拥挤：最小宽度同时容纳两组箭头、实测“数字”标签和两侧
间距，随字号增大；候选与 comment 分别测量，comment 在距窗口右边 4 DIP 处
右对齐、使用灰色，与候选文字保留至少 8 DIP 间距。新增 `show_comment`（默认 true），
支持 TOML 和设置 schema/control patch 热重载；关闭时不绘制、不计入窗口宽度。
x64 ABC 定向测试 **9 项通过**，覆盖 6/12/24/72 pt 下的底部无重叠，以及隐藏原生
窗口的中英文 comment 绘制、宽度测量与点击。本次右对齐与显示开关定向测试
**11 项通过**（ABC、配置 roundtrip/非法值、设置 schema），含注释右边距、
候选间距和热重载关闭后窗口缩回最小宽度。x64 host/UI Release 构建和格式、
diff 空白检查通过；产物在 `target/x86_64-pc-windows-msvc/release/`，未覆盖根目录
EXE 或用户配置。下一步桌面验收单字、长注释与 DPI 外观。
为支持多窗口，`UiRenderer` 增加 `SurfaceId`（Main/Preedit/Candidates/ModeIndicator）、
多 surface present/repaint/hide 和 `RenderScene` 文本对齐/静态 caret 支持；
`RenderPresentation` 增加可选 `explicit_origin`，由 backend 计算工作区物理像素原点，
`HwndDirect2DRenderer` 按 surface 持有独立 HWND、D2D target、DPI 与窗口矩形并统一
处理设备丢失重试。legacy/win10 仍只使用 Main surface，原有窗口路径和测试保持通过。
模式提示复用宿主 `AuxiliaryKind::AsciiMode` AUX 及其超时显示“中/英”，不新增 IPC
字段；非 `AsciiMode` 的 AUX 在 abc 中不绘制窗口（部署气泡仍由托盘提供）。
x64 `scripts/test.ps1 -Target x86_64-pc-windows-msvc` 通过：**162 项通过、6 项忽略**，
3 项真实 librime 集成测试通过，包含 abc 配置/切换/未知字段拒绝、多窗口隐藏原生
呈现、候选/翻页按压释放、模式提示和静态 caret/对齐。
`scripts/test-ui-protocol.ps1 -Targets x86_64-pc-windows-msvc` 通过（x64 release UI
构建、传输测试 18 项通过/2 项忽略、legacy/win10/abc 三个独立隐藏 UI 快照/重载/退出
smoke 通过）；`scripts/build.ps1 -Release -Target x86_64-pc-windows-msvc` host/UI 构建
通过，产物位于 `target/x86_64-pc-windows-msvc/release/`。`scripts/check-licenses.ps1` 通过；已刷新许可清单，补齐既有
Cargo.lock 中 `prost-types` 的声明并更新本次 notices 哈希。未做桌面像素、真实输入法
交互、多屏 DPI 或跨窗口桌面验收，也未改变根目录运行 EXE 和用户配置。

2026-12-25 backend/renderer 解耦收口：UI shell 现在为活动 backend 单独持有
`UiRenderer`，并在 backend 只返回 `RenderScene` + `RenderPresentation` 后统一执行
能力校验、窗口呈现和隐藏。legacy 通过 `WindowsLegacyServices` 仅获得精确
DirectWrite 测量、锚点/可见性和窗口资源辅助；`LegacyBackend` 与 services 不再持有
Frame、DrawCommand 或旧绘制入口，能力不满足时由 renderer 边界直接报错。win10
同样通过 `Win10Services` 只获取测量与监视器环境，生产/测试 backend 均不持有
renderer，也不再保留测试专用自呈现分支；两个 backend 共享 shell renderer 与
`UiRenderer` 契约。具体 renderer 已上提到 `src/ui/renderers/`，按渲染技术命名
为 `DirectCompositionRenderer` / `HwndDirect2DRenderer`，共享 Windows 文本与定位原语，
不再带有 `Win10` 或 `Host` 风格命名。未改 IPC。x64 `scripts/test.ps1 -Target
x86_64-pc-windows-msvc` 通过（153 项通过、6 项忽略，含 3 项真实 librime
集成测试）；x64 host/UI Release 构建和
`scripts/test-ui-protocol.ps1 -Targets x86_64-pc-windows-msvc`（含 legacy/win10
standalone smoke）通过；本批仍未做真实桌面像素、设备丢失和跨 DPI 验收。

2026-12-25 IPC 基建接续：host↔UI 默认连接迁移为 [Protobuf v1](ipc-ui-v1.md)，
采用独立生产 `proto/ui.proto` 和生成器；版本/角色/能力握手、OS PID 与 owner DACL、
每次连接 epoch 校验、自动最新快照、配置重载/展示反馈及现有候选动作均已接入。
同一 worker 挂起独立 overlapped read/write，以完成/邮箱事件唤醒，取消时先回收完成再释放 buffer。
领域 Text 保持 UTF-8 偏移，wire 范围显式映射为 UTF-16 code units；文本仍 UTF-8，
未启用 UTF-16 表示或新增样式字段。与旧 JSON v6 不互通，host/UI 必须成套更新。
当前 UI 仍在断线后退出，由既有 host 策略重启新进程，不宣称 controller 内透明重连。
动作无执行 ACK、不自动重放；候选/位置 revision 拆分、TSF/context 会话仍待后续。
完整 x64、x86 host 回归各 220 项单元测试通过（5 项子进程 fixture 忽略），
各 3 项真实 librime 集成测试通过；覆盖大帧、双进程、重连、版本拒绝、旧 epoch、
错误 OS PID、慢消费者与退出取消。x64/x86 host/UI Release 构建成功，
产物位于 `target/<target>/release/`；ARM64 UI-only `cargo check` 通过，未运行 ARM64 程序。
依赖许可清单已更新，`scripts/check-licenses.ps1` 校验通过。
`scripts/test-ui-protocol.ps1` 已通过：x64、x86 传输测试各 17 项通过
（各含 2 项预期忽略的 fixture），x64↔x86 测试进程互通通过；legacy 和 win10
各自的隐藏 UI 进程快照、配置重载、优雅关闭 smoke test 均通过。
本批新增托盘 `UI backend` 子菜单，持久化 `rime.toy.ui.toml` 的 `backend` 字段并
通过 UI 配置重载切换，断线时回退到现有 UI 重启流程；配置保存、未知 backend
拒绝和菜单选中状态回归通过。
本批将 backend 控制从 Host 文件操作迁移到 UI control plane：Host 通过 named pipe
发送 backend 控制请求，UI 负责配置写入、校验和 backend 重建，并返回结果；同时
加入 legacy/win10 的设置 schema、值读取和 patch 应用接口；控制 payload 已从
JSON 字节串迁移为 `google.protobuf.Struct`，仅在 UI 端边界转换为 settings value。
设置窗口和真实预览
暂不绑定具体 UI 框架，待比较 GPUI/Slint/egui 等方案后实现。
新增平台无关的 `RenderScene` / `UiRenderer` 契约和 renderer capability 描述；
现有 legacy/win10 绘制仍保持兼容路径，尚未宣称已完成 backend 与 renderer 的生产拆分。
win10 已从现有布局结果生成 scene（候选文本、header、选中/hover 背景和命中区域），
并以原生绘制回归测试核对 scene 的尺寸和候选节点；Direct2D 仍是当前实际 renderer。
本批继续推进 backend/renderer 拆分：win10 的 Direct2D renderer 现在直接消费
`RenderScene`，并通过 `UiRenderer` 提供测量、能力和呈现接口；legacy 保留精确的
DirectComposition 绘制路径，同时把既有 `Frame/DrawCommand` 转成等价 scene，供
统一 renderer 契约、调试和后续迁移使用。legacy 尚未切换到 scene 绘制，避免破坏
竖排、字体 fallback、选区、阴影和图标等兼容语义。
`RenderScene::validate` 已成为 renderer 边界检查：校验尺寸、文本、几何、命中区和
能力声明，禁止不支持的 image/shadow 节点静默进入 renderer。当前批次完成了能力接口
和基础节点表达；legacy 的 Frame 适配现在也保留状态图标为 image 节点，尚未完成
legacy 的生产绘制切换。
win10 renderer 现在递归消费 `Clip` 节点并使用 Direct2D clip stack，裁剪中的文字、
描边和嵌套节点不再退化为仅绘制填充矩形；`RendererCapabilities.clipping` 也纳入
scene 边界校验。该改动仍未改变 legacy 的生产绘制路径。
本批 win10 renderer 已实际绘制 `Shadow`（以 3σ 范围的多层半透明圆角形状近似软阴影）
和 `Image`（WIC 解码文件路径、PBGRA 转换、D2D bitmap 绘制与缓存）；D2D target
重建时清空 bitmap cache。隐藏原生窗口回归测试使用仓库 ICO 与 shadow scene 通过真实
renderer 呈现。Win10 backend 当前尚未从自身布局生成图标/阴影节点；此验证覆盖 renderer
能力而非默认候选栏外观。legacy 全面生产切换和桌面像素验收仍未完成。
修复 win10 非高亮候选点击需多次点击才提交：librime 高亮响应会同时刷新
`commit_preview` 等临时字段，win10 之前按整个 context/status 差异清空交互状态，
导致按下后的高亮响应取消按压、释放不提交。现在仅在候选/页映射、应用、方案、
锚点或面板位置变化时取消按压，高亮响应保留按压；更新原生隐藏窗口回归测试，
覆盖按下→高亮并变化 `commit_preview`→释放提交，以及页变化取消按压。未做桌面验收。
根目录运行 EXE、用户 TOML、词库未覆盖；真实输入、两个 backend 的显示/点击/重载与 UI 重启仍待桌面验收。
本批继续 legacy scene 生产迁移：布局阶段直接构造 `RenderScene` 节点、文字语义、命中区
和尺寸，不再存在 Frame→scene 适配。生产 scene 路径既不构造 Frame 命令列表，也不保留
legacy DirectWrite 布局缓存；只有 scene 校验失败或 host 未接受 scene 时才重新布局、
构造兼容 Frame 并走旧绘制。`Frame` 现在只作兼容回退和旧测试输入。scene host 接口只收
`RenderScene` 与窗口呈现元数据，不再收 Frame；host 同时声明 renderer capabilities，
backend 用 host 声明的能力验证 scene，而不使用 Windows 硬编码。新增测试确认缺少
shadow 能力时 scene 不会送入 host 而会回退 Frame；Windows host 声明全部 legacy 能力。
Windows host 的 scene renderer 直接绘制
FillRect、StrokeRect、Shadow、Text、Image 和 Clip，使用 scene 颜色与图元，不再把
SceneNode 转回 DrawCommand；旧 DrawCommand 绘制仅保留在未迁移兼容回退路径。
scene 保留文字方向/折行、字体回退范围、字重/字形、行距与 caret；状态图标仍由 legacy
host 资源解析。Windows 离屏 D2D 原生回归逐字节比较 Frame 投影与 scene，在 96/144/192 DPI
覆盖六种布局（含 fullscreen）、竖排文字左右流向、hover/press、连续圆角、横/竖排单条
折行、阴影、字体回退混合文本和 caret，结果一致；schema 图标更新及恢复也通过对照。
全库 230 项通过、6 项忽略，3 项真实 librime 集成测试通过；格式和 diff 空白检查通过。
这验证同一 host/device 下的绘制等价，不是桌面验收或真实窗口 DPI 切换验收。
本批继续收口 renderer 边界：`WindowsCompositionHost` 现在实现共享 `UiRenderer`，
legacy 的 `present_scene` 通过该 trait 进入 surface 创建、窗口定位、scene 绘制和 present
生命周期；能力声明也复用同一实现，不再由 `DirectCompositionHost` 重复硬编码。旧
`Frame` 仍只从兼容 `present_frame` 入口使用。legacy 的精确 DirectWrite 测量仍保留在
`DirectCompositionHost` 扩展接口，以保存文字方向、行距、ink overhang、caret 和布局
缓存语义；共享 trait 的基础测量仅作为通用 renderer 契约。全库 233 项通过、6 项忽略，
3 项真实 librime 集成测试通过；原生 scene/Frame 像素对照和格式、diff 空白检查通过。
仍未做桌面验收。
本轮继续减除生产路径的兼容负担：scene-only layout 不保留 Frame fallback 所需的
legacy text layout cache；fallback 被选中后才重新执行一次兼容布局并构造 Frame。新增
边界测试确认 scene-only 输出无 legacy cache、兼容输出仍保留 cache。支持 scene 的正常
生产路径因此不携带旧 renderer 数据。
本轮又修复 legacy 设备资源重建顺序：重建新 DComp device 前显式解除并释放旧
HWND target，新增连续重建原生测试；同时按压绑定原始 preedit 组字身份，输入变化
会取消旧选择，`preview_all` 的高亮装饰变化不会误取消；滚轮改为先判断可见面板
范围和候选有效性，因此编码区、面板空白和候选间隙也能导航，面板外仍忽略。相关
定向测试通过；本轮全库 **234 项通过、6 项忽略**，3 项真实 librime 集成测试通过，
格式与 diff 检查通过。桌面设备丢失恢复和交互仍待验收。

独立后端接续：新增 `win10`，参考相邻 weasel-rs 的 `themes/ten`，使用独立
D2D/DirectWrite HWND 候选窗，配置与 legacy 隔离。支持横向候选换行、编码/AUX、
点选/翻页/滚轮和系统明暗；不追求 legacy 样式对齐。详见本页最新批次和
[配置指南](guide.md#windows-10-风格后端)。用户配置和运行 EXE 未覆盖。

2026-12-25 启动排查：根目录运行 UI 的实测错误为
`unsupported UI backend: win10 (available: legacy)`，属于运行产物未包含新后端。
当前 x64 Release UI 构建通过，发布产物位于
`target/x86_64-pc-windows-msvc/release/rime.toy.ui.exe`。
独立临时目录使用 win10 示例参数验证了 UI 进程存活、真实 pipe 连接和 Shutdown
正常退出；后端切换/失败保留测试通过（1 项）。根目录 EXE 和用户配置未覆盖；
下一步更新运行产物并验收真实输入、候选显示与点击，本次启动验证不代表桌面验收通过。

2026-12-25 win10 描边调整：对照 `themes/ten`，去除逐候选项的左侧分隔线，
保留窗口外框、编码区下方及翻页区前的分隔线；高亮与 hover 填充不变。
x64 UI Release 构建、格式和 diff 空白检查通过；候选外观仍需桌面验收。

发布许可接续：新增 `THIRD-PARTY-NOTICES.md` 和 `licenses/`，分别保留 Cargo 依赖、
librime 合入组件与共享数据的许可；打包前检查清单，并附实际工具链的标准库版权声明。
75 个锁定 crate 与 23 份上游文档已收集，清单拒绝测试及 x86/x64 ZIP 内容核对通过；
ARM64 待 CI。仅调整发布材料，不作为桌面功能验收。

CI 接续：已配置 Windows x86/x64/ARM64 矩阵，x86/x64 运行测试，ARM64 交叉编译测试；三个任务通过后，分支推送或手动构建更新 `latest` 滚动预发布，普通 `v*` tag 发布对应版本，PR 不发版。打包使用示例配置和指定架构依赖。许可证从 `master` 的 `LICENSE.txt` 原样复制，Cargo 声明同步为 GPLv3。CI 与打包说明见[使用指南](guide.md#ci-与发版)，远端三架构执行及 ARM64 运行仍待验证。

多架构构建接续：已修复 x86 托盘 `NOTIFYICONDATAW` packed 字段引用的 `E0793`；x86 host/UI Release、205 项库测试及 3 项集成测试通过，x64 的 9 项托盘回归测试通过。详见 [构建验证](build-validation.md)。这些结果不替代桌面交互验收。

汇编 caret 探针接续：恢复 x86/x64 汇编源码 → 构建期 bin → 嵌入主程序的方式，移除 Rust 辅助 EXE/DLL 流程。两套汇编生成结果均已与原始 bin 逐字节对照、通过长度和 SHA-256 校验；修改指令的负向检查会被拒绝。x86/x64 Release、每架构 206 项库测试及 3 项 librime 集成测试通过；发布 host 内含两套探针，UI-only 不生成探针文件。ARM64 暂用普通定位回退，UI-only/ARM64 构建跳过探针汇编。远端消息超时或未知退出状态保留单页至目标退出，不把远端线程结束误判为 UI hook 已返回。构建结果与下一步见 [构建验证](build-validation.md)；真实应用、跨位数与跨 DPI 待桌面验收。

## 1. 已确认的设计

- 工作项目：rime.toy 的 Rust 重构 worktree；原版 C++ worktree 仅作只读对照。
- 产品显示名称及运行标识统一为 `rime.toy`，包括窗口标题、托盘类名、单实例 mutex、pipe 前缀和 librime 应用标识。运行标识更名后 x64 库测试 206 项通过，5 项 fixture 忽略；候选导航、通知两项集成测试通过，方案样式测试修复临时目录重名后单独重跑通过。真实桌面仍待验收。
- Cargo 包名和 host binary target 统一为 `rime-toy`，crate 为 `rime_toy`，UI target 为 `rime-toy-ui`；构建脚本、资源链接参数、测试和复现源码同步使用新名。下文历史验证中的可执行文件引用按当前命名规范整理，测试数量仍属于当时批次。
- Cargo 更名验证：x64 全量测试通过（206 项库测试、3 项真实 librime 集成测试，5 项 fixture 忽略），Release host/UI 构建和发布复制成功；格式及 diff 空白检查通过。源码和文档检索无旧命名后缀残留。
- 仓库：当前目录为同一 Git 仓库的孤立 `rust` 分支 worktree，从独立根提交起步；不继承 C++ `master` 历史。构建脚本发布 `target/<target>/{debug,release}/rime.toy.exe` 与 `rime.toy.ui.exe`。librime 按 x86/x64/ARM64 准备，下载默认使用官方 Release，本地代理不进入 CI。历史批次中的输出路径仅表示当时产物。
- 后端标识 `legacy`，展示含义 **Legacy（WeaselUI 兼容）**。继承旧 WeaselUI 的布局、样式和配置语义，不代表弃用。
- DirectComposition / D2D / DirectWrite 是内部绘制实现，不用作后端名称。后端接口保持独立；若将来引入其他后端，不必复用 legacy 的显示列表。
- `rime.toy.toml` 管理 host/引擎；可执行文件旁的 `rime.toy.ui.toml` 管 UI 选择和后端配置，UI 自行读取，不通过引擎协议传样式。
- TOML 管配置。Rune（rune-rs）、WASM 等仅是潜在探索方向，是否采用、适用范围和实现方案均未确定，不作为已承诺的迁移任务。目前没有可用的脚本后端，选择 `rune` 会明确报错。
- 不再携带或部署 `shared/weasel.yaml`；host/UI 配置分别使用独立 TOML。librime 方案、词典和引擎 YAML 保留。
- 移除 `weasel.yaml` 后，x64 三项真实 librime 集成测试（候选导航、通知、方案样式）通过，测试夹具也不再提供该文件。候选导航临时目录增加时间戳，避免 PID 复用造成目录冲突；这些结果不替代桌面验收。
- 原 YAML 的 `style`、`style.layout`、`preset_color_schemes` 移到 `backends.legacy` 下，保留字段名。**不是读取 YAML，不处理 Rime patch 语法，不代表已支持所有旧字段。**

## 2. 本批已接入

| 特性 | 实现状态 | 验证边界 |
| --- | --- | --- |
| 后端目录和标识改为 legacy | `src/ui/backends/legacy/`，`LegacyBackend` | 编译/测试；不保留旧 Rust module API 别名 |
| 独立 UI TOML | `backend` + `backends.<name>`；实现 legacy / win10 / abc | 默认值、示例解析、未知字段、非法范围测试；win10 / abc 桌面待验收 |
| 仿智能 ABC 风格后端 | 独立预编辑框、自动宽高候选窗和模式提示窗三个 surface；可配字体/字号/抗锯齿、最小尺寸保留、经典边框/箭头、按压释放、滚轮、托盘/控制面接入 | 几何/命中/手势、动态尺寸/字号缩放、配置/切换/重载拒绝、隐藏原生 D2D 多窗口呈现与意图测试；桌面像素与多屏 DPI 待验收 |
| 字体角色与 label | 引擎 adapter 提供原始 label（select_labels → select_keys → 数字），UI 应用 `label_format`、独立字体和字重/字形/宽度修饰，序号和注释支持零字号隐藏 | UTF-16 序号、六种布局、adapter 回退和 DirectWrite format 测试 |
| 文字抗锯齿 | `antialias_mode` 支持 `default`、`cleartype`、`grayscale`、`aliased` | Windows 离屏位图绘制和像素回读；透明边缘和彩色字体待桌面验收 |
| 字体回退 | 逗号分隔、`family:first:last` 十六进制 Unicode 范围，末尾追加系统回退 | 原生 DWrite font fallback 和字体度量测试，不等于每种字体字形已桌面比对 |
| 字体别名和本地字体集 | Rust 扩展 `backends.legacy.font_aliases` / `font_files`；UI 私有 collection、所有文字角色、配置相对路径与热重载 | 原生 glyph run 回查实际字体路径、范围外/中文/emoji 系统回退、失败保留与移除恢复；桌面待验收 |
| 行高和基线 | `layout.linespacing`、`layout.baseline`；六种布局自动对齐，横写固定单行高度、共用首行基线，竖写固定单列宽度、共用中心线；按字形外伸保护行列间距和面板边缘 | 四组回退链、原生折行及双向竖写度量；未做桌面视觉验收 |
| 彩色字体 | DrawTextLayout 启用 color-font 选项 | 编译；emoji 彩色效果待桌面验收 |
| 普通竖排/横排 | 实际 DWrite 字体测量；横排超 max_width 后按候选换行 | 布局/hit rect 测试，尚非原版逐像素一致 |
| 竖排文字 | DirectWrite 从上至下排字，左右列序可选；`vertical_text_with_wrap` 按高度整条换列，同列统一宽度、列尾补齐 | 原生 DWrite 度量、布局、命中和方向测试；标点等视觉待验收 |
| 长候选缩写 | `candidate_abbreviate_length` 在度量前处理正文，保留末字，原始候选和索引不变 | UTF-16 边界和三种布局回归；单条超长内容仍可能裁切 |
| 单条文字折行 | 显式设置横向文字 `max_width` 或竖排文字 `max_height` 后，编码和 AUX 按字符折行，候选各段按整词折行 | 无窗口 DirectWrite 测量、重建布局及光标测试；无断词位置时仍可能裁切 |
| 三种 fullscreen | 在当前锚点所在显示器工作区内自动调整各角色字号，居中显示 | 字号增减、极小工作区和点击测试；未做桌面验收，不含任务栏覆盖 |
| 基础布局 | margins、spacing、candidate/hilite spacing、padding、min/max size、border、corners、align_type；普通竖排整行高亮/命中与注释列对齐 | 数值和几何回归；max=0 表示不配置上限，运行时仍受工作区限制 |
| 基础配色 | 自定义 scheme；`color_format`、完整透明色、候选背景/边框、序号/注释正常和高亮颜色，背景/边框，编码/辅助文本选区文字与背景、候选标记、翻页按钮、半高亮 | 颜色通道转换、配置解析、按钮状态和半高亮几何/绘制顺序；桌面待验收 |
| 候选标记与滚轮 | `mark_text` / `hilited_mark_color`，空文字短条、非空文字标记；`paging_on_scroll` 默认逐项移动，true 直接翻页 | 六布局几何、原生 DirectWrite 度量、负坐标与 DPI 命中、真实 DLL 导航；桌面效果待验收 |
| 翻页指示器 | `prevpage_color` / `nextpage_color`，`<` / `>` 按钮、首末页禁用颜色、各布局头部放置、裁切与点击命中；点击直接翻页 | 配置、六布局变换/避让/禁用态、负坐标与多 DPI 点击、原生 DirectWrite 度量和重建；桌面待验收 |
| 阴影 | 面板、普通/高亮候选、编码/AUX 选区；高斯模糊与偏移，两种圆角轮廓、透明外边缘 | 六布局回归和 100/150/200% DPI 离屏像素回读；桌面效果与性能待验收 |
| 编码/辅助文本选区与软光标 | 编码/辅助文本均按 before/highlighted/after 分段测量；高亮背景按 `hilite_padding_x/y` 外扩并使用 `hilited_corner_radius`，段间插入 `hilite_spacing` 避让；协议 UTF-8 偏移转分段局部 UTF-16，静态光标由原生 DirectWrite 定位 | 六种布局的分段、避让、辅助文本路径和原生光标几何测试；不含光标闪烁、inline preedit 或桌面视觉验收 |
| 选项与部署提示（AUX） | 宿主接入 librime 通知，用方案状态名或中英文回退文本填入 `context.auxiliary`，超时清空 | 临时方案与真实 DLL 验证 Shift、全半角、标点、重新部署后的通知；桌面显示和计时待验收 |
| 方案图标和中英文提示 | 托盘与 AUX 使用方案图标，支持中英文切换图文、仅图标或仅文字，以及 `ascii_tip_follow_cursor` | 临时方案切换、重部署、原生图标解码和显示列表测试；桌面图标、DPI 和位置待验收 |
| 点选命中 | 使用实际放置后的窗口 origin 和 DPI；hit rect 被裁切到 panel 范围 | 增加负屏幕坐标、移动后位置和 150% scale 回归测试 |
| sticky 上翻保持 | 非全屏候选上翻后不因高度缩短跳回下方，与竖排自动反序共用放置方向 | 缩短/翻页形态、重置边界、三种非全屏布局、负坐标及多 DPI 几何/命中测试；桌面待验收 |
| 负 margin 隐藏候选 | 任一 `margin_x/y < 0` 隐藏普通组字窗，纯 AUX/状态提示与 `.default` 方案菜单例外，显示布局取绝对值 | 六布局显示/隐藏/命中清理、配置继承/重载、真实 DLL 隐藏时组字和键盘提交；桌面待验收 |
| 配置部署 | build.ps1 仅在缺失时部署示例；托盘异步重新部署；UI/宿主配置分别热重载 | UI 错误保留样式；宿主支持动态项及监听列表替换，启动参数改变拒绝整次重载并提示重启；桌面待验收 |
| schema 样式覆盖 | UI TOML `backends.legacy.schema_styles.<schema_id>`，按方案 ID 精确匹配，原始字段合并后解析默认/继承 | 切换回全局、无残留、暗色/点击/revision/热重载测试，真实 DLL 空闲方案切换；桌面待验收 |
| 按应用引擎选项与 UI 样式 | 宿主 `app_options.<exe>` 设置/恢复布尔 Rime 选项；UI `app_styles.<exe>` 在 schema 后叠加样式；model 只传通用 EXE 身份 | 保存/恢复/失败重试、组合继承/校验、跨进程身份传输、真实 DLL 应用切换/方案/部署；桌面待验收 |
| 输入目标隔离补强 | HWND/线程/进程外增加 WinEvent 代数，引擎调用前保存提交目标、返回后复核，清旧 caret | 同 HWND 不同代数拒绝提交、无效目标拒绝、缓存清理；真实桌面仍待验收，非完整控件 session token |
| 部署托盘气泡 | 开始/成功/失败使用宿主语言和无声单次请求，失败不弹阻塞对话框 | 气泡数据/UTF-16 边界/独立失败状态测试；系统可抑制通知，桌面待验收 |
| 完整托盘菜单与左键 | 启停、方案/选项/互斥组、九种定位、目录、语言、调试、同步、整程序重启；左键切 ASCII | 原生菜单/资源、启停、配置保存、真实 DLL 选项持久化/同步、重启等待、负坐标多 DPI 命中；桌面待验收 |
| 编码预览与旧字段别名 | composition/preview/preview_all；text_orientation 的 horizontal/vertical；显式 layout.type 优先 | UTF-8 偏移、模式及优先级校验、真实 DLL 预览材料和 UI 呈现；桌面待验收 |
| 按下高亮、释放提交 | LeftPress/LeftRelease/Cancel；短条按压缩小及一秒恢复；换页/样式/目标取消，保留脚本 LeftClick | UI 状态与真实 DLL 完整按压往返；截图/长按桌面组合待验收 |
| 自动部署与 Weasel 互斥 | 其他 watch_files 去抖后部署；启用持有同名部署 gate、停用释放，停用维护临时持有 | 去抖/延后/移除测试、既有跨进程命名对象生命周期回归；真实部署器协作待桌面验收 |
| 可选 caret 探针与 IMM 协作 | use_caret_hook=true 使用汇编源码生成并嵌入的 x86/x64 原版探针；延后有界关闭竞争 IMM，切换/停用/维护/正常退出恢复 | 两套生成字节与原版一致；具体应用 caret、跨位数、跨 DPI 和 TSF-only IME 尚待桌面验收；ARM64 普通回退 |

### 主程序图标与托盘部署

- `build.rs` 用 Windows SDK `rc.exe`（或 PATH 中的 `llvm-rc.exe`）编译 `resource/rime.toy.rc`，把旧版 `rime.toy.ico` 以资源 ID `101` 链接进 `rime-toy.exe`；隐藏托盘窗口类同时用该资源设置 `hIcon` / `hIconSm`，保持旧版 `TrayIcon::CreateHwnd()` 语义。构建脚本不写入运行目录配置，也不覆盖根目录 EXE。
- 托盘优先使用当前方案中文和英文图标，内置 `rime.toy.ico`、`en.ico` 兜底；部署开始时显示 `reload.ico`，完成后按新 session 的 `ascii_mode` 恢复中文/ASCII 图标。图标句柄由托盘对象持有并释放。
- 右键菜单已扩充为启停、方案、选项、位置、目录、语言、调试、同步、重新部署、重启 UI、重启整个程序和退出；左键切换 ASCII。菜单快照在主循环读取，模态菜单期间不借用 runtime、按键绕过引擎，关闭后统一执行命令。“重新部署”在主循环调用 librime full maintenance，后台维护期间放行输入；定时轮询完成后在宿主线程 finalize/initialize 并重建 session。`soft_cursor` 重建后重新设置，同步使用真正的 sync_user_data 并复用这段生命周期。
- 部署进行中重复点击会忽略；启动维护失败时保留旧 session 和 model；重建 session 失败会恢复托盘状态并请求失败气泡，但引擎可能保持不可用，需要重启整个主程序。部署期间按键放行、候选操作忽略，定时轮询维护状态。开始和结果同时支持 AUX 及独立无声托盘气泡；系统可抑制气泡，Explorer 恢复不补播旧消息，桌面待验收。
- 新 session 不会沿用旧 session 的 `ascii_mode`，与旧版 `Finalize()`/`Initialize()` 后重新读取状态的语义一致；不要把它描述为已保留中英文模式。

### 配置入口与优先级

完整可运行示例：[`../rime.toy.ui.toml.example`](../rime.toy.ui.toml.example)。

提示时长由宿主管理，在 [`rime.toy.toml`](../rime.toy.toml.example) 顶层、`[rime]` 之前设置 `show_notifications_time = 1200`（毫秒）。缺省 1200；0 关闭 AUX 限时提示，不关闭部署气泡。支持热重载。`language` 控制回退文案，AUX 优先使用方案定义的状态名。

中英文提示样式由 `rime.toy.ui.toml` 的 `[backends.legacy.style]` 管理。新增扩展 `ascii_tip_mode = "icon_text"`（默认图文）、`"icon"`（纯图标）或 `"text"`（纯文字）。旧字段 `ascii_tip_follow_cursor = true` 只对纯图标模式生效，在刷新时取鼠标位置。图标来源见[使用指南：方案图标](guide.md#方案图标)。

```toml
backend = "legacy"

[backends.legacy.style]
font_face = "Microsoft YaHei, Segoe UI Emoji:1f300:1faff"
font_point = 14
label_font_point = 12
comment_font_point = 12
label_format = "%s."

[backends.legacy.style.layout]
type = "horizontal"
candidate_spacing = 5
max_width = 800
```

- `layout.type` 可选 `vertical` / `horizontal` / `vertical_text` 和对应的 `+fullscreen`；显式 type 优先于 `horizontal`、`vertical_text`、`fullscreen` 三个兼容布尔值。
- point 为排印点（DIP = point × 96/72），再按显示器 DPI 缩放。主体字号 1..=256；序号和注释未指定时继承主体，设为 0 时隐藏对应内容，空字体名继承正文字体链。
- 字体范围省略 first/last 时分别为 0 和 10ffff；`family:first` 表示 first 到 10ffff。支持 `:bold`、`:italic`、`:condensed` 等修饰，每个角色整条链共享，同类最后一项优先。见[使用指南](guide.md#字体修饰抗锯齿和序号)。
- spacing/padding/border/corner 为 0..=256，margin 为 -256..=256；min/max size 为 0..=8192，非零 max 不能小于 min。按旧版 `_UpdateUIStyle`，`spacing`、`candidate_spacing`、`hilite_spacing` 会按布局方向和 `hilite_padding_x/y` 抬高，`margin_x/y` 保留符号、绝对值至少抬升到对应 padding。任一 margin 为负时隐藏普通组字窗，保留纯提示与 `.default` 方案菜单；例外显示时布局使用绝对值。键盘组字不受 UI 隐藏影响。
- `style.vertical_text_with_wrap` 默认 false。竖排文字开启时，`candidate_spacing` 至少为两个方向 padding 较大值的两倍；`layout.max_height` 限制整列高度，0 使用当前工作区。全屏忽略指定高度，按工作区换列。`style.candidate_abbreviate_length` 默认 0，适用于所有布局。见[使用指南配置示例](guide.md#竖排文字换列与长候选缩写)。
- 单条文字内部折行与候选之间的换行、换列分开处理。非全屏 `vertical` / `horizontal` 用 `layout.max_width`，`vertical_text` 用 `layout.max_height`；0 关闭单条内部折行。全屏关闭内部折行并自动选字号。详见[使用指南](guide.md#单条文字折行和全屏字号)。
- `layout.border_width` 优先于兼容简写 `border`；`round_corner` 同时作为 `corner_radius` / `hilited_corner_radius` 的后备值，显式字段优先。`hilite_padding` 同时设置 x/y 的后备值，显式 x/y 优先，不再被简写覆盖。
- `layout.linespacing` / `layout.baseline` 是各角色字号的整数百分比，按旧版取绝对值，Rust 限制为 0..=1000。两项都非零时显式设置单行和多行间距，竖写基线取半列宽。其余情况按文字方向自动固定单行高度或单列宽度，单段多行/多列保留自然间距。详见[使用指南](guide.md#行高和基线)。
- `align_type` 支持 `top` / `center` / `bottom`（默认 center）；显式行距下按 `align_type` 对齐各角色。自动模式优先使用共同基线或列中心线。普通竖排注释共用一列，高亮和命中扩展到整行内宽。
- `label_format` 只在 UI 中解析，最多一个 `%s`、`%ls` 或 `%ws`，支持 `%%`、宽度、精度和左对齐；空字符串隐藏序号。引擎 adapter 从 librime 获取选择标签/按键；两者均缺失时，按旧版产生页面局部数字 `1..9,0`。不要把格式化后的序号放入 IPC model。
- 编码/辅助文本选区配色为 `hilited_text_color` / `hilited_back_color`，选中自定义 scheme 后省略时分别继承 `text_color` / `back_color`，与候选高亮配色独立。高亮背景使用 hilite padding 和高亮圆角；光标使用普通文字颜色，是静态插入位置提示，不宣称旧版存在相同光标选项。
- 选区和光标来自引擎语义 model，不加 UI 专用协议字段；非法 UTF-8 边界、越界和倒序选区会被忽略，光标仅在整个值仍合法时按分段定位。编码与辅助文本按 before/highlighted/after 分段测量，在 before 和高亮段之后插入 `hilite_spacing`（没有后续段时仍保留末尾间距），高亮背景按 padding 外扩，避免软光标被高亮背景覆盖。分段后 shaping/bidi/字形 overhang 仍由 DirectWrite 处理，但跨选区边界的连字或 kern 会按分段断开；桌面逐像素效果待验收。光标闪烁、grapheme 级非法位置修正尚未实现。
- 配色默认使用旧版 `abgr` 的 `0xBBGGRR` / `0xAABBGGRR` 顺序；每套主题可设置 `color_format = "abgr" | "argb" | "rgba"`。颜色也接受带前导零的 `#`、`0x`、`0X` 字符串，3/4/6/8 位写法均可，因此 `alpha=0` 可以明确保留。候选背景/边框和完整角色继承已接入。
- active legacy 配置段未知字段、非法值和未知选中 scheme 返回明确错误；其他后端配置段先保留为独立 TOML value，不按 legacy 结构校验。
- 初次启动配置不存在时用默认 legacy 样式，配置错误会输出 `[startup] UI ERROR` 并退出，host 的有限重启策略仍生效。运行中通过 watch_files 重载时，文件缺失或校验错误会记录 `UI CONFIG RELOAD REJECTED` 并保留当前样式。
- 目前不自动导入 `weasel.yaml`/`weasel.custom.yaml` 或 schema YAML 中的样式。方案覆盖由 UI TOML `backends.legacy.schema_styles.<schema_id>` 提供，字段直接使用现有 style 名称，嵌套 layout 逐字段合并后再补默认/解析继承。未匹配方案恢复全局，所有方案配置统一校验；主题、别名和字体文件资源仍共用全局定义。`color_scheme_dark` 可在独立 UI TOML 中指定，UI 监听 Windows `WM_SETTINGCHANGE` 并在 `AppsUseLightTheme` 改变后刷新；缺失时保持普通主题。方案图标由宿主通过 librime 读取已部署的 schema；UI 本身不解析 YAML 或 `patch`。

## 3. 未完成清单（不是已支持项）

第三十七批后再次审查发现五类待修问题，详见 [Legacy 复核报告](legacy-review.md)：DComp target 重建顺序、本地重绘吞释放/取消、新编码保留旧按压、面板滚轮范围、贴边高亮逐角圆角。前四类已用五项最小复现确认；圆角项由源码确认未同步，尚未做像素对比。本次只审查并记录，没有修改生产实现；此前测试通过不覆盖这些场景，不能继续据此推断完整兼容。

### 优先级 A：保证与原版可用性一致

- [ ] 桌面逐项验收：6 种布局、中英混排、emoji/生僻字、不同字体缺字、点击与滚轮、上翻窗、多屏负坐标、100/150/200% DPI、重启 UI、主程序/托盘图标及“重新部署”。
- [x] 修复 `hilite_padding`/x/y 和 corner 简写的覆盖优先级；用混合简写/显式字段配置回归测试。
- [x] 颜色透明字符串、`color_format`、候选背景/边框和暗色主题切换；mark/page indicators 与 hover 见下方完成项。
- [x] `vertical_text_with_wrap`、`max_height` 约束内的整条候选换列、`candidate_abbreviate_length`。
- [x] 单条内容按 DirectWrite 字符/整词折行、三种 fullscreen 自动选字号。
- [ ] 验收极长无断点文本、工作区放不下所有行列时的裁切行为；未实现按像素自动省略。
- [x] `align_type`、普通竖排整行高亮、注释列对齐。
- [x] `baseline` / `linespacing`，六种布局的自动稳定行高或列宽、共同基线或中心线。
- [x] 单个宽字符串参数的序号格式化、UTF-16 边界和配置错误提示。
- [x] preedit/auxiliary 分段布局、`hilite_spacing` 对 padded highlight 的避让、选区配色与背景、横/竖排静态光标；分段显示列表和原生几何测试，桌面视觉待验收。
- [x] 使用同一 DirectWrite 布局测量、定位光标和绘制；按 `GetOverhangMetrics` 保护面板边缘。
- [ ] 桌面复核特殊字体、组合附加符号、极窄间距、圆角边缘及连续输入的高度变化。

### 优先级 B：完整样式和交互

- [x] 原版 `shared/weasel.yaml` 全部 36 套主题写入根目录 UI TOML 和示例，保留既有主题字段和当前 style；未支持的原字段以注释保留。
- [x] EXE 主图标资源、窗口类图标、托盘中文/ASCII/reload 图标切换与“重新部署”异步流程；实际桌面视觉与部署结果待验收。
- [x] 暗色切换、已实现文字角色的颜色继承、候选背景和边框。
- [x] 可选连续曲率圆角；背景和边框共用 Bézier 轮廓。
- [x] 面板、候选和编码/AUX 选区阴影：高斯模糊、带符号偏移、圆角轮廓复用和透明留白。
- [ ] 阴影和候选圆角的实际桌面效果；主题数据齐全不等于所有视觉效果与旧版一致。
- [x] `mark_text` / `hilited_mark_color`，六布局候选标记；`paging_on_scroll` 和真实引擎高亮/翻页路径，桌面待验收。
- [x] page indicators：`prevpage_color` / `nextpage_color`，六布局按钮位置、禁用态、点击翻页与裁切过滤；桌面待验收。
- [x] `hover_type = "none" | "hilite"`：鼠标移动设置引擎高亮，消息合并和候选命中；桌面待验收。
- [x] `semi_hilite` 本地半高亮：背景/阴影半 alpha、退出清除、模型隔离与重绘；桌面待验收。
- [x] `vertical_auto_reverse`：普通竖排上翻时反向放置文本块与候选、逐项滚轮方向联动；已补 sticky 和通用物理方向键映射，用户确认本次方向问题修复，其他组合仍待验收。
- [x] 负 `margin_x/y` 的隐藏候选语义：保留纯 AUX/状态提示与 `.default` 方案菜单例外，隐藏时清交互、键盘组字照常；桌面待验收。
- [x] 普通竖排 `vertical_right_to_left` 角色排列（含全屏），与上翻反向组合；用户已反馈桌面验收成功，未逐项声明的组合保留复核。
- [x] `click_to_capture`：显式开启后点击截图写剪贴板，并继续选择/翻页；离屏与几何验证，桌面待验收。
- [x] `font_face` weight/style/stretch 修饰、`antialias_mode`、序号和注释零字号隐藏及空名称继承。
- [x] 字体别名和本地 font collection：显式 Rust 扩展、原生 glyph 来源与热重载资源验证；桌面待验收。
- [x] preedit_type 三种模式及通用引擎预览材料已接通，独立于 TSF；inline_preedit 继续跳过，不能仅加 UI 字段假装支持。
- [x] `show_notifications_time`、`ascii_mode` 与其他有标签的选项、重新部署 AUX 提示。
- [x] 方案自定义图标、提示旁的状态图标、纯图标模式、`ascii_tip_follow_cursor`。
- [x] Explorer 重启后的托盘恢复：当前状态重注册、失败 watchdog 重试；自动化通过，真实 Explorer 重启待桌面验收。
- [x] 部署托盘气泡：开始/成功/失败，无声且不在 Explorer 恢复时重放；桌面待验收。
- `display_tray_icon` 不迁移：用户确认它属于原 Weasel 算法服务器的可选托盘显示，本项目已有固定 host 托盘，不增加同名配置开关。
- [x] UI TOML 热重载，校验失败保留当前样式；自动化通过，用户已反馈配置监视桌面验收成功。
- [x] schema 样式覆盖：独立 UI TOML 入口、切换/热重载/错误保留；桌面待验收。
- [x] per-app overrides：独立宿主 app_options 与 UI app_styles，通用应用身份、切换/恢复/校验；桌面待验收。
- [x] 宿主配置热重载：语言、提示时长、定位、应用规则和 watch_files；启动参数改变拒绝整次重载、保留旧配置；桌面待验收。
- [ ] 可机器读取的字段类型、默认值、范围元数据/Schema，可供设置 UI 等工具使用。目前范围由 settings.rs 校验，未生成 schema。

### 后续架构（本批不扩大范围）

- Rune / WASM 等脚本或扩展机制仅列为探索候选，尚未确定是否采用，不列入实施待办。
- [x] Windows 共享 renderer 层（`src/ui/renderers/`）：具体 renderer、文本原语、定位、捕获与私有字体资源已从 backend 目录上提。
- [ ] 协议候选内容 revision 与位置 revision 分离，避免位置变化拒绝有效点击。
- [ ] 完整输入目标/session token；已增加 WinEvent 事件代数、调用前保存目标及返回后复核，已上报事件的同 HWND 变化/快速返回会失效；未上报或未交付的焦点变化、比较/注入间竞态仍未隔离。
- [x] UI v1 的版本/能力握手、连接 epoch 与 overlapped I/O；源码、测试和桌面边界见本页本批接续。
- [ ] IPC 动作执行确认/去重与独立 crate 发布；当前不提供自动重放。

## 4. 源码对照和接续入口

| 旧实现（`../rime.toy/`） | 新实现 |
| --- | --- |
| `src/RimeWithToy.cpp` `_UpdateUIStyle` 附近（约 1260–1465） | `src/ui/backends/legacy/settings.rs` |
| `src/RimeWithToy.cpp` `on_message` / `ShowMessage`、`WeaselUI/WeaselPanel.cpp` `ShowWithTimeout` | `src/rime/notifications.rs`、`src/host/{notifications,controller,event_loop}.rs` |
| `_LoadSchemaSpecificSettings`、`StandardLayout::_UpdateStatusIconLayout` / `ShouldDisplayStatusIcon`、`WeaselPanel` 图标绘制 | `src/rime/engine.rs`、`src/icon.rs`、`src/host/tray.rs`、`legacy/{layout,windows}.rs` |
| `shared/weasel.yaml` style / preset_color_schemes | `rime.toy.ui.toml.example`、`src/ui/config.rs` |
| `WeaselUI/d2d.cpp` ParseFontFace / SetFontFallback / InitFontFormats / InitDpiInfo | `src/ui/backends/legacy/{settings,windows}.rs` |
| `WeaselUI/StandardLayout.cpp` 和 `WeaselPanel.cpp` 的 `FormatCandidateLabel` | `src/ui/backends/legacy/label.rs` |
| `WeaselUI/{VerticalLayout,HorizontalLayout,VHorizontalLayout,FullScreenLayout}.cpp`、`WeaselUI/WeaselUI.cpp` `UI::Update` | `src/ui/backends/legacy/layout.rs` |
| `WeaselUI/WeaselPanel.cpp` | `legacy/mod.rs`、`windows.rs`、`src/candidate/mod.rs` |

新 session 建议顺序：读本文 → 对照本地文件和 git status（仓库大量文件未跟踪，不要 reset）→ 阅读配置与布局 → 从优先级 A 第一项继续。扩展技术选型尚未确定，不预设脚本后端方案。

## 5. 验证与推进记录

### 2026-12-24：第三十七批，补齐功能差异清单（跳过 TSF）

- `InputContext.commit_preview` 接收 librime 的 commit_text_preview；legacy 本地副本按 UI TOML 的 `style.preedit_type` 选择 composition / preview / preview_all，保留原候选和 UTF-8 选区语义，host/engine 不携带后端样式。`text_orientation=horizontal/vertical` 兼容别名接通，显式 layout.type 优先；未知值/类型仍报错。示例加入字段说明，未改用户 TOML。
- 启动、启用持有原版命名对象 `WeaselDeployerExclusiveMutex`，冲突拒绝；停用释放，停用期间手动部署/同步临时持有至维护完成/开始失败，正常退出和重启沿 RAII 清理。复用与原版相同的对象存在性检查，不等待锁。既有独立进程测试覆盖重复持有、正常释放、进程被杀释放；具体 Weasel 部署器协作尚待桌面验收。
- 除 host/UI 配置各自重载外，明确列入 watch_files 的其他文件交给去抖队列；静默至少 300ms、启用且无维护时开始部署。维护期间新变化延到下一轮，停用保留，移除监听取消待处理项。保留日志，不在 watcher 线程调用引擎；不要监视部署输出，避免自触发。
- 通用 PointerEvent 增加 LeftPress / LeftRelease / Cancel；物理按下发高亮，释放同一候选才发选择。页面（即使文字相同）、候选、schema/application、锚点、样式替换/隐藏取消旧按压；抬起移出不提交。短条缩至 0.8，一秒后恢复装饰，长按释放仍可提交。脚本 LeftClick 不变。处理前锁存本帧是否允许交互，避免按压自己的 dirty 错误阻止高亮；截图任务按原 revision 发动作后才读新 model。仍可能因 host revision 变化拒绝快速动作，不宣称有动作确认。
- use_caret_hook 默认 false；true 时在 MTA worker 外部 Win32/MSAA/UIA 失败后执行 host 内嵌的 x86/x64 原版探针。汇编源码、构建期校验及 ABI 见 resource/caret-hook-origin.md，仓库不提交 bin，运行不依赖辅助 EXE/DLL。宿主等待远端线程 150ms；未完成时保留一个 pending 分配。退出码 3（内部消息等待失败）或未知状态不释放页面，也不新增探针，直至目标退出；worker 退出也不释放不确定页面。ARM64 普通回退。此兼容定位功能保留原版 TSF COM caret 查询，不实现 TSF 输入服务；真实应用、跨位数、provider 卡住及跨 DPI 待验收。
- `system_ime.rs` 在延后刷新中通过每次 10ms 的 IMM 消息查询/关闭竞争输入状态，只记录自己关闭的 HWND/线程/PID；切窗口、停用、维护及正常退出恢复，跳过 host 自身窗口。测试使用消息窗口验证关闭/切换恢复/原本关闭不记录/Drop 恢复/窗口销毁，不触碰用户当前 IME。真实 TSF-only 输入法、首键竞争与权限边界仍待现场验证；异常终止不能保证恢复。
- 键表补齐原版 Clear/Select/Print/Execute/Help、KP_Separator、日文转换/假名及 OEM_AUTO/OEM_ENLW；既有按下/重复/释放及扩展 Enter 测试继续通过。
- 实际验证：格式检查通过；完整目标测试 **205 通过、0 失败、5 忽略**，另有 **3 项真实 DLL 集成通过**；无默认特性库测试 **182 通过、0 失败、4 忽略**。真实 DLL 集成增加提交预览材料、preview_all UI 副本不修改 model、按下无 commit→高亮回传→新 revision 呈现→释放提交的完整验证。
- `scripts/build.ps1 -Release` 成功；UI 不导入 rime.dll，两个 EXE 与配套 DLL 无动态 CRT 导入。**IPC 升至 6，host/UI 须成套使用。**
- 下一步：按 [桌面验收清单](desktop-acceptance.md) 验收具体应用、鼠标截图/快速操作、监视文件部署和 Weasel 互斥；本批没有桌面验收记录，不把编译、mock 或消息替身测试写成 QQ/系统输入法兼容通过。差异表已更新为本批实现结果。

### 2026-12-24：第三十六批，反序呈现反馈与物理方向键导航

- 用户现场反馈：普通 vertical 开启 vertical_auto_reverse 后，候选反序了，但物理上下键仍按原引擎方向移动。原有逐项滚轮已经反转，因此只改滚轮无法解决。
- 新增通用 `NavigationMap`（屏幕四方向→引擎四方向排列）与 `UiPresentation { revision, navigation }`。UiBackend 默认恒等映射；legacy 根据最后成功呈现的 reversed 状态交换上下，隐藏和非反序恢复恒等。UiSession 只在成功呈现后发送，发送失败保留待重试，配置/主题同 revision 重绘也回传。host 不读 legacy 样式、不改引擎候选索引。
- local/named pipe 独立单槽合并 Presentation，候选 Intent FIFO 保持独立；实际跨进程测试验证回传。IPC 升级为 **5**，host/UI 必须成套更新。键盘路径只读取内存反馈，不等待 UI 绘制或 pipe。
- host 按 revision 下界/顺序/上界及映射合法性接受反馈；同一有效输入目标内保留当前画面映射，避免一次高亮变化就使导航失效。焦点、应用/schema、固定位置、维护、无候选/禁用、重载/替换端口清理映射，旧目标反馈被拒绝。UI 重载保持原 model revision 约定。
- 只转换有候选时的无修饰方向键，Caps/Num Lock 仍可转换，Ctrl/Shift/Alt/Win 保留原语义。按下锁存，重复/释放沿用；隐藏或重绘不破坏按键配对，焦点/维护清理锁存，孤立释放不套用新映射。鼠标滚轮、翻页和点击仍直接使用原有引擎方向/索引，不二次反转。
- 自动验证：默认库 **200 通过、5 忽略**，三项真实 DLL 集成通过；无默认 feature 库 **178 通过、4 忽略**；fmt 和 Release 构建通过。新增覆盖通用任意方向排列、过时/未来/非法反馈、重复/释放配对、快捷键、无候选、焦点失效、绘制失败/发送重试、同 revision 重绘及跨进程反馈。真实 DLL 配合 legacy 无窗口测量 host，验证实际上翻反序→物理上键移动高亮/跨页→回到下方恢复普通方向。未安装全局 hook、不操作桌面。
- 限制：反馈为异步，尚未到达时使用上一有效画面映射或恒等映射，不宣称按键与画面原子同步。用户随后反馈“可以了”，记为本次现场上下键方向问题已确认修复；长按、切窗、UI 重启、样式热重载和跨屏组合仍需逐项验收。
- 完成检查：两个 Release EXE 和配套 DLL 无动态 CRT 导入，UI 不导入 rime.dll。
- 应用户要求复核剩余功能，见 [原版功能差异复核](migration-audit.md)。发现提交预览、部署互斥、watch_files 自动部署等实际缺口，并纠正“宿主热键未迁移”的过宽表述；本次复核不自动实施剩余功能。

### 2026-12-24：第三十五批，补齐原版托盘功能（跳过 TSF）

- 新增完整本地化托盘菜单：启用/停用、方案、动态布尔及互斥组选项、九种位置、四个目录、三种语言、调试、同步、部署、两种重启和退出；左键切换 ASCII。停用取消组字、隐藏面板和清理命中，按键/候选意图不进入引擎，图标状态随 Explorer 恢复保留。
- schema switches 使用 abbrev→states→选项名标签；选项互斥切换，过时 schema 拒绝。只将 switcher/save_options 所列选项写入 user 的 var/option，落盘由 librime 管理。真实 DLL 测试验证 session 重建后的恢复及非声明选项不保存。
- panel_position 是通用 model 对齐偏好，host 不查询窗口尺寸；UI 按当前物理尺寸、DPI 和鼠标所在屏幕工作区放置固定面板，全屏仍居中。固定模式不启用 sticky/自动反序；纯图标跟随可覆盖固定对齐。IPC 升级为 **4**，必须成套更新。
- 菜单弹出前取消组字，TrackPopupMenu 不持有 runtime 借用；菜单按键绕过引擎，关闭/取消后恢复键盘状态并补刷新。原生 HMENU RAII 管理子菜单，构建错误也释放资源。
- 位置/语言保存保留其他 TOML 值，校验整次热更新后临时文件替换并即时重载；会重新排版并移除注释。非法文件或尚有启动配置变化时拒绝保存。调试开关仅控制宿主逐键 OutputDebugString 诊断，不改 librime 文件日志级别；启停及调试状态不持久化。
- 同步调用 sync_user_data，维护期间放行输入，结束重建 session，显示独立同步 AUX/无声气泡。真实 DLL 测试实际生成临时用户数据备份，不操作用户现有方案。整程序重启启动自身 --restart <pid>，新实例在单实例门之前最多等待旧进程退出 15 秒，旧进程正常清理。子进程启动失败不退出旧进程。
- 已完成自动验证：默认库 **195 通过、5 忽略**，另有 **3 项真实 DLL 集成测试通过**；无默认 feature 库 **173 通过、4 忽略**。新增覆盖原生菜单构建/释放、维护菜单状态、启停隔离、配置保存/拒绝、实际进程等待，以及固定位置尺寸变化与负坐标 100/150/200% DPI 命中。修复 notifications 测试临时目录仅用 PID 导致的复用冲突。
- 最终复跑：默认库 **195 通过、5 忽略**、三项真实 DLL 集成全部通过；无默认 feature **173 通过、4 忽略**；fmt 检查和 Release 构建通过。llvm-readobj 确认 UI 不导入 rime.dll，两个 EXE 与配套 DLL 无动态 CRT 导入。
- **未做桌面验收**；下一步使用 docs/desktop-acceptance.md 逐项核对托盘导航、目录、固定位置、持久化、同步和完整重启。TSF 继续跳过，不将自动化结果记为桌面通过。

### 2026-12-24：第三十四批，推进至桌面验收前（跳过 TSF）

- 按用户授权继续完成宿主配置热重载、输入目标隔离补强和部署托盘气泡，不运行实际桌面验收。桌面验证入口见 [desktop-acceptance.md](desktop-acceptance.md)，将自动化结果与真实桌面状态分开记录。
- 宿主文件始终加入 watcher；UI 监听仍由 watch_files 决定。变化分别合并，200ms 采样、主循环每秒排空、至少 300ms 安静期后处理。load_existing 在文件缺失时不退默认值；动态项为 language、show_notifications_time、position_type、app_options、watch_files。数据目录、rime、use_caret_hook 或未知字段改变时拒绝整次重载，日志明确需重启。新 caret worker/监听列表先准备成功才替换，语言/时长更新移除旧宿主提示但保留引擎文本。定位当前主要为 mouse/auto，历史固定位置值仍回退鼠标，本批未新增固定锚点布局。
- app_options 原位替换规则、保留进入快照并重新计划恢复/应用；即使清空规则也先恢复旧选项。配置校验/资源准备失败保留旧配置；接受配置后若引擎暂不可用则保留步骤重试，不谎称已原子回滚引擎。维护期间接受规则但延后应用；未修改 UI 样式所有权或 IPC 3。
- 焦点回调不借用 runtime，相关前景/活动窗口内焦点事件推进原子代数。输入目标比较加入代数，防止已收到事件的 A→B→A 被相同 HWND 掩盖；同 HWND 内部焦点事件保守清组字。键盘与 UI 操作均在引擎调用前保存目标、返回后重新同步；注入要求完整有效的原目标与当前身份/代数相同。目标变化同时 invalidate caret 请求/结果/缓存，异步几何也检查代数。未交付/未上报事件仍有局限，SendInput 前比较非原子，完整虚拟控件 session 隔离未实现。
- 部署开始、完成、失败请求无声托盘气泡，语言跟随宿主；DLL 的 DeployFailure 与 AUX 是否显示分别记录，不把 session 重建成功误判为方案部署成功。临时 NIF_INFO 不写回持久图标，Explorer 恢复不重播；shell 不可用/请求失败只记录日志。去掉持有 runtime 借用期间的阻塞错误对话框。通知仍受 Windows 设置/勿扰抑制，show_notifications_time 仅控制 AUX，不控制系统气泡。
- 新增回归覆盖规则替换/清空/失败重试、缺失/非法/混合启动参数配置拒绝、监听路径替换、只清宿主提示、独立部署失败状态、目标代数与无效目标拒绝、caret 清理、气泡身份/状态/无声标志及 UTF-16 安全截断。真实 DLL 双方案测试扩展为同应用内加载新宿主 TOML、切换/删除 app_options、非法规则保持状态。自动化不安装全局键盘 hook、不操作用户桌面或发实际通知。
- 实际验证：全量串行库测试 **188 通过、0 失败、4 忽略**，三项真实 DLL 集成测试通过；无默认特性库测试 **170 通过、0 失败、4 忽略**；格式检查、Release host 和无默认特性 UI 构建通过。末次补齐每秒 watchdog 的选项重试（无需等新按键）及取消已停用 UI 监听的待重载任务后，全量再次通过。UI 不导入 rime.dll，两个 EXE 无动态 CRT 导入。停在桌面验收前，TSF 继续跳过。

### 2026-12-24：第三十三批，按应用的引擎选项与 UI 样式（跳过 TSF）

- 按用户确认分为两个配置所有者：`rime.toy.toml` 的 `app_options.<exe>` 为 boolean Rime 选项，`rime.toy.ui.toml` 的 `backends.legacy.app_styles.<exe>` 为现有 style 字段；均按 EXE 文件名精确匹配、忽略大小写，拒绝路径、通配符、非法/重复名字。旧 shared/weasel.yaml 有 app_options 示例；独立 UI app_styles 是本项目扩展入口，不宣称读取 YAML。
- 新增通用 `ApplicationInfo { executable }`，host 启动及前景 PID 变化时用 QueryFullProcessImageNameW 查询文件名并规范化，只传 model.application，不含路径/句柄/样式。失败使用 None；UI 回到 schema/全局样式，宿主恢复旧应用选项。相同 PID 焦点变化不重复查询/覆盖。IPC 版本 **3**，host/UI 必须成套更新。
- `host/app_options.rs` 在进入应用前保存被覆盖选项，离开时恢复再应用新规则；同应用手动变更不持续强制覆盖，schema 切换重新应用且保留进入快照，重新部署重建 session 后清旧快照并按新默认值重新应用。维护期间不调用引擎，选择当前应用后延后到 finish；失败步骤保留进度，按键/候选/刷新前重试，GetState 失败保留刷新请求。UI 不接收这些规则。inline_preedit/preedit_type 尚未实现，明确拒绝；自定义布尔名字可交给 Rime，但 Rime 无注册表验证其拼写/是否被方案消费。
- UI 按全局→schema→app 的原始字段逐层合并后解析默认和字体角色继承，所有应用以及 schema×app 组合预先校验；无匹配应用沿用 schema/全局。应用身份变化也清 hover/sticky，即使 context 为空仍选择新样式；共享全局主题/字体文件/别名，切换不加载资源。重载保留当前应用选择，删除规则恢复基础配置，非法新规则保留旧配置。宿主配置仍需重启；UI 沿用既有热重载。
- 新增配置解析/规范化/布尔类型/非法名字及未实现能力拒绝测试，策略测试覆盖应用间恢复、手动修改、失败重试与切换中途覆盖、schema/session 重置。UI 测试覆盖应用/schema 字段优先级与角色继承、资源相对路径、未使用组合约束错误、切换/隐藏与配置替换、model/revision 保持；原生进程查询只查询测试自身，named pipe 跨进程 fixture 验证 EXE 身份传输。扩展真实 DLL 双方案测试同时走 app_options→状态及 application→UI 样式，验证手动修改、方案切换、维护期间应用改变与重部署完成重应用。
- 限制：不提供每应用持久中英文状态或 global_ascii，不读取 schema/weasel YAML app_options，不改变现有输入目标隔离边界。进程查询失败后相同 PID 内不主动重试，托管/UWP 窗口按外层进程识别；schema×app 预解析的内存量随两者数量乘积增加。桌面跨应用输入、配置保存后 UI 变化、权限受限程序、托管窗口和不同 DPI 待验收。下一步可推进宿主配置热重载；TSF 继续跳过。
- 实际验证：全量串行库测试 **180 通过、0 失败、4 忽略**，三项真实 DLL 集成测试通过；无默认特性库测试 **165 通过、0 失败、4 忽略**；格式检查、Release 主程序及无默认特性 UI 构建通过。UI 无 `rime.dll` 导入，两个 EXE 无动态 CRT 导入。首轮新增 UI 测试误将配置默认结果与底层 CompositionStyle 默认值比较（字体链/spacing 存在既有差别），修正为配置解析后的默认值，完整复跑通过。自动化不代表桌面验收。

### 2026-12-24：第三十二批，负 margin 隐藏普通候选窗（跳过 TSF）

- 对照旧版 `_UpdateUIStyle` 的保号 margin clamp、`Layout` 的绝对值边距及 `WeaselPanel::_UpdateHideCandidates`：任一 margin 为负即隐藏普通组字窗，纯 AUX/状态提示与 schema_id 精确为 `.default` 的方案菜单例外。preedit 或候选中混有 AUX 仍属于普通 composition，不因提示文字而显示。
- `margin_x/y` 接受有限 -256..=256，绝对值至少夹取到该轴高亮 padding 后恢复原符号，0/-0.0 不触发隐藏；其他 spacing/padding/border 等字段仍保留非负校验。layout 所有边距计算（包括普通竖排右侧命中扩展/RTL 角色定位）使用绝对值，避免例外显示时负坐标或边距收缩。全屏也遵守相同隐藏规则及原有提示布局。
- LegacyBackend 在当前 schema 样式选择后判断隐藏，直接复用空 context 的隐藏路径：不测量/提交候选帧，清空候选/页按钮命中、hover、鼠标记忆、反序及 sticky，清零本地帧尺寸并递增呈现序号，使旧点击/滚轮/截图任务失效。不修改传入 model、host 状态或引擎 composition，键盘照常组字、选择和提交；恢复非负 margin 立即重绘当前 composition。方案覆盖和配置重载沿用既有整体校验与失败保留。
- 新增四项测试：margin 的符号/幅度/padding/roundtrip/零及非法范围；六布局与双向角色下提示/方案菜单的正负边距帧完全一致；六布局、任一负轴的普通窗口隐藏、AUX 混合边界、提示三种模式、精确 `.default` 例外及交互清理；schema 覆盖和原 revision 的热重载显示/隐藏、非法新配置保留。扩展真实 DLL 导航测试走 host→local transport→UiSession→LegacyBackend，隐藏 host 的测量/呈现调用直接失败以防漏绘，确认完整候选仍到达 UI model、键盘空格实际提交“一”，composition 正常结束。
- 本批不新增 inline preedit、TSF、持久状态窗或 YAML/patch 读取；无 context 时沿用原有隐藏行为。没有操纵桌面窗口/安装全局 hook，实际纯提示、方案菜单点击、保存配置后隐藏/恢复及不同 DPI 仍待桌面验收。下一步可继续 per-app 覆盖或宿主配置重载，先保留本批与 sticky 的桌面复验项。
- 实际验证：全量串行库测试 **171 通过、0 失败、4 忽略**，三项真实 DLL 集成测试通过；无默认特性库测试 **157 通过、0 失败、4 忽略**；格式检查、Release 主程序及无默认特性 UI 构建通过。UI 无 `rime.dll` 导入，两个 EXE 无动态 CRT 导入。自动化结果不代表桌面验收通过。

### 2026-12-24：第三十一批，sticky 防止候选窗上下跳动（跳过 TSF）

- 对照旧版 `WeaselPanel::MoveTo` / `_UpdateHideCandidates` / `_Reposition`：sticky 是独立于 `vertical_auto_reverse` 的放置记忆，不是新的样式开关。非全屏候选首次因下方空间不足上翻后，后续候选高度减小仍保持上方；竖排自动反序继续由同一上方判断控制，未开启反序时也保持位置一侧。
- 新增 `placement::Sticky`，记录上一次输入锚点和工作区/DPI，锚点 x 或 bottom 相对上一帧移动 **>50 物理像素**时释放，等于 50 时保留。候选消失（即使 preedit 仍在）或上下文清空时释放；方案切换、成功替换样式/配置、工作区/DPI 改变、caret/点状锚点切换、进入全屏或缺少输入锚点也释放。纯 AUX/状态提示仍可上翻，但不锁住下一轮候选。
- 最终上下方判断写入 UI 内部 `Frame.placement_above`，Windows host 的公共放置函数沿用该方向，确保候选变短后不会出现内容仍反序但窗口已经跳回下方。仍按当前窗口尺寸和锚点计算位置及工作区裁切，不冻结绝对坐标；保留当前 caret 顶/底锚定与点状 20px 偏移，不复刻旧版 6px/阴影特定补偿。新 sticky 仅在成功呈现后保存；资源/绘制失败不提交尚未呈现的状态。不新增 TOML 字段、引擎状态或 IPC 字段。
- 新增四项测试覆盖长候选→短候选仍上翻、边界 50/51 像素、负坐标、工作区/DPI/caret→点状重置、纯提示不跨候选锁定、候选消失/preedit 保留、上下文清空、方案切换、样式/config 替换、三种非全屏布局及全屏释放。backend 测试以与 Windows 相同的放置函数计算 origin，在 100/150/200% DPI 验证竖排反序开/关、缩短后的点击索引和逐项滚轮方向；未创建桌面窗口或安装全局 hook。
- 下一步建议先同步旧版负 margin 隐藏候选语义，原实现仍显示纯 AUX/状态提示与 `.default` 方案菜单，Rust 当前仅接受非负 margin。之后再推进 per-app 覆盖/宿主配置重载；TSF 继续跳过。sticky 的真实连续输入、翻页、屏幕底部与跨屏 DPI 桌面验收尚未进行。
- 实际验证：全量串行库测试 **167 通过、0 失败、4 忽略**，三项真实 DLL 集成测试通过；无默认特性库测试 **153 通过、0 失败、4 忽略**；格式检查、Release 主程序及无默认特性 UI 构建通过。UI 无 `rime.dll` 导入，两个 EXE 无动态 CRT 导入。不把几何/测试 host 验证记为桌面验收。

### 2026-12-24：第三十批，修复 Win 组合键的 librime modifier mask（跳过 TSF）

- 用户反馈 Win+E 会把 e 送入编码并弹出候选。键盘层已识别左右 Win 键并设置协议 `Modifiers::SUPER`，错误位于 engine adapter：误映射到 `1 << 6`（Mod4），应为 librime/IBus Super 的 `1 << 26`。旧参考实现先用 16 位压缩 mask 的 bit 10 表示 Super，再经 `expand_ibus_modifier` 左移高字节为 bit 26，不能直接沿用 Mod4 位。
- 修正 adapter 的 Super 位，保留现有按下/释放及其他 modifier 映射，不增加无条件拦截所有 Win 组合键的宿主规则。方案仍按 librime 的 Super 语义处理按键。
- 新增键盘层左右 Win+E 的按下、重复、释放以及 Win 松开后不残留 Super 测试；真实 DLL 导航 fixture 加入 e 编码，验证 Super+e 按下/释放均未 consumed、无 commit、无 composition，普通 e 正常产生“鹅”候选，再继续既有候选/切窗清理回归。自动化不调用系统 Win+E 或启动资源管理器，桌面快捷键效果待复验。
- 全量串行库测试 **163 通过、0 失败、4 忽略**，三项真实 DLL 集成测试通过，格式检查通过。首轮全量运行中的既有 notifications 测试遇到按 PID 命名的残留临时目录（AlreadyExists），未删除该目录；完整复跑通过，未修改该测试或掩盖错误。
- Release 主程序/无默认特性 UI 构建通过；UI 无 `rime.dll` 导入，两个 EXE 无动态 CRT 导入。

### 2026-12-26：第三十批，候选窗口自行处理鼠标，去掉全局 mouse hook（跳过 TSF）

- 用户反馈：鼠标移入/移出候选窗口时，可能在别处闪绘一帧。排查发现 UI 进程安装了全局 `WH_MOUSE_LL`，屏幕任意位置的移动都会唤醒 UI 并 `flush_ui`；两个 renderer 的窗口过程也写同一个单槽，但坐标换算不一致（DComp 用 `GetWindowRect`，HWND 用 `ClientToScreen`）。hook 之所以作为“后备”，根因是窗口用 `STATIC` 类创建，其默认 `WM_NCHITTEST` 返回 `HTTRANSPARENT`，鼠标消息交给了下层窗口。
- 闪烁根因：DComp 路径的 `update()` 先 `set_visible(true)`（`ShowWindow SW_SHOWNA`），之后才在 `present_surface` 中 `SetWindowPos` 并绘制，隐藏后再显示时会在旧位置露出旧内容；legacy hover 的 `repaint()` 走完整 `update()`，但 renderer 的 `repaint` 不移动/不调整窗口尺寸。
- 新增 `ui::renderers::input`，参考 weasel-rs 与 WeaselPanel，由两个 renderer 的窗口过程共用：`WM_NCHITTEST` 返回 `HTCLIENT`，`WM_MOUSEACTIVATE` 返回 `MA_NOACTIVATE`，移动时 `TrackMouseEvent(TME_LEAVE)`，按下 `SetCapture`、抬起释放，`WM_MOUSELEAVE` 转为新增的通用 `PointerEvent::Leave`（清 hover、保留按压），`WM_CAPTURECHANGED/WM_CANCELMODE` 转为 `Cancel`，滚轮使用屏幕坐标。事件进入线程局部队列（连续移动合并，按下/抬起保序），由空变非空时投递一次线程消息，消息循环取尽后交给 `UiSession`。renderer 不再反向调用 `candidate`，backend 仍只接收与平台无关的 `PointerEvent`，IPC 不变。
- 删除 `WH_MOUSE_LL`、`POINTER`/`BUTTON_DOWN` 单槽和 `queue_pointer`；截图点击、按压一秒装饰计时器移到消息循环中的 `handle_pointer_event`。候选窗口只收到落在自身上的消息，不再拦截其他窗口的左键。
- DComp：`set_visible(true)` 不再立即显示，窗口在 `SetWindowPos` 与 `Present` 完成后才 `SW_SHOWNA`；`repaint` 改走 `present_surface`，矩形不变时跳过 `SetWindowPos`。HWND renderer 原本已在定位和绘制后才显示，未改动。
- legacy 与 win10 backend 处理 `Leave`；新增 win10 交互单测：Leave 清 hover 并请求一次重绘，重复 Leave 不重绘，按压期间 Leave 保留按压。
- 限制：未用真实桌面验证 Leave/捕获、按住拖出再释放、no-activate 窗口在各应用前的移动消息交付、跨 DPI 坐标，以及原先注释中“composition 窗口收不到 WM_MOUSEMOVE”的场景是否已由 `HTCLIENT` 解决；本批不宣称闪烁已在桌面消失。`ascii_tip_follow_cursor` 的 hover 重绘仍会重新取鼠标位置。
- 实际验证：`cargo.exe check --all-targets` 无错误/警告；全量测试 **154 通过、0 失败、6 忽略**，各集成测试通过；无默认特性库测试 **130 通过、0 失败、5 忽略**；`cargo.exe fmt --all -- --check` 通过。clippy 新增的提示仅为已有代码。桌面交互未验收。
- 用户桌面反馈（2026-12-26）：最初复测仍会闪，表现为隔一段时间再移入才闪、快速划过不闪；确认当时运行的是根目录旧 EXE（仍含全局 mouse hook）。用 `scripts/build.ps1 -Release -Target x86_64-pc-windows-msvc` 重新构建并把 `rime.toy*.exe` 复制到根目录重启后，闪烁仍在“空闲一段时间后首次移入”时出现。
- 第二个根因（host caret）：临时 `UI WINDOW POS` / 窗口消息日志显示，每次移入或移出都会让 host 重新发布 model，窗口先被移到鼠标的屏幕 x 坐标，约 15ms 后再移回原位。`CaretTracker::refresh()`（`src/host/caret.rs`）在应用没有 Win32 原生 caret 时，异步查询 UIA/MSAA 并先返回缓存位置，但缓存超过 `MAX_QUERY_AGE`（500ms）就直接返回 `mouse_rect()`，异步结果到达后再把窗口移回，所以只有空闲后的首次移入会闪。
- 修复：同一焦点目标（foreground/focus/epoch）的已知 caret 位置不再按时间过期，由异步查询自行更正；只有该目标从来没有过位置时才退回鼠标。`take_result()` 查询失败且已有该目标位置时返回 `None`（不移动），不再跳到鼠标。500ms 时限仍只用于丢弃过期的异步结果，目标变化时 `invalidate()` 仍清空缓存。已删除 `controller.rs` 的 `UI FLUSH` 计时日志与 `input.rs` 的窗口消息日志；两个 renderer 原有的 `UI WINDOW POS` 事件保留。
- 验证：`cargo.exe check --all-targets`、`fmt --check` 及 caret 相关 6 项单测通过；未为该场景新增单测（依赖真实前台窗口与 caret）。**用户桌面确认（2026-12-26）：重新构建并替换根目录 EXE 后，空闲后移入候选窗口不再闪烁。**
- hover 引起的重新发布：UI 在同 revision 的 hover 重绘后也会回传 presentation feedback，唤醒 host 的 `WM_REFRESH_UI` 刷新；host 只有在 model 变化时（`changed()` → `pending_model`）才发布，`update_input_position` 位置不变时不改 model。此前的重新发布完全来自 caret 退回鼠标位置；修复后 hover 只剩一次 host 唤醒和一次异步 caret 查询，结果相同不再发布，未另改代码。
- 限制：同一目标长时间不动后光标若已移动且异步查询失败，会沿用旧位置而不是鼠标位置。
- 下一步：按桌面验收清单复验悬停半高亮、按住拖出、滚轮、点击截图和跨 DPI；若 composition 窗口仍收不到移动消息，再考虑窗口类注册而不是恢复全局 hook。

### 2026-12-24：第二十九批，修复切换输入窗口残留 composition / UI（跳过 TSF）

- 用户反馈切换当前输入窗口后 composition 与候选未清理，后续输入异常。排查发现原有目标比对仅用于拒绝旧 caret 查询结果，没有目标变化后的引擎取消/UI 清空路径。
- 新增 host `focus.rs`，订阅 `EVENT_SYSTEM_FOREGROUND` 与 `EVENT_OBJECT_FOCUS`；回调只投递唤醒消息，不借用 runtime 或调用引擎。主循环每次消息分派前核对当前前景/焦点 HWND 与线程/进程，键盘 hook 在处理新按键前也同步核对，watchdog 消息提供兜底。无按键切窗不再必须等下一次输入才触发检查。
- 目标改变时通过独立 `AppHost::input_target_changed()` 清空 context、composing、旧输入位置及 AUX 截止时间，递增 revision 使排队旧点击无效；调用现有 `ClearComposition`，丢弃其旧 commit/通知，不改变方案/中英文模式。旧候选 UI 收到空 model 后沿用既有隐藏/清命中路径。清理失败也先发布空状态，拒绝候选操作，新按键重试取消成功后才进入引擎；维护期间不调用引擎，等待 session 重建。键盘与候选产生的 commit 在实际注入前再次比较输入目标，已改变则丢弃。
- 新增控制器回归覆盖 context/提示/位置清理、方案/模式保留、旧 revision 点击拒绝、旧 commit/通知丢弃、取消失败的空 model 发布及下一次输入重试、维护时避开引擎。扩展真实 DLL 导航集成测试，验证调用目标切换入口后真实 composition 为空、旧点击无提交、重新输入从新候选开始。没有安装全局 hook 或操纵用户前景窗口，不将这些结果写成真实切窗验收。
- 限制：当前识别 HWND 级别目标；同一 HWND 内部虚拟输入控件和采样间切走又切回可能无法区分，未增加完整 target/session token。目标复核与 SendInput 非原子操作；TSF 继续跳过。桌面待验证：组字时 Alt+Tab、鼠标切窗、同应用不同 HWND 输入控件切换、切窗不输入时候选隐藏、旧候选点击，以及保持焦点时正常连打/选择。下一步先据用户复验处理剩余场景，再继续 per-app 覆盖。
- 实际验证：全量串行库测试 **162 通过、0 失败、4 忽略**，三项真实 DLL 集成测试通过；无默认特性库测试 **149 通过、0 失败、4 忽略**；格式检查和 Release 主程序/无默认特性 UI 构建通过。导入检查确认 UI 不链接 `rime.dll`，两个 Release EXE 无动态 CRT 导入。真实窗口焦点切换未做桌面验收。

### 2026-12-24：第二十八批，schema 级样式覆盖（跳过 TSF）

- 对照旧版 `_LoadSchemaSpecificSettings`，切换方案时先恢复 base 再叠加当前方案，避免上一方案字段残留。本项目继续使用独立 UI TOML，新增 `backends.legacy.schema_styles.<schema_id>` 扩展组织方式，不读取 schema YAML 中的 style/preset 或 patch。沿用已有 `InputStatus.schema_id` 选择配置，不改引擎或 IPC model。
- 方案表直接包含已支持 style 字段（嵌套 layout），按 ID 精确/区分大小写匹配；空 ID、未匹配 ID 回到全局。schema 表名不能为空或带两端空白。全局原始 TOML 与方案补丁逐字段合并后，复用现有设置解析/校验，避免序列化默认值固定序号/注释继承。既有显式 type、x/y padding 等规则仍有效；没有字段删除语法。全局主题、字体别名/本地字体集共享，方案仅选择/引用，不支持各方案独立资源表或 backend。
- 启动/热重载预先解析所有方案，任一未使用方案的非法字段、类型、范围、主题引用也会拒绝整份配置，报出路径和方案。字体资源构建成功后才替换配置；热重载按当前 schema 立即重新选择样式，删除方案表则恢复全局。切换方案只选择内存中的已解析样式，不读磁盘/重建字体集；无候选时也更新当前方案样式并保持窗口隐藏。
- 切换时清除旧的本地 hover/鼠标坐标记忆，沿用当前 model/revision 重新布局、绘制与命中。暗色 palette 继续在绘制时从当前方案样式选择。热重载与 model 同时排队时，后续 model 更新会按新配置重新选择其 schema；不改变点击意图协议或引擎选择。
- 新增全局/方案/默认继承、三文字角色、别名/配色/深色/false/空字符串/嵌套 layout、无匹配/大小写匹配、显式字段优先级、全量严格校验及共享字体相对路径测试。backend/session 测试覆盖多方案来回切换、命中与意图 revision、清 hover、无候选切换、当前方案热重载/删除/非法未使用表保留，以及切换不重建字体资源。新增 `tests/schema_styles.rs` 用临时独立双方案和真实 DLL 验证 host→local transport→UiSession→LegacyBackend 空闲切换与重载，使用不绘制的 host，不安装 hook/创建桌面窗口。
- 本批不实现 per-app overrides、方案 YAML 样式导入或方案专属字体/主题定义，TSF 继续跳过。实际方案切换后候选桌面布局、不同 DPI/字体仍待验收。下一步推进 per-app 覆盖。
- 实际验证：全量串行库测试 **159 通过、0 失败、4 忽略**，三项真实 DLL 集成测试通过；无默认特性库测试 **146 通过、0 失败、4 忽略**；格式检查及 Release 主程序/无默认特性 UI 构建通过。导入检查确认 UI 不链接 `rime.dll`，两个 Release EXE 无动态 CRT 导入。自动化结果不代表桌面验收通过。

### 2026-12-24：第二十七批，Explorer 重启后的托盘恢复（跳过 TSF）

- 根据用户澄清收窄范围：`style/display_tray_icon` 原属 Weasel 算法服务器托盘选项，本项目固定 host 托盘不需要该开关，不加入宿主或 UI 配置。仅实现 Explorer 重启后的恢复，不增加 IPC 样式或引擎字段。
- 托盘顶层隐藏窗口注册 `TaskbarCreated` 消息，窗口过程收到后只设置待恢复标志并投递独立 host 线程消息；主循环再使用当前完整 NOTIFYICONDATAW 重新注册，保留 HWND/uID、菜单回调、提示及当前方案中文/ASCII/部署图标。窗口过程不借用 runtime，避免右键菜单的嵌套消息循环重入；即使唤醒线程消息被菜单消费，独立待恢复标志仍由下一次 watchdog 处理。
- 将 Shell 注册状态与当前图标状态分离。注册失败不会导致主程序启动失败；已有图标 MODIFY 失败时转入待注册状态，watchdog 每秒重试，不依赖下一次输入或模式变化。ADD 失败时尝试 MODIFY，以同一 HWND/uID 协调重复广播或图标仍存在的情况；成功后停止无变化重试。资源生命周期和退出 DELETE 保持原行为，不重启 UI 或 Rime。
- 新增故障注入测试覆盖初次注册、当前图标/完整回调信息恢复、连续失败与无新输入重试、MODIFY 失败后重新 ADD、重复广播；原生测试仅注册消息并调用窗口过程、读取当前测试线程消息，验证延迟转发与唤醒消费后标志仍存在。没有终止或重启用户 Explorer，没有调用 Shell 通知 API 添加测试托盘图标，不能视为真实桌面恢复验收。
- 托盘气泡仍未实现，TSF 继续跳过。后续继续 schema/per-app 配置覆盖；真实 Explorer 重启后图标、右键菜单及部署状态恢复需桌面验收。
- 实际验证：全量串行库测试 **155 通过、0 失败、4 忽略**，两项 DLL 集成测试通过；无默认特性库测试 **142 通过、0 失败、4 忽略**；格式检查和 Release 主程序/无默认特性 UI 构建通过。导入检查确认 UI 不链接 `rime.dll`，两个 Release EXE 无动态 CRT 导入。

### 2026-12-24：第二十六批，字体别名和本地字体集（跳过 TSF）

- 相邻旧版 `WeaselUI/d2d.cpp` 使用系统 DirectWrite 字体/回退，未发现独立别名表或本地 font collection 加载入口。因此将本批入口明确标为 Rust 扩展：`backends.legacy.font_aliases` 映射单个字体族，`font_files` 列出本地字体文件，默认均为空。不假称兼容既有 YAML 同名字段。
- 别名忽略大小写和两端空白，可串联，解析后三个文字角色共用既有范围/修饰语义；未使用别名也校验循环、大小写重复、空名称及非法族表达式。别名不能携带 fallback 链或修饰，未知最终族仍按 DirectWrite 回退，不把系统族缺失误报为配置结构错误。
- 启动/热重载均以 UI 配置目录解析相对字体路径；使用 IDWriteFactory5 / FontSetBuilder1 构建进程私有 collection，不调用 GDI 字体注册或安装 API。本地族优先、同名系统族次之、系统 fallback 最后；CreateTextFormat 与范围 AddMapping 使用相同 collection，沿用测量得到的原生 layout 绘制。没有本地文件时不要求新接口，保持系统字体路径。
- 新资源全部构建成功后才替换 collection、清空格式缓存并更新样式；失败保留旧资源、缓存及样式。成功重载即使列表相同也重建；移除列表恢复系统字体，已有布局仍通过 COM 引用持有旧字体直到释放。配置加载不会隐式扫描字体目录或监视字体二进制，替换文件可能受 DirectWrite 句柄/缓存影响，建议改文件名再保存 TOML 或重启 UI。相同族/字重冲突交给 DirectWrite；未实现远程字体、WOFF 容器加载器或可变轴配置。
- 新增别名解析/所有角色/范围修饰/roundtrip/类型错误/循环校验、配置相对路径测试；扩充 UI 热重载拒绝用例。原生测试临时复制系统已有 Arial 文件（不打包或安装字体），通过 TextLayout.Draw 的 glyph run 获取 font face 和 loader，核对真正来源于中文路径的私有副本；覆盖主字体、fallback 字体、范围内外、中文/emoji 系统回退、横竖度量、坏文件/缺失文件保留、成功重建清缓存及移除恢复系统来源。新增仅用于测试 COM renderer 的 windows-core 显式开发依赖，沿用锁定版本。
- 未安装全局 hook 或做本地字体桌面视觉验收，未将原生来源检查写成六布局/DPI 验收。下一步推进 `display_tray_icon` 与 Explorer 重启后的托盘恢复；TSF 继续跳过。
- 实际验证：全量串行库测试 **151 通过、0 失败、4 忽略**，两项 DLL 集成测试通过；无默认特性库测试 **142 通过、0 失败、4 忽略**；格式检查及 Release 主程序/无默认特性 UI 构建通过。Clippy 完成，仅报告既有嵌套条件、测试模块位置和原生测试初始化警告。导入检查确认 UI 不链接 `rime.dll`，两个 Release EXE 无动态 CRT 导入。

### 2026-12-24：用户桌面验收反馈

- 用户确认配置监视验收成功、`vertical_right_to_left` 验收成功。
- 此反馈确认上述两项的实际桌面使用结果，不扩大为全部布局、DPI、异常配置或上翻组合已逐项验收。其余待验收项目继续保留。
- 建议下一批推进字体别名与本地 font collection；TSF 继续跳过。

### 2026-12-24：第二十五批，host 监视与 UI 配置热重载（跳过 TSF）

- 将已有 FileWatcher 接入 host 生命周期，读取已解析为配置目录相对路径的 watch_files，200ms 采样修改时间/长度。每秒主循环排空事件并合并 UI 配置变化，等待至少 300ms 后发送独立 ReloadConfig 控制指令；不在 worker 或键盘 hook 中加载配置。watch_files 只按启动配置建立，修改宿主配置/列表仍需重启；其他监视文件只记录日志，未自行增加重新部署行为。
- 两种 transport 增加有界单槽控制信号，与 model/revision 和意图分离；named pipe 收到信号沿用 UI 唤醒消息。协议版本升至 2，host/UI 必须成套更新。发送失败保留待发送状态，随后 watchdog 再试；UI 重启时仍会自行读取当前配置。
- UI 消息循环收到指令后读取自身 EXE 旁的 TOML，全部解析/校验成功才替换样式、清除本地 hover/待截图任务并标记 dirty，沿用当前 model/revision 重绘。语法、未知字段、不支持的后端或临时缺失文件均保留旧样式并记录错误；修正保存后再次重载。渲染失败沿用现有 dirty 重试机制，不宣称图形资源错误时回滚样式。
- 示例默认监视宿主/UI 两份配置。新增 local 信号合并/断线测试、真实 named pipe 同 revision 控制信号与跨进程握手验证、UI 样式变化/model 保持及非法/缺失文件保留验证。桌面保存后重绘、实际 DPI/主题切换仍待验收，TSF 继续跳过。
- 实际验证：全量串行库测试 **148 通过、0 失败、4 忽略**，两项 DLL 集成测试通过；无默认特性库测试 **139 通过、0 失败、4 忽略**；格式检查和 Release 主程序/无默认特性 UI 构建通过。下一步回到字体别名/本地字体集迁移，桌面热重载单独验收。

### 2026-12-24：第二十四批，点击截图（跳过 TSF）

- 对照 `OnLeftClickDown` / `_CaptureRect`，接入 `style.click_to_capture`，默认 false。有候选时，点击当前高亮行截取该行最终可见命中范围；其他候选、页按钮或面板空白截取整个窗口，之后继续既有选择/翻页行为。窗口外或纯 AUX/状态提示不截图。截图是额外操作，不将旧版点击选择触发时机一并改为抬起。
- backend 只提供本地截图矩形，平台将截图矩形、窗口 origin、model revision、已呈现帧序号与原点击动作放入单槽延迟消息。鼠标 hook 不进行 GDI 或剪贴板操作；UI 消息循环先检查 dirty、revision、帧序号与 origin，再截图并发送原动作，过期任务直接丢弃。帧序号防止同一 model 的主题或本地 hover 重绘后误用旧几何。等待中新增截图点击会放行到 UI 消费路径但不替换原任务；不保证连续多次点击逐次截图。鼠标按下/抬起拦截仍配对。
- 原生截图使用屏幕 DC、兼容位图和 BitBlt（含 CAPTUREBLT），准备图像成功后才打开/清空剪贴板，以 CF_BITMAP 交给 Windows；失败路径释放 GDI 资源，成功后移交位图所有权。剪贴板忙或写入失败会记录日志但继续选择/翻页。写入失败发生在清空之后时，旧剪贴板内容无法恢复，不宣称事务回滚。
- 与旧版差异：整窗包含当前 Rust 阴影留白，未迁移旧版透明阴影下的裁边公式；屏幕截图包含合成背景，不是透明 PNG。截图已呈现屏幕而非重新绘制，实际 DirectComposition 桌面截图/粘贴效果待验收。未引入 IPC 样式字段或引擎截图请求；TSF/inline preedit 继续跳过。
- 新增显式布尔配置/roundtrip/非法类型、六布局/100/150/200% DPI/负坐标/高亮行与整窗目标/窗口外和提示过滤/点击动作保持、物理边界向外取整，以及原生 GDI 离屏黑白图案裁剪像素测试；自动化不读写用户剪贴板，不抓取用户桌面内容。下一步继续字体别名/本地字体集、托盘恢复及配置覆盖；桌面交互验收仍单列保留。
- 实际验证：全量串行库测试 **146 通过、0 失败、4 忽略**，两项 DLL 集成测试通过；无默认特性库测试 **137 通过、0 失败、4 忽略**；格式检查通过。Clippy 完成，保留现有嵌套条件、测试模块位置及此前原生测试初始化/多余 update 警告。Release 主程序及无默认特性 UI 构建成功；导入检查确认 UI 不链接 `rime.dll`、EXE/DLL 无动态 CRT 导入。

### 2026-12-24：第二十三批，普通竖排角色左右排列（跳过 TSF）

- 对照 `VerticalLayout.cpp` 的 `vertical_right_to_left` 分支，新增同名布尔配置，默认 false，支持 `vertical` 和 `vertical+fullscreen`。从左到右放置注释、正文和序号，正文/序号以最终整行内右边界对齐，注释在左侧保留标记槽位；角色间距使用 `spacing` / `hilite_spacing` 的较大值，避免原有 padding 避让被缩小。区别于旧版直接采用 spacing，属于当前几何规则的保守兼容，未宣称逐像素一致。
- 仅改候选各段的 x 坐标，文字与 glyph layout、自然 Bidi、选区、编码/AUX、状态图标、页按钮、引擎高亮与 model 不变。候选内文字段仍按原角色生成，零字号序号/注释和透明注释继续不占空间；高亮和命中保持整行。标记仍在左侧，与注释之间保留原标记槽位，避免旧版直接左移注释时可能产生的重叠。
- 与 `vertical_auto_reverse` 同时启用时，先按最终行宽放置角色，再整块反向放置行；与 `vertical_text_left_to_right` 的竖写列方向独立。横排、竖排文字及其全屏布局不应用此规则。超出配置/工作区宽度时仍可能裁切或角色空间不足，未新增自动省略。
- 新增配置默认/类型校验/roundtrip/方向独立性和布局测试，覆盖普通竖排与全屏、上翻组合、序号隐藏、注释缺失、多条不同长度、文字/命中/编码几何不变，以及其他四种布局不受影响。原生 DirectWrite 上翻测试同时启用角色反向、序号和注释，核对文字段/光标原生几何。未安装全局 hook 或进行桌面视觉验收；TSF 继续跳过。下一步推进 `click_to_capture`，再处理字体别名/本地字体集、托盘恢复与配置覆盖。
- 实际验证：全量串行库测试 **142 通过、0 失败、4 忽略**，两项 DLL 集成测试通过；无默认特性库测试 **133 通过、0 失败、4 忽略**；格式检查、Release 主程序与无默认特性 UI 构建通过。

### 2026-12-24：第二十二批，上翻窗反向排列（跳过 TSF）

- 对照 `_Reposition`、`_UpdateOffsetY`、`_HandleMousePageEvent`，接入 `style.vertical_auto_reverse`（默认 false），仅普通非全屏 `vertical` 生效。backend 用正常帧（含阴影留白）物理高度与工作区下边界判断是否上翻，采用与原生窗口放置共用的 `flips_above`；触发时再做一次反向布局。横排、竖排文字、三种全屏及无候选提示不启用。
- 按各段真实高度反向放置整个候选行、编码与 AUX 块，不镜像字形或翻转单条内部多行顺序。背景、边框、阴影、标记、选区、静态光标、状态图标、页按钮与命中区同步平移；候选索引和 model/revision 不变。逐项滚轮按视觉方向反转，直接翻页和页按钮保持引擎方向。
- 当前采用 Rust 的每帧放置判定，不迁移旧版 sticky 上翻记忆、6px 偏移和阴影特定定位补偿；同时有 preedit/AUX 时分别作为块反向排列，不宣称逐像素复刻旧版偏移公式。上翻帧增加一次文字测量/布局；极端字体外伸可影响最终留白和临界边界，需桌面复核。`vertical_right_to_left` 是候选内角色左右排列，仍未迁移，不与上翻反向混用。
- 新增配置默认/类型校验、六布局启用边界、100/150/200% DPI 与负屏幕位置命中、上下放置切换、滚轮两模式、不同候选高度、页按钮/文字块对齐和原生 DirectWrite 光标/文字几何测试。未安装全局 hook 做桌面验收，TSF/inline preedit 继续跳过。下一步推进 `vertical_right_to_left` 和 `click_to_capture`。
- 实际验证：全量串行库测试 **140 通过、0 失败、4 忽略**，两项 DLL 集成测试通过；无默认特性库测试 **131 通过、0 失败、4 忽略**；格式检查、Release 主程序及无默认特性 UI 构建通过。首次新增原生测试对 caret 高度小于行框的假设失败，已改为比较布局重建后的局部 caret 几何，最终复跑通过；未据此修改现有光标绘制。

### 2026-12-24：第二十一批，本地半高亮（跳过 TSF）

- 对照 `_DrawCandidates` / `OnMouseMove`，支持 `hover_type = "semi_hilite"`。悬停非当前引擎高亮候选时，在普通候选背景之前绘制高亮背景的半 alpha，并以半 alpha 高亮阴影替换该候选的普通阴影；普通文字、边框和引擎标记保持原状态。alpha 用整数除二，与旧版半透明处理方向一致。旧版 hover 调用的 border 参数为 0，因此不额外画 hover 边框。
- 本地 hover 只保存在 legacy backend，通过临时样式传给布局，不改引擎上下文、revision 或 IPC。新增 `UiBackend::take_repaint_request` 默认接口，让 controller 标记 dirty；移动事件处理后由 UI 消息循环调用 `flush_ui`。本地重绘走已有失败保留 dirty 和禁止陈旧命中路径，不在鼠标 hook 中绘制。其他 backend 不必实现该可选接口。
- 移出候选、移到当前高亮候选、上下文改变或窗口隐藏时清除本地 hover；相同坐标不重复重绘。位置和主题刷新保留当前局部状态；未按静止鼠标坐标重新命中已移动的窗口，后续鼠标移动时再判断。候选普通背景不透明时会遮住半高亮背景，这是旧版绘制顺序，不宣称始终有可见差异。
- 新增两项测试，覆盖六布局、双向列序、负坐标/150% DPI、本地重绘不发送意图、不改变 model/revision、dirty 时动作禁用、重复移动、退出与内容变化清除，以及半 alpha/普通背景先后顺序、阴影替换、文字及命中区不变；扩展配置测试接受 `semi_hilite`，继续拒绝错误拼写 `semi_light`。全量串行库测试 **136 通过、0 失败、4 忽略**，两项真实 DLL 集成测试通过。
- 无默认特性库测试 **127 通过、0 失败、4 忽略**，格式检查与 `scripts/build.ps1 -Release` 通过。
- 未做桌面视觉或原生 hook 验收；透明与不透明主题、阴影开销、连续移动和候选位置变化仍需复核。下一步推进反向排列与滚轮方向联动，其后处理 `click_to_capture`、字体别名/本地字体集、托盘恢复及配置覆盖等。TSF/inline preedit 按用户要求继续跳过。

### 2026-12-24：第二十批，悬停设置引擎高亮（跳过 TSF）

- 对照 `WeaselPanel::OnMouseMove`，实现 `hover_type` 的 `none`（默认）与 `hilite`。鼠标在非当前高亮候选上移动时发送 `HighlightCandidate(index)`，宿主沿用 revision 检查，引擎先验证当前页索引再调用 `highlight_candidate_on_current_page`，不执行候选选择或获取 commit。`semi_hilite` 的本地半高亮仍未实现，明确拒绝该值，不用引擎高亮代替它。
- 平台新增 `PointerEvent::Move`。全局鼠标 hook 只保存最新坐标、投递线程消息并放行移动，不在回调中调用引擎或绘制；已有待处理消息时合并坐标，消息投递失败清空槽位。UI 消息循环交由 session/backend 命中，继续使用实际窗口位置、DPI 和裁切后的候选区域。移动不被拦截，不改变鼠标按下/抬起配对处理。
- backend 忽略相同屏幕坐标，模型刷新后也保留坐标，防止静止鼠标抢回键盘高亮；隐藏时清除坐标和命中。翻页按钮、阴影、候选外区域不产生悬停意图。连续不同坐标仍可能在收到新模型前生成多个意图，宿主会拒绝过期 revision；未实现动作确认或自动重发。
- 新增配置默认值、模式校验与 roundtrip，以及六布局/负坐标/150% DPI 的悬停、重复坐标、已高亮候选、离开和隐藏后命中测试。扩展真实 DLL 集成测试，验证直接设置高亮不翻页、不 commit、非法索引不执行以及过期悬停意图被拒绝。`scripts/test.ps1 --all-targets --quiet -- --test-threads=1`：库 **134 通过、0 失败、4 忽略**，两项 DLL 集成测试通过；Release 主程序和无默认特性 UI 构建成功。
- 无默认特性库测试 **125 通过、0 失败、4 忽略**，格式检查通过。未安装全局 hook 做桌面验收；原生事件合并、快速移动、候选重排和跨屏 DPI 的实际行为待复核。样式仍仅位于 UI 配置，不进入引擎 model。下一步迁移 `semi_hilite` 本地绘制和反向排列，TSF/inline preedit 继续跳过。

### 2026-12-24：第十九批，翻页指示器（跳过 TSF）

- 对照 `StandardLayout::_CalcPageIndicator`、`VerticalLayout` / `HorizontalLayout` 的页头位置、`WeaselPanel::_DrawPreedit` 的禁用色和页按钮命中，接入 `prevpage_color` / `nextpage_color`。两色默认透明，要求同时 alpha 非零，且候选与编码或 AUX 文本同时存在时显示；纯图标提示无箭头。箭头使用正文字体及字号，每次布局试算分别测量两个字形，绘制复用各自的 DirectWrite 布局。
- 横写布局（包括普通竖排候选）在首个文本块右侧预留间距并垂直居中，竖排文字布局在首个文本块下方预留并水平居中。页头沿自然内容尾沿对齐，避让状态图标，并随竖写 RTL 变换；面板阴影留白与外伸保护一起平移按钮和点击区域。当前只有首个文本块计入页头；辅助文本单独显示且存在候选时也可显示。被面板裁掉的按钮删除点击区，禁用侧保留 `text_color` 绘制且不命中。
- 点击复用 `ScrollCandidates`，直接调用 librime `change_page`；不受 `paging_on_scroll` 影响，不改变现有候选索引或 `UiModel`。新增 frame 级页命中，与候选命中分开；仅 UI 持有样式和几何，不入 IPC model。首末页状态来自引擎 `page_no` / `is_last_page`，末页未知（`total_pages = 0`）时下一页仍启用，与旧版 `is_last_page` 行为一致。
- 配置新增颜色格式/透明色/roundtrip 和非法颜色测试（包含深浅主题解析）；布局覆盖六种布局、左右列序、换列、首末页、末页未知、禁用颜色、无编码/AUX/候选、辅助文本单独显示、阴影留白、候选/图标避让、太窄裁切去除点击区；指针覆盖负屏幕坐标、100/150/200% DPI、Local 通道投递意图及原 model revision 保留。过期意图拒绝由既有真实 DLL 集成测试验证。原生 DirectWrite 测试核对六布局 `<` / `>` 字形布局复用、重建一致性和点击几何。
- 实际验证：`scripts/test.ps1 --all-targets --quiet -- --test-threads=1` 库测试 **132 通过、0 失败、4 忽略**，现有 `notifications` 和 `candidate_navigation` 两项 DLL 集成测试通过；`cargo.exe test --no-default-features --lib --quiet -- --test-threads=1` **123 通过、0 失败、4 忽略**。新增 6 项库测试（配置、布局、指针与原生度量）。
- `scripts/build.ps1 -Release`、格式检查和 Clippy 完成，Clippy 仅保留既有嵌套条件和测试模块位置警告。`llvm-readobj` 确认主图标组 101、UI 无 `rime.dll` 导入、EXE/DLL 无动态 CRT 导入。未进行桌面视觉、鼠标事件、跨屏按钮点击或配色验收。下一步继续 hover indicators、反向排列与 `hover_type` / `click_to_capture`。


### 2026-12-24：第十八批，候选标记与滚轮导航（跳过 TSF）

- 对照 `_CalcMarkMetrics`、`WeaselPanel::_DrawCandidates` 和 `_HandleMousePageEvent`，接入 `style.mark_text` 与主题 `hilited_mark_color`。颜色默认透明，不显示也不占位；空标记测量 `|` 后计算至少 6 DIP 厚度的短条，非空标记使用正文字体与实际 DirectWrite 度量。每个候选预留槽位，仅当前高亮项绘制，越界高亮不绘制。横写置左、竖写置顶，随全屏字号、左右列序、换列、阴影留白和字形边缘保护一起变换。
- 修正旧有滚轮始终模拟 PageUp/PageDown 的行为：`paging_on_scroll` 默认 false，UI 发语义 `MoveCandidate`，宿主页内调用 librime `highlight_candidate_on_current_page`，页边界用上下键交给方案处理；true 继续发送 `ScrollCandidates`，但实际调用 `change_page`。UI 样式未进入引擎或 model。新增动作沿用 revision 检查；主程序/UI 必须配套更新，协议版本协商仍未实现。
- 新增配置默认值、颜色格式/透明色、类型错误、roundtrip，六布局与双向列序/换列下的标记槽位和高亮切换稳定性、非法索引、纯 AUX 无标记，以及负屏幕坐标/150% DPI 命中与意图 revision 测试。原生 DirectWrite 测试覆盖六布局文字标记的度量对象复用与重建一致性。新集成测试在独立临时词典/方案和真实 DLL 上验证页内高亮、上下边界跨页、直接翻页、不产生 commit 及过期意图拒绝，不使用用户数据或全局 hook。
- 限制：未进行桌面视觉/交互验收；短条未迁移旧版动画缩放，仍受极大圆角和工作区裁切影响；非空标记不做内部折行。反向排列尚未迁移，不实现其滚轮方向反转。滚轮按每个非零事件移动一次，未新增高精度余量累积。hover indicators、click_to_capture 仍明确不接受 active 配置；TSF/inline preedit 按用户要求跳过。
- 实际验证：`scripts/test.ps1 --all-targets --quiet -- --test-threads=1` 库测试 **126 通过、0 失败、4 忽略**，两项独立 DLL 集成测试均通过；`cargo.exe test --no-default-features --lib --quiet -- --test-threads=1` **117 通过、0 失败、4 忽略**。新增 4 项库回归及 1 项真实 DLL 集成测试。一次默认并发全量运行在既有 `closing_job_kills_assigned_child` 挂起，已终止本轮测试进程；串行复跑通过，未修改该测试或声称已解决并发挂起。
- `cargo.exe fmt --all -- --check`、Clippy 和 `scripts/build.ps1 -Release` 完成；Clippy 仅保留既有 build.rs 嵌套条件和测试模块位置警告。`llvm-readobj` 确认主图标组 101、UI 无 `rime.dll` 导入，EXE/DLL 无动态 CRT 导入。下一步继续 hover/page indicators 与反向排列；桌面需复核标记与高亮圆角/阴影组合、连续滚轮和跨屏 DPI。

### 2026-12-23：第十七批，阴影

- 对照原版 `D2D::FillGeometry`、`WeaselPanel::_HighlightRect` 和 `_UpdateUIStyleColor`，接入 `style.layout.shadow_radius` / `shadow_offset_x` / `shadow_offset_y`，以及主题的 `shadow_color`、`hilited_shadow_color`、`candidate_shadow_color`、`hilited_candidate_shadow_color`。半径取绝对值，0 关闭；Rust 对标准差及偏移绝对值限制为 256 DIP。颜色缺省透明，保留已有颜色格式和暗色方案解析。
- 每个阴影按对象局部边界创建离屏位图，透明留白取三倍标准差，用同一圆角或 Bézier 轮廓生成源图，再通过 D2D GaussianBlur 的输出图像绘制；资源在本次命令后释放，无跨帧位图缓存。面板阴影位于面板背景下方；候选和选区阴影统一在面板填充之后、所有文字和内部填充之前，防止后续阴影覆盖相邻文字。
- 普通窗口在最终显示帧预留透明边缘，同步平移所有绘制命令和候选命中框；候选可点击尺寸不变，阴影不参与全屏字号试算。全屏无额外工作区留白；普通窗口也受显示器工作区限制，空间不足时裁切阴影。RTL 列序只镜像阴影源几何，偏移仍按物理屏幕左右方向解释。
- 原生离屏测试覆盖圆弧/Bézier 两种轮廓、100/150/200% DPI、正负偏移；回读像素验证源轮廓外扩散、预乘 alpha 和阴影重心。六布局回归验证留白、整行阴影与命中框对齐、绘制顺序及半径 0 无效果。桌面视觉、连续输入开销、设备丢失和极大半径场景仍待验收。
- 本批验证：完整目标库测试 **122 通过、0 失败、4 忽略**，另有 **1 项集成测试通过**；无默认特性库测试 **113 通过、0 失败、4 忽略**；新增配置、六布局和原生像素回读共 3 项测试。格式检查和 Release 构建通过；Clippy 只有既有警告。确认主图标组 101、UI 无 `rime.dll` 依赖、EXE/DLL 无动态 CRT 导入。下一批推进 hover/mark/page indicators。

### 2026-12-23：第十四批，字体修饰、文字抗锯齿和序号格式

- 对照 `D2D::ParseFontFace`、`GetOrCreateTextFormat` 和 `_UpdateUIStyle`，解析三种角色各自的字重、字形、宽度和 Unicode 范围。修饰不占用范围参数，参与格式缓存键。首字体限制范围时，按原版使用占位字体名，让范围外文字继续按映射顺序回退。空序号/注释字体继承完整正文字体链。对应字号为 0 时，不生成文字段、不占间距、不参与列对齐，全屏试算保持为 0。
- `label.rs` 在读取样式时解析旧版 `swprintf_s` 单个宽字符串参数所需的格式子集。宽度/精度按 UTF-16 单元计算，输出最多 127 单元并保留前后缀，截断时不拆代理对。多占位符、动态宽度、非字符串参数和非法格式明确报错。相关配置、解析结果和绘制状态均留在 UI 内。
- 通过 `Frame` 传递 `antialias_mode`。本机离屏实测直接调用 `SetTextAntialiasMode` 后可能仍读回默认值，已有 `OUTLINE` 渲染参数与 ClearType 组合会导致 `EndDraw` 报参数错误。显式切换时若上下文保留原模式或带有自定义参数，使用绘制状态块恢复所需模式，交给 D2D 选择兼容的文字渲染参数。旧版枚举占位值 `force_dword` 无有效绘制含义，配置不接受。
- 实际验证：`cargo.exe fmt --all -- --check` 通过；`scripts/test.ps1 --all-targets --quiet` 库测试 **109 通过、0 失败、4 忽略**，另有 **1 项集成测试通过**；`--no-default-features --lib --quiet` **100 通过、0 失败、4 忽略**。新增 9 项回归，覆盖角色继承与别名、格式安全、六布局零字号、修饰传递、原生字体格式及首字体范围。四种抗锯齿模式在预乘 alpha 位图上离屏绘制并回读像素，确认无抗锯齿和灰度模式的边缘差异。Clippy 完成，仍有 `build.rs` 嵌套条件和测试模块位置警告。
- `scripts/build.ps1 -Release` 成功。`llvm-readobj` 确认主图标组 ID 101，UI 无 `rime.dll` 依赖，两个 EXE 和配套 DLL 无动态 CRT 导入。
- **未进行桌面视觉和交互验收**。字体实际字重、斜体和宽度受已安装字体影响；半透明背景上的 ClearType 色边、斜体外伸、跨屏文字清晰度需桌面复核。下一步对照 `_RimeGetColor` 和配色加载逻辑迁移 `color_format`、透明色、颜色继承和深浅色主题。

### 2026-12-23：第十五批，颜色格式、透明色和暗色主题

- 对照 `_RimeGetColor` / `_UpdateUIStyleColor`，主题现在支持 `color_format = "abgr" | "argb" | "rgba"`，默认仍是旧版 ABGR 顺序；整数和字符串均按主题的格式解释。字符串支持 `#`、`0x`、`0X` 以及 3/4/6/8 位十六进制，能够明确表达 `alpha=0`。整数仍不能区分前导零，透明色应使用带 alpha 的字符串。
- 迁移候选普通背景、普通/高亮候选边框，以及候选文字、序号、注释的 fallback：候选文字继承正文，序号继承候选文字或由候选文字与候选背景混合得到，注释继承序号，高亮角色按同样关系处理。完全透明的注释不再保留注释列空间；透明候选装饰不会创建可见笔刷。
- 新增 `style.color_scheme_dark`。UI 进程读取 `AppsUseLightTheme`，通过窗口子类接收同步或异步 `WM_SETTINGCHANGE`，再投递线程消息触发当前 model 重绘。窗口回调内不读取配置、不执行渲染，不借用 session。重绘保留 host revision 和候选动作索引；缺少暗色方案时继续使用普通方案。样式和颜色仍然只存在 UI 进程，IPC model 未增加字段。
- 自动化验证：新增 9 项回归，覆盖颜色格式、透明色、混合与序列化、角色继承、六布局装饰/透明注释、暗色主题解析、注册表读取、真实窗口同步通知，以及不改变 model/revision 的主题重绘。完整目标测试 **118 通过、0 失败、4 忽略**，另有 **1 项集成测试通过**；无默认特性库测试 **109 通过、0 失败、4 忽略**。格式检查通过，Clippy 仅保留既有警告。`scripts/build.ps1 -Release` 成功；主图标组 ID 101，UI 无 `rime.dll` 依赖，EXE/DLL 无动态 CRT 导入。
- **未进行桌面视觉和交互验收**：系统设置界面实际切换、透明窗口与彩色 Emoji、候选边框及多屏 DPI 的组合效果仍需复核。未声称完整迁移所有颜色角色：阴影、hover/mark/page indicators 的字段和呈现保留到后续批次，不接受尚未实现的 active 配置。下一批继续阴影、圆角组合及候选视觉效果。

### 2026-12-23：第十六批，连续曲率圆角

- `layout.corner_style = "circular" | "continuous"` 已接入。默认保持旧版圆弧；`continuous` 使用与矩形同边界的四段三次 Bézier 轮廓，控制点让直边到弯角的曲率逐渐进入，背景、候选背景和边框共享同一轮廓。半径会限制在矩形短边的一半。
- 这可以实现接近 macOS 的连续圆角观感，但 macOS 的具体曲线参数是平台实现细节，Rust 版本只保证几何性质和视觉方向，不宣称逐像素一致。透明背景、边框和 DirectComposition 预乘 alpha 仍沿用当前路径。
- 已加入配置解析回归；完整目标测试 **119 通过、0 失败、4 忽略**，无默认特性库测试 **110 通过、0 失败、4 忽略**，legacy UI 测试 **71 通过、0 失败**，Release 构建成功。桌面实际观感、不同 DPI、极小候选矩形和阴影仍待验收；阴影将在下一步沿同一几何轮廓接入。

### 2026-12-23：第十三批，普通竖排和竖写的自动对齐

- 对照旧版 `VerticalLayout.cpp`、`VHorizontalLayout.cpp` 的角色对齐、注释列和换列规则。`vertical` 和 `vertical+fullscreen` 复用横写行高及首行基线，每条候选独占一行，保留整行高亮、命中和注释列。`vertical_text` 和 `vertical_text+fullscreen` 单列宽度为 `ceil(1.30 × S)`，中心线取列宽的一半，`S` 为字号（DIP）。三种全屏仍按试算字号计算。
- 本机独立 DirectWrite 竖写测量：四组回退链、10/12/14/16/20/24 pt、两种列序、12 组常用文本共 576 项。列宽系数从 1.25 调至 1.30 后，左右外伸从 102 项降为 48 项，剩余均为家庭组合 Emoji，最大 2.27 DIP。采用 1.30 以兼顾紧凑度和字形空间。外伸表示超出文字框，实际裁切取决于相邻留白和面板边界。
- 自动模式预留序号、正文和注释字号所需的空间，空 `label_format` 排除序号。竖写按列序把物理左右外伸换算为列前、列后留白，保护编码、AUX 和候选之间的间距。保留 `vertical_text_with_wrap`、列尾补齐及多列自然间距。显式行距保留 `align_type`。没有新增配置项或 IPC 字段。
- 实际验证：`cargo.exe fmt --all -- --check` 通过；`scripts/test.ps1 --all-targets --quiet` 库测试 **100 通过、0 失败、4 忽略**，另有 **1 项集成测试通过**；`--no-default-features --lib --quiet` **91 通过、0 失败、4 忽略**。新增普通竖排首行基线、竖写居中及双向外伸避让测试；扩展无窗口 DirectWrite 字体回退、标点、硬换行与软折行、显式间距和模拟 100/125/150/200% DPI 点击测试。Clippy 完成，仍有原有 `build.rs` 嵌套条件和测试模块位置警告。
- `scripts/build.ps1 -Release` 成功。`llvm-readobj` 确认主图标组 ID 101、UI 不链接 `rime.dll`，两个 EXE 和配套 DLL 无动态 CRT 导入。
- **未进行桌面视觉和交互验收**。不同字号、换行换列或超出留白的特殊字形仍可能改变尺寸，工作区不足时仍可能裁切。下一步桌面复核左右列序的标点旋转、组合 Emoji、跨屏 DPI、全屏连续输入与点选，再推进 label 格式和透明色。

### 2026-12-23：第十二批，横排行高、基线和字形外伸

- 对照旧版 `RimeWithToy.cpp::_UpdateUIStyle`、`WeaselUI/d2d.cpp` 和 [Weasel PR #1999](https://github.com/rime/weasel/pull/1999/files) 的 `950b46e`。配置只在 UI 生效。自动模式以字号 `S`（DIP）计算单行高度 `ceil(1.25 × S)`、基线 `0.96 × S`。比例来自本机字体样本测量，区别于 PR 的 `1.2` 与取整基线。编码、AUX 及候选分段按实际行数决定行距；换行符和软折行均保留自然多行间距。
- 横排先分行再确定每行基线上下的最大空间。自动模式为可见序号、正文和注释字号预留空间，注释临时消失不压缩行高；多行内容以首行对齐。显式模式保留各角色独立对齐。工作区大小、全屏试算字号、行数变化仍会影响布局。
- `TextMetrics` 分开记录尺寸、首行基线、行数和四边外伸。最终帧直接持有对应 `IDWriteTextLayout`，光标与绘制共用该对象，折行和全屏试算被淘汰的对象随帧或文字段释放。没有跨帧文本缓存，IPC 和宿主未改动。
- 横排编码、AUX、候选行间先利用已有留白避让外伸。面板边缘在边距不足时按实际外伸补空间，同步移动文字、高亮、图标和命中框；全屏将越界反馈给字号试算。命中框不因字形外伸额外扩大。
- 实际验证：`cargo.exe fmt --all -- --check` 通过；`scripts/test.ps1 --all-targets --quiet` 库测试 **97 通过、0 失败、4 忽略**，另有 **1 项集成测试通过**；`--no-default-features --lib --quiet` **88 通过、0 失败、4 忽略**。新增 11 项回归，包含 Windows 无窗口 DirectWrite 四组回退链、混排及注释显隐、自然和显式多行间距、双向竖排半行基线、零边距组合附加符号/藏文/缅甸文，以及模拟 100/125/150/200% DPI 命中。Clippy 完成，仍有 `build.rs` 嵌套条件和测试模块位置警告。
- `scripts/build.ps1 -Release` 成功，`llvm-readobj` 确认主图标组 ID 101、UI 不链接 `rime.dll`，两个 EXE 及配套 DLL 无动态 CRT 导入。
- **未进行桌面视觉和交互验收**。面板保护受工作区与配置上限约束；同一段落内的各行仍由 DirectWrite 排版，极端组合符号、过小的显式行距可能重叠。下一步桌面复核跨屏、候选翻页时的基线和高度、边缘裁切、全屏响应和点击，再补 label 格式与透明色语义。

### 2026-12-23：第十一批，单条文字折行与全屏自动字号

- 对照 `WeaselUI/d2d.cpp` 的 `InitFontFormats`、`GetTextSize` 和 `StandardLayout.cpp`，将编码及 AUX 的 `CHARACTER`、序号/候选/注释的 `WHOLE_WORD` 接到 DirectWrite。保留配置中 0 表示关闭内部折行的语义，工作区单独限制面板和候选排列。长文本按面板可用空间扣除边距、边框、图标与间距，短段先保留自然尺寸，其余段共享余额。注释列空间不足时允许该行注释左移。
- 显示列表用 `TextFlow` 记录方向、列序、折行规则和测量时的行长限制。重建绘制布局时复用同一限制，光标在该布局上定位。竖排文字内部多列也遵循 `vertical_text_left_to_right`。测量与绘制依旧完全由 UI 负责，未新增配置字段或 IPC 样式。
- 对照 `FullScreenLayout::AdjustFontPoint`，三种全屏按未裁切的内容尺寸试算。初始步长 32 pt，增减方向改变时反向减半；内容放得下，且宽或高超过工作区相应尺寸的 31/32 时停止。各角色从原始字号加同一偏移，最小 1 pt。为避免在极端配置下反复计算，每帧至多试算 32 次，保留能放下的结果，字体格式缓存最多 128 项。只提交最终帧和对应命中区。纯图标提示跳过自动字号。全屏候选之间仍沿用 Rust 的工作区换行/换列，未逐像素复刻旧版。
- 实际验证：`cargo.exe fmt --all -- --check` 通过；`scripts/test.ps1 --all-targets --quiet` 库测试 **86 通过、0 失败、4 忽略**，另有 **1 项集成测试通过**；`--no-default-features --lib --quiet` **77 通过、0 失败、4 忽略**。Windows 无窗口 DirectWrite 测试验证长编码、多行中文候选、横向和双向竖排、绘制布局重建后的度量和光标。布局测试覆盖图标和分段留空、零上限、全屏放大/缩小、最小字号、150% DPI 负坐标点击。Clippy 完成，仍有 `build.rs` 嵌套条件和测试模块位置警告。
- `scripts/build.ps1 -Release` 成功。`llvm-readobj` 确认主图标组 ID 101、UI 不链接 `rime.dll`、两个 EXE 及配套 DLL 无动态 CRT 导入。
- **未进行桌面视觉和交互验收**。整词模式遇到无断词位置的长单词、所有行列或最小字号仍超过工作区时可能裁切；未实现自动省略和字形外伸补偿。下一步对照旧版迁移 `baseline` / `linespacing` 与字形外伸处理，桌面复核全屏连续输入时的字号变化、响应速度及跨屏命中。

### 2026-12-23：第十批，竖排文字换列与长候选缩写

- 对照 `VHorizontalLayout::DoLayoutWithWrap`，先测量每条候选的序号、正文和注释，再按整条高度分列。刚好放得下时留在本列。每列按最宽的文字段对齐，支持 `align_type` 和两种列序；列尾候选的高亮与命中区延伸到共同底边。裁切命中区时保留完全可见的原始尺寸，避免浮点加减造成高亮框与命中框偏差。普通竖排也复用已测量的文字宽度计算注释列。
- `vertical_text_with_wrap` 默认关闭。开启后普通竖排文字取配置上限与工作区高度的较小值，包含边框和上下边距；配置 0 使用工作区高度。旧版全屏清除高度限制并调整字号，目前 Rust 全屏按工作区高度换列并居中，尚未自动调整字号。
- 对照 `UI::Update`，`candidate_abbreviate_length` 取整数绝对值 N；超过 N 个 UTF-16 单元的正文显示前 N−1 个单元、三个英文句点和末字，0 关闭。前缀若切到代理对就回退到完整字符，末字也保留完整 Unicode 标量；没有按字素簇保护组合字符。仅影响 UI 度量和显示，未改动宿主、引擎或 IPC。
- 实际验证：`cargo.exe fmt --all -- --check` 通过；`scripts/test.ps1 --all-targets --quiet` 库测试 **81 通过、0 失败、4 忽略**，另有 **1 项集成测试通过**；`--no-default-features --lib --quiet` **72 通过、0 失败、4 忽略**。覆盖临界高度、混合字号、列尾补齐、超高首条、双向对齐、全屏、工作区上限、缩写与原文不变、150% DPI 负坐标点击与滚轮，以及无窗口原生 DirectWrite 度量。Clippy 完成，仍有类型复杂度、测试模块位置和 `build.rs` 嵌套条件警告。
- `scripts/build.ps1 -Release` 成功。`llvm-readobj` 确认主图标组 ID 101、UI 不链接 `rime.dll`、两个 EXE 及配套 DLL 无动态 CRT 导入。
- **未进行桌面视觉和交互验收**。单条候选过高、总列宽过宽仍可能被裁切。下一步对照旧版 `d2d.cpp` 的测量和折行方式，处理单条超长文字，再推进全屏自动字号；桌面复核跨屏换列、标点和列尾点选。

### 2026-12-23：第九批，AUX 状态图标与方案图标

- 通过 librime `schema_open` 读取 `schema/icon`（缺省时兼容 `schema/zhung_icon`）、`schema/ascii_icon`、`schema/full_icon`、`schema/half_icon`。相对 `.ico` 文件优先查找配置的用户数据目录，再查共享数据目录；也接受带盘符的本地绝对路径。限制：不支持 `..` 相对路径、UNC、设备路径或非 `.ico` 文件。已找到的图标解码失败时直接回退内置资源。
- 首次刷新、方案切换和全量维护重建 session 后，在宿主刷新消息中读取资源，避开键盘 hook。`UiModel.schema_icons` 只携带路径和资源版本；`context.auxiliary_kind` 传递提示语义，允许任意本地化标签。UI 自行处理显示模式、字体、布局和颜色。AUX 图标经过 Windows 图标解码、WIC 预乘 alpha 转换及 Direct2D 绘制；切换资源、DPI 或重建图形设备时清除位图缓存。
- 普通横向文字右侧或竖排文字下方放置 32 DIP 图标，按 `spacing` 留空、在另一轴居中；全屏文字提示隐藏图标。中英文显式纯图标模式单独显示，不画面板底色、边框或候选命中区。旧项目有无文字两种绘制路径，未找到独立的模式配置，因此新增 `ascii_tip_mode`。跟随鼠标时采用现有点锚定位和工作区约束，未复刻旧版的全部像素偏移。
- 托盘用中文/英文方案图标；AUX 按禁用或部署中、ASCII、全半角、中文的优先级选择图标。内置状态资源与旧版 `zh.ico`、`en.ico`、`full.ico`、`half.ico`、`reload.ico` 哈希一致。未改动用户方案。
- 实际验证：`cargo.exe fmt --all -- --check` 通过；`scripts/test.ps1 --all-targets` 库测试 **75 通过、0 失败、4 忽略**，另有 **1 项集成测试通过**；`--no-default-features --lib` **66 通过、0 失败、4 忽略**。真实 DLL 临时双方案验证中文路径、字段优先级、用户/共享目录、文件缺失、重新部署和切换后清除旧图标。无窗口 WIC 测试覆盖 32/48/64 像素、透明度、覆盖和坏文件回退；另有六布局、配置、鼠标锚点、命名管道测试。Clippy 保留既有复杂类型、测试模块位置、嵌套条件警告。
- `scripts/build.ps1 -Release` 成功，`llvm-readobj` 确认主图标组 ID 101、UI 不链接 `rime.dll`、两 EXE 和配套 DLL 无动态 CRT 导入。
- **未进行桌面视觉和交互验收**。下一步：现场核对托盘、图文或纯图标切换、自定义图标的透明边缘和跨屏定位，继续移植竖排文字换列与长文本处理。

### 2026-12-23：第八批，接通真实选项与部署 AUX 通知

- 第七批只接通了绘制。宿主此前没有注册通知回调，因此真实按键切换 `ascii_mode`、全半角和标点时，`context.auxiliary` 始终为空。
- 引擎在启动选项应用后注册通知，跳过初始化噪声。回调记录当前 session 的 `option` 变化和维护线程的 `deploy` 结果，宿主线程再调用 `get_state_label`。一次更新最多保留最近 16 项变化，取最后一个有显示文字的选项。`!name` 表示关闭；缺少状态名时仅 `ascii_mode` 回退到中英文提示。`property` 和无标签的其他开关不生成提示。
- 宿主将通知转成 `UiModel.context.auxiliary`。空更新和按键释放不延长倒计时；新提示替换旧提示并重新计时；组字、候选或引擎自带辅助文字优先。线程定时器到期时重新检查截止时间并发布新快照，防止旧计时消息清空新编码。UI 协议、字体和配色配置边界保持不变。
- 手动重新部署启动后显示“正在部署”，等 `finalize` 回收维护线程后解除回调，在新 session 注册并读取全量维护的成功或失败通知。没有结果时不推断成功。启动时的快速维护不弹提示。
- 对照三个旧布局的 `if (candidates_count)`，独立 AUX/编码不套用候选最小尺寸，也不附加方案名。空快照直接清空命中并隐藏窗口。修复第七批静态光标分支会漏绘所包文字的问题：`Text` 自带可选段内光标，先画字，再用同一 DirectWrite 布局定位光标。
- 实际验证：`cargo.exe fmt --all -- --check` 通过；`scripts/test.ps1 --all-targets` 库测试 **70 通过、0 失败、4 忽略**，另有 **1 项集成测试通过**；`--no-default-features --lib` **61 通过、0 失败、4 忽略**。`scripts/build.ps1 -Release` 成功。`llvm-readobj` 确认主程序图标组 ID 101，两个 EXE 与 `rime.dll` 无动态 CRT 导入，UI 未链接 `rime.dll`。Clippy 仍提示部分函数类型复杂、测试模块位置和 build.rs 嵌套条件。
- 验收范围：`tests/notifications.rs` 在临时目录创建独立方案，实际调用 `rime.dll` 处理左 Shift 按下/释放、中英文切换、全半角、全量维护和重建后的标点切换。不使用用户方案，不安装全局 hook。**尚未进行桌面视觉和交互验收**，实际计时、位置、DPI 和用户方案需现场检查。
- 下一步：桌面复核单按 Shift、连续切换、提示期间开始组字，以及 `soft_cursor = false` 时的文字和光标；继续对照旧版迁移状态图标、`ascii_tip_follow_cursor` 和竖排文字换列。

### 2026-12-23：第七批，软光标 padding 避让与辅助文本分段绘制

- 对照旧版 `_GetPreeditSize` / `_PrecomputePreeditRects` / `_DrawPreedit`：编码和辅助文本都按 before/highlighted/after 分段分别测量；`hilite_spacing` 插在 before 和高亮段之后（高亮段后没有文本时仍计入末尾预留），高亮背景再按 `hilite_padding_x/y` 外扩并应用 `hilited_corner_radius`。原先只做单一 text layout、依赖 DirectWrite selection range 高亮，既没有为 padded highlight 预留空间，也没有让辅助文本走分段路径。
- `layout.rs` 对 `context.preedit` 和 `context.auxiliary` 统一调用分段布局：各段生成独立文本命令，高亮文字用 `selected_text`、其余用 `text`，高亮背景生成 `FillRoundedRect`；协议 UTF-8 偏移校验后转为所在段的局部 UTF-16 偏移。普通竖排的整行候选高亮扩宽现在只改记录的候选高亮命令，不再误改编码/辅助文本背景。
- `display_list.rs` 移除 `DrawCommand::Preedit`，新增包装文本命令的 `DrawCommand::Caret`；`windows.rs` 移除 DirectWrite `selection_rects` / `DWRITE_TEXT_RANGE` 绘制，改为用 `HitTestTextPosition` 计算横/竖排静态光标矩形并在文本度量框内裁切。
- `settings.rs` 同步旧版 `_UpdateUIStyle` 的 padding 关联夹取：普通横排/竖排与 `vertical_text` 分别按方向抬高 `spacing`、`candidate_spacing`、`hilite_spacing`，`margin_x/y` 至少抬到 `hilite_padding_x/y`。受现有校验限制，负 margin 仍不接受；`vertical_text_with_wrap` 字段本身尚未迁移，其额外候选间距规则也未启用。
- 新增/更新测试：UTF-8 分段与非法偏移、六种布局下编码和辅助文本的分段高亮避让、六种布局下分段局部 UTF-16 光标位置、各布局方向及显式值的 spacing/margin 夹取，以及原生的无窗口光标几何测试。软光标避让测试同时确认不修改输入 model。
- 实际验证：`cargo.exe fmt --all -- --check` 通过；`cargo.exe test --all-targets` 为 **63 passed、0 failed、4 ignored**；`cargo.exe test --no-default-features --lib` 为 **56 passed、0 failed、4 ignored**；`scripts/build.ps1 -Release` 成功。`llvm-readobj --coff-imports` 确认两个 release EXE 和配套 `rime.dll` 无动态 vcruntime/msvcp/ucrt 导入。
- 限制：本轮只完成显示列表、原生光标几何和配置解析测试，**未进行桌面视觉/交互验收**。实际桌面上的中文/英文/emoji 混排、跨选区边界的字形 overhang 与 kerning、bidi 分段、DPI 缩放、辅助文本提示和软光标位置仍需现场确认；也未实现光标闪烁或 inline preedit。

### 2026-12-23：第六批，主程序图标资源与托盘“重新部署”

- 主程序图标：新增 `resource/resource.h`（`IDI_ICON_MAIN=101`）、`resource/rime.toy.rc` 和 `build.rs`，使用 `RC`、PATH 中的 `rc.exe`/`llvm-rc.exe` 或 Windows SDK 的 `rc.exe` 编译图标资源，并仅通过 `cargo:rustc-link-arg-bin=rime-toy` 链接到 host EXE。`Tray::new()` 用 `LoadIconW(instance, MAKEINTRESOURCE(101))` 设置隐藏托盘窗口类的 `hIcon`/`hIconSm`。
- 复制旧版 `resource/en.ico`、`resource/reload.ico` 并与 `rime.toy.ico` 一起嵌入；图标由 `OwnedIcon` 持有并在释放时 `DestroyIcon`。托盘右侧菜单新增“重新部署”，与“重启 UI”“退出”分开发送线程消息；部署期间显示 `reload.ico`，完成后根据新 model 的 `ascii_mode` 切换回中文/ASCII 图标。
- 新增 `RimeRequest::{StartRedeploy, PollRedeploy, FinishRedeploy}` 与 `RedeployState`。`RimeEngine::start_redeploy()` 在 host 消息线程调用 librime `start_maintenance(full_check=true)`，维护任务本身在 librime 后台线程运行；`AppHost` 在期间将按键原样放行、忽略候选操作并清空候选显示，host 定时器调用 `PollRedeploy` 查询 `is_maintenance_mode`，就绪后才在 host 线程执行 `destroy_session`/`finalize`/重新 `setup` + `initialize` + 创建新 session，并再次应用 host 启动选项（含 `soft_cursor`）。新增了协议序列化、控制器部署状态/失败回退、图标解码与图标状态切换测试。
- 限制：未验证真实部署会产生哪些任务结果；librime 的异步部署接口只报告是否仍在维护中，不把维护任务里的单个失败作为结构化结果返回。重建 session 失败时弹窗提示且引擎可能不可用，需要重启主程序。未实现旧版的部署通知/气泡进度、schema 自定义图标、`display_tray_icon` 等托盘选项；主图标在桌面快捷方式/资源管理器中的视觉效果与托盘点击仍需现场验收。build.rs 只支持 Windows 目标，且构建机需要可用的资源编译器。
- 实际验证：`cargo.exe fmt --all -- --check` 通过；`cargo.exe test --all-targets` 为 **61 passed、0 failed、4 ignored**（另有子进程 fixture 单独的 1 passed 记录）；`cargo.exe test --no-default-features --lib` 为 **54 passed、0 failed、4 ignored**；`scripts/build.ps1 -Release` 成功生成 host/UI release EXE。`llvm-readobj --coff-resources target/release/rime-toy.exe` 确认为图标组 `ID 101`，`llvm-readobj --coff-imports` 确认 host/UI EXE 与配套 `rime.dll` 无动态 CRT 导入。未对桌面显示/真实部署进行交互验收。

### 2026-12-23：第五批，引擎软光标与托盘图标

- host 配置 `rime.toy.toml` 和示例增加 `[rime] soft_cursor = true`，旧配置缺失时也默认 true；只由 host 读取，创建 session 后设置 librime 选项。不读取 UI TOML，不实现 inline_preedit/TSF。
- adapter 获取上下文时查询实际 soft_cursor 状态；开启时去掉 preedit 的额外 cursor 提示（光标已包含在引擎 preedit 字符串中），保留原文本和选区，避免 UI 再叠画静态光标；关闭时沿用 UI 静态光标。实际效果取决于方案的 preedit formatter 是否使用此选项，尚未做真实输入桌面验收。
- 修改此 host 配置需要重启整个主程序，托盘“重启 UI”不重新加载；没有新增 ascii_mode 的写入或重置。
- 直接复制旧项目 `resource/rime.toy.ico`，通过 include_bytes 嵌入，选择 32px 图像交由 Windows 解码，释放时 DestroyIcon。不依赖运行目录中的外部 ico；暂不包含中英/部署状态动态图标、Explorer 重启恢复或 EXE 文件资源图标。
- 重新部署菜单仍待实现：旧版会 finalize/initialize 引擎；不能把全量维护等待简单塞进键盘 hook 线程，需独立设计部署生命周期和状态恢复。本批没有添加不可用菜单。
- 新增 host 配置默认/显式值/非法类型/未知字段 roundtrip、adapter 防重复光标、原生图标解码和释放测试；全量 **57 passed、0 failed、4 ignored**，host/UI binary tests 和 doc-tests 通过。格式检查通过；host/UI release 构建成功。

### 2026-12-23：第四批，全部旧版配色预设

- 按用户要求同时更新 `rime.toy.ui.toml` 和 `.example`，合入相邻旧版 `shared/weasel.yaml` 的全部 36 个主题 ID、名称、作者和已支持颜色。已有值优先，保留用户当前 aqua、自定义字号、布局等，不覆盖运行目录下的另一份配置。
- `aqua` 已有的 label/comment/选区值保持原状；未显式配置的颜色仍由现有 resolver 回退，尚不宣称完整复刻旧版的 blended label、comment 继承等细节。
- 阴影、普通候选背景和源文件的 `hilited_candidate_label_color`（旧版读取的字段实际为 `hilited_label_color`）以带说明的注释保存，不放宽未知字段校验，也不假装支持渲染。
- 新增可重复执行的 `scripts/import-legacy-colors.py`，只接受来源文件当前的扁平映射结构，不增加运行时 YAML 依赖；现有 TOML 字段优先。
- 新增测试逐一选择两个文件中的全部 36 套主题，验证名称/作者、严格解析、样式解析和已知颜色通道；UI-only 测试 **51 passed、0 failed、4 ignored**，`cargo.exe fmt --all` 成功。额外脚本逐字段核对新主题与 YAML 来源一致，并验证重复导入不改变文件。此次为配置数据迁移，不重新构建 release，不新增渲染功能，不进行桌面视觉验收。

### 2026-12-23：第三批，编码区选区与光标

- 新增 legacy 内部 `Preedit` 显示命令，不更改引擎/UI 协议；消费现有 `Text.highlight` / `Text.cursor`，对编码和辅助文本分别生效。
- UTF-8 字节偏移在 UI 映射到 UTF-16；非法边界、越界、倒序/空选区不绘制高亮，非法光标不绘制，不会因切片 panic。
- 原生 `HitTestTextRange` 可返回多个 bidi/行区域；背景逐区域绘制，文字用同一 `IDWriteTextLayout` 的 `SetDrawingEffect` 着色，避免拆分字符串影响 shaping。选区背景不会被普通竖排的整行候选高亮扩宽逻辑误改。
- `HitTestTextPosition` 提供横/竖排静态光标几何；行尾光标限制在已度量文本框内。无闪烁，未增加非原版配置字段；不含 inline_preedit、换行/省略或 glyph overhang 修正。
- 新增 `hilited_text_color` / `hilited_back_color`，按旧版在自定义配色中分别回退到 text/back；更新示例，但不覆盖用户现有配置。
- 新增四项测试：Unicode 偏移有效性、六种布局与 model 不变性、配色继承/独立性、原生横竖排 Unicode/bidi 选区和光标几何（不创建窗口）。
- 默认 feature 全量测试：**53 passed、0 failed、4 ignored**；host/UI binary tests、doc-tests 通过。UI-only：**50 passed、0 failed、4 ignored**。
- `cargo.exe fmt --all -- --check` 通过；host/UI release EXE 构建成功；两个 EXE 和配套 `rime.dll` 无动态 CRT 导入。
- **未进行桌面视觉/交互验收**。下一批仍优先长文本 wrap/ellipsis、竖排换列、fullscreen 自动字号，并补验收编码选区和光标。

### 2026-12-23：第二批，修复现场反馈的 labels / padding 并核对重启读取

- 用户最终更正：此前“重启后不能输入”是发现处于 `ascii_mode` 后的误判，**不是已确认的重启卡顿或 hook 丢失**；是否由重启改变模式也未证实，不作为本批迁移阻塞项。保留 `host.ui.restart`、`host.ui.restart.pipe`、`host.ui.restart.replace_port`、`ui_process.stop_previous`、`ipc.worker.stop_and_join` 耗时诊断；当前重启同步执行于 host 线程，仅有潜在阻塞风险，不能写成已复现问题。这些诊断随第三批完成格式/编译/测试。

- 用户反馈：旧目录残留、重启 UI 后配置不生效、没有 label、padding 不完整。上一批测试通过不能代替现场验收，本批按反馈继续补齐。
- 已用 `rmdir` 删除确认空的 `src/ui/backends/direct_composition/`，没有递归删除其他内容。
- label 根因已确认：Rime adapter 只读 select_labels，未回退到 select_keys/数字；现在 adapter 解析语义 label，UI 单独应用 label_format，允许空格式隐藏序号。
- padding 根因之一已确认：简写覆盖显式 x/y。现在显式轴优先；round_corner 同时作为外框/高亮 corner 的后备值。
- 普通竖排原来只画文字宽度的高亮，现扩展到整行，并与命中区域一致；补齐注释列对齐和大小字体 top/center/bottom 对齐。
- 重启实现本来就重新创建进程/读文件，未发现配置缓存。新增 `UiProcess` 真实子进程替换测试：两次读取同一路径，编辑后的字号/padding 在新子进程中生效；另有重复读盘、错误带路径的测试。
- 现场“重启不生效”**未确认唯一根因，不宣称已完整复现并修复**。新增日志：host 的 `UI RESTART` / `UI RESTART LAUNCHED`，UI 的 `UI EXECUTABLE` / `UI CONFIG path=... source=... layout=... margin=... padding=...`，配置解析失败也包含完整路径。
- 配置排查：确认编辑的是当前运行 EXE 旁的 `rime.toy.ui.toml`，并检查 `layout.type` 是否覆盖了 `horizontal` 等布尔值。示例中将 type 留作带优先级注释的可选项。
- 本次包含 host adapter 修改：应先退出旧 host，再启动 `target/release/rime-toy.exe`，只重启旧 host 的 UI 不会修复 host 输出的 label。
- 默认 feature 全量测试：**49 passed、0 failed、4 ignored**（新增一个由父测试启动的子进程 fixture）；host/UI binary、doc-tests 通过。UI-only：**46 passed、0 failed、4 ignored**。
- `cargo.exe fmt --all -- --check` 通过；两个 release EXE 构建成功；EXE/配套 rime.dll 再次检查无动态 CRT 导入。
- 仍未进行桌面视觉/托盘点击验收；重启输入故障的判断已由用户更正，继续优先级 A 的文本 wrap/选区绘制，不声称全部旧样式已迁移。

### 2026-12-23：第一批 Legacy 配置和渲染接线

- 将 direct_composition 模块改名 legacy，后端名字改为 legacy；保留 DirectCompositionHost/CompositionStyle 等内部技术类型名。
- 独立 TOML 配置、字体回退、原生字体度量、字体角色、布局、基础配色、DPI 和实际窗口位置命中已接入。
- 最终默认 feature 全量测试：**42 passed、0 failed、3 ignored**；host/UI binary 和 doc-tests 也通过。ignored 是由其他测试显式拉起的子进程 fixture。
- 最终 UI-only 测试（`--no-default-features --lib`）：**40 passed、0 failed、3 ignored**，包括实际窗口位置与 DPI 的命中回归。
- 原生 DirectWrite 测试不创建窗口、不启动输入引擎；测出横/竖排非零合理 metrics，并验证 font fallback 已安装。
- **尚未进行桌面视觉/交互验收，不宣称已完整迁移或与原版像素一致。**
- `cargo.exe fmt --all -- --check` 通过；`scripts/build.ps1 -Release` 两个 EXE 均成功。
- `llvm-readobj --coff-imports` 检查两个 release EXE 和配套 `rime.dll`：均无动态 VCRUNTIME/MSVCP/MSVCR/UCRT 导入。

常用命令（项目目录下）：

```powershell
cargo.exe fmt --all -- --check
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/test.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/test.ps1 --no-default-features --lib
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/build.ps1 -Release
```

本节历史批次主/UI 的 COM 模型分别是 STA/MTA；2026-12-26 eleven 批次保留 UI 入口
MTA 引导，将消息循环移到专用 STA 线程，详见本文顶部。静态 CRT 设置仍在
`.cargo/config.toml`，不要因迁移恢复动态 CRT。
