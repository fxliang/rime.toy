# TSF 与服务化 IPC 实施计划

更新日期：2026-12-25。状态：**分阶段实施规划，阶段 0 尚未整体完成**。

本文规划 TSF、多客户端输入和未来云输入/AI 辅助输入所需的 IPC 与服务边界。目标是先确定通信模型和交付语义，再实现 TSF。本文是实施计划，不代表 Rune、WASM 或某个云服务已经确定采用。

统一方案及文档索引见 [首版协议总体规划](ipc-protocol-v1.md)；已确认的编码规则见 [编码决策](ipc-encoding-decision.md)。本文保留实施分解与设计说明，下文消息名和字段列表为逻辑示意，不分配生产 tag/能力编号，也不要求每帧重复全部身份字段。

2026-12-25 进入 host↔UI 基建实施：已按 [UI Protobuf v1 子契约](ipc-ui-v1.md) 接入 UTF-8 schema、握手/epoch、overlapped I/O 与现有邮箱端口。子契约单独分配 UI 编号，不代表完整阶段 0/1、输入会话或 TSF 已完成；实际验证见 [UI 迁移进度](ui-migration.md)。

## 目标与边界

当前程序由一个 host 进程拥有 librime，一个独立 UI 进程通过 named pipe 接收 `UiModel` 并回传 `UiIntent`。这个结构适合单个 host/UI 对，但 TSF 会带来以下变化：

- TSF DLL 运行在多个应用进程中，输入回调要求短时同步响应。
- 多个客户端可能同时连接，焦点、文本上下文和组合状态必须分别路由。
- 结果可能在请求之后很久到达，且客户端可能已经失焦、断线或被宿主拒绝编辑。
- UI、云输入、AI 辅助和诊断都可能成为双向异步数据流的消费者或生产者。
- 服务进程可能服务不同的 Windows 登录用户；用户词库、配置和日志不能混用。

计划的目标是建立一个可演进的本机服务协议：

1. 输入请求、编辑结果、状态事件和流式建议都支持双向传输。
2. 一次性结果、可合并状态和可取消任务具有不同的协议语义。
3. 断线、重连、超时、取消和重复投递不会把旧结果写入新文本上下文。
4. 同一用户的多个客户端可以共享服务和引擎调度；不同用户之间完全隔离。
5. named pipe 作为 Windows 本机传输的默认实现，但协议层不绑定某一种 transport。
6. 先实现本机 IPC；云端访问由服务端的受控适配器负责，TIP 不直接访问网络。

## 推荐的总体结构

```mermaid
flowchart LR
    subgraph U1["登录用户 A"]
        T1["应用进程 × N<br/>TSF TIP DLL"]
        UI1["候选 UI"]
        S1["用户 A 的 rime 服务"]
        T1 <-->|输入 RPC| S1
        UI1 <-->|展示/交互 RPC| S1
    end

    subgraph U2["登录用户 B"]
        T2["应用进程 × N<br/>TSF TIP DLL"]
        UI2["候选 UI"]
        S2["用户 B 的 rime 服务"]
        T2 <-->|输入 RPC| S2
        UI2 <-->|展示/交互 RPC| S2
    end

    S1 --> R["本地引擎与扩展适配层"]
    S2 --> R2["本地引擎与扩展适配层"]
    R -.-> C["可选云/AI provider"]
    R2 -.-> C
```

推荐每个登录用户一个服务实例，而不是一个系统级服务直接打开所有用户目录。服务实例由当前用户的托盘/启动组件按需启动，并使用该用户的配置、用户词库和日志目录。未来如果需要系统级 supervisor，它只负责启动、监控和回收用户服务，不拥有用户数据，也不直接处理输入文本。

这样可以避免把“Windows 服务身份”和“用户数据目录”混在一起。若将来需要跨用户的共享云配置，应该单独定义只读的系统配置或经过明确授权的 broker 接口。

## IPC 分层

协议分为三层，不能把所有消息塞进当前 UI v6 的 `Payload`：

### 传输层

传输层只负责连接、帧边界、并发收发、身份检查和连接关闭：

- little-endian `u32` 长度前缀；
- 每帧有最大尺寸，超限立即断开；
- 一条连接支持一个发送方向和一个接收方向同时工作；
- 写入由单独 writer 顺序化，业务线程不能直接写 pipe；
- 读取、解析和业务处理分开，不能在 pipe 线程中执行 librime 或 COM；
- 初始握手完成协议版本、角色、实例身份和能力协商，并核对 OS 用户/peer 身份；输入 Attach 可合并这些信息，在一次往返内完成协商与恢复；
- 连接拥有不可复用的 `connection_epoch`；
- 传输错误只使当前连接失效，不能自动把迟到结果交给新连接。

