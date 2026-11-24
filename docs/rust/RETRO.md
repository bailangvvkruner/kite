# 复盘

## 规则

1. **每轮会话结束必须写一条**，哪怕只做了半天。不写的会话不算完成。
2. 只写四件事，别的不要：
   - **做了什么**（文件级，可核对）
   - **哪里判断错了**（包括上一轮自己写进文档的判断）
   - **对计划的修正**（指向 `docs/design/rust-port.md` 的具体条目）
   - **未验证的假设**（下一轮该拿什么来证伪）
3. 允许承认"上一条复盘是错的"，但必须给出证据（行号、数字、命令输出）。
4. 不写"进展顺利""代码整洁"这类无法核对的话。

---

## S1 · 2026-11-24 · 骨架、version 对拍、四份文档

### 做了什么

| 文件 | 内容 |
|---|---|
| `rust/Cargo.toml` | workspace，resolver 3，release 去符号 |
| `rust/crates/kite-core/{Cargo.toml,build.rs,src/lib.rs}` | 发布身份 + 契约常量，移植 `internal/buildinfo` |
| `rust/crates/kite-cli/{Cargo.toml,src/main.rs,src/version.rs}` | clap 骨架 + `kite version` |
| `rust/crates/kite-cli/tests/version.rs` | 3 个测试，把输出形状钉死 |
| `internal/cli/parity_test.go` | 对拍开关（默认 skip） |
| `Makefile` | `rust-build` / `rust-test` / `rust-check` / `parity` |
| `.gitignore` | `/rust/target/` |
| `.github/workflows/ci.yml` | `rust` job：fmt + clippy -D warnings + test + `make parity` |
| `docs/rust/*` | 本文 + HANDOFF + 抢救的 kiters handoff |

实测：`cargo test` 5 个测试全绿，`cargo clippy --all-targets -- -D warnings` 干净，`go test -run Parity` 两条用例通过。

### 哪里判断错了

**S1-1 · 环境不是"可选前置"，是第一块砖。**
我上一轮说"先建 golden harness"，默认 Go 工具链可用。实际：本机根本没装 Go（`where go` 空），
而 harness 只能在 Go 侧生成。已装 1.27.4 到 `D:\aaa\go`（用户安装）。
**教训：任何"先在 Go 侧加东西"的计划，都要先确认 Go 能编译。**

**S1-2 · "输出一致"比想象的窄且硬。**
`kite version` 两行文本，实际踩到四类差异，只有逐字节对拍能发现：

| # | 差异 | 症状 | 处理 |
|---|---|---|---|
| a | 工具链名 | `go1.27.4` vs `rust1.100.0` | 唯一允许归一化的字段 |
| b | JSON 键序 | Go 编码 `map[string]any`，键按字母序 | Rust 按字母序插入，且不依赖 `serde_json` 的 Map 实现 |
| c | 换行数 | `println!` 再手工 `push('\n')` → 190 vs 185 字节 | 只发一个换行 |
| d | **退出码** | Go（cobra）根命令无参数 → help 到 stdout + 退出 0；clap 默认 usage error 退出 2 | 显式写"无子命令打印 help 并退出 0" |

c 和 d 的区别很重要：c 是格式，d 是**行为**。人眼看不出来，脚本会崩。

**S1-3 · 命名对齐的地雷比预想早出现。**
`cargo` 说 `x86_64`，Go 说 `amd64`。第一个命令就撞上了。
另外 `CARGO_CFG_TARGET_OS/ARCH` **只对 build script 可见**，crate 自己的 `env!` 读不到，
必须 build.rs 转发。这意味着 rust-port.md §2.1 的"270 个字段逐条对齐"之外，
还有一层"目标三元组 / 平台命名"的映射，得单独维护一张表。

**S1-4 · 差点丢掉唯一的行为契约。**
`docs/kiters/LLM_HANDOFF.md`（230 行，双池 / cacheKey 三态 / 压缩协商 / 单飞）只存在于 `kiters` 分支，
从 `main` 切 `rust` 之后它就没了。已抢救到 `docs/rust/reference/LLM_HANDOFF-kiters.md`。
**教训：跨分支的资产要在切分支之前清点。**

