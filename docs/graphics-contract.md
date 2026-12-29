# 脚本与 WASM 的公共 UI 图形契约

`crates/ui-graphics` 是独立的平台无关 crate。原生 UI、Lua 场景入口与
WASM SDK `graphics` 共用同一组场景、字体、文字布局、surface 和校验类型。
它不依赖输入法 model、候选动作、Windows、Lua 或 Wasmi。

职责分为三层：

- backend 读取逻辑数据，决定样式、布局、命中、手势和业务动作。
- runtime 负责有界执行、不透明消息交换及只读服务；不解释输入法数据。
- UI shell 持有 renderer 和资源，校验整个输出，统一创建、移动、缩放、
  呈现及销毁窗口；renderer 负责文字与像素。

`RendererServices` 提供能力与文字测量，`PlatformServices` 独立提供屏幕环境。
scene 不包含 HWND、renderer 对象、引擎或 IPC。完整图形协议只是提交声明式
输出，脚本不直接调用原生 present。插件 ABI 为 2，旧版本明确拒绝；主程序、
UI、模块、脚本和清单必须成套更新。

## 完整场景

`SceneOutput { surfaces: Vec<RenderSurface> }` 表示整个可见窗口集合。
每项包含不透明 `id`、`scene` 和 `presentation`。空集合隐藏所有窗口，
移除 custom ID 释放窗口；render 与 pointer 输出使用同样的同步规则。

`RenderScene` 支持填充、线条、描边、阴影、文字、图片和嵌套裁剪。
`RoundedCorners { corners, child }` 为单个 FillRect/StrokeRect/Shadow 指定四角
是否圆角，顺序为左上、右上、右下、左下；不接受嵌套包装或其他子节点。
需要 `per_corner_rounding = true`，目前由 DirectComposition 提供。包装及子节点
各计一个节点；子节点仍校验几何、阴影能力和外部预算。该项为 ABI 2 的能力扩展，
旧 renderer 未声明能力时必须回退为已有 primitive 或报错。
DirectComposition 的 `corner_style` 支持 `circular` 圆弧、`legacy`（0.382 控制点
Bézier）和 `continuous`（0.42 控制点近似）；legacy 后端默认选择 `legacy`。
文字使用完整 `FontSpec`、`TextFlowSpec`、`TextLineSpacing` 和可选 caret。
测量使用 `TextLayoutRequest` 的同一套字体/flow/行距描述。
`max_width` 无显式 flow 时按 whole-word 折行；显式 Character/WholeWord
的宽度优先。caret 使用 UTF-16 code-unit offset；输入法快照的文本范围仍为 UTF-8 byte offset。

scene 坐标为 DIP，`FontSpec.point_size` 为点数（1 pt = 96/72 DIP），
两个 renderer 的测量和绘制使用相同换算。`presentation.explicit_origin` 是物理屏幕像素；
`scale` 可显式指定 DIP 比例，不指定则采用锚点所在显示器。
`input_position` 是 backend 选择的屏幕参考矩形，`panel_position` 为通用定位策略。
pointer 以实际来源窗口的 origin/scale 转换为局部 DIP。

能力查询决定支持范围；请求了不支持的能力会报错。HWND Direct2D 支持
不透明窗口、节点 alpha 混合、文字行距与范围字体，但不支持窗口透明和竖排文字。
DirectComposition 支持窗口透明与竖排。XAML Island 当前仅供 eleven，
不在脚本 renderer 选择中。不同 renderer 的字形栅格化不保证像素完全一致。

外部场景最多 8 个窗口，共 2048 个节点、256 个命中区、8 层裁剪。
每个 surface 的 DIP 尺寸不超过 8192；按显式 scale 计算的像素面积不超过
16,777,216，全部 surface 合计不超过 33,554,432；shell 按实际显示器 scale 再校验。
外部字号不超过 256 pt，单段文字最多 64 KiB，几何值绝对值不超过 65536 DIP，
阴影 blur 不超过 256 DIP。布局请求与场景都校验有限数、字体范围、笔画宽度和 caret 边界。
这些限制是执行/资源边界，不提供内部滚动策略。

## Lua