### RPC/消息层

输入采用专用 Attach/Input/Update/Progress 消息族；控制 RPC 与扩展流可采用 `oneof` 顶层帧。下面仅展示通用消息语义，不规定所有载荷统一套用该包装：

```text
Hello
Request { request_id, operation }
Response { request_id, result | error }
Event { event_id, stream_id, event }
Cancel { request_id | stream_id }
Ack { stream_id, sequence }
```

`request_id` 只负责一问一答的关联，不能替代输入序号。输入确认尽量搭载 cancel/applied 等水位，不再额外要求逐按键 request ID、独立 ACK 或额外往返。`stream_id` 用于有独立生命周期的建议等扩展流，不能与 input session 混作同一身份。事件必须带序号或版本；可合并事件必须标明合并规则。stream ACK/credit 不表示宿主已应用输入。

输入、UI 使用独立连接；扩展流连接和复用方式在契约阶段确定。分离通道避免同一 pipe 大帧阻塞，不代替共享引擎和 CPU 的公平调度。

### 领域层

领域层至少分成四类：

| 类型 | 例子 | 语义 |
|---|---|---|
| Command/Request | `ProcessKey`、`SelectCandidate`、`SetOption` | 有明确调用者和结果 |
| Input delivery | `Input(seq)`、`CancelThrough(seq)` | 严格保序、可恢复、不可静默丢失 |
| Snapshot | 输入状态、候选列表、配置能力 | 可用版本替换旧值 |
| Stream event | AI token、云候选、诊断进度 | 可取消、可限流、允许部分结果失效 |

当前 `UiModel` 仍可作为 Snapshot。`UiIntent` 需要增加会话身份和候选版本，成为绑定到输入会话的 Command。

## 输入协议必须先于 TSF 实现

TSF 的同步回调和 IPC 的异步处理之间需要一个明确状态机。建议每个 TIP 实例维护一个逻辑 `InputSession`，它包含：

```text
tip_instance_id
session_id
context_id
context_generation
connection_epoch
next_input_seq
cancel_seq
applied_seq
focus_state
composition_state
```

每个 `Input` 都携带递增的 `seq`，具体跨 session 作用域与空洞规则待契约固定。服务端按 session 和 seq 处理，不按 pipe 到达顺序猜测身份。输入结果必须能验证以下逻辑归属；连接已绑定的部分可通过绑定关系校验，不要求每帧重复：

```text
session_id
context_id
context_generation
seq
handled
commit
composition_snapshot
engine_revision
```

还需要区分处理、传输与宿主编辑进度：

- `processed_seq`：引擎已处理到的输入；
- `delivered_seq`：结果已发送给 TIP；
- `applied_seq`：TIP 已将结果成功写入宿主文本。

取消/过期结果另有 retired 或等价终结语义，不计作 applied。这些是逻辑概念，未规定都使用独立 wire 水位；累计确认必须定义为可安全确认的序列前缀，不能越过未解决结果只取最大 seq。

服务端在得到安全的应用/终结确认后回收对应缓存，不能在 `processed_seq` 时假设文本已写入。TIP 失焦或旧 composition 被终止时使旧结果失去编辑资格；宿主拒绝 edit session 则按明确失败/重试规则处置，必要时取消，不能假定每次拒绝都等同于取消。

提交文本和 preedit 必须是一个有顺序的编辑效果：

```text
commit old composition
→ create/update new composition
→ update caret and candidate anchor
→ report applied_seq
```

如果提交与新 composition 的写入无法在同一宿主编辑事务中完成，协议需要记录已完成的阶段，不能简单重放整条结果，否则会重复提交。

## 双向异步与云/AI 扩展

未来的云输入或 AI 辅助不应复用 `ProcessKey` 的同步响应路径。建议定义独立的 `SuggestionStream`：

```text
StartSuggestion {
    stream_id,
    session_id,
    context_generation,
    input_revision,
    query,
    policy
}

SuggestionChunk {
    stream_id,
    sequence,
    replace_from,
    items,
    is_final
}

CancelStream {
    stream_id,
    reason
}
```

关键规则：

