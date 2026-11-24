# Kite 的 Rust 迁移规划 · v2（基于 kiters 实测）

状态：草案  
基线：`main@6f4dcc2`（= 上游 `v0.1.12` + 8 个我方提交）  
前身：`github.com/bailangvvkg/kiters`（86 提交，M1–M5 全部落地，镜像 `ghcr.io/bailangvvkg/kiters`）  
本文替代 v1。v1 有两处判断被 kiters 的实测推翻，见 §0。

---

## 0. 先修正 v1 的两个错误

**其一：`no-store` 不是性能缺陷，是你的产品决策。**
v1 把"页面 `Cache-Control: no-store`"列为头号免费胜利，要求改成 ETag/304。这错了。
kiters 的移交文档 §8.6 写得很清楚：*源站保持 `no-store`（浏览器永不持旧站态），
TTL 交给部署层（EdgeOne 5min 强制改写）*。生产链路
`EdgeOne → Lucky → kite:1717` 里，缓存本来就在边缘，源站 `no-store` 正是想要的行为。
**结论：这条从计划里删掉。静态文件那条（内容寻址 → `immutable`）保留，kiters 已经这么做了。**

**其二：主题引擎的推荐从 A 改成 B。**
v1 推荐"自己写 Go 模板子集解释器"（6–10k 行 / 6–10 周），理由是保住 `kite/v1` 契约。
kiters 用事实证明另一条路可行：**almanac（Tailwind 编译产物 + 内联 SVG + 亮暗记忆）已经完整移植到
minijinja 之上，且写了 `migrate-template` 翻译器**。所以"移植主题"不是不可行的豪赌，是已经做完一次的事。
**结论：先走 minijinja（B），只在出现第三方 v1 主题客户时才补解释器（A）。** 理由见 §6。

---

## 1. kiters 到底是什么（事实，不是印象）

| 项 | 实测 |
|---|---|
| 位置 | 独立仓库 `bailangvvkg/kiters`，`main` 上 86 个提交 |
| 体量 | 32 个 `.rs` / **5,147 行**（含测试）；7 个 crate + 1 CLI + 3 个示例插件 |
| 里程碑 | M1 预渲染内核、M2 serve 全家、M3 wasm 插件、M4 admin API + studio、M5 主题/上色/迁移器/搜索 |
| CI | test + image 双绿，ghcr 有镜像，**但从不接管生产流量** |
| 部署姿态 | 生产仍是 Go 版 `kite:1717`；kiters 只做验收 |
| 开发姿态 | **本地无 Rust 工具链**，纯编辑 → push → Actions 编译 → 镜像 |

对照：Go 版是 **153 文件 / 37,249 行**（不含 23,503 行测试）。
kiters 是它的 **1/7**，且这 1/7 不含 SQLite read model、图片流水线、i18n 包、发布/部署、
apps/lock、`kitew`、CLI 全表面、auth 全套。

**它不是一个"缩小版的 kite"，是一个"长得像 kite 的小型静态站生成器"。**

---

## 2. 它为什么"无力维护"——四个契约被重新决定

代码质量不是问题（我读了 `kiters-serve/src/lib.rs`、`kiters-render/src/layout.rs`、
`kiters-core/src/site.rs`，写得清楚、有注释意图、有测试）。问题是：**它每绕过一条 kite 的契约，
就多一份永久同步成本。四份加起来，就是"无力维护"。**

### 2.1 内容模型缩水到 15 个字段

`kiters-core/src/site.rs` 里：

```rust
struct SiteMeta { title, language, base_url, author, description, theme_settings, markdown_unsafe }
struct FrontMatter { title, slug, status, date, cover, taxonomies, aliases, kind, extra }
```

kite 的模板上下文是 `model.go` + `resource.go` + `context.go` 里 **约 270 个导出字段**
（`SiteInfo`/`MenuEntry`/`pageModel`/`termModel`/`paginatorModel`/`requestModel`…），
外加 `words.go` 的字数统计、`requires.go` 的依赖声明。
→ 任何用到 `params`、`menus`、`i18n`、`word_count`、分页器、`request` 的主题，在 kiters 里**没有对应物**。
这不是"还没做"，是"接口形状不同"——补起来等于重做 `layout.rs` 的每一个方法。