**S1-5 · 我上一轮的核心论证站不稳（最重要的一条）。**
我上轮写："Rust 的正当理由只剩增量重建，Go 是全量 reindex + replan。"
查代码后修正：`internal/index/reconcile.go` **已经**做了 git 式文件级增量
（stat + sha256 + racy window + `files` 表跳过未变文件）。
真正缺的只有 `internal/build/build.go:161` 的 `Run` = `Plan()` 全站 + `renderAll()` 全站，
即**输出级依赖图**。那在 Go 里也是几百行的事。
→ **"增量重建"不足以支撑 5 个月迁移。** 剩下的正当理由只有一条：
「长期只有一套实现」。这条成立，但它是工程决断，不是性能论据，不该包装成性能论据。

**S1-6 · 设计文档的数字口径要注明。**
rust-port.md §1 说 "153 文件 / 37,249 行"。实测：151 个非测试 `.go` / 36,948 行，
外加 84 个测试文件 / 23,201 行。数量和量级都对，但"含不含测试"必须写清楚，否则复现的人会以为算错。

### 对计划的修正（`docs/design/rust-port.md`）

1. §5 R1 完成定义加一条：**`make parity` 绿**。原文只写"两层各自 `--version`"，
   没要求两边一致——这会让第一块地基就是松的。
2. §6 的 `spec/golden/` 提前，并把 CLI 纳入：**golden 不只管站点产物，也管命令行契约**。
   本轮的 `internal/cli/parity_test.go` 是它的第一个实例。
3. §5 在 R2 之前插入 N3（`--impl` 反向代理骨架）。原文把 R4 的"可切"当作达成标志，
   但没有开关就不存在"可切"，等于每个里程碑都得整体切换。
4. §3.1 的结论段改写：把"增量重建"从"Rust 的正当理由"降级为"待实测的假设"（见 S1-5）。

### 未验证的假设（下一轮该证伪的）

| # | 假设 | 怎么证伪 | 成本 |
|---|---|---|---|
| H1 | 输出对齐能扩展到 40+ 子命令 | 拿 `kite version` 之外最复杂的只读命令（`kite index`）试 | 2 天 |
| H2 | help/usage 文本不必逐字节一致 | 看有没有脚本/文档依赖 help 文本 | 1 小时（grep 仓库） |
| H3 | Extism `.wasm` 能在 Rust 宿主里直接跑 | 用现成 `linkcard.wasm` 在两个宿主里各跑一次 | 1 天 |
| H4 | `--impl` 进程内转发足够，不需要端口分裂 | 实现 `/api/v1/site` + `/api/v1/contents` 两条路由 | 3 天 |
| H5 | 输出级增量在 Go 侧只需几百行 | 直接写一版 Go 原型量一下 | 3 天 |

**S1-7 · 本地 `go test` 的失败会冒充自己的 bug。**
`go test ./internal/cli` 不带 `GOPROXY` 时，`TestAModuleIsCheckedBeforeItsPluginIsEnabled` 会现场
`go build` 一个插件，等 42 秒超时后报 `exit status 1`。看起来像是新加的 parity 测试搞坏了什么，
实际与改动无关。已写进 HANDOFF §2。

**S1-8 · R2 不会被 C 工具链卡住（提前查过）。**
`gcc` / `cc` 在 `D:\rust\mingw64\bin` 且已在 PATH。`rusqlite` 的 `bundled` feature
（本质是 `libsqlite3-sys` 现场编 SQLite 的 C 代码）不会因为本机缺 MSVC 而失败。
上一条我曾担心需要在 Windows 上装 LLVM/MinGW，实测不需要。

### 遗留风险

- CI 的 `rust` job 没有缓存，每次全量编译 clap ≈ 40s。可接受，先不做。
- `rust/crates/kite-core/build.rs` 每次构建都跑一次 `rustc --version`（~20ms）。可接受。
- 本地 `cargo --offline` 依赖 cache 里恰好有这些 crate；一旦新增依赖而网络不通，会卡住。CI 不受影响。
