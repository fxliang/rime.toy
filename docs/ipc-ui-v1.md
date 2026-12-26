# Host ↔ UI Protobuf v1 契约

日期：2026-12-25。本文件固定本批实现的 **UI 专用 v1** schema、能力和资源策略；源码见 [ui.proto](../proto/ui.proto)。这是 [总体规划](ipc-protocol-v1.md) 的第一个生产子集，不分配 TSF 输入、恢复租约、context/session 或 AI stream 的编号。

## 范围与兼容

host 拥有引擎及权威 UiModel；UI 只消费通用快照、回传动作和展示反馈。样式、字体、backend 配置不进入协议，UI 仍自行读取独立 TOML。两端原有非阻塞 HostUiPort/ViewHostPort 接口保留。

默认 named pipe 连接已改用本协议，不提供 JSON 降级。旧 UI v6 是另一种 wire format，不能与 v1 配对；host/UI 需要成套更新。当前运行目录 EXE、用户配置和词库不随构建覆盖。未来升级这个 v1，须保留已分配字段并验证旧读新/新读旧。

## 帧和初始握手

每帧为 `u32 LE body_length + Protobuf Frame`，长度不含前缀。`Frame` tag 1 为 protocol_version，tag 2 为 connection_epoch。

| body tag | 消息 | 方向 |
|---|---|---|
| 10 | Hello | UI → host，仅初始 |
| 11 | Welcome | host → UI，仅初始 |
| 12 | Rejected | host → UI，仅握手拒绝 |
| 20 | Snapshot | host → UI |
| 21 | Intent | UI → host |
| 22 | Presentation | UI → host |
| 23 | ReloadConfig | host → UI |
| 24 | Shutdown | host → UI |
| 25 | RequestSnapshot | UI → host |

Hello 外层 version/epoch 都为 0，携带 min/max version、角色、supported/required capabilities。v1 的 wire version 为 **1**；角色 1=host、2=UI，0 无效。

能力 **1=UI_UTF8**，表示本文件全部 UTF-8 UI 快照/动作契约。UI 必须声明支持，初始客户端将其列为必需能力；host 只选择本实现支持的能力。未知 supported 可忽略，未知 required 拒绝，能力 0 无效。UTF-16 尚未分配能力或生产字段。

握手成功，host 返回 version=1、非零 epoch 的 Welcome，内含 host 角色、所选能力 `[1]` 及 body 上限 2MiB。输入与输出均使用该 version/epoch；UI 校验所选能力与大小限制。不额外进行一次 Hello 确认。

握手拒绝返回 version/epoch=0 的 Rejected：code 1=无共同版本或区间非法，2=能力不满足，3=错误角色。畸形结构、错误握手外层或非 Hello 首帧直接关闭；不执行领域操作。

普通消息出现在握手前、二次 Hello/Welcome、错误方向、错误版本/epoch、缺失或无法识别的 body 均关闭当前连接。未知普通字段由 prost 跳过；重复字段/oneof 按最终值规则解析后校验，不检测原帧的所有重复冲突。

## 连接身份和恢复

pipe 采用 owner-only DACL、拒绝远程连接、单实例及 first-instance 标志。host 只接受已启动 UI 的 OS PID，UI 校验服务端 PID 为启动参数中的 parent；握手自报角色不代替 OS 身份检查。host 在恢复子进程运行前设置期望 PID。

每个通过 OS 身份检查的连接尝试分配新非零 epoch，作用域为当前 host 进程；单调递增且拒绝溢出。epoch 是连接隔离标识，不是秘密、恢复凭据或 TSF session ID。

host 保留一个最新 model；每次成功握手自动发送该快照。UI 不再额外请求重复的启动快照；RequestSnapshot 可显式请求重新发布同 revision 的缓存内容。新连接重置发送 revision 与接收 revision；同连接的重复/旧 Snapshot 不覆盖较新的快照。

断线后 host 清除旧连接的待处理动作及展示反馈，保留最新 model。当前 UI worker 在断线后让 UI 退出，既有 host 生命周期策略以新 pipe/进程重新启动它；没有在同一 UI controller 内透明重连。服务端仍支持同一允许 PID 重新连接并执行新握手。

这不是动作可靠投递协议：尚无 action ID/处理结果 ACK，不重放断线动作。入队或写出成功不等于引擎已执行；需要精确一次行为的上层契约不在此批声明。

## 快照、文本和范围

Snapshot 固定包含 revision、Context、Status、SchemaIcons、可选输入位置、PanelPosition、可选应用 EXE 名称。完整数据定义以 schema 为准：

- Context：preedit、可选 commit_preview、auxiliary/kind、候选 label/text/comment、highlighted、page、total_pages。
- Status：方案 ID/名称、ascii/composing/disabled/full_shape。
- SchemaIcons：四种可选路径及 generation；路径为 Unicode 字符串，不传句柄。
- Rect：物理屏幕坐标的有限 float，width/height 非负；零高度仍表示点状锚点。
- PanelPosition：0 follow、1 center、2 top_left、3 top_center、4 top_right、5 bottom_left、6 bottom_center、7 bottom_right。

