# 固定 fork 协议参考

来源：https://github.com/ksqsf/weasel-rs

提交：`2440edc84758e32261a100c136bcb209a550006b`

`input.proto` 来自 `common/proto/input.proto`；去除上游注释并调整格式，保留全部消息、字段、编号与 optional/oneof 语义。版权及 BSD-3-Clause 条款见本目录 LICENSE；生成的 `src/generated/fork/weasel.input.v2.rs` 同样来源于该协议。

该文件用于真实 schema 的编码/消费实验，不表示将完整 fork 运行时接入本项目。版本固定，不在构建时联网获取，也不使用开发机参考目录作为 Cargo 依赖。
