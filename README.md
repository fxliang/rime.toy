# rime.toy · Rust

rime.toy 的 Rust 重构版本，仅面向 Windows，使用 Rime 输入法引擎。主程序负责输入和引擎，独立 UI 进程负责候选窗，通过 named pipe 通信。

**本项目仍处于试验和实现阶段，不保证旧版本兼容。** 重构或功能调整可能改变配置、通信协议及 Lua/WASM/Web 后端接口；项目优先保持当前实现清晰、简单，不为旧接口长期保留兼容层。更新时应同步使用同一版本的主程序、UI、Lua 脚本、WASM 模块、Web 页面及配套清单和资源；自行开发的后端需同步适配当前接口。已有配置请参照新版示例检查并迁移。

当前支持 WeaselUI 兼容的 `legacy` 后端（DirectComposition / Direct2D / DirectWrite，横排、竖排、竖排文字及全屏布局）、独立的 `win10` 横向候选栏、仿智能 ABC 的 `abc` 后端，以及使用 DirectComposition 支撑的 WinRT XAML Island 的 Windows 11 风格 `eleven` 后端（最低 Windows 10 1903）。host 与 UI 分别使用 TOML 配置，支持字体、主题、方案和应用样式覆盖。

项目仍在迁移中，真实应用、跨 DPI 和桌面交互尚未完成全面验收，TSF 输入服务尚未实现。Lua（mlua）用于受信任本地 UI 脚本，WASM 用于隔离的插件后端。已知兼容问题见[复核报告](docs/legacy-review.md)。

[Web 后端](docs/web-backends.md)支持用 HTML/CSS/JavaScript 定义候选窗，原生窗口底板和网页背景透明，由 CSS 自绘外观。需要系统安装 WebView2 Runtime；示例为 `web:example.web`。

## 构建运行

仅支持 Windows。需要 Rust MSVC、Visual Studio C++ 工具链和 Windows SDK、libclang、Windows `curl.exe`，以及 7-Zip 24 或更新版。x86/x64 host 构建还需要 MSVC x64/x86 的 MASM 工具。

在 PowerShell 中运行：

```powershell
cargo xtask build --release
```

任务按 Rust host 架构下载并校验官方 librime 1.19.0，生成：

```text
target/<target>/release/
├── rime.toy.exe          # 主程序，运行此文件
├── rime.toy.ui.exe       # UI，由主程序自动启动
├── rime.toy.settings.exe # UI 设置，由托盘菜单或手动启动
├── rime.dll
├── shared/              # 引擎方案与词典
├── backend/             # Lua/WASM/Web 示例
├── rime.toy.toml         # host 配置
└── rime.toy.ui.toml      # UI 配置
```

主程序、UI 与 `backend/` 中的脚本、模块及资源必须成套更新。任务仅在配置缺失时复制示例，不覆盖已有设置或根目录运行 EXE；手工更新运行目录时，也需同步更新后端文件。
构建、测试、打包和辅助命令见 [Rust 任务入口](docs/build-validation.md#rust-任务入口)；
原 `scripts/*.ps1` 保留作兼容入口。

指定架构或运行测试：

```powershell
cargo xtask build --release --target i686-pc-windows-msvc
cargo xtask test --features lua-ui,settings-ui --all-targets '--' --test-threads=1
```

`--target` 支持 `i686-pc-windows-msvc`、`x86_64-pc-windows-msvc`、`aarch64-pc-windows-msvc`，需安装对应 Rust target 和 MSVC 工具。x86/x64 已完成构建测试，ARM64 尚未完成项目验证。依赖准备、交叉编译及 UI 单独构建见[构建指南](docs/guide.md#构建验证)。

## 配置使用

修改运行 EXE 旁的 `.toml`：

| 文件 | 用途 | 示例 |
| --- | --- | --- |
| `rime.toy.toml` | 引擎、定位、应用选项、文件监视 | [host 示例](rime.toy.toml.example) |
| `rime.toy.ui.toml` | 后端、字体、布局、配色、样式覆盖 | [UI 示例](rime.toy.ui.toml.example) |

前端不使用 `weasel.yaml`；librime 的方案和词典仍使用 YAML。`legacy` 表示兼容旧 WeaselUI 的语义，不表示弃用。

在 host TOML 顶层、所有表之前配置 UI 热重载：

```toml
watch_files = ["rime.toy.toml", "rime.toy.ui.toml"]
```

托盘左键切换中英文，右键可选择方案、调整位置、同步、重新部署和重启。详细的字体、主题、方案/应用覆盖及排查方法见[配置与使用指南](docs/guide.md)。

## 源码与文档

```text
apps/
├── host/        # 输入处理、librime、托盘和 UI 生命周期
├── candidate/   # 候选 UI 进程入口与消息循环
└── settings/    # 设置应用和本地预览
crates/
├── protocol/    # model、action 和 port 契约
├── transport/   # 进程内通道、named pipe 和 Protobuf
├── ui/          # shell、配置、插件 runtime、backend 和 renderer
├── ui-graphics/ # 公共图形契约
├── ui-wasm-sdk/ # 插件 SDK
├── platform/    # 共享 Windows 能力与启动诊断
├── build-support/
└── test-support/
xtask/          # 构建、测试和打包任务
tools/          # 独立代码生成与技术验证工程
examples/       # Lua / WASM / Web 插件示例
```

根目录是虚拟 Cargo workspace，默认成员为 host；完整构建和测试使用 xtask。
三个应用包名分别为 `rime-toy`、`rime-toy-ui`、`rime-toy-settings`。

- [配置与使用指南](docs/guide.md)：详细示例、构建选项、热重载与诊断
- [架构与数据流](docs/architecture.md)：模块职责、所有权和进程通信
- [首版 IPC 协议总体规划](docs/ipc-protocol-v1.md)：已确认决策、TSF/服务化边界、输入交付、扩展流及文档索引
- [Host↔UI Protobuf v1](docs/ipc-ui-v1.md)：当前连接的 schema、握手、epoch、消息和资源限制；与旧 JSON v6 需成套升级
- [UI 迁移进度](docs/ui-migration.md)：已完成项、差异与后续任务
- [构建验证记录](docs/build-validation.md)与[桌面验收清单](docs/desktop-acceptance.md)
- [仓库说明](docs/repository.md)：独立历史的 `rust` 分支 worktree、构建产物与本地文件

CI 使用 x86、x64、ARM64 矩阵构建；分支推送或手动构建成功后更新 `latest` 预发布，`v*` tag 发布对应版本，PR 仅验证。详见[CI 与发版](docs/guide.md#ci-与发版)。许可证沿用原项目的 [GPLv3](LICENSE.txt)，依赖与随包数据另见[第三方声明](THIRD-PARTY-NOTICES.md)。
