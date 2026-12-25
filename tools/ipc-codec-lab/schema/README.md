# 实验 schema 的演进约定

- V1 与 V2 是独立测试夹具；后续迭代应新增版本夹具，保留旧版本用于互通回归。文件名的版本号不表示已经发布了本项目生产协议。
- Protobuf tag、Cap’n Proto ordinal 均不复用。停用 Protobuf 字段应将编号及名称列入 `reserved`；Cap’n Proto 保留原字段和 ordinal，停止业务使用。
- 改类型、文本表示或业务含义时增加新字段。空/零值必须有安全的默认含义；不能把“缺字段”当成执行破坏性或提交操作的授权。
- `kind`、`text_encoding` 使用显式整数。未知操作和未知文本表示在本实验中拒绝；新增可选事件也需要先协商能力。这里不使用 schema enum/union，不能把此处测试当作所有 enum/union 规则已验证。
- UTF-8 → UTF-16 使用追加字段和能力位过渡。未协商 UTF-16 的客户端继续接收 UTF-8；不允许只清空旧文本字段后向旧端发送新字段。
- 所有 cursor 都按 UTF-16 code unit 计数，禁止位于代理项内部。UTF-8 byte offset 只在服务端文本适配边界转换，不改变旧字段计数单位。
- Protobuf `bytes` 中的 UTF-16 明确为 little-endian，不含结尾 NUL；`repeated uint32` 只是实验对照，每项必须在 `0..=65535`。Cap’n Proto 使用 `List(UInt16)`。Windows API 若要求结尾 NUL，需另计适配成本。
- Cap’n Proto 原始 struct copy 可保留未知槽位；逐字段转为领域对象后重新构建不保证保留。prost 的普通生成类型重编码会丢弃未知字段。需要透明转发时应明确选择保存完整原帧还是维护扩展字段，不能以“能够读取”代替保留性验证。
- 当前 Hello 借用 `key/modifiers` 表达实验的最小/最大版本，`session` 为连接索引，取消通过 revision 失效旧建议。它们是测试 harness 的简化约定，不是正式握手、context、epoch、租约及权限协议。

修改 schema 后重生成 Rust 代码，执行 x64/x86 测试和版本矩阵；正式采用前补充停用字段、真实历史版本保留期限、服务升级重连等部署场景。
