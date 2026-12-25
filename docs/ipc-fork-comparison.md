# 首版 IPC 策略与 weasel-rs fork 的收益对照

日期：2026-12-25。对照固定 `ksqsf/weasel-rs@2440edc84758e32261a100c136bcb209a550006b`，不是对 upstream 或 fork 后续提交的概括。测量时基线为 [已确认编码策略](ipc-encoding-decision.md)，尚未接入生产；后续 host↔UI 迁移见 [UI v1 子契约](ipc-ui-v1.md)，TSF/输入领域仍待实施。

调研后的统一范围、输入/扩展通道边界与实施顺序见 [首版协议总体规划](ipc-protocol-v1.md)。本文保留证据和收益分析，不单独冻结生产消息或默认 UTF-16 类型。

## 结论与比较方法

两者均选 named pipe + `u32 LE` 长度 + Protobuf/prost。采用相同编码本身没有相对性能收益；值得比较的是文本准备、存储与回收、输入交付、调度和扩展流的额外成本。

本次包含固定提交源码核对及真实输入 schema 的 Windows 合成微基准。没有启动完整 fork/TIP，没有测 librime、TSF edit session 或真实应用延迟。既有 [双进程实验](ipc-prost-shared-results.md) 的线程模型与 fork 不同，不能拿它的往返数值给 fork 排名。

| 策略 | fork 实际实现 | 我们的状态及相对价值 |
|---|---|---|
| 编码和 framing | Protobuf/prost，非空 body，分配前检查 1MiB 上限 | 相同基础选型；总上限 2MiB 不是性能收益 |
| 输入连接 | 输入 v2 专用连接，Attach 一次往返协商版本与恢复 | 应参考；不能为通用化再加一轮逐按键握手/ACK |
| 输出通道 | Renderer 走独立协议/连接 | 已有隔离，不能算我们的新增优势 |
| 接收内存 | framing 每帧新建 Vec，slice 解码生成 String/Vec | Bytes + 有界 buffer 池可减少复制和分配；主要是实现优化，fork 也能采用 |
| Windows 文本 | wire UTF-8，TIP 写文本时生成 Vec<u16> | 协商 UTF-16LE 可省接收端转码；需抵扣服务端转换、验证与连续 u16 填充 |
| preedit 消费者 | 通常内嵌宿主与外部 Renderer 二选一，保留切换所需数据 | 不得默认每次能节省两次显示转换；双消费者只作敏感度分析 |
| 候选 | TIP 的 CandidatePage 为 UTF-8，TSF GetString 按需创建 BSTR | 保持 UTF-8；按 revision 缓存需适配真实调用，不能假设 fork 每次消费全部候选 |
| 调度 | 有界输入窗口、按连接轮转、Sync 合并、独立 I/O 与引擎线程 | 是应保留的基线；轮转不能抢占已执行中的慢引擎工作 |
| 取消和恢复 | seq/cancel/applied、Update 缓存、租约、补发、Busy、Probe | fork 已有实现及验证；我们仍需补全，不是新增收益 |
| 异步建议 | 已有双向异步 RPC/Event 基础 | 新增 stream/revision/取消/流控契约有领域价值，尚无相对延迟实测 |
| 兼容 | 追加字段、不复用编号、旧 TIP 长驻、新字段默认值和能力字段 | 相同原则；文本能力协商增加成本和测试矩阵 |

## 源码依据

以下链接均固定提交：