### 2.2 没有 read model，只有文件树

`kiters-admin/src/store.rs`：文件树即唯一真相，`content/<kind>/<slug>/index.md`，
`revision = 文件字节的 FNV-1a 64 位`。
kite 的整个架构是 **SQLite read model**（`internal/index/schema.sql`，static 与 dynamic 不许不一致）。
→ 两套真相。编辑器列表分页、草稿计数、taxonomy 聚合、`q=` 搜索在两边是两套实现，
且**永远不可能对账**。

### 2.3 模板换了引擎，于是主题被 fork 了

`kiters-render/src/layout.rs`：`minijinja` + 主题目录覆盖内置模板，上下文只有
`site/title/body/item{url,date,cover,tags}/items`，而 `list` 的内置 HTML 是**手写在 Rust 里**的。
→ 主题从"数据驱动的契约"变成"要被移植的代码"。almanac 移植成功了一次，
但下一个主题改动（kite 的 `themes/default`、`vane`）都要重来一遍。
`migrate-template` 这个工具的存在本身就是证据：**需要翻译器，说明契约已经不同。**

### 2.4 API 路径都不一样，于是 studio 被重写了

kite 真实 API：`/api/v1/...`（`internal/api`）。
kiters 实际：`/api/login`、`/api/contents`、`/api/contents/{id}`、`/api/media`、`/api/preview`…
而 kiters 自己的设计文档 §1.4 写的是 `/api/v1/auth/login`——**连它自己的文档都对不上**。
→ 现成的 React studio（`web/`，`api/schema.d.ts` 175KB 由 OpenAPI 生成）接不上
→ 只能手写 `studio.html`（单文件，自带一套 CSS 变量）
→ **两个前端、两套契约、两份维护**。这是最贵的一条。

### 2.5 插件 ABI 也换了

kite 插件是 Extism（`wazero` 宿主，已有 `linkcard`、`readcount` 等）。
kiters 换成 `wit/kiters.wit` + `wasmtime` Component Model + 7 个钩子。
设计上更干净（类型安全、可版本化），但**现有 `.wasm` 全部不能用**，
且 Rust 侧其实有官方 Extism SDK，走那条路本来就能直接复用插件。

> **"无力维护" = 双实现 × 四套契约 × 双前端。** 不是 Rust 的问题，是分叉的问题。

---

## 3. 必须带走的遗产

### 3.1 实测数字（最值钱的一条）

服务器 3865U，单核 cpuset，`wrk -t1 -c100 -d10s`：

| 端点 | kite(Go :1717) | kiters 改前 | kiters 改后 |
|---|---|---|---|
| `/`（首页 38K） | 13,390 r/s | 6,952 r/s | **12,220 r/s** |
| `/rss.xml` | 13,626 r/s | 1,808 r/s（308K） | **11,690 r/s**（17.3K） |
| `/almanac/css`（102K） | — | — | 7,977 r/s ≈ 790 MB/s（单核内存带宽顶） |
| RSS 内存 | 198→320 MiB | →**12.3→14.8 MiB** | 同左 |

结论三条，直接决定新计划的目标函数：

1. **Rust 没赢吞吐。** 零拷贝修完是 Go 的 91%。热路径不是语言，是字节数（102K CSS 已经吃满内存带宽）。
2. **Rust 赢内存（16×）和构建（22 项 63ms）。** 但你自己的文档 §9 说了：
   *"内存差值对部署无实际意义，不要为省内存牺牲架构"*。所以内存也不能当目标。
3. **那么新分支靠什么立命？** 只剩两条真需求：
   **增量重建（改一篇 → 毫秒级）** 和 **冷启动 / 构建时间**，以及一条工程性的：
   **一套实现，而不是两套。**

