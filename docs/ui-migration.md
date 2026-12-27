# UI 迁移状态

本文汇总当前实现、验证边界和待办。配置用法见[使用指南](guide.md)，
模块职责与数据流见[架构说明](architecture.md)，真实应用验收见[桌面清单](desktop-acceptance.md)。
`legacy` 表示 WeaselUI 兼容后端，不表示废弃。

## 设计与边界

- 主程序管理输入、引擎和通用 model；独立 UI 进程负责后端配置、布局和交互。
  host↔UI 使用 [Protobuf v1](ipc-ui-v1.md)，不携带后端样式。
- `rime.toy.toml` 管理 host/引擎，`rime.toy.ui.toml` 管理 UI 选择和样式。
  UI 自行校验、保存和热重载；未知 active backend 字段或非法值报错，
  运行时加载失败保留当前后端。
- backend 生成 `RenderScene`、命中区和 `RenderPresentation`；
  UI shell 持有 renderer，负责能力校验、窗口、DPI、绘制和资源生命周期。
  backend 仅通过 services 使用测量、锚点和环境信息，不持有 renderer。
- 具体 UI 模块、Wasmi、UI SDK 和 XAML 绑定生成器由 `ui-runtime` feature 启用；
  Lua 脚本 backend 由 `lua-ui` feature 启用，构建脚本默认包含它。
  默认 host 不引入这些依赖，UI-only 构建不链接 librime；CI 检查依赖边界。
- 后端列表类型属于通用控制协议。host 消费 UI 返回的目录，
  插件发现和 renderer 可用性判断均留在 UI 进程。
- 系统门槛由 renderer 声明并在创建前检查。legacy、win10、abc 和当前 WASM
  renderer 的 x86/x64 兼容目标为 Windows 10 1507，eleven 为 1903。
  DPI API 动态解析并回退至 Per-Monitor V1，私有字体使用 DirectWrite 3。
  版本声明不等于旧系统已验收，也不表示 ARM64 支持 Windows 10 1507。
- 保留旧 YAML 的字段名和有效语义，但不自动读取 `weasel.yaml`、Rime patch
  或 schema YAML 中的样式。librime 方案及词典仍使用引擎 YAML。

## 后端状态

| 后端 | 当前实现 | 主要限制 |
| --- | --- | --- |
| `legacy` | WeaselUI 兼容布局、样式和交互，使用 DirectComposition renderer | 尚未完成逐角圆角规则和完整像素兼容验收 |
| `win10` | 独立横向换行候选栏、编码/AUX、点选、翻页、滚轮及系统明暗，使用 HWND Direct2D | 不追求 legacy 样式一致 |
| `abc` | 独立预编辑、候选和中英文提示窗口；按文字测量伸缩、右对齐注释、经典边框与按钮 | 保留控件最小尺寸，超长单项裁切；仅显示中英文模式 AUX |
| `eleven` | XAML Island、横向换行、强调色短条、亚克力背景及纯色回退 | 仅显示中英文模式 AUX；无内部滚动，旧系统外框使用直角回退 |
| WASM | EXE 旁 `backend/` 清单发现、统一 Wasmi 适配器、横排/竖排 Rust 示例 | 单候选面板，无图片资源或内部滚动 |
| Lua | UI 线程内 Lua VM、table ABI、文字测量、矩形/文字/阴影、透明度及指针动作；支持 HWND Direct2D 或 DirectComposition | 受信任本地扩展；真实桌面点选、热重载和跨 DPI 尚未验收 |

eleven 的 XAML 和亚克力按需初始化；画刷失败回退并缓存失败结果，避免逐帧重试。
Windows 11 可使用 DWM 原生圆角，其他环境使用直角外框；内部高亮圆角独立处理。

WASM 和 Lua 自行管理布局与交互，原生 UI 提供文字测量、场景校验与绘制。
接口、资源限制与示例分别见 [WASM 后端](wasm-backends.md)和
[Lua UI backend](lua-backends.md)。启动配置或插件加载失败回退 legacy；
重载失败保留当前后端，脚本运行失败后的自动 legacy 恢复尚未完成。

## 已迁移的兼容功能

以下记录实现范围；桌面视觉和组合交互的验收状态另见[桌面清单](desktop-acceptance.md)。

