# Web 候选窗口（二开接口）

Web backend 允许二开直接使用 HTML/CSS/JavaScript 定义候选窗。
`backends/web.rs` 负责输入法 model/action；shell 的 `webview.rs` 持有
WebView2 Composition controller、DirectComposition visual 和非激活窗口。
DOM 不转换为 `RenderScene`，WebView 不属于 Lua/WASM 可选择的通用 scene renderer。

## 安装与选择

需要系统已安装 Microsoft WebView2 Runtime；缺失时插件列表会显示不可用原因。
构建任务与发布包包含 `backend/example.web/`；直接 Cargo 构建时，可将
`examples/web-backends/example.web/` 整个目录复制到 EXE 旁的 `backend/`。

在 `rime.toy.ui.toml` 中选择：

```toml
backend = "web:example.web"

[backends."web:example.web"]
font_size = 16
accent = "#6750a4"
```

也可以从托盘刷新后端列表并选择。设置字段通过插件清单声明和校验，未知字段报错。
网页资源更新后使用“重载 UI 配置”或重启 UI，重新创建页面；当前不监视 HTML/CSS/JS 文件。

## 插件结构

```text
backend/my.web/
  backend.toml
  index.html
  rime-toy.js
  main.js
  style.css
```

```toml
id = "my.web"
name = "我的候选窗"
version = "0.1.0"
runtime = "web"
abi_version = 1
module = "index.html"
```

Web ABI 独立版本为 1，不使用 Lua/WASM 的 scene ABI 2。
入口须在插件目录内；入口所在目录映射为 `https://rime-toy.localhost/`，
CSS/JS/图片使用相对 URL。通常将入口放在插件根目录。
`settings` 声明格式与 Lua/WASM 相同，参考示例 `backend.toml`。
本后端面向受信任的本地二开页面，不提供原生 host object、文件或引擎调用接口；
顶层页面不能跳转到其他地址或打开新窗口。示例 CSP 限制脚本、资源与网络来源。

## JavaScript API

先加载示例中的 `rime-toy.js`，再加载自己的脚本：

```javascript
rimeToy.onUpdate(update => {
  const { model, settings, dark, environment } = update;
  // 使用 textContent 写入 preedit/candidate，避免将用户输入解释成 HTML。
  preedit.textContent = model.context.preedit.value;
  button.textContent = model.context.candidates[0]?.text ?? "";
  button.onclick = () => update.select(0);
  update.resize(300, 100); // CSS px；包含自绘阴影所需留白
});
```

每次更新包含完整逻辑 model、已校验 settings、系统 dark、工作区 environment。
`model.revision` 是十进制**字符串**，避免 JS number 损失 u64 精度；
文字 cursor/highlight 仍是 UTF-8 字节偏移，不是 JS UTF-16 下标。
environment 的 anchor/work_area 为物理屏幕像素，scale 为 DPI 比例。

| API | 语义 |
| --- | --- |
| `rimeToy.onUpdate(callback)` | 订阅更新；返回取消订阅函数 |
| `update.select(index)` | 选择当前页候选，零起始索引 |
| `update.highlight(index)` | 更新引擎高亮 |
| `update.page(down)` | true 下一页，false 上一页 |
| `update.resize(width, height)` | 内容尺寸，CSS px；各轴 1–4096，最终受工作区限制 |

方法绑定该次更新的 revision。应让 DOM 事件闭包使用构建该元素的 `update`，
不要把旧元素的点击改绑定到新 model。原生端拒绝过期 revision、越界索引、
隐藏/禁用状态和非法尺寸，动作通过既有 `UiSession`/IPC 回传给 host。
浏览器回调只入队，UI 外层循环统一处理；切换后端后旧实例的消息不再消费。

## 设置窗口预览

