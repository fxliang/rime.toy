# Third-party notices

本文件与 `licenses/` 随二进制 ZIP 和项目源码一起提供。各组件保留自己的版权和许可，
项目根目录的 GPLv3 不替代这些许可。以下链接对应随包的完整许可正文；
原始获取地址和固定提交见 [upstream.json](licenses/upstream.json)。

## Rust crates and runtime

[Cargo 依赖清单](licenses/rust.md) 按 `Cargo.lock` 记录名称、精确版本和上游许可表达式；
[完整声明](licenses/rust.txt) 收录 crate 自带的 LICENSE、COPYING、NOTICE 及嵌套数据许可，
保留版权信息。清单保守包含构建、测试和其他平台依赖，不表示全部进入了二进制。
`MIT OR Apache-2.0` 等表达式保留上游授权选择，不改写成项目许可证。
Wasmi 2.0.6 及其 workspace crates、wasmparser 0.228.0 的分发选用 MIT；
上游 crate 未包含根目录许可，正文另从对应提交收录于
[Wasmi MIT](licenses/wasmi/MIT.txt) 和 [wasmparser MIT](licenses/wasmparser/MIT.txt)。

打包时另从实际 Rust 工具链复制标准库的 `COPYRIGHT-library.html`，保存为
`licenses/rust-runtime/COPYRIGHT-library.html`，并记录 `rustc -vV`。
这份声明覆盖 Rust 标准库及其内含的第三方组件；构建工具本身不随应用分发。
Windows API DLL 由操作系统提供。MSVC 静态运行库的使用和分发遵循 Microsoft
[Visual Studio 许可与分发条款](https://visualstudio.microsoft.com/license-terms/)；
这些文件不重新授予 Microsoft 软件许可。

Lua UI 使用 mlua 及内嵌 Lua 5.4；mlua-sys 的上游 workspace 根目录
[MIT 许可](licenses/mlua/MIT.txt) 单独收录。Lua 源码的许可正文也收录于
Cargo 依赖的完整声明中。

Web 候选窗使用 webview2-com、webview2-com-sys 和 webview2-com-macros（MIT）；
上游 workspace 许可按发布 crate 的 VCS 提交收录于 Cargo 完整声明中。
WebView2 SDK 1.0.3650.58 的原生 loader 适用
[Microsoft SDK 许可](licenses/native/webview2-sdk.txt)，保留其版权和分发条款。
WebView2 Runtime 由用户系统提供，不随本项目 ZIP 分发，适用 Microsoft 的许可条款。

可选设置程序使用 CPUI 0.4.3（Apache-2.0）及其传递依赖；
许可正文并入上述 Cargo 完整声明。未随 crate 发布的 workspace 根目录许可
按 crate 的 VCS 提交另行收录，来源和校验摘要见
[cargo-roots.json](licenses/cargo-roots.json)；可选 MIT/Apache 依赖选择 MIT，
Apache-only 的 accesskit_winit 保留 Apache-2.0。

## librime and embedded native components

使用官方 [librime 1.19.0 Release](https://github.com/rime/librime/releases/tag/1.19.0)
的 MSVC x86、x64 或 ARM64 DLL。依赖提交取自该 tag 的子模块，Boost 版本取自
`action-versions.sh`。原生库多为静态合入 `rime.dll`，仍需保留声明。

| 组件 | 版本或提交 | 许可正文及版权 |
| --- | --- | --- |
| librime / RIME Developers | 1.19.0 | [BSD-3-Clause](licenses/native/librime.txt) |
| LevelDB / The LevelDB Authors | bb74ef7 | [BSD-3-Clause](licenses/native/leveldb.txt)、[作者](licenses/native/leveldb-authors.txt) |
| marisa-trie / Susumu Yata | 3e87d53 | [BSD-2-Clause 或 LGPL-2.1-or-later](licenses/native/marisa.txt)，此分发选 BSD |
| yaml-cpp / Jesse Beder 等 | 56e3bb5 | [MIT](licenses/native/yaml-cpp.txt) |
| OpenCC / Carbo Kuo 及贡献者 | 025f371 | [Apache-2.0](licenses/native/opencc.txt)、[作者](licenses/native/opencc-authors.txt) |
| OpenCC 内含 marisa | 0.3.1 | [版权与许可](licenses/native/opencc-marisa.txt)，此分发选 BSD |
| Darts-clone / Susumu Yata | OpenCC 内含 0.32h | [BSD-2-Clause](licenses/native/darts-clone.txt) |
| RapidJSON / Tencent、Milo Yip 等 | OpenCC 内含 1.1.0 | [MIT 及内含组件声明](licenses/native/rapidjson.txt) |
| Boost | 1.92.0 | [Boost Software License 1.0](licenses/native/boost.txt) |
| librime-lua | e4f42df | [BSD-3-Clause](licenses/native/librime-lua.txt) |
| Lua / Lua.org, PUC-Rio | Lua 5.4 系列 | [MIT](licenses/native/lua.txt) |
| librime-octagram | 57d18b9 | [BSD-3-Clause](licenses/native/librime-octagram.txt) |
| librime-predict | 920bd41 | [BSD-3-Clause](licenses/native/librime-predict.txt) |

三个插件提交来自官方发行包内 `version-info.txt`，即使默认方案未启用也保留其声明。
Lua 安装脚本从上游 `thirdparty` 浮动分支取源码；官方版本信息未记录其精确提交。
这里固定保存该分支 Lua 5.4 的版权许可块，来源提交见 `upstream.json`，
不据此声称已还原官方 DLL 的完整源码依赖版本。
GoogleTest、命令行工具及其专用依赖不随本应用发布。

## Bundled schemas, dictionaries and conversion data

`shared/` 从原 C++ 分支继承。所有文件内的作者、数据来源和许可注释均保留；
源码包提供与二进制包一致的 YAML/TXT 数据。这些旧版文件并不声称与当前上游逐字相同。
下表列出维护项目及其项目许可快照；文件自身的更具体声明优先。

| 随包文件 | 来源与许可 |
| --- | --- |
| `default.yaml`、`key_bindings.yaml`、`punctuation.yaml`、`symbols.yaml`、`pinyin.yaml`、`zhuyin.yaml` | [rime-prelude](https://github.com/rime/rime-prelude)，[LGPLv3](licenses/data/prelude.txt)；本项目调整了默认配置 |
| `luna_pinyin*`、`luna_quanpin.schema.yaml` | [rime-luna-pinyin](https://github.com/rime/rime-luna-pinyin)，[LGPLv3](licenses/data/luna-pinyin.txt) |
| `bopomofo*` | [rime-bopomofo](https://github.com/rime/rime-bopomofo)，[LGPLv3](licenses/data/bopomofo.txt) |
| `cangjie5*` | [rime-cangjie](https://github.com/rime/rime-cangjie)，[项目 LGPLv3](licenses/data/cangjie.txt)；词典单独注明 GPL，取码表来自 www.chinesecj.com（《五倉世紀》）、惜緣製作、佛振修訂，保留原注释，不将该词典改标 LGPL |
| `stroke*` | [rime-stroke](https://github.com/rime/rime-stroke)，[LGPLv3](licenses/data/stroke.txt) |
| `terra_pinyin*` | [rime-terra-pinyin](https://github.com/rime/rime-terra-pinyin)，[项目 LGPLv3](licenses/data/terra-pinyin.txt)；词典另含佛振整理的 [CC-CEDICT / MDBG](https://cc-cedict.org/wiki/) 衍生数据，适用 [CC BY-SA 3.0](licenses/data/CC-BY-SA-3.0.txt) |
| `essay.txt` | [rime-essay](https://github.com/rime/rime-essay)，[LGPLv3](licenses/data/essay.txt) |
| `opencc/*.json`、`opencc/*.ocd2` | [OpenCC](https://github.com/BYVoid/OpenCC) 转换配置和词典，[Apache-2.0](licenses/native/opencc.txt)，[作者](licenses/native/opencc-authors.txt) |

GPLv3 正文见根目录 [LICENSE.txt](LICENSE.txt)，同时供 LGPLv3 引用。
仓颉词典原注释仅写 GPL、未指定版本，此处保留原有表述。
地球拼音的 CC BY-SA 署名和来源见词典开头，修改和再分发该数据应保留署名、
来源、修改说明和相同方式共享条件。

## Inherited UI and resources

旧 WeaselUI 兼容实现、默认配色及资源来自原 rime.toy / Weasel 项目；
沿用本项目 [GPLv3](LICENSE.txt)，保留源码中的原有声明。
Caret 探针继承自原项目的 `src/caret_shellcode.h`，按原项目根目录 GPLv3 声明；
该头文件没有单独的 MIT 授权声明。

独立 `win10` 后端的候选栏比例、配色与交互参考
[Weasel-RS `themes/ten`](https://github.com/determ1ne/weasel-rs/tree/06f9426b67e9dcf7ae0210621669fa9188328ab1/themes/ten)
（0.1.10）；独立 `abc` 后端的经典输入框/候选窗比例、配色、边框和交互同样参考
[Weasel-RS `themes/abc`](https://github.com/determ1ne/weasel-rs/tree/06f9426b67e9dcf7ae0210621669fa9188328ab1/themes/abc)；
`eleven` 后端的布局、配色和 XAML Island 托管方式参考
[Weasel-RS `themes/eleven`](https://github.com/determ1ne/weasel-rs/tree/06f9426b67e9dcf7ae0210621669fa9188328ab1/themes/eleven)。
Copyright (c) 2026, Weasel-RS contributors；
保留其 [BSD-3-Clause 声明](licenses/weasel-rs.txt)。本项目重新实现窗口、
model 适配及编码/AUX/换行，不加载上游主题 DLL，不分发 Windows 字体。

## Updating these notices

依赖或共享数据变更后，先核对来源与许可，再运行：

```console
cargo fetch --locked
python scripts/update-third-party.py --refresh-upstream
```

需要时用 `--registry-src <Cargo registry/src>` 指定其他本地缓存。不传
`--refresh-upstream` 时仅使用已保存的上游声明，重新收集本地 crate 许可并更新清单。
脚本通过 `gh api` 获取上游文本，要求已安装 GitHub CLI；打包和 CI 校验无需联网取许可。
检查生成的 `licenses/rust.md`、`licenses/upstream.json` 和许可正文后再提交。
打包前会校验声明、依赖清单和共享数据，过期或缺失时中止。