| 范围 | 已实现 |
| --- | --- |
| 布局 | 普通横排、竖排、竖排文字及对应全屏布局；工作区约束、候选换行/换列、单条文字折行、全屏字号试算、注释列对齐 |
| 放置 | 负坐标和 DPI 命中、sticky 上翻、上翻自动反序及物理方向键映射、竖排角色左右排列、固定位置 |
| 字体 | 角色字号和修饰、序号/注释零字号隐藏、字体回退范围、字体别名、私有字体文件与热重载 |
| 文字 | 行高/基线、字形外伸保护、UTF-16 序号格式、长候选缩写、编码/AUX 选区和静态光标、composition/preview/preview_all |
| 配色与装饰 | 旧版主题预设、颜色格式及透明色、明暗切换、角色继承、背景/边框、连续曲率圆角、阴影、候选标记和翻页指示器 |
| 指针 | 按下高亮、同控件释放提交、取消按压、滚轮导航、hover 引擎高亮、本地半高亮、可选点击截图 |
| 配置 | UI/host 热重载、schema 样式覆盖、按应用引擎选项与 UI 样式、负 margin 隐藏普通候选并保留提示例外 |
| 图标与提示 | 程序/托盘图标、方案图标、图文/纯文字/纯图标模式、选项及部署 AUX、部署气泡 |
| 托盘与生命周期 | 启停、方案/选项、位置、目录、语言、调试、同步、部署、UI/整程序重启、Explorer 重启后恢复 |
| 引擎与定位协作 | 文件监视去抖部署、Weasel 部署互斥、焦点代数与提交前复核、可选 x86/x64 caret 探针、IMM 状态关闭与恢复 |

配置细节统一维护在[使用指南](guide.md)及
[UI 示例](../rime.toy.ui.toml.example)，原版功能对照见[差异复核](migration-audit.md)。
`display_tray_icon` 不迁移：本项目固定持有 host 托盘。
真正的应用内预编辑与 TSF 尚未实现，不能通过 UI 配置模拟支持。

## 已修复的关键异常路径

- DirectComposition 重建先解除并释放旧 HWND target，再创建新 target。
- controller 区分本地装饰待重绘和未成功呈现的新 model，快速释放及 Cancel 可清理按压。
- legacy 按压绑定原始 preedit；编码、候选、页面或目标变化取消，
  高亮和预览装饰回传不会仅因显示文本变化而取消。
- legacy 滚轮按可见面板范围判断，编码/AUX、空白和候选间隙也可导航。
- win10 保留同一组字高亮响应期间的按压，eleven 在构造场景后再独占 renderer，
  避免候选更新触发重复借用。

历史问题的源码依据与复现边界见 [Legacy 复核](legacy-review.md)。

## 验证状态

截至 2026-12-27，以下为 UI 功能验证；构建、测试数量、打包和 CI 边界统一见
[构建验证](build-validation.md#已验证范围)，真实桌面验收见[桌面清单](desktop-acceptance.md)。
构建、插件分发和 CI 主流程已迁至 xtask，原 PS1 保留作兼容入口；
ARM64 和 WASM 源码构建的本轮验证仍待 CI。

| 验证范围 | 结果与边界 |
| --- | --- |
| WASM | 两架构真实模块测试通过，覆盖显示、点选、翻页、动态限宽、取消、无变化移动不重绘、重载和坏模块失败保留 |
| Lua | 实际示例清单解析、settings 校验、候选/编码渲染、空状态隐藏及滚轮动作回归通过；不等于真实窗口点选或资源限制负向测试通过 |
| IPC 与独立 UI | 两架构传输回归、双向跨位数互通及六个后端的独立 UI 快照/重载/关闭通过，含带候选切换 |
| 原生绘制 | 隐藏窗口、DirectWrite 度量和离屏像素测试覆盖多个布局及 DPI；不等于真实跨屏或桌面像素验收 |

## 限制与下一步

- 优先按[桌面清单](desktop-acceptance.md)验收真实应用输入、点选/释放/hover/截图组合、
  焦点切换、负坐标、多屏 DPI、重载和重启。
- 在旧版 Windows 验证启动、候选切换、私有字体和定位；eleven 另验收亚克力、
  透明效果/节能策略回退与外框。
- 补齐 legacy 贴边高亮的逐角圆角和半球形规则，进行新旧像素比对。
  特殊字体 shaping、分段边界、极窄间距和超长无断点内容仍需复核。
- 验收真实设备丢失后的主动重绘与恢复；连续重建测试不模拟显卡掉线。
- caret 探针需验收真实应用、跨位数、跨 DPI 和 provider 超时；ARM64 使用普通定位回退。
  IMM 替身测试不证明 TSF-only IME 兼容，异常终止不保证恢复。
- 完整虚拟控件 target/session token、内容与位置 revision 拆分、
  动作执行确认/去重以及设置窗口/预览仍为后续工作。
- 扩充 Lua 脚本回归，覆盖加载失败、budget 耗尽、非法 scene/action、
  完整点选序列、配置重载和切换失败保留；补齐运行失败后的 legacy 恢复。

## 源码入口

| 职责 | 入口 |
| --- | --- |
| UI shell 与后端装配 | `src/candidate/` |
| 后端发现、配置及设置 | `src/ui/{registry,config,settings}.rs` |
| legacy 布局、字段解析和序号 | `src/ui/backends/legacy/{layout,settings,label}.rs` |
| 原生渲染、文字、定位与捕获 | `src/ui/renderers/` |
| WASM runtime、SDK 与示例 | `src/ui/wasm.rs`、`crates/ui-wasm-sdk/`、`examples/wasm-backends/` |
| Lua runtime 与示例 | `src/ui/lua.rs`、`examples/lua-backends/`、`docs/lua-backends.md` |
| UI 协议与传输 | `proto/ui.proto`、`src/protocol/`、`src/transport/` |