> 如果有人问"为什么还要 Rust"，答案不是 rps，是：单二进制、无 GC 抖动、
> 增量的所有权模型（`Arc` 生命周期让 stale-put 这类 bug 不可表达）、以及长期只看一套代码。

### 3.2 已经验证可用的三个签名

- `arc_swap::ArcSwap<Snapshot>`：watch 重建整站 → `store`，请求 `load_full()` 拿一根 Arc 读整站。
  **缓存正确性 = Arc 所有权**，Go 版的 stale-put / reset 加锁 / builder 指针比对三类 bug 从此不可表达。
- `bytes::Bytes` + `Body::from(Bytes)`：整页零拷贝（这一条把 r/s 从 6,952 拉到 12,220）。
- tower layer 化：压缩/头/洪水免疫全在 layer，handler 只管"快照里取页写字节"。

### 3.3 踩坑清单（重学一遍要两个月）

- `tower-http` 压缩默认阈值 **32 字节**，必须 `SizeAbove::new(1024)`；`compress_when` 别踩默认。
- `notify` 的 watcher **必须移进线程保活**，函数返回即 drop，watch 静默失效。
- `minijinja` 的 `set_loader` 结果**进程内缓存**，改模板不生效，重建前必须 `clear_templates()`。
- `minijinja` html 自动转义会把 `/` 转 `&#x2F;`，自家 URL 要 `|safe`；`replace` 是位置参数，kwargs 直接炸。
- `wasmtime` 燃料要在**实例化之前** `set_fuel`（实例化本身也烧油）。
- `br` 原始串不能含非 ASCII（中文要 `r#"…"#.as_bytes()`）。
- `pprof-rs` 在 musl 静态二进制上**全空**（566 样本零帧），静态部署用 `perf record -F 399 -g`。
- 中文 slug：HTTP 层 percent-encode，路由层用**解码后**的 path 匹配；axum 的 `Path` 需显式 decode，防双解码。
- 本地无 MSVC/SDK 时：gnu 工具链 + `link-self-contained=yes` + `rust-lld`。

### 3.4 一份已经写好的行为契约

`origin/kiters` 分支的 `docs/kiters/LLM_HANDOFF.md`（230 行）已经梳理了 §1 渲染契约、
§1.2 缓存语义（双池 64MiB/4096 + 8MiB/512、`cacheKey` 的 strict/ignore/白名单三态、
`X-Kite-Cache: hit|miss`、br>zstd>gzip、<1024B 不压、单飞 hold）、§1.4 admin 契约、
§1.5 杂项安全。**这份文档比任何新写的规划都准，新分支的行为规范直接引它。**

---

## 4. 载体：不开第三个实现

**不要从零写。** 第三个实现是这次分叉的第三次复利。

新分支 = **kiters 的代码 + 换掉 §2 那四个决定**。做法：

```
cd kite
git switch -c rust main
# 把 kiters 的历史整段导入，保留 provenance，别 squash 成一个匿名提交
git remote add kiters https://github.com/bailangvvkg/kiters
git fetch kiters
git merge -s ours --allow-unrelated-histories kiters/main   # 只取历史，不取文件
git read-tree --prefix=rust/ -u kiters/main                 # 文件落到 rust/
git commit -m "rust: kiters' crates arrive, their contracts do not"
```

之后 kiters 仓库转只读（README 指向 `kite/rust`），**不再双向同步**。
这样：历史可查（谁为什么这么写）、代码可 diff、`git blame` 还有意义，而契约从现在起只认 kite。

---

## 5. 里程碑：以"删掉 Go 的哪一块"为单位

每个里程碑的完成定义都是**删掉某一块 Go 代码**，而不是"写完了某个 crate"。
这才是"渐进迁移"和"平行重写"的区别。

