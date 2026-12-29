# 仓库与构建产物

Rust 重构位于 `rime.toy` 仓库的 `rust` 分支。该分支具有独立根提交，不继承 C++ `master` 的历史。

源码提交包含 Rust 代码、项目资源、示例配置和共享词典。根目录运行 EXE/DLL、实际 TOML 配置、`usr/`、`log/`、`target/`、librime 下载缓存由 `.gitignore` 排除。

## Workspace 结构

根 `Cargo.toml` 是虚拟 workspace，集中维护公共依赖版本和 release profile。
默认成员是 `apps/host`，所以根目录 `cargo build` 仍只构建 host。

| 目录 | 包名 / 职责 |
| --- | --- |
| `apps/host` | `rime-toy`（crate `rime_toy`）：host、librime adapter、引擎集成测试 |
| `apps/candidate` | `rime-toy-ui`：候选 UI 进程装配、消息循环 |
| `apps/settings` | `rime-toy-settings`：Win32 设置窗口、草稿模型、本地预览 |
| `crates/protocol` | `rime-toy-protocol`：业务 model/action/port，复用图形契约的基础几何类型 |
| `crates/transport` | `rime-toy-transport`：Protobuf 编解码、本地通道、named pipe；生成代码在 `src/generated` |
| `crates/ui` | `rime-toy-ui-core`：共享 shell、backend、renderer、runtime 和配置服务 |
| `crates/ui-graphics` / `crates/ui-wasm-sdk` | 公共图形契约 / 插件 SDK |
| `crates/platform` | 共享 DPI、图标资源和启动诊断 |
| `crates/build-support` / `crates/test-support` | 构建资源与探针辅助 / 仅测试使用的子进程和信号文件夹具 |
| `xtask` | workspace 开发任务 |
| `tools` | 独立 workspace：协议生成器、IPC 实验及历史复核工具 |
| `examples` | Lua 示例，以及加入主 workspace 的两个 WASM 示例 |

UI 库内部：`shell/` 持有 renderer、管理后端切换与恢复；`runtime/` 提供插件执行环境；
`backends/` 负责输入法适配、布局与交互；`renderers/` 负责呈现；
`config/{mod,registry,schema}.rs` 管配置、插件发现与设置契约。
候选应用和设置应用共同依赖 UI 库，互不依赖；设置表单使用系统 Win32 控件。
host 的 UI 库依赖仅用于测试，不进入普通 host 构建。

应用各自的 `build.rs` 调用共享构建辅助库嵌入图标和 manifest；host 独占 caret 探针构建，
UI 库独占 XAML 绑定生成，输入集中在 `resource/xaml/`，生成文件仍只写入 `OUT_DIR`。
根 `tests/` 保留构建工具的 PowerShell 检查；Rust 集成测试位于所属 package 的 `tests/`。

## 构建与运行目录

通过以下命令生成发布文件：

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/build.ps1 -Release
```

产物位于 `target/<target>/release/`，发布名为 `rime.toy.exe`、`rime.toy.ui.exe`、`rime.toy.settings.exe`。
三个 Cargo binary target 分别为 `rime-toy`、`rime-toy-ui`、`rime-toy-settings`，构建脚本复制为发布名称。
host 按发布名查找同目录 UI 和设置程序；直接使用 Cargo 构建时需要自行复制。
脚本不覆盖根目录 EXE。host/UI 配置分别为 `rime.toy.toml`、`rime.toy.ui.toml`，
只跟踪对应 `.toml.example`。脚本仅在输出目录配置缺失时复制示例；测试只嵌入示例。

构建脚本不指定 `-Target` 时使用 Rust host；所有架构均输出至 `target/<target>/release/`。librime 依赖按版本和 x86/x64/ARM64 分目录准备，由脚本临时设置链接环境，默认直连官方 GitHub Release。三架构构建命令和环境要求见[使用指南](guide.md#构建验证)。

默认 Cargo 构建只启用 host 的 `librime`；具体 UI 后端、Wasmi 和绑定生成器位于独立 UI 库，
由 `ui-runtime` feature 启用，`lua-ui` 另启用 Lua。设置应用启用 UI 库的预览支持 `settings-ui`。
完整测试使用 `scripts/test.ps1 --features lua-ui,settings-ui --all-targets` 或对应 xtask 命令；
两者默认选择全部原生应用与业务库，显式 `-p <package>` 则只测试指定包。
单独 UI 构建必须选包：

```powershell
cargo.exe build --locked -p rime-toy-ui --release --target x86_64-pc-windows-msvc
cargo.exe build --locked -p rime-toy-settings --release --target x86_64-pc-windows-msvc
```

上述两个应用默认启用 Lua；`--no-default-features` 可禁用 Lua，仍包含原生和 WASM 后端。
host 测试的 `ui-runtime` / `lua-ui` feature 仅配置 dev-dependency，不改变正常 host 的依赖边界。

构建测试结果见[验证记录](build-validation.md)，legacy 已知问题见[复核报告](legacy-review.md)。