- stream 绑定 `session_id + context_generation + input_revision`；
- 新输入或失焦可以取消旧 stream；
- chunk 只更新建议区或候选区，不能直接提交正文；
- 需要提交的 AI 结果必须经过显式 `AcceptSuggestion` command，再进入普通编辑效果序列；
- 远端 provider 不得直接获得 TIP pipe；
- provider 只能看到经过策略过滤的文本，并受超时、大小、速率和日志脱敏限制；
- 完整替换快照可保留最新有效版本；追加式 token/chunk 不能任意丢弃，须检测 sequence 缺口，并通过背压、终止或完整快照恢复；
- End/Error/Cancel 等终态不能因快照合并被丢失；
- 网络失败应结束 stream 并返回可诊断错误，不影响普通本地输入。

这样可以让 AI 返回延时数据，而不会让 TSF 键盘回调等待网络，也不会让异步建议绕过宿主文本编辑状态机。

## 多客户端与会话路由

服务端应把连接、TIP 实例、输入会话和 TSF context 分开建模。以下表示逻辑关系，不表示连接拥有更长生命周期的 TIP/session：

```text
Connection / epoch → 绑定 TipInstance 与 InputSession
TipInstance
  └─ InputSession（数量与 context 映射待定）
       └─ ContextState / visit
```

- `Connection`：一次 pipe 连接，断开即失效；
- `TipInstance`：一个 TIP DLL 实例，重连时可恢复；
- `InputSession`：服务端的逻辑输入会话，可在连接短暂断开时保留租约；
- `ContextState`：应用中的 TSF 文本上下文，包含 composition 和宿主资源；
- `visit`/`generation`：焦点变化、失效或重建后递增。

候选 UI 的动作必须绑定 `session_id + candidate_revision`。UI 点击先到服务端，服务端再把候选动作交给拥有该 session 的 TIP；TIP 确认当前 context 仍有效后，才把动作作为输入序列的一项送回引擎。这样旧 UI 不能对新应用选词。

服务端需要限制：

- 每用户最大连接数；
- 每 TIP 最大未确认输入数；
- 每用户最大 session 数；
- 每 stream 最大并发数；
- 单帧和单字段最大长度；
- 失联 session 的租约时间；
- AI/云请求的总带宽和并发数。

回收只能选择明确空闲的 session：无焦点、无 composition、无待写结果、无未确认输入、无活动 stream。

## 用户隔离与服务生命周期

推荐的第一版部署模型：

1. 当前用户启动 `rime.toy.exe` 服务实例。
2. 服务实例创建用户专属 pipe 名称，名称中包含受验证的用户/登录会话组件和随机实例标识。
3. pipe DACL 只允许该用户和必要的受限应用身份。
4. 连接后同时验证 pipe 客户端 PID、进程路径和握手中的角色。
5. 服务端从自身环境解析用户目录，不接受客户端任意传入的词库和日志路径。
6. 服务退出时关闭所有输入 session，TIP 只能重连或退回宿主输入。

服务实例不应把用户名直接拼入 kernel object 名称而不验证。名称组件必须限制字符集和长度；服务重启后使用新实例 ID，旧连接不能复用。

如果 Windows 的 UWP/AppContainer、低完整性浏览器或远程桌面场景需要连接，应为这些身份定义单独的安全策略，不能把 pipe 改成 Everyone 可写。

## named pipe 是否够用

对于本机输入 IPC，named pipe 是当前推荐的首选；是否满足目标延迟仍需实测。选择依据是：

- 输入事件和状态消息很小；
- 往返延时主要由 TSF 回调、调度和 librime 处理决定；
- named pipe 支持全双工、消息方向独立和 Windows ACL；
- 不需要 TCP 端口、网络发现或额外的本机 socket 兼容层；
- 同一用户的多个连接可以由独立 pipe instance 并发处理。

但 named pipe 不是无限制的消息总线。实现时要避免：

- 在 TSF 回调中同步执行阻塞读写；
- 让一个慢客户端占用全局 writer 或引擎线程；
- 用无界队列缓存 AI token、候选快照或断线结果；
- 用大型 JSON 快照频繁刷新；
- 把所有客户端复用为一个顺序连接，导致一个客户端阻塞其他客户端。

性能计划应使用 Windows 实机测量，而不是凭理论决定替换 transport。至少测量：

| 场景 | 指标 |
|---|---|
| 单 TIP 连续按键 | pipe 往返 p50/p95/p99 |
| 多 TIP 并发输入 | 各客户端尾延时和公平性 |
| 断线重连 | 重连时间、补发数量、重复结果数 |
| UI 高频快照 | 合并后的帧率、队列长度和 CPU |
| AI 流式输出 | 替换快照合并率、增量背压/缺口恢复、终态交付、普通输入延迟 |
| 大候选列表 | 序列化时间、帧大小和峰值内存 |

