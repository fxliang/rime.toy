# Legacy 兼容与正确性复核

范围为 legacy backend、UI 基座、Windows 事件和图形资源，对照原版 `rime.toy/WeaselUI`。下文保留最初审查的故障机制与复现依据；五类问题均已有实现修复，当前状态见文末。源码行号对应审查时版本。

## 审查发现

### 1. P1：设备丢失后的 DirectComposition 重建失败

- 位置：`src/ui/backends/legacy/windows.rs:271`，尤其 `:289`。
- `recreate_device_resources` 在旧 `self.target` 仍持有相同 HWND 的 topmost target 时，先调用新 device 的 CreateTargetForHwnd；旧 target 到 `self.target = target` 时才会释放，因此永远到不了替换步骤。
- 原生最小复现确认第二次创建返回 `DCOMPOSITION_ERROR_WINDOW_ALREADY_COMPOSED (0x88980800)`；释放第一个 target 后，同一个新 device 创建成功。测试使用不可见窗口，不触发真实设备重置。
- 影响：设备移除/重置等错误触发恢复后，再次失败；后续输入也不能完成同一路径的恢复，只能靠 UI 进程重启。入口在 `present_frame` 的 `:2049` / `:2113`。
- 修复方向：明确拆卸旧 target/visual/device 的顺序，释放 HWND target 后再重建；若中间失败，要允许后续重试或触发有界 UI 重启。另补故障后主动重绘机制，不能只依赖下一次输入。

### 2. P2：本地重绘期间释放/取消被丢弃

- 位置：`src/ui/controller.rs:87`，与 `src/ui/session.rs:174` 联动。
- LeftPress 在 backend 设置 repaint_requested，controller 随即 dirty=true。UiSession 虽允许 LeftRelease/Cancel 穿过自己的 ready 检查，但 controller 在 dirty 时仍直接返回 None，事件没有到达 backend。
- 两项最小复现：①按下后、flush 前释放，没有 SelectCandidate；②按下后、flush 前 Cancel，flush 后再释放，仍然得到 SelectCandidate。
- 影响：快速点击可被吞掉；取消不会清除旧按压。当前端口发送高亮失败时也应确保按下/抬起吞键配对和本地状态一致。
- 修复方向：区分“新 model 尚未成功呈现”和“同帧本地装饰待重绘”，使 Cancel 始终能清状态；释放须按已呈现页面及原按压身份核对，不能简单放开全部 dirty 状态的命中测试。

### 3. P2：编码变化但候选相同时，旧按压仍可提交

- 位置：`src/ui/backends/legacy/mod.rs:246`、`:394`、`:567`。
- PressedCandidate 只保存 index/candidates/page/time；失效检查没有原始 preedit/组字身份。输入锚点、schema/application、候选文本和页号相同即可保留按压。
- 最小复现：preedit=a 时按下候选，更新为 preedit=ab、保持候选及页号，释放仍返回 SelectCandidate(0)。这会用更新后的 revision 发送选择，host 的旧 revision 过滤不能补救。
- 影响：按住鼠标期间继续键入、或 UI 合并跳过中间空快照时，旧按压可能选中新组字。后一种跨目标场景还受尚未实现的完整 target/session token 限制，不能声称已在真实窗口复现。
- 修复方向：按压绑定语义组字/目标标识，允许同一组字的高亮回传；原始编码、候选、页和目标变化应取消。不要绑定包含 preview_all 高亮标记的 UI 拼接字符串，否则普通高亮回传也会误取消。

### 4. P2：滚轮只在候选文字行命中时生效，未同步原版面板范围

- 位置：`src/ui/backends/legacy/mod.rs:598`。
- 所有 Wheel 都先执行 `let hit = hit?`。因此编码/AUX、面板空白、候选间隙以及全屏留白不触发导航。
- 原版 `../rime.toy/WeaselUI/WeaselPanel.cpp:921` 的 OnScroll 对面板收到的非零滚轮事件直接回调，没有候选行命中要求。应在面板接收范围内比较，不扩展到桌面其他窗口。
- 最小复现：在可见编码行内滚轮，当前返回 None；预期为 MoveCandidate/ScrollCandidates，分别遵循 paging_on_scroll。
- 修复方向：Wheel 先核对可见面板范围及候选有效性，再按配置解释方向；不要复用单个候选的命中前置条件。