| # | 里程碑 | 换掉的契约 | 完成定义（可测） | Go 侧删掉 |
|---|---|---|---|---|
| R1 | 骨架入位 | — | `rust/` 在 CI 编译、测试、出镜像；`cargo fmt/clippy` 绿；两层各自 `--version` | 无 |
| R2 | **read model** | §2.2 | `rust/` 用 `rusqlite` 读写**同一份** `internal/index/schema.sql`；`sqlite3 .dump` 与 Go 逐字节一致；改一个文件只碰一行 `files` | 无（但 `kite index` 可切） |
| R3 | **内容模型补齐** | §2.1 | 模板上下文从 15 字段长到 `model.go/resource.go/context.go` 的约 270 个；字段名逐条对齐（`snake_case` ↔ Go 的 `CamelCase` 有映射表） | 无 |
| R4 | **API 对齐** | §2.4 | `rust/` 提供 `/api/v1/...`，从 `kite openapi` 生成 DTO；`web/` **一行不改**直接跑通；Playwright 9 用例全绿；删掉 `studio.html` | `internal/api` 可切（`--impl`） |
| R5 | **主题契约** | §2.3 | `themes/default` 在 minijinja 上渲染，DOM 等价（归一化空白/属性序）；CSS/JS/字体字节一致；`migrate-template` 只作一次性工具，不进运行时 | `internal/render` 可切 |
| R6 | build/serve 全量 | — | `kite build`/`kite serve` 全部子命令行为对齐（含双池、cacheKey 三态、live-reload、`--cache` 预热） | `internal/build`/`internal/serve` 可切 |
| R7 | 插件 | §2.5 | 先上 Extism SDK（保 `linkcard`/`readcount` 可直接跑），`wit`/hooks 作为**第二形态**并行保留 | `internal/plugin` 可切 |
| R8 | publish/apps/auth/CLI | — | 发布、apps、lock、`kitew`、CLI 退出码对齐（`cli-contract.txt` 逐条 diff） | 全部 |
| R9 | 切换 | — | `kite --impl=go|rust` 一版 → 默认 rust → Go 进 `go-legacy/` 一个 minor → 删 | `go-legacy/` |

**顺序的理由**：R2 最先（它是所有东西的真相来源，且风险低）；R4 第二（拿到现成 studio，
立刻有"能用的产品"）；R5 第三（唯一需要艺术判断的一步）；其余顺序都低风险。

工作量粗估（一个全职熟手）：R1 1 周、R2 2 周、R3 3 周、R4 3 周、R5 4–6 周、R6 3 周、R7 2 周、R8 4 周、R9 1 周。
**约 5 个月**。若只到 R4 + R6（能服务、能编辑、能构建，主题先只支持 almanac）：**约 9 周**。

---

## 6. 主题契约：现在选哪个

kiters 之后，这个决策变了形状：

| | B：minijinja（kiters 现状） | A：Go 模板子集解释器 |
|---|---|---|
| 已有投入 | **已移植 almanac，可用** | 0 |
| 让 `themes/default` 工作 | 需要移植一遍（约 2–3 周） | 零改动 |
| 让第三个主题工作 | 再移植一遍 | 零改动 |
| 字段数（§2.1） | 与引擎无关，都要补到约 270 | 同 |
| 转义行为 | `|safe` 显式 + 自动转义（已踩坑） | 与 `html/template` 上下文转义对齐（更细的坑） |
| 性能 | 快（编译期解析 + 缓存） | 解释执行，慢于 minijinja |
| 风险 | 主题漂移（每次 kite 改模板要重移植） | 转义边角对不上，长期调试 |

**建议：B，但设一个止损点。**

- 现在：B。因为 almanac 已经跑通，`themes/default` 也就 24 个文件（`baseof/home/list/single/taxonomy/term/404` + 6 个 partial），
  移植成本远低于写解释器。R3 补字段是两边都躲不掉的工作，先做它。
- 止损点：**如果第三个主题的移植时间超过 5 天**，或**上游开始频繁改 `themes/default`**，就转 A。
  转的时候只需要换 `rust/crates/kite-render` 的模板层，`layout.rs` 的上下文构造可以留 —— 那才是大头。