`model` 直接提供完整逻辑数据：
包含 context、status、application、位置、选区和预览等逻辑字段；方案图标
路径替换为 `status:Chinese` 等受控资源键。无重复平铺字段或隐式文字度量。
`context` 提供 settings、max_width、max_height、dark 和 environment。

```lua
function render(model, context)
    local env = platform.environment(context.environment.anchor)
    local font = { family = "Arial", point_size = 12, weight = 700, italic = true }
    local metrics = renderer.measure_layout { text = "Hello", font = font }
    return { surfaces = {
        {
            id = { custom = 7 },
            scene = {
                size = { width = 160, height = 40 },
                background = { red = 240, green = 240, blue = 240, alpha = 255 },
                nodes = {
                    { Text = {
                        rect = { x = 8, y = 8, width = 144, height = metrics.height },
                        text = "Hello", font = font,
                        color = { red = 0, green = 0, blue = 0, alpha = 255 }
                    } }
                }
            },
            presentation = {
                size = { 160, 40 }, explicit_origin = { 100, 200 }, scale = env.scale
            }
        }
    } }
end

function pointer(model, event, context)
    -- Optional graphics replaces the complete SceneOutput.
    return {}
end
```

`renderer.capabilities()`、`renderer.surface_capabilities()` 返回公共能力；
`renderer.measure_layout` 接受完整布局请求，包括可选 `flow`、`line_spacing`。
`platform.environment(reference_or_nil)` 按任意屏幕参考矩形查询环境。
这些通道与业务 model 独立。`id = "main"` 表示 Main，
`id = { custom = 7 }` 表示 backend 的局部窗口 ID。

pointer 返回 `{graphics = SceneOutput, action = ...}`，两项均可省略。
业务动作为 select/highlight/page/move，由输入法 backend 校验。
脚本自行命中并明确返回动作；图形 hit_regions 仅提供不透明字符串 ID 和矩形，
没有自动 hit action 回退。

## WASM

`ABI_VERSION = 2`，使用 `export_backend!(render, pointer)` 导出 allocator 和
两个必需入口，使用公共 scene 协议。

输入法 render 接受 `input_method::Request`，输出 `graphics::SceneOutput`；
请求直接包含完整 model、settings、max_width、max_height、dark 和 environment。
pointer 接受 `input_method::PointerRequest`，输出 `input_method::PointerResponse`。
pointer 请求包含来源 surface、`event {revision, kind, x, y}` 及完整 context；
响应的 `graphics = None` 保留当前场景，Some 则替换整个窗口集合。
`Action` 支持 Select、Highlight、Page、Move。
SDK 的 `scene` 模块自身保持输入/动作泛型，不包含输入法字段。

`services::{capabilities, surface_capabilities, measure_layout, environment}` 使用
`rime_ui_v2.service(input,len,output,capacity) -> i32` import。
请求为带 service 标签的 JSON，响应为 JSON Result，返回写入字节数；
负数表示缓冲/执行边界错误。输入和输出各不超过 64 KiB，
每次 guest 执行最多 512 次服务调用；guest 分配并拥有缓冲。
所有能力、环境与文字布局服务共用调用预算。
无 WASI、文件、网络、引擎或原生窗口访问。

两个 Rust 示例已使用完整协议、通用裁剪、caret 和布局测量服务。
可通过清单声明的 renderer 设置选择 HWND 或 DirectComposition。

## 图片资源与生命周期

清单可声明包内资源：

```toml
[resources]
logo = "assets/logo.png"
```

最多 32 项，每项不超过 8 MiB，路径必须在包内，不能是绝对路径或包含上级目录，
规范化后的目标也不能逃离包目录。图片解码限制为 4096×4096。
scene 使用 `Image.resource = "logo"`；宿主负责加载和缓存。
未知键报错，不能把资源键当作文件路径。方案图标由 shell 单独注册，
资源 revision 保留同路径内容更新的失效语义。插件图片在实例重载时重新加载。

平台 DPI/display/work-area 变化触发完整 backend 重布局，普通绘制唤醒仍可复用场景。
每个原生窗口事件携带内部实例 token，销毁后的队列事件和延迟回调不能命中新实例。
运行/呈现失败由 shell 尝试切换到 legacy，保留用户保存的选择；
fallback 本身失败会记录错误，并停止对同一故障无限重试。
真实跨屏 DPI、焦点和完整桌面交互仍需单独验收。
