# IPC codec lab

Windows-only 选型实验，独立于 host/UI Cargo 包，不链接 librime，也不读取用户输入法配置。比较 Protobuf/prost 与 Cap’n Proto/capnp unpacked；不引入 capnp-rpc。

生产方向和文档索引见 [首版协议总体规划](../../docs/ipc-protocol-v1.md)。本目录 schema、实验版本、能力编号和 Frame 均不作为已发布生产协议；首版已选 Protobuf/prost，Cap’n Proto 只保留对照。

## 运行

从仓库根目录使用 Windows PowerShell：

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools/ipc-codec-lab/run.ps1
```

脚本先执行 Windows 测试与 Release 构建，再运行三轮微基准及 pipe 对照。每轮覆盖两种编码、可用的文本模式、1/32 个连接、无扩展流/混合负载；输出和环境记录在本目录 `results/<timestamp>-<target>/`。这些运行产物不进入源码提交；筛选后的原始数据另附报告。

每种 pipe 配置同时测 owned 接收和 `--direct` 接收。后者直接读入对齐 buffer、校验并消费所有文本，只把路由标量送入实验队列；不会先重建双表示的文本模型。它模拟同步使用借用文本，尚未测跨 UI 消息队列长期保留 buffer 的成本。

```powershell
# 简短验证
./tools/ipc-codec-lab/run.ps1 -Repetitions 1 -Iterations 100 -MicroIterations 100
# x86
./tools/ipc-codec-lab/run.ps1 -Target i686-pc-windows-msvc
# x86 父进程连接 x64 服务（先构建两种架构）
./tools/ipc-codec-lab/run.ps1 -Target i686-pc-windows-msvc -ServerExe E:\path\ipc-codec-lab-x64.exe
```

产物只在 `target/ipc-codec-lab-windows/<target>/release/`，不会复制到根目录。

也可直接运行 EXE：

```powershell
ipc-codec-lab.exe micro --iterations 1000
ipc-codec-lab.exe pipe --codec capnp --text utf16-units --clients 32 --iterations 1000 --mixed
```

完成后可用 Python 标准库脚本汇总，输出每配置的多轮中位数及 p99 范围：

```sh
python tools/ipc-codec-lab/summarize.py tools/ipc-codec-lab/results/<run-directory>
```

`--archive <file.json>` 可将环境和所有原始结果打包为单个 JSON；脚本会拒绝配置不完整的运行。

## Protobuf Bytes 与复用对照

首版采用 Protobuf/prost，文本策略见 [编码决策](../../docs/ipc-encoding-decision.md)。Cap’n Proto 保留为实验对照。

```powershell
./tools/ipc-codec-lab/run-shared.ps1
ipc-codec-lab.exe shared-micro --iterations 1000
ipc-codec-lab.exe pipe --codec prost --text utf16-bytes --clients 32 --iterations 1000 --direct --shared --mixed
```

独立的 `pb_shared` 模块与普通 V2 使用相同 schema，只有 bytes 字段生成类型为 `Bytes`。向 decode 提供 Bytes 后，字段切片共享接收存储；UTF-16LE 仍显式填充到可复用的连续 `u16` scratch，不使用未对齐强转。测试验证 wire 相同、各样本消费一致、数据共享、持有旧切片时禁止覆盖以及错误帧后恢复。

`--shared` 需要 `--codec prost --direct`，在客户端接收线程启用 BytesMut buffer 回收和 scratch 复用；服务端请求解析与响应生成仍用普通适配器。同步消费后释放所有切片才能回收；本工具若意外滞留引用就失败。生产异步消费者须另外设计有界 buffer 池或 owned 存储。

`run-shared.ps1` 每轮运行 20 个 pipe 配置：prost UTF-8/UTF-16 bytes 各测普通直接接收与共享池化接收，另用 capnp UTF-16 直接接收作为对照，均覆盖 1/32 连接、混合/空闲负载。支持 `-Target`、`-ServerExe` 和 `-SkipBuild`。输出目录以 `shared-` 开头，可用同一个 summarize 脚本归档。

微基准中的共享输入项已准备 Bytes；`decode-copy-input-reused-scratch` 计入重新复制输入；`receive-pooled-consume` 通过 Cursor 把完整帧复制进池化 buffer，计入长度解析、接收填充和消费，但没有内核 I/O。buffer 容量复用不等于无分配，Bytes 的共享元数据和候选 Vec 仍可能分配。计数和耗时应以结果为准。

## 固定 fork schema 对照

```powershell
./tools/ipc-codec-lab/run-fork.ps1
ipc-codec-lab.exe fork-micro --iterations 10000
```

```sh
python tools/ipc-codec-lab/summarize-fork.py tools/ipc-codec-lab/results/<fork-run-directory> --archive docs/ipc-codec-results/<archive>.json
```

固定 `ksqsf/weasel-rs@2440edc8` 的真实输入 schema，来源和许可证见 [fork-reference](schema/fork-reference/README.md)。实验追加字段只用于对齐测量，不是生产 schema，也不是与 fork 的 UTF-16 互通能力。

`fork-fresh` 测普通 String 解码与新建 UTF-16 Vec；`fork-reused-scratch` 保留 schema、只复用文本 scratch；`policy-utf8` 使用相同 UTF-8 wire；`policy-utf16` 仅替换 commit/preedit，候选仍 UTF-8。每消费者计入一次 body 内存复制，Bytes 路径没有接收池；1/2 消费者分别测量，后者只是敏感度分析，不代表每次输入都有两个实际消费者。

`receive-consume` 排除发送编码；`encode-consume-cached` 编码已有 wire 对象；`encode-consume-cold` 还计入服务端本轮 UTF-16 转换。复用发送输出与消费 scratch，排除领域适配器、librime、内核 I/O 和 TSF/DirectWrite。UTF-16 验证代理项并填充连续 u16，不做 bytes 强转。raw_input 保留 UTF-8，不作显示消费。候选会全部转换，不能用此项代表 fork 实际按需消费或缓存的成本。

`extra-envelope` 单独测一层含五个非零 ID 的包装大小和编码成本，不代表首版每次按键必须携带这些字段。不测调度公平性和云流隔离效果。完整对照与收益边界见 [调研报告](../../docs/ipc-fork-comparison.md)。

## 测量边界

- `prepare-utf16`：单独转换文本；不包含领域对象构建和范围映射。
- `encode-cached`：已有 owned UTF-8/UTF-16 输入，构建 wire 对象并编码；每次重新分配。
- `encode-prebuilt`：已有 wire 消息，只序列化；`encode-prebuilt-reused-output` 还复用输出 buffer。两项都排除了业务输入到 wire builder 的工作，不能当作完整发送成本。
- `decode-consume`：解析、验证实际使用的文本及光标、读取所有文本。UTF-8 转换为连续 UTF-16；prost bytes/uint32 列表转为 `Vec<u16>`；capnp UInt16 在可用时直接借用连续切片。文本读取用相同的校验/checksum 代表消费，尚未调用 DirectWrite/TSF。
- `decode-consume-aligned`：capnp 从预先准备的对齐接收缓冲区直接读取；排除缓冲区准备/拷贝成本。不能与包含接收缓冲区准备的完整链路直接比较。
- `decode-owned`：转换为本实验同时含 UTF-8 和 UTF-16 的 owned 模型，包含 UTF-16 → UTF-8 回转成本；不是直接读取方案的性能上限。
- `end-to-end-cached`：一次编码与一个消费者解析/读取。
- `end-to-end-prepare`：克隆输入快照；UTF-16 模式重新转换；编码一次，两个消费者分别解析/读取。它包含克隆已有双表示快照的成本，适合相同实验输入间对照，不是 librime 真实输出适配成本。
- allocation 单独采样，避免计数原子操作扭曲计时；统计分配/扩容次数和累计请求字节，不是峰值内存、滞留内存或 CPU 指令计数。

Pipe 采用相同的双进程、每连接独立全双工 byte pipe、overlapped I/O、独立 reader/writer、64 项高优先级队列及单槽可合并扩展快照。每个 I/O 方向独立事件；通过完成事件等待，排除同步句柄读写互相阻塞。长度前缀与 body 分两次写入，对两种编码一致；capnp body 包含 native segment header。

往返从请求构建/编码前开始，到客户端收到、校验并消费响应文本后结束；前 50 次预热不计入分位数。启动/握手/关闭不计入按键分位数，但计入 `elapsed_ms`。服务端请求接收统一使用 owned 模型；客户端按配置使用 owned 或直接读取。单个父进程内的多连接线程模拟多个客户端，服务端为另一个进程；各连接使用不同 session ID。

混合负载每连接约每 2ms 产生一个大型扩展快照；使用最新值合并，**只适用于可替换快照**，不能直接用于不能丢 chunk 的 AI token 增量流。输入与扩展共用一个连接，已在写入中的大帧仍可能阻塞输入。取消时注入必达的旧 revision 事件，验证接收端确实丢弃它。总运行设 90 秒 watchdog，连接失败和阻塞会使实验失败。

Pipe 的 DACL 仅允许对象 owner，拒绝远程连接，名称含进程 ID 和时间。这里没有生产协议所需的 peer PID/角色验证、AppContainer 适配、持久化重连与 session 租约。

## Schema 与正确性

`schema/v1.*`、`schema/v2.*` 使用独立生成类型，覆盖新旧双向读取、缺省字段、文本升级降级、未知字段重编码、未知操作拒绝、损坏帧、UTF-16 代理项和光标边界。实验采用整数操作码与 text encoding，不使用生成的 enum/union；测试未知操作不等于完成所有编码器 enum/union 演进验证。

`DeliveryGate` 仅是最小交付检查模型：焦点/context、connection epoch、revision、取消水位、顺序和重复结果；没有与真实 TSF 编辑、引擎执行、结果缓存和重连租约联动。

纯模型中的 retired 与 applied 分开，取消不会冒充已应用文本。pipe 中的 applied 更新只是合成空操作；正式实现必须以宿主编辑成功作为更新条件，不能以收到/解码帧代替。

Windows 架构通过 `-Target` 选择。编译 ARM64 不能算 ARM64 运行验收；跨位数需实际运行两种 EXE。

## 重新生成 schema

生成代码随源码保存，Windows 的普通构建不依赖系统 `capnp`/`protoc`。依赖版本由独立 `Cargo.lock` 固定。生成步骤使用 `capnpc`，`protoc` 来自固定的 `protoc-bin-vendored`。

```sh
# 可在有 capnp 编译器的 Linux 开发环境中生成；并非 Windows 性能验收。
IPC_LAB_GENERATE=1 CARGO_TARGET_DIR=../../target/ipc-codec-lab-codegen cargo check
```

也可以在安装了 `capnp` 的 Windows 环境设置 `$env:IPC_LAB_GENERATE="1"` 后用 `cargo.exe check`。schema 修改必须重生成并审查生成代码差异。普通构建保留旧生成结果，单独编辑 schema 不会自动更新 Rust 类型。
