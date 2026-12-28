# CPUI 设置窗口试验

独立 Cargo workspace，固定 CPUI 0.4.3，不进入 host/UI 依赖、默认构建或发布包。
直接读取 `examples/lua-backends/abc.lua/backend.toml`，按 settings 生成
文本、数字、布尔、枚举控件。当前仅支持这个 Lua 示例，不连接运行中的 UI。

在仓库根目录运行：

```powershell
cargo build --manifest-path examples/cpui-settings/Cargo.toml --release --target x86_64-pc-windows-msvc --target-dir target/cpui-evaluation
.\target\cpui-evaluation\x86_64-pc-windows-msvc\release\rime-toy-cpui-evaluation.exe
```

“导出测试配置”写入 `target/cpui-evaluation/settings-export.toml`；
不会读取、覆盖或应用用户运行配置。恢复默认值仅改变表单。
`--export-defaults` 可在不创建窗口的情况下检查清单解析及 TOML 导出。
正式设置窗口仍需接入现有配置校验、原子保存和重载控制面。

手工检查：

- 中文字体、输入法组字/提交、光标、选区、复制粘贴及撤销。
- Tab/Shift+Tab、空格、方向键与下拉列表的键盘操作。
- 缩小窗口后的滚动、100%/150%/200% DPI、多屏移动。
- 明暗主题、锁屏恢复、关闭/重新打开。
- 屏幕阅读器能否读出字段名称、当前值及操作。

自动化编译或窗口创建不代表以上项目通过。上游“Windows 10”声明没有细分版本，
当前不能据此承诺 Windows 10 1507 兼容。

源码评估使用用户提供的 `cpui-0.4.3.zip`，解压至 `target/cpui-evaluation-source/`；
原型依赖使用 crates.io 发布的同版本，避免依赖本地解压路径。
CPUI 及其渲染库使用 Apache-2.0，采用前须将完整依赖许可纳入正式分发清单。