首版新协议已确认使用 Protobuf/prost，framing 为 `u32` LE 长度 + Protobuf body；UTF-8 为兼容基线，UTF-16LE bytes 按用途和能力启用。详见 [编码决策](ipc-encoding-decision.md)。
当前 host/UI 已迁移为 UI Protobuf v1。Protobuf/Cap’n Proto 的 [选型调研](ipc-codec-research.md) 与实测保留为历史决策依据；比较包含校验、实际字段访问、对象转换与真实 pipe 往返，不仅测根对象访问。

只有在需要跨主机、跨容器或非 Windows 客户端时，才考虑增加 TCP/Unix domain socket 等 transport。transport 抽象应从第一天存在，但不应因为假设的性能问题提前维护多种实现。

## 协议演进规则

协议需要在首次发布前规定：

- 协议版本与能力集合分离；
- 新字段只追加，禁止复用已发布字段编号；
- 未识别的可选事件可以跳过，未知的必需能力必须拒绝；
- 错误包含稳定的 code、可读 message 和是否可重试；
- request/response 的 ID 只在连接内有效；
- session/stream ID 具备明确的唯一性、作用域与重用规则；需要恢复凭据时另行规定，ID 本身不能代替连接鉴权；
- 所有时间限制由双方协商上限，客户端不能要求服务端无限等待；
- 版本升级期间旧 TIP 可能驻留在已打开的应用中，服务端必须兼容或明确拒绝；
- 服务端重启和客户端重连不得把旧 connection 的响应投递给新 connection。

跨进程 wire schema 应独立于 Rust 业务类型。首版采用 Protobuf/prost，bytes 字段优先使用 Bytes 共享接收存储，明确异步队列与 buffer 池的所有权和回收时机。Cap’n Proto/capnp 保留在独立实验中，不进入首版生产握手或依赖。旧 UI v6 JSON 已由 UI 子契约替代，也不作为输入协议的长期约束。

## 分阶段实施

### 阶段 0：契约和测量基线

本阶段从 Protobuf/prost 与 Cap’n Proto/capnp 对照开始，首版编码策略现已确认。实验本身不接入产品；后续已按 UI 子契约开始基建迁移，TSF 仍未接入。

2026-12-25 已实施独立 [codec lab](../tools/ipc-codec-lab/README.md)，完成首轮 Windows x64 三轮对照、双向 pipe 与文本/schema 实验；x86 自身及 x86↔x64 互通验证通过，ARM64 仅编译检查通过。详见 [实测报告及限制](ipc-codec-results.md) 和 [已确认策略](ipc-encoding-decision.md)。这不表示阶段 0 整体验收完成：完整交付状态机、真实当前链路基线、生产 ID/epoch/领域 schema 契约与资源指标仍需补齐。
后续已补做 [prost Bytes/接收 buffer 复用实验](ipc-prost-shared-results.md)，接收端 allocation 和候选/文本消费成本明显下降；小消息和高并发尾延迟仍需单独优化。
另完成 [与固定 weasel-rs fork 的策略收益对照](ipc-fork-comparison.md)，区分共有设计、无需改 wire 的实现优化和 UTF-16 的转换/缓存成本；同 schema 微基准不代表完整 fork/TSF 性能排名。

产物：

- 领域对象图和状态机；
- `Connection/TipInstance/InputSession/ContextState/Stream` 的 ID 规则；
- named pipe 基准工具；
- 当前单 host/UI 协议的帧大小、延时和队列指标；
- 两种编码的合成消息样本、UTF-8/服务端统一 UTF-16 转换对照；
- 独立 V1/V2 schema、双向兼容矩阵及能力协商测试；
- 可重复运行的双进程实验工具、原始数据和编码选型报告；
- 输入安全不变量清单。

验收：

- 能用纯 Rust 状态机测试焦点切换、取消、重连、迟到结果和重复结果；
- 基准工具能模拟至少 32 个客户端；
- 两种编码完成小消息、候选快照、双向异步更新及混合负载对照，包含校验和实际字段访问成本；
- 新增字段/消息、缺字段、未知分支与 UTF-16 迁移通过兼容测试；报告明确历史版本支持范围；
- 不修改现有桌面行为。

### 阶段 1：全双工 IPC 核心

当前进度：UI 专用 UTF-8 核心已接入；输入协议、独立多客户端调度、生产公平性/尾延迟与完整兼容矩阵仍待后续实施和验收。

产物：

