# Kite · Rust 迁移 · 会话接手文档

**这份文档给谁看**：每一个接手这个分支的 LLM 会话。开场读它，收尾改它。

三份文档分工，别混：

| 文件 | 回答的问题 | 什么时候改 |
|---|---|---|
| `docs/design/rust-port.md` | 为什么迁移、换掉哪些契约、里程碑怎么排 | 计划变了才改 |
| `docs/rust/LLM_HANDOFF.md`（本文） | 现在在哪、下一步做什么、环境怎么跑 | 每轮会话结束 |
| `docs/rust/RETRO.md` | 上一轮哪里判断错了 | 每轮会话结束，必须写 |
| `docs/rust/reference/LLM_HANDOFF-kiters.md` | 行为契约的原始出处（kiters 遗留，只读） | 不改，只引用 |

---

## 1. 现状（2026-11-24，会话 S1 结束时）

- 分支：`rust`，从 `main@6f4dcc2`（= 上游 `v0.1.12` + 8 个提交）切出。
- Go 侧：**一行未改**。新增的只有 `internal/cli/parity_test.go`，默认 skip，不影响 `make test`。
- Rust 侧：`rust/` workspace，两 crate，只有 `kite version` 一条命令。
- 验收状态：`kite version` 与 `kite version --json` 的 stdout / stderr / 退出码与 Go 二进制逐字节一致（唯一归一化项：工具链名 `go1.27.4` ↔ `rust1.100.0`）。

| 里程碑 | 状态 | 备注 |
|---|---|---|
| R1 骨架入位 | **约 80%** | 编译 / fmt / clippy / test / parity 已通；差镜像（Dockerfile 多阶段）与 CI 落地确认 |
| R2 read model | 未开始 | 下一个动手点 |
| R3 内容模型 | 未开始 | |
| R4 API 对齐 | 未开始 | |
| R5 主题契约 | 未开始 | |
| R6–R9 | 未开始 | |

---

## 2. 本机环境（踩过的坑，别重踩）

| 项 | 值 |
|---|---|
| Go | `D:\aaa\go\bin\go.exe`，1.27.4 windows/amd64（**不在 PATH**，命令里显式加） |
| Go 模块代理 | `GOPROXY=https://goproxy.cn,direct`（默认 proxy.golang.org 在本机超时）。**`go test` 也需要它**：`internal/cli` 里有用例会当场 `go build` 一个测试插件，缺代理时会报成 40 秒超时失败，看着像自己的改动弄坏了测试 |
| Rust | 1.100.0，`stable-x86_64-pc-windows-gnu` |
| `CARGO_HOME` | `D:\rust\cargo` |
| Cargo 源 | 被 `.cargo/config.toml` 替换为 `rsproxy.cn`；**本机偶尔连不上**（走 127.0.0.1 代理） |
| 离线构建 | 本地 cache 已有 836 个 crate（含 clap 4.6.7、serde_json 1.0.154）→ `cargo build --offline` 可靠且更快 |
| bash / make | **本机都没有**。本地一律直接调 `cargo` / `go`；`make` 目标只保证在 CI（Linux）上成立 |
| C 工具链 | `D:\rust\mingw64\bin\{gcc,cc}.exe`，**已在 PATH**。R2 要的 `rusqlite` + `bundled` 的 SQLite 可以直接编，不需要再装东西 |

常用命令：

```powershell
# Rust
cd D:\aaa\git\github\kite\rust
cargo build --offline
cargo test --offline
cargo clippy --offline --all-targets -- -D warnings

# Go
cd D:\aaa\git\github\kite
$env:PATH="D:\aaa\go\bin;$env:PATH"
$env:GOPROXY='https://goproxy.cn,direct'
go build -o bin/kite.exe ./cmd/kite

# 对拍（等价于 make parity）
$env:KITE_GO_BIN="D:\aaa\git\github\kite\bin\kite.exe"
$env:KITE_RUST_BIN="D:\aaa\git\github\kite\rust\target\debug\kite.exe"
go test -count=1 -run Parity -v ./internal/cli/
```

---

## 3. 铁律（改任何代码前先读这一节）

从 `docs/design/rust-port.md` §8/§9 抄来，外加 S1 新增的两条（标 **[S1]**）。

1. 静态构建、预热、请求渲染走同一条路径、同一套输入；模板不得依赖 live request。
2. alias 渲染成 **200 + meta refresh**，不是 301；404 走同一渲染命令。
3. 缓存生命周期 = 站点快照生命周期；旧快照的页面不许落进新缓存。
4. 双池：预热池 64MiB/4096，询问池 8MiB/512。
5. `cacheKey` 三态：`strict` / `ignore` / 白名单。
6. 响应头：`X-Kite-Cache: hit|miss`、`Vary: Accept-Encoding`、页面 `no-store`（**保留，是产品决策**）。
7. 压缩 br > zstd > gzip；<1024B 不压；每页每编码只压一次。
8. 单飞 hold：同 key 并发只渲染一次。
9. 草稿 = 私密：对外 404，首页 / sitemap / RSS / 搜索全排除。
10. 四态 status：draft / published / scheduled / archived。
11. 图片只承诺尺寸 / 文件名规则 / 媒体类型一致，**字节不一致**。
12. front matter 往返不许丢注释、不许重排键。
13. **[S1] 每个里程碑的合并门槛**：Go 侧必须有净删除 + parity/golden 绿。只有新增没有删除的 PR 不是迁移，是第二个实现。
14. **[S1] 输出对齐是逐字节的，不是"看起来一样"**：换行数、JSON 键序、退出码都算契约。

