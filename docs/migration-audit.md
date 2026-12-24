# 原版功能差异复核

2026-12-24，第三十六批对照源码，第三十七批按用户要求补齐。对照相邻 `rime.toy` 的主程序及 WeaselUI；不把 rabbit 子项目的功能当成原版 C++ 宿主功能，不把潜在扩展或架构增强算成旧功能缺口。Rune/WASM 等技术选型尚未确定。TSF 继续跳过。下表记录实现结果，均不代表桌面组合验收通过。

## 已处理的差异

| 优先级 | 功能 | 原版证据 | Rust 当前状态与建议 |
| --- | --- | --- | --- |
| 高 | `preedit_type = composition / preview / preview_all` | `../rime.toy/src/RimeWithToy.cpp:766` | 已接通：引擎提供通用 commit_preview，legacy 独立选择显示模式及格式，原 model 不变；真实 DLL 验证预览文本与呈现链路 |
| 高 | Weasel 部署互斥协作 | `../rime.toy/src/main.cpp:22`、`:169`，`trayicon.cpp:326` | 启动/启用取得同名 WeaselDeployerExclusiveMutex，冲突拒绝；停用释放，停用期间手动维护临时持有直到结束，退出/重启清理 |
| 高 | 监视方案/字典文件后自动部署 | `../rime.toy/src/RimeWithToy.cpp:169` | host/UI TOML 各自重载，其余明确列入 watch_files 的文件变化至少去抖 300ms 后自动部署；维护/停用延后，删除监听取消待处理项；不默认扫描目录 |
| 中 | 注入式 caret hook | `../rime.toy/src/caret.cpp:353` | use_caret_hook=true 时在 MTA worker 的 Win32/MSAA/UIA 回退后执行汇编源码生成的内嵌 x86/x64 原版探针，默认关闭；等待远端线程 150ms，消息失败/未知状态的单个页面保留至目标退出，避免 UI callback 尚运行时释放；具体应用、跨位数、provider 卡住和跨 DPI 待验收，ARM64 普通回退 |
| 中 | 鼠标按下→高亮，释放→提交，按压反馈 | `../rime.toy/WeaselUI/WeaselPanel.cpp:1004`、`:1036`、`:1117` | 通用 LeftPress/LeftRelease/Cancel 已接通；按压标记缩放 0.8，一秒后恢复；释放移出取消，换页/样式/目标取消旧按压；真实 DLL 验证高亮到提交，脚本 LeftClick 保留 |
| 低 | 旧字段别名 `style/text_orientation` | `../rime.toy/src/RimeWithToy.cpp:1347` | 接受 horizontal/vertical；vertical 等同启用 vertical_text，显式 layout.type 优先；非法值报错 |
| 低 | 特殊键映射完整性 | `../rime.toy/src/keymodule.cpp:9` 对照 `src/host/keyboard.rs:105` | 已补 Clear/Select/Print/Execute/Help、KP_Separator、日文转换/假名、OEM_AUTO/OEM_ENLW，并验证 keysym；实体键盘布局待验收 |
| 待评估 | 与系统输入法同时工作的处理策略 | `../rime.toy/src/main.cpp:75` | 已加入延后刷新时的 IMM 协作，单次消息上限 10ms；只保存自己关闭的窗口状态，切换/停用/维护/正常退出恢复并核对 HWND/线程/PID。消息窗口测试通过；TSF-only IME、首键竞争和权限边界仍需现场验证 |

## 不应继续标成缺失的项目

- 托盘菜单、左键切 ASCII、九种位置、同步与整程序重启已经接通；桌面组合验收继续见 desktop-acceptance.md。
- `vertical_auto_reverse` 的物理方向键映射已经修复，用户反馈“可以了”。仅记为该现场问题已确认，不扩展到所有长按、跨屏和重载组合。
- 原版 `switcher/hotkeys` 属于 librime 方案配置；未发现 C++ 宿主使用 RegisterHotKey 实现独立全局热键。需要回归验证，不能笼统写成宿主热键未迁移。
- `display_tray_icon` 已由用户确认无需迁移，本项目固定持有 host 托盘。
- `enhanced_position` 在原版只找到配置/序列化字段，没有实际定位消费逻辑；不能按字段存在就算作已实现功能。`force_dword` 是旧抗锯齿枚举哨兵值，不列作用户功能。
- 原版 WeaselUI 有 preview_mode 可拖动预览接口，但 C++ 主程序未找到启用调用；若将来做设置工具再评估。
- 每应用持久模式记忆、宿主全局热键、完整虚拟控件 session 隔离、像素自动省略、机器可读配置 Schema、Rune、IPC handshake/动作确认是另行增强或待验收边界，不直接归为已确认的原版功能缺口。
- inline_preedit 与真正应用内预编辑仍需前端输入协议支持，不能只增加 UI 配置字段；TSF 继续跳过。

## 下一步

使用同批 IPC 6 的 Release host/UI，按 desktop-acceptance.md 验收新功能与此前待测组合。注入定位与系统 IME 协作不能仅凭编译或消息替身测试标为具体应用通过；异常终止无法保证恢复系统 IME 状态。用户现有 TOML 和根目录 EXE 不自动覆盖。