设置窗口的 Web 后端分页可直接预览 HTML/CSS/JS，使用固定候选样例、当前草稿
settings 和设置窗口明暗主题。预览是禁用输入的子窗口，裁剪在预览区域内；内容
过大时通过合成变换等比缩小，不改变页面 CSS 字号及尺寸回报语义。点击不连接引擎。
页面尺寸和浏览器错误由设置窗口周期刷新处理，收起/切换后端/关闭时释放实例。
预览使用独立的 `%LOCALAPPDATA%/rime.toy/WebView2-preview` 数据目录。
初始化在同一 STA 上按设置窗口周期帧异步推进，等待时显示“正在加载后端预览…”，
仍可操作表单、切换或关闭；收起/切换/关闭会取消尚未完成的加载。
首次加载仍需启动 WebView2；修改后端设置目前会重新创建页面。

## 透明背景

原生窗口没有不透明底板；使用 `WS_EX_NOREDIRECTIONBITMAP`、DirectComposition
和 WebView2 的 alpha=0 默认背景。**不对整窗设置 opacity**，文字与候选内容可以完全不透明。

```css
html, body { margin: 0; background: transparent; }
body { padding: 12px; }
.panel {
  background: #fff;
  border-radius: 18px;
  box-shadow: 0 3px 10px #0004;
}
```

CSS 可自行定义圆角、阴影、透明洞和不规则视觉形状；需要把阴影留白算入 resize。
透明视觉不等于鼠标穿透：当前原生命中区域仍是窗口矩形，CSS 透明区域不会自动
穿透到其他应用。逐像素/自定义原生命中区域尚未实现。

## 生命周期与当前边界

- 环境、controller 创建及页面 DOM 就绪各有 15 秒超时，失败沿用现有启动回退/重载回滚逻辑。
  在 `DOMContentLoaded` 后接收 model，不等待图片等资源全部加载；桥接脚本应使用
  普通或 `defer` 脚本注册监听，异步加载的业务代码需自行保存/消费最新 model。
- 切换与重载创建新浏览器实例，关闭旧 controller/窗口；用户数据目录位于
  `%LOCALAPPDATA%/rime.toy/WebView2`。
- 空 model/禁用状态隐藏窗口；窗口跟随输入锚点并按工作区翻转、限宽限高。
- 浏览器进程失败触发 legacy 回退，保留用户保存的后端选择。
  呈现暂遇 `E_ACCESSDENIED` 时隐藏并保留 Web 后端，后续刷新重试。
- 当前为单候选窗口，支持鼠标移动、左键和滚轮；不接管键盘焦点。
- 当前不支持原生截图接口、自定义方向键映射、
  多窗口、触摸/笔输入或 Web 后端的 schema 图标资源解析；页面可使用自身包内图片。
- 透明像素合成、真实输入点选不抢焦点、分数 DPI/跨屏、锁屏恢复以及 x86/ARM64
  需分别完成桌面验收；编译或浏览器桥接测试不能替代这些验收。

验证进展见[迁移状态](ui-migration.md)。

## 启动慢或重启后回退排查

候选 UI 首次启动需要创建浏览器 controller 并加载页面，期间尚未处理候选 model，
快速完成的输入可能不会显示候选窗。不要仅凭第一次输入无窗口判定插件未被选择。
启动诊断保存于 `%LOCALAPPDATA%/rime.toy/webview-startup.log`，包含 PID、时间戳、
environment/controller/page 各阶段耗时、初始化结果及首个非空 model/窗口显示请求。
日志不记录候选或预编辑文本；超过 64 KiB 后从新记录开始。设置异步预览记录阶段耗时，
初始化失败在设置界面显示；`BEGIN`/`END` 总耗时记录用于候选 UI 的同步初始化。
`result=ready` 表示页面 DOM 已就绪，不等同于首帧已上屏；`FAILED` 后记录具体失败阶段。
呈现错误还记录具体 API 和是否可重试。日志是排查依据，不用于判定首帧桌面验收通过。

host 的“重启 UI”先请求旧进程正常退出，最多等待 1.5 秒，再执行原有强制清理。
需成套更新 host/UI 才能使用这个流程，单换 UI 不会改变旧 host 的重启行为。