- [input.proto](https://github.com/ksqsf/weasel-rs/blob/2440edc84758e32261a100c136bcb209a550006b/common/proto/input.proto)：Attach、Progress、Update、CandidateAction、Busy、Probe。
- [data_frame.rs](https://github.com/ksqsf/weasel-rs/blob/2440edc84758e32261a100c136bcb209a550006b/common/src/data_frame.rs)：接收新建 Vec；发送把长度和 body 编入同一个 Vec 后 `write_all`。一次 write_all 不保证只有一次内核调用。
- [listener.rs](https://github.com/ksqsf/weasel-rs/blob/2440edc84758e32261a100c136bcb209a550006b/server/src/input/listener.rs)、[hub.rs](https://github.com/ksqsf/weasel-rs/blob/2440edc84758e32261a100c136bcb209a550006b/server/src/input/hub.rs)：异步 reader/writer、写超时、有界队列和连接准入。
- [schedule.rs](https://github.com/ksqsf/weasel-rs/blob/2440edc84758e32261a100c136bcb209a550006b/ipc-core/src/server/schedule.rs)：按连接轮转、窗口容量、Probe 边界与 Sync 合并。
- [ime.rs](https://github.com/ksqsf/weasel-rs/blob/2440edc84758e32261a100c136bcb209a550006b/server/src/input/ime.rs)：preedit 显示位置、候选与文本大小限制。
- [range.rs](https://github.com/ksqsf/weasel-rs/blob/2440edc84758e32261a100c136bcb209a550006b/tip/src/service/range.rs)、[candidate_list.rs](https://github.com/ksqsf/weasel-rs/blob/2440edc84758e32261a100c136bcb209a550006b/tip/src/service/candidate_list.rs)：写宿主前转 UTF-16，候选按需生成 BSTR。SetText 还将 U+FFFC 等长替换为 U+FFFD，本实验不覆盖这项 TSF 适配。
- [TSF verification](https://github.com/ksqsf/weasel-rs/blob/2440edc84758e32261a100c136bcb209a550006b/verification/tsf/README.md)：有形式化规约及实现轨迹比对工作流；本次未重跑其全部验证。

## 同 schema 实验边界

工具见 [fork-micro](../tools/ipc-codec-lab/README.md)。保留 fork 所有消息和字段的参考 schema，已逐 token 核对与原始文件一致（仅去注释及格式），保留 BSD-3-Clause 来源和许可。追加实验字段只替换 commit/preedit 表示；候选、raw_input 和原有编号不变。该追加方案有实验用全局 encoding 字段，不是生产 TextValue 设计。

五种样本：无文本状态、8 ASCII code units preedit、中文混合非 BMP preedit、同样 preedit 加 10 候选、6144 code units 中文/非 BMP commit。每条 Update 含相同 seq/cancel/状态；不是把独立实验 Frame 与 fork 不同业务量的 Update 直接比较。

| 实验路径 | 内容 |
|---|---|
| fork-fresh | 真实 fork schema 的 String 解码，消费文本时新建 UTF-16 Vec |
| fork-reused-scratch | schema 完全不变，单独复用文本 scratch，观察无需改协议的收益 |
| policy-utf8 | 相同 UTF-8 wire，用 Bytes 拥有接收存储，String 字段仍分配 |
| policy-utf16 | commit/preedit 用 UTF-16LE Bytes，候选仍 UTF-8，验证代理项并填充 scratch |

每消费者计入一次 body 内存复制；没有接收 buffer 池或内核 I/O。发送输出和每消费者 scratch 预热后复用，编码一次、消费 1/2 次；两个消费者代表相同 Update 的两次合成消费，不是实际 Renderer schema 或投递拓扑。候选全部转换，不代表 fork 的按需 GetString。raw_input 不转为显示文本。

测量分成仅接收消费、缓存文本编码后消费、每次重建 UTF-16 后编码消费。后者计入 UTF-16LE 准备，均排除 librime 到领域/wire 对象的适配、范围映射、UI 排版与 TSF API。本次没有测客户端按 text revision 缓存、未改变文本跳过解码/转码，不能把 scratch 复用称为文本缓存。分配计数单独采样，不是峰值内存。

## Windows x64 实测结果

Windows 10 `19045`、i7-9700（8 核/8 线程）、Rust `1.100.1` MSVC Release。三轮，每配置每轮 10,000 次，125 配置/轮，375 行原始结果；耗时为每轮均值的三轮中位数，不是请求 p50。完整环境、二进制/lock 哈希、三轮原值和 min/max 已[归档](ipc-codec-results/2026-12-25-fork-schema-policy-x64.json)。

下表为**一次编码 + 一个消费者接收复制/解码/文本消费**，单位 µs。UTF-16 的 cold 列计入本次服务端转换；cached 列排除此转换。所有列都排除内核 IPC 和实际 TSF API。

| 样本 | fork String + 新 Vec | 同 wire + scratch 复用 | Bytes 输入 + UTF-8 | UTF-16 cold | UTF-16 cached |
|---|---:|---:|---:|---:|---:|
| 无文本状态 | 0.156 | 0.166 | 0.190 | 0.182 | 0.172 |
| ASCII preedit | 0.554 | 0.384 | 0.417 | 0.551 | 0.413 |
| 中文/非 BMP preedit | 0.470 | 0.417 | 0.451 | 0.546 | 0.425 |
| preedit + 10 候选 | 3.146 | 1.824 | 1.881 | 2.114 | 2.005 |
| 6144 code units 中文提交 | 21.039 | 20.504 | 20.953 | 15.016 | 4.710 |

前四列取 `encode-consume-cold`，最后一列取 `encode-consume-cached`；UTF-8 两种 operation 执行相同工作，差异可见原始采样抖动，不作细微排名。例如 10 候选 UTF-16 cached 三轮为 1.795–2.021µs。小状态双消费者的某组还出现明显调度噪声，不能用该组比例推导微小收益。

分配次数同样按一个消费者计算，已包含接收 body 的一次内存分配，发送输出及 scratch 已预热：

| 样本 | fork 新 Vec | fork scratch 复用 | policy UTF-8 | UTF-16 cold / cached |
|---|---:|---:|---:|---:|
| ASCII preedit | 5 | 3 | 3 | 5 / 3 |
| 中文 preedit | 4 | 3 | 3 | 5 / 3 |
| 10 候选 | 37 | 16 | 16 | 18 / 16 |
| 大提交 | 4 | 2 | 2 | 4 / 2 |

由此可以支持以下判断：

1. **短文本/候选优先做实现复用。** 全部消费 10 候选时，不改 wire 就约省 42% 此项耗时、37→16 次分配。fork 实际候选按需消费，生产收益会受调用比例和缓存影响。候选仍为 String，Bytes 不会自动使这些字段共享存储；此前实验 Frame 的“99→3 次分配”不能移植为此真实 schema 的结果。
2. **短 preedit 没有理由默认全改 UTF-16。** 对照已复用 scratch 的 UTF-8，ASCII cold 为 0.551 对 0.384µs，中文 cold 为 0.546 对 0.417µs；即使缓存，分别为 0.413、0.425µs，未见稳定优势。额外表示字段与共享存储管理会抵消小文本的转码收益。
3. **大段中文提交有明确局部收益。** UTF-16 cold 为 15.016µs，对照复用 UTF-8 的 20.504µs，约减少 27%；三轮分别为 14.800–15.453 与 19.771–21.492µs。cached 为 4.710µs，约减少 77%，但提交通常只有一个实际消费者、内容每次不同，不能把 cached 当日常 commit 默认收益。UTF-16 准备采用单次容量预留，避免把迭代器扩容成本误判成编码策略成本。
4. **双消费者并非自动让所有 UTF-16 消息占优。** 大提交 cold 为 19.565 对复用 UTF-8 的 40.373µs；短中文 preedit cold 反而为 0.939 对 0.736µs。对大提交的双消费只是敏感度分析；fork 正常 commit 不需要向两个显示端提交。

wire body 大小如下，长度前缀统一另加 4 字节：

| 样本 | fork UTF-8 | 实验 UTF-16 | 增量 |
|---|---:|---:|---:|
| 无文本状态 | 9 B | 11 B | +2 B |
| ASCII preedit | 36 B | 46 B | +10 B |
| 中文 preedit | 50 B | 46 B | −4 B |
| 10 候选 | 246 B | 242 B | −4 B |
| 大提交 | 16,399 B | 12,303 B | −4,096 B |

无文本状态的 +2 B 来自实验全局 encoding 标记，生产应避免没有文本仍携带表示标记。五个值为 300 的额外 ID 包装把 9 B 状态变成 26 B，增加 17 B；大提交为 16,418 B，增加 19 B。绝对开销虽小，对小消息比例很大，且没有证明热路径需要该包装。

大提交 cold 的累计请求分配字节：fork 新 Vec 65,555 B，复用 UTF-8 32,783 B，UTF-16 cold 45,119 B、cached 12,327 B。cold 预留 `2 × UTF-8 byte length` 的安全上界；转换后的 Vec→Bytes 还可能收缩容量，所以不能把一次预留等同于整个转换仅一次分配。这解释了“更快但冷路径分配字节仍更多”，不是峰值内存结论。生产仍需测缓存容量与异步滞留。

验证：Windows x64/x86 各 11 项测试通过，含独立旧类型回退 wire 一致、UTF-16 文本内容/光标保持、候选不变及错误代理项拒绝；ARM64 仅编译检查通过。此轮性能只测 x64；未重跑完整 fork、跨位数 pipe 或桌面验收，既有相关结果仍见各自报告。

## 兼容、资源和调度成本

新 tag 能被旧 protobuf 跳过，不表示旧 TIP 能读新的文本表示。未协商 UTF-16 时必须发原 UTF-8；实验测试确认该回退路径 wire 完全一致。只发新 UTF-16 字段给旧 TIP 会使旧字段为空，是错误交付。生产能力协商和每个 TextValue 的表示校验仍待实现。

UTF-16 wire 对纯 ASCII 通常约为 UTF-8 两倍，对常用汉字约为三分之二，对非 BMP 字符均为四字节；还需计入 tag、长度和表示元数据。源 UTF-8、服务端 UTF-16 缓存、接收帧和 scratch 可能同时存活，省分配次数不必然省峰值内存。Bytes 的小切片会持有整帧；异步队列必须有界，必要时复制小字段以释放大帧。

每连接轮转只限制排队顺序，不能使一个执行很久的 librime 调用自动让出引擎。独立扩展连接只解除同一 pipe 上大帧的队头阻塞，不隔离共享引擎、锁、CPU 和内存带宽。输入优先级也不能抢占已写入的大帧。上述收益需要公平性、慢消费者和混合负载的生产模型实验。

为每条输入额外包装 request/session/context/generation/connection ID 会增加小消息比例成本。连接已绑定的身份不必重复上 wire；异步流可携带自己的 context/revision，输入采用 seq 和搭载水位。实验中的五 ID envelope 只是额外成本示例，不是已确认 schema。

## 首版实施建议

1. 保持已确认的 Protobuf/prost，不增加 codec 握手分支。以 fork 的输入专用消息、搭载水位、取消恢复、轮转调度作为设计参考。
2. 先实施不改变 UTF-8 wire 的接收/输出 buffer 与 scratch 复用，再测真实按需消费及 revision 缓存；这些收益不要求先迁移 UTF-16。
3. UTF-16 能力保留为明确用途的可选策略。生产默认启用哪些文本类型应由单消费者、冷转换、范围映射和持有内存的测量决定，不能以“两边共用”直接推广。
4. 候选保留 UTF-8，按实际显示和 GetString 需求缓存。云/AI 原始增量保留 UTF-8，接受建议才进入普通输入序列。
5. 不照搬实验的逐连接线程数或同 pipe 扩展流。先建立与 fork 可对齐的异步 I/O/引擎模型，记录 p50/p95/p99、队列长度、CPU 与峰值/滞留内存，再判断生产收益。

本次完成策略调研及 schema/文本合成验证；阶段 0、生产接入与桌面验收状态不因此完成。