所有文本传 UTF-8 `string`，prost 校验其 UTF-8。Text 的 highlight/cursor 在 wire 上统一为 **UTF-16 code units**；生产适配器验证边界、不拆代理项、不接受反向或越界选区。现有领域 Text 和 renderer 仍使用 UTF-8 byte offsets，进入/离开 wire 时显式映射，不原地改变原字段语义。

默认空 Text 是有效值；Snapshot 的 Context/Status/SchemaIcons 及 Context 的两个 Text 必须有明确子消息。auxiliary kind 为 0 表示未设置，1 ASCII、2 full shape、3 option、4 deploying；其他枚举拒绝。空候选 highlighted=0，非空时必须在候选范围内。应用名和路径使用原有领域语义。

Text revision、候选 revision 和位置 revision 尚未从当前 model revision 拆分；不能宣称已解决位置改变导致的点击失效。UTF-16 表示、转换缓存和新领域文本类型留待后续能力扩展；本批做的是 UTF-8 文本与范围适配。

## 动作、展示反馈和配置重载

Intent 包含 revision 和 action oneof：highlight index、select index、scroll down、move down。bool=false 仍是一个有效且明确的 oneof 分支，不能当成没有动作。index/page 在 wire 使用 u32，不序列化 Rust usize。

传输层检查方向及 epoch；host 的现有 AppHost 再检查 revision 与候选/输入目标有效性。UI 仍只对成功呈现的 model 生成交互。这里没有新的 TSF TIP 路由，commit 继续由现有 host 输入路径处理，不进入 UI 协议。

Presentation 包含 revision 与四个导航方向，必须是 up/down/left/right 的排列，不接受未知枚举、缺项或重复。导航反馈仍走独立合并槽，host 保留既有版本有效性判断。

ReloadConfig 是独立控制消息，可重复合并，不需要提高 model revision。UI 继续自行校验配置，成功才替换；错误保留旧样式。Shutdown 优先于尚未开始的快照，但不抢占已经写入的帧；发送完后等待 peer 关闭或最多 500ms，再断开。

## I/O、队列和本批数值

每条连接一个后台 worker，用独立 OVERLAPPED/event 同时挂起 read/write；业务端只访问邮箱并触发 event，不等待 pipe。正常空闲和传输通过事件唤醒，没有 8ms 周期轮询；仅连接建立重试保留最多 8ms 间隔。

OVERLAPPED、事件及 buffer 在操作期间保持地址稳定；关闭先 CancelIoEx，再回收完成，不能提前释放内核仍使用的内存。顺序 writer 复用输出 Vec；Decoder 使用 BytesMut 接收/分帧，再从拥有存储的 Bytes 解码。当前 string 仍生成 owned String，不宣称字段零复制；异步 snapshot 邮箱拥有自己的领域模型。

| 项目 | v1 当前实现值 |
|---|---|
| body 总上限 | 2MiB，读 body 前先检查长度 |
| 非 Snapshot 控制帧上限 | 64KiB，容纳动态 backend 列表及设置 schema，解码后按消息类型校验 |
| 单 string 上限 | 1MiB，领域适配时校验 |
| 每快照候选数量 | 1024，领域适配时校验 |
| 每方向动作 FIFO | 64，满时明确错误或断开，不静默覆盖 |
| model / presentation / reload | 各一个最新值/合并槽 |
| 初始连接重试 / 握手 | 各最多 5s |
| 一帧写入 / 已开始接收的半帧 | 最多 2s / 5s，不能靠小幅进度无限延长 |
| Shutdown 发完后的等待 | 最多 500ms |

达到字段/候选限制的检查发生在 protobuf 解码后，不表示实现了通用 protobuf 分配预算。空闲已协商连接不设置读超时。断帧、坏 body、资源限制与超时只关闭当前连接，重连重新握手。Drop 取消未完成 I/O；不使用无限等待业务队列的退出流程。

## 生成与验证

生成代码随源码保存，正常 host/UI 构建不依赖 protoc。生成器使用独立锁定依赖，既不链接 librime，也不依赖实验 lab：

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/generate-ui-protocol.ps1
cargo.exe fmt --all
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/test-ui-protocol.ps1
```

CI 会先运行生成器，再检查 `src/transport/generated/rime.toy.ui.v1.rs`
没有未提交差异；因此修改 `.proto` 后必须同步提交生成的 Rust 文件。

生成器输出为 [generated](../src/transport/generated/rime.toy.ui.v1.rs)，适配与校验为 [ui_protocol.rs](../src/transport/ui_protocol.rs)，连接实现为 [named_pipe.rs](../src/transport/named_pipe.rs)。

协议测试脚本已验证 x64、x86 各 17 项传输测试，x64↔x86 测试进程互通，以及
legacy/win10/abc 三个 backend 的独立隐藏 UI 快照、重载和正常关闭。脚本只在临时目录
使用示例配置，不启动输入 host、不修改正在使用的配置或根目录 EXE；隐藏窗口验证
不代表真实输入/点击验收。

本批实际编译/测试结果与桌面限制记录在 [UI 迁移进度](ui-migration.md)。历史实验数据仍见各自报告，不能用于证明生产按键延迟或桌面验收。后续 schema 变更必须保留本批握手字节夹具，并扩展独立历史类型的互通测试。
