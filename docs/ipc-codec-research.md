# IPC 编码选型调研

调研日期：2026-12-25。本文保留上游规范、Rust 实现文档及公开基准的机制比较；独立 Windows 实验的实施、数据与限制见 [第一轮实验报告](ipc-codec-results.md)。实验尚未接入真实 librime/TSF，不代表当前产品性能排名。

后续决定：首版确认采用 Protobuf/prost，UTF-8 为兼容基线、UTF-16LE 按用途协商；以 [编码决策](ipc-encoding-decision.md) 为准。下文保留选型过程，Cap’n Proto 仅继续作为实验对照。

本文为历史调研资料，统一规划和当前待定项见 [首版协议总体规划](ipc-protocol-v1.md)。下文“第一阶段”“候选”等表述描述当时实验范围，不表示首版编码尚未确定。

## 结论与候选范围

Cap’n Proto 有可能比 fork 使用的 Protobuf/prost 更适合部分消息，特别是较大的候选快照、只读访问和缓冲区转发。首轮实验观察到 UTF-16 直接读取的收益，但真实按键 pipe 往返没有稳定改善证据，也尚未对 fork 产品做整体性能比较。

第一阶段选型范围已收敛为两种编码：

1. `prost`：作为与 weasel-rs fork 对照的基线；
2. `capnp`：只使用消息编码，优先测试 unpacked 模式。

FlatBuffers、rkyv、postcard 和 CBOR 仅保留下文调研结论，不进入本阶段实现与基准范围。首版已确认 Protobuf/prost；调研时 UI v6 仍使用 JSON，后续迁移进度见 [UI v1 子契约](ipc-ui-v1.md)。

## 方案对照

| 方案 | 读取方式与潜在收益 | 版本演进 | 本项目主要代价 |
|---|---|---|---|
| Protobuf / `prost` | 解码为 Rust 对象；标量消息紧凑，文本和列表通常产生分配 | 字段编号、未知字段跳过、可选字段；需自行处理未知消息和能力 | 文本/列表对象重建、嵌套消息处理 |
| Cap’n Proto / `capnp` | Reader 直接访问消息缓冲区，避免完整对象重建；访问时检查指针 | 明确的字段 ordinal、默认值与演进规则 | builder/reader API、缓冲区生命周期、word 对齐、schema 编译器 |
| FlatBuffers / `flatbuffers` | 校验后直接访问 buffer 中的 table/vector/string | table 可追加字段；struct 布局固定，不适合追加字段 | verifier 成本、builder 构建成本、table 间接访问、schema 编译器 |
| `rkyv` | 校验 archive 后直接借用 archived 类型 | 需要固定 archive 类型和格式，结构变化需显式版本适配 | 对齐、格式 feature、archive 版本和旧 TIP 适配 |
| `postcard` | 紧凑的 Serde 二进制；支持适合借用的目标类型 | 官方将 schema 前后兼容交给使用者处理 | 按字段顺序编码，不能直接获得编号字段协议的扩展能力 |
| CBOR / `minicbor` 等 | 可用数字键的 map 和借用解码 | 可通过显式键与未知值跳过构造演进规则 | 需自行规定 schema、类型映射、缺省值和兼容性规则 |

Rust crate 的选择与 wire format 是两个维度。替换 prost 实现不必改变 Protobuf wire；采用 Cap’n Proto 则要重新定义并实现 wire schema。

## Cap’n Proto 的具体价值与限制

### 可以省掉的工作

接收完整消息后，使用 Reader 读取标量和借用文本/列表，不必先构造一棵 `String + Vec + struct` 对象树。候选列表可直接遍历；若需要转发原消息，可在生命周期允许时保留其原始缓冲区。

这个优势要求调用链保留借用视图。若立即把 Reader 转成现有的 owned `UiModel`，再 clone 到 mailbox，大部分减少分配的收益会被抵消。需要分别测量“直接消费”和“转为领域对象”两条路径。

### 不会自动消失的工作

- named pipe 的系统调用、内核传输与接收缓冲区填充；
- 发送侧从 librime 数据向 message builder 写入内容；
- 线程唤醒、队列、锁与服务端引擎调度；
- TSF 和绘制所需的 UTF-8 → UTF-16 转换；
- 范围、长度、枚举、序号和 context 身份等业务校验。

