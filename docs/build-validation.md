# 构建与验证

环境要求和三架构构建命令见[使用指南](guide.md#构建验证)，
UI 功能与桌面验收边界见[迁移状态](ui-migration.md)。

## 可复现构建

- librime 固定为官方 [1.19.0 Release](https://github.com/rime/librime/releases/tag/1.19.0)。
  `scripts/librime-assets.json` 记录资产 SHA256、Rust target 和 PE machine 映射；
  准备脚本校验下载、必要文件及 DLL 架构。
- 依赖按版本和架构保存在 `third_party/librime/<version>/<arch>/dist`。
  build/test 脚本显式选择 target，临时设置相应链接环境并在退出时恢复；
  产物进入 `target/<target>/{debug,release}/`。
- 下载默认使用官方源，不自动切换代理。可选 URL 前缀代理只在显式启用时使用，
  CI 不接受该配置。解压要求 7-Zip 24 或更新版本。
- 默认 host 仅启用 `librime`；构建脚本默认 UI 使用 `--no-default-features --features lua-ui`，
  包含内嵌 Lua runtime。发布包包含 Lua 和 WASM 示例，无需另行安装 Lua。
  WASM 示例由构建脚本从源码生成，需要 `wasm32-unknown-unknown`。
  无法编译 WASM 时，`-UseExistingWasm` 复用对应 Debug/Release 的现成模块；
  没有模块可用时使用 `-SkipWasm`，保留输出目录已有插件。两者不能同时使用。
- x86/x64 host 从 `resource/caret-probe-{x86,x64}.asm` 生成并嵌入探针，
  需要 MSVC MASM 工具。脚本校验架构、布局、长度、哈希及无导入/重定位；
  UI-only 与 ARM64 跳过探针，不发布辅助 EXE/DLL。详见[探针说明](../resource/caret-hook-origin.md)。

## 验证命令

在具备相应工具链的 Windows 环境执行；将 target 替换为待验证架构。
PowerShell 的测试参数分隔符使用引号，避免被 shell 消耗：

```powershell
./scripts/build.ps1 -Release -Target x86_64-pc-windows-msvc
./scripts/test.ps1 -Target x86_64-pc-windows-msvc --lib
./scripts/test.ps1 -Target x86_64-pc-windows-msvc --features lua-ui --all-targets '--' --test-threads=1
./scripts/test-wasm.ps1 -Target x86_64-pc-windows-msvc
./scripts/test-ui-protocol.ps1
./tests/build_boundaries.ps1 -Target x86_64-pc-windows-msvc
./tests/build_scripts.ps1
./tests/test_script_args.ps1
./scripts/check-licenses.ps1
./tests/license_inventory.ps1
```

交叉编译测试使用 `scripts/test.ps1 -Target <triple> -NoRun --features lua-ui --all-targets`；
只有目标架构兼容的环境才运行测试。`cargo check` 不验证最终链接或运行行为。

## 已验证范围

截至 2026-12-27，本地使用现成 WASM 产物验证：

- x86/x64 host/UI Release 构建、EXE/DLL 架构，以及真实 WASM 插件回归通过。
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