- 独立 transport crate/module；
- 初始握手与版本/能力协商；输入专用消息及控制 RPC/扩展事件的边界，不强制统一包装或逐按键 ACK；
- writer/reader 分离；
- 连接 epoch、大小限制、DACL 和 PID 校验；
- 有界队列、超时和关闭语义；
- 选定编码的 wire schema 与兼容性测试。

验收：

- 双方可以同时发送请求和事件；
- 慢消费者不会阻塞其他连接；
- 断线不会交付迟到帧；
- 恶意长度、错误角色和错误版本会被拒绝。

### 阶段 2：多客户端输入会话

产物：

- `InputSession` 与 `seq/cancel_seq/applied_seq`；
- 服务端结果缓存和断线租约；
- 多 session librime 调度；
- hook 前端适配新协议，保持旧行为。

验收：

- 多应用同时输入不会串 session；
- 结果只被对应 context 接收；
- 重连可以补发未确认输入而不重复执行已确认输入；
- 服务端重启后旧 session 明确失效或按设计恢复；
- 测量结果满足设定的输入延迟预算。

### 阶段 3：TSF 最小闭环

产物：

- 独立 TIP DLL；
- TSF 注册、context 生命周期、按键回调；
- composition、commit、caret 和最小候选状态；
- TSF 与 hook 模式互斥；
- 应用侧拒绝 edit session 和主动终止 composition 的处理。

验收：

- 普通 Win32 编辑框、记事本、浏览器和至少一个 Electron 应用完成输入；
- key down/up、重复键、焦点切换、失焦清理没有重复或残留文本；
- UI 候选窗仍能显示且只绑定当前 session；
- 真实 Windows 桌面测试通过。

### 阶段 4：候选交互与 UI 迁移

产物：

- 候选动作经 session/candidate revision 校验；
- 在已迁移的 UI v1 连接上补全正式输入 session/context 绑定和候选动作契约；
- UI 重启后请求当前 snapshot；
- 多用户 UI 实例和生命周期管理。

验收：

- 旧 UI 点击不会作用于新输入框；
- UI 重连不会清除有效 composition；
- 鼠标选词与键盘输入顺序一致；
- legacy、win10 与 abc backend 都通过相同的领域协议测试。

### 阶段 5：异步 suggestion stream

产物：

- 可取消的 suggestion stream；
- 本地 provider 接口；
- 云/AI provider 的超时、限流、隐私策略和错误映射；
- `AcceptSuggestion` 到普通编辑效果的转换。

验收：

- 延迟 chunk 不能写入失焦或新 revision；
- 取消后不再展示旧建议；
- provider 失败不影响本地输入；
- 流式输出不会增加 TSF key callback 的阻塞时间。

## 主要风险与决策门

1. **named pipe 延迟不达标**：先优化队列、编码和调度；只有实测显示 pipe 本身是瓶颈时才增加另一种 transport。
2. **librime 多 session 资源成本过高**：限制活跃 session，采用空闲 session 回收；不要回到全局焦点隐式路由。
3. **TSF 宿主拒绝编辑**：以 edit effect 的阶段记录和可重试状态解决，不能靠重复执行完整 response。
4. **旧 TIP 升级兼容**：发布前固定字段编号和版本策略；旧 DLL 不能依赖服务端强制升级。
5. **云/AI 隐私和延迟**：provider 只在服务端运行，输入默认不离开本机；任何外发策略都必须成为明确配置和能力。
6. **服务化生命周期复杂**：先做每用户单服务实例；系统级 supervisor 作为后续独立阶段，不阻塞 TSF 最小闭环。

## 当前建议

编码选型、独立 named pipe 基准、Bytes 复用与 fork 真实 schema 对照已完成，UI v1 子契约及传输基建已接入。下一批先完成该子集的真实 UI 验收与资源测量，并继续补齐输入领域草案、ID/revision 规则、完整交付状态机、历史兼容矩阵及资源/延迟预算；不重复进行生产 codec 二选一，不开始 TSF COM 编码。

先做无需改 UTF-8 wire 的 buffer/scratch 复用，再按明确消息用途验证 UTF-16 冷转换、缓存和实际消费者。阶段 0 契约稳定后进入阶段 1，可用独立 harness 和现有 UI 适配器验证核心；正式 UI 迁移仍须阶段 4 验收。所有待冻结事项集中于 [总体规划待定清单](ipc-protocol-v1.md#12-证据实施顺序和待定项)。

这样可以先回答三个会影响全部后续工作的事实问题：

- 多客户端下输入和结果是否能保持正确顺序；
- named pipe 在目标并发量下是否满足延迟预算；
- 服务重启、断线和宿主拒绝编辑时，哪些效果可以安全重试。
