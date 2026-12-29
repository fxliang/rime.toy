# 通用 UI 设置窗口

`rime.toy.settings.exe` 是按需运行的独立 Win32 程序，使用系统控件和少量 GDI 背景绘制。
Cargo 包为 `rime-toy-settings`，复用 UI 库的 `settings-ui` 预览支持；host 和候选 UI
不依赖设置应用。当前只有一个设置前端，不依赖额外的窗口工具包。

## 构建与启动

```powershell
.\scripts\build-settings.ps1 -Release -Target x86_64-pc-windows-msvc
.\target\x86_64-pc-windows-msvc\release\rime.toy.settings.exe
```

`cargo.exe xtask build --release --target <triple>` 和 `.\scripts\build.ps1 -Release`
默认构建 host、候选 UI 和设置程序；CI 三架构发布包包含 `rime.toy.settings.exe`。
产物写入 `target/<target>/release/`，不覆盖根目录运行文件。

默认读取 EXE 旁的 `rime.toy.ui.toml`，插件从该配置所在目录的 `backend/` 发现；
也可传入 `--config <路径>`。程序不会从源码目录猜测运行配置或插件。
host 托盘中的“UI 设置”启动同目录发布名 EXE；旧版 host 可手动启动设置程序。

## 窗口

- 固定外框优选 1120×800 逻辑像素，按鼠标所在显示器 DPI 缩放、工作区收小并居中。
  保留系统标题栏拖动、最小化和关闭，禁用最大化及拖动缩放。
- 使用 Per-Monitor V2/V1；DPI 变化重新计算缩放尺寸并约束到目标显示器工作区，
  重建字体、布局和预览资源。
  当前使用系统浅色控件，不提供手动明暗切换。
- 左侧 ListBox 和右侧滚动表单各有 GroupBox；GroupBox 自行清理内部背景，避免
  加载提示及移动控件残影。仅表单子树启用 `WS_EX_COMPOSITED` 双缓冲，
  不改变 Web/XAML/DirectComposition 的预览呈现路径。
- 左侧“通用”置顶，其余内置在前、插件在后，各组按显示名称排序（忽略大小写，
  同名按 ID），不显示分割线或分组标题。
- 启动先显示加载提示，后台读取配置、解析 TOML、发现插件和构建分页，完成后刷新控件。
  “重新载入”也走后台，期间暂禁编辑，失败保留原草稿；关闭不等待加载线程。
  首次加载失败可关闭后重试。异步数据加载不保证所有环境的窗口首显耗时。

## 编辑与保存

- “通用”选择默认后端；切换后端分页只改变编辑和预览对象，不改变已保存的默认后端。
  说明文字随可用宽度自动换行，高度按实际字体测量。
- 表单依据内置 schema 或 Lua/WASM/Web 清单生成，每项一行。左侧显示原配置键和 ⓘ，
  悬停查看说明、范围、步长及重启要求；右侧支持布尔、文本、枚举及数值滑条/精确输入。
  滑条最多 10000 个位置，不降低精确输入能力，也不因显示而改写现有数值。
- Legacy 配色选项包含自定义主题；“默认 / 继承”移除对应覆盖。角色字体/字号
  按后端实际解析规则继承，布局开关与 `layout.type` 联动。每页使用同一配置快照，
  不逐字段重复解析；查看表单不会写入默认值。
- 草稿保留跨页修改；恢复默认仅修改当前页公开字段，保留其他配置、注释及高级字段。
  当前表单只编辑全局样式，不是完整的 schema/app 覆盖编辑器。
- 保存前校验所选后端及修改过的各页，再以同目录临时文件原子替换。外部文件已改变时
  拒绝覆盖，需重新载入；无效输入不能保存。关闭或重载未保存草稿时需确认。
- 保存后沿用 host 文件监视重载；禁用监视或字段标记重启时，从托盘重启 UI。
  保存成功不代表运行中 UI 已确认重载。host 语言、候选窗位置及引擎不在这里管理。

## 实时预览

预览使用本地固定组字/候选样例、同一后端和 renderer，不连接 host 或引擎，
不发送选择/翻页/上屏/截图动作。草稿修改约 200ms 去抖后更新；未变化的草稿
不会在每个定时帧重新解析。资源仍在同一 UI STA 初始化、更新和销毁，
保存校验及原生/Lua/WASM 后端执行仍可能增加单帧耗时。

具体后端页的底部预览可折叠、禁用或选择 80–320 的逻辑高度，空间不足时自动缩小；
通用页不创建后端预览。完整 surface 组保持相对位置，
等比缩放并裁剪在禁用输入的子窗口内；不改写字号或布局配置。收起/禁用立即隐藏
旧预览并释放后端；首次显示、遮盖后重绘及区域变化清理底板和旧区域，避免半透明残影。
最小化或失焦时隐藏预览；初始化/呈现失败显示错误，不偷偷回退到其他后端。

[Web 预览](web-backends.md#设置窗口预览)需要系统 WebView2 Runtime，使用独立 profile。
浏览器初始化及页面加载按周期帧异步推进，切换/收起/关闭可取消；DOM 按自然 CSS
尺寸布局后等比缩放。固定样例不覆盖通知、方案/应用样式和完整候选交互状态。

## 验证

```powershell
# 单项原生控件、几何、合成 DPI、编辑/保存检查
.\scripts\test-settings.ps1 -Executable .\target\x86_64-pc-windows-msvc\release\rime.toy.settings.exe
# 串行执行控件、启动、异步加载、残影四组检查
.\scripts\test-settings-all.ps1 -Executable .\target\x86_64-pc-windows-msvc\release\rime.toy.settings.exe -NoRedirect
```

`test-settings.ps1` 转发到唯一的 `test-settings-native.ps1` 实现，支持以下互斥场景：

| 选项 | 范围 |
| --- | --- |
| 不加场景选项 | 真实 HWND、GroupBox/单行几何、tooltip、滑条与输入同步、滚动、非法输入、分页草稿、保存保留注释及关闭 |
| `-StartupOnly` | 无参数启动、窗口可见、分页就绪和关闭，不编辑配置 |
| `-AsyncLoading` | 重载刷新、失败保留草稿、16 MiB 配置加载中响应及关闭、不写配置 |
| `-PaintRegression` | 说明换行、窗口工作区上限、两框残影/完整下边线、Legacy 预览可见性；多 DPI 下 60 次展开/收起 |

除无参数启动检查外，场景使用独立临时配置；均不编辑运行配置。
产物在 `target/settings-native-*`，套件汇总在 `target/settings-suite-*`。
`startup.json` 记录外部观测的窗口可见/分页就绪时间，轮询间隔 20ms，不是精密性能基准。
可设置 `RIME_TOY_SETTINGS_TRACE=1` 输出通用启动分段计时到套件日志，不记录输入文本；
`-NoRedirect` 禁用 stderr 重定向。场景需要交互桌面，执行期间不要操作受测窗口。

合成 96/120/144/192 DPI 消息和有限像素采样不等于实际跨屏或完整视觉验收。
中文 IME、Tab/Shift+Tab、屏幕阅读器、高对比度、外部冲突/取消关闭、多插件/Web 预览、
host 重载确认、真实跨屏及锁屏恢复仍需独立验收；旧前端结果不计作当前前端通过。
实际记录见[迁移状态](ui-migration.md)。
