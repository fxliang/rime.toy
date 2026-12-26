# 空格放行与锁屏恢复排查

## 现象与代码证据

用户反馈：同一份用户目录在开发机正常；故障机空格有时直接进入目标应用，没有选词
上屏。开发机也观察到锁屏解锁后偶发无法输入。尚未取得故障现场的逐键日志，以下
代码问题不能直接等同于该用户故障的唯一根因。

- 空格已明确映射为 Rime keysym `0x20`，不依赖 `ToUnicodeEx`。
- 原 Rust hook 仅靠事件维护修饰键。Win+L 后在锁屏界面释放 Win，普通桌面的 hook
  可能收不到释放，后续空格便带着 SUPER 进入 Rime。引擎返回未消费时，hook 放行原始
  空格按下。相邻 C++ 实现已有 Win 键异步状态恢复，Rust 迁移时遗漏。
- 原 Rust hook 跳过全部 `LLKHF_INJECTED` 事件，改键工具注入的空格也会绕过 Rime。
- 原逐键日志没有修饰键、注入 flags 和提交长度，SendInput 返回值也没有检查，
  无法区分放行与提交注入失败。

## 本次修复

- 在 hook 事件转换前清除系统已确认松开的修饰键，保留当前事件和被 hook 拦截的
  修饰键按下状态；不根据旧异步状态覆盖当前按下/释放。
- 通用 Shift/Ctrl/Alt 事件按左右键更新状态，右 Alt 的 extended 映射同步修正。
- 仅跳过 Unicode `VK_PACKET` 与带宿主 commit 标记的自身注入，接收外部改键虚拟键。
- 逐键日志增加 `vk`、`scan`、`flags`、`modifiers` 和 `commit_units`。未转换事件、
  runtime 借用冲突、提交目标变化均有调试记录；SendInput 未完整发送时记录错误。
  不记录提交文本。

## 现场定位

在托盘打开调试日志，用 DebugView / DebugView++ 捕获故障前后的 HOST 记录。

| 日志 | 含义 |
| --- | --- |
| `KEY ... keysym=0x20 modifiers=0x0 ... result=Ok(true) commit_units=...` | 无修饰空格已送入 Rime，且引擎消费；提交长度为 0 时还需检查引擎组字/方案行为 |
| `KEY ... keysym=0x20 ... result=Ok(false)` | Rime 放行，原始空格按下进入应用；检查修饰键与方案行为 |
| `modifiers` 带 `0x1 / 0x2 / 0x4 / 0x8` | 分别为 Shift / Ctrl / Alt / Win；CapsLock 为 `0x10`，NumLock 为 `0x20` |
| `flags` 带 `0x10` | 外部软件注入；普通虚拟键也应进入 Rime |
| `KEY UNMAPPED` / `KEY SKIP runtime_busy` | 没有调用本次 Rime ProcessKey |
| `COMMIT SKIP target_changed` | 引擎有提交，但调用期间输入目标改变，拒绝注入 |
| `COMMIT INJECT ERROR` | SendInput 实际发送事件数不足；需核对目标权限等现场条件 |

应分别记录空格按下与释放。hook 仅根据按下的 consumed 决定拦截，释放会传给应用。
没有 KEY 日志本身不能证明键盘未到达 hook：还应确认调试已开启、托盘菜单已关闭，
且没有其他上游 hook 拦截该事件。

## 验证边界

2026-12-26，在 Windows x86_64 MSVC 上执行：

```text
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/test.ps1 --lib host::keyboard::tests -- --test-threads=1
结果：7 passed，0 failed。

powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/test.ps1 --lib host:: -- --test-threads=1
结果：71 passed，0 failed，4 ignored（已有的独立辅助进程 fixture）。

powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/build.ps1 -Release
结果：host/UI release 构建成功。
```

试用产物位于 `target/x86_64-pc-windows-msvc/release/rime.toy.exe`，
同目录配套 `rime.toy.ui.exe`；根目录运行 EXE 和配置未覆盖。

用户实机反馈：修复版锁屏后重新进入，可以正常输入。该反馈确认本机本次
锁屏恢复结果；未报告重复次数、具体锁屏方式及其他机器验证，不扩大为所有
锁屏组合通过。最初用户的偶发空格直出问题仍待故障机复测。

覆盖漏抬键后的空格修饰状态、真实按住及被拦截的修饰键、当前事件与异步状态的
时序、通用左右修饰键映射、外部注入空格与自身 Unicode commit 绕过。
键盘回归用例使用显式状态模拟，不安装真实桌面 hook，不代表锁屏恢复验收。

待实机验收：

- 组字前/组字中 Win+L，在锁屏界面释放 Win，解锁后重新组字并空格选词，反复测试。
  用户已确认本机锁屏后恢复正常输入；此完整操作组合与反复测试仍待确认。
- Ctrl/Alt/左右 Shift/左右 Win 快捷键后松开，再空格选词；真实按住时组合键仍保留。
- 改键工具注入空格与修饰组合键；普通 Unicode 文本注入不作为 Rime 按键再次处理。
- 空格、数字选择、鼠标选词对比；分别记录候选是否消失、是否有 commit、目标权限。

限制：不会向引擎补发丢失的释放；被本程序拦截的修饰键按下，不能仅靠系统异步状态
判断物理释放。其他程序在本 hook 之后再次拦截/改写的事件、其他 hook 顺序和真实
安全桌面切换仍需现场测试。SendInput 发送完整不等于目标应用已接受文本。