因此“零拷贝”应限定为避免接收侧对象重建，不能理解为整个输入路径没有拷贝。

### packed 与 unpacked

Unpacked 布局以 64-bit word 对齐，可直接访问；固定宽度整数、指针和 padding 可能使小消息比 Protobuf 大。

Packed 模式压缩零字节，通常缩小消息，但需要解包，增加 CPU 工作和缓冲区需求。应作为独立实验项，不因压缩后的字节数小就默认启用。

Cap’n Proto 自带 segment framing。若外面继续使用统一的 `u32` 长度前缀，需明确内层采用的格式及限制，计入两层 framing 成本；不能把 native stream framing 与自定义 framing 混为一谈。缓冲区起点也必须满足所选 Rust API 的对齐要求，不能假设长度前缀后的任意 `Vec<u8>` 切片天然满足要求。

### 编码与 RPC 分开选择

`capnp` 负责消息，`capnp-futures` 提供异步消息读写，`capnp-rpc` 是 object-capability RPC 系统。采用编码不意味着必须采用整套 RPC。

本项目的热路径是向已知引擎 session 发送输入并返回结果，不能假设 promise pipelining 会自动减少这一往返。输入 seq、取消水位、应用进度、流控和宿主编辑状态仍需领域状态机负责。第一轮只评估 codec，避免把 RPC 更换与编码效果混在一次实验中。

## Rust 实现与工程边界

- Cap’n Proto 的 Rust runtime 是 Rust 实现；常规 schema 生成需要 `capnp` 工具及 `capnpc`。生成工具在构建机运行，不需要随 TIP 安装原生编译器。
- FlatBuffers 采用 `flatc` 生成 Rust 代码；需固定工具与 runtime 的兼容版本。
- prost 常规使用 `prost-build + protoc`。其当前上游 README 标记为 passively maintained，说明仍接受修复而不积极开发新功能；这不等于 wire format 失效，也不构成本项目立即更换的理由。
- x86/x64/ARM64 必须使用一致 wire 定义；不能把 Rust 原生内存布局或 `usize` 当作跨进程契约。
- rkyv 可固定字节序、对齐及 relative pointer width，不能简单说它无法跨架构；真正问题是旧/新 schema 兼容需要额外设计。
- 本机 IPC 数据仍要校验。Cap’n Proto 应限制 traversal/nesting，FlatBuffers 使用 verifier，rkyv 使用 checked access。它们验证的是结构，业务校验仍需额外执行。
- 异步 mailbox 持有 Reader/借用视图时，必须让其底层 buffer 存活；需计入缓冲区滞留内存，不能只统计 allocation 次数。

## 如何公平测量

本节第一阶段只实现 prost 与 capnp 两种适配器，使用相同的领域样本、业务校验和传输调度。暂不引入 capnp-rpc。

公开的 rust_serialization_benchmark 区分 serialize、deserialize、borrow、access、read，部分结果还区分校验与对象转换。其数据包括日志、网格和游戏状态，不能直接代表输入法的单条小消息；不能拿“取得根对象”的耗时与“完整解码并遍历全部字段”比较。

本项目第一轮固定相同的领域消息与含义：

| 消息 | 测试内容 |
|---|---|
| InputKey | seq、progress、键码、修饰键；模拟长时间运行的大 seq 值 |
| InputUpdate | handled、commit、preedit、UTF-16 cursor；无文本与中文文本分别测量 |
| CandidateSnapshot | 5/10/50 项，含中文、emoji、label、comment |
| SuggestionChunk | 多种文本大小；增量与完整替换分开测试 |
| Lifecycle | attach、cancel、focus、空响应 |

依次执行：

1. **Codec 微基准**：完整构建 + 编码 + 校验 + 访问实际消费字段。另测转为 owned 领域类型的成本。区分首次分配与 buffer/builder 复用。
2. **真实 pipe 往返**：相同 framing 边界、并发方式、队列与测试数据，使用空引擎隔离 codec/transport 成本。
3. **实际输入链路（后续阶段）**：待 librime/TSF 接入后复测，区分按键判定延迟与宿主写入延迟；不作为第一阶段必须先实现 TSF 的依赖。
4. **混合负载**：UI/AI 更新与输入同时发生，测输入 p95/p99、CPU、allocation、峰值与滞留内存、帧字节数。
5. **跨版本/架构**：旧读新、新读旧、未知 union/enum、缺字段、损坏帧，以及 x86/x64/ARM64 互通。

