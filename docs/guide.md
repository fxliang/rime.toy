# 配置与使用指南

[返回 README](../README.md)。配置示例见 [host TOML](../rime.toy.toml.example) 和 [UI TOML](../rime.toy.ui.toml.example)，实际编辑运行 EXE 旁的 `.toml`。以下片段应合并到已有表中，避免重复声明 TOML 表。

- [字体与序号](#字体修饰抗锯齿和序号)、[本地字体](#字体别名与本地字体)
- [方案样式](#按输入方案覆盖样式)、[应用规则](#按应用配置引擎与样式)、[配色](#颜色格式与深色主题)
- [候选交互](#候选标记和滚轮)、[布局](#上翻窗反向排列)、[行高](#行高和基线)
- [托盘](#托盘菜单)、[状态提示](#选项切换提示aux)、[方案图标](#方案图标)、[光标定位](#文字游標定位)
- [构建验证](#构建验证)、[热重载](#配置热重载)、[诊断与运行边界](#诊断与运行边界)

## 配置与交互

### 通用 UI 设置窗口

发布包中的 Win32 设置程序提供“通用 + 各后端”侧栏、动态表单和真实候选窗预览，
支持 Lua/WASM/Web 插件清单。构建、启动与保存边界见[设置窗口](ui-settings.md)。

### Web 候选窗口

选择 `backend = "web:example.web"` 可使用随包的 HTML/CSS/JS 示例，需要系统已安装
WebView2 Runtime。设置页支持异步加载的内嵌预览。安装、插件 ABI、透明背景及限制见
[Web 后端](web-backends.md)。浏览器 Runtime 不包含在发布 ZIP 中。

### 仿智能 ABC 风格后端

```toml
backend = "abc"

[backends.abc]
font_face = "SimSun"
font_point = 12
antialiasing = true
show_comment = true
highlight_color = "#0000ff"
```

`abc` 后端参照 Weasel-RS 的 ABC 主题重新实现：独立预编辑输入框、自动宽高的候选窗
（底部“数字”标签和两组翻页箭头）以及独立正方形中英文模式提示窗。输入框跟随光标，
候选窗优先放在输入框右侧，越界时翻到左侧并限制在当前显示器工作区内。配色和凸起
边框仿经典 ABC 风格。

- `font_face` 为单个系统字体族（默认 `SimSun`），`font_point` 为 6..=72 pt（默认
  12 pt）；底部“数字”标签使用 0.75 倍字号。字体同时作用于预编辑框、候选窗和模式提示。
- 窗口尺寸按实际文字测量自动计算：候选窗宽取最长候选文本、高按当前候选数量，
  输入框宽取当前编码文本；候选、注释及底部标签按 DirectWrite 实测行高保留上下余量，
  输入框也保证容纳实测文字高度，模式提示为随字号增大的正方形。仍保留最小
  尺寸：候选窗宽不小于 104 DIP，且预留两组箭头、底部标签及间距所需宽度，随标签
  字号和实测宽度增大；输入框宽不小于 40 DIP/高不小于 26 DIP、行高不小于 16 DIP、
  模式提示不小于 40×40 DIP。候选注释（comment）在窗口右侧右对齐，以灰色显示，
  与候选文字保留间距并计入宽度测量；宽度受当前显示器工作区约束（优先保留最小
  尺寸），超长单条文字直接裁切。
- `show_comment` 默认 `true`；设为 `false` 隐藏注释，注释不再占用宽度，支持热重载。
- `highlight_color` 默认 `#0000ff`（蓝色），只改变当前高亮候选的文字颜色，不绘制高亮背景；
  颜色写法沿用 legacy 的 `ColorValue`：整数或带 `#` / `0x` / `0X` 的 3/4/6/8 位十六进制，
  省略 alpha 视为不透明，8 位按 `RRGGBBAA` 解释（例如 `#12345680`）。非法颜色在启动或
  热重载时被拒绝并保留旧配置，支持热重载。
- `antialiasing` 默认 `true`。仅支持这五项，未知字段会报错；与 `win10` 一样不继承
  legacy 样式，不支持主题明暗、配色、阴影/圆角、截图、竖排/全屏、预览模式、方案/
  应用样式覆盖或字体文件。

预编辑框使用静态光标；中英文模式提示复用宿主 `AsciiMode` AUX 提示及其超时
（`show_notifications_time = 0` 会关闭），在其他 AUX 提示（如全半角、部署提示）
显示时不会绘制独立窗口。候选按压使用灰色按下态，释放同一候选后提交；滚轮逐项移动
候选，分页按钮按下并释放后翻页。窗口不抢焦点。实际桌面视觉、多屏 DPI 和跨窗口
点击仍需验收。

### Windows 11 风格后端

在 `rime.toy.ui.toml` 中设置 `backend = "eleven"`。渲染器使用 WinRT XAML
Island，视觉树由 Windows 的 DirectComposition 合成；最低要求 Windows 10
1903（build 18362），不要求 Windows 11。`legacy` / `win10` / `abc` 的声明最低
要求为 Windows 10 1507（build 10240，当前 Rust 标准 target 基线）；
DPI 优先使用 Per-Monitor V2，不可用时回退 Per-Monitor V1。1507/1511/1607
实机和跨屏 DPI 尚待验证，版本声明不代表这些系统已完成验收。创建和切换前均校验
系统版本；切换失败保留当前后端，并通过托盘错误通知显示原因。系统可以抑制气泡，
完整错误同时写入日志。控制面 `list_backends` 返回各后端的 `requirements`。

```toml
backend = "eleven"
[backends.eleven]
font_face = "Microsoft YaHei UI"
font_point = 10.5
max_width = 900
theme = "system" # system / light / dark
accent_color = "system"
background_color = "system"
text_color = "system"
```

支持横向候选换行、注释、强调色短条、点选、翻页、滚轮和中英文模式提示。
颜色接受 `"system"` 或带 `#` / `0x` 前缀的 3/4/6/8 位十六进制字符串，按
RGBA 顺序解释；未知字段、非法颜色或范围拒绝加载。背景自动尝试系统 `HostBackdrop`
亚克力画刷；系统透明效果/性能策略可使画刷自动使用回退色，API 创建或配置失败时记录
诊断并使用不透明纯色。`background_color` 的 RGB 用于染色和回退色，alpha 用于染色强度，
不使失败回退背景透明；`"system"` 按明暗模式选取默认参数。画刷缓存复用，不在每次候选更新时重建。
此功能只在选择 eleven 后激活，不提高其他后端或 UI EXE 的启动基线，无额外分发资源。
未实现表情快捷入口；不显示单独编码或非中英文 AUX。桌面像素、焦点和多屏
DPI 尚待验收。UI 进程入口以 MTA 引导，XAML 和窗口消息循环运行在专用 STA；
管理器保留到 UI 退出，切换不重启线程。
外框优先使用 Windows 11 的 DWM 原生圆角；Windows 10 或系统拒绝圆角时，
背景和外框统一使用直角，内部候选高亮仍保留圆角，避免 region 裁剪锯齿及额外离屏绘制。

### Windows 10 风格后端

在运行 EXE 旁的 `rime.toy.ui.toml` 顶层选择后端，配置表独立：

```toml
backend = "win10"

[backends.win10]
font_face = "Microsoft YaHei UI"
font_point = 14
max_width = 900
theme = "system"
```

`font_face` 是单个系统字体族，缺字使用 DirectWrite 系统回退；`font_point`
为 6..=72 pt，`max_width` 为 160..=8192 DIP，实际宽度受当前显示器工作区限制。
`theme` 可选 `system` / `light` / `dark`。仅支持这四项，未知字段或非法值报错；
非活动 backend 配置保留，切回 `legacy` 可继续使用原有独立配置。
保存后按现有 `watch_files` 机制重载，或从托盘“重启 UI”。重载可切换后端，
解析或资源初始化失败保留当前后端。

候选横向排列，过宽按整条候选换行；编码和 AUX 各占一行。保留引擎选择标签，
候选按下高亮、释放提交，翻页按钮按下翻页，滚轮逐项导航。支持系统明暗变化、
鼠标或 caret 跟随以及宿主固定位置。窗口不抢焦点。

此后端不继承 legacy 样式：没有方案/应用样式覆盖、自定义配色、阴影/圆角、
截图、竖排/全屏、预览模式、字体文件/别名或表情按钮。编码暂时仅显示文本，
没有选区或软光标；单条过长文字直接裁切，不自动省略，内容总高度超出工作区时
底部裁切。实际桌面、多屏 DPI、快速点击及字体显示仍需验收。

以下样式章节主要适用于 `legacy` 后端。

### 字体修饰、抗锯齿和序号

在 `rime.toy.ui.toml` 已有的 `[backends.legacy.style]` 中按需修改，再从托盘选择“重启 UI”：

```toml
font_face = "Microsoft YaHei, Segoe UI Emoji:1f300:1faff"
label_font_face = "Segoe UI:semi_bold:condensed"
comment_font_face = "Segoe UI:italic, Microsoft YaHei"
label_font_point = 12
comment_font_point = 12
antialias_mode = "default"
label_format = "[%2s]"
```

- 修饰符与十六进制码点范围可以组合。每个角色的整条字体链共用一组修饰，同类取最后一项，不区分大小写。字重可用 `thin`、`extra_light`、`light`、`semi_light`、`medium`、`semi_bold`、`bold`、`extra_bold`、`black`、`extra_black`，也支持旧版同义词。字形可用 `normal`、`italic`、`oblique`。宽度可用 `condensed`、`expanded` 及 `semi_`、`extra_`、`ultra_` 前缀，`normal_stretch` 恢复正常宽度。实际字形取决于系统字体和 DirectWrite 匹配结果。
- 序号或注释字体省略或留空时继承正文的字体链和修饰。字号省略时继承正文字号，设为 `0` 隐藏该角色及相应间距。正文字号为 1–256 pt。
- `antialias_mode` 支持 `default`、`cleartype`、`grayscale`、`aliased`。半透明背景优先使用默认或灰度模式，ClearType 在透明边缘可能产生色边。
- `label_format` 可使用一个 `%s`、`%ls` 或 `%ws`，支持最小宽度、`-` 左对齐、`.精度` 截断和 `%%` 字面百分号。例：`[%2s]` 将 `1` 显示为 `[ 1]`。宽度和精度按 UTF-16 单元计算，输出最多 127 单元，保留前后缀并避免拆分代理对。空格式隐藏序号。多占位符、动态宽度及非字符串转换会报告配置错误。

### 字体别名与本地字体

以下为 Rust UI 扩展，不是旧 YAML 字段。在已有表中合并配置；开启 `watch_files` 后保存即可重载：

```toml
[backends.legacy]
font_files = [] # 可改为 ["fonts/MyFont.ttf", "fonts/MyCollection.ttc"]

[backends.legacy.font_aliases]
body = "Microsoft YaHei" # 使用本地文件时改为文件内部的字体族名
note = "Segoe UI"

[backends.legacy.style]
font_face = "body, Segoe UI Emoji:1f300:1faff"
label_font_face = "note:semi_bold"
comment_font_face = "body:italic"
```

别名只替换字体族名，忽略大小写及两端空白，可串联；Unicode 范围、字重/斜体/宽度仍写在使用处。循环、重复别名和空名称会报错，即使该别名未使用也会校验。一个别名只能对应单个字体族，不能写逗号回退链或冒号修饰；最终族名不存在时仍遵循 DirectWrite 的系统回退规则，不自动下载字体。

`font_files` 默认空列表，路径相对于 **UI TOML 所在目录**，支持绝对路径。列出 DirectWrite 可解析的本地字体文件（常见 TTF/OTF/TTC）；不扫描目录、不展开通配符或环境变量。文件名与字体族名可以不同，`font_face` 必须使用内部字体族名或对应别名。字体只进入 UI 的私有 DirectWrite collection，不安装到系统；使用 Windows 10 初版提供的 `IDWriteFactory3` 逐一加入字体文件内的 face，支持 TTC 多 face，不再要求 1703 的 `IDWriteFactory5`。未配置本地文件时沿用原系统字体路径。

同名字体族优先使用本地 collection，随后尝试系统中的同名族，再追加系统字体回退；配置中的族顺序和 Unicode 范围不变。所有文字角色共用 collection，用同一原生布局测量和绘制。相同族/字重的多个本地文件由 DirectWrite 匹配，不保证按文件列表顺序覆盖。

启动时加载失败会明确报错；热重载时先构建新字体集，成功后才替换样式并清空格式缓存，任何文件缺失/损坏均保留旧字体集与样式。移除 `font_files` 条目后可恢复系统字体。字体文件本身尚未自动监视，保存 UI TOML 会重新加载；使用中的文件可能被 DirectWrite 持有，替换字体建议使用新文件名后更新配置，必要时重启 UI。未实现 WOFF/远程字体下载或可变字体轴配置，桌面视觉待验收。

### 按输入方案覆盖样式

在 UI TOML 中增加以下表，表名使用 Rime 的 **schema_id**，不是方案显示名称：

```toml
[backends.legacy.schema_styles."luna_pinyin"]
font_face = "Microsoft YaHei, Segoe UI Emoji:1f300:1faff"
font_point = 18
color_scheme = "azure"
# color_scheme_dark = "dark_temple"

[backends.legacy.schema_styles."luna_pinyin".layout]
type = "horizontal"
margin_x = 16
```

`schema_styles` 是独立 UI TOML 的扩展入口，不读取 `.schema.yaml` 的 `style` 或 Rime patch。只按 schema_id 精确匹配，区分大小写，不支持通配符；无覆盖或空方案 ID 使用全局样式。方案表内直接写现有 `style` 字段，不再包一层 `style`。布局、字体、配色和交互字段均使用原有名称与校验；主题、字体别名和本地字体文件仍在全局 `backends.legacy` 中定义，方案只引用它们，不重定义资源或切换后端。

优先级为“默认值 → 全局原始字段 → 当前方案原始字段”，嵌套 `layout` 逐字段合并，然后统一补默认值、解析字体继承和校验。切换时始终从全局开始，不继承上一个方案。未单独指定序号字号时，方案改变正文字号会连带改变序号；全局已明确指定的序号字号则保留。`color_scheme_dark` 未覆盖时仍继承全局，与 `color_scheme` 独立。

既有显式字段规则继续适用：继承的 `layout.type` 通常优先于兼容布尔值，改变布局应覆盖 `layout.type`；例外是 `fullscreen=true` 同时启用 `vertical_text` 或竖写 `text_orientation`，按原版强制竖排文字全屏。继承的 `hilite_padding_x/y` 仍优先于 `hilite_padding`，需要改变时直接覆盖 x/y。没有“删除继承字段”的特殊语法。

### Legacy 参数容错

手工编辑误输入负号时，尺寸、间距、padding、边框、圆角、阴影半径及序号/注释字号
取绝对值，再执行范围校验与 padding/spacing 大小比较。margin 和阴影偏移保留符号，
分别用于隐藏候选和控制偏移方向。主字号为有限数且不大于 0 时回退到 12；未指定的
序号/注释字号按原版读取原始主字号再取绝对值，例如 `font_point=-18` 得到正文 12、
序号/注释 18，`font_point=0` 得到正文 12、序号/注释隐藏。

`border` 优先于别名 `border_width`；两轴 padding 优先于通用 padding，具体圆角
优先于 `round_corner`。横排/竖排全屏将有效 `max_width` 置零，竖排文字全屏将有效
`max_height` 置零；竖排文字全屏的间距比较采用原版非普通竖排文字分支。
归一化在全局→方案→应用原始字段合并后进行，不自动改写文件。设置表单显示有效值，
普通长度输入仍为非负范围；修改边框时优先更新已有 `border` 并保留其注释。
错误类型、未知字段/枚举、NaN/无穷、超范围数据及仍生效的非零 `max < min` 继续报错，
热重载失败保留旧配置。

所有方案表在启动/重载时一起校验，包括当前未使用的方案；任一方案配置错误会拒绝整份新配置，热重载保留旧样式表和字体资源。保存后按现有 watch_files 流程重载，立即应用当前方案；删除覆盖表会恢复全局。切换方案不读文件或重建字体集，host/UI 协议沿用现有 schema_id 和 revision，不新增样式字段。自动化已覆盖真实 DLL 的空闲方案切换和 UI 选择链路，实际桌面显示仍待验收。

### 按应用配置引擎与样式

两类配置分别由宿主和 UI 读取，均按前景程序的 EXE 文件名精确匹配、忽略大小写，不支持路径或通配符。

在 **宿主 `rime.toy.toml`** 中设置布尔引擎选项：

```toml
[app_options."WindowsTerminal.exe"]
ascii_mode = true
```

进入应用时，host 先保存被覆盖选项的当前值，再应用规则；离开时恢复进入前的值，再应用下一个程序的规则。规则是进入时默认值，同一应用内手动切换中英文可继续生效，移到该进程其他输入框不会强制重设。重新进入、切换方案或完成重新部署时重新应用。未匹配程序没有自己的覆盖，使用恢复后的状态；这里不提供每个应用的持久模式记忆或 `global_ascii` 开关。规则支持宿主热重载，替换时先恢复原快照再应用新规则；删除规则也会恢复。维护期间延后到部署完成，暂时的引擎错误会保留步骤并重试。

选项名使用 Rime 的布尔选项，例如 `ascii_mode`、`full_shape`、`ascii_punct` 或方案自定义布尔开关。Rime 没有提供选项注册表供此处验证所有名字，拼写及方案是否消费该选项需自行确认；`inline_preedit`/`preedit_type` 是前端设置，作为布尔引擎选项会明确报错。`inline_preedit` 尚未实现；预览模式在 UI TOML 的 style 中设置。

在 **UI `rime.toy.ui.toml`** 中设置应用样式：

```toml
[backends.legacy.app_styles."WindowsTerminal.exe"]
font_point = 16
color_scheme = "dark_temple"

[backends.legacy.app_styles."WindowsTerminal.exe".layout]
type = "horizontal"
```

覆盖顺序为 **全局原始 style → 当前 schema_styles → 当前 app_styles → 补默认值并解析继承**。应用表直接写已有 style 字段，共享全局主题、字体别名和本地字体文件；不能改 backend 或设置引擎选项。所有应用以及 schema/应用组合都会预先校验，重载失败保留旧配置；沿用现有 UI 热重载，不需要新 model revision 才能重绘当前配置。

host 向 model 添加通用应用身份 `application.executable`，不传 UI 样式；legacy backend 决定如何消费它。进程身份查询失败时发送未知身份，UI 使用 schema/全局样式，host 恢复旧应用选项；不会沿用上个程序的规则。UWP/托管窗口按前景 HWND 所属进程匹配，未解析内部应用身份。当前 IPC 为 **6**，需成套更新 host/UI。真实桌面切换与权限受限进程仍待验收。

### 颜色格式与深色主题

主题中的颜色默认沿用旧版 `0xBBGGRR` 顺序，也可在主题内设置：

```toml
[backends.legacy.style]
color_scheme = "aqua"
color_scheme_dark = "dark_temple"

[backends.legacy.preset_color_schemes.aqua]
color_format = "rgba"
text_color = "#102030ff"
back_color = "#ffffff00"
candidate_back_color = "#e8f0ffff"
candidate_border_color = "#708090ff"
```

`color_format` 支持 `abgr`、`argb` 和 `rgba`。颜色接受整数、`#`、`0x` 或 `0X` 前缀，以及 3/4/6/8 位十六进制字符串；字符串形式可以表达完全透明色。省略 alpha 的颜色使用不透明 alpha。候选背景和边框、编码区选中背景及各角色继承遵循旧版的 fallback 关系。Windows 发送主题设置变化时，UI 会刷新到 `color_scheme_dark`；没有该字段时继续使用普通主题。

圆角仍位于 `[backends.legacy.style.layout]`。默认 `corner_style = "legacy"` 使用 WeaselUI 的 0.382 半径控制点 Bézier；`circular` 使用圆弧；`continuous` 使用连续曲率 Bézier 近似，视觉上接近 macOS。它不声称复刻 Apple 的私有曲线。背景、边框和阴影共用轮廓；贴边候选及选区根据首末项、换行/换列和方向选择逐角圆角，半径仍受矩形尺寸限制。

阴影使用旧版字段名，在布局中设置模糊和偏移，在所选主题中设置颜色：

```toml
[backends.legacy.style.layout]
shadow_radius = 6
shadow_offset_x = 0
shadow_offset_y = 3

[backends.legacy.preset_color_schemes.lost_temple]
shadow_color = "0x40000000"
hilited_candidate_shadow_color = "0x30000000"
```

把这些字段合并到已有表中，主题名应与 `color_scheme` 对应。`shadow_radius` 是高斯模糊标准差，单位 DIP，取绝对值，范围 0–256，0 关闭；偏移范围 −256–256，负数向左/上。`shadow_color` 用于面板，`candidate_shadow_color` / `hilited_candidate_shadow_color` 用于普通/高亮候选，`hilited_shadow_color` 用于编码和 AUX 选区，默认均透明。颜色遵循该主题的 `color_format`，透明色请用字符串保留 alpha。

阴影复用当前圆角轮廓，在填充和文字下方绘制。普通窗口为约三倍标准差的扩散预留透明空间，点击区域仍只覆盖候选。全屏或工作区不足时阴影会裁切；大模糊半径、多候选和高 DPI 会增加离屏绘制开销。实际桌面观感仍待验收。

### 候选标记和滚轮

在 UI TOML **已有表中**合并以下设置，再从托盘“重启 UI”：

```toml
[backends.legacy.style]
mark_text = ""                 # 空字符串画短条；也可设为 "◆" 等文字
paging_on_scroll = false        # 默认逐项移动高亮；true 直接翻页

[backends.legacy.preset_color_schemes.aqua]
hilited_mark_color = 0xffffff   # 表名须对应选中的主题；省略时透明，不显示也不占位
```

标记在横写候选左侧、竖写候选上方；文字标记使用正文字体和字号，每条候选都预留相同空间，仅当前高亮候选绘制。支持六种布局、左右列序及竖写换列；极窄工作区仍可能裁切。滚轮只在候选命中区内生效，默认页内调用引擎高亮 API，越过页面边界时交给方案的上下键处理；直接翻页调用 librime `change_page`，不模拟 PageUp/PageDown。一次非零滚轮事件移动一次，未累积高精度滚轮余量。普通竖排开启 `vertical_auto_reverse` 且面板上翻时，候选及逐项滚轮按反序显示/导航，直接翻页不反转。UI 在成功呈现后回传通用方向映射，host 据此转换无修饰的物理上下键，让高亮跟随屏幕方向；按下、重复及释放保持同一映射，Ctrl/Shift/Alt/Win 组合键保留原语义。实际桌面效果和交互待验收。

主程序和 UI 应使用同批构建的两个 EXE，不要混用版本。


### 翻页指示器

在主题表中同时设置 alpha 非零的 `prevpage_color` / `nextpage_color`，且组字含候选与编码或辅助文本时，显示 `<` / `>` 两个点击按钮。横写布局（包括普通竖排候选）位于编码/辅助文本右侧，竖排文字布局位于下方；纯图标中英文提示和无编码/辅助文本的候选列表不显示。首/末页的禁用侧使用 `text_color` 且没有点击区域；末页未知时保留下一页按钮。按钮避开候选与状态图标，普通窗口阴影留白会一起平移。被裁切的按钮不会保留不可见点击区。

按钮配色沿用主题 `color_format`，任一颜色省略或完全透明时关闭指示器。点击启用侧直接向引擎翻页，不依赖 `paging_on_scroll`，并沿用当前 model revision 防止旧页操作。辅助文本单独显示时若存在候选也按同一头部规则放置；两个箭头共享首个文本块的页头预留。

### 鼠标悬停高亮

在已有 `[backends.legacy.style]` 中设置 `hover_type = "hilite"`，鼠标移入候选会改变引擎高亮，不提交文字；默认 `"none"` 关闭。位置按实际窗口和 DPI 换算，翻页按钮、阴影和候选外区域不会触发高亮。重复的屏幕坐标不重复触发；键盘改变高亮后，静止鼠标不会抢回选择。移动事件合并后由 UI 消息循环处理，动作沿用当前 model revision。主程序和 UI 需配套更新。

`hover_type = "semi_hilite"` 只在 UI 本地显示半高亮，不改变引擎选择：使用高亮背景与阴影的二分之一 alpha，在普通候选背景下绘制；保留普通文字颜色和原来的引擎高亮标记。普通候选背景完全不透明时会遮住这层背景，与旧版绘制顺序一致。移出、移到当前高亮候选或候选内容改变时清除；修改主题或位置不主动改变引擎选择。

桌面悬停、快速跨候选移动及跨屏效果待验收。点击截图配置见下文。

### 上翻窗反向排列

在已有 `[backends.legacy.style]` 中设置 `vertical_auto_reverse = true`，普通 `vertical` 候选窗因下方空间不足上翻时，会将候选行及编码/AUX 文本块反向放置，使第一候选靠近编码区。候选索引、单条内容内的文字方向、多行顺序和静态光标不变；点击、悬停、标记、阴影与翻页按钮一起移动。

默认关闭，只作用于非全屏普通竖排。逐项滚轮随反向排列反转，`paging_on_scroll = true` 的直接翻页保持原方向。窗口回到下方时恢复正常次序。

非全屏候选窗会自动保持上翻状态（sticky），与 `vertical_auto_reverse` 是否开启独立：同一轮候选在底部空间不足时翻到上方后，缩短候选列表或翻页不会立即跳回下方。候选消失、上下文清空、锚点相对上一帧的 x 或底部移动超过 50 个物理像素时释放；切换方案、成功重载样式、工作区/DPI 改变、锚点由 caret 变为鼠标等点状位置或进入全屏也重置。纯提示可以正常上翻，但不会把上翻状态留给下一轮候选。无需增加配置字段。这里保持的是上下方选择，窗口仍随当前锚点和自身尺寸移动；没有冻结绝对坐标。桌面边缘、不同高度候选和跨屏 DPI 待验收。

`vertical_right_to_left = true` 是另一个独立选项：在普通 `vertical` 及 `vertical+fullscreen` 中，将候选角色从左到右排成“注释、正文、序号”，正文和序号靠整行右侧，注释靠左并避让标记。文字本身不镜像，Unicode/Bidi 和字形方向仍交给 DirectWrite；序号隐藏时正文靠右，无注释时不预留其内容。编码/AUX 和页按钮不反向，候选索引、点击和滚轮语义不变。角色间距取 `spacing` 与 `hilite_spacing` 的较大值以保留避让；与上翻反向排列可同时启用。

该字段默认 false，不影响横排或竖排文字布局，也不等同于控制竖写列方向的 `vertical_text_left_to_right`。极窄工作区和特殊字体外伸仍需桌面验收。

### 隐藏普通候选窗

在 UI TOML **已有的** `[backends.legacy.style.layout]` 中将任一 margin 设为负数：

```toml
margin_x = -1
# margin_y = 12
```

这会隐藏普通组字窗的编码、候选和混合 AUX，同时保留纯 AUX/状态提示以及 `.default` 方案菜单。键盘编码、数字选词、空格选词等继续由引擎处理；model 中的候选仍保留。当前没有 inline preedit，普通组字期间编码也不可见，请按需开启。隐藏时不响应旧区域的点击、悬停、滚轮或截图，并释放 sticky。

两轴范围均为 −256..256，任一轴为负即启用；显示例外的布局使用绝对值，幅度至少为该轴的高亮 padding。`-1` 因而可以用作隐藏标志；`0`（包括 `-0.0`）不会启用隐藏。将两轴恢复为非负值即可显示当前 composition，也支持 schema 样式覆盖和 UI 配置热重载。没有启用通知的空闲状态继续隐藏，不额外创建常驻状态窗。实际桌面显示及方案菜单交互仍待验收。

### 点击截图

在已有 `[backends.legacy.style]` 中设置 `click_to_capture = true`，有候选时左键点击面板会将屏幕位图写入 Windows 剪贴板，**替换原剪贴板内容**。点击当前高亮候选截其可见行区域；点击其他候选、页按钮或面板空白截整个窗口。截图后继续原来的候选选择或翻页，不是“只截图、不上屏”模式。默认关闭。

截图包含屏幕上合成后的背景，不保留透明通道；整窗截图包含阴影留白，未复刻旧版透明阴影颜色下的特殊裁边公式。纯 AUX/图标提示和候选窗外不截图。截图在 UI 消息循环中执行，排队期间 model、已呈现帧或窗口位置变化会丢弃该次截图及点击动作；同时最多保留一次待处理截图。剪贴板忙或截图失败时记录错误，仍继续原有选择/翻页。图形资源在写入成功后交由 Windows 管理。

自动化只验证离屏位图复制和命中计算，不读写用户剪贴板；实际桌面截图、剪贴板粘贴和连续点击待验收。

### 竖排文字换列与长候选缩写

在 `rime.toy.ui.toml` 已有的对应段落里修改以下字段，再从托盘选择“重启 UI”：

```toml
[backends.legacy.style]
vertical_text_with_wrap = true
vertical_text_left_to_right = false
candidate_abbreviate_length = 8

[backends.legacy.style.layout]
type = "vertical_text"
max_height = 420
```

`vertical_text_with_wrap` 默认关闭，每条候选单独一列。开启后从上往下排列，下一条候选连同序号、注释放不下时整条换列。默认从右向左换列。`max_height` 单位为 DIP，设为 0 时使用工作区高度；`vertical_text+fullscreen` 始终使用工作区高度。

`candidate_abbreviate_length` 适用于所有布局，默认 0（关闭）。例如设为 4，`春夏秋冬四季` 显示为 `春夏秋...季`，选中后仍上屏完整内容。阈值按 UTF-16 单元计算，三个点额外占位。

### 行高和基线

六种布局默认根据文字方向自动对齐序号、正文和注释：

- `horizontal`、`vertical` 及其全屏版：文字横写，固定单行高度，共用首行基线。`vertical` 仍然每行一条候选，注释按列对齐。
- `vertical_text` 及其全屏版：文字竖写，固定单列宽度，候选各段共用列中心线。支持左右两种列序和整条候选换列。

在字号和行列数相同、字形未超出预留空间时，切换中英文、Emoji 或显示/隐藏注释可保持行高或列宽稳定。单段文字折成多行或多列时，使用 DirectWrite 自然间距。全屏仍会根据内容调整字号。

如需手动控制，在 `rime.toy.ui.toml` 已有的 `[backends.legacy.style.layout]` 中设置以下两项，随后在托盘选择“重启 UI”：

```toml
linespacing = 125
baseline = 96
```

两项分别表示行高、从行顶到基线的距离，单位是各自字号的百分比，整数取绝对值，范围 0–1000。两项都非零时应用于单行和多行；`vertical_text` 及其全屏版以行高作为列宽，基线取列宽的一半。任一项为 0 或省略时使用自动行距。`align_type` 始终独立控制 label、text、comment 绘制矩形的相对上/中/下对齐；竖排文字对应列宽方向的起始/中间/末端对齐，起始边随书写方向改变。行距过小可能造成字形重叠。

### 单条文字折行和全屏字号

在 `[backends.legacy.style.layout]` 中设置 `max_width = 480` 可让 `vertical` 和 `horizontal` 布局中的长文字自动折行。`vertical_text` 使用 `max_height`，单条文字可以折成多列，与控制候选之间换列的 `vertical_text_with_wrap` 独立。上限为 0 时关闭单条文字折行。编码和辅助提示按字符折行，候选、序号及注释按整词折行。无断词位置的超长单词或超出工作区的内容仍可能被裁切。

三种 `+fullscreen` 布局会根据当前工作区调整正文、序号和注释字号，并将内容居中。全屏忽略单条文字的折行上限，配置中的原始字号保持不变。

### 托盘菜单

右键菜单包含启用/停用、当前输入方案、方案选项、九种候选窗位置、UI 后端选择与目录刷新、日志/共享数据/用户数据/程序目录、三种语言、调试日志、用户数据同步、重新部署、重启 UI、重启整个程序和退出。后端目录包含内置的 legacy、win10、abc、eleven 及发现的 Lua/WASM/Web 插件；不可用项显示原因。左键点击切换 `ascii_mode`。停用会取消组字、隐藏候选、放行按键并显示停用图标；启用状态和调试开关仅在本次进程有效。调试开关向 DebugView 输出逐键处理诊断，不改变 librime 文件日志级别。

方案选项来自当前 schema 的 `switches`，优先显示 `abbrev`，其次 `states`，缺少标签时使用选项名；`options` 列表按互斥组切换。仅 `default` 的 `switcher/save_options` 所列选项写入 `user` 配置 `var/option/<name>`，由 librime 管理落盘，重建 session 后恢复。过时方案的菜单命令会拒绝。

位置与语言选择保存到当前 host TOML，并立即重载。写入保留其他配置值，但会重新排版 TOML、移除注释；非法文件或包含待重启配置差异时拒绝保存。固定位置使用鼠标所在显示器工作区及当前面板尺寸；全屏仍居中，纯图标 `ascii_tip_follow_cursor` 仍可跟随鼠标。同步调用真正的 `sync_user_data`，完成后重建 session；维护期间放行按键并禁用重复维护。整程序重启先启动等待旧 PID 退出的新 host，再正常清理旧进程；等待超过 15 秒会中止新实例。构建不会替换根目录 EXE。
UI 后端选择保存到运行 EXE 旁的 `rime.toy.ui.toml`，保留其他 backend 配置，随后请求 UI 配置重载；选择当前后端不会重复操作。连接已断开时回退到重启 UI 进程。未知 backend 或非法 UI TOML 会拒绝保存并记录错误。

当前 IPC 为 **UI Protobuf v1**，host/UI 必须成套使用。原生菜单构建、引擎同步/选项和定位命中已自动验证；backend 菜单状态、配置持久化和 UI 重启路径已测试，实际菜单点击、跨屏显示和完整重启仍待桌面验收。

宿主启用时持有原版 `WeaselDeployerExclusiveMutex`；已有 Weasel/部署器持有同名对象时，启动或启用失败。停用释放，停用时手动部署/同步临时持有至维护结束，正常退出和重启释放。启用期间宿主在延后刷新中以有界 IMM 消息关闭竞争系统 IME，切换应用、停用、维护和正常退出时恢复自己关闭的状态；TSF-only IME 与首键竞争仍需桌面验证，异常终止不能保证恢复。

### 选项切换提示（AUX）

未在组字时，切换中英文、全半角、标点等选项会短暂显示方案中的状态标签。`ascii_mode` 缺少标签时按宿主 `language` 回退为中文或英文提示；其他没有状态标签的选项不显示。开始输入会收起提示，托盘“重新部署”也通过 AUX 提示开始和引擎返回的结果。

可在 `rime.toy.toml` **顶层（在 `[rime]` 之前）** 设置 `show_notifications_time = 1200`，单位为毫秒，默认 1200，设为 0 关闭 AUX 提示；支持热重载，不影响部署托盘气泡。提示字体和颜色沿用 `rime.toy.ui.toml` 的编码区设置。

在 `rime.toy.ui.toml` 的**已有** `[backends.legacy.style]` 中可设置中英文切换提示，保存后沿用 UI 热重载，未启用监视时从托盘重启 UI：

```toml
ascii_tip_mode = "icon_text"    # 默认图文；"icon" 仅图标；"text" 仅文字
ascii_tip_follow_cursor = false # 仅图标时设 true，使用鼠标位置
```

`ascii_tip_mode` 是本项目的扩展。旧版全屏布局在 AUX 有文字时隐藏图标；显式选 `"icon"` 可单独显示图标，不绘制面板背景。托盘图标不受这两项控制。

### 方案图标

在方案的 `.schema.yaml` 的 `schema:` 下声明，或在对应的 `.custom.yaml` 中 patch，例如：

```yaml
patch:
  "schema/icon": icons/chinese.ico
  "schema/ascii_icon": icons/ascii.ico
  "schema/full_icon": icons/full.ico
  "schema/half_icon": icons/half.ico
```

图标按用户数据目录、共享数据目录的顺序查找。也支持带盘符的本地绝对 `.ico` 路径。缺省 `schema/icon` 时兼容 `schema/zhung_icon`。中文、英文图标用于托盘和提示，全角、半角图标用于对应的 AUX 提示。缺失或解码失败时使用内置图标。修改方案或替换图标后从托盘选择“重新部署”。

### 文字游標定位

在可執行檔旁的 `rime.toy.toml` 設定 `position_type = "auto"`，即可依序使用 Win32 caret、MSAA、UI Automation 取得文字游標，失敗時回退到滑鼠位置。`"mouse"` 保留僅跟隨滑鼠的行為；現有設定不會被覆蓋，新的範例設定使用 `"auto"`。

Host 只傳遞物理螢幕座標的輸入錨點矩形；候選窗尺寸、游標下方／上方選擇、工作區邊界調整都由 DirectComposition backend 處理，不向 host 暴露佈局尺寸介面。主程序與 UI 都在建立視窗前啟用 per-monitor V2 DPI awareness。跨程序 MSAA/UIA 查詢在獨立 MTA worker 執行、合併待處理請求，並丟棄舊請求、焦點已變更或超過 500ms 的結果，不阻塞鍵盤 hook。目標應用可能阻塞 accessibility 呼叫，因此退出時不等待該 worker。

可选 caret 探针的配置、构建和验证边界见[探针说明](../resource/caret-hook-origin.md)。默认关闭，修改后需重启主程序；ARM64 使用普通定位回退，真实应用与跨 DPI 仍待桌面验收。

legacy 的 `[backends.legacy.style]` 支持 `preedit_type = "composition" | "preview" | "preview_all"`，分別顯示原始編碼、引擎提交預覽、帶標籤/註釋的整頁預覽；可在 schema/app 樣式中覆蓋，不改引擎候選與提交。`text_orientation = "vertical"` 為舊版竪寫別名，顯式 `layout.type` 通常優先，全屏竪寫組合例外，見上方參數容錯。滑鼠按下候選只高亮，釋放到同一候選才提交；移出釋放或換頁/樣式/目標會取消舊按壓。按壓標記縮小，一秒後恢復，長按釋放仍可提交。

## 构建验证

```powershell
cargo xtask build
cargo xtask build --release
cargo xtask test
cargo xtask check
```

xtask 按 Rust target 选择官方 [librime 1.19.0 Release](https://github.com/rime/librime/releases/tag/1.19.0) 的 MSVC 预构建包，缺失时自动下载并校验 SHA-256。版本、URL、三种架构的包校验值记录在 `scripts/librime-assets.json`。依赖保存在 `third_party/librime/1.19.0/{x86,x64,arm64}/dist`，下载和解压缓存也按架构隔离；这些目录不提交。DLL 的 PE 架构必须与 target 一致。

不指定 `--target` 时使用 `rustc.exe -vV` 报告的 host。任务始终显式传递 Cargo target，使用对应依赖及 `target/<target>/{debug,release}` 输出目录，防止机器配置改变实际编译架构：

```powershell
rustup.exe target add i686-pc-windows-msvc x86_64-pc-windows-msvc aarch64-pc-windows-msvc wasm32-unknown-unknown
cargo xtask build --release --target i686-pc-windows-msvc
cargo xtask build --release --target x86_64-pc-windows-msvc
cargo xtask build --release --target aarch64-pc-windows-msvc
```

Windows 构建需具备 Rust MSVC、目标架构的 Visual Studio C++ 工具链与 Windows SDK、供 bindgen 使用的 libclang、Windows `curl.exe`、7-Zip 24 或更新版的 `7z.exe`（旧版无法解压 ARM64 包中的部分文件）。任务在 PATH 中查找符合版本要求的 7-Zip。编译工具在构建主机执行，librime DLL/导入库和最终程序属于目标架构。测试同样支持 `--target`；交叉编译测试可加 `--no-run`，实际运行须在能运行目标架构程序的环境中完成。

GitHub Actions 始终从官方 Release 下载。需要 URL 前缀代理时，可运行 `cargo xtask prepare-librime --proxy "<代理 URL 前缀>"`，或设置 `RIME_TOY_GITHUB_PROXY` 后运行构建；代理只包裹官方资产地址，不改变版本与校验值。CI 忽略该环境变量，显式传 `--proxy` 则报错。

xtask 为子进程设置对应 target 的 `LIBRIME_INCLUDE_DIR` / `LIBRIME_LIB_DIR`，不修改当前进程环境，避免机器已有环境变量串用其他架构。`.cargo/config.toml` 不固定 librime 路径；直接调用 Cargo 构建 host 时，需自行把这两个变量指向目标架构的 `dist/include` 和 `dist/lib`，优先使用上述任务。原 PS1 入口保留作兼容兜底，完整命令与验证边界见[构建验证](build-validation.md)。

构建任务生成 `rime.toy.exe`、`rime.toy.ui.exe` 和 `rime.toy.settings.exe`，放在同一目录。
例如 x64 运行 `target\x86_64-pc-windows-msvc\release\rime.toy.exe`；UI 无需手动启动。
三个应用是独立 Cargo 包，分别为 `rime-toy`、`rime-toy-ui`、`rime-toy-settings`，
binary target 与包同名；host crate 仍为 `rime_toy`。任务复制为上述发布文件名。
单独构建 UI 可用 `cargo.exe build -p rime-toy-ui --release --target x86_64-pc-windows-msvc --no-default-features --features lua-ui --bin rime-toy-ui`，随后将产物复制为 `rime.toy.ui.exe`。
默认 UI 启用 Lua，发布包包含内嵌 Lua runtime 及 Lua/WASM/Web 示例，无需安装 Lua；
Web 另需系统 WebView2 Runtime。普通 host 构建不依赖具体 UI 库、Wasmi 或 WebView2。
完整回归使用 `cargo xtask test --features lua-ui,settings-ui --all-targets`，默认覆盖全部原生应用和业务库。

x86/x64 host 构建需要 MSVC x64/x86 工具中的 `ml.exe`、`ml64.exe` 和 `link.exe`。探针由汇编源码生成并嵌入 host，生成文件只留在 `target`；ARM64 与 UI-only 跳过汇编。详见[探针说明](../resource/caret-hook-origin.md)。

### CI 与发版

[Rust CI](../.github/workflows/ci.yml) 在 `rust` 分支推送、向该分支提交 PR 或手动触发时，使用 Windows runner 并行构建三个 MSVC 目标：

| ZIP 架构 | Rust target | 测试 |
| --- | --- | --- |
| x86 | `i686-pc-windows-msvc` | 运行全量测试 |
| x64 | `x86_64-pc-windows-msvc` | 运行全量测试 |
| arm64 | `aarch64-pc-windows-msvc` | 交叉编译测试，不在 x64 runner 上执行 |

三个矩阵任务及独立 UI 协议集成任务全部成功后，发布 ZIP、源码归档及 SHA-256 校验文件：`rust` 分支推送或手动构建更新 `latest` 滚动预发布，tag 同步指向构建提交，并替换旧附件；推送普通版本 tag（例如 `v0.1.0`）发布同名版本，带后缀的 tag（例如 `v0.1.0-rc1`）标为预发布。正式版本会设为仓库的最新版本。PR 只构建验证和上传 artifacts，不发版。重新运行同一 tag 时更新对应附件。

CI 从官方源准备 librime；按矩阵设置 MSVC、Rust target 和 libclang，ARM64 任务补齐对应 C++ 工具。没有执行的 ARM64 测试不记为运行通过。

每个架构在上传前用 `tests/package_contents.ps1` 检查实际 ZIP 的应用、Lua/WASM/Web
示例、许可、示例配置来源及 SHA256 文件。普通测试不运行标记为 ignored 的真实
WebView2/交互桌面测试；本地入口和验收范围见[构建验证](build-validation.md)。

本地完成 Release 构建后也可打包：

```powershell
cargo xtask package --target x86_64-pc-windows-msvc --version v0.1.0
```

ZIP 输出到 `target/packages/`。包内包含主程序、候选 UI、设置程序、匹配架构的运行库、Lua/WASM/Web 示例、共享方案与词典、示例生成的默认 TOML、文档和 `LICENSE.txt`。打包会检查 EXE/DLL 架构，不携带本地配置、用户词库、日志、PDB 或构建中间文件。

第三方声明位于 [THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md) 和 `licenses/`，
包括锁定的 Cargo 依赖、librime 及其合入组件、方案词典与 OpenCC 数据的许可正文。
打包前自动运行许可检查，也可单独执行 `cargo xtask check-licenses`；依赖或共享数据更新后需复核并刷新许可清单；
更新方法见声明文件。构建工具链还需安装 `rust-docs`，用于随包提供该版本标准库的版权声明。

## 配置热重载

UI 配置独立放在 EXE 旁的 `rime.toy.ui.toml`（示例见 `rime.toy.ui.toml.example`）：`backend = "legacy"` 选择 WeaselUI 兼容后端，原 YAML 的已支持字段可写入 `[backends.legacy.style]`、`[backends.legacy.style.layout]` 和 `[backends.legacy.preset_color_schemes.<name>]`。配置由 UI 读取；构建脚本只在配置缺失时复制示例，不覆盖已有设置。尚未支持的字段会明确报错，不等于兼容全部 YAML 选项。

在宿主 `rime.toy.toml` 顶层加入以下配置后，保存 UI 配置通常约 1–2 秒内自动生效：

```toml
watch_files = ["rime.toy.toml", "rime.toy.ui.toml"]
```

路径相对于宿主配置文件，运行 `target/<target>/release/` 下的程序应修改该目录的配置。host 以 200ms 周期监视，主循环每秒合并变化，等待至少 300ms 后通过独立 IPC 指令通知 UI 重新读取；无需重启 UI 或引擎，候选 model/revision 保持不变。UI 校验成功后重绘；文件暂时缺失、语法/字段/后端错误时记录日志并保留当前样式，修正并保存后再次尝试。初次启动缺失文件仍使用默认样式，启动配置非法仍报错退出。未开启监听时可继续从托盘“重启 UI”。

宿主配置本身始终被监视，即使 `watch_files = []` 也能重新启用 UI 监听。可热重载 `language`、`show_notifications_time`、`position_type`、`app_options` 和 `watch_files`。切换语言/时长时清掉旧的宿主限时提示，保留引擎编码/AUX；位置切换会丢弃旧 caret 缓存并重建所需 worker。定位支持 `mouse` / `auto` 和七种固定工作区位置，亦可从托盘选择。

文件缺失、语法错误或应用规则非法时保留旧配置；数据目录、`rime`、`use_caret_hook` 或未知宿主字段改变时拒绝**整次**重载，日志标记 `HOST CONFIG RELOAD REJECTED` 和需重启字段。请重启整个主程序应用这些变更。新监听/定位资源准备失败也保留旧配置；有效配置被接受后若引擎暂不可用，则记录 `APP OPTIONS RELOAD PENDING` 并继续重试。其他明确列入 watch_files 的文件变化至少去抖 300ms 后触发自动部署；维护/停用期间延后，删除监听取消待处理项。不要监听部署输出，以免反复部署。监视使用修改时间和文件长度，不保证检测到刻意保留这两个属性的修改。IPC 使用 Protobuf v1，与旧 JSON v6 不兼容，host/UI 需使用同批构建。自动化覆盖配置和规则替换，实际保存后的桌面行为仍待验收。

排查配置未生效：DebugView++ 中查看 `[startup] UI EXECUTABLE` 和 `UI CONFIG` 的实际 EXE/配置路径及生效布局、字号、margin/padding；`source=defaults (file missing)` 表示没有找到配置。`layout.type` 通常优先于兼容布尔值，但 `fullscreen=true` 加竖写标志会强制竖排文字全屏。请修改运行目录内的 `.toml`，不是 `.example` 或另一套 EXE 旁的配置。

`.cargo/config.toml` 为 Windows MSVC 构建启用静态 CRT，三个应用 EXE 无需额外部署 `vcruntime140.dll`。宿主仍动态链接 `rime.dll`；更换 librime 发行包时需另外检查其运行库依赖。

## 诊断与运行边界

启动诊断通过 `OutputDebugStringW` 输出，不写文件。先打开 DebugView++ 并启用 Win32 捕获，过滤 `[startup]`，再启动程序。输出包含 host/UI、PID、进入 `run()` 后的累计毫秒和各阶段耗时。`END` 表示离开阶段，不一定成功；错误另有 `HOST ERROR` / `UI ERROR`。首帧只在实际显示候选时产生，两程序累计时间起点不同，跨进程比较请用 DebugView++ 时间戳；Windows loader/DLL 加载时间不计入累计时间。

Explorer 重启后 host 会重新注册托盘，失败时每秒重试。UI 崩溃后每隔至少 3 秒重启，连续失败最多尝试 3 次；稳定运行 30 秒或手动重启后恢复预算。重启使用新 pipe 和最新 model，不重放旧意图。

桌面验收流程见[桌面验收清单](desktop-acceptance.md)。自动测试覆盖 pipe 跨进程往返及关闭 job 清理子进程，桌面交互仍需实测。

切换前景窗口或焦点 HWND 时，host 会取消旧组字、清空候选与提示，并使旧候选点击失效；下一次输入从空 composition 开始。WinEvent 监听为前景/活动窗口内焦点事件递增代数，因而已收到事件的“切走又返回同一 HWND”也会取消旧组字；同 HWND 内部焦点事件同样保守清理。每次清理还使旧 caret 查询/缓存失效。清理失败时先隐藏 UI，新按键重试清理成功后才进入引擎。

键盘和候选操作在调用引擎前记录目标，返回后再次同步；仅目标身份完整且 HWND、线程、进程及事件代数仍相同时注入 commit。无有效焦点时丢弃 commit。比较和 SendInput 仍非原子操作，未上报或尚未交付的虚拟控件焦点事件仍无法完整隔离；没有宣称实现全部 target/session token。桌面 Alt+Tab、同 HWND 输入框切换及快速往返待复验。

托盘“重新部署”会请求开始、成功或失败的无声系统气泡，文本随宿主 `language`；失败不再弹出阻塞式对话框。气泡独立于 `show_notifications_time` 控制的 AUX，Windows 勿扰/通知设置可能抑制显示。Explorer 暂不可用时记录日志，恢复后不补播旧气泡；部署错误细节见日志。

生命周期自动验收现已覆盖：第二个独立宿主拿不到单实例 mutex、正常释放和进程被杀后释放；崩溃重启间隔/三次上限/稳定 30 秒恢复预算/手动绕过；UI 子进程启动、替换和拥有者析构后实际退出；Shutdown 超时后的强制终止；Job Object 在 owner 异常结束时清理 UI。另有 `apps/host/tests/notifications.rs` 使用独立临时方案和真实 `rime.dll` 验证 Shift 切换、全半角、重新部署与标点提示；`apps/host/tests/candidate_navigation.rs` 验证目标切换清理入口取消真实组字、拒绝旧点击并允许重新输入。测试不安装全局 input hook。真实窗口、托盘呈现和 DPI 行为仍需桌面验证。

完整架构见[架构与数据流](architecture.md)，兼容进度及已知问题见[迁移进度](ui-migration.md)和[兼容性复核](legacy-review.md)。

