# UI 协议生成器

使用独立锁文件和固定的 prost-build / vendored protoc，从生产
[`proto/ui.proto`](../../proto/ui.proto) 生成
[`crates/transport/src/generated/rime.toy.ui.v1.rs`](../../crates/transport/src/generated/rime.toy.ui.v1.rs)。
产品构建直接编译保存的 Rust 文件，不运行生成器，也不依赖系统 protoc。

在仓库根目录运行：

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/generate-ui-protocol.ps1
cargo.exe fmt --all
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/test-ui-protocol.ps1
```

修改 schema 后同步保存生成文件；保留已分配的字段编号，删除字段时保留原编号和名称。
UI 版本、能力和验证边界见 [UI v1 契约](../../docs/ipc-ui-v1.md)。
实验 lab 的 schema 不作为本生成器的输入。