---

## 4. 目录

```
rust/
  Cargo.toml                 workspace（resolver 3，release 去符号、无 debug info）
  crates/
    kite-core/               发布身份 + 契约常量（= internal/buildinfo）
      build.rs               从 KITE_VERSION/COMMIT/DATE 盖章，转发 target 三元组
      src/lib.rs             VERSION/COMMIT/DATE/TOOLCHAIN/THEME_API/PLUGIN_ABI/BUILD_ABI
    kite-cli/                二进制名 `kite`（与 Go 同名，靠路径区分）
      src/main.rs            clap 骨架，无子命令时打印 help 并退出 0（与 cobra 一致）
      src/version.rs         `kite version`，文本与 JSON 两种形态
      tests/version.rs       把输出形状钉死
internal/cli/parity_test.go  对拍开关：KITE_GO_BIN + KITE_RUST_BIN
docs/rust/                   本文 + RETRO.md + reference/
docs/design/rust-port.md     计划（v2）
```

`crates/kite-core` 与 `crates/kite-cli` 的切法沿用 kiters，不要为"Rust 味"重画。

---

## 5. 下一步（按顺序，别跳）

**N1（先拍板，1 小时）**：help / usage / 错误文案算不算契约？
cobra 和 clap 的 help 格式不可能逐字节一致。两个选项：
- 不算 → 把 parity 的比对范围明确限定为「stdout 结构化输出 + 退出码」，help 只要求"包含 Usage"。
- 算 → 要自己渲染 help（照抄 cobra 的格式），成本约 2 天，40+ 子命令全部受益。
**建议：不算**，但同时要求"help 的第一行 + Usage 行"一致，其余自由。拍完写进本节。

**N2（R2，1–2 周）**：read model。
- `kite-core` 加 `readmodel` 模块，用 `rusqlite`（`bundled` feature）读**同一份** `internal/index/schema.sql`。
- 只做读，不写：`kite index --dump` 之类，拿 `sqlite3 .dump` 与 Go 逐字节对拍。
- 完成定义：同一个站点目录，两边 dump 一致。

**N3（R4 前置，3–5 天）**：`--impl` 骨架。
- Go 侧 `kite serve --impl=rust --rust-bin=<path>`：只把 `/api/v1/...` 转发给 Rust 进程，其余照旧。
- 这一条是"逐步替换"真正成立的地方；没有它，每个里程碑都只能整体切。

**N4**：`spec/golden/` 落地（生成器在 Go 侧，`make golden`），把 `kite build` 的产物与 `sqlite3 .dump` 一并纳入。**必须早于 R5**。

---

## 6. 决策日志

| # | 日期 | 决策 | 理由 |
|---|---|---|---|
| D1 | 11-24 | 分支名 `rust`，从 `main` 切，不做长期平行分支 | 与 rust-port.md §4 一致；避免第二次分叉复利 |
| D2 | 11-24 | Rust 二进制也叫 `kite`，靠路径区分 | 脚本无需改写，R9 切换时零迁移成本 |
| D3 | 11-24 | 不引入 cgo / FFI，只做进程级与文件级契约 | 见 rust-port.md；270 个模板字段跨 C ABI 不划算 |
| D4 | 11-24 | `kite version --json` 里 `go` 这个键在 Rust 侧仍然叫 `go` | 键是契约、值是噪声；改键等于改契约 |
| D5 | 11-24 | 打包 stamp 用 `build.rs` + `cargo:rustc-env`，不用 `option_env!` 直读环境 | Cargo 只把 build script 声明的变量传给 rustc |
| D6 | 11-24 | 抢救 kiters 的 handoff 到 `docs/rust/reference/` | 它随 `kiters` 分支存在，切到 `main` 就没了；是 R5/R6 的唯一验收依据 |

---

## 7. 未决问题

1. **help 是否属于契约**（见 N1）——决定 R8 的工作量。
2. **parity 的适用范围**：只覆盖 CLI，还是也要覆盖 HTTP 响应（`X-Kite-Cache`、压缩协商）？后者需要起进程、要端口，成本高一个数量级。
3. **`--impl` 是 Go 侧开关还是 Rust 侧开关**？建议 Go 侧（Go 仍是默认实现，谁在跑由它决定）。
4. **增量重建的归属**：见 RETRO S1-8。这条是 rust-port.md §3.1 的主要立命理由，但 Go 侧补起来只需要几百行。**在 R2 之后必须用实测数据再拍一次**，否则整个迁移的理由是空的。
