# WASM 候选后端

UI 进程扫描 EXE 旁的 `backend/<目录>/backend.toml`，无需重新编译 EXE 即可加入插件。
清单扫描只读取元数据；选中后才校验和实例化模块。托盘的“刷新后端列表”重新扫描目录。
无效清单显示为不可用，重复 ID 均不可选择；模块加载或新后端首次布局失败时保留当前后端。

```text
backend/
  example.horizontal/
    backend.toml
    ui.wasm
  example.vertical/
    backend.toml
    ui.wasm
```

清单必填 `id`、`name`、`version`、`abi_version = 1`、`module`；
`module` 必须指向包内文件。`settings` 声明 boolean、number、text、enum 标量设置，
格式见 [横排示例](../examples/wasm-backends/horizontal/backend.toml)。
未知 active backend 字段、非法值或不兼容 ABI 均报错。

```toml
backend = "wasm:example.horizontal"

[backends."wasm:example.horizontal"]
font_face = "Microsoft YaHei UI"
font_point = 14
max_width = 800
theme = "system"
```

两个 Rust 示例共用 SDK 和基础绘制代码，分别提供横排换行、竖排候选；
竖排宽度按预编辑、辅助文本及候选（含序号和注释）的最大实测宽度动态收缩，`max_width` 仅作上限。
支持预编辑、辅助文本、序号、注释、高亮、按下/释放点选、按钮和滚轮翻页。
样式只在 UI TOML 和 guest 请求内流转，不进入引擎或 host↔UI model。

## 构建与测试

构建工具链安装 `wasm32-unknown-unknown`。`scripts/build.ps1` 从源码构建两个
示例，并复制至对应 Windows 产物目录的 `backend/`；`scripts/package.ps1` 将其放入 ZIP。
CI 在 x86/x64/ARM64 构建中生成并打包示例，x86/x64 运行真实模块集成测试；
协议测试另验证独立 UI 进程启动、重载和带候选切换。

单独构建：`scripts/build-wasm.ps1 -Release`。
测试：`scripts/test-wasm.ps1 -Target x86_64-pc-windows-msvc`。
终端用户只需 EXE 和插件包，无需安装 Rust 或 WASM target。
host 默认仅启用 `librime`；构建脚本的 UI 默认使用 `--no-default-features --features lua-ui`，
同时包含 WASM 和 Lua。完整 host/UI 回归需给 `scripts/test.ps1` 传 `--features lua-ui`。
CI 的 `tests/build_boundaries.ps1` 校验 host 不引入 Wasmi/SDK/绑定生成器，
UI 不引入 librime。WASM 的系统门槛来自 HWND Direct2D renderer，当前为 Windows 10 1507。

## ABI v1

Core WASM，不使用 WASI。所有坐标、尺寸为 DIP；颜色为不透明 `0xRRGGBB`。
JSON 请求/响应类型以 [SDK](../crates/ui-wasm-sdk/src/lib.rs) 为准。

| 符号 | 契约 |
| --- | --- |
| `memory` | guest 导出的线性内存 |
| `ui_abi_version() -> u32` | 返回 1 |
| `ui_alloc(len: u32) -> u32` | 分配输入缓冲，0 表示失败 |
| `ui_call(ptr: u32, len: u32) -> u64` | 返回低 32 位地址、高 32 位长度；内容为 JSON `Result<Frame, String>` |
| `ui_pointer(ptr: u32, len: u32) -> u64` | 输入 `PointerRequest`，输出 JSON `Result<PointerResponse, String>`；缓冲分配、释放与 `ui_call` 相同 |
| `ui_dealloc(ptr: u32, len: u32)` | host 复制输出后，分别释放输入和输出 |
| import `rime_ui_v1.measure_text(ptr: u32, len: u32, out: u32) -> i32` | 输入 JSON `Measure`；输出三个 LE f32：width、height、baseline；0 成功 |

guest 输出矩形、文字及命中区域，host 转为 `RenderScene` 并使用 Direct2D/DirectWrite 呈现。
点击意图继续经过 `UiSession` 的呈现及 model revision 校验。
布局入口只返回画面，指针入口复用最近一次 `ui_call` 的 model 和布局；
请求携带 revision，插件应取消过期按压。
指针响应的 `frame = null` 保留当前场景，`action` 独立返回。
SDK 使用 `export_backend!(render, pointer)` 导出两个必需入口。
host 仅在场景或窗口呈现参数变化时请求指针重绘，不因 action 单独重绘。
示例复用候选布局，高亮或按压变化不重新测量文字；host 的测量缓存按完整请求区分，
每个实例最多 256 项、256 KiB 请求数据，达到上限时清空，不放宽调用预算。
没有文件、网络、窗口或引擎 imports；当前 ABI 不提供图片/资源读取。
模块上限 4 MiB，内存 16 MiB，每次调用 500 万 fuel，消息 1 MiB，
每次调用最多 512 次测量，单帧最多 2048 节点和 256 命中区域。
执行或场景校验出错后隐藏该后端，需重载或切换以恢复。

当前仅支持单候选面板；超高内容裁切，无内部滚动。真实应用输入、焦点和混合 DPI
仍需桌面验收，自动测试不能替代这些验证。
