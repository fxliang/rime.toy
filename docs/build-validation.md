# 三架构依赖与下载验证

2026-12-24，librime 固定为官方 [1.19.0 Release](https://github.com/rime/librime/releases/tag/1.19.0)。

## 实现

- `scripts/librime-assets.json` 保存官方 MSVC x86/x64/ARM64 六个资产的 SHA-256，以及 Rust target 与 PE machine 的映射。
- `prepare-librime.ps1` 默认直连官方 Release。只在本地显式传 `-Proxy` 或设置 `RIME_TOY_GITHUB_PROXY` 时包裹资产 URL；CI 忽略本地环境变量，拒绝显式代理参数。不会自动回退到代理。
- 依赖位于 `third_party/librime/1.19.0/<arch>/dist`，下载和解压缓存按架构隔离。准备完成前检查头文件、导入库、DLL 存在，并核对 DLL 架构。
- build/test 脚本显式传递 Rust target，临时设置对应依赖路径后恢复环境。所有产物按 target 输出，防止开发机已有环境变量和其他架构缓存影响选择。
- Windows SDK 的 `rc.exe` 按构建主机架构寻找；`.res` 不区分目标架构。
- 选择 PATH 中 24 或更新版本的 7-Zip。实际发现旧版 19 无法解压官方 ARM64 包中的部分工具，新版 24.08 解压成功。

## 已验证

- x86、x64、ARM64 的六个官方压缩包均已通过固定 SHA-256 校验，分别解压并通过文件完整性及 DLL PE machine 检查。
- `tests/build_scripts.ps1` 通过：默认官方 URL、本地显式代理、CI 隔离、拒绝 CI 显式代理、三目标目录隔离、拒绝错误 DLL 架构与不支持的 target。
- x64 host/UI Release 在 `target/x86_64-pc-windows-msvc/release/` 构建成功。构建前故意传入错误的两个 LIBRIME 路径，脚本仍选用目标依赖，成功退出后恢复原环境值。
- 补装 x86 Rust 标准库后，修复 `NOTIFYICONDATAW` 在 x86 上按 1 字节对齐引发的 `E0793`：提示/通知文本先在局部 UTF-16 数组中生成，再按值写回字段；不创建 packed 字段引用，也不新增 unsafe。x86 host/UI Release 已在 `target/i686-pc-windows-msvc/release/` 构建成功。
- x86 输出的 host EXE、UI EXE 和 rime.dll 均检查为 PE machine `0x014c`。x64 的 9 项托盘回归测试通过；UTF-16 文本保留 NUL 终止、不截断代理对，并覆盖零容量与单元素数组边界。
- x86 `scripts/test.ps1 -Target i686-pc-windows-msvc --all-targets --quiet -- --test-threads=1` 通过 205 项库测试（5 项忽略）及 3 项真实 librime 集成测试。测试辅助 IMM 窗口同时修正了 `Get/SetWindowLongPtrW` 在 x86 中映射为 i32 签名的类型差异。
- `scripts/test.ps1 -Target x86_64-pc-windows-msvc --all-targets --quiet -- --test-threads=1` 通过 205 项库测试（5 项忽略）及 3 项真实 librime 集成测试，验证 Cargo 参数与测试程序参数的分隔仍有效。
- PowerShell 语法检查、Rust 格式检查、Git diff 空白检查通过。

## 限制

- 首轮安装 x86/ARM64 标准库时，配置的 Rust 镜像连接失败；之后本机已补装 x86 并完成 Release 构建。ARM64 仍只有依赖准备验证，未完成项目编译或运行验收。
- GitHub Actions 已配置三架构矩阵，使用对应 Rust target、MSVC C++ 工具、Windows SDK、libclang 与新版 7-Zip，并调用带 `-Target` 的脚本；远端执行结果仍需首轮 CI 验证。
- 不在不支持目标架构的主机上宣称测试已运行。交叉编译测试可使用 `scripts/test.ps1 -Target <triple> -NoRun`。

## 汇编 caret 探针接续

- `resource/caret-probe-{x86,x64}.asm` 维护原版探针汇编；`build.rs` 在 x86/x64 host 的 `librime` 构建中自动运行 `scripts/build-caret-probes.ps1`，生成 bin 并嵌入主程序。UI-only/ARM64 跳过汇编，不要求额外 Rust target。
- 独立生成已验证：x86 1266 字节、x64 1472 字节，SHA-256 与原版完全一致；两套生成字节均与 Git 原始 bin 逐字节对照通过。汇编中的偏移断言保证入口/布局，构建脚本检查 PE machine、长度、完整哈希及无导入/基址重定位。中间 PE 的 linker 调试元数据不提取。负向检查在临时副本中改动一条等长指令，确认脚本因 SHA-256 不符而失败，且没有写出 bin。
- 移除 Rust helper crate、workspace 配置、辅助进程/共享映射流程及 `-CaretTargets`；不提交 bin，不发布 probe EXE/DLL。主程序恢复原版内存写入、远端线程和结果读取的权限需求。
- 超时清理补强：远端退出码 3 表示消息等待失败，UI hook 可能仍执行；该单页及未知状态页保留到目标退出，pending 期间不新增探针。普通未完成线程只在确认安全退出后清理。新增测试用本测试进程的数据页和普通本地线程验证“线程已退出但消息超时页不可释放”，不向桌面应用注入。
- x86/x64 分别执行 `scripts/test.ps1 -Target <triple> --all-targets --quiet -- --test-threads=1`：每架构 206 项库测试通过（5 项 fixture 忽略），3 项真实 librime 集成测试通过。Rust 格式、Git diff 空白及既有 PowerShell 构建脚本检查通过。
- x86/x64 的 `scripts/build.ps1 -Release -Target <triple>` 均通过。逐个检查发布 host/UI EXE 的 PE machine 正确，两套原版探针字节均存在于 host，UI EXE 不含探针；对应最新 Cargo 输出目录也确认 host 有两个 bin、UI-only 没有 bin。两个发布目录均无旧 `caret` 辅助程序目录。
- 再次安装 ARM64 Rust 标准库仍因配置的清华镜像连接重置（os error 10054）失败；MSVC 14.41.34120 的 ARM64 链接器/库也仍缺失。ARM64 保留普通定位回退，未完成项目编译/运行验收。
- 下一步桌面验收：真实 x86/x64 应用、x64 host 对 x86 应用、跨 DPI、切窗及已经进入 COM provider 的超时。此前 Rust helper 的测试结果不作为当前汇编注入路径的桌面验收。

## CI 与打包

- PowerShell 7 调用测试脚本时，测试参数前的分隔符必须写成 `'--'`：
  `./scripts/test.ps1 -Target i686-pc-windows-msvc --all-targets --quiet '--' --test-threads=1`。
  未加引号的 `--` 会被 PowerShell 消耗，导致 Cargo 将 `--test-threads` 误读为自身选项。
  `tests/test_script_args.ps1` 在 PowerShell 7 和 Windows PowerShell 5.1 验证了
  引号分隔符、数组转发、ARM64 `-NoRun` 和调用环境恢复；CI 已加入该回归检查。
- 使用上述修正命令在本地 PowerShell 7 完成 x86 全量测试：206 项库测试通过、
  5 项忽略，3 项 librime 集成测试通过。
- 修正分隔符后远端 CI 已进入测试阶段；x64 在真实 DirectWrite 字体测量测试中，
  因 runner 的 emoji 回退字体报告额外 ink overhang，使自动列宽比固定公式多出约
  0.99px 而失败。该测试改为断言与字体无关的自动盒最小尺寸、命中框尺寸和单行度量，
  允许实际字体 overhang 造成的亚像素扩展；待推送后复跑确认。

- `.github/workflows/ci.yml` 使用 x86/x64/ARM64 矩阵，全部成功后，分支推送或手动构建更新 `latest` 滚动预发布，`v*` tag 发布对应版本；PR 只验证和上传 artifacts。发布包含三个架构、源码和校验文件。
- `scripts/package.ps1` 已在本地完成 x86/x64 打包验证：EXE/DLL 架构正确，配置来自受跟踪示例，许可证与 master 一致，不包含用户数据、日志、PDB、构建中间文件或旧前端 YAML。
- 工作流 YAML、PowerShell 和 Bash 片段语法检查通过；远端 GitHub Actions 首轮执行、ARM64 交叉编译及真实 ARM64 运行仍未验收。

## 第三方声明验证

- `licenses/rust.md` 与 `licenses/rust.txt` 覆盖 `Cargo.lock` 中全部 75 个第三方 crate，
  许可文本从通过 lockfile SHA-256 校验的 Cargo 原始归档读取，含嵌套 Unicode 许可。
- 通过 `gh api` 收集 23 份上游许可和作者文件，保存精确提交及来源；
  librime 插件按官方 `version-info.txt` 记录，Lua 浮动依赖的版本追溯限制已在声明中说明。
- 清单检查和回归通过：有效清单与 CRLF 检出可接受；新增、修改、缺失共享数据，
  修改或缺失许可文本均被拒绝。
- x86/x64 实际 ZIP 已逐份核对第三方声明、全部许可快照、工具链标准库版权文档与校验文件。
  本轮未重建程序或运行桌面功能验收，ARM64 打包仍待 CI。
