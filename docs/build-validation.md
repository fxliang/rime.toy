# 构建与验证

环境要求和三架构命令见[使用指南](guide.md#构建验证)，功能状态见
[UI 迁移状态](ui-migration.md)，实机项目见[桌面清单](desktop-acceptance.md)。

## 可复现构建

- librime 固定为官方 [1.19.0 Release](https://github.com/rime/librime/releases/tag/1.19.0)。
  `scripts/librime-assets.json` 记录 SHA256、Rust target 和 PE machine 映射；
  准备脚本校验下载、必要文件及 DLL 架构。依赖按版本/架构存于
  `third_party/librime/<version>/<arch>/dist`，构建任务为子进程设置相应链接环境。
- 下载默认官方源，本地代理仅显式启用，CI 不接受代理配置；解压要求 7-Zip 24+。
  不使用开发机的固定 LIBRIME 路径。
- xtask/PowerShell 完整构建默认包含 host、候选 UI、settings 三个 EXE。
  host 默认仅启用 `librime`；UI 使用 `--no-default-features --features lua-ui`，
  设置程序使用 `settings-ui,lua-ui`。Release 使用 Cargo 默认 profile。
- 产物固定写入仓库 `target/<target>/{debug,release}/`，不覆盖根目录 EXE。
  发布名为 `rime.toy.exe`、`rime.toy.ui.exe`、`rime.toy.settings.exe`；配置仅缺失时
  从示例复制，手工更新运行目录前应备份配置、同步程序/DLL/整套 backend。
- 发布包包含 Lua/WASM/Web 示例，无需单独安装 Lua。WebView2 loader 静态链接，
  系统提供浏览器 Runtime；不使用 Web 时不要求 Runtime。
- WASM 示例默认从源码构建，需要 `wasm32-unknown-unknown`。
  `--use-existing-wasm` 复用对应 profile 的模块；无模块可用时用 `--skip-wasm`
  保留输出目录现有插件，两者互斥。复制前检查两个模块均存在。
- x86/x64 host 从 `resource/caret-probe-{x86,x64}.asm` 构建并嵌入探针，需要 MSVC
  MASM；构建库校验架构、布局、长度、哈希及无导入/重定位。UI-only/ARM64 跳过，
  不发布 helper EXE/DLL，见[探针说明](../resource/caret-hook-origin.md)。

## 验证命令

以下在具备 Windows/MSVC 工具链的环境执行；WSL 可调用 `cargo.exe` 和
`powershell.exe`。交叉编译不代表目标程序已运行，`cargo check` 不验证链接。

### 常规检查

```powershell
cargo.exe xtask check --target x86_64-pc-windows-msvc
cargo.exe xtask build --release --target x86_64-pc-windows-msvc
cargo.exe xtask test --target x86_64-pc-windows-msvc --features lua-ui,settings-ui --all-targets '--' --test-threads=1
cargo.exe xtask test-wasm --target x86_64-pc-windows-msvc --use-existing-wasm
cargo.exe xtask test-ui-protocol
cargo.exe xtask generate-ui-protocol
git diff --exit-code -- crates/transport/src/generated/rime.toy.ui.v1.rs
```

按需替换 target；ARM64 在 x64 环境使用 `xtask test --target <triple> --no-run`。
PowerShell 的测试参数分隔符需写为 `'--'`，避免被 shell 消耗。

### 脚本与发布包

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tests/build_scripts.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tests/test_script_args.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tests/license_inventory.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tests/build_boundaries.ps1 -Target x86_64-pc-windows-msvc
cargo.exe xtask package --target x86_64-pc-windows-msvc --version dev
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tests/package_contents.ps1 -Archive target/packages/rime.toy-dev-windows-x64.zip
```

PowerShell 完整入口为 `scripts/build.ps1 -Release -Target <triple>`、
`scripts/test.ps1 -Target <triple>` 和 `scripts/package.ps1 -Target <triple> -Version dev`。
包检查读取实际 ZIP，核对三个应用、Lua/WASM/Web 示例、默认配置来源、许可及 SHA256；
发布配置/插件来自源码示例，不读取本地运行副本，不包含词库、日志、PDB 或浏览器 profile。

### Web 与设置窗口

真实 WebView2 测试需已安装系统 Runtime，默认 ignored，必须显式运行：

```powershell
cargo.exe test --locked -p rime-toy-ui-core --features lua-ui,settings-ui --lib --target x86_64-pc-windows-msvc shell::webview::tests::real_webview_transparent_background_and_revision_bound_bridge -- --ignored --exact --nocapture --test-threads=1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/test-settings-all.ps1 -Executable target/x86_64-pc-windows-msvc/release/rime.toy.settings.exe -NoRedirect
```

设置套件串行执行原生控件、无参数启动、异步加载和绘制回归；需要交互桌面，不能与
其他桌面测试并行。场景、隔离配置及日志说明见[设置窗口](ui-settings.md#验证)。
隐藏 WebView2 测试不等于可见桌面像素、真实鼠标或 Web 冷启动验收。

## 本机 WSL 构建 WASM 的备用方式

Windows 缺少 WASM target 时，可在 WSL 使用与 rustc 匹配的 `rust-src` 从源码构建
标准库；Windows/CI 标准入口仍使用预编译 target。在仓库根目录执行：

```sh
env CARGO_HOME=/tmp/opencode/rime-toy-wasm-cargo-home RUSTC_BOOTSTRAP=1 \
  cargo build --locked -Z build-std=std,panic_abort \
  --target wasm32-unknown-unknown \
  --target-dir /tmp/opencode/rime-toy-wasm-build \
  -p rime-toy-wasm-horizontal -p rime-toy-wasm-vertical --release
```

隔离 Cargo home 用于避开用户级依赖 patch，保持 lockfile 不变；首次需准备 registry
配置、依赖缓存及匹配的 `rust-src`。`build-std` 不消除下载需求。

将该输出目录 `wasm32-unknown-unknown/release/` 下的
`rime_toy_wasm_{horizontal,vertical}.wasm` 复制到仓库
`target/wasm32-unknown-unknown/release/`，再执行：

```sh
cargo.exe xtask test-wasm --target x86_64-pc-windows-msvc --use-existing-wasm
```

## Rust 任务入口

`xtask` 为独立 workspace member，通过 Cargo alias 运行，不属于默认成员，也不成为
host/UI 的依赖。`cargo.exe xtask --help` 查看参数。

- `build` 默认启用 Lua；`--ui-features` 显式改变 UI feature。
- `test` 默认选全部原生业务包，显式 `-p` 可缩小范围；原样转发 Cargo/测试参数，
  支持 `--no-run`。`--target` 必须位于测试程序分隔符之前，默认取 Rust host。
- 构建/测试固定使用仓库 `target/`，不采用 `CARGO_TARGET_DIR`；xtask 自身在 host 运行。
- `check` 包含格式、依赖边界、许可证及工具测试，不包含严格 Clippy 或桌面套件。
- `test-ui-protocol` 默认验证 x86/x64 双向互通，可用 `--targets` 指定目标。
  `build-caret-probes --output target/caret-probes-check` 可单独校验探针。
- 下载调用 Windows `curl.exe`，解压调用 7-Zip；编译使用 Cargo/MSVC。
  host 的 `build.rs` 直接使用 `crates/build-support` 构建探针，不再转调 PS1。

### 脚本入口与 workspace 对应

| PowerShell 入口 | xtask / 作用 |
| --- | --- |
| `scripts/build.ps1` | `build`：构建三个应用，复制发布名称与配套数据 |
| `scripts/build-settings.ps1` | 单独构建 `-p rime-toy-settings` |
| `scripts/test.ps1` | `test`：默认全部原生业务包，可显式选包 |
| `scripts/build-wasm.ps1`、`scripts/test-wasm.ps1` | `build-wasm`、`test-wasm`：两个 guest 与真实模块回归 |
| `scripts/generate-ui-protocol.ps1` | `generate-ui-protocol`：生成至 `crates/transport/src/generated/` |
| `scripts/test-ui-protocol.ps1` | `test-ui-protocol`：跨位数通信和独立 UI 生命周期 |
| `scripts/package.ps1` | `package`：从发布产物、源码示例和许可证打包 |
| `scripts/prepare-librime.ps1`、`scripts/librime.ps1` | `prepare-librime`：依赖准备与架构选择 |
| `scripts/check-licenses.ps1` | `check-licenses`：许可证快照/输入清单校验 |
| `scripts/build-caret-probes.ps1` | `build-caret-probes`：独立探针校验 |
| `scripts/test-settings.ps1` / `test-settings-native.ps1` | 原生设置窗口 smoke 的公开入口/实现 |
| `scripts/test-settings-all.ps1` | 串行运行设置窗口四组检查，保存逐项结果 |

许可证材料用 `scripts/update-third-party.py` 刷新。运行配置、插件副本、词库和日志
不进入源码提交。

## 已验证范围

下表汇总已执行范围，不逐次累积测试数量或临时产物路径；不同批次结果不等于
所有平台均已通过当前源码的完整回归。

| 范围 | 已执行验证 |
| --- | --- |
| 原生构建/测试 | x86/x64 完整业务测试（含当前 Win32 设置库）、真实 librime 集成测试及 Release 构建；当前三应用 x64 Release 两种构建入口 |
| 图形/插件 | UI 公共契约、legacy 参数/逐角路径/隐藏窗口呈现、Lua 实际脚本及当前 ABI 2 WASM 两种 renderer 回归 |
| IPC | x86/x64 transport、双向跨位数通信、独立 Release UI 快照/重载/带候选切换/退出；生成代码一致性 |
| Web | 实际 WebView2 页面/消息桥/连续重建/内嵌预览测试；不包含完整桌面验收 |
| Win32 设置 | 原生控件/几何/编辑保存、异步加载、残影/边线、说明换行、合成 DPI 和预览显示；详见[迁移状态](ui-migration.md#验证状态) |
| 构建工具 | 格式/依赖边界/许可/工具单测、PowerShell 语法、Common Controls 清单及测试入口参数转发；三架构依赖图检查 |
| 发布 | x64 两种打包入口及 ZIP 内容检查，默认配置/示例来源、三应用与许可/SHA256 |

本地验证限制：

- ARM64 编译曾受缺少 MSVC `cl.exe` 阻断；本机依赖图检查不能替代编译/链接。
  远端完整矩阵以 Actions 为准。
- 本机 WASM 使用上述 WSL 备用路径；复用模块构建不验证 CI 的标准 target 源码构建。
- 严格 Clippy 尚未通过，存在条件折叠、enum 大小和生成代码警告。
- 隐藏窗口、合成 DPI、探针字节校验及故障注入不替代真实应用、跨屏、焦点、透明像素、
  设备丢失或长期热重载验收。旧设置前端的测试不计作当前 Win32 前端结果。

## CI 与发布

`.github/workflows/ci.yml` 使用 Windows x86/x64/ARM64 矩阵。三者均检查生成代码、
构建工具/脚本/许可，构建三个应用和 WASM 示例，并验证实际发布 ZIP；x86/x64 运行
原生及 WASM 回归，ARM64 交叉编译测试。独立任务验证 x86/x64 UI 协议。

普通 CI 不要求 WebView2 Runtime，不运行 ignored 的真实浏览器测试或交互桌面套件。
发布等待构建矩阵和 UI 协议任务均成功；远端结果以 Actions 为准，
触发规则见[使用指南](guide.md#ci-与发版)。