- 无论选哪个，**写一份 `spec/golden/`**：由 `make golden` 从 Go 侧生成，任何 Go 行为改动必须同 PR 更新，
  Rust 侧 CI 天天对。**没有这个，两条实现一定漂移**——这是 kiters 唯一没建立、也最该建立的机制。

---

## 7. 目标函数（写死在 CI 里）

| 指标 | Go 现状 | Rust 目标 | 备注 |
|---|---|---|---|
| 增量重建（改 1 篇） | 全量 reindex + replan | **≤ 20ms** | 这才是 Rust 的正当理由（§3.1） |
| 全站构建 400 篇 | kiters 576ms / Go 量一次 | ≤ 400ms | 热路径是 comrak（memcpy 9.75%），优化点：渲染缓冲复用 |
| 全站构建 2000 篇 | `internal/perf` 2s 目标 | ≤ 1s | arena / 复用 |
| 冷启动到首字节 | — | ≤ 30ms | 单二进制优势 |
| `/`（38K，单核 c100） | 13,390 r/s | **≥ 13,000 r/s**（不许退） | 不是目标，是防线 |
| RSS（2000 页常驻） | 215 MiB | ≤ 40 MiB | 顺手，不为它改架构 |

性能工作只在两处做：**渲染缓冲复用**（热图已指名 comrak 的 memcpy/malloc/free），
**增量依赖图**（blake3 指纹 + ~300 行 salsa）。其他一律不看。

---

## 8. 硬约束：不许改的行为（从 kiters handoff §1 抄来）

1. 静态构建、预热、请求渲染**同一条路径同一套输入**；模板不得依赖 live request。
2. alias 渲染为 **200 + meta refresh/js**，不是 301；404 走同一渲染命令。
3. 缓存生命周期 = 站点快照生命周期；旧快照渲染出的页面不许落进新缓存（Rust 用 Arc 后天然成立）。
4. 双池：预热池 64MiB/4096，询问池 8MiB/512；洪水只能在询问池翻滚。
5. `cacheKey` 三态：`strict`（默认，带 query 只渲染不缓存）/ `ignore`（折叠）/ 白名单（固定序拼接）。
6. 响应头：`X-Kite-Cache: hit|miss`、`Vary: Accept-Encoding`、页面 `no-store`（**保留，见 §0**）。
7. 压缩协商 br > zstd > gzip；<1024B 不压；每页每编码只压一次并记住；live-reload 注入页发 identity。
8. 单飞 hold：同 key 并发只渲染一次。
9. 草稿 = 私密：对外 404，首页/sitemap/RSS/搜索全排除，仅登录后 API 与 studio 可见。
10. 四态 status：draft/published/scheduled/archived；`stands()` 单一裁决。
11. PNG 图片只承诺"尺寸/文件名规则/媒体类型"一致，字节不一致（kiters 已用 v2 版本常量规避）。
12. front matter 往返不许丢注释/丢键序 —— Rust 侧别用一把 `serde_yaml` 序列化回去。

---

## 9. 不做

- 不开第三个实现、不建长期平行分支（`rust/` 进 main，短分支推进）。
- 不为省内存改架构（用户已定）。
- 不追求 rps 超越 Go（实测天花板在内存带宽，不在语言）。
- 不重写 studio（`web/` 一行不改是验收标准，不是建议）。
- 不在迁移期同时改功能。
- 不为了"Rust 味"重画模块边界（crates 沿用 kiters 的切法，它切得对）。

---

## 10. 需要拍板的两件事

1. **主题走 B（minijinja + 移植 `themes/default`）还是 A（写解释器保 `kite/v1`）？**
   建议 B + 止损点，见 §6。这一条决定 R5 是 1 个月还是 3 个月。
2. **插件要不要保 Extism ABI？**
   保 → 现有 `.wasm` 直接可用，R7 只要 2 周；不保 → 走 kiters 的 WIT，更干净，
   但 `linkcard`/`readcount` 要重写成组件（各 1 周）。
