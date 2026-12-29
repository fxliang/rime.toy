# 构建与验证

环境要求和三架构构建命令见[使用指南](guide.md#构建验证)，
UI 功能与桌面验收边界见[迁移状态](ui-migration.md)。

## 可复现构建

- librime 固定为官方 [1.19.0 Release](https://github.com/rime/librime/releases/tag/1.19.0)。
  `scripts/librime-assets.json` 记录资产 SHA256、Rust target 和 PE machine 映射；
  准备脚本校验下载、必要文件及 DLL 架构。
- 依赖按版本和架构保存在 `third_party/librime/<version>/<arch>/dist`。
  build/test 任务显式选择 target，为子进程设置相应链接环境；
  产物进入 `target/<target>/{debug,release}/`。
- 下载默认使用官方源，不自动切换代理。可选 URL 前缀代理只在显式启用时使用，
  CI 不接受该配置。解压要求 7-Zip 24 或更新版本。
- 默认 host 仅启用 `librime`；构建任务默认 UI 使用 `--no-default-features --features lua-ui`，
  包含内嵌 Lua runtime；设置程序单独使用 `settings-ui,lua-ui` 构建。
  xtask/PowerShell 完整构建和 CI 默认包含 host、UI、settings 三个 EXE，
  打包时逐一校验目标架构，缺少设置程序即失败。
  发布包包含 Lua 和 WASM 示例，无需另行安装 Lua。
  WASM 示例由构建脚本从源码生成，需要 `wasm32-unknown-unknown`。
  无法编译 WASM 时，`--use-existing-wasm` 复用对应 Debug/Release 的现成模块；
  没有模块可用时使用 `--skip-wasm`，保留输出目录已有插件。两者不能同时使用。
- Release 对依赖启用 `opt-level = "z"`，并使用 full LTO 和符号剥离；
  Debug 测试和本项目自身 Release 优化等级不受影响。
- x86/x64 host 从 `resource/caret-probe-{x86,x64}.asm` 生成并嵌入探针，
  需要 MSVC MASM 工具。Rust 构建库校验架构、布局、长度、哈希及无导入/重定位；
  UI-only 与 ARM64 跳过探针，不发布辅助 EXE/DLL。详见[探针说明](../resource/caret-hook-origin.md)。

## 验证命令

### Workspace 拆分验证（2026-12-29，Windows x64）

```powershell
cargo.exe xtask build --release --target x86_64-pc-windows-msvc --use-existing-wasm
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/test.ps1 -Target x86_64-pc-windows-msvc --features lua-ui,settings-ui --all-targets --quiet '--' --test-threads=1
cargo.exe xtask check --target x86_64-pc-windows-msvc
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tests/test_script_args.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tests/build_boundaries.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/generate-ui-protocol.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/test-ui-protocol.ps1 -Targets x86_64-pc-windows-msvc -UseExistingWasm
cargo.exe xtask test-wasm --target x86_64-pc-windows-msvc --use-existing-wasm
```

- 三个应用 Release 构建和发布名复制通过，产物位于 `target/x86_64-pc-windows-msvc/release/`。
- 完整原生测试：241 passed、7 ignored，包含三个真实 librime 集成测试。
  分包结果：host 75 + 集成 3，platform 1，protocol 2，settings 5，transport 19，UI 130，graphics 6。
- `xtask check` 的格式、依赖边界、许可证清单、工具测试通过；工具测试另计 12 passed、1 ignored。
  host 不包含 UI 实现/Wasmi/CPUI，候选应用不包含 librime/CPUI，设置应用不依赖 host/候选应用。
- PowerShell 选包与参数转发检查通过。协议生成结果与迁移前文件按换行归一化后逐字节一致。
- 独立 Release UI 的 legacy/win10/abc/eleven/WASM 横排及竖排快照、重载、退出检查通过；
  eleven/WASM 带候选切换检查通过。真实 WASM 模块切换/点选/重载/非法模块回归另计 1 passed。
- 本批复用既有 ABI 2 WASM 构建产物，未重新编译 guest 模块；未执行 x86/ARM64、跨位数或真实桌面验收。
  一次并发启动 xtask 测试因正在运行的 `xtask.exe` 被 Windows 锁定而无法重编译；
  完整测试改用同等选包的 PowerShell 入口通过，随后 xtask 检查和 WASM 任务通过。

### CI 入口核对（2026-12-29）

- 对照 `.github/workflows/ci.yml` 核对 xtask 的 package、feature、生成代码路径、
  测试 fixture 名称、产物名称和打包目录；未发现 workspace 迁移残留的旧路径。
- x86/ARM64 三应用依赖边界检查通过；两个 WASM guest 的依赖图只包含 SDK、图形契约及
  序列化依赖，没有引入 Windows 应用库。Cargo.lock 外部包版本、来源和 checksum 与迁移前一致。
- `tests/build_scripts.ps1`、`tests/license_inventory.ps1` 通过。
  x86 使用 CI 同等 xtask 参数执行完整原生测试：241 passed、7 ignored，包含三个真实 librime 集成测试。
  x64 `xtask package --version ci-layout-check` 通过，检查了三个 EXE、DLL、示例配置、
  Lua/WASM 插件及 ZIP SHA256；打包不包含本地 `usr/` / `log/`。
- 修复原有发布依赖缺口：release 同时等待 build 与 ui-protocol，协议任务失败时阻止发布。
- `xtask test-ui-protocol --use-existing-wasm` 完整通过：x86/x64 Release 候选 UI 构建、
  两架构各 19 项 transport 测试、独立 UI 六种后端快照/重载/退出，以及
  x64→x86、x86→x64 双向跨进程协议往返；WASM 模块复用既有 ABI 2 产物。
- 设置窗口桌面 smoke 使用 `scripts/test-settings-all.ps1 -Executable target/x86_64-pc-windows-msvc/release/rime.toy.settings.exe`
  串行运行 15 个隔离场景全部通过，覆盖原生控件输入、滚轮及 `-Overlap`、原生/Lua/WASM 预览、
  页面切换、固定窗口、生命周期/主题切换、插件重绘、透明预览、示例配置模板等；
  日志和结果保存在 `target/settings-suite-*`。
  测试脚本改用 UIA 控件位置映射原生消息、Unicode 输入注入及逐次前台激活，
  修复了旧硬编码坐标和标题栏/前台被其他窗口干扰导致的假失败，未改设置应用代码。
  这批是现有桌面 smoke，不等同于完整键盘输入、屏幕阅读器或真实多屏验收。
- 本机 ARM64 完整测试编译在 mlua-sys 的 C 编译阶段因缺少 `cl.exe` 阻塞；
  Windows WASM target 安装因工具链镜像下载连接失败阻塞。CI 分别安装 ARM64 C++ tools、
  初始化 `amd64_arm64` 环境及安装 `wasm32-unknown-unknown`，这些本机失败不等于 CI 代码失败。
  GitHub 托管环境的完整矩阵结果仍需推送后确认。

### Legacy 对标验证

2026-12-29 legacy 对标修复的本地 Windows x64 验证：

```powershell
cargo.exe test --locked -p rime-toy -p rime-toy-ui-core -p rime-toy-settings -p rime-toy-protocol -p rime-toy-transport --no-default-features --features lua-ui,settings-ui --lib -- --test-threads=1
cargo.exe test --locked -p rime-toy-ui-graphics
cargo.exe build --locked -p rime-toy-ui -p rime-toy-settings --release --target x86_64-pc-windows-msvc --no-default-features --features lua-ui,settings-ui --bin rime-toy-ui --bin rime-toy-settings
```

以上命令已按 workspace 拆分更新选包参数；拆分前参数读取对标的结果分别为 202 passed / 6 ignored 与 6 passed。包含负值
容错、字号回退、六布局及设置模型回归；另有 16 种逐角组合、三种曲线、
100%/125%/150% DPI 的原生路径及隐藏窗口呈现；未执行新旧桌面截图像素对比。
UI 和设置程序 x64 Release 构建通过，产物在 `target/x86_64-pc-windows-msvc/release/`；
本批 x86/ARM64 验证仍待完成。

在具备相应工具链的 Windows 环境执行；将 target 替换为待验证架构。
PowerShell 的测试参数分隔符使用引号，避免被 shell 消耗：

```powershell
cargo xtask check --target x86_64-pc-windows-msvc
cargo xtask build --release --target x86_64-pc-windows-msvc
cargo xtask test --target x86_64-pc-windows-msvc --features lua-ui --all-targets '--' --test-threads=1
cargo xtask test-wasm --target x86_64-pc-windows-msvc
cargo xtask test-ui-protocol
cargo xtask generate-ui-protocol
```

交叉编译测试使用 `cargo xtask test --target <triple> --no-run --features lua-ui --all-targets`；
只有目标架构兼容的环境才运行测试。`cargo check` 不验证最终链接或运行行为。

## 本机 WSL 构建 WASM 的备用方式

Windows 工具链缺少 WASM target 时，可在 WSL 使用与 rustc 匹配的 `rust-src`
从源码构建标准库。2026-12-28 已通过此方式重编译当前 ABI 2 的两个示例，
并在 Windows 运行真实模块回归。Windows/CI 的标准入口仍使用预编译 target。

在仓库根目录的 WSL shell 执行：

```sh
env CARGO_HOME=/tmp/opencode/rime-toy-wasm-cargo-home RUSTC_BOOTSTRAP=1 \
  cargo build --locked -Z build-std=std,panic_abort \
  --target wasm32-unknown-unknown \
  --target-dir /tmp/opencode/rime-toy-wasm-build \
  -p rime-toy-wasm-horizontal -p rime-toy-wasm-vertical --release
```

示例中的隔离 Cargo home 用于避开其他项目的用户级依赖 patch，保持本仓库
lockfile 不变。首次使用时需准备该目录的 registry 配置和依赖缓存；
已有缓存可复用，目录被清理后需重新准备。

将 `/tmp/opencode/rime-toy-wasm-build/wasm32-unknown-unknown/release/` 下的
`rime_toy_wasm_{horizontal,vertical}.wasm` 复制到仓库
`target/wasm32-unknown-unknown/release/` 后，执行：

```sh
cargo.exe run --locked -p xtask -- test-wasm \
  --target x86_64-pc-windows-msvc --use-existing-wasm
```

此时 `--use-existing-wasm` 复用刚从当前源码构建的模块，同步至 x64 Release
的 `backend/` 并运行真实 Windows 插件回归。依赖均已缓存时可追加 `--offline`；
`build-std` 本身不消除依赖下载需求。

## Rust 任务入口

仓库提供独立的 `xtask` workspace member，通过 Cargo alias 运行，
无需安装 cargo-make。它不属于默认构建成员，也不成为 host/UI 的依赖。
在 Windows PowerShell 中运行：

```powershell
cargo xtask --help
cargo xtask build --release --target x86_64-pc-windows-msvc --use-existing-wasm
cargo xtask test --target x86_64-pc-windows-msvc --features lua-ui --all-targets '--' --test-threads=1
cargo xtask package --target x86_64-pc-windows-msvc --version dev
cargo xtask prepare-librime --target i686-pc-windows-msvc
```

`build` 默认启用 Lua；正常构建 WASM 不需要 `--use-existing-wasm`，
无工具链及产物时可改用 `--skip-wasm`。`--ui-features` 可显式改变 UI feature。
`test` 原样转发 Cargo 和测试程序参数，支持 `--no-run`；`--target`
必须在测试程序的 `'--'` 之前指定，默认取 `rustc` host。
所有构建/测试产物固定在仓库 `target/`，不采用 `CARGO_TARGET_DIR`；
交叉构建使用任务参数 `--target`，xtask 自身运行在 host。

Rust 管理参数、librime 下载校验与准备状态、PE 架构校验、子进程环境、
host/UI/settings/WASM 构建、示例与配置复制、许可检查、ZIP/SHA256 及协议测试。
用户配置仅在缺失时创建，
DLL 来自对应架构的依赖目录，发布包只收录已知示例，不读取本地运行插件。
下载调用 Windows `curl.exe`，解压调用 7-Zip 24+；编译仍使用 Cargo/MSVC，
这些外部工具不随发布包分发。`apps/host/build.rs` 直接使用 `crates/build-support`
发现 MASM、构建并校验探针，xtask 不再调用 PS1。

`check` 包含格式、依赖边界、许可清单和构建工具单元测试；
`check-licenses` 可单独检查许可。`build-wasm` 和 `test-wasm` 支持复用现成模块。
`test-ui-protocol` 默认验证 x86/x64 双向互通，可用 `--targets` 指定逗号分隔的目标。
`build-caret-probes --output target/caret-probes-check` 可单独校验探针。

CI 使用 xtask，PowerShell 入口提供相应的 build/test/package、WASM 和协议任务；
两者默认 UI feature 均为 `lua-ui`。WASM 复制前检查两个模块均存在，
避免缺少文件时只更新一半。许可材料刷新使用 `scripts/update-third-party.py`。

### 脚本入口与 workspace 对应

| PowerShell 入口 | xtask / 作用 |
| --- | --- |
| `scripts/build.ps1` | `build`：分别选中 host、candidate、settings 包，复制发布名称与配套数据 |
| `scripts/build-settings.ps1` | 单独构建 `-p rime-toy-settings`；xtask 完整 build 已包含它 |
| `scripts/test.ps1` | `test`：默认选择全部原生应用和业务库；显式 `-p` 指定包 |
| `scripts/build-wasm.ps1` | `build-wasm`：只选择两个 WASM guest 包 |
| `scripts/test-wasm.ps1` | `test-wasm`：执行 UI 库 `shell::backend_host` 中的真实模块回归 |
| `scripts/generate-ui-protocol.ps1` | `generate-ui-protocol`：生成至 `crates/transport/src/generated/` |
| `scripts/test-ui-protocol.ps1` | `test-ui-protocol`：transport 夹具负责跨位数通信，host 夹具负责独立 UI 生命周期 |
| `scripts/package.ps1` | `package`：使用既有发布产物、源码示例及许可证，文件布局不受源码目录变化影响 |
| `scripts/prepare-librime.ps1`、`scripts/librime.ps1` | `prepare-librime`：依赖准备与架构选择，路径仍为 `third_party/librime/` |
| `scripts/check-licenses.ps1` | `check-licenses`：校验许可证快照与输入清单 |
| `scripts/build-caret-probes.ps1` | `build-caret-probes`：独立探针校验；host build.rs 直接调用共享 Rust 构建库 |
| `scripts/test-settings.ps1` | 设置窗口桌面 smoke 工具，接受显式 EXE；不属于 xtask 单元测试 |
| `scripts/test-settings-all.ps1` | 串行运行全部设置窗口 smoke 场景，隔离配置并保存逐项日志与结果 |

目录整理后已检查全部 `scripts/`、`tests/` PowerShell 文件的语法，README 与当前文档的
本地链接目标均存在；这些静态检查不等于所有桌面 smoke 选项均已执行。

构建只更新 `target/<target>/`。手工更新运行目录前应备份现有文件，
同步主程序、UI、DLL 和整套 backend，并按新示例迁移用户配置；
本地 `backend/`、运行配置、词库和日志不进入源码提交。

## 已验证范围

以下保留 2026-12-28 批次结果；workspace 拆分后的最新验证见本文前面的
“Workspace 拆分验证”和“CI 入口核对”，不以历史结果代替当前验证。

| 范围 | 实际结果 |
| --- | --- |
| Windows 完整测试 | x86/x64 `xtask test --features lua-ui --all-targets` 各 211 项库测试通过、7 项忽略，另有 3 项真实 librime 集成测试通过 |
| UI-only 与公共契约 | x86/x64 `lua-ui` 库测试各 183 项通过、6 项忽略，含桌面环境暂不可用和瞬时呈现错误重试；graphics 5 项通过，SDK 编译及 doc-test 通过 |
| WASM | 当前 SDK/示例经 WSL build-std 重编译；x86/x64 xtask、x64 PowerShell 真实模块回归通过，覆盖 HWND Direct2D 和 DirectComposition |
| 协议与独立 UI | x86/x64 transport、独立 Release UI 启动/重载/带候选切换/退出及双向跨位数通信通过；x64 PowerShell 协议入口通过 |
| 构建 | x64 host/UI、x86 UI Release 构建通过；x64 发布别名、模块与清单已逐字节核对 |
| 打包 | x64 xtask ZIP 实际包含 `rime.toy.exe`、`rime.toy.ui.exe`、`rime.toy.settings.exe` 及依赖许可材料；历史 PowerShell ZIP 文件集合对比通过（仅工具链说明文件换行编码不同）；四个插件为 ABI 2，无运行数据或 PDB |
| 构建工具 | xtask check 的格式、依赖边界、许可及工具测试通过；构建支持库 1 项、xtask 11 项通过，1 项环境测试忽略 |
| PowerShell 检查 | 官方源与代理隔离、target/DLL 架构、参数转发及环境恢复、许可证负向检查通过；缺少第二个 WASM 模块时不覆盖旧文件 |
| 协议生成 | 重新生成后无源码差异 |

本地验证限制：

- ARM64 `--no-run` 被缺少 ARM64 MSVC `cl.exe` 阻断，当前变更尚未通过本机
  编译/链接验证。CI 安装 ARM64 C++ tools 并使用 `amd64_arm64`，结果待远端确认。
- Windows 原生 WASM target 的安装和默认源码构建未在本机验证；本地使用上述
  WSL 备用路径，CI 使用标准 target。
- 严格 Clippy 尚未通过，存在 `collapsible_if`、enum 大小及生成代码等警告；
  `xtask check` 通过不代表 Clippy 通过。
- 自动化隐藏窗口、模拟 DPI、探针字节校验和错误注入不能代替真实应用、跨屏、
  焦点、透明像素、设备丢失或长期热重载验收，详见[桌面清单](desktop-acceptance.md)。

## CI 与发布

`.github/workflows/ci.yml` 配置 x86/x64/ARM64 矩阵：x86/x64 运行回归，
ARM64 交叉编译测试；独立任务验证 UI 协议。当前变更的远端结果需以 Actions 为准。
发布触发规则与打包命令见[使用指南](guide.md#ci-与发版)。

打包从受跟踪示例生成默认配置，按指定架构复制运行库和已知示例插件，
附 `LICENSE.txt`、第三方许可快照及实际 Rust 工具链的标准库版权声明。
不包含运行配置、用户词库、日志、PDB 或构建中间文件。
许可清单覆盖锁定 Cargo 依赖及上游资源，并校验来源与内容哈希。