### 5. P2：未迁移贴边高亮的逐角圆角和半球形规则

- 位置：`src/ui/backends/legacy/layout.rs:1059`、`src/ui/backends/legacy/display_list.rs:101`。
- 当前所有候选/选区装饰只传一个半径，渲染层对四角统一处理。没有原版 IsToRoundStruct / Hemispherical 的等价状态。
- 原版 `../rime.toy/WeaselUI/StandardLayout.cpp:243` 按首/中/末/唯一候选、编码区、横竖布局与左右列序计算各角；`WeaselPanel.cpp:779` 贴边时使用面板半径生成对应路径，阴影/背景/边框一致。
- 影响：零/小 margin、候选贴边和圆角组合仍可能出现内部缝隙或轮廓不一致。Rust 的 continuous 圆角扩展不替代这套逐角规则。
- 验证：源码结构确认缺失；尚未做新旧截图或像素对比，不把它写成已观测到的桌面像素缺陷。

## 验证记录与边界

- [最小复现源码](legacy-review-probe.rs) 保留在 docs，避免给正常测试集引入预期失败项。复制到 `tests/legacy_audit_probe.rs` 后执行：

  ```powershell
  cargo.exe test --no-default-features --features ui-runtime --test legacy_audit_probe --quiet -- --test-threads=1
  ```

- 修复前的复现覆盖快速释放、dirty 时 Cancel、新编码保留旧按压、编码区滚轮、重复 HWND 的 DComp target。DComp 复现同时验证释放旧 target 后可重新创建；没有模拟真实显卡掉线。该源码保留历史缺陷断言，不作为当前版本应通过的回归集。
- 四项 UI 状态复现通过实际 LegacyBackend / UiSession 执行；图形宿主只记录显示列表，不创建桌面候选窗口。没有安装全局 hook，没有访问引擎、用户配置、屏幕截图或剪贴板。
- 原版样式主字段、配色角色、六布局入口、preview 三模式、字体修饰、标记/翻页、深浅色选择、schema/app 覆盖均有对应入口；“字段已接入”不代表所有几何/视觉和异常路径已完成兼容。
- 仍需桌面验收的项目：按下/释放与截图/hover 的组合、多屏 DPI/工作区变化后的主动刷新、故障重绘、特殊字体 shaping/裁切、全屏和上翻组合。注入 caret 和系统 IME 属于 host 定位/协作，不把它们的未验收状态混写为 legacy 样式缺口。
- 逐角圆角规则已于 2026-12-29 补齐实现；剩余工作为真实桌面组合和像素对照验收。

## 当前修复状态

已完成以下修复：

- DComp 设备重建现在先解除并释放旧 `IDCompositionTarget`，再对同一 HWND
  调用 `CreateTargetForHwnd`；新增连续重建原生测试。真实设备移除后的桌面恢复
  仍未验收。
- legacy 按压保存原始 preedit 组字身份。输入编码变化会取消旧按压；候选高亮、
  `commit_preview` 或 `preview_all` 的显示装饰变化不会仅因显示文本变化而取消。
- legacy 滚轮先按可见 panel bounds 和候选非空判断，再解释 `paging_on_scroll`；
  面板空白、编码/AUX 区域和候选间隙可导航，面板外或零 delta 忽略。

本地重绘期间的 LeftRelease/Cancel 已由 controller 的 local repaint 状态区分，
并有快速释放/取消回归覆盖。

2026-12-29 对照两个 C++ 仓库补齐逐角圆角及 Hemispherical 路径；背景、描边和
阴影共用角标。同步修复短条使用错误半径、重复 padding、候选描边缩进、阴影留白
及透明阴影截图裁剪。默认圆角现在采用原版 0.382 控制点 Bézier；原有圆弧和连续
曲率可显式选择。实现入口为 `legacy/rounding.rs`、`legacy/layout.rs` 和
`renderers/direct_composition.rs`。测试与剩余限制见[迁移状态](ui-migration.md#legacy-对标修复2026-12-29)。
尚未完成真实新旧像素对比，不能将隐藏窗口路径/呈现测试写成桌面外观验收通过。
