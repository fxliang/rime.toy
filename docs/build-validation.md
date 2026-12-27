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
  包含内嵌 Lua runtime。发布包包含 Lua 和 WASM 示例，无需另行安装 Lua。
  WASM 示例由构建脚本从源码生成，需要 `wasm32-unknown-unknown`。
  无法编译 WASM 时，`--use-existing-wasm` 复用对应 Debug/Release 的现成模块；
  没有模块可用时使用 `--skip-wasm`，保留输出目录已有插件。两者不能同时使用。
- x86/x64 host 从 `resource/caret-probe-{x86,x64}.asm` 生成并嵌入探针，
  需要 MSVC MASM 工具。Rust 构建库校验架构、布局、长度、哈希及无导入/重定位；
  UI-only 与 ARM64 跳过探针，不发布辅助 EXE/DLL。详见[探针说明](../resource/caret-hook-origin.md)。

## 验证命令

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
host/UI/WASM 构建、示例与配置复制、许可检查、ZIP/SHA256 及协议测试。
用户配置仅在缺失时创建，
DLL 来自对应架构的依赖目录，发布包只收录已知示例，不读取本地运行插件。
下载调用 Windows `curl.exe`，解压调用 7-Zip 24+；编译仍使用 Cargo/MSVC，
这些外部工具不随发布包分发。`build.rs` 直接使用 `crates/build-support`
发现 MASM、构建并校验探针，xtask 不再调用 PS1。

`check` 包含格式、依赖边界、许可清单和构建工具单元测试；
`check-licenses` 可单独检查许可。`build-wasm` 和 `test-wasm` 支持复用现成模块。
`test-ui-protocol` 默认验证 x86/x64 双向互通，可用 `--targets` 指定逗号分隔的目标。
`build-caret-probes --output target/caret-probes-check` 可单独校验探针。

CI 主流程已改用 xtask；原 PS1 保留作为兼容入口，并继续运行其回归测试。
许可材料刷新仍使用 `scripts/update-third-party.py`。

## 已验证范围

截至 2026-12-27，本地使用现成 WASM 产物验证：

- x86/x64 host/UI Release 构建、EXE/DLL 架构，以及真实 WASM 插件回归通过。
- 本轮构建、完整回归、WASM 回归及独立 UI/跨位数协议测试均经 xtask 执行；
  协议生成文件无差异。Rust 原生 ZIP 的路径、内容和 SHA256 已独立核对。
- 构建工具常规测试 11 项通过、1 项默认忽略；该忽略项已另行执行，
  在隔离目录中校验并解压官方 x86/x64 缓存包，未改动现用依赖。
  下载器通过本地 HTTP 用例及内容校验负向测试，未重新下载官方资产。
  Clippy 严格检查通过，原生探针的字节与原版一致。
- x86/x64 启用 `lua-ui` 的完整回归各 195 项通过、7 项忽略，集成测试通过；
  Lua 示例使用实际清单并校验 settings，覆盖渲染、空状态和滚轮。
- host-only 和真实 librime 集成回归通过；
  x86/x64 独立 UI、传输和双向跨位数协议回归通过。
- ARM64 三方依赖准备、架构校验及 `cargo check --all-targets` 通过；
  链接、打包与运行尚未验收。
- 脚本回归覆盖官方源、代理与 CI 隔离、target 隔离、错误 DLL 架构拒绝、
  PowerShell 参数转发与环境恢复。依赖边界检查覆盖 host 排除 UI runtime/codegen、
  UI 排除 librime。
- x86/x64 探针生成结果与原版字节一致，篡改指令的负向检查被拒绝；
  不代表真实应用注入、跨位数或超时恢复已通过桌面验收。
- 许可清单及拒绝用例通过；x86/x64 ZIP 已校验完整性、SHA256、
  EXE/DLL 架构、Lua/WASM 示例与源产物一致性、默认配置和版权材料。
- x64 `-SkipWasm` 构建通过；将 WASM 脚本的 Cargo 参数设为不存在的命令，
  `-UseExisting` 仍能复制成功，确认复用路径不调用 WASM 编译器。
- 本次未验证 WASM target 安装及默认 WASM 源码构建，仍待可用工具链或 CI 验证。

## CI 与发布

`.github/workflows/ci.yml` 配置 x86/x64/ARM64 矩阵：x86/x64 运行回归，
ARM64 交叉编译测试；独立任务验证 UI 协议。当前变更的远端结果需以 Actions 为准。
发布触发规则与打包命令见[使用指南](guide.md#ci-与发版)。

打包从受跟踪示例生成默认配置，按指定架构复制运行库和已知示例插件，
附 `LICENSE.txt`、第三方许可快照及实际 Rust 工具链的标准库版权声明。
不包含运行配置、用户词库、日志、PDB 或构建中间文件。
许可清单覆盖锁定 Cargo 依赖及上游资源，并校验来源与内容哈希。