所有性能结果记录 crate 版本、features、生成器版本、Rust 工具链、CPU、Windows 版本和样本数量。比较 fork 时固定同一提交；先测相同 transport harness 中的编码差异，再测产品整体，避免把不同调度模型的收益误归给 codec。

选择门槛是可重复的端到端改善、可接受的资源占用，以及可测试的旧 TIP 兼容。若只有大快照受益，先评估优化快照路径；不要立刻为每种消息引入一种编码或运行时协商任意 codec。

## 第一阶段的文本与兼容性实验

每种编码分别测试两种文本路径，不预先决定 wire 字符串表示：

- UTF-8：消费者在需要时分别转换为 UTF-16；
- UTF-16：服务端从引擎输出统一转换，并随快照复用；接收侧分别测直接访问与构建 owned buffer。

Protobuf 的 `string` 和 Cap’n Proto 的 `Text` 都使用 UTF-8。UTF-16 实验使用显式 code-unit 字段：Protobuf 比较 packed `repeated uint32`（校验每项不超过 `u16`）与小端 `bytes`；Cap’n Proto 使用 `List(UInt16)`。不能把 Protobuf varint 数组当成连续的原始 `u16` 数组，也不能把任意字节缓冲区直接视作已对齐的 `&[u16]`。两种编码在相同文本路径之间比较，同时单独记录文本表示的影响。

样本包含中文、emoji、空文本、光标/高亮边界及非法代理项；一次转换同时建立 UTF-8 字节偏移到 UTF-16 code-unit 偏移的映射。统一转换的成本必须计入发送侧，不能仅测消费者省下的时间。

性能与兼容性是并列的选型条件。每种编码保留独立的 V1/V2 schema 与生成类型，验证：

| 变更/场景 | 必须确认的行为 |
|---|---|
| 新增字段、缺字段 | 旧读新/新读旧的已有字段一致，默认值含义明确 |
| 停用字段 | 保留旧编号/ordinal，不复用；旧客户端仍能处理 |
| 新增消息、union/enum 分支 | 未协商的必需操作明确拒绝，可选事件按约定跳过，不误执行默认操作 |
| UTF-8 增加 UTF-16 表示 | 通过新增字段及能力协商过渡，旧客户端仍使用 UTF-8 |
| 改变字段语义 | 使用新字段或新操作，禁止原地改变旧契约 |
| 转发与重编码 | 明确未知字段是否保留；prost 普通生成类型不假定保留未知字段 |
| 旧客户端连接新服务与反向组合 | 握手选择共同版本/能力，无交集时明确拒绝；重连重新协商 |

文档中的“客户端”在本阶段由独立实验进程模拟，不要求先编写 TIP DLL。测试还需覆盖两个进程同时发送、服务端延迟主动更新、取消后迟到结果失效，以及慢扩展流对输入尾延迟的影响。

阶段产物为可重复运行的工具、原始数据和选型报告，明确选定编码、文本表示、buffer 所有权、framing 与支持的历史版本范围。若两种编码的端到端性能差异不显著，以兼容性和维护成本决定。

## 资料

- [Cap’n Proto encoding、framing、packing 与校验](https://capnproto.org/encoding.html)
- [Cap’n Proto schema 演进规则](https://capnproto.org/language.html#evolving-your-protocol)
- [capnproto-rust 组件与 Reader/Builder 模型](https://github.com/capnproto/capnproto-rust)
- [FlatBuffers Rust：校验、直接访问与 builder 复用](https://flatbuffers.dev/languages/rust/)
- [FlatBuffers schema 演进](https://flatbuffers.dev/evolution/)
- [rkyv 格式控制](https://rkyv.org/format.html) 与 [校验](https://rkyv.org/validation.html)
- [Postcard wire specification：schema 兼容边界](https://postcard.jamesmunns.com/wire-format.html)
- [prost 上游说明](https://github.com/tokio-rs/prost)
- [Rust serialization benchmark：方法和原始结果](https://github.com/djkoloski/rust_serialization_benchmark)
