# 仓库与构建产物

本目录是 `rime.toy` 仓库的 `rust` 分支 worktree，用于 Rust 重构。`rust` 使用孤立分支建立，首个提交没有父提交，不继承 C++ `master` 的历史。Rust 与 C++ worktree 共享 Git 对象和远端，各自保有独立工作区。仓库操作使用 WSL 的 `git`。

源码提交包含 Rust 代码、项目资源、示例配置和共享词典。根目录运行 EXE/DLL、实际 TOML 配置、`usr/`、`log/`、`target/`、librime 下载缓存由 `.gitignore` 排除。

通过以下命令生成发布文件：

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/build.ps1 -Release
```

产物为 `target/<target>/release/rime.toy.exe` 和 `target/<target>/release/rime.toy.ui.exe`。主程序按此名称查找同目录 UI。Cargo 包名和 host binary target 为 `rime-toy`，crate 为 `rime_toy`，UI target 为 `rime-toy-ui`，构建脚本复制为发布名称；直接使用 Cargo 构建时需要自行复制。脚本不覆盖根目录 EXE。host 配置为 `rime.toy.toml`，受版本控制的示例为 `rime.toy.toml.example`；UI 配置为 `rime.toy.ui.toml`，示例为 `rime.toy.ui.toml.example`。构建脚本仅在输出目录配置缺失时复制对应示例，不覆盖已有设置。测试只嵌入受版本控制的示例，不依赖本地运行配置。

构建脚本不指定 `-Target` 时使用本机 Rust host；所有架构均输出至 `target/<target>/release/`，不再使用原先的 `target/release/` 发布目录。librime 依赖按版本和 x86/x64/ARM64 分目录准备，由脚本临时设置链接环境，默认直连官方 GitHub Release。本地代理不会成为 CI 默认配置。三架构构建命令和环境要求见[使用指南](guide.md#构建验证)。

默认 Cargo 构建只启用 host 的 `librime`；具体 UI 后端、Wasmi 和绑定生成器由
`ui-runtime` feature 隔离。构建脚本为 UI 单独启用该 feature，UI 不链接 librime。
完整测试使用 `scripts/test.ps1 --features ui-runtime --all-targets`；
不加该 feature 时运行 host 及通用协议/接口测试。

构建测试结果见[验证记录](build-validation.md)，legacy 已知问题见[复核报告](legacy-review.md)。
