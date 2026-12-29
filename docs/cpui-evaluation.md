# CPUI 依赖评估

评估对象为 CPUI 0.4.3，源码来自用户提供的同版本压缩包。
原型位于 [tools/cpui-settings](../tools/cpui-settings/README.md)，
使用 crates.io 固定版本，独立于主 workspace 和发布任务。

## 采用情况

CPUI 已用于独立的[通用设置窗口](ui-settings.md)，对应 `apps/settings` 的 `rime-toy-settings` 包。
`settings-ui` feature 位于共享 UI 库，用于设置预览支持。
本文保留依赖实现和旧系统兼容性的评估依据；实际应用的功能与验证结果见
[迁移状态](ui-migration.md#通用设置窗口)。原型仅用于早期评估。

## 源码核对

| 范围 | 发现 |
| --- | --- |
| 窗口 | winit 0.30.13，独立事件循环，适合先做按需启动的设置程序 |
| 普通窗口呈现 | cpui-render → softbuffer 0.4.8；Windows 使用 CreateDIBSection 和 BitBlt，无需创建 D3D 设备 |
| 字体 | HarfRust/Skrifa 等 Rust 字体整形与光栅化依赖，不能以原生控件的字体表现替代验收 |
| DPI | winit 动态解析 GetDpiForWindow、AdjustWindowRectExForDpi 和 SetProcessDpiAwarenessContext，缺失时有旧 API 回退 |
| CPU | x64 AVX2 路径有运行时检测，无 AVX2 时使用普通路径 |
| 上游 CI | Windows latest 的默认 host 构建与测试，没有完整 Windows x86/x64/ARM64 矩阵或旧版 Windows 实机验证 |
| 许可 | CPUI 为 Apache-2.0，传递依赖材料纳入仓库许可清单及 NOTICE 检查 |

以上核对没有发现与 GPUI 的 IDXGIFactory6 类似的必需 D3D 门槛，
但不构成全部 Windows API 导入审计，不能据此宣布兼容 Windows 10 1507。
独立 workspace 的 lockfile 包含其他平台的解析依赖，不等于它们进入 Windows EXE。

## 验证边界

原型的 x86 和 ARM64 `cargo check` 已通过，包含其依赖；
这证明类型检查可通过，不代表链接或目标架构运行通过。
x64 Release 构建、默认清单解析与测试 TOML 导出通过。
原型曾实际启动窗口；原型构建和启动结果不代表设置应用的控件交互验收。
x86 Debug 链接通过，并实际运行 `--export-defaults` 成功；尚未验证 x86 图形窗口。
ARM64 尚未链接或在 ARM64 设备运行。

## Gallery 产物导入检查

检查对象为用户构建的 x64 Release `gallery.exe` 完整 PE 导入表。
没有发现要求高于 Windows 10 1507 的静态导入，也没有 D3D/DXGI、
DirectWrite、WebView2 或 VC runtime DLL 静态依赖。
`WaitOnAddress` / `WakeByAddress*`、`GetPointerType` 及 `ProcessPrng`
均在 Windows 8 已提供；API-set 的名称不表示额外安装包。
PE subsystem 版本为 6.0，但这不是应用可运行于 Vista 的证明。

winit 的新版 DPI 入口动态加载，缺失时回退；
系统暗色标题栏路径只在 build 17763 起尝试，加载失败返回浅色。
CPUI 的 Direct Manipulation 触摸板 COM 创建/配置失败返回 None，回退滚轮。
因此目前没有发现必须提高项目 Windows 10 1507 兼容目标的依赖依据。
此结论限于当前产物与已检查路径，不代替 1507 的启动、字体、输入法、
无障碍及窗口交互实测，也不适用于后续任意依赖更新。

编译、链接和运行结果须分别记录；交互验收清单见原型 README。
特别需要验证中文输入法、字体回退、焦点与 Tab 导航、多屏 DPI、锁屏恢复、
滚动和屏幕阅读器，不能把窗口启动或控件存在记为验收通过。

设置应用已复用配置校验与保存接口，显示后端可用性及重启提示。
CPUI 不进入候选 renderer 或 host 的常规构建；xtask 单独构建设置应用，
CI 发布包包含 `rime.toy.settings.exe`。
