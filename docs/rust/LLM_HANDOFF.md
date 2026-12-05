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

> 下面这张表是 **S1 当天**的切面，不是当前状态；最新进度看 §5.62（S67）与 §7。
> 一句话现状（S67 结束，2026-12-01）：**最后一条“要问别人”的写也搬了；它问的是“这个版本存在吗”，
> 而它能把两种都不算失败的结局分开答。**
> API **63 作答 / 3 条 501**（S67 答上 `POST /site/pin`）；**CLI** Go 21 / Rust 9 未动。
> **钉子**（S67）：`POST /site/pin` 把本进程那个 release 写进 `kite.lock`。三个问题按顺序问：
> 能不能写（405 `read_only`）→ 这个二进制有名字吗（源码构建 409 `conflict`，句子带版本）→
> 那个 release 有 `checksums.txt` 吗（有就记 `sha256:<hex>`；404 是 409 `no_release`；其余一切失败只钉版本，
> `checksums:false`）。答复不是钉子而是 `GET /site` 那份描述的全文，因为它就是刚写下文件读回来的
> （D332–D336、§5.62）。两个教训在测试侧不在实现侧：**顺序有依赖的证据只能在依赖满足后写**（铁律 #231），
> **“改回来就变绿”必须有强制重编**（铁律 #232）。
> **索引的写**（S66）：第一次有对拍，一上来就报了两个真分歧（四份 slug 规则里唯一没证人的那份错、
> 本侧的写不看 git）；新增 `kite-index/src/git.rs` 与 `meta.git_head`（D328–D331、§5.61）。
> **词条的三条**（S65）：`GET`/`PUT`/`DELETE /taxonomies/{tax}/{term}`，它们是**一个集合的三个动作**：
> ETag 盖住整个集合（`term:` + 排序 id/revision 的 sha256 前 16 字节），改名先问完整个集合才写第一个字节，
> 409 带回当前 ETag。改完的答复从**刚写下的文件**投影（`excerpt_of` 只写一遍，D323–D327、§5.60）。
> **门的三问**（S64）：origin → 认领 → 会话，顺序即规格；`X-Forwarded-Host` 是这条规则
> 在代理上的前提（不传下去就会拒掉 studio 自己的每一次写，D322、§5.59）。
> **插件写面**（S64）：`POST /plugins` / `PUT /plugins/{id}/enabled` / `DELETE /plugins/{id}`，
> 存储那半是 S63 的 `package`；新的三句判断（409 带两份描述、开着的不能删、开关是 append 不排序）。
> **主题的装与删**（S63）：`POST /themes` 把 zip 解开、读清单、验名字、问冲突，**才写第一个字节**，
> 所以 6 种拒绝之后项目逐字节不变；存储那半抽成 `package::put`/`package::remove`，
> 拒绝句子是 Go store 的（`content: invalid:` / `content: not found:`）。`DELETE` 不碰内置主题与在用主题（§5.58）。
> **导出**（S62）：`POST /export` 先 `build::perform` 到自己的临时目录、再把文件读回来打包，
> 所以**归档就是构建**，不可能在某一页上分歧。真 socket 上比过一次：14 个条目名字相同、14/14 字节相同，
> 三个头逐字节同。判据是**条目**不是归档字节（deflate 流与归档名里的钟不入判据，§5.57）。
> **连 GitHub**（S61）：顺序即规格——所有能拒的问题都在第一个字节写入之前问完，
> 所以每次拒绝后项目**逐字节不变**（`.git`/`.github`/`.kite/secrets/github.json` 都不存在，
> 5 种拒绝各有断言）。Token 只经 `GIT_CONFIG_*` 进 git，不进命令行、不进 `.git/config`（D307）。
> **主题/插件的 JSON**：6 条路由 × 2 种语言 = 12 条，**8 条逐字节**；那 4 条差异全来自**一个 Go 模板主题**
> （`paper`），换成 `default` 就是 12/12（§7-146、铁律 #218）。
> **`kite build`**：两套语料 `site1` **14/14**、`inj` **9/9** 逐字节同（S62 复跑，未变）。
> 构建侧 S62 动过一处：两份文件用同一个 id 现在和 Go 一样 exit 1（`kite_site::claim`，D315）。
> **`--impl=rust`（Go 主机 + Rust 子进程）**：S60 修掉了路上的三个真 bug——
> 索引读句柄污染本进程的写（D303）、交接少传 `--admin`（D305）、页面压缩之后再注入脚本（D304）。
> 交接对拍 `go test ./internal/serve/ -run TestTheRust` S67 重跑全绿（全套 499.906s）。
> S64 又在这条路上改了一处 Go：`X-Forwarded-Host`（D322），否则子实现会拒掉 studio 自己的写。
> **索引器在 Rust 手里**（S50）：turso `=0.9.0-pre.6`，reconcile 与 Go 全量对拍，磁盘变更后自动重建（S51）；
> S66 起它也像 Go 一样看 git（同尺寸同 mtime 的 checkout 会被重读，`meta.git_head`，D329）。
> **空文件夹也能建站**（S53）：`kite run` 在空目录起一台只答 `/setup` 的服务器，产物与 Go 逐字节相同。
> **`kite serve` 是一个反向代理式的服务器**：后台重建器把站写成 `public/`，页面从已发布的字节发出（`ETag` + `304`）；
> 站点渲染（S36）两站 66/67 页逐字节（剩 1 页是高亮块内部，§7-84）；性能（S47）14 胜 0 负。
> **e2e 20 / 1**：Go 与 `--impl=rust` 各跑一遍，**红的是同一条 `github.spec.ts`**，
> 而它红在**前端定位竞态**（spec 自己打桩了 API），不是 `PUT /github`（§7-119、§5 的四个 bug 一节）。
> 下一步的优先级仍由“用户会不会撞到”决定：单个附件那两条 → `GET /openapi.json`
> → 剩下的 12 条 CLI（先 `wrapper`，它会把这个钉子的 CLI 面补上）。词条名那三条已在 S65 搬完（§5.60）。
> S67 的结论是：**一条会问网络的写，它的规格长在“网络怎么答”上**——不是“发了请求就行”。

| 里程碑 | 状态 | 备注 |
|---|---|---|
| R1 骨架入位 | **约 80%** | 编译 / fmt / clippy / test / parity 已通；差镜像（Dockerfile 多阶段）与 CI 落地确认 |
| R2 read model | 已完成 | **S99 起改用 `rusqlite 0.42 (bundled)`（D389，原 turso 已移除）**；`kite-index` dump/verify/write 与 Go 逐字节对拍全绿 |
| R3 内容模型 | 已完成 | `kite-site`：config/schema/types/yaml/codec/paths/skim |
| R4 API 对齐 | **基本完成** | 读 + 写 + 预览 + 静态层 + 主题/插件列表与详情（S59）+ 连 GitHub（S61）+ 导出（S62）+ 主题的装与删（S63）+ 插件写面与 origin 门（S64）+ 词条三条（S65）+ 钉子（S67）；剩 3 条边角 |
| R5 主题契约 | 已完成 | 两站 67 页逐字节（1 页高亮分词差异，§7-84） |
| R6 静态文件与压缩 | 已完成 | 13/14 用例快于 Go，1 持平 |
| R6b 服务端即构建产物 | 已完成（S43–S45） | 后台重建 → `public/` → 直接发字节；14 用例 12 胜 2 平 0 负 |
| R7 CLI | **进行中** | 9 条命令；已搬的 flag 面全等，剩 12 条命令 + `theme`/`plugin` 的 add/verify |
| R8–R9 | 未开始 | |

---

## 2. 本机环境（踩过的坑，别重踩）

| 项 | 值 |
|---|---|
| Go | `D:\aaa\go\bin\go.exe`，1.27.4 windows/amd64（**不在 PATH**，命令里显式加） |
| Go 模块代理 | `GOPROXY=https://goproxy.cn,direct`（默认 proxy.golang.org 在本机超时）。**`go test` 也需要它**：`internal/cli` 里有用例会当场 `go build` 一个测试插件，缺代理时会报成 40 秒超时失败，看着像自己的改动弄坏了测试 |
| Rust | 1.100.0，`stable-x86_64-pc-windows-gnu` |
| `CARGO_HOME` | `D:\rust\cargo` |
| Cargo 源 | 被 `D:\rust\cargo\config.toml` 替换为 `rsproxy.cn` |
| **Cargo 网络** | 直接用 `cargo build` 会报 `over proxy 127.0.0.1`（幽灵代理：系统 `ProxyEnable=0`、环境变量也干净，但 cargo 仍走它）。见下方「禁止代理」 |
| 离线构建 | 本地 cache 已有 836+ 个 crate（含 clap / serde_json / axum / tokio / **rusqlite 0.42 + libsqlite3-sys 0.40**）→ `cargo build --offline --locked` 可靠且更快 |
| bash / make | **本机都没有**。本地一律直接调 `cargo` / `go`；`make` 目标只保证在 CI（Linux）上成立 |
| **Node / pnpm** | Node `v26.13.1` 解压在 `D:\nodejs\node-v26.13.1-win-x64`（**不在 PATH**，用时前置），pnpm 10.11.1 装在 `D:\rust\cargo`（`npm i -g pnpm@10`）。npm 镜像设为 `registry.npmmirror.com` |
| **网络** | 不是永久断的：S11 时 npmjs / nodejs.org 都通，`pnpm install` 与 Playwright 下载都成功。cargo 仍走离线（快且免幽灵代理） |
| C 工具链 | `D:\rust\mingw64\bin\{gcc,cc}.exe`，已在 PATH。**必需**：`libsqlite3-sys`（`rusqlite` `bundled`）、`zstd-sys`、`ring` 都需要它编译 C；Linux Docker 镜像中由 `build-essential` 提供 |

长命令要带 `timeout`，`cargo` 的输出走 stderr，PowerShell 会当成错误（不代表失败）。

常用命令：

```powershell
# 任何需要联网的 cargo 命令（否则卡在幽灵代理）
# noproxy.toml 内容只有两行：  [http]  /  proxy = ""
cd D:\aaa\git\github\kite\rust
cargo --config ..\docs\rust\noproxy.toml build

# 已经缓存过依赖时
cargo build --offline
cargo test --offline
cargo clippy --offline --all-targets -- -D warnings

# 真 admin（约 1 分钟；产物 web/dist 被 .gitignore 忽略，只留 .gitkeep）
$env:PATH = "D:\nodejs\node-v26.13.1-win-x64;$env:PATH"
cd D:\aaa\git\github\kite\web
pnpm install --frozen-lockfile
pnpm build
# 嵌进两个二进制
cd .. ; go build -o bin/kite.exe ./cmd/kite
cd rust ; cargo build --offline -p kite-cli
# 浏览器套件（仓库自带 11 个 spec，需要先 playwright install chromium）
cd ..\web ; $env:KITE_BIN="D:/aaa/git/github/kite/bin/kite.exe" ; pnpm e2e
# 同一套 spec 打 Rust API（今天红在 /api/v1 的 501）
$env:KITE_SERVE_IMPL="rust" ; $env:KITE_RUST_BIN="D:/aaa/git/github/kite/rust/target/debug/kite.exe" ; pnpm e2e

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
15. **[S3] Rust 侧的代码用 Rust 的写法写，不逐行翻译 Go**：要逐行对齐的是**边界上的字节**，不是内部的形状。
    Go 用 `strings.Builder`，Rust 就用 `impl fmt::Write`；Go 的 `error` 字符串拼接，Rust 用 `thiserror` 枚举；
    Go 的 `flag` 解析，Rust 用 `clap` derive；Go 的 `for` + 计数，Rust 用迭代器。
    反之，如果 Go 那条规则本身就是契约（比如 blob 在 TEXT 列里当文本打印），那就要**照着抄**，并在注释里写清楚为什么。
16. **[S6] 面向用户的那一层，契约是“浏览器看得见的东西”**：状态码、重定向目标、缓存头、Content-Type、正文字节。
    为了这个，允许把 Go 的 mux 副作用（`.../index.html` → 301 到 `./`）也抄过来——因为地址栏是用户看得见的；
    但目录列表这种没人链接、也没人看的东西，不一致就不管。
17. **[S7] 被转发的响应必须原样到达**：用反向代理（`httputil.ReverseProxy`），不要用第二个 HTTP 客户端。
    客户端会解码再编码，于是头顺序、头集合、正文分块、`Content-Length` 都会变，而这些恰好是浏览器看得见的东西。
    同理，**子实现的端口由子实现自己报**，不靠两边约定一个固定端口。
18. **[S7] 子进程的死法要跨平台**：Windows 没有信号，`CommandContext` 只杀直接子进程，
    所以“父进程没了”只能靠 **stdin 管道 EOF** 告诉子进程。别指望 `defer`、别指望 SIGTERM。
19. **[S17] JSON 里的浮点是文字，不是值**：Go 的 `encoding/json` 把 `float64(1)` 写成 `1`，
    Rust 的 serde 写成 `1.0`。两边读得懂不等于契约对上了——**任何会出去的数字都要走 `config::go_f64`**
    （整值且在 2^53 内就用整数形态）。例外：比它的“存在性”已足够时（dump 的 `min/max/step`），就别去比数字。
20. **[S17] 写进仓库的文本不要用 PowerShell 生产**：`Set-Content -Encoding utf8` 会带 BOM
    （`EF BB BF`），`-NoNewline` 也拦不住。serde_yaml 会因为 BOM 报一个看起来无关的错误
    （“more than one document”）；git commit message 会把 BOM 写进标题（`git log` 前多一个不可见字符）。
    **一律用 write 编辑工具落盘**。
21. **[S18] 对拍 fixture 必须先过 Go 自己的校验**：一份 `kite.yaml` 手写错了，红的是 Go 的 loader 而不是 Rust，
    排查方向从一开始就是错的。**对拍红了先怀疑测试自己**。
22. **[S18] ETag 的引号是值的一部分**：Go `etag()` 返回 `"sha256:…"`（含双引号），比较时别只比 hex。
23. **[S18] 服务中的项目必须跟着磁盘走**：Rust 用 `Live` + **字节摘要**（不是 mtime）比对 `kite.yaml` 与主题描述符，
    变一次就重读一次；否则“保存成功、界面还是旧的”只有刷新才发现。
24. **[S20] 探针是临时的，拿到 oracle 就删**：`*_probe_test.go` 进仓库的那天就变成“第二个实现”。
    但**生成器不删**（D63）：它证明“那张表从哪来”。
25. **[S20] 一次 edit 只改一处**，且 `oldText` 必须先 **read 精确定位**再改（长文件里靠记忆写 oldText 必错）。
26. **[S20] Windows 上没有 bash**：git/cargo/go 一律用 PowerShell 跑；PowerShell 把 stderr 包成
    `NativeCommandError`，管道退出码**假报 1**——只看输出内容，别信 `$?`。
27. **[S20] `http` crate 的 413 常量叫 `PAYLOAD_TOO_LARGE`**（没有 `CONTENT_TOO_LARGE`）。
28. **[S20] 写类对拍必须两份项目 + 比答案也比落盘字节**：同一个 body 投给两个同字节的项目，
    比 201/400 的整份回答，**再比它写出去的文件**；只比答案会漏掉“两边都答对、文件却不同”。
29. **[S20] e2e 归因一律 `--workers=1`**：并行时 `site.ts` 的“听 0 号端口再关掉”会撞端口，出假红。
30. **[S20] 反证用临时探针/临时改动，红了必须还原再复跑全绿**；且**反证幅度要大于最细可观测粒度**
    （改一个 `words+1` 而不是改注释）。
31. **[S21a] 探针放 `internal/render/markdown` 时，写 Rust 文件的相对路径是
    `..\..\..\rust\crates\kite-site\src\`**；新增 helper 名先查包内重名。
32. **[S21a] Rust 测试里别写 `let skim = skim(...)`**：局部绑定会把同名函数遮住（E0618）。
33. **[S21a] Go 生成 Rust 源码时字符串必须走 `rustQuote`**：只放行 `0x20..=0x7e`，其余 `\u{...}`。
34. **[S21a] `markdown` 包里已有 `func skim`**：对拍里的同名类型要另起名（`shown`）。
35. **[S21a] 结构体里有 `[]string` 就不能 `==`**：写 `equal()`。
36. **[S21a] `entities_generate_test.go` 的 `NameIndex`/`CharactersIndex` 是“长度流”不是“偏移流”**。
37. **[S21b] serde 自定义 `Deserialize` 的拒绝消息 helper 必须对 `E: de::Error` 泛型**；
    调 `A::Error::custom` 要先 `use serde::de::Error as _;`。
38. **[S21b] `published_at` 的 oracle 是 Go `time.Parse(time.RFC3339)` 实测**：zone 偏移 `±24:00` Go **接受**；
    小数秒在第 9 位截断；错误三种句子（`cannot parse … as …` / `… out of range` / `extra text: …`）；
    单独日期拒（`cannot parse "" as "T"`）。
39. **[S21b] 对拍语料的期望值必须先用 Go oracle 探针实测**，不许凭直觉写（词数、slug、时间都一样）。
40. **[S21b] Go 探针里 `rec.Code` 是 int**——`fmt.Printf("%s", rec.Code)` 过不了 vet，一律 `%d`；
    **PowerShell `Tee-Object` 的输出是 UTF-16LE**，落 oracle 文件用 `Out-File -Encoding utf8`。
41. **[S21] 一次创建的时间戳是自由变量**：`serve.NewWithClock` 冻的是服务器的时钟，
    **`file.NewWriter` 里 `now: time.Now` 写死**——文件 stamp 冻不住，只能在 harness 里归一化。
42. **[S21] Go 的 YAML 引号规则分两层**：采用旧值时（改已存在的键）只给 null/真 bool/数字/时间加引号
    （`yes`/`on`/`1:30` 保持裸）；writer 自选风格（新键、新文件）才额外引 YAML 1.1 旧 bool 与 base60。
    Rust 用 `Quote::Plain` / `Quote::Free` 镜像这两层。
43. **[S21] flow 列表里的冒号一律是标点**：`[1:30, on]` 写成 `['1:30', on]`；块式 `- 1:30` 保持裸。
    判定走 `plain(text, flow)` 的 flow 参数。
44. **[S21] `impl RngCore` 出现在签名里，trait 必须按名 import**（`use rand::RngCore as _;` 报 E0405）。
45. **[S21] `serde_yaml::Number` 没有 `from_f64`**：用 `serde_yaml::Value::from(f64)`。
46. **[S21] `serde_json::Map<String, Value>` 不是 `Value`**：要 `Value::Object(map)` 包一层。
47. **[S21] 落盘文件里的 `created_at` 只有**创建**那一刻，而 201 体里 `updated_at` 会出现**——
    因为解码时“没有 `updated_at` 就用 `created_at`”。比响应时别以为文件里漏了一行。
48. **[S21] `codec::encode_new` 的 meta 必须按键序写**（Go 把 map 编成有序键）：`item.meta` 的**插入序不是文件序**。
    这条只有“具体期望字符串”的单测抓得到，对拍抓不到。
49. **[S21] 单测里的 `exists` 闭包必须模拟磁盘**：同 locator 已被另一个 locale 的文件占住时，folder 要加 `-2`
    而 slug 仍是作者的；测试用的 ULID 要**带字母**（纯数字的 26 位在 YAML 里会被引号化）。
50. **[S21] 正文的行尾归一化发生在“读”而不是“写”**：Go 的 `layoutBody` 只 trim 两端，`\r\n` 原样写进文件；
    是 `frontmatter.Parse` 按“正文区域第一行的行尾”定 `eol`，再让 `joinLines` 逐行去掉行尾的 `\r`。
    写路径别自作聪明地 `replace("\r\n","\n")`——那样**答案对、文件错**。
51. **[S21] 写类对拍要让“每一侧先对自己负责”**：`revision == sha256(自己写的文件)`、`ETag == "revision"`、
    `Content-Length == len(body)`、`Location == /contents/<自己答的 id>`、`created_at` 是刚过去的时刻。
    这样“两边都错得一样”也会红，且报错直接说出错在哪一环。
52. **[S21] 打印文件差异要用 `%q`**：`\r`/`\n` 在 `%s` 下不可见，两个“看起来一样”的文件其实是差一个字节。
    报“第一个不同字节的位置 + 两边各 40 字节的 `%q` 窗口”。
53. **[S21] `cargo fmt` 只格式化本轮碰过的文件**：全仓存量 diff（`api.rs`/`settings.rs`/`config.rs`/
    `entities.rs`/`skim.rs`/`yaml.rs`）单独一刀清，别混进功能提交里。
54. **[S22] 重写一行时，注释前的空格归一为一格**：`yaml.rs` 的 `beside()` 只给一个空格——
    Go `adoptStyle` 只搬 `LineComment` 文本、不搬对齐空格。**没碰的行字节原样保留**，
    所以 3 空格对齐只活在未编辑的行里。
55. **[S22] 断言“某键被删了”要带行首**：`contains("draft")` 会撞上 `status: draft`；用 `contains("\ndraft:")`。
56. **[S22] handler 里 `Result<T, Response>` 会踩 clippy `result_large_err`**：
    `require_if_match` 返回 `Result<String, Box<Response>>`，调用点 `return *refusal`。
57. **[S22] JSON 响应一律走 `api::succeed` / `api::fail` / `api::fail_field`**：它们负责尾随 `\n` 与
    `wire::go_escape`（`writeJSON` 的对应物——错误体里的 `&`、`<`、引号同样要转义）。409 这种复合体
    没有 helper，但 `go_escape` + `\n` 一个不能少。
58. **[S22] clippy `too_many_arguments` 阈值是 7**：`date_text` 8 参直接 `error: this function has too many
    arguments (8/7)`；把日期与时刻打包成 tuple 参数（`date_text(date:(i64,i64,i64), clock:(i64,i64,i64), …)`）。
59. **[S22] PowerShell 的 `(Get-Content -Raw) -replace … | Set-Content -Encoding utf8` 会加 UTF-8 BOM**：
    检测 `[System.IO.File]::ReadAllBytes($p)[0..2] -join ',' == '239,187,191'`；修法
    `[System.IO.File]::WriteAllText($p, $text, (New-Object System.Text.UTF8Encoding($false)))`。
    （铁律 #20 的复发实例：**仓库文本永远不要用 PowerShell 生产**。）
60. **[S22] 对拍 fixture 的 id 不能撞 `serve_test.go` 的 `newProject` 内置 id**：
    about=`…YZ900`、colophon=`…YZ901`、hidden=`…YZ950`、launch=`…YZ951`、twin=`…YZ000`、book=`…YZB00`。
    撞了就是 Go 侧 500（重复 id），而失败信息长得像 Rust 的错。fixture 用 `…YZF00`。
61. **[S22] `settle` 的 slug holder 必须排除自身 id**（Go `takenSlugs(located, item.ID)` 语义）：
    否则“改标题不搬家”的第二次整表单保存会把自己算作持有者，`second-title` 漂成 `second-title-2`。
62. **[S22] 对拍会 `drain` 掉的东西要单独钉**：两侧各自盖上“现在”的时刻，`drained` 之后一模一样，
    于是“Rust 没动 `updated_at`”这种错**在文件对比里看不见**。凡是 drain 过的值，都要在
    “每一侧对自己负责”那一层再断言一次（如 `stampOf`：从文件里读回来，必须是刚过去的两分钟之内）。
63. **[S22] yaml.v3 写“看着像时间的字符串”不加引号**：`keepTypes` 保住的 `time.Time`（`timev` 显式 PLAIN）
    与“没保住、退化成 string”的同一段文本**写出来一模一样**。所以 Go 的类型保真在文件里不可观测，
    Rust 的 `Value::Stamp` 与普通文本等价也无妨——类型只对读模型/渲染有意义。
64. **[S24] 反门是观测不到门的**：`--impl` 期间，父进程拥有的东西（会话门、跨站检查、错误形状）
    在父进程那一侧永远验不到——它先拦了。要验子端口自己的行为只能**直连子实现**（`askRust()`）。
    证据：把 Rust 的门改成恒放行，经过前端的对拍**全绿**；直连那一条立刻红。
65. **[S23] 依赖操作系统的量必须实测**：`mime.TypeByExtension` 读注册表（Windows）或 `/etc/mime.types`（Linux），
    `path.Join`、`filepath.Ext` 的边角也一样。先写一个 Go 探针把本机输出打出来，再照抄进 Rust；
    按 RFC 或记忆写表，就是给“换一台机器就红”埋一颗雷（§7-57）。
66. **[S23] 不要用 PowerShell 改源码**：`Set-Content -Encoding utf8` 带 BOM，
    `(Get-Content -Raw) -replace …` 一过手就中（#59 已在两个会话里复发三次）。
    能用 `edit` 工具改的就用 `edit`；非用 PowerShell 不可时，写完立刻 `ReadAllBytes` 看前三字节。
67. **[S24] `cargo fmt` 不要再传 `--edition`**（cargo 1.100 已把 `--edition` 转给 rustfmt，再传就是
    `Option 'edition' given more than once`）→ 直接 `rustfmt --edition 2024 <files>`。
68. **[S25] 一个“重开”若旧 handle 还活着，就等于没重开**：Turso 的 `DATABASE_MANAGER` 是**进程级**注册表
    （键 `(dev, ino)`，值 `Weak<Database>`），同一个文件第二次 `Builder::build()` 会把**旧对象原样还回来**——
    连同陈旧的 `-wal` 视图与页面缓存。修法是 **先放手，再打开**：`*slot = None` 必须在 `build()` 之前。
    推广：任何“带缓存的重开”都要问一句“旧东西是不是还活着”。
69. **[S25] 改 Go 后 e2e 复跑前必须重建 `bin/kite.exe`**：Playwright 用 `KITE_BIN` 指它，
    一个 8 小时前的二进制会让“修好了”的假象持续一整轮。同样，改 Rust 后必须重建
    `rust/target/debug/kite.exe` 并 `Stop-Process kite`（旧的子进程还在占端口）。
70. **[S25] 转发的写也必须让父进程的读模型跟上**：`newForward` 的 `ModifyResponse` 里，
    `isWrite(method) && status < 300` → `src().Refresh(ctx)`。父进程与子进程各管各的语义：
    父进程负责“写完的那一刻索引已经跟上”，子进程负责“我手上这把 handle 只对某个版本的文件负责”（D104/D105）。
71. **[S26] 条目对拍的 revision 是条目文件自己的 sha256**：`revisionOfFile` 读的是 `kite.yaml`（settings 用），
    拿它去删条目两侧会一起 409——测试自己错了，看上去却像实现错了。trash 用 `trunkTag(t, root)` 哈希 `content/posts/fixture`。
72. **[S26] soft delete 的重编码会丢掉 legacy `draft: true`**（两侧 codec 一致，Go 也一样）：
    保留清单里不要列它；另外**陈旧 revision 的 tag 要在删除之前取**（删除后 `updated_at` 变了，digest 也就变了）。
73. **[S26] 新对拍文件别重复声明已有 helper**：`getItem` 在 `update_parity_test.go`、`call`/`sameAnswer`/
    `differ`/`newPairLike`/`seedFixture` 在 serve 包其它测试里——直接复用；`created` 结构已经加了 `Deleted`。
74. **[S27] axum 的 `DefaultBodyLimit` 只是层，扩展里的键是 `DefaultBodyLimitKind`**：
    往 `request.extensions_mut()` 里插 `DefaultBodyLimit` **不报错也不生效**，2 MB 默认上限还在，
    `Multipart` 的 `chunk()` 于是在流里报错（很容易被“读到错误就 500”吞成 `internal`）。
    正解：`DefaultBodyLimit::disable().apply(&mut request)`。**症状模式：413 变成了 500。**
75. **[S27] 提前作答的子进程，答案仍会原样穿过 `ReverseProxy`**：33 MiB 上传被 Rust 在 `maxUpload+1` 处拒掉，
    剩下的 body 不读（Go 的 `io.LimitReader` 也不读），父进程拿到的仍然是子进程那个 413。
    这一格同时是在验代理边界；写在测试里，否则下次有人“优化”成先读完整个 body 再拒，只看单侧是看不出来的。
76. **[S27] `rustfmt` 传 crate root 会格式化整棵树**：`rustfmt main.rs` 会把所有 `mod` 拉进来，
    `contents.rs`/`serve.rs`/`settings.rs` 的存量格式漂移全被拖进这一刀。只传真正碰过的文件（#53 的延伸），
    拖进来了就 `git checkout --` 那些没打算改的文件。
77. **[S28] 服务里 spawn 的 `git` 必须显式给 stdin（`Stdio::null()`）**：Go 侧 `cmd.Stdin` 为 nil 时子进程拿到的是空设备，
    Rust 不给就是**继承本进程的 stdin**。而 `--impl` 下的 Rust 子进程，stdin 正是父进程那个 `--exit-with-stdin` 的管道：
    症状是 `GET /publish` 在 `git rev-parse --git-dir` 处**挂死**，而同一个二进制在终端里单跑完全正常（终端 stdin 不是管道）。
    排查靠“把 print 放在 spawn 前后”：`spawn Ok(pid)` 出来了、`wait` 没回来 —— 光看代码看不出来。
78. **[S28] 比对“现在”的时刻要整字段 blank，别塞进共享的 `drained`**：`checked_at` 是 Go 的 `time.Time`，
    带 7 位小数（`…T02:26:15.9695947Z`），而 `drained` 里的 `instantText` 只认整秒、且替换后长度不同——
    塞进去会让**所有**既有对拍跟着改。在 publish 的测试里单独 `regexp` 把 `"checked_at":"…"` 换掉，
    再单独断言它是个 `time.RFC3339Nano` 能解析的时刻（“形状是契约，值不是”）。
79. **[S29] 一条路由有两种 200 时，对拍 helper 要按形状分辨**：`POST /publish/preflight` 与 `POST /publish`
    都是 200，但只有后者体里有 `"commit"`。共享 helper 若见 200 就断言“有 40 位哈希”，preflight 会红得像实现错。
    分辨靠体里那个只属于“做完了”的键（`"pushed"`），不靠状态码。
80. **[S29] 两个仓库永远不会有同一个 commit 哈希**：父提交、树、消息、时刻都参与哈希，而两个 fixture 是先后建的。
    对拍里 `"commit"` 要与 `"at"` 一样整字段 blank，再单独断言形状是 `[0-9a-f]{40}`。
    推广：**凡是从 git 自己的时钟/历史算出来的值，都不能跨两个仓库比。**
81. **[S29] `git status --porcelain` 会看见服务器自己建的目录**（`.kite/` 里的锁与 secrets 是未跟踪项）：
    于是“发布后工作树干净”在**两侧都对**的情况下红。断言要限定路径（`status --porcelain -- content`），
    否则验的是 harness 不是功能。
82. **[S30] 账号的写操作结束所有会话、包括发起的那一个，并在同一个答案里换发新 cookie**（Go `Guard.Renew`）：
    后续请求必须用换发的 cookie，否则 401 长得像“凭据保存失败”。
83. **[S30] `--impl` 转发模式下 Go 的 `allow()` 不得再查自己的 session**（D118）：会话归 upstream，
    否则“子实现刚建的会话”在父进程眼里不存在——而错误会表现为“登录成功、下一页 401”。
84. **[S30] cookie `Max-Age` 按写 cookie 的时刻算**：`Moment { at, nanos }` 的 `until()` 减掉部分秒（有小数就再减一），
    于是同一秒内两侧算出 `2592000` 与 `2591999` 都算对（D121）。别拿 `Expires` 反推。
85. **[S30] cookie 能互通的前提是两侧持有逐字节相同的 `account.json`**：`salt`/`secret`/`session` key 任一不同，
    对方签的 cookie 就是 401。对拍要各自签发、各自验证，不要“拿 Go 的 cookie 去问 Rust”。
86. **[S31] `State` 的字段分两类：启动事实与当前事实**（D122）：`live`/`index`/`writable` 是“这个进程被要求做什么”，
    只读一次；配置、会话、索引是“现在磁盘上说了什么”，只能存**怎么去问**（`contents::Apps::get()`）。
    一个跨进程持有的副本，不会因为“在同一台机器上”就变新。
87. **[S31] `br#"…"#` 里不能有非 ASCII**（`error: non-ASCII character in raw byte string literal`）：
    内置主题的 `"zh": "纸张"` 就是现场；要字节就 `r#"…"#.as_bytes()`，别用 byte string 装 UTF-8。
88. **[S31] 索引/包的 fixture 必须带全字段**（`"api"`、`"requires"`）：缺 `"api"` 让 release 被判“写给别的契约”
    （`version` 变空），缺 `"requires"` 让“没有可装版本”那条**答对**而断言红。红先看语料（#21）。
89. **[S32] 对拍的 blank 规则要覆盖“文案中间的哈希”**：`Your commit 8e05f45b is safe on this branch` 里没有字段名，
    `"(at|commit)":"…"` 一条也看不见它。两个仓库的短哈希永远不同（#80），要么按句子 blank（`(?i)your commit [0-9a-f]{8} is safe`），
    要么这句断言根本不会绿。
90. **[S32] 磁盘断言先归一化行尾**：`restore`/`checkout` 按 `core.autocrlf` 写工作区，`"their words.\n"` 读回来是 `\r\n`，
    而 `%s` 下看不见那个 `\r`（#52 的现场）。比较用 `TrimSpace`，报错用 `%q`。
91. **[S32] 文档里的数字要能重算**：接手时“69 条对拍”实际是 70（`git grep -h '^func TestTheRustApi' HEAD -- internal/serve | wc -l`）。
    每轮收尾先用一条命令把基线数出来，再写进 HANDOFF；否则下一轮把“+9”加在错基数上。
92. **[S33] “合法邮件地址” = Go `mail.ParseAddress` 解析后 `addr.Address == 输入 && addr.Name == ""`**：
    引号 local part（`"ada"@x`）**解析成功但会被重写**（去引号），所以不算“输入的地址”；只收裸 addr-spec。
    域名不要求点（`ada@example` 合法）、`ada@-example.com`/`ada@ex_ample.com` 合法、`ada@[::1]` 拒
    （IPv6 域字面量必须带 `IPv6:`）、`ada@[999.1.1.1]` 拒。语料来自 `net/mail` 探针，用完即删（#24）。
93. **[S33] Go 1.23 起 `http.ServeContent` 的 **416** 会删 `Cache-Control`/`Content-Encoding`/`Etag`/`Last-Modified`**
    （`serveError`），而 **412/304 不删**（`If-Match` 不中走的是 `w.WriteHeader(412)`）。于是**同一个路由上
    不同状态码的头集合不同**：“416 也带着 ETag”看着更一致，但与 Go 不同。
94. **[S33] `null` 是一个合法请求体**：Go `decodeJSON` 把 `null` 读成“没有字段的结构体”，
    于是 `PUT /account/profile` 收 `null` 与 `{}` 等价。修在 `api::read` **一处**（这是 `decodeJSON` 的语义，
    不是某条路由的），否则四条走它的路由都对不上。
95. **[S33] 断言先验**形状**、再归一化**：`sameProfileOnDisk` 先把 `updated_at` blank 掉再拿正则验形状，
    于是 `"updated_at": "moment"` 永远不是时刻——自己把自己钉死了。先对原文验形状，再 blank 后比两侧。
96. **[S33] `multipart.Writer` 的每个 `form()` 自带结束边界 `--x--`**：把两个 `form()` 拼接**不是**合法 body。
    要测“前面的 part 被跳过”，必须手拼两段（中间用 `--x` 而不是 `--x--`）。
97. **[S33] 多段 Range 两侧永远不可能字节相同**：Go 用 `multipart.Writer` 拼，**边界随机**。
    对拍里这类“已知不同”要**单列**并写清各自的答案，不混进“必须相等”的比较（§7-78）。
98. **[S34] 只读服务器没有发布者**：Go 的 `view.Publisher` 只在有 writer 时才有值，所以
    `--admin` 不带 `--write` 时 `/github` 答 **501 `this project does not publish with git`**，
    而不是 405 “this server is read only”——“没发布者”与“不发布”在 Go 侧是同一个 nil。
    于是 `DELETE /github` 的写门在 Go 侧**不可达**；Rust 侧也把这个门删了（写进 `published_here`）。
    推论：**任何“发布者存在吗”的题，先问“这服务器能写吗”**。
99. **[S34] `strings.TrimSpace` 在拼接之后**：`name=TrimSpace("Kite "+repo)` 在没仓库时是 `Kite`（无尾空格），
    写成 `format!("Kite {repo}")` 会变成 `name=Kite+`——URL 编码把那个空格变成加号，误差一字节也不隐藏。
100. **[S35] 前置服务器先答自己的门，转发在后**：`--impl=rust` 时前置 Go 在**转发之前**按
    `opts.Auth.Required()` / setup gate 判一次。所以“被代理的那一侧到底怎么答”**只能直连子进程端口**：
    等待中的服务器（`setup_required`）与已认领的服务器（会话只在造它的一侧有效）都是这样。
    推论：凡是“门”的题，对拍必须有一半走直连，否则比的是前置的两份拷贝。
101. **[S36] 模板引擎的转义表是契约**：Go `html/template` 的 `htmlReplacementTable` 只有七项，
    其中 `+→&#43;` 是别的引擎都没有的（minijinja 默认不转 `+`）。一个 `Noto+Serif+SC` 的主题设置就能让整页
    差一字节。Rust 侧用 `set_formatter` 把这七项抄全（D163），**不是**改主题数据去躲开它。
102. **[S36] 模板里的字段名必须与 ctx 完全一致**：minijinja 取不到键时渲染成空串**而不是报错**，
    于是少一个字段 = 页面上少一段，测试还绿着。搬一个模板 = 逐字段核对 ctx（`.Page.URL` vs `.Page.Url`）。
103. **[S36] `{% extends %}` / `{% include %}` 需要 `multi_template`**；`set_keep_trailing_newline(true)`
    必须开（Go 模板保留文件末尾的换行）；partial 首行写 `{%-` 会吃掉调用点的空白。
104. **[S36] Go 模板的转义是**按上下文**的**：`href="{{ .X }}"` 走 URL 归一化（拒 `javascript:` → `#ZgotmplZ`、
    转 `%xx`），`<a href="{{ .X | url }}">` 走整串转义，`{{ .X }}` 走 HTML 转义。同一个值在这三处**字节不同**，
    所以 Rust 侧也要给三种调用点各写一个过滤器/用法（D152/D155）。
105. **[S36] 行尾不是契约**：Go 把主题文件的字节原样写进页面，于是**检查出时的 `core.autocrlf` 决定了
    `<html>` 的 `\r\n`**——同一份 Go 代码在两个 checkout 上产出两种字节。比较渲染结果先 `\r\n`→`\n`（D172），
    否则比的是 git 配置。
106. **[S36] 语法高亮的分词是引擎的选择，不是契约**：syntect 与 chroma 的 token 边界不同（同一个 `\tfmt.`
    一个切成 `w`/`nx`/`p`，一个归成 `p`）。能对上的是**块结构**（`<pre class="chroma" data-lang>…<span class="line"><span class="cl">`）、
    **类名词表**、以及“不认识的语言就是纯文本”。逐行对齐止步于此（§7-84），不要再往 `RegexLexer` 里钻。
107. **[S36] PowerShell 5.1 里 `Invoke-WebRequest` 没有 `-SkipHttpErrorCheck`**：比非 2xx 的正文用
    `curl.exe -s -o 文件 -w "%{http_code}"`；`node -e` 内联在 PS 里必碎，写 `.mjs` 再跑。
108. **[S37] 对拍开关指向哪个 artifact，就必须重建哪个 artifact**：`KITE_RUST_BIN` 是 `kite.exe`，
    `KITE_RUST_SITE_BIN` 是 **`kite-site.exe`**，`KITE_RUST_INDEX_BIN` 是 `kite-index.exe`。
    改了 `kite-site` 的库代码只跑 `cargo build -p kite-cli`，`kite-site.exe` 还是旧的——对拍会把旧答案当成新答案。
109. **[S37] `kite serve` 的地址是两个参数**（`--addr 主机 --port 端口`）：把 `127.0.0.1:1731` 写进 `--addr`
    会被当成一个非 loopback 主机，S35 那道门会拒绝监听，而 `cmp.ps1` 看到的只是“每页都是 404”。
110. **[S37] 新端点是对旧读者的一次遍历**：`/preview` 的红全在 `skim` 与 markdown 里，一行不在 handler 里。
    搬任何“读一份编辑器里的东西”的端点前，先问它会重读哪几层（摘要/字数/裸 HTML/分隔线）。
111. **[S38] Go 的 `serveError` 会删头**：`net/http/fs.go` 在 416/500 时**删除** `Cache-Control`、
    `Content-Encoding`、`ETag`、`Last-Modified`。所以 Rust 的 `unsatisfied()`（416）**不能**带 `no-store`，
    而 200/206/HEAD 才带。照“成功路径设一次头”的写法会多一个 `Cache-Control`。
112. **[S38] extras 的路径按 Go `path.Clean` 归一**：`//rss.xml`、`/rss.xml/`、`/a/../rss.xml` 都指向
    同一个文件。`Site::extra()` 必须 split `'/'`、跳过 `""`/`"."`、`".."` pop、再 join。
113. **[S38] feed 的 `<media:content>` 只在 `cover` trim 后非空时出现**：空串≠“用页面 URL 顶”，
    两者在 Go 是两个分支（`PlannedItem.cover` 是 meta 里的字符串，不是回退后的值）。
114. **[S38] Go 的 `serve` 要 `--admin` 才有 previews**：`serve_test.go` 用 `serve.Options{Admin: true}`；
    不带 admin 时 `POST /api/v1/previews` 一律 404 整页 HTML。Rust `kite serve` 默认就答，对拍时两边分别起。
115. **[S38] 预览 HTML 对拍前必须把本次 token 的两种写法都换成 `PV/`**：绝对
    `http://127.0.0.1:{port}/api/v1/previews/{token}/` 与相对 `/api/v1/previews/{token}/`。
    token 每次随机，不归一无从比较；再 `\r\n`→`\n`（D172）。
116. **[S38] `routes()` 的键必须与 lookup 同一口径**：`Site::key()` **不剥** `self.prefix`，
    `routes()` 里所有键（`/`、`/page/{n}`、`/{kind}`、`/{kind}/page/{n}`、taxonomy、term、Single）
    都按**带前缀的完整 URL**插。链接/`page.url` 保留前缀（预览链接必须指回预览自身）。
    只看“站点 prefix 为空”的站点永远看不出这条。
117. **[S38] `HEAD` 是路由表的事**：Go 的 mux 把 `HEAD` 交给 `GET` 的 pattern，Rust 的 `verdict()`
    如果只对 `GET` 置 `allow`，`HEAD` 会答 405。`answer()` 必须把 `HEAD` 归成 `GET`（body 由传输层丢），
    而 `HEAD` 在**成功路径**上，所以它带全套缓存头。
118. **[S38] 请求体的错误文案是契约**：`#[derive(Deserialize)]` 的默认文案（`invalid type: integer 1,
    expected a string`）不是 Go 的话；`#[serde(default)]` 还会**默默丢掉未知字段**。每一类都照
    `draft.rs` 的先例手写 `Visitor`：`null`→空体、未知字段点名、错误类型说
    `json: cannot unmarshal {kind} into Go struct field {Type}.{field} of type {want}`。
119. **[S38] 对拍里的时间戳容差属于测试，不属于实现**：两个进程各读一次锤，同一秒是巧合。
    允许 1 秒差并把理由写在注释里，比因一时运气红/绿要好。
120. **[S39] `mime.TypeByExtension` 在 Windows 由注册表决定**（`type_windows.go` 遍历 HKCR；
    `.js→text/plain` 那条被忽略）。本机实测：`.csv`=`application/vnd.ms-excel`、
    `.zip`=`application/x-zip-compressed`、`.ico`=`image/x-icon`、`.gz`=`application/x-gzip`、
    `.flac`=`audio/x-flac`、`.md`=`text/markdown; charset=utf-8`、`.vtt`=`text/vtt; charset=utf-8`；
    **没有**类型的：`.woff` `.woff2` `.ttf` `.otf` `.eot` `.map` `.webmanifest` `.rss` `.atom` `.br` `.heic`。
    MIME 表必须**本机实测**（探针 `D:/aaa/tmp/mimeprobe`），不能凭记忆，也不能抄 Go 的
    `builtinTypesLower`——后者只在非 Windows 生效。
121. **[S39] Go `serveBytes` 先压缩再 `http.ServeContent`**：Range 作用于**压缩后**字节；
    `Vary: Accept-Encoding` **恒加**（identity 也加）；压缩整份时**不设** `Content-Length`
    （`ServeContent` 见 `Content-Encoding` 就跳过），Range 时照设；门槛 `len(data) >= 1024` 且
    `textLike(path.Ext(name))` 才协商。
122. **[S39] `ServeContent` 前置条件顺序**：`If-Match`（无 ETag → 具名 412、`*` 通过）→
    `If-Unmodified-Since`（秒截断、`<=` 通过）→ `If-None-Match`（`*`→304、具名不匹配→继续）→
    `If-Modified-Since`（**仅** `GET`/`HEAD`）。`writeNotModified` 删 `Content-Type`/`Length`/`Encoding`
    （有 ETag 再删 `Last-Modified`）；`serveError` 删 CC/CE/Etag/LM；`Error()` 设 `nosniff`、
    删 `Content-Length`、`text/plain; charset=utf-8`。
123. **[S39] Theme 的 `Static`/`Assets` 是 `fs.Sub(fsys,"static"/"assets")`，子目录不存在时是 nil**——
    `themes/default` 只有 `i18n/layouts/screenshot.webp/theme.yaml`，内置主题两层都空。
    “不加这条根”与“加一条空根”在查找顺序上不等价。
124. **[S39] Go `handle()` 先 `router.lookup`（页面），未命中才 extras→static→made**。
    Rust `render::page` 一开始是 extras→within 门→static→answer，**顺序反了**：
    `static/posts/x/index.html` 会遮住真页面。build 的写盘顺序不是 serve 的读顺序。
125. **[S39] Go `ServeMux` 在 handler 之前清洗 `..`**（`/../kite.yaml` → 307 重定向），
    Rust 看到原样路径 → 404。越界测试只能承诺“**不泄漏项目文件**”，
    **不比同一状态码**——两边守住的是同一个真契约，状态码是框架的偶然。
126. **[S39] `Accept-Ranges: bytes` 由 `ServeContent` 在**前置条件通过之后**才设置**——
    304/412 **没有**它。`304`（`writeNotModified`）= 保 `Cache-Control` + `Vary` + `Last-Modified`
    （无 ETag 时）、无 CT/Length/Encoding；`412` = 200 的整套框架（CC/Vary/CT/LM/CE）**减** `Accept-Ranges`。
127. **[S39] brotli `CompressorWriter` 没有 `finish()`**——用 `flush()`
    （`writer.write_all(..).and_then(|()| writer.flush())`）。`Drop` 不保证把最后一块写出去。
128. **[性能] 压测的前提是两侧响应的字节等价**。数字只有在“同一个站、同一个 URL、解压后同一串字节”
    的前提下才有意义：`/` 差 378 字节是 Go 的 `\r\n`（铁律 #105），`/style.css` `/logo.svg`
    `/img/photo.png` `/rss.xml` **逐字节相同**。没有这一步，任何 speedup 都只是两个不同的回答谁快。
129. **[性能] 重建 release 前必须杀掉在跑的 serve**（`Get-Process kite,kite-release | Stop-Process -Force`），
    否则 `failed to remove file …\target\release\kite.exe`、`拒绝访问 (os error 5)`——
    而 PowerShell 管道把 cargo 的失败报成 `exit code 1`，看上去像测试红了（铁律 #26）。
130. **[性能] Go `serve` 天生有两层缓存，Rust 一开始一层都没有**。
    `Server.project()` 用 `s.mu.RLock` 返回**启动时**读的 `s.site`，另有 `pagecache.go` 与
    `watch.go`（fsnotify）。Rust 曾每请求 `Site::open`——重扫 22 个 md、重编译主题模板，
    **3.07ms/请求**。性能差的根源是**缓存的缺失**，不是语言。文章页 1.64× → 61× 全是这一条的功劳。
131. **[性能] `stamp` 的 syscall 要用 `DirEntry` 的现成属性**：`entry.is_dir()` 加
    `entry.metadata()` 是每条目两次系统调用；`entry.file_type()` + `entry.metadata()` 是每条目一次
    （`DirEntry` 在 Windows 上把 `WIN32_FIND_DATA` 一起带回来了）。1.008ms → 346µs。
132. **[性能] 自造的图片夹具必须带噪声**。1400×1000 的平滑渐变只压出 38KB——它压得动，所以测不出拷贝成本；
    800×600 加 ±20 的噪声是 1.41MB，这才是一张照片该有的体积。
133. **[性能] `RECHECK` 的基准必须是“上次核对时刻”，不是“上次重建时刻”**（本轮最大的坑）。
    把 `Instant` 放在缓存元组里，只在 `Site::open` 时写一次，结果是**10ms 之后快路径永久失效**、
    每个请求都付一次 346µs 的 stamp：探针量到 `shared=342µs`，计数器量到 `stamps=60003 of 20000`。
    正确形态是锁外的 `AtomicU64` + 进程启动的 `Instant` 基准：命中后刷新它，快路径 58ns。
134. **[性能] `answer()` 在未命中时也画 404 页**——而 `page()` 接下来会去取静态文件并把那页丢掉。
    于是每个 `/style.css` `/logo.svg` `/rss.xml` 都白画一次 19KB 的模板（14µs）。
    先问 `names_a_page()`，需要 404 页时才画。**“返回一个值”和“返回这个值之前先做一件贵事”不是一回事**。
135. **[性能] Windows 上打开一个文件是 20–30µs**。`fs::metadata(path)` + `fs::read(path)` = 路径 stat
    + open + 句柄 fstat + read + close = **5 次系统调用 ≈ 110µs**，这就是 163 字节的 `logo.svg`
    只有 8.8k rps 的全部原因（同一框架答 77 字节 JSON 是 34.9k rps，28.6µs）。
    改为“open 一次、其余问句柄”后是 4 次；真正的答案是热路径**零次**：内容缓存（铁律 #136）。
136. **[性能] 文件内容与压缩结果都可以缓存，失效由同一个 watcher 负责**。静态文件随 `Site` 一起缓存
    （`Arc<Found>`，>1MB 不存：照片是站点里唯一可能比其余全部更大的东西）；压好的字节按编码名存在
    `Found.packed`（同内容 → 同压缩字节，brotli q9 对 40KB 是 ~200µs/次）。brotli 0.62× → 2.67×。
137. **[性能] 每个响应的固定开销可以由 163 字节的响应单独量出来**（`/logo.svg`），
    它与传输大小无关：`/style.css`（40KB）与 `/logo.svg`（163B）在 Rust 侧的 RPS 只差 9µs，
    正是那 32KB 的内存拷贝。把“大小”这个变量剥掉，才能说清慢在哪一层。
138. **[order] minijinja 的 `{%-` 剥掉的是该侧“全部连续空白”，不只是换行**。
    Go 模板 `{{ with $description }}…{{ end }}` 在 `$description` 为空时把块整个吃掉，只留下
    前面那块缩进的两空格——于是 Go 的页面里有一行 `  `。Rust 主题用 `{%- else %}` 时，那两空格
    也被剥掉，整页少一行（12 页 excel 全差 18 字节）。修法是**显式输出来**：`{{ "\n  " }}`。
    教训：空白在 Go 模板里是“没写进动作的文本”，在 minijinja 里是“可以跨行被 `-` 吃掉的东西”。
139. **[order] `build.rs` 嵌入主题必须对**每个文件** `cargo:rerun-if-changed`**。
    只盯目录的话，目录 mtime 只在**增删文件**时动，改模板内容并不触发重建——于是改完模板跑出来的
    还是旧字节，看超像是“模板没生效”，实际是编译没发生。
140. **[order] `Kind` 加字段时，编译器只会在一处提醒你**：`kinds()` 里两个 builtin（post/page）
    的字面量。`error[E0063]: missing field order in initializer of Kind`——看到它就补
    `order: Order::Date`，别去别处找。
141. **[order] `Item.meta` 的值是 `serde_yaml::Value`，不是 `kite_site::yaml::Value`**。
    `kite_site::yaml` 是 front matter 的**文本编辑器**（保留注释与行尾），`Item.meta` 走的是反序列化后的值。
    读 weight 用 `value.as_f64()`；两者混写报 `error[E0308]: mismatched types`。
142. **[build] build report 对拍必须同时归一 `took`，且两侧用同一个 `-o same`**。
    `took` 是计时（`Duration.Round(100µs)`），必归一到 `"took": "X"`；
    `output` 字段是**原样回显**命令行给的目录，两侧用不同目录必然 `same=False`。
    同理，人话报告里的 `13 file(s) written to ng` 也不要比——把目录替换成 `OUT` 再比。
143. **[build] `output_of` 必须按 `Style` 算，不能写死 directory 风格**。
    extension 风格下页面地址是 `x.html`、输出是 `x.html`，directory 风格是 `x/` + `x/index.html`。
    页面 URL、输出树、media 冲突检测**全部**依赖它：写死之后不会报错，只会静默产出**错的树**，
    而且双主人冲突也不会报。链接与输出必须**同源**（`Style` 在 `url.rs` 一处持有）。
144. **[build] PowerShell 捕获原生命令的 stderr 会混入 `At line:1 char:...`/`CategoryInfo`**，
    而且行宽换行会把文案拆断，对拍时造出**假 DIFF**。用 `Start-Process -RedirectStandardError`
    落盘再比；或在按行过滤（`^\+`、`^\s+CategoryInfo`、`^At line`）之后比。
    另：文件本身是 UTF-8，`µ` 在 GBK 控制台里显示成 `鎠`，**不要照控制台显示去 edit 文件**。
145. **[build] extras（rss/sitemap）条目 URL 的尾斜杠是契约**：`<link>…/posts/post-06/</link>`、
    `<loc>…/blog/about/</loc>`。它们是**给人点的地址**，不是路由键。
    `planned()` 的 `url` 必须按 `Route` 重算（`address`/`paginate`），**不能**从
    `trim_matches('/')` 过的 key 反拼——那样只在 directory 风格、且路径恰好一层时才对。
146. **[build] Go `Duration.Round(100µs)` 的语义是“半格远离零”**：999ns→`0s`、
    50µs→`100µs`、149999ns→`100µs`、450µs→`500µs`。Rust `duration()` 实现是对的，
    错的是单测期望（写了 997ns→`1µs`）。碰到“就这一个单测红”先背一遍 Go 的 Round 规则。
147. **[build] 项目根是“向上找”，不是“当前目录”**。Go `project.FindRoot` 逐级向上找
    `kite.yaml`；只看当前目录会让 `cd content/posts && kite build` 在两侧说出不同的话
    （Go 写整站、Rust 答 `kite.yaml not found`）。实现用 `std::path::absolute` + `ancestors()`，
    **不** canonicalize——Go `filepath.Abs` 也不解符号链接，`-o` 回显的路径要跟作者敲的一致。
148. **[cli] 一条命令的输出形状是“Go 的编码器”，不是“手写 JSON”**：`--json` 一律
    `serde_json::to_string_pretty` + `\n` + `&<>`→`\u0026\u003c\u003e`（Go `SetIndent("", "  ")`
    的真实形状）；紧凑 `to_vec` 看起来“也能读”，但键之间没有两个空格，一条都不对。
149. **[cli] front matter 的键序由 `codec::WRITE_ORDER` 决定，未列出的键按原序追加**：
    `--fix-ids` 往一份手写文件里塞 `id`，它落在**末尾**（`published_at` 之后），不是文件头；
    并且**同一份文件里 `updated_at` 的规则**是“已声明→now、未声明→`created_at` 的值”，
    新建文件则一个字都不写。这三条是同一条规则的三个面，拆开实现必然错。
150. **[cli] 拒绝要带项目根，两处共用一条出口**：`doctor` 和 `new` 在项目外跑时，Go 的
    `openProject()` 答的是同一句 `project: no kite.yaml found…` **加**
    `\n\nrun 'kite init' to create one`。项目根的发现与这句建议因此都在 `project::open_root()`，
    不要在每条命令里各抄一遍——`new` 一开始就漏了那两行。
151. **[cli] 扫描报的 `problem.path` 是文件路径，原因的前缀是 `locator`**：
    `content/posts/broken/index.md: content/posts/broken: frontmatter: …`。前者是“哪个文件读不了”，
    后者是“哪个条目坏了”，bundle 下两者不同。Go 的 `store/file.Scan` 把 `locator` 交给
    `Codec.Decode`，Rust 的 `item::decode` 本来就拿到它，别再拼 `path`。
152. **[cli] clap 的参数错**与 cobra **不同形**（`error: …` + usage，exit=2 vs `kite: accepts 2 arg(s), received 1`，exit=1）。
    这是一条**已知不同**，与 help 同类（D7）：本文档不假装一致，但**业务拒绝**（未知名单、slug 冲突、
    重复 id、项目外运行）必须逐字一致。
153. **[serve] 页面一旦是构建产物，“每个请求重画”就是另一个东西**：`Site::answer` 是“现在这个项目长什么样”，
    `public/x/index.html` 是“上一次构建认为它长什么样”。两者只有在构建是最新的时才相同，而那正是
    重建循环存在的理由。任何“让页面快一点”的改动都要先问：它属于哪一边？
154. **[serve] 从盘上读字节不比在内存里拼模板快**（实测，D240）。`open+read+close` 是三次系统调用，
    而模板渲染用的模型早就在内存里且已解析。**“预渲染到磁盘”只在有两个前提下才快：留住了读过的字节，
    且失效由构建而不是由请求决定**。没有这两个前提时，磁盘是一个更慢的内存。
155. **[serve] 失效只有一个写入者时就不要写失效逻辑**：`Published` 的 `files` 表随 `Published` 一起被
    构建替换，所以**没有任何一条代码在判断“这一页是否过期”**。任何“按 mtime 比对”或“定期清理”
    的加入，都是在把一个不存在的问题变成存在的问题。
156. **[serve] watcher 只能看输入，不能看项目**：递归看项目根等于把 `public/`、`.kite/`、`.git/` 都当成输入，
    构建自己就能触发下一次构建。判定“一次构建要读哪些目录”的答案，与 `stamp()` 要折叠的目录集合
    必须是**同一个集合**，两者漏一个就会出现“文件变了但服务器不知道”。
157. **[serve] 同一份文件可以有两种缓存语义，但必须显式分开**：静态文件 `no-store` 是 Go 的契约（逐字节对拍
    不能动），页面 `no-cache` + `ETag` 是用户拍板的偏离（D242）。用 `Freshness` 枚举把这件事写在类型里，
    比在 `served()` 里 `if` 一个布尔好：读代码的人一眼能看到两件事是**刻意不同**的。
158. **[serve] 构建失败时不要坚持服务旧站点**：`forget()` 让它回落到“画出现在这份项目”。保留上一份
    “好”站点看起来更安全，实际上是在让作者看不到自己刚做的事（D243）。
159. **[serve] 已知答案的路由不要逐个试**：`style` 在构建时就已经确定，让请求去试三种拼法等于每请求
    三次 `metadata`（D246）。同样地，“这个文件在不在”用 `open` 问，不要先 `metadata` 再 `open`。
160. **[对拍] `git diff --no-index` 只看 `--stat` 或裸 `diff` 的输出**：`--name-only` 在目录对目录时会把
    **所有**文件列出来，看起来像“61 个文件全变了”（本轮亲眼踩到）。
161. **[S46] `Bytes` 不是优化，是默认**：正文用 `Vec<u8>` 存就等于声明“每个请求可以独占一份”，
    于是 `clone()` 会悄悄出现（本轮 1.4MB 的图 760 rps，换 `Bytes` 后 3,529）。`Arc<Vec>` 也够，
    但范围请求仍要 `to_vec()`。**判断标准**：这个字节串会不会被同一进程的第二处同时用？会就 `Bytes`。
162. **[S46] “带宽到顶”先证伪再信**：上一轮把 PNG 的 0.99× 写成“带宽到顶”。实际到顶的是我自己的
    `memcpy`（1.4MB × 2 × 2,564/s = 7.2 GB/s 的拷贝，比那条线本身还贵）。**报性能结论前先问：
    这个上界是谁的上界？**
163. **[S46] 内核态零拷贝（`sendfile`/`splice`/`io_uring SEND_ZC`）只对文件 fd 与 socket 之间成立**：
    正文在内存里的服务（本进程就是，而且是因为从盘读更慢才在内存里）用不上，且要求 Linux。
    该拿的那份拷贝在用户态，`Bytes` 就拿到了。
164. **[S46] 能找到的 `open` 都是成本**：`rss.xml` 每请求对 `rss.xml/index.html` 做一次必然失败的
    `open`，2.7% 的天花板就卡在那里。**回答“它是不是页面”用查表，不用问磁盘**（`names_a_page`）。
    但表要反向想清楚：“未知扩展名”要是页面，否则 `v1.2-release` 这种 slug 会被告成文件。
165. **[S47] 量天花板要沿并发轴找拐点，不要拿一个并发数当结论**：c=64 的 38k rps 被当成
    “loopback 的墙”用了好几轮，c=512 时同一台机器是 74k。更硬的判据：**同一机器上跑一个零业务的
    对照服务器**（Go `net/http` 只回固定 23KB），两条曲线贴着走才是真地板；再看服务端
    `CPU秒/壁钟秒`——3.39 核而只涨到 74k，说明墙不在我的代码里。
166. **[S47] 写出去再读回来的往返都是零**：`parse_http_date(http_date(unix))` 是这一轮最贵的一行
    （1,400 ns/请求），而它按定义等于 `unix`（HTTP 日期精度是秒）。单测把它钉住——
    因为这个等价关系在代码里**看不见**。
167. **[S47] 缓存上限是总额还是单文件，决定了它到底是缓存还是每请求一次的读**：
    单文件 1MB 的上限把 **1.4MB 的照片**（链接在哪张页面里都会出现的那类文件）变成每请求重读盘：
    427,133 ns → 838 ns。按**整个站共多少字节**限，不按单个文件限。
168. **[S47] 每请求会分配的东西，先问“它会不会变”**：`static_roots()` 每请求新建一个 `Vec` 加三个 `PathBuf`，
    而它一个站不变。**一个站不变的东西放进 `OnceLock`**（与 `static_roots`/`published().get_or_init` 同一套）。
169. **[S48] 减法探针比计时探针可靠**：在管线里戳时间会被下一段的重叠/预取/分支预测改掉。
    把一段**短路掉**再看 rps 掉多少，才是这一段真的成本。同一次实验里，“有头”与“无头”
    差 49,000 rps，而“查不查 `published::of()`”在噪声里（554,918 反而比 506,964 高）。
    试加一条 `OnceLock<u8>` 选级别的探针，比任何外部工具都快：它就在 Go 的断点位置上。
170. **[S48] 响应头是二十线程上的公共 cache line**：`HeaderValue` 是引用计数字节。
    **一个对每个请求都一样、又被全部线程 clone 的 `HeaderValue`，就是一根反复失效的 cache line。**
    能借 `'static` 表的（`Content-Type` → `kind_of()`）就不要存 `HeaderValue`；
    **但也不要一律改 `String`**：`String::clone` 是一次 `malloc`，在二十线程上过分配器，
    实测比原子更差（静态 CSS 5.31× → 4.38×）。判据是**这个头是表里借来的还是算出来的**：
    借得来的借，算得贵的存 `HeaderValue`（原子），别造字符串。
171. **[S48] 对比前先把对方预热**：Go 服务重启后 `rss.xml` 是 75,362，连跑一阵后报 87,290
    （+16%，同一份代码同一个响应体）。那一轮 11/14 全是这个假象。**每一轮重新开始前重启两侧**，
    或者至少两侧都先跑一轮丢掉。
172. **[S48] `wrk` 在 Windows 上不是“没有包”，是根本不能用来量高并发**：
    `wg/wrk` 的 releases **零个二进制**；`ae.c` 在 Windows 上落到 `select()`，
    `FD_SETSIZE` = 64——**连接数硬顶 64**。要量 c=32…512 就得自己写（tokio + 每请求延迟直方图），
    再用第三方（`bombardier`）交叉校准。**不要拿一个上不了并发数的工具报并发结论。**
173. **[S49] 同一个字段，两个去处，两种读法**：`description` 进 meta 标签是**作者的原话**
    （`Written to stand *alone*.`，星号保留），进列表和 feed 是**读过的纯文本**
    （`Written to stand alone.`）。Go 分得很清楚（`Description()` 原文 / `Excerpt()` 读过），
    Rust 曾把两者并成一个 `described()`。**“这串文本去哪”决定“要不要解析它”**——
    替作者删星号是改他的字，而不删星号是让标记露在他读者眼前。两个都不算错，
    **取决于它被写进了哪个标签**。
174. **[S49] front matter 里的自由文本也是 markdown**：`description` 与 `body`
    是同一只手写的，带 `*`、`[链接](url)`、`&amp;`。把它当纯文本交出去，页面上就会
    出现星号和 `[docs](url)`；更阴的是**二次转义**——原文 `&amp;` 经主题的 escaper
    变成 `&amp;amp;`，读者看到 `&amp;`。**不解析不等于原样，不解析往往会双重处理。**
175. **[S49] 缓存键里少一个参与决定的参数，就是两个世界共用一个答案**：`Site::shared`
    的键原本是 `(root, stamp)`；加 `drafts` 参数而不加进键，同一进程里带不带
    `--drafts` 会命中同一份缓存——**要么把草稿放到公开站上，要么把它从作者眼前藏走**，
    取决于哪个请求先到。**加参数时先问：这个参数会改变结果吗？会，就进键。**
176. **[S49] 名单好列，语义要撞**：`doctor` 说 no problems、`build` 说 58 rendered、
    测试全绿，而页面上就是有星号。**走一遍用户的路**（新建 → 写 → 预览 → 构建 → 发布），
    每一步把两边渲染成 HTML 并排看，才能撞到这种错。命令清单只能告诉你“少什么”，
    告诉不了你“已经有的那个做错了什么”。
177. **[S49] 嵌入的模板不能重写，只能搬**：`kitew`、`kitew.ps1`、两个 workflow 是
    项目的一部分、属于作者，**一个字节都不应因实现语言而变**。拷成品作为模板时，
    先把已被替换掉的东西改回占位符（`branches: [main]` → `branches: [@@BRANCH@@]`）——
    **拷的是成品，用的却是模板，这两个很容易搞反。**
178. **[S49] 报告里的路径跟着机器走，文件里的路径不跟**：`.github\workflows\deploy.yml`
    是人要在 shell 里找的；`.github/workflows/deploy.yml` 是 YAML 里的。**同一个字符串，
    两个去处，两种写法**——与铁律 #173 同一个形状。
179. **[S49] 脚手架只写被问到的键**：把每个默认值都写进 `kite.yaml`，等于把今天的默认
    冻结进今天建的每一个项目。**一个只写“被回答的那几句”的配置文件，才是能一直在前滚的。**
180. **[S50] 缓存的身位决定怎么写它**："删掉后重建必须一模一样"这句话不只是个约束，
    它顺带解释四件事：可以随便丢（schema 不匹配就删库不迁移）、不需要事务边界
    （下次跑就是全量）、增量只是优化（跳错了最坏是多读一个文件）、**两个实现可以同写**
    （谁先跑都行，后跑的只会发现全跳过）。先确定身位，再动笔。
181. **[S50] 判断归判断，输出归抄**：`2026-12-01T08:00:00+08:00` 和
    `2026-12-01T00:00:00Z` 是**同一个瞬间、不同的字符串**。模板打的是作者写的墙上
    时间，而 Go 的 `time.Time` 记得自己被解析时在哪个时区。所以：**用 `parse` 判断
    “这是不是时间”，一旦是就原样抄过去，不重算**。只有裸日期（本身不是 RFC 3339）
    才需要补全。重算一次就丢一次时区，而这种差异只在带偏移的测试夹具里才现形。
182. **[S50] 标题的 slug 和标签的 slug 是两个函数**：`paths::slugify` 是为 URL 段写的，
    会把 `++` 吃掉；`C++` 于是变成 `c`，和 `C` 撞成一个。而 term 是读者写的标签
    （`C++`、`.NET`、`C#`），**它的 slug 必须还能说出它叫什么**。名字像的两个函数，
    契约可能完全不同；先看调用点在哪个领域，再决定用哪个。
183. **[S50] 改名和复制只差一次 `stat`**：一个 id 出现在另一个路径上，可能是改名
    （旧路径没了，旧行该跟着走），也可能是复制（旧路径还在，索引新的会让旧的**消失**）。
    **能分开它们的只有一次 `exists()`**，不是 id 本身。复制一个 bundle 目录是作者
    很自然会做的事，而它连 id 一起复制走。
184. **[S50] 一个坏文件不该让整个后台变空**：Go 遇到 duplicate id 就中止整个
    `kite index`；Rust 记一条 problem 然后接着跑。这个偏离是被"缓存"身位允许的——
    **运维上一个坏文件不该让其余所有文章从后台消失**，而 `Stats.problems` 因此不只是
    计数，是给作者看的一行能改的东西。
185. **[S50] 只在别人机器上发生的 bug 也是真 bug**：`kitew` 在仓库里是 3279 字节，
    在这台机器上检出成 3377——`core.autocrlf=true`，而 `.gitattributes` 只盖住了
    `internal/kitew/`，没盖住 `starter/` 下的拷贝。后果不是测试红：**`kite init`
    在这台机器上写出去的是带 CRLF 的 shell 脚本，在别人机器上是 LF**。
    一个文件被两处嵌入（Go 的 embed、Rust 的 `include_str!`），`.gitattributes`
    就得盖住两处。
186. **[S51] 一个 SQLite 文件只有一个写入者，而且必须是应答 API 的那一侧**：
    双写不会“偶尔冲突”，它会把库写坏——`database disk image is malformed (11)`、
    `SQLITE_BUSY (5)`，Turso 没有 `busy_timeout`，两边都不会退让。判断谁拥有索引，
    不能看标志位的名字，要看**这个进程是怎么起来的**：被 `--exit-with-stdin` 起时
    它是在替别人应答读写，所以它不写。
187. **[S51] 读句柄的生命周期就是一次查询**：Turso 的只读 `Database` 仍会映射
    `-shm`，它活多久，那个写者就等多久。`ReadModel` 只存路径，每次开→查→drop。
    只有这样才能让 Go 与 Rust 同时活在一个库上：不是共享连接，是**轮流开门**。
188. **[S51] `index.db` 可以是 4KB 不动，真相全在 `index.db-wal`**：看吞吐、看数据、
    看时间戳都得看边车文件。一次“我写了但读不到”的排查，最可能的结果是写进去了
    而 WAL 没被映射到。
189. **[S51] 一个“写完立刻读”的调用是行为契约的一部分**：Go 的去抖是 120ms，
    Rust 是 250ms——于是 `textOf(id)` 在前者能过、在后者 404。这不是性能取舍，
    是两实现给同一客户端两个答案。改齐之前先想清楚是哪个更对，而不是只把测试
    的超时改大。
190. **[S51] 其他用例都通过 API 写时，不会有人发现索引没重建**：整个 e2e 目录里，
    只有“在 API 之外写盘”这一条路径会走到 watcher 后面那次 reconcile。写这类
    测试时不要为了快点通过而加去抖特判——那正好把要证的东西证反了。
191. **[S52] 不要用“我是怎么被起的”回答“我是不是应答者”**：`!exit_with_stdin`
    与“拥有索引”在 e2e 里恰好一致，所以它看上去能用。但一个转发所有请求的父进程
    会把索引留给没人，而子进程照样会认为自己只读。凡是这种“恰好一致”的间接信号，
    都是将来的一个双重写入者。让发起方把它说出来（`--omit-index`）。
192. **[S52] 一次只动一个变量——尤其是两个进程都动的那种**：S52 同时改
    `server.go`（`APIUpstream` 守卫）+ Rust 拥有索引 + 写路径里 refresh，三个变量
    一起起效，结果是 `watching.spec` 在 3/3、2/3、1/3 之间跳。如果只改一个，
    红就会直接指向它；三个一起改，你得到的是一个**看起来像不稳定测试**的架构问题。
193. **[S52] grep 一个猜测的函数名，得到一个不存在的结论**：S51 找
    `pub async fn create` 没找到，就断定写路径未搬——而它们叫 `post`/`put`。
    判断“搬没搬”不能靠单词拼写，要看路由分发表（`api.rs` 里 `crate::*::*` 列表）。
    一个错的结论会直接改写架构（D273 的理由就是这么来的）。
194. **[S53] “空文件夹”的意思是“除了点文件之外什么都没有”**：不是
    `read_dir().count() == 0`。`git clone` 进一个空仓库会留下 `.git`，编辑器会留下
    `.vscode`——那是到达这里最普通的两种方式，而它们都不是“这个文件夹里已经有东西了”。
195. **[S53] 复用同一个校验函数，比复制一份再对拍更省**：Go 的 `setupSettings` 与设置页的
    `checkSetting` 是同一个函数，所以浏览器建站和设置页拒绝的是同一批值、同一个顺序。
    Rust 侧直接调 `setup::described_values`（只改可见性），于是四条拒答体、
    连“baseURL 先于 language”（排序键序）都**一行没对拍就对上了**。
    反过来，复制一份校验一定会在第三次改动时分岔。
196. **[S53] clap 的 `bool` 字段忘了 `#[arg(skip)]` 会变成位置参数**：那个
    `Argument 'create' is positional and it must take a value but action is SetTrue`
    是 **debug 构建里的 `debug_assert!`**，release 下它不响——它会安静地把第一个
    位置参数吃掉。所以**命令行面先用 debug 二进制验一遍**，别只验 release。
    一个“不是 flag 的字段”必须显式说它不是参数。
197. **[S53] Go 的 `--addr` 是 `host:port`，Rust 的 `--addr` 只是 host**：`--port` 是
    第二个参数。拿 Go 的写法探 Rust 会得到“invalid `--addr`”，看上去像 Rust 挂了；
    反过来拿 Rust 的写法探 Go 会得到 `missing port in address`。这不是 bug 而是
    未搬的 flag 面（§7-115），但**对拍脚本必须各自按格式起**，否则会花时间去查一个
    不存在的解析错误。
198. **[S53] 只有 `kite run` 会建站，`kite serve` 永不**：Go 的 `commandShape.create`
    只在一个构造点（`newRunCmd`）为 true。判断“哪个命令有这个行为”要看 commandShape
    的构造点，不要看命令名像不像——一个“看站”的命令不该在作者没要求的地方造一个站。
    与 #193 同族：**行为归属要去读构造点，不要去读名字。**
199. **[S54] clap 里一个默认 true 的 bool flag 需要三件事同时说对**：
    `default_value_t = true` 让默认值对，`ArgAction::Set` 让它能收 `=false`，
    而少了 `num_args = 0..=1` + `default_missing_value = "true"` 时
    `--watch` 单独出现会报“a value is required”。#196 是漏 `#[arg(skip)]` 变成
    位置参数，这条是变成“必带值”。**bool flag 在 clap 里不是一件事。**
200. **[S54] “写完立刻读”要的是回执，不是内联 rebuild**：S52 试过在写 handler
    里直接 `published::rebuild`，两个 builder 在同一个 `public/` 上交错写，
    `watching.spec.ts` 每次红得不一样。正确形状是**把回执地址放进那条 channel 的
    消息里**（`Changed { done: Option<oneshot::Sender<()>> }`），handler `await` 唯一
    builder 的下一次 pass。一个 builder、一个 schedule，同时保住
    “一个保存被回答时磁盘已经进了站”。
201. **[S54] `--admin=false` 是“不挂载”，不是“隐藏界面”**：Go 在 `Handler()` 里
    条件 `mux.Handle`，所以 `/admin/` 会落到站点并答它的 404；Rust 如果在 handler
    里判断，`web::router()` 仍然挂着，返回的是站点画的 404 页。
    **装配期决定的路由，不要改成运行期分支。**
202. **[S54] 对拍脚本两边给一样的 flag 值**：`reload-off` 用例一开始只给 Go 传
    `--live-reload=false`、Rust 传空数组，而 Rust 刚好也默认 true 了，于是出现
    “go 56817 vs rs 59745”这种方向相反的 DIFF。**差异报告的方向是线索，不是答案。**
203. **[S55] 压缩后的字节不是约定，解开之后拿到什么才是**：同一个目录，Go 的
    `compress/flate` 和 `flate2`（miniz_oxide）打出 3696 vs 3343 字节，第一处差异
    就在第一个条目的体（头部 56 字节全同）。zip 规定了字节怎么解，没规定字节怎么
    产生。所以对拍不是比归档的 sha256，而是**两边互相解对方的包**（Rust→Go 的
    `archive.Unpack`、Go→Rust 的 `unpack`，8 个文件逐个字节相同）。
    **判断一个格式是不是约定，看它有没有余地。**
204. **[S55] 一个不确定的打包，索引就对不上**：Go 的 `packedAt` 是常量
    `2000-01-01T00:00:00Z`，注释里写得很清楚——同文件同字节，sha256 才能命名一个
    版本。Rust 侧也必须写死，并且**不依赖任何顺序**：文件名排序 × 目录递归排序 ×
    常量时间。一条单测钉三件事：两次打包字节相同、倒序插的同一个 map 也相同。
205. **[S55] 文件名是比文件内容更硬的约定**：`theme new` 的 starter 里我把
    Go 的 `layouts/baseof.html` 写成了 `base.html`，内容一字不差。渲染器是按**名字**
    找模板的，所以这一处错比任何一处内容错都严重。**搬一个 starter，先对文件清单，
    再对内容。**
206. **[S55] 一个名字不是同一个语义**：`theme new` 的非法名字文案我第一版写成
    “use lowercase letters, …”，因为那个名字复用了 `kind::valid_theme_name`（它确实
    要求小写，那是项目配置的规则）。`theme new` 接受的目录名不限大小写。
    对拍抓到两条红。**复用校验函数之前，先确认两处要的是同一个东西。**
207. **[S55] 用户已明确：Rust 侧用三方库没问题（D285）**：不必为了“纯 Rust 自研”
    而手写一个已经被 crate 写好、且已在依赖树里的东西。判断顺序是
    **① 依赖树里已有 → 直接用 ② 离线可得 → 加 ③ 只有这三条都不成立才自己写**。
    反例（本轮真实发生的两处）：
    * 逐位 CRC 手写了 60 行 —— `crc32fast` 1.5.5 已经在树里（`flate2` 的依赖），
      换成 `crc32fast::hash` 后**字节完全不变**（3615B），代码少 13 行；
    * “归档的 sha256, in hex”又写了一遍 —— `apps::client::sum` 早就写着这一句，
      连函数名都是同一个意思（铁律 #195 的变体：**先搜同义的函数名，再写**）。
    **不是“少写代码”，是“少一条没人验证过的路径”。**
208. **[S56] 一个选择器没被接线，就是一句无声的谎**：`theme.name` 写着一个不存在的
    主题，Go 报错，Rust 静默地用内置主题把站画完。**能被配置、但不能被读取的字段，
    比不存在的字段更危险**：它看起来生效了。写完一个配置项，第一件事是 grep 它的
    读取点，而不是它写入的位置。
209. **[S56] 两个引擎各自的“能不能用”，不是一个事实**：`theme list` 的 4/5 逐字节
    相同，唯一差的是那个 Rust 语法主题：Rust 说能画，Go 说
    `offers layout "links" to page but has no layouts/page/links.html`。**两边都对**。
    当一个输出里有一列是“相对于我”，对拍的目标就不是 5/5，而是能说清每一条差异
    为什么必须存在。
210. **[S56] 前缀是上下文，不是装饰**：同一个失败（一个主题画不了），`theme list`
    在行内已经说了是哪个，`build` 孤零零一句，所以后者要 `themes/mine: `。
    `anyhow::Error` 分不出这两种，用枚举（`Failure::Nowhere`/`Unusable`）让**产生
    错误的地方**决定，而不是让每个调用方记着加。
211. **[S56] 错误文案的语言是输出的一部分**：`open theme.yaml: The system cannot find
    the file specified.` 在中文 Windows 上也是英文，因为 Go 的 `syscall.Errno` 不
    跟随 locale，而 Rust 的 `io::Error` 跟随。**逐字节对拍会抓到它**（这次是提前
    映射，没红）。子系统错误消息进 stdout 之前，先问它跟不跟 locale 变。
212. **[S56] 既有 flake 先定量、再归因、再决定不修**：`database is readonly` 在
    **HEAD（一个字节本轮的改动都没有）** 跑 5 遍也 2/15 红，锁探针又证明 turso
    同进程读写句柄共存无冲突。三步做完才能说“不是回归”——**只说“我没改那里”不够**。
    例外：`archive::pack` 的 zip 容器仍然手写（D283），原因不是偏好，是
    **`zip` crate 不在离线依赖树里，加不了**。
213. **[S57] 跨引擎的模板语法不是“兼容”，是一条窄桥**：插件写的是
    `{{ .Settings.x }}` 和 `{{ asset "a.css" }}`，这里要 `{{ Settings.x }}` 和
    `asset("a.css")`。`as_jinja` 只桥这两处——它们是一个“只读一个值”的注入的
    全部内容。`{{ if }}`/`{{ range }}`/管道**没桥，也不该桥**：解析时带着引擎
    自己的句子失败，比一个半懂的 translator 静默译错强一个量级。
    **判断标准**：这个语法在两个引擎里是不是同一种东西？是则桥，否则响。
214. **[S57] 地址是约定，路径拼法是约定的实现**：`asset "probe.js"` 在 Go 侧是
    `plugins/<id>/probe.js`，**没有 `assets/` 那一段**（`path.Join(plugin.Dir, id, name)`）。
    直觉写出来的 `plugins/<id>/assets/<name>` 在 Rust 侧自洽、在 Go 侧指向空气，
    而页面上只表现为“图不显示”。**写一个路径之前，去读对方的 `path.Join`**——
    与铁律 #205（文件名是约定）同源，但这条错在**目录深度**。
215. **[S57] 对拍要剥掉不共有的层**：两个引擎的主题语法不同（D287），整个页面永远
    不会逐字节同。所以 `inj-cmp.ps1` 比的不是页，是**注入的那几行**——
    “有插件”与“没有插件”之间的那部分字节。这是可做到的，也是需要证明的那件事。
    推论：`same=0 diff=3` 两种读法都合规，看你想证明什么。**先写清楚要证明的
    那句话，再选比什么。** 本次还靠它抓到一个真 bug：404 页一边注入、一边没注（D296）。
216. **[S57] 枚举缺一维时，缺的那一维永远是静默的**：`plugin::Injection` 最初只有
    `html`，没有 `at`。Go 对缺失 `at` 报 `inject 1: at is "", want head or body`，
    Rust 侧无从报——因为它不存这个字段。**一个字段不存在时，它的缺失也不会是一个
    错误。** 补字段时同时补的是**所有能让它说话的地方**：`validate` 的句子、
    单测、以及探针 fixture（`at: head`）。
217. **[S59] 一条绿的 spec 不能替一个没写的 spec 说话**：`web/e2e/` 里没有任何 spec 碰
     `/themes` 或 `/plugins`，所以 S58 那两页还在 501 时 e2e 依然是 20/21 绿。e2e 的覆盖面是
     “被测过的那几条路”，不是“studio 能看见的所有页”。补位的是另一类判据：`api-cover.ps1`
     （是不是 501）与 `theme-plugin-json-cmp.ps1`（两个引擎的同一份 JSON）。
     **绿了一整套测试之后要问的是“它没盖住什么”，不是“还差什么没绿”。**（§7-150）
218. **[S59] 差异要先归到一个对象上，再谈数量**：主题/插件的 12 条 JSON 对拍是 8 同 4 异，
     而那 4 条全出自**同一个 Go 模板主题** `paper`——它在本引擎里 `problem` 非空、i18n 包不读，
     于是 `screenshot` 空、`schema` 换成 `values`、标题回落到清单原文。换成 `default` 就是
     **12/12**。同一把尺子量两次得出两个数，不是数字骗人，是**尺子换了对象**。
     所以“8/12”这句话本身不完整，完整的是“8/12，异的那 4 条是一个已知不可画的比喻”。（§7-146）
219. **[S60] 一个共用句柄的注册表会把“只读”变成整个进程的旗标**：Turso 每进程每文件一个 `Database`，
     `lookup_in_registry` 把已经打开的那个对象交给下一次 open，**不管它要什么旗标**。所以“读永远
     `read_only(true)`”在 `--impl=rust` 下会让本进程自己的写开拿到只读对象，答 `database is readonly`，
     那一趟 reconcile 整段丢。**旗标不是一次查询的属性，是这个进程对这个文件的身份。**
     写之前先问：这个文件是不是我写的？是就别用只读开（`ReadModel::new(path, writes)`，D303、§7-152）。
220. **[S60] “把子进程起起来”和“子进程能答”是两件事**：`--impl=rust` 的交接要传下去的
     不只是 `--write`，还有 `--admin`——父进程路由的 API，子进程得挂上同一套。少了它，父进程
     转发、子进程拿站点自己的 404 页回答，看起来像“页面丢了”，其实是**旗标没传**（D305、§7-153）。
221. **[S60] 压缩过的字节不能被当成“还没压缩的”再编辑**：先协商压缩、再往流尾追加脚本、再摘掉
     `Content-Encoding`，结果是“一段 gzip + 一段明文”，而且**读的人从未被告知**。Go 的规则在
     `writePage`（`server.go:883`）：开着重载就注入且**不压缩**，关着重载才协商。**“把压缩的名字
     摘掉”不是解压**——它只让一个已经坏掉的字节序列不可诊断。修法是把“会不会被编辑”写进类型
     （`render::Sent::{Negotiated, AsIs}`）并在出口断言（D304、§7-154）。
222. **[S60] 搬完一条路由，指向它的测试就过期了**：`TestTheRustApiIsServedByAChildProcess` 从
     写下（11-24 17:49）到 `/api/v1/site` 答 200（11-24 21:37）只隔四小时，而断言留了四天。
     **一条绿的测试不能替你说明它验的是哪一版代码**：交接测试的证人必须是**仍然 501 的那条
     路由**，每搬一条换一条（D306、§7-155）。
223. **[S62] 新功能复用旧功能时，旧功能里没被断言过的分歧会顺着新功能跑出去**：导出先构建再打包，
     而构建在 Rust 上**不查 id 归属**（Go 查）。于是“两个文件用同一个 id”这个从 S21 就存在的分歧，
     在 S62 变成了“导出按钮会给人一个索引会拒绝的站”。搬一条新路之前先用它把旧路的断言跑一遍；
     **一个迟早要被别的子系统调用的函数，现在就得有它自己的判据**（D313、§5.57）。
224. **[S62] 文件开头的 BOM 是签名，不是字符，而 `serde_yaml` 把它读成文档边界**：一个带 BOM、
     有 ≥2 个顶层键的 YAML 在 Go 上正常、在 Rust 上报 `deserializing from YAML containing more than
     one document is not supported`——于是“同一个项目两边都能建”这件事只在**单键文件**上成立过。
     从磁盘读 YAML/JSON 的每个入口都要过一次 `strip_bom`；不要在每个调用点重写 `strip_prefix('\u{feff}')`
     （D314、§7-158）。
225. **[S63] 两条写面做同一件事时，规则要抽出来而不是抄一遍**：`POST /themes` 与马上要做的
     `POST /plugins` 都要“把一包文件写进项目、跟着改 `kite.lock`、删的时候一起删”，且它们的
     拒绝句子经 API 到达客户端（`content: invalid: …` / `content: not found: …`）。写成两个 handler
     就是两套规则、两套句子，漂移只会出现在其中一边。`package::put`/`package::remove` 是那一半，
     `Refusal` 是它的三个状态（400/404/500）。**抽的是规则，不是文案**（D316、§5.58）。
226. **[S64] 成对的检查要按“先问什么、后问什么”验，而不是各验各的**：origin 与会话两道门
     各自都能“工作”，但只有 origin 在会话**之前**，它才能拦住“带合法 cookie 的跨站请求”。
     验门要验“先问什么、后问什么”（D322、§5.59）。
227. **[S65] 一个对象没有自己的记录时，它的“版本”必须盖住整个集合**：词只是每个条目
     front matter 里的一串字（D3），所以它的 ETag 是 `sha256(排序后的 "id revision" 行)`——
     任何一个条目变了、或集合多一个少一个，都是另一个版本。若只盖住一行，
     “另一个条目也携带着这个词”的那种改动就不会被发现（D324、§5.60）。
228. **[S65] 一个从文件作答的接口，必须算出索引一秒钟后会写下的那个字符串**：
     `--impl=rust` 时子进程不拥有索引（`--omit-index`），所以词条改完的答复从**刚写下的文件**里投影；
     而 `excerpt` 与 `modified_at` 必须与索引下一轮 reconcile 写的那个一模一样，否则“改完马上读”
     会看到两个不同的值，而两个都“看起来是对的”。`excerpt_of` 只写一遍（D326、§5.60）。
229. **[S66] 一份规则写 N 遍，漂移的只会是那唯一没有证人的一份**：`kite_site::term::slug`、
     `db::term_slug`、`render::site.rs::term_slug` 三份都只折 ASCII（对的），而 `kite-index::write.rs` 那份
     用了 `to_lowercase()`（Unicode 折叠，`ÉTÉ` → `été`，Go 写 `ÉtÉ`）——它能活到今天，是因为
     `internal/index` 的两条对拍都在**读 Go 写的库**，`kite-index write` 从没被调用过。
     **读的对拍不覆盖写**；补写侧对拍时，语料里必须有一个“两侧答案会不同”的字符（D328、§5.61）。
230. **[S66] 一个“缓存”的相等不止是行，还有它记住的那份提交**：写侧对拍比整个 dump，
     `meta` 表里的 `git_head` 与 `schema_version` 一样是 read model 的一部分。只比 `contents`/`terms`/`files`
     会漏掉“本侧根本没记 head”这一整类分歧；而 `git diff prev..head` 说变了的文件必须重读，
     因为一次 checkout 可以把文件换成**同尺寸、同 mtime**的字节（D329、§5.61）。
231. **[S67] 一条验证顺序有依赖的证据，只能在依赖满足之后才写**：`POST /site/pin` 的答案取决于
     “二进制叫哪个 release”与“下载地址指向哪”，而地址由版本决定；测试里先起子进程（它继承**启动那一刻**
     的环境）再改地址，等于让子进程带着旧环境去问新问题——之后再多的断言也只是在解释一个错前提。
     这类测试的形状固定为：**先问二进制，再定地址，最后起 pair**。当你想加一条“补救断言”时，
     先删掉它看测试还行不行；行就说明顺序对了（§5.62）。
232. **[S67] “改回来就变绿”必须包含一次强制重编**：`Copy-Item` 恢复一个 `.rs`，size 与 mtime 都保持
     原样时 cargo 不重编——0.68s 的 `Finished` 与仍然红的用例，看起来像“变异没被撤销”。
     变异测试的恢复步骤是：拷回 → **改 mtime** → 重编 → 跑；否则你得到的是“同一个变异跑了两遍”，
     而那句“恢复后转绿”没有证人（§5.62）。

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
      build.rs               把 web/dist 的文件表生成成 include_bytes!（编译期嵌入，与 go:embed 同理）
      src/main.rs            clap 骨架，无子命令时打印 help 并退出 0（与 cobra 一致）
      src/version.rs         `kite version`，文本与 JSON 两种形态
      src/build.rs           `kite build`：读站 → 拒 problems → 暂存目录换入 → 整片目录（S41）
      src/new.rs             `kite new <kind> <title>`：settle 名字 → ULID → 写一份新内容（S42）
      src/doctor.rs          `kite doctor [--fix-ids]`：扫描报告 + 补身份 + 锁/包/包装器体检（S42）
      src/published.rs       已发布的站：`Published{root,out,prefix,style,files}`、后台重建循环（debounce 250ms + `next_due`）、URL → 文件（S43–S45）
      src/serve.rs           `kite serve --addr --port --write --exit-with-stdin`，握手那行 `serving http://…`；非本机地址一律拒（签不出登录就不该开窗）；启动后台重建器
      src/web.rs             admin：SPA fallback、assets 永久缓存、index.html 不缓存、无 admin 时 501
      src/api.rs             `/api/v1` 的路由表（与 Go `routes()` 一一对应）；未命中 404、动词不对 405、未搬 501；路径参数先解码
      src/contents.rs        `GET /contents` 与 `/contents/{id}`：State（项目 + 索引 + writable + account）、投影、三种 400 形状、500 兜底
      src/draft.rs           写路径的请求体：Go 键序的 `Draft` 解码器（逐字拒绝句式）+ `published_at` 自己的 RFC3339 读法
      src/create.rs          `POST /contents`：settle（typed slug/重名后缀）→ ULID → `codec::encode_new` → 原子写 → 读回文件 → 201
      src/wordcount.rs       `POST /wordcount`：一份未落盘的草稿有多少词（skim 数正文，D66/§7-48）
      src/preview.rs         `POST /preview`：把草稿当一页画出来（`Site::preview` + `Theme::draw` 的候选链，D174–D176）
      src/query.rs           列表的 17 个参数、排序/状态解析、limit 钳制、游标编解码
      src/project.rs         项目快照 + `Live`：kite.yaml / theme.yaml 的字节变了就重读，别的请求只花两次读文件；`find_root`/`open_root`（向上找、带 `kite init` 建议）
      src/publish/           publish/ 目录模块：`state`（六步递进）/ `plan`（看）/ `apply`（做）/ `remote`（推与重放）/ `wire`（请求体与三种 409）/ `git`（runner）；`GET /publish`、`POST /publish`、`/publish/push`（`deployed` 恒 not_applicable，§7-65）
      src/db.rs              read model 的 SQL：get / terms / terms_for / list / count / count_kind / count_terms、where/order/cursor 子句
      src/wire.rs            与 `internal/api/wire.go` 同形的 DTO（buffer/列表/站点/setup）+ Go 风格 JSON 转义
      src/release.rs         这个站点用哪个 Kite 构建：kite.lock 的 pin、kitew 脚本、deploy.yml、版本号规则
      src/site.rs            `GET /site`：每 kind 计数、store×runtime、writable、problems
      src/setup.rs           `GET /setup`：本实现恒「不需要首跑」
      src/auth.rs            账号与它签的会话：`.kite/secrets/account.json` 或 `KITE_ADMIN_*`、argon2id PHC 形状、HMAC 验签、`GET /auth/session`
      src/account.rs         `GET /account` 的菜单、资料与头像的读写（含 `ServeContent` 的整套条件答案，D133）
      src/sessions.rs        `POST /auth/login|logout`：铸或丢 cookie（D117）
      src/multipart.rs       手写 multipart（D132）：只认浏览器形状、整包限界、part 必须有 `filename`
      src/media.rs           `GET /contents/{id}/media` 与两条上传（§5.19 / §5.23）
      src/apps/              `/apps` 目录模块：`sign`（minisign）/ `client`（索引）/ `install`（zip）/ `handlers`
      src/trash.rs           `DELETE /contents/{id}` 与 `POST …/restore`（同一个函数，D106）
      src/taxonomies.rs      `GET /taxonomies`：名字来自 registry、`terms` 是 distinct slug 的个数、URL 与词页同一套前缀
      src/content_types.rs   `GET /content-types`：注册表 + 主题 layouts + 站点自己的“未分类”词
      src/themes.rs          `GET /themes`、`/themes/{name}`、`/themes/{name}/screenshot`：列表、详情（schema/values/stored/layouts）、字节与 ETag；坏主题照样占一行、带 `problem`（S59）
      src/plugins.rs         `GET /plugins`、`/plugins/{id}`：装了哪些、开没开、注入在哪、为什么不能用（S59）
      src/packs.rs           主题/插件的 `i18n/*.yaml`，给 studio 读的那一半：语言 → 去地区 → 同前缀按名字（D300/S59）
      src/themecmd.rs        `kite theme list|use|remove`，与 `GET /themes` 共用 `themes::info`：命令行与 studio 不说两套话
      src/render/            站点渲染（S36）：`site`（页面形状与路由）/ `markdown`（comrak + 改写回 Go 的形态）/ `theme`（minijinja 环境 + Go 的转义表）/ `i18n`（词表合并）/ `time`（Go 布局）/ `highlight`（syntect → chroma 类名）
      themes/default/        内嵌默认主题：base/home/list/taxonomy/term/404 + `page/{single,links}.html` + partials + i18n/*.yaml + style.css（build.rs 生成文件表、include_str!）
      src/theme.rs           读一个主题的描述符（`theme.yaml`）：内嵌默认主题共用仓库那一份，别的不回落
      src/settings.rs        `GET /settings`：站点自己的设置、主题声明的表单、解析后的取值、菜单、可写路径、ETag
      tests/version.rs       把输出形状钉死
    kite-index/             读 read model（turso）
      src/lib.rs             Index / Table / Column / Cell，SCHEMA = include_str!(内部那条 schema.sql)
      src/dump.rs            规范化文本 dump（格式见 RETRO S3）+ 单元测试
      src/verify.rs          该不该重读的判断（RACY_WINDOW_NS 与 Go 的 racyWindow 必须一样）
      src/main.rs            `kite-index dump <db>`（clap；开发工具，不是产品面）
    kite-site/              读一个项目（kite.yaml 起步）
      src/config.rs          kite.yaml → 结构体：默认值 → 文件 → 环境 → normalize → validate
      src/schema.rs          字段 schema：14 种字段类型、校验规则、coding 形状（= internal/schema）
      src/types.rs           内建 post/page + 声明出来的 kind
      src/dump.rs            `kite-site-config v2` 文本（与 internal/config 的 dump 逐字节可比）
      src/yaml.rs            保形 YAML 编辑器（kite.yaml 与 front matter 共用；S20）
      src/paths.rs           slug/locator/source path：一块内容在磁盘上叫什么（= internal/store/file/paths.go）
      src/codec.rs           写一份 item 的 front matter：Go 的键序、两层引号、meta 键序（= internal/store/file/codec.go）
      src/time.rs            时间的文本与数学：RFC3339 写/读、小数秒、civil 日期
      src/skim.rs            markdown.Skim 的 Rust 读法：块/内联分派、词数、摘录、图（§5.15）
      src/entities.rs        HTML5 实体表（生成物，2124 条）+ lookup；生成器在 Go 侧
      src/main.rs            `kite-site config <root>` / `kite-site skim`（开发工具，不是产品面）
internal/cli/parity_test.go  对拍开关：KITE_GO_BIN + KITE_RUST_BIN
internal/index/dump_parity_test.go  对拍开关：KITE_RUST_INDEX_BIN
internal/config/config_parity_test.go  对拍开关：KITE_RUST_SITE_BIN（含“两边都不收”的表）
web/admin_parity_test.go    同样两个开关：逐路径比 admin（`make parity-web` 会先放一份假 dist 再比）
internal/serve/impl.go      StartImpl：起 Rust 子进程、握手、stdin 管道、回收
internal/serve/impl_parity_test.go  进程内比：flag 除了换人答 API 什么都不改 / 501 带请求原文 / 门还是 Go 的
internal/render/markdown/entities_generate_test.go  生成 `kite-site/src/entities.rs`（KITE_WRITE_ENTITIES=1）
internal/render/markdown/skim_parity_test.go        KITE_RUST_SITE_BIN：59 条语料逐格对拍 Skim
internal/serve/wordcount_parity_test.go          KITE_RUST_BIN：/wordcount 的整份回答（正文语料 + 拒绝）
internal/serve/create_parity_test.go             KITE_RUST_BIN：16 条创建 + 7 条拒绝 + 只读，比答案也比落盘文件（§5.17）
internal/serve/account_write_parity_test.go      KITE_RUST_BIN：资料与头像的写面，比答案也比落盘文件（§5.29）
internal/serve/github_parity_test.go             KITE_RUST_BIN：`/github` 的读与忘，含十二种远端地址（§5.30）
internal/cli/impl_e2e_test.go       真进程比：两个 `kite serve` 各占一个端口
docs/rust/                   本文 + RETRO.md + reference/
docs/design/rust-port.md     计划（v2）
```

`crates/kite-core` 与 `crates/kite-cli` 的切法沿用 kiters，不要为"Rust 味"重画。

---

## 5. 下一步（按顺序，别跳）

**N1 —— 已拍板（11-24）：help 不算契约。**
parity 的比对范围 =「stdout 结构化输出 + stderr + 退出码」；help / usage 只要求退出码 0、首行含 `Usage`。
不要再为对齐 cobra 的空白和换行花时间，那只是在写一个假的 cobra。

**N2（R2）：read model —— 用 `turso`，不用 `rusqlite`。**
双向文件级兼容已实测成立（RETRO S2 四个实验）。三步走：

- ✅ **切片 1（已完成）：只读一致。** `crates/kite-index` 用
  `include_str!("../../../../internal/index/schema.sql")` 吃同一份 schema（不是抄一份）；
  `kite-index dump <db>` 出规范化文本；`internal/index/dump_parity_test.go` 拿它和 Go 侧的 dump
  逐字节比。`make parity` 同时跑它和 `kite version`。dump 格式与选择理由见 RETRO S3。
- 🟡 **切片 2（部分完成）：该不该重读。** `kite-index verify <root>` 只看 `files` 行 + stat，
  说每行是 `current` / `size` / `mtime` / `racy` / `missing`；
  `internal/index/verify_parity_test.go` 拿它和 Go 真实重读的集合比（看到 `indexed_at_ns` 动了的行）。
  五步全部一致，且把 `RACY_WINDOW_NS` 改坏会红（RETRO S5）。
  **剩下的是写：**`upsert`/`deleteByPath`/`savepoint`/`indexed_at_ns` 落库。
  已知事实：`content_sha256` 存了但**不参与跳过判断**（S5）。
- ⬜ **切片 3：真正的 indexer。** 需要 front matter 解析（TOML 有 `toml_edit`，YAML 没有等价物），
  这是 R2 里唯一可能失控的地方，开工前单独评估。

不要顺手「修好」孤儿行（RETRO S2 实验 4）：Go 不删，Rust 也不许删。

**N2.5（已提前完成，用户要求“纯 Rust UI 一样就行”）：admin 由 Rust 发。**
`kite serve --addr --port` 把**同一份 `web/dist`** 嵌进 Rust 二进制（`build.rs` 生成文件表），
路由规则与 `web/embed.go` 一致，`web/admin_parity_test.go` 拿真实 HTTP 逐路径比
状态码 / Location / Cache-Control / Content-Type / 正文字节（RETRO S6）。
现在卡在 API：admin 的每个按钮都打 `/api/v1/…`，那边还是 404。**“UI 一样”真正的门槛在那里。**

**N3（R4 前置）—— 已完成（S7）：`--impl` 骨架。**
`kite serve --impl=rust --rust-bin=<path>` 把 `/api/v1/…` 整体交给一个自己启动的 Rust 子进程，其余照旧：
Go 仍是前门（会话、来源校验、错误形状都在它手里），Rust 现在能答的是「这条路由还没搬」——
501 + `not ported yet: <METHOD> <PATH>`，把请求原文写进正文，正是这一点证明动词和路径穿过代理没变形（RETRO S7）。
**注意 Go 的 mux 会先拦下 404/405**，所以 Rust 那两个分支从浏览器视角暂时是死代码；
它们不是给今天的 Go 用的，是给 Rust 当前门那天用的。

**N3.5 —— 端点搬不动，所以先搬项目。已完成第一步（S9）：`kite-site config`。**

S7 之后打算搬 `GET /site` + `/settings` + `/contents` 一族出去。读代码后发现这条路走不通：
`internal/api/source.go` 的 `View` 是**一整个项目快照**（config、`content.Registry`、`content.Reader`、
活动主题与它的 manifest、插件、lock、apps 客户端、publisher，以及 `Preview`/`WordCount`/`Export` 三个闭包）。
65 条路由里**没有一条**只依赖请求本身：连看起来最纯的 `POST /wordcount` 都要 `view.WordCount`（背后是整条渲染管线），
`GET /site` 要 config + resolver，`GET /settings` 还要主题 manifest 自己声明的 schema。

结论（D18）：**read model 先，端点后。** 顺序按“能对拍的最小完整切片”切：

- ✅ **第一步（S9）：`kite-site config <root>`。** `kite.yaml` 的**生效值**：默认值（含没写的那些）→
  文件 → `KITE_*` 环境覆盖 → normalize → validate，输出 `kite-site-config v1` 的排序文本。
  `internal/config/config_parity_test.go` 用 `config.Load` 的真实结果逐字节对拍，另有一张
  “Go 不收的 Rust 也不许收”的表（17 个案例）。**故意不比**：`content.types[].fields`（那是 schema，
  得先约定 schema 的编码）和三项校验（`apps.key` 要 minisign、`defaultCategory` 要 slugger、
  `site.timezone` 要 tzdata）——见 `config.rs` 的 `KNOWN_GAPS`，它们只会**多拒绝**一个配置，
  不会让一个被接受的配置 dump 出别的字节。
  为什么浮点只打 `f*`：浮点的文字是 `strconv.FormatFloat` 的，Rust 侧要么重写 strconv，要么不比数字。
- ✅ **第二步上半（S10）：`kite-site items <root>`。** 内容树逐件读出来——kind/locator/path/id/slug/title/
  status/locale/revision/时间/taxonomies/meta/正文长度，输出 `kite-site-items v1` 的排序文本；
  `internal/store/file/items_parity_test.go` 拿它和**真实的 `file.Scanner.Scan()` 结果**逐行比（不是为测试另写一个读文件的人），
  四组现场：`kite init` 刚写出的站、「一个 hugo 站被打开的那天」（`draft`/`date`/`lastmod`/`_index.md`/
  bundle 里的图片/CRLF/BOM/`...` 收尾/没有 front matter/scalar taxonomy/嵌套 meta）、声明了自有 kind 的站、
  一个读不出 front matter 的文件。**故意不比**：YAML 里裸写的日期（`date: 2019-05-06`）若落在 `meta` 里，
  Go 的 yaml.v3 已把它变成 `time.Time`，Rust 只看到文本——dock 上分别打 `t<unix>` 与 `s"…"`，
  目前没有 fixture 踩它，是**已知未覆盖的一格**。TOML front matter 是 **Rust 侧明确拒绝**（`frontmatter.rs` 直接报错），
  不是忘了做；理由与下一步见 RETRO S10。
- 🟡 **第二步下半（S17 完成一半）：`content.types[].fields` 能读了。** `kite-site/src/schema.rs` 整套
  （decode / encode / validate）+ dump 升 v2 把它渲染进去——S9 故意跳过的那格已销账。**写**（`content.Writer`）仍未开工；
  TOML front matter（`+++`）在 Go 侧是支持的，`toml_edit` 能保注释地改写——这是真正需要它的地方。
- ✅ **第三步第一条（S12）：`GET /api/v1/contents/{id}`。** 见 §5.6。索引库用 turso 异步读，
  答案与 Go 逐字节相同（`internal/serve/contents_parity_test.go`）。
- ✅ **第三步第二条（S13）：`GET /api/v1/contents` 列表。** 见 §5.7。过滤/排序/游标/taxonomy 一整条 SQL，
  连 7 种拒绝一起对拍（`contents_list_parity_test.go`），且 Go 的游标能接住 Rust 的页。
- ✅ **第三步第三条（S14）：`GET /api/v1/site` 与 `GET /api/v1/setup`。** 见 §5.8。两扇串着的门：
  `/site`（标题/版本/`writable`/每 kind 计数 + `kite.lock`、`kitew`、`deploy.yml` 的记账）与 `/setup`（恒「不需首跑」，
  因为本实现没有账号、`serve` 也拒绝非本机地址）。顺带修了两个真差异：路径参数先解码、错误正文也走 Go 的转义。
- ✅ **第三步第四条（S15）：`GET /api/v1/auth/session`。** 见 §5.9。第三扇门，也是第一条**答案关于调用方**的路由：
  验 `kite_session` 的 HMAC、`k1.<body>.<sig>`、claims `{u,x}`、过期与账号绑定；账号来自 `.kite/secrets/account.json`
  或 `KITE_ADMIN_*`。三个只能靠对拍才看得见的东西：`expires_at` 是**本地时区**、session key 必须把**密码哈希**也系进去、
  `required` 不是常量。e2e 从 18 红到 **16 红/2 绿**。
- ✅ **第三步第五条（S16）：`GET /api/v1/taxonomies`。** 见 §5.10。名字从 registry 来（声明了但没人用的也列、`terms:0`），
  数字从索引来（**distinct slug**，不是行数），URL 走与条目同一个 `finish`（base path / locale / urlStyle，`TermSlug` 折叠）。
  五条读里最小的一条，也是唯一不需要主题、不需要 schema 的一条。
- ✅ **第三步第六条（S17）：`GET /api/v1/content-types`。** 见 §5.11。五条里最重的一条：
  补上了 `content.types[].fields` 的编码（`kite-site/src/schema.rs`，dump 升 v2）与主题 layouts（`kite-cli/src/theme.rs`）。
  e2e **16 红 / 2 绿 → 15 红 / 3 绿**，转绿的是 `editor.spec.ts:153`（编辑器读类型才能画表单，但不写盘）。
  **下一片是 `/settings`**：主题 manifest 自己声明的 schema，`theme.rs` 已经铺了一半路；之后 `/account`（keeper）→ `/publish`（Publisher/git）。
  再之后：写路径（`PUT/POST/DELETE /contents`）→ `/auth/login` 与 `POST /setup`（那时才需要重新评估 D29 与 D36）→ `/preview` → 媒体。

**剩下 501 的全量清单**（S17 的 trace 里数出来的，比手写目录可靠）：`/settings`、`/account`、`/publish`、
`/taxonomies/{t}/terms`（词的详情）、`/wordcount`、`/contents` 的 POST/DELETE、`/contents/{id}` 的 PUT、
`/contents/{id}/media`。前五条是“读也还没搬”，后三条是“写路径”。

**第四步（开工前已调查，S10 末尾）：把“内容读模型”搬成能查的。**
上面三步都是“把项目读出来”，下面每一族端点要的是“把索引库查出来”。具体门槛：

- Go 侧的读取面是 `internal/reader/reader.go`（579 行，`Get`/`GetMany`/`GetBySlug`/`Query`/`Count`/`CountTerms`/`Caps`），
  加上 `internal/content/query.go` 的 `Query`（Kinds/Statuses/Locales/IDs/PublicAt/TermsAny/TermsAll/
  Published/Updated/Text/IncludeDeleted/DeletedOnly/Sort/Cursor/Limit）与 `Cursor`——这是下一页必须整块拿下的东西。
- 三件需要先拍的事（不然搬出来只是“看着像”）：
  1. ~~**cursor 兼容**~~ → **已拍（S13）**：同一份 `{"v":[...]}` + raw URL base64，
     `TestTheRustApiContinuesAGoCursor` 用 Go 的游标问 Rust 的第二页、第三页。
  2. ~~**term 匹配**~~ → **已拍（S13）**：走 `TermSlug`（ASCII 折小写、空格/斜杠/制表符 → 一个 `-`、trim `-`），
     而 `Slugify` 是另一套（它还要处理 unicode/URL 段）。
  3. ~~**`Text` 搜索**~~ → **已拍（S13）**：SQL `LIKE %q%` 对 `title/excerpt/body`，不是 FTS5。
- 端点侧的两个额外依赖（别在第四步才撞上）：`GET /site` 的 `kite` 字段走 `kitew.Release` + `kite.lock`
  + wrapper + `latest`，`problems` 来自 `site.Open` 的扫描；`GET /settings` 还要主题 manifest 自己声明的 schema。
  → **S14 已把前一小半做完**：`kitew`/`lock`/`deploy.yml` 都有了实现与对拍（`release.rs`，§5.8）；
  `problems` 与 `latest` **故意留空**（D31）。`GET /settings` 仍未动，它要主题 manifest 的 schema（R5）。

**N4**：`spec/golden/` 落地（生成器在 Go 侧，`make golden`），把 `kite build` 的产物与 `sqlite3 .dump` 一并纳入。**必须早于 R5**。

---

## 5.5 S11：真 admin 在本机跑起来了，浏览器 E2E 有了

这一节记的是「后台真的能用」，不是「路由存在」。

**装出来的东西（都在 D 盘）**：Node `v26.13.1` 解压到 `D:\nodejs\node-v26.13.1-win-x64`（无安装器，PATH 前插），
`npm i -g pnpm@10` → `D:\rust\cargo` 之外的全局面；`pnpm install --frozen-lockfile` + `pnpm build` 出 `web/dist`（126 个文件）。
镜像走 `registry.npmmirror.com`（本机直连 npmjs 慢）。Playwright 的 chromium 下到 `%LOCALAPPDATA%\ms-playwright`。

**两个二进制都嵌进了真 dist**：Go `go build -o bin/kite.exe ./cmd/kite`（49 MB）与 Rust `cargo build -p kite-cli`（`build.rs` 自动重跑）。
`web/admin_parity_test.go` 仍绿，但现在比的是真 dist 的形状，不是假 `app-abc123.js`。

**手动 E2E（真浏览器，指针、键盘、粘贴都是真的）**：
1. `kite auth set-password --stdin` → `kite serve --admin --write`（注意：`serve` 的 `--admin` 默认 **false**，只有 `kite run` 默认 true）。
2. Chromium 打开 `/admin/` → 登录（argon2id）→ 仪表盘。
3. 写文章 → 保存 → 磁盘上出现 `content/posts/rust-takes-the-wheel/index.md`（232 字节，front matter 带 id/slug/status/created_at/categories），
   `kite list` 里立刻有它（status=draft），索引库里有这一行。
4. 打开已发布的 `A real post`，在编辑器里写一句、保存 → 文件正文变了、`Revision` 变了、`WordCount` 10、`ModifiedAt` 刷新，
   `curl /posts/a-real-post/` **200**，正文里有那句话。

**仓库自带的浏览器套件**（`web/e2e`，11 个 spec）：`KITE_BIN=bin/kite.exe pnpm e2e` → **14 passed / 4 failed**。
四个红与本机环境有关，不是迁移引入：`publish.spec.ts` 的 git hook 用例（Windows 上没有可执行的 hook）、
`editor.spec.ts` 两个（新文章落盘、磁盘冲突）、`apps.spec.ts` 一个（插件更新跨站）。**别把它们记成迁移的债**，
要追就先在 `main` 上追。

**新加的开关**：`web/e2e/site.ts` 认 `KITE_SERVE_IMPL`（+`KITE_RUST_BIN`），`make e2e-rust` 用同一套 spec 打 Rust。
今天它是**红在起跑线上**：套件启动时先 `GET /api/v1/contents/<自己站的 id>` 确认“这是我这台服务器”，
而 Rust 对这条回 501，于是 `kite serve never answered`。这就是 N3.5 第三步的验收门：什么时候 `make e2e-rust` 绿，
什么时候后台的读写才真的换了人。

---

## 5.6 S12：`GET /contents/{id}` 由 Rust 答，字节与 Go 相同

这一片是「纯 Rust + Turso 异步」的第一滴血：Rust 有真正的一条读路由了，且它读的是**Go 写的那份索引**。

**做了什么**

- `rust/crates/kite-cli/src/db.rs`：用 `turso::Builder::new_local` 打开 `.kite/cache/index.db`。
  列名与 `internal/reader` 的 `selectColumns` **同序同拼写**（`SELECT *` 会让索引器加一列时把值悄悄读进错的字段）。
- `project.rs`：`Config::load` + `types::kinds` → `url::Resolver`，整个 `kite serve` 生命周期只读一次（每次请求重读
  kite.yaml 会让两个调用方在保存的瞬间看到两个项目）。
- `url.rs`（上一轮末尾写的）：Go URL resolver 的 Rust 版——路由模板、base path、locale 前缀、
  `.html`/目录风格、逐段转义（`中文` 保留、`..` → `%2E%2E`）。**这是 `/posts/a-real-post/` 这种 URL 的来源。**
- `wire.rs`：`Summary`/`Item` 的形状 = `internal/api/wire.go` 的形状（字段名、顺序、omitempty）。
- `contents.rs`：`GET /api/v1/contents/{id}` → 读行 → 读 terms → 投影 → JSON + `ETag: "<revision>"`。
- `api.rs`：路由表之外多一个 `verdict()`（404 / 405 / 存在三态），再一层「这条搬了没有」的分发。
  两件事分开的好处：路由表是 API 的表面，**不是**实现的进度；一条路由排队时仍然诚实回 501。

**对拍方法**：`internal/serve/contents_parity_test.go` 起两套服务器（同一项目、同一个 Go 索引器写的库），
逐个 id 比 status / `Content-Type` / `Cache-Control` / `ETag` / `Content-Length` / **正文字节**，外加一个不存在的 id。
四个 id 里三篇是 fixture、一篇是 `kite` 生成的真实文章；还断言 Go 那边真的回了 200 且正文非空——
否则「两个 404 相同」也会让测试绿。

**抓出来的三个真差异（都是测试先红）**

1. **单条不携带 `excerpt`**。`Reader.Query` 填 `Summary.Excerpt`（给列表用），`Content.Summarize()` 不填，
   所以 Go 的 `/contents/{id}` 从来没有 `excerpt` 这一格。Rust 一开始照 DB 老实给了——多了 72 字节。
2. **Unix 0 不是 1970，是「没有」**。`fromUnix(0)` 返回 `time.Time{}`，`omitzero` 把它整格省掉；
   而 `time.Unix(0,0)`（真 epoch）是另一个值、会被打出来。Rust 必须按「0 = 缺」翻译，否则 mock 出来的
   `created_at: 1970-01-01` 会出现在界面上，而作者会试着改它。
3. **`encoding/json` 会转义 `<` `>` `&`**（还有 U+2028/9），`serde_json` 不会。正文里有 HTML 时两边差字节。
   修法不是逐字段手转义，而是在序列化**之后**按字节替换——这三个字符在合法 JSON 里只可能出现在字符串内部。

**又一次被证明的旧账**：Rust 侧不读项目的时候 `kite serve` 能在任何目录起来；一旦要读项目，
所有把它当「一个会回 501 的空壳」用的测试地点都得先给它一个项目。`internal/serve` 的 helper 与
`web/admin_parity_test.go` 都因此改成了「在项目里起子进程」。这是**对的**：Go 的 `kite serve` 也不在项目外启动。

**浏览器套件（`make e2e-rust`）现在过了起跑线**：Rust 能回答 `GET /contents/{id}` 了，套件从
「never answered」推进到 18 failed（Go 侧是 14 passed / 4 failed）。18 条全部卡在还没搬的端点：
`/site`（每页都要）、`/contents` 列表（列表页、编辑器侧栏）、`/settings`、`PUT /contents/{id}`、`/taxonomies`、
`/preview`、媒体上传。**这 18 条就是下一片的待办清单，而且是按使用频率排的。**

**独立运行的安全事实**：Rust 的 `serve` 还没有认证/会话，它假设自己站在 Go 的门后面（`--impl=rust` 时确实是）。
所以今天**不能**把 Rust 的服务直接暴露出去——不是「不够完善」，是「没有门」。这条写进 §7。

## 5.7 S13：`GET /contents` 列表由 Rust 答——过滤、排序、游标、taxonomy

第二条路由，也是同一个读模型的另一半：一条查询里同时有过滤、排序、游标继续、taxonomy 聚合。
它比单条难的地方全是「一句 SQL 里藏着一条规则」。

**做了什么**

- `query.rs`（新）：`parse` + `normalize` + `Cursor`。
  - **17 个参数先登记再读**：`?stat=draft` 这种拼错的必须**拒**，因为静默忽略会回一页
    「看起来对、其实全错」的结果，而调用方无法察觉（这是 Go 侧原话，也是 API 的立场）。
  - 未知参数 → `badParam` 形状的 400（`invalid_request` + `field`）；
    排序字段不认识 / 状态不认识 / 游标长度和排序不匹配 → 400 `unsupported_query`（**没有** `field` 的另一种形状）。
    两种 400 形状不同，客户端就靠这个知道该改哪儿。
  - `sort` 解析保留 Go 的一个细节：`-` 前缀裁在 trim 之后，所以 `"- title"` 的字段名是 `" title"`（拒绝）。
  - `limit` 用 `i64::parse`（和 `strconv.Atoi` 一样接受 `+7`、拒 `7x`、拒空），0 → 默认 50，>500 → 500。
  - `include_deleted` / `deleted_only` 只认 `strconv.ParseBool` 的那 6+6 种拼写；
    `count` 则相反：**读不成布尔就等于没问**（Go 的 `wantsCount` 就是这样）。
- `db.rs` 加了另一半：`where_clause` / `order_clause` / `cursor_clause` / `list` / `count` / `terms_for`。
  - `where_clause(query, with_cursor)` 被 `list` 和 `count` 共用——这是 Go 的 `Count` 与 `Query` 共用
    `buildWhere` 的同一个理由：**总数不可能描述一个和它那些行不同的集合**。
  - 游标是字典序区间：`(a < ?a) OR (a = ?a AND b < ?b)`。它之所以不是 offset，是因为
    被编辑的集合上 offset 会既重复又漏行，而这个 API 只有游标、没有页码，选了就收不回。
  - taxonomy 一条查询取整页（`terms_for(ids)`），不是每行一次往返。
  - `Text`（`?q=`）是 **SQL LIKE**（`title/excerpt/body LIKE %q%`），不是 FTS5——这回答了 N3.5 三问里的第三问。
    好处：能逐字节对拍。代价：LIKE 只对 ASCII 折大小写，中文搜索是**子串**语义。
- `contents.rs::list`：`parse` → `normalize` → 游标长度检查 → `index.list` → `?count=true` 时再加一次 `index.count`。
- `api.rs`：`fail_field` 与 `fail` 分开（`field` 是 `omitempty` 的），`answer` 现在把 `uri.query()` 传下去。
- `wire.rs`：`List{items, next_cursor, has_more, total}`；`Summary.modified_at` 改由**源文件 mtime（纳秒）**填；
  `go_escape` 补了 `\b`/`\f`（见下）。

**对拍方法**：`internal/serve/contents_list_parity_test.go`

- 一张 36 条的查询表：默认/分页/每条一页/按标题/按更新时间/双键排序/`count`/kind/status/两个一起/全文搜索/
  搜不到/单个 term/`term_all`/两个 term 混用/无匹配 term/locale/id/发布时间区间/更新时间区间/只看回收站/含回收站/
  全部一次取，以及 **7 种拒绝**（拼错参数、坏排序、坏状态、坏 limit、坏 cursor、坏 term、坏时间、短 cursor、
  坏布尔、`count=yes`）。
- 每条都比 status / `Content-Type` / `Cache-Control` / `ETag` / `Content-Length` / **正文字节**；
  拒绝的那几条还要求 Go 的正文够长（一个不说明原因的 400 不该能过）。
- 另外一条专门测**游标双向兼容**：Go 发的游标拿去问 Rust（第二页、第三页都要对），
  因为「两个第一页相同」完全可以在游标其实是两套含义时也通过。

**抓出来的真差异**

1. **零时间的游标值是 `-62135596800`，不是 `0`**（测试先红）。`sort=-updated_at` 时 Go 的 `cursorFor` 用
   `s.UpdatedAt.Unix()`，而「没有这个时间」是零值 `time.Time`，它的 `Unix()` 是**公元 1 年**。
   数据库里存的是 0，两者看起来都像「没有」，但游标携带的是**排序比较过的那个值**（D25）。
   这不是笔误：`sortColumn` 是 `updated_at`（非 `COALESCE`），所以游标也必须拿同一列的值。
2. **`?q=` 与 term 的 slug 规则不是可选的**：`term=tags:go` 要能找到写着 `Go` 的文章。
   为此加了三条 `term` 大小写/连字符的用例，并把 `term_slug` 故意改坏做过一次反证（4 条子测试红）。
3. **`serde_json` 写 `\b`/`\f`，`encoding/json` 写 `\u0008`/`\u000c`**（S12 的 D23 只覆盖了 `<>&`）。
   这一片读 `wire.go` 时想到的，补了单测；今天的 fixture 里没有这两个字符，但正文是用户写的。
   修法还是「序列化之后按字节改写」，但要**成对读转义**，否则 `\\b`（反斜杠 + 字母 b）会被改坏。

**`/site` 才是浏览器套件真正的门**（新事实）

列表搬完后再跑 `make e2e-rust`，还是 18 红，但**红的理由变了**：列表页现在拿到的是 500 屏幕，
因为 studio 每页先问 `/api/v1/site`（站点标题、版本、`writable`、每 kind 计数），而它今天仍是 501。
所以那 18 条不是「18 个端点」，是「`/site` + 写路径」：搬完 `/site` 才会看到第二层真正的红。
这条修正了 S12 里「18 红按使用频率排」的读法：**排序单位是屏幕，不是请求**。

---

## 5.8 S14：`/site` 与 `/setup` —— 浏览器套件的前两扇门

写完了才发现它们是两扇门而不是两道路由：每一屏都先问 `/site`（标题、版本、`writable`、每 kind 计数），
`/site` 答了之后studio 接着问 `/setup`（这台服务器有没有主人）与 `/auth/session`（你是谁）。
**门是串起来的**，所以「搬完 `/site` 就好」是错的：红数一动不动。

**做了什么**

- `release.rs`（新）：`KiteRelease::of(root, version)` —— 站点用哪个 Kite 构建的那一格。
  - `running`：`kitew.Release(view.Version)` 的手写规则（非 `-dirty`、去掉前缀 `v`、三段数字、后缀 alnum/`.`）。
    Go 侧用正则，这里不用（D11），但 `internal/kitew` 的测试样本全部搬进了单测（`dev`/`v0.1.6-3-gabc1234`/`26200b0` 等）。
  - `wrapper`：`kitew` 与 `kitew.ps1` **都存在**（`exists()`，不是 `is_file()`——Go 用 `os.Stat`）。
  - `deploy`：读 `.github/workflows/deploy.yml`，正文里能搜到字节 `kitew` → `"kitew"`，否则 `"self"`，没文件 → 空。
  - `pinned`/`checksums`：读 `kite.lock`（YAML）。`lockfileVersion > 1` → 当「没有 pin」，因为答案是关于站点的，
    不该为一个可无的文件报错。
  - `latest`/`latest_url`/`container` 恒空：那是 Go 后台联网查 release 才有值的东西，Rust 不做这个检查（D31）。
- `db.rs::count_kind`：`Query{kinds:[kind]}` 走同一条 `where` → `count`。逐 kind 一条查询，不是一条 GROUP BY：
  让两个实现各自定义「一个 kind 有多少条」是不值得的优化（同形优于好看，D19）。
- `project.rs`：`Project` 开项目时把 `config::Config` 与 `types::kinds()` 读一次；counts 的顺序=kind 声明顺序。
- `site.rs`（新）`GET /site`：
  `runtime` 恒 `"serve"`（store×runtime 矩阵的格子，不关语言）；`problems` 恒空（reconcile 由 Go 跑，
  说「没有」而不是猜）；`writable` 来自 `State.writable`。
- **`--write` 从父进程下传**：Go 的 `StartImpl(ctx, bin, dir, writable, log)` 在参数里多一个 `--write`。
  理由不是方便：`writable` 是**部署的决定**，父进程是 Go 还是 Rust 不该让 studio 突然看不见编辑器。
- `setup.rs`（新）`GET /setup`：恒 `{"required":false}`。
  这不是占位：Go 只在「admin + 没账号 + **地址不是本机**」时开首跑流程（容器场景）；本二进制没有账号，
  所以它根本不可能在那个状态里——与此同时 `kite serve` 现在**拒绝非本机地址**（`reachable_from_elsewhere`，带单测），
  这就是同一条规则去掉那个窗口后的形状。
- `api::succeed`：序列化 → 一个 `\n` → `go_escape` → `Content-Type` + `no-store`，三处重复收成一个函数；
  `fail` 的正文也改走 `go_escape`（见下）。`contents::get` 的 `ETag` 改成往 `succeed` 的响应上插一格。

**对拍方法**

- `internal/serve/site_parity_test.go`：把答案的两半分着比。
  项目配置的一半（title/store/theme/counts）在同一个 handler 上直接比；版本记账的一半（pin、wrapper、deploy）
  **在运行中的服务器面前一个个把文件放进去再比**——因为这些都是每请求重读的事实，
  「启动时读一次」的实现会在第一个用例绿、后面全红。覆盖：无 lock / 有 pin 带 checksums / 有 pin 没 checksums /
  `lockfileVersion: 99` / 有 kitew 脚本 / deploy.yml 里没有 kitew（→`self`）/ 有 kitew（→`kitew`）。
- `TestTheRustApiSaysTheSiteIsWritableWhenItIs`：`--write` 的两边都开，比对 + 断言 Rust 自己那格 `writable:true`。
- `internal/serve/setup_parity_test.go`：两种部署（读写各一遍）比 `/setup`，并断言 Go 那侧正文**就是** `{"required":false}\n`——
  否则两边可能一起比的是另一种状态。
- 反证（照例先红后绿）：把 `writable` 写死 `false`、把 `deploy` 恒置空，两条对拍分别红在 `"writable":false` 与缺 `"deploy":"self"`。

**抓出来的真差异**（都不是 `/site` 本身，是它顺路暴露的）

1. **路径参数必须先解码再查**（`TestTheRustApiReadsAnEscapedIdAsTheGoSideDoes`，先红）：
   父进程用 `httputil.ReverseProxy` 转发，编码原样带给子进程，而 Go 的 `ServeMux` 交给 handler 的是**解过的值**。
   所以 `%301J8…` 在 Go 是 id `01J8…`（200），在 Rust 是「找不到 `%301J8…`」（404）。
   `capture` 现在做 percent-decode（`%2F` 是值里的斜杠，不是一个路径段）；这条对后面所有 `{name}` 路由都承重——
   媒体文件名里有空格是 e2e 明明测着的东西。
2. **错误正文也要按 Go 转义**（同上，第二红）：`content: not found: a&b` 在 Go 是 `a\u0026b`。
   正文里引用的是调用方发来的东西（id、字段名），所以「只有成功响应才需要转义」是错的。
3. 反证里发现的第三条（不是差异，是纪律）：`--write` 不传下去，`/site` 的 `writable` 就会说假话，
   而 studio 拿它决定要不要画编辑器。一个只读的子实现会把可写的站点说成只读。

**e2e 归因（第三次修正）**

搬完 `/site` + `/setup` 后仍是 **18 红**，也仍是 500 屏幕。这次不再靠猜：把 `test-results/*/trace.zip` 解开，
读里边的 `*.network`（HAR 快照），只看 `status >= 400` 的请求——S13 时是 `/site` 501，S14 时是 **`/auth/session` 501**。
所以门的顺序是：`/site` → `/setup` → `/auth/session` → 内容。下一片是**认证**，不是内容端点。
这也把 HANDOFF §7-13 那条「切走 `/api/v1` 之前先搬 auth」从计划变成了日程：不搬 auth，studio 连一屏都画不出来。

---

## 5.9 S15：`GET /auth/session` —— 第一扇会问「你是谁」的门

S14 的 trace 说下一道门是它，但它和前三片有本质区别：**答案关于调用方，不是关于项目**。同一个 URL 问两次
（带 cookie / 不带）会有两个答案，所以「只比一次」的对拍会把两件事都放过。

**做了什么**

- `auth.rs`（新，~600 行含 8 个单测）：
  - `Account { user, password(PHC 串), secret }`；`open(root)` 先看环境（`KITE_ADMIN_*`）、再看
    `.kite/secrets/account.json`，都没有 = `Ok(None)`（不是错）；版本 ≠ 1、不是 PHC、secret < 32 字节 = **启动失败**（D35）。
  - `session(token, now)`：`k1.<body>.<sig>` → 常数时间比签名（`subtle::ct_eq`，长度先判）→ base64url 解 → `Claims{u,x}`
    → `now >= x` 过期 → `u != user` 不是这个账号的会话。**claims 里只读 `u`/`x`**：Go 还发 `n`/`r`，本路由不用，
    serde 忽略未知字段（与 Go 的解码器同样容忍度）。
  - `session_key = HMAC(secret, "kite auth v1/session key:<user>:<phc>")`——把**密码哈希**也系进去。
    这不是装饰：服务端一张会话表都不存，改密码要能签出所有浏览器，只能让旧密钥自己失效。
  - `hash_of(password)`：手写 PHC 串（`$argon2id$v=19$m=65536,t=3,p=2$<salt>$<hash>`，RawStd base64）。
    它是凭据的形状，而且 session key 从这串派生，所以写得不一样两边的 cookie 就不通。
  - `parse_phc`：只查形状，与 Go 的 `parsePHC` 同一张通过表（含「两段 base64 都不能为空」）。
  - `get(state, headers)`：`wire::SessionInfo{ required, authenticated, user(omitempty), expires_at(omitempty) }`。
- `wire.rs`：`SessionInfo` + `instant(unix)`（**本地时区**，见下）。
- 接线：`State` 增 `account: Option<Account>`（启动时读一次，与 Go 的 `auth.New` 同位）；
  `api::handle`/`answer` 增 `headers` 参数——**这是第一条要读 header 的路由**，
  `serve.rs` 的 fallback 闭包因此多一个参数（`move |method, uri, headers|`）。
- `serve.rs` 的地址门文案：从「本实现没有账号」改成「this implementation cannot yet sign anyone in」。
  它现在**读得懂**账号，只是**签不出**。D29 照旧成立，但它的理由换了。
- 顺手修掉 `api.rs` 那段过期的模块注释（还写着“Nothing is ported yet”）。

**三件只能靠对拍才看得见的事**

1. **`expires_at` 打的是调用方的本地时区**（D34）。Go 的 `handleSession` 把 `session.Expires`（`time.Unix(x,0)`，Local）
   直接放进 `time.Time` 字段，`encoding/json` 就按本机偏移写成 `2026-11-24T22:48:54+08:00`。
   Rust 第一版按 `Z` 写：同一个瞬间、不同的字节，**在屏幕上也是另一个钟点**。
   改成 `chrono` + `Local`（不手算偏移：夏令时那一小时一定错；`+00:00` 再换成 `Z` 对齐 Go 的 layout）。
   反证：把 `Local` 换回 `Utc` → 红在 `go: …+08:00 / rust: …Z`。
2. **session key 必须把密码哈希也系进去**（D33）。反证：`derive(secret, "session key:<user>")` →
   每个 Go 签出的 cookie 在 Rust 那侧都变成 `{"authenticated":false}`。
   这一条**只有「拿 Go 的 token 问 Rust」能发现**：Rust 自签自验的单测会全绿——它们比的是同一份错误。
3. **`required` 不是常量**（它是 studio 决定画不画登录屏的唯一依据）。反证：写死 `false` → 红在 `"required":false`。

**对拍方法**（`internal/serve/auth_parity_test.go`，三个测试）

- 比较器先改造：`sameAnswer` 拆成 `sameAnswerWith(t, fromGo, fromRust, method, path, cookie)`，
  `sameAnswer` 变成它的薄包装；另加 `callAs`（`call` 的 cookie 版）。比较逻辑仍然只有一份。
- `TestTheRustApiSaysWhoIsSignedInAsTheGoSideDoes`（主测试）：
  无账号部署（并断言 Go 正文**就是** `{"required":false,"authenticated":false}\n`）→ 运行中 `auth.SetPassword`
  （账号是运行时出现的，这正是 setup 干的事）→ **两边都重建**（两边都只在启动时读一次）→ 无 cookie → **Go 签的 token**
  → 断言 `expires_at` 等于 token 里的那一秒 → 五种拒绝（签名末字节改掉、过期、无签名、**密码改过之后签的**、不是 token）
  → cookie 里夹着别人（`theme=dark; kite_session=…; other=1`）→ 名字不对（`not_kite_session=…`）。
  其中「改密码后签的 token」顺带钉住一件小事：两个服务器都只读一次，所以**改密码那一刻**在跑的那一对仍然认旧 token
  （新密钥从那之后才生效）——这在真实部署里就是「重启之后所有人重登」。
- `TestTheRustApiReadsAnAccountFromTheEnvironmentAsTheGoSideDoes`（hash 形态）：Go 签的 token 在 Rust 里是 `"user":"deployed"`。
- `TestTheRustApiHashesAPasswordFromTheEnvironmentLikeTheGoSide`（明文形态）：只比**不依赖密钥**的那一半，
  因为两边各自用随机盐、同一句话会得到两个不同的 key（D36、§7-21）。
- 反证照例先红后绿（上面三条），并确认真的重建了（`Get-Process kite | Stop-Process` 之后再 `cargo build`）。

**e2e 第四次归因**

18 红 → **16 红 / 2 绿**（这是第一次有屏幕由红转绿）。`/auth/session` 的 501 从 trace 里消失了，
剩下的 501 是**同一屏并行发出的五条读**：`/content-types`、`/account`、`/publish`、`/settings`、`/taxonomies`。
所以下一片的单位还是屏幕，但它现在是一个**横向集合**：一屏要五条路由都答对才画得出来。
排序按依赖：`content-types`/`taxonomies` 只需 config + index；`account`/`publish` 是文件与 release；
`settings` 要主题 manifest 自己声明的 schema（R5），放最后。

**这一片没做的事**

- **签不出登录**：`POST /auth/login` / `POST /setup` / `auth set-password` 一行没搬。
  Rust 现在能认别人的会话，不能给自己签一个——所以它仍然只能待在 Go 后面（§7-13），地址门照旧。
- 没有任何「未登录就拦住」的门：那是 Go 的中间件（`publicPaths`），Rust 侧要靠同一个 `publicPaths` 重写一遍才算数。

---

## 5.10 S16：`GET /api/v1/taxonomies` —— 注册表与索引各答一半

列表屏并行发出的五条读里最小的一条，也是唯二不需要主题的一条。它看着只需要一个数字，
实际把这个项目的两半都碰到了：**名字是声明**（`kite.yaml` 里的 `taxonomies`），**数字是行**。

**做了什么**

- `db.rs::count_terms(taxonomy, query)`：`SELECT count(*) FROM (SELECT DISTINCT slug FROM terms WHERE taxonomy=? AND slug<>'' AND content_id IN (SELECT id FROM contents<where>))`。
  它复用 `where_clause`，所以“哪些内容算在内”永远与列表一致（含 `deleted_at IS NULL`）。
- `types::taxonomy_names(kinds)`：所有 kind 的 taxonomies 去重后**升序**（Go 用 `slices.Sorted(maps.Keys(set))`）。
- `url.rs::for_taxonomy(name, locale)`：`/:taxonomy`（**硬编码**，Go 也硬编码）→ `TermSlug` → 同一个 `finish`，
  于是 base path、locale 前缀、`urlStyle` 全部跟着条目 URL 的规则走。`db::term_slug` 升为 `pub(crate)`。
- `wire::Taxonomy{name, terms, url}`；`wire::List<T>` 改成泛型 + `List::whole(items)`（不分页的列表）。
- `taxonomies.rs`（新）+ `api.rs` 一条分支。

**两件只有对拍能钉的事**

1. **`terms` 是 distinct slug 的个数，不是行数**（D38）。fixture 里 `tags` 有 6 行、2 个词：
   反证（去掉 `DISTINCT`）红在 `"tags":6`。同一个理由让 `Go`/`go` 算一个词：slug 是词的地址，不是写法。
2. **taxonomy 的地址与词的地址同规矩**。反证（`for_taxonomy` 不走 `finish`）：
   红在 `go: /blog/tags/` / `rust: /tags`。`urlStyle: extension` 那一格同时验了 `.html`。

**对拍方法**（`internal/serve/taxonomies_parity_test.go`）

- `TestTheRustApiListsTaxonomiesAsTheGoSideDoes`：`newProject(t, 4)`，比字节 + 断言 Go 正文里确实有
  `categories:1`、`tags:2`、`has_more:false`（两边都答空数组也能比得相等）。
- `TestTheRustApiListsADeclaredTaxonomyWithNoTermsAsTheGoSideDoes`：往 `kite.yaml` 追加一个声明了
  `taxonomies: [stack, tags]` 的 kind，`stack` 一条内容也没有 → 两边都说 `terms:0`，且 `stack` 按名字排在中间。
- `TestTheRustApiAddressesTaxonomiesAsTheGoSideDoes`：base URL 带路径 / `urlStyle: extension` 两种站。

**e2e 第五次归因**

仍是 **16 红 / 2 绿**——与 D19 一致，这一片不可能单独让一屏转绿。
但 trace 里的 501 少了一条：剩下的只有 `/content-types`、`/account`、`/publish`、`/settings`。
**五条读的分量并不相等**：这一条 ~80 行，下一条（`/content-types`）要 schema 编码 + 主题 layouts。

---

## 5.11 S17：`GET /api/v1/content-types` —— 五条读里最重的一条

前四条读全是“把已经存在的东西搬出去”：config 里有什么、存储里有什么、锁里有什么。
这一条不一样：它答的是**一个站能写什么**，而那个答案多半不在 `kite.yaml` 里，在两个别处——
字段 schema（一侧是 `internal/schema` 的 14 种类型与一套校验，另一侧是一个表单要用的每个提示）
和主题的 layouts（一个主题说“我给这类内容又多一种摆法”，而那个摆法得真有模板）。

**做了什么**

- **`kite-site/src/schema.rs`（新，~700 行含 8 个单测）**：`Field`（`type` 是 YAML 的键名，Rust 字段叫 `kind`，
  `serde(rename)` 把两侧接住）、`Choice`、`Schema = Vec<Field>`；14 种类型常量 + `KNOWN`/`NESTING`/`PREVIEW_PAGES`；
  `validate()` 镜像 Go 的规则（key 必填唯一——section 与它所在那一层共键、group/repeat 另起一层；section 只能顶层、
  必须带嵌套、`preview` 只能是四个页之一、不得有 `default`/`required`；`select`/`multiselect` 必须带 `options`；
  嵌套必有 `fields`、非嵌套不得有），以及 `Field::check`（boolean / number min·max / select / color / url / date / group / repeat）。
- **`kite-site/src/config.rs`**：给 `Any` 写了一个 `Serialize`（按 `encoding/json` 的写法；**整值浮点写成整数**），
  并把 `Type.fields` 从 `BTreeMap<String, Any>` 改成 `schema::Schema`——§7-25 的地雷拆了。
- **`kite-site/src/types.rs`**：`Kind` 长出 label/dir/route/layout/taxonomies/sortable/fields/feed；
  内建 post（`description`/`cover`/`pinned: false`、feed true、三项可排）与 page（`description`/`menu_weight`、
  两项可排、feed false）；声明出来的 kind 取默认值（label 默认 = kind、layout 默认 bundle）。
- **dump 升 v2（两边同改）**：`content.types[i].fields[j]` 逐字段一个索引块（key/type/label/help/default/required/
  placeholder/options[]/min·max·step/language/preview/showIf/fields 递归）。**min/max/step 只打“有没有”**（`f*` 或 `~`）：
  数字本身是 Go `strconv.FormatFloat` 的文字，Rust 不复习它；存在性已足够钉住“这个字段有没有边界”。
- **`kite-cli/src/theme.rs`（新）**：读主题描述符——`name`/`version`/`apiVersion`/`title`/`description`/`layouts[]`；
  空名字或 `default` 走内嵌那份（`include_str!("../../../../themes/default/theme.yaml")`，**与 Go 的 `go:embed` 共用仓库唯一一份**）；
  别的名字读 `themes/<name>/theme.yaml`，**缺失就是错误，不回落默认**（同 Go `loadTheme`）。
- **`kite-cli/src/content_types.rs`（新）**：注册表 + 主题 layouts + 站点自己的“未分类”词（`new_terms` 只给带 `categories` 的 kind）。
  layout 的 label 空则用 name（一个只写了 `name: wide` 的主题在菜单里就是 `wide`）。
- **对拍**（`internal/serve/content_types_parity_test.go`，五个测试）：内建 post/page 全字节、声明 kind 的富 schema 原样过、
  主题 paper 的 layouts（只给 page 的 `links` 不出现于 post、无 label 的 `wide` 用名字）、`zh-CN` 下 `new_terms`=[未分类]。
  另加 config 对拍的 dump v2 fields 集（`declared-types` fixture 含 section/group/repeat/options/showIf）。

**三个反证**（每个都先红后绿）

| 改什么 | 红在哪 | 说明 |
|---|---|---|
| `required` 的 omitempty 反了 | 内建 post 多出三个 `"required":false` | 空值省略是契约：客户端不写 `required` 就是不需要 |
| `Layout::for_type` 恒真 | post 多出 `links` layout | 空 `types` 才是“所有类”；写了一个 kind 就只属于它 |
| `new_category` 写死 `"en"` | `zh-CN` 站答 `Uncategorized` | “未分类”是站点自己的词，不是常量 |

**两个只有跑起来才看得见的坑**

1. **`min: 1` 变成了 `1.0`**。`f64` 的 serde 默认写法带小数点，而 Go 的 `encoding/json` 把 `float64(1)` 写成 `1`。
   修法不是“把 1.0 截成 1”这种特例，而是给整个模块一个写法：`config::go_f64`（整值且在 2^53 内就用整数形态），
   `Any::Float` 与 `Field.min/max/step` 共用它。这是 S16 那张“对拍不能只对字节”的反面：两侧都读得剾，但字节不同就不算一样。
2. **主题声明了一个没有模板的 layout，Go 直接不让站点打开**（`theme offers layout "wide" to every type but has no layouts/wide.html`）。
   这条检查在 Rust 侧**没做**（见 §7-27）：它属于“主题能不能用”，而不是“这个端点答什么”。
   今天无害：`--impl=rust` 时项目仍然先被 Go 打开，拒绝依旧发生；但 Rust 独自开门那天必须补上。

**e2e 第六次归因**

**16 红 / 2 绿 → 15 红 / 3 绿**（43.9s）。这是第一次能从红数上看出单个屏幕的进展，
而且转绿的那条正好是“只读”的：`editor.spec.ts:153 › ctrl or cmd and b make text bold and leave the sidebar alone`
（编辑器先读 `/content-types` 才能画字段表单，但不写盘）。trace 里 `/content-types` 的 501 **消失**，
剩下的 501 全部数出来是：`/settings`、`/account`、`/publish`、`/taxonomies/{t}/terms`、`/wordcount`、
`/contents`（POST/DELETE）、`/contents/{id}`（PUT）、`/contents/{id}/media`。
**两条读比想的便宜**：`/wordcount` 与 `/taxonomies/{t}/terms` 都不需要主题也不写盘，只是以前没进清单。

---

## 5.12 S18：`GET /api/v1/settings` —— 第一条“答案属于主题”的读

前八条读都是站自己的事：它的配置、它的索引、它的账号。
这一条不是。`/settings` 的四块里，三块来自 `kite.yaml`，第四块是**一个它从没听过的主题声明的表单**：
`theme.yaml` 声明字段（类型、选项、默认值、分组），站点把值存在 `theme.settings.*` 下面，
两边要把它画成同一张表单。一个把“设置表单”写死的实现，能通过只比站点自己那几格的测试，
却会把每个装上去的主题都丢掉。

它也是第一条带 **ETag** 的读：表单保存时用 `If-Match` 把这个值发回来，
所以“用旧版本画出的表单去保存新版本”是编辑室必须能分辨的事。头与正文一样逐字节比。

**做了什么**

- **`kite-site/src/schema.rs` 长出读取侧**：`pub trait Values for [Field]`（`field`/`lookup`/`defaults`/`resolve`）、
  `Field::resolve`（读不成就回默认）、`Field::read`（7 类值的“读成什么”：boolean 走 Go `ParseBool` 的全拼写
  `1/t/T/true/…`、number 接整数/浮点/字符串且必须有限、select·multiselect 按 `options` 过滤并去重、
  group 递归、repeat 接 `[]any`/map/按行拆的字符串）、`Field::entry`（`|` 拆一行）、`scalar`、`parse_bool`。
- **`kite-site/src/config.rs`**：`go_float_text`（镜像 Go `%v`：0→`"0"`、`1e-4..1e6` 十进制、外面 `e±NN`）——
  **与 `go_f64` 是两件事**（D46）。
- **`kite-cli/src/theme.rs`**：`Manifest` 扩到 `settings`（就是上面那个 `Schema`）、`menus[]`（name/label/description/depth，
  `levels()` 把 0 读成 1）、`pagination`；新增 `manifest_path`（内嵌主题没有文件可言）。
- **`kite-cli/src/settings.rs`（新，~250 行含 4 单测）**：15 条具名可写路径 + `theme.settings.*` + `menus.*`；
  `build.pagination` 是主题声明与站点覆盖的**叠加**（站点有意见就听站点的）；theme.values 是 `schema.resolve(stored)`；
  menus 递归带上 children 与 params；ETag = 引号化的 `"sha256:<kite.yaml 的摘要>"`。
- **`kite-cli/src/project.rs`：`Live`**——项目会**跟着文件走**。理由见下面“为什么要先补这一块”。
- **对拍**（`internal/serve/settings_parity_test.go`，四个测试）：内建主题的表单/取值/菜单/可写路径全字节；
  站点自带的主题（section 嵌套 + `"false"` 字符串 + 读不成布尔的值回默认 + 未声明的 `extra:7` 透传 +
  `About | /about/` 读成一条记录）+ 主题 `pagination` 与站点覆盖；menus 的 params/children；
  **改 `kite.yaml` 之后 ETag 跟着变**（且等于新字节的 sha256）。

**三个反证**（每个都先红后绿）

| 改什么 | 红在哪 | 说明 |
|---|---|---|
| `resolve` 不摊平 section | values 整格变成存的原文（`"nav":"About \| /about/"`、`"show_summary":"false"`） | section 只是表单里的小标题，字段坐在它所在那一层（D48） |
| ETag 不加引号 | `ETag: go "\"sha256:bb45…\"", rust "sha256:bb45…"` | 顺带证明摘要本身与 Go 逐字节相同 |
| `Live::settled` 恒真 | 改完 `kite.yaml` 后 `/settings` 还在答旧标题、旧 ETag | “读一次就永远算数”正是这一片要拆的东西 |

**两个只有真写才知道的坑**

1. **`Schema` 是 `Vec<Field>` 的类型别名，Rust 不许给别名做 inherent impl（E0116）**。
   方法只能挂在 trait 上：`pub trait Values { … } impl Values for [Field] { … }`，
   于是**每个调用处都要 `use kite_site::schema::Values;`**——忘了就是 E0599，报错信息还不提 trait。
2. **Go 的 `Schema.values()` 会把 section 摊平**（`the fields of a section are found as if the section were not there`）。
   第一版直接把 `self` 当列表逆序遍历，于是 values 里只剩下存的原文：section 里的字段一个也没被读过。
   修法不是“多走近一层”，而是让 `field`/`defaults`/`resolve` 都走 `values_of(self)`。

**为什么要先补 `Live`（项目跟着文件走）**

`/settings` 一搬，e2e 的 `settings.spec.ts` 就往前走了一步，然后在 `Site.editConfig` 停下：
它改完 `kite.yaml` 会**等 `/settings` 的 ETag 变**（最多 10 秒，每 50ms 一次）——
而 Rust 是启动时读一次配置就再也不看。Go 那边有文件监视线程，每有变动就 `Reload`；
Rust 以前靠“反正 Go 先开门”搭便车，现在到了这一格就搭不下去了。

补法不是把 Go 的 watcher 搬过来（那是 R3 的活），而是把契约说清：
**一份答案只取决于两份文件的字节**（`kite.yaml` 与它点名的 `themes/<name>/theme.yaml`）。
于是每请求只多做两次读文件 + sha256（约几十微秒），字节一样就直接答，不一样才重读整个项目；
同一瞬间的一批请求只解析一次（`tokio::sync::Mutex`）；读坏了就继续用上一份并**每种磁盘状态只说一次**
（Go 的 watcher 也是“reload failed，站继续按原样服务”）。Rust 单测三个：改了跟、主题改了也跟、
坏文件不换且在修好后恢复。

**e2e 第七次归因**

**15 红 / 3 绿 —— 红数一点没动**，但 `settings.spec.ts` 的 trace 从
`the server never read the new kite.yaml` 变成了 `GET /settings → 200` 之后唯一那条 `PUT /api/v1/settings → 501`。
也就是说：**这一屏的读做完了，它现在只差它自己的写**（`PUT /settings` 属于写路径 + `kite.yaml` 的往返编辑）。
剩下的 501 列表里 `/settings`（GET）已经不在了：`/account`、`/publish`、`/taxonomies/{t}/terms`、
`/wordcount`、`/contents`（POST/DELETE）、`/contents/{id}`（PUT）、`/contents/{id}/media`、`PUT /settings`。
**纪律再确认**：红数是屏幕，不是端点；这一次进度只能从 trace 的那一行看出来。

---

## 5.13 S19：`GET /api/v1/taxonomies/{taxonomy}/terms` —— 第一条“不是条目”的列表

前面的读都在回答「条目是什么样」，这一条回答「它们被归在哪些词下面」：同一个列表形状（`List`、
同样的 `has_more`）、同样的十八个筛选参数，但单位是**词**。它把 S16 留下的半件事补齐了：
`/taxonomies` 只数了 distinct slug（D38），这里要把那些 slug **变成一行一行可点的东西**。

**这一条要回答的三个问题（每一个都能单独错）**

1. **一个词叫什么**：`tags: [go]`、`[Go, GO]`、`[Go]` 是**一个**词（slug 都是 `go`），
   画出来只有一行。名字取**写得最多的那种写法**（`Go`，2 次），其余按用量排进 `variants`（`["GO","go"]`）。
   取字节序第一（`GO`）会让一个站的名字变成某个作者的输入习惯（D50）。
2. **数什么**：`count` 是**携带这个词的条目数**（distinct `content_id`），不是 `terms` 表的行数。
   `[Go, GO]` 那一篇写了一篇的两种写法，它只算一篇。反证时把 `count` 换成行求和，
   `Go` 立刻从 3 变 4。
3. **空 slug 不是词**：`tags: ["/"]` 的 slug 是 `""`，它没有页面可去，所以既不列出来、也不进别人的 variants
   （`term: ""` 在界面上就是一行点不动的空白）。

**做了什么**

- **`kite-cli/src/db.rs`**：`Term{term,count,variants}` + `term_counts(taxonomy, query)`。
  一条 SQL（`WITH used AS (… slug <> '' AND content_id IN (SELECT id FROM contents{where}))`
  → 按 `(slug, term)` 分组数行 → 与按 `slug` 数 distinct 条目的聚合 JOIN），
  Rust 侧把行按 slug 收成 `BTreeMap<slug, (BTreeMap<写法, 行数>, 条目数)>`，
  再按“用量降序、同量字节序”定名字，最后按“条目数降序、同数按名字”排整张表。
- **`kite-cli/src/url.rs`**：`Resolver::for_term` + `TERM_ROUTE = "/:taxonomy/:term"`（§7-26 里挂了三片的那条）。
  两段都过 `db::term_slug`，所以 `Web Dev`/`web-dev` 落在同一个地址上——这正是它们是一行的原因。
- **`kite-cli/src/wire.rs`**：`TermCount{term,count,url,variants}`，`variants` 用 `skip_serializing_if` 省略空表
  （Go 是 `omitempty`）。
- **`kite-cli/src/contents.rs`：抽出 `asked(raw_query)`**——`/contents` 与 `/terms` 读的是**同一套参数、同一句拒绝**，
  两个 handler 各写一遍是给未来的漂移留位置。它返回 `Result<Listing, Refusal>`，`Refusal` 是一个小枚举
  （`Parameter{field,message}` / `Unsupported(message)`）**不是 `Response`**：clippy 的 `result_large_err` 说得很直白，
  `Response` 有 128 字节，装进 `Err` 就是让每个调用处为一条错误路径付费；而这个枚举自己知道怎么变成回答，
  于是“拒绝长什么样”仍然只有一处。
- **`kite-cli/src/taxonomies.rs`：`terms(state, taxonomy, raw_query)`**——先按站点的 `TaxonomyNames()` 查名字
  （未声明 = 404 `no such taxonomy: …`，**不是**空表），再解参数，再把 `cursor` 抹掉（聚合是全量的，游标在这里
  合法但无意义），最后 `List::whole`。还有一步容易漏：taxonomy 的判定在参数解析**之前**，
  所以 `?stat=x` 打在未声明的 taxonomy 上是 404 而不是 400（Go 的顺序，对拍钉着）。

**四个对拍测试**（`internal/serve/terms_parity_test.go`，全绿 11.5s）

| 测试 | 钉住什么 |
|---|---|
| `ListsTheTermsOfATaxonomy` | 一个五篇的 fixture：`go`/`Go,GO`/`Go`/`Web Dev`/`web-dev,"/"` → 恰好两行、名字与 variants 如上、`count` 是条目数、按用量排、空 slug 不出现 |
| `FiltersTheTerms` | 五条路径（无参 / `status=draft` / 两个 status / `term=tags:Go` / `cursor=…&limit=1`）逐字节；并断言“草稿的私有词在草稿里、不在已发布里”（否则两边都答空也能过） |
| `RefusesTermsItCannotAnswer` | 未声明的 taxonomy、错拼的参数（`field` 必须是 `stat`）、未知 status、`sort=body`（`unsupported_query`）、`term=` 打在别的 taxonomy 上 |
| `AddressesTerms` | 带 base path 的站（`/blog/tags/web-dev/`）与 extension 风格（`/tags/web-dev.html`） |

**三个反证**（每个都先红后绿）

| 改什么 | 红在哪 | 说明 |
|---|---|---|
| SQL 去掉 `slug <> ''` | rust 多一行 `{"term":"/","count":1,"url":"/tags/"}` | 空 slug 会变成一个点得到的词，而它的地址是 taxonomy 自己的页 |
| `count` 改成行求和 | `"count":4` vs Go 的 `3` | 一篇写两种写法只算一篇（D38 的另一半） |
| 名字取字节序第一 | `"term":"GO"` vs `"Go"` | 名字是用得最多的写法；字节序只用来裁决同量 |

**e2e 第八次归因**

**14 红 / 4 绿**（45.7s），第一次有**列表筛选屏**转绿：`list.spec.ts:26 filters, order and page size live in the address
and survive a reload`。归因不是猜的：把全部 trace 里的 `*.network` 滤出来，29 条含 `terms` 的请求**没有一条 `status >= 400`**
（S18 时它们全是 501）。剩下 14 红的卡点仍是写路径与两条大读：`/account`（keeper）、`/publish`（Publisher/git）、
`/wordcount`（draft 解码）、`POST/PUT/DELETE /contents`、`/contents/{id}/media`、`PUT /settings`。

---

## 5.14 S20：`PUT /api/v1/settings` —— 第一条写路径，和它带出来的那份编辑器

**为什么这一条不是“再加一个 handler”**

读端点可以随便问两次；写端点不行——它改的正是它回答所依据的那份字节。所以难点不在 HTTP，
而在**“我按下的保存，只改动我改的那几行”**：`kite.yaml` 是作者手写的文件，有注释、有空行、有他自己的引号风格。
一个“读成结构、写回结构”的实现会把整份文件重排一遍，作者下一次 `git diff` 会看到三十行与他无关的改动，
而 `settings.spec.ts` 里那句 `expect(config).toContain("description: Changed on disk")` 就会变成
“改了，但改成什么样不知道”。

### 第一件：`kite-site/src/yaml.rs`（新，~1400 行含 16 单测）

手写的**保形编辑器**，不引第三方 YAML 编辑 crate（D54）。形状是 Go `internal/frontmatter` 的同一套思路，
但类型与算法按 Rust 写（D11）：

- **`Value`**：`Null | Text | Flag | Count(f64) | List | Map(Vec<(String,Value)>)`。
  `Map` 是**有序**的，因为菜单链接的字段序（name, url, params, children）会落到文件里。
  `from_yaml`（读文件）与 `from_json`（请求体）都过 `sorted()` 按 key 排序（D55）——排序发生在**解码边界**，
  不在发射时：一份值只有一种写法，踩到它的是“同一个变更集总是同一份字节”。
- **`Doc`（行号制）**：`parse(&[u8]) -> Result<Doc,String>`（错误前缀 `frontmatter: …`）、`dirty()`、`bytes()`、
  `set`/`delete`/`set_nested`/`delete_nested`。相等按**解码值**判定（`canonical` 字符串），
  于是 `dirty()==false` 时 `bytes()` **原样返回进来的字节**（D56）——这就是“按两次保存不是一次编辑”的实现。
- **风格**：`Look{flow,quote}` / `Quote{Free,Single,Double}` / `Shape{Scalar,List,Map,Nothing}` / `Style::adopted(shape)`。
  一个 key 原本怎么写，新值就怎么写：原本双引号就还双引号，原本 flow 列表就还 flow 列表（D53）。
- **发射器**：`emit_pair/emit_entry/emit_item/flow_items/scalar_text/text_scalar/single_quoted/double_quoted/block_of`。
  引号选择由 `plain`/`quotable`/`resolves_to_something_else`/`is_number`/`is_timestamp` 判定：
  写成 `true:` 的一段文本必须被引起来，否则它下一次读出来就是一个布尔。
- **`Value::from_any(&config::Any)`**：菜单链接的 `params` 是从 JSON 来的“任意结构”，原样写回去，
  所以一个 studio 从没听说过的参数不会在保存时消失。

**字节基准是 Go 的探针，不是直觉**（D53）：`internal/frontmatter` 里那个临时探针
（`yamledit_probe_test.go`，**已删**，输出留在 `D:/aaa/tmp/probe-*.txt`）把引号、块标量、注释、
菜单矩阵打了三份。几条反直觉的：`1:20`、`a#b`、`a,b`、`-x`、`?x` 都**不用**引号；`yes`/`on`/`no`/`off` 也**不用**；
`#` 开头、`a #b`、`[x]`、`{x}`、前后导空格要单引号；`true`/数字形/`null`/空串/日期时间要双引号。
`float64(25)` 写成 `25`，`1e6` 写成 `1e+06`（D46 的 `go_float_text`）。

### 第二件：七道门，顺序不能换（`kite-cli/src/settings.rs`）

Go 的 `handleUpdateSettings` 是一条有序的门廊，Rust 逐门对齐：

1. **`--write` 没开 → 405 `read_only`**（“this server is read only”）——先于一切。
2. **`If-Match`**：没有 → 428 `invalid_request`（`field` 是 `If-Match`，句子里说“send the revision this edit was made against”）；
   `*` → 400（“`*` would overwrite whatever is there; send a revision”）；否则去掉两边的引号当 revision 用
   （铁律 #22 的反面：**服务端收到的引号要去掉，发出去的引号要加上**）。
3. **请求体**：`axum::body::to_bytes(body, 8<<20)`，超限 → **413 `PAYLOAD_TOO_LARGE`**（铁律 #27：常量叫这名）；
   `null` → 空表；非对象 → Go 那句原文 `malformed body: json: cannot unmarshal object into Go value of type map[string]interface {}`；
   多个文档 → “the body carries more than one document”；空 body → “malformed body: EOF”。
4. **`theme.name` 先验**：切换主题要在校验别的值**之前**确定“主题设置的容器是谁”——一个表单可以同时换主题和
   写新主题的设置，而新主题的设置不该拿旧主题的 schema 去量。
5. **按键名字典序遍历**（Go 是 `slices.Sorted(maps.Keys())`）：`menus.` 前缀先接走（解成 typed `Vec<MenuEntry>`
   再写回，保住字段序），然后是 `theme.settings.` / `plugins.settings.` / 15 条 `SETTABLE`，都不匹配 → 400。
6. **每个值过校验**（下表），第一句问题就拒，**什么都不写**。
7. 全部通过才 `write_settings`，成功后**重新走一遍读**（`get(state)`）当回答——保存的回答就是“文件现在长这样”。

**校验表**（每一条都和 Go 同一句话）：

| 路径 | 拒什么 |
|---|---|
| `site.language` | 不是语言标签 |
| `site.baseURL` | 空、控制字符、无 scheme/authority/host |
| `site.title` | 只有空白 |
| `site.timezone` | `Local`（逐字镜像 Go）、形状不是 `Area/Place`（§7-39） |
| `site.keywords` | 非表、>50 个、不是词、>50 rune |
| `site.noindex` | 不是布尔 |
| `site.headHTML` / `footerHTML` | >64KiB |
| `content.defaultCategory` | 控制字符、slug 为空（`///`） |
| `build.pageSize` / `feedLimit` | 非整数、<1、>100 / >1000 |
| `theme.settings.*` | 主题没声明这个设置；声明了就 `Field::check` |
| `plugins.settings.<id>.<key>` | 无 key 的两段、没有这个插件（D61） |
| `plugins.enabled` | 非表、重复、任何 id（D61） |
| `menus.<name>` | 名字不合规、不是链接表、未知字段、无名字、既无 url 又无子链接、深 >3、>200 条 |

**一条纪律落在两处**（D57）：保存时的校验与读文件时的校验**是同一个函数**。`config::check_menu` 从
“只给 loader 用、错误串带 `config: menus: ` 前缀”改成返回**不带前缀的句子**，loader 自己加前缀，
保存路径直接把这句给客户端；`schema::Field::check` 提成 `pub`。理由：存进 `kite.yaml` 的值必须保证 loader
还能读出来，两条路径两套规则必然漂移，而漂移的那天表现为“保存成功、站点打不开”。

### 第三件：写盘（`.kite/tmp` + rename）

`write_atomically`：`create_dir_all(parent)` → staging（`.kite/tmp`）里 `create_new` 一个 `write-<pid>-<n>`
（撞名重试 1000 次）→ `write_all` + `sync_all` → Unix 上 `chmod 0644` → `rename`。失败路径删临时文件。
**没有做 `syncDir`**（Go 做了）——见 §7-40，这是本轮**有意留下的差异**，对拍看不见它。

**空保存先于改写检查**：`values.is_empty()` 在打开文件**之前**就返回（Go `putSettings:476` 同位置）。
这不是省事：一次不会写的保存没有什么可覆盖的，所以带一个过期 revision 的空保存答案是 200 + 当前设置，
**不是** 409。本轮我一度把它挪到检查之后（“这样更严谨”），对拍立刻红了——`TestTheRustApiAnswersASaveWithNothingInIt`
现在钉着它。

### 对拍：写路径不能把两边问同一个项目（`internal/serve/settings_write_parity_test.go`）

第二问是在问第一问的保存，所以每个 case 起**两份同字节的项目**（`newPair`），一边一个 handler，
`sameSave` 比 status / `Content-Type` / `Cache-Control` / `ETag` / body / **以及两边落盘的 `kite.yaml` 字节**。
最后一项是本轮对拍的核心：答案一样、文件不同，等于把分歧推给下一次编辑。

| 测试 | 钉住什么 |
|---|---|
| `SavesSettingsAsTheGoSideDoes` | 三个值（文本/布尔/整数）落盘与答复；答复的 `ETag` 等于新文件摘要；未碰的值仍在 |
| `RefusesASaveItWasNotDrawnFrom` | 无 header 428（`field: If-Match`）、空 header、`*`、过期 409 且 `ETag` = **磁盘现在**的摘要；四次拒都确认文件没动 |
| `RefusesASettingItCannotStore` | **34 个 case**，覆盖上表每一行（含 4 层菜单、201 条链接、2.5 页、`Shanghai/`、`https://`、未知菜单字段）；每个都断言 `invalid_request` 且文件没动 |
| `WritesMenusAsKiteYamlHoldsThem` | 两级菜单 + `params` 顺序（`new_tab` 在 `weight` 前，因为字母序）+ 子链接；`GET /settings` 里读回来是同一份；新建 `menus.footer` 与 `theme.settings.accent`；`null` 把菜单删掉 |
| `LeavesTheFileAloneWhenASaveChangesNothing` | 带引号的 `If-Match`（浏览器就是这么传的）、同值保存 → 200、文件字节不变、`ETag` 不动 |
| `StoresASettingItWasGiven` | 关键词列表、`description` 以 `true:` 开头（必须被引起来才能读回自己）、`Asia/Shanghai`、`feedLimit: 50` |
| `AnswersASaveWithNothingInIt` | 空表保存 200、文件不动；**过期 revision + 空表也是 200** |

**五个反证**（每个都先红后绿）

| 改什么 | 红在哪 | 说明 |
|---|---|---|
| 链接字段序反过来（url 在 name 前） | 菜单测试的 `ETag` 一对不上 | 文件字节变了，答案的摘要跟着变 |
| 把 “want a list of words” 改短 | 关键字非表那一 case 的 body | 同时发现**表里原本没有**“`site.keywords` 不是表”这个 case，补上才红 |
| 跳过 `If-Match` 比较 | 过期那条：go 409 / rust 200 | 幂等保护是可测的行为，不是代码风格 |
| 去掉“不脏就早退”并给写出的字节加一个换行 | “no-op 保存不改文件” | 早退是真的在做事的：`bytes()` 原样返回输入 |
| 把空表早退挪到 revision 检查之后 | 空表 + 过期：go 200 / rust 409 | **本轮唯一一次“我以为更严谨、其实改错了”**，被新测试当场抓住 |

### e2e 第九次归因

**13 红 / 5 绿**（3.6m，`--workers=1`，日志 `D:/aaa/tmp/e2e-rust-save-serial.log`）。
转绿的是 `settings.spec.ts:3` 整屏：409 之后那句 “The configuration changed elsewhere. Reload before editing again.”、
Save 变灰、`Reload settings` 把磁盘上的 `description` 读进来、再存一次出 “Settings saved”、`kite.yaml` 里两条断言都成立。

**并行跑的 14 红里有一个假红**：settings 那一屏在 `--workers=1` 下稳定绿，并行时挂在
`kite serve exited: bind: Only one usage of each socket address`——`site.ts` 选端口的办法是“听 0 号端口、记号、关掉”，
两个 worker 同时开就会撞（§7-42）。**结论：以后只看串行红数，并行只当冒烟。**

剩下的 13 红分成三堆：编辑器写路径（8 条，`POST/PUT/DELETE /contents` 与 `/contents/{id}/media`）、
`/account`（keeper）、`/publish`（Publisher/git），另加两条依赖写路径的列表/会话用例。

### 本轮的地雷

- **`http::StatusCode` 的 413 叫 `PAYLOAD_TOO_LARGE`**，没有 `REQUEST_ENTITY_TOO_LARGE`/`CONTENT_TOO_LARGE`（铁律 #27）。
- **`api::handle` 的签名必须收整个 `Request`**（D58）：`(state, method, uri, headers)` 没有地方放 body；
  `serve.rs` 的闭包跟着改，`answer` 多一个参数。
- **`Result<T, Response>` 过不了 clippy `result_large_err`**（`Response` 128 字节）——写盘用 `PutError` 三变体（D59）。
- **clippy 的 `question_mark`**：`if let Err(e) = x { return Err(e) }` 要写成 `x?`。
- **clippy 的 `unnecessary_sort_by` / `same_item_push`**：`sort_by_key(|x| Reverse(...))`、`extend(repeat_n("", n))`
  （注意 `1..trailing` 的语义是 `trailing.saturating_sub(1)`）。
- **`revision_of_bytes` 不要和 `digest_of` 合并**（D60）：前者带 `sha256:` 前缀，后者是裸 hex；
  合过一次的结果是 `sha256:sha256:…`。

---

## 5.15 S21a：`markdown.Skim` 搬到 Rust —— 一个不画页面的读法

**为什么先搬这一条**

`POST /contents`（编辑器保存）与 `/wordcount` 都吃 `markdown.Skim`：前者要把正文的摘录、词数、图片一起写进稿件，
后者只问词数。而 Skim 是渲染链里**唯一不产出 HTML** 的那一半——它读正文、数词、抽图、截摘录，却不套模板、
不看主题。于是它可以在“渲染还没搬”的时候单独搬、单独对拍（D62）。

代价是它并不便宜：Go 的实现是 goldmark 的**遍历器**（`ast.Walk` + 一堆 `node.Kind()` 分派），
也就是说要搬的是**整个块结构 + 整个内联结构的读法**，只是不必搬 HTML 发射器。

### 第一件：`kite-site/src/skim.rs`（新，1539 行含 18 单测）

按 Rust 写（D11）：一个 `Scan` 拿着 `lines: &[&str]` 和游标 `at`，逐个块分派；块里的内联交给 `read_inline`。

```rust
pub struct Skim { pub excerpt: String, pub words: i64, pub cjk: i64, pub images: Vec<String> }
pub fn skim(body: &str) -> Skim
pub fn excerpt(body: &str) -> String
```

- **块分派**（`Scan::block`）：`shortcode` / fence / heading（ATX + setext）/ rule / quote / html / footnote /
  table / indented / list（含 `task_box`）/ paragraph（含 definition 列表与 `reference_definition` 中断）。
- **内联读取**（`read_inline`）：转义、实体、`![…]` 收图、`[text][ref]`/`[text][]`/shortcut 引用链接、`[^1]` 引用跳过、
  code span、强调/删除线只取文字、`_` 词内保留、`{{< >}}` 内联标签丢弃、`{{</* */>}}` 显示为字面、
  `www.` 补 `http://`、`<…>` autolink 留地址/邮箱原样/内联 HTML 丢弃、软换行→空格。
- **词数**（`count_words`）：标点不断词（`don't` 是 1）；CJK 一个字算一个词（且与拉丁词分开累加）；
  字母/数字的判据是**抄 Go 的 unicode 表**（`is_letter` 剔掉 letter-number、`is_digit` 收全部十进制数字段、
  `is_cjk` 是 Han/Hiragana/Katakana/Hangul 全段）。
- **摘录**（`prose` + `truncate`）：只吃段落/文本块（标题、引用、列表、表格、定义、脚注都数词但**不进摘录**）；
  超 220 字符时在**词边界**截断，尾标点修剪后加 `…`；`\(`/`\[` 数学对没闭合时不在此处下刀。
- **`<!--more-->`**：见到就停止收集摘录（`more`），词数照旧全算。

### 第二件：`entities.rs`（生成物，2124 条 / 62 185 字节）

`&amp;` 这类命名实体要解成字符，否则 `a &amp; b` 与 `a & b` 的词数不同。手写小表一定会漏，
所以**表由 Go 侧生成**（D63）：`internal/render/markdown/entities_generate_test.go` 读 goldmark 的
`util/html5entities.gen.go`（名字流 + 字符流 + 两个长度索引），排序后写成 `TABLE: [(&str, &str); 2124]`，
再把手写的 `lookup()`（binary_search）与两个单测接在后面。

```powershell
# 只在 goldmark 升级时跑：
$env:KITE_WRITE_ENTITIES=1; go test ./internal/render/markdown/ -run GenerateTheEntityTable
```

`rustQuote` 只放行可打印 ASCII，其余写 `\u{…}`——`strconv.Quote` 的 `\u200c` 不是合法 Rust 转义（铁律 #33）。

### 第三件：`kite-site skim`（子命令即契约，D62）

```text
stdin:  ["body one", "body two"]
stdout: {"excerpt":…,"words":…,"cjk":…,"images":[…]}   # 每行一条
```

一个进程批量读，所以“59 条语料”不必起 59 个进程（`TestTheRustSkimsEveryBodyAtOnce`），
同时也支持单条（`TestTheRustSkimsWhatTheGoSideSkims` 逐 case 报出是哪一条不同）。

### Go 那边的几个反直觉答案（探针实测，写进语料）

| 写法 | Go 的答案 |
|---|---|
| `# Heading` + 两段 | `words=9`（标题 2 个词算进去），**摘录不含标题** |
| 引用 / 表格 / 定义 / 脚注 | 词数算，摘录不算 |
| fence / indented / html 块 / 图片 | 词数不算（`Two words` + 一个代码块 = 2） |
| `{{< note >}}…{{< /note >}}` | **对内文字算词、不算摘录**（`Intro. After.` 4 词） |
| `{{</* figure */>}}` | 显示成字面 `{{< figure >}}`，后面的文字照读 |
| `- [ ] todo` / `- [x] done` | `todo done`，2 词（`[ ]` 不是词） |
| `a@b.com and www.example.com` | `a@b.com and http://www.example.com`（邮箱不动，裸域名补 scheme） |
| `Math $x$ and \(a+b\) inline.` | `(a+b)`（`$…$` 丢，`\(…\)` 原样） |
| `a\u00a0b and 😀 words` | `a b and 😀 words`，4 词（nbsp 是空白，emoji 不是词） |
| `1. one\n\n   more\n\n2. two` | `one more two`，3 词（松散列表的第二段算） |

### 对拍（`internal/render/markdown/skim_parity_test.go`，**59 条语料**）

| 测试 | 钉住什么 |
|---|---|
| `TestTheRustSkimsWhatTheGoSideSkims` | 逐 case 比 `excerpt`/`words`/`cjk`/`images` 四处，差分报出是哪一格 |
| `TestTheRustSkimsEveryBodyAtOnce` | 一次进程传全语料（批量协议本身也是契约） |
| `TestTheRustSkimReadsWhatTheGoSideReads` | harness 自检：Go 侧也必须读出具体值（防“两边都答空”） |

**反证**：把 `EXCERPT_LIMIT` 从 220 改成 **150** → `a post long enough to be cut` 立刻红（go 的摘录更长），
还原后复跑全绿。**中间试过 219（只差 1）却绿**——不是反证失效，而是 `truncate` 在词边界下刀，
1 个字符的差落不进任何一段文字里；所以反证的幅度必须大于“最细的可观测粒度”，这也是 §7-47 那条假设的来源。

---

## 5.16 S21b：`POST /api/v1/wordcount` —— 第一份“请求体是文档”的路由

**为什么是它**

写路径的第一件事不是写，而是**读一份还没落盘的草稿**：`POST /wordcount` 收的是编辑器手里的那个 `Draft`，
一个字节都不存。它是 S21 主干（`POST /contents`）的前半——**同一个解码器**，只是后半段不落盘。
所以先做它：解码器一旦逐字对上，`POST /contents` 剩下的就只有“settle → 编码 → 原子写”。

### 第一件：`kite-cli/src/draft.rs`（新，~700 行含 12 单测）

`Draft` 是 Go `api.Draft` 的镜像（`kind/title/slug/status/body/meta/taxonomies/aliases/locale/published_at`），
解码**不用 `#[derive(Deserialize)]`**，而是手写 `Visitor`，理由有两条：

1. **键序**。Go 的 `encoding/json` 按**文档里写的顺序**逐个字段解码，第一个错的赢。
   `serde_json::Value` 的对象是 `BTreeMap`（没开 `preserve_order`），按它读会把
   `{"title":[],"kind":1}` 报成 `kind` 错——两边就对不上了。手写 `MapAccess` 天然是文档序。
2. **文案**。Go 的错误句子分三种形状，`serde` 一种都不给：
   - `json: cannot unmarshal <kind> into Go struct field Draft.<field> of type <gotype>`
   - `json: cannot unmarshal <kind> into Draft.aliases.0 of type string`（**列表里的元素不带“struct field”**）
   - `json: cannot unmarshal <kind> into Go value of type api.Draft`（顶层不是对象）

`null` 在任何字段上都是“没设”（`text`/`texts`/`lists`/`table` 各自返回空值），顶层 `null` 是零值草稿——
与 Go 一致（“空文档”因此是**写路径自己的校验**去拒，不是解码器的）。

### 第二件：`published_at` 的读法（`draft::instant`）

Go 的 `time.Time` 只认 `time.RFC3339`，而它的**错误句子是契约的一部分**（`malformed body: parsing time …`）。
所以这里没有复用 `kite_site::time::rfc3339`，而是照 Go 的 `Parse` 逐元素读一遍，并产出三种句子：

| 形状 | 例子 |
|---|---|
| `parsing time "V" as "2006-01-02T15:04:05Z07:00": cannot parse "<剩下的>" as "<元素>"` | `"2026-1-02T…"` → `cannot parse "1-02T…" as "01"`；`"2026-01-02"` → `cannot parse "" as "T"` |
| `parsing time "V": <month\|day\|hour\|minute\|second> out of range` | `2026-02-30` 是 `day out of range`（Go **按当月天数**校验，不像 Rust 的 `time.rs` 那样只到 31） |
| `parsing time "V": extra text: "<剩下的>"` | `…05Zx` → `extra text: "x"` |

两个反直觉的实测事实（探针 oracle，`D:/aaa/tmp/timeprobe`）：

- **时区偏移不校验范围**：`+24:00` Go 收，算成前一天的 03:04:05Z。
- **小数位只读到第 9 位**：`.1234567890123` 收，纳秒是 `123456789`。
- `0000-01-02T03:04:05Z` 是合法时刻（unix 为负）；`12345-…` 则在第 5 个字符处报 `cannot parse "5-01-02…" as "-"`。

为了让“读完字段后算 unix 秒”这件事只有一套算法，`kite_site::time` 新增 `pub fn civil_at(...)`
（`civil()` 改成先校验再调它）——**校验归调用者，算术归一处**。

### 第三件：`kite-cli/src/wordcount.rs`（新）与路由

```rust
if method == Method::POST && path == "/wordcount" { return crate::wordcount::post(&state, body).await; }
```

回答是 `{"words":N}`，`N = kite_site::skim::skim(&draft.body).words`。**这条与 Go 有一处已知分叉**：
Go 数的是**渲染后的页面**（`renderBody` → `doc.WordCount`，短代码先展开），Rust 数的是正文本身。
不带短代码的正文两边相同——对拍语料全是这一类；带短代码的见 §7-48。
`?id=` 在 Go 侧只用来取 `Locator`/`CreatedAt`/`Meta`（`draftItem`），三者都不影响词数，所以今天不读它。

### 对拍（`internal/serve/wordcount_parity_test.go`，3 测试）

| 测试 | 钉住什么 |
|---|---|
| `TestTheRustApiCountsWordsAsTheGoSideDoes` | 15 条正文（标题+段、列表、表格、引用、行内码、fence、脚注、定义、CJK、`<!--more-->`、软换行、行内 HTML）逐个比整份回答；并且先用 Go 的答案当 oracle 断言具体词数（防“两边都答 0”） |
| `TestTheRustApiCountsARealPageAsTheGoSideDoes` | 从 `GET /contents/{id}` 取**项目自己那几篇**的正文再喂回去（合成语料说服力不够） |
| `TestTheRustApiRefusesABadDraftAsTheGoSideDoes` | 30+ 条拒绝：非对象、两段文档、逐字段类型错、键序、以及 10 种坏 `published_at`；末尾另有 4 条“必须被接受”的时刻（否则“两边都拒”也能过） |

`contents_list_parity_test.go` 里的比较逻辑抽成 `sameRecorded(t, what, want, got)`，`sameAnswerWith` 变成
“取两份回答 + 交给它”——新路由只需要造两份 `*httptest.ResponseRecorder`，不必再抄一遍八个头。

**反证**：把 Rust 的词数 `+1` → `{"words":1}` vs `{"words":2}` 立刻红，还原后复跑全绿（铁律 #30）。

**e2e**：仍 **13 红 / 5 绿**（3.5m，`--workers=1`）。红数不动是对的：编辑器那几屏卡在 `POST /contents` 的 501，
而 `useWordCount` 把失败吞掉了（“最后一次计数继续显示”）。**这一条只有对拍能证，浏览器证不了。**

---

## 5.17 S21 主干：`POST /api/v1/contents` —— 第一条“把字节写进项目”的路

**为什么是它**

`PUT /settings` 只是把两行 YAML 改掉；`POST /contents` 要**凭空造一篇稿件**：铸一个 ULID、把标题变成一个
还没人用的地址、按 Go 的键序编码 front matter、原子落盘，再把**落盘的那个文件**读回来当 201 的实体。
它是编辑器那一屏的第一笔写，也是整条写路径（`PUT`/`DELETE /contents`、`/contents/{id}/media`）的样板。

### 第一件：四个构建块（`kite-site`）

| 文件 | 内容 | 为什么在库而不是 handler 里 |
|---|---|---|
| `paths.rs`（新，~160 行/4 测试） | `slugify`（unicode 字母/数字保留、其余折 `-`、首尾修剪）、`locator_for`（bundle=`content/<dir>/<key>`、单文件=`…/<key>.md`）、`source_path`、`is_markdown`、`is_bundle` | **地址**是磁盘约定：索器、渲染器、写路径读同一套 |
| `codec.rs`（新，~330 行/11 测试） | `encode_new(&Item, &[String]) -> String`：`id,title,slug,status,created_at,updated_at,published_at,aliases,locale,taxonomies(声明序),meta(键序)`；`layout_body` | 编码是**文件格式**，不是 HTTP |
| `time.rs`（增） | `fraction`（第 19 字节是 `.` 才读，至多 9 位、第 10 位直接丢不四舍五入）、`text`/`text_nanos`（RFC3339 UTC，小数去尾零）、`civil_from_days`（Hinnant） | 一个时刻的**文本**在 201 体与 front matter 里各出现一次，得同源 |
| `yaml.rs`（增） | 引号两层：`Quote::Plain`（采用旧值时只引 null/真 bool/数字/时间）与 `Quote::Free`（新写的值另外引 YAML 1.1 旧 bool 与 base60）；`plain(text, flow)` | 铁律 #42/#43：同一个字符串在“读回来的旧值”与“新写的值”两种语境里该不该引号不同 |

`item.rs` 加 `published_at_nanos: u32`（`first_stamp` 一次读出秒+分数，写回用 `text_nanos`），
并把正文的读取从“两端 trim”改成 `body_of()`（D80，本轮抓到的真差分，见下）。

### 第二件：`kite-cli/src/create.rs`（新，~660 行/10 单测）

`post()` 的检查顺序**逐条镜像** Go 的 `handleCreate`，因为顺序决定作者先看到哪一句：

| # | 条件 | 回答 |
|---|---|---|
| 1 | `!writable` | 405 `read_only` `this server is read only` |
| 2 | body 读不出（`draft::read`） | 400，`draft` 自己的句子 |
| 3 | `kind` 为空 | 400 `field:"kind"` `kind is required` |
| 4 | `kind` 不在站点里 | 400 `field:"kind"` `unknown kind: {kind}` |
| 5 | `If-Match` 非空 | 400 `field:"If-Match"` `a create has nothing to match; omit the header` |
| 6 | 校验不过（`invalid`） | 400 `content: invalid: {id}: …`（状态不认 / scheduled 无日期） |

然后：`settle` → `created_at = now_millis()/1000`（**截断到秒**）→ `paths::source_path` → `codec::encode_new`
→ `write_atomically` → **`item::decode` 把刚落盘的文件读回来** → `wire::item_from` → 201。

- **身份在服务端铸造**（D77）：ULID = 10 位毫秒时间戳（50 bit）+ 10 个 `OsRng` 字节（16 位熵），字母表
  `0123456789ABCDEFGHJKMNPQRSTVWXYZ`；`new_id_with(impl RngCore)` 让单测能钉住“同毫秒也不同 id”与“可排序”。
- **201 的体由文件重建**（D75）：Rust 没有 indexer，`wire::item_from` 从解码回来的 `Item` 组装 wire 形状，
  于是“响应与文件不一致”这类 bug 结构上不可能再出现（`updated_at` 缺省回退 `created_at`、`excerpt` 恒空、
  `body_format:"markdown"`、meta 走 Go 的数字拼写：整数形态保留、浮点走 `go_float_text`）。
- **`settle`**（D78）：stored locator 胜出（今天没有 stored，形同空转，但代码与 Go 同形）；
  typed slug 撞车且不是“自己那个” → `content: invalid: slug "x" is already used by content/posts/x`；
  无 slug → `slugify(title)`（空则 `untitled`）；folder 只在**首次放置**时跟 slug，重名改名只动 slug
  （`same-title` → `same-title-2`，folder 保持 `same-title`）。重试名 `base, base-2 … base-1000`，全占才 500。
- 头：201 + `Cache-Control: no-store` + `Content-Type: application/json; charset=utf-8` + `ETag`（**引号是值**）+
  `Location: /api/v1/contents/<id>`；体尾加 `\n` 且过 `go_escape`。

### 第三件：对拍（`internal/serve/create_parity_test.go`，3 测试）

| 测试 | 钉住什么 |
|---|---|
| `TestTheRustApiCreatesAsTheGoSideDoes` | 16 条草稿**按一个顺序**投给两份同字节的项目：typed slug、scheduled、需要引号的标题、空标题（`untitled`）、五形的 meta、taxonomies/aliases/locale、page、CJK 标题、同名两次（`same-title`/`same-title-2`）、CJK slug、空正文、CRLF 正文、被表单清空的 meta（`description:null` + `keep:"yes"`）、最后一个 slug 被别人占了。末尾**整棵 `content/` 树**逐文件比字节 |
| `TestTheRustApiRefusesACreateItCannotMake` | 7 条拒绝（空文档、无 kind、未知 kind、坏 status、scheduled 无日期、typed slug 撞车、`If-Match`）逐字比句子；末尾断言**没写出任何文件** |
| `TestTheRustApiRefusesToCreateInAReadOnlyProject` | `--write` 关掉时 405 `read_only`，且磁盘没动 |

三件让这类“写”能比的办法：

1. **drain 三样本来就会不同的东西**：刚铸的 id（26 位 ULID 文本）、`created_at`/`updated_at`、以及由它们算出的
   `sha256:` 摘要，换成**同长度**的占位符（铁律 #41：Go 的 writer 时钟不可注入——`file.NewWriter` 里
   `now: time.Now` 写死，只能归一化，不能冻结）。同长度是故意的：体长不同就还是红。
2. **每一侧先对自己的文件负责**（铁律 #51）：201 体里的 `id`/`locator`/`revision` 必须指向**这一侧**刚写的文件，
   `ETag` 必须是这份文件摘要加引号，`Content-Length` 必须等于体长，`created_at` 必须是两分钟内的一个真实时刻。
3. **不等时打 `%q`**（铁律 #52）：CRLF 那一类差分用 `%s` 打出来一模一样，只有 `\r` 藏着；`differ()` 打
   “第一个不同字节的位置 + 两边各 40 字节的 `%q` 窗口”。

**反证两次**：`layout_body` 里加 `replace("\r\n","\n")` → **答案仍然相等**，但**文件不等** → 红（铁律 #28 的理由）；
去掉 ETag 的引号 → 每一条 201 都红。两次都还原后复跑全绿（铁律 #30）。

### 本轮抓到的真差分：正文的行尾是**读**的事

CRLF 那条一上来就红：Go 的答案 `body:"one\ntwo"`，Rust 的 `body:"one\r\ntwo"`。
第一反应“写入时该把 `\r\n` 归一成 `\n`”是**错的**：Go 的 `layoutBody` 只 `strings.Trim(raw,"\r\n")`，文件里
就是 `one\r\ntwo`。归一化发生在**读**：`frontmatter.Parse` 用“正文区域第一个 `\n` 前面是不是 `\r`”定 `eol`，
再让 `joinLines` 把每一行尾的 `\r` 去掉。Kite 落的文件在 front matter 后总有一行空行，所以区域的第一个字符
就是 `\n` → `eol="\n"` → CRLF 变 LF；而没有 front matter 的文件（区域从正文开始）会保住自己的 CRLF。
Rust 侧对应的是 `item::decode` 的 `body_of()`（D80），两个单测分别钉住这两种文件。

### e2e 第十次归因：**红名单一模一样，红的原因全换了**

仍是 **13 红 / 5 绿**（3.2m，`--workers=1`）。但解开 `editor.spec.ts:16` 的 trace 读 `*.network`，非 GET 只有两条：
`POST /api/v1/contents -> 201`、`POST /api/v1/wordcount -> 200`；剩下的 `>=400` 是
`GET /account -> 501`、`GET /publish -> 501`、`GET /contents/<id>/media -> 501`。
也就是说**真编辑器的第一次保存已经走 Rust 落地了**，这一屏现在只差三条还没搬的读路由。
红数不动 ≠ 没进展（§7-16 的第三例；前两例：S21b 的词数、S21a 的 Skim）。

### 本轮的地雷

- 铁律 #50：正文的 `eol` 由“区域第一行的行尾”决定，**写路径不要自己归一化行尾**。
- 铁律 #48（再次）：`Item.meta` 的插入序不是文件序，`encode_new` 必须先排序。
- 铁律 #51/#52：每侧对自己负责；差异用 `%q` 打。
- 铁律 #44–#46：`impl RngCore` 要按名 import；`serde_yaml::Value::from(f64)`；`Value::Object(map)`。
- 铁律 #53：本轮只 `rustfmt` 了碰过的六个文件（`create.rs`/`wire.rs`/`item.rs`/`codec.rs`/`paths.rs`/`time.rs`），
  全仓 `cargo fmt --check` 仍有存量 diff，单独一刀清。

### 下一片（已侦察；同一天就搬了，见 §5.18）：`PUT /contents/{id}`

Go 的顺序（`internal/api/write.go:68` `handleUpdate`）：`writable` → **`requireIfMatch`**（空 → **428**
`send the revision this edit was made against`；`*` → 400 `* would overwrite whatever is there; send a revision`；
否则去两边引号）→ `decodeDraft` → **`view.Reader.Get(id)`**（索引里的 now 值，取不到就 `failErr`）→
**kind 不可改**（`draft.Kind != "" && != existing.Kind` → 400 `field:"kind"` `an update cannot change the kind`）→
`draft.contentOf(id)` 且 **`Kind`/`Locator`/`CreatedAt` 全部改用 existing 的**、`Meta = keepTypes(sent, existing.Meta)` →
`PutContent{IfRevision}` → `Get` → 200 + `ETag`。

writer 侧（`putContent` → `settle` → 读当前文件 → `checkRevision` → `stamp` → `Validate` → **`Encode(t, item, current)`**）：

- **`settle` 不换地址**：stored locator 胜出（create 里已实现这条分支，今天第一次真的用上）。
- **`If-Match` 比的是文件字节的 sha256**，不是索引里的 `revision`；不一致 → `ConflictError{ID,Expected,Actual,Theirs=current}` →
  409 `{error:{code:"conflict",message:"this item changed since it was loaded"},conflict:{expected_revision,actual_revision,theirs}}`
  + `ETag`；`failConflict` 先 `reread`（刷新索引）再 `Get` 取 `theirs`，并且 **`ActualRevision` 最后取 `theirs.Revision`**（索引里那个）。
- **文件不存在**且带了 `If-Match` → 404 `<locator> does not exist`。
- **`stamp` 在更新时不写 `created_at`**，只在文件本身声明了 `updated_at` 时才动它（`Declares`）。
- **`Encode` 吃 `existing`**：`frontmatter.Parse` → `doc.SetAll(writeOrder,…)` → 删掉不声明的
  `published_at`/`deleted_at`/`legacyDraft`/`legacySummary` → 逐个 taxonomy `Set|Delete` → meta 按**键序**
  `Set`（值 `null` 时删掉已有且非 null 的键）→ `SetBody(layoutBody(...))` → `Bytes()`。
  也就是说 **`PUT` 要的是一份会编辑的 front matter 文档**，而 Rust 的 `frontmatter::Document` 今天**只读**。

所以 S22 的真正工作量在 `kite-site`：把 `frontmatter::Document` 从“读”改成“保形编辑”
（`set`/`set_all`/`delete`/`set_body`/`declares`/`bytes`，保留注释、键序、行尾、引号风格，
复用 S20 的 `yaml::Doc` 能力）——目前 `yaml::Doc` 只服务 `kite.yaml` 的**块链式**映射，
离一个 front matter 文档（分隔符 + mapping + body）还差一层。TOML：`POST` 碰不到，`PUT` 会碰到（§7-12）。

## 5.18 S22:`PUT /api/v1/contents/{id}` —— 第一份“会编辑的 front matter”

**验收 oracle**：两侧各一份项目，先各自创建一条（POST），再对同一份“整表单”做 5 次编辑、
对一份手写 fixture 做 3 次编辑、对 6 种拒绝各做一次。每一步比 **status + Content-Type + Cache-Control +
Content-Length + body（drain 后）+ ETag（drain 后）+ 落盘文件字节（drain 后）**，
并且每一侧先对自己负责（`revision == sha256(自己的文件)`、`ETag == "revision"`、`id`/`locator`/
`created_at` 不动）、`updated_at` 必须是自己刚写的那一刻（铁律 #62）。
文件：`internal/serve/update_parity_test.go`（~460 行，3 测试 / 8 编辑 / 6 拒绝）。

### 刀一：`frontmatter::Document` 从“读”改成“读 + 保形编辑”

这是三刀里最大的一刀，因为**它要把 S20 的 `yaml::Doc` 拉到第二个用户身上**。

- 内部结构：`Document { map: Mapping, body: String, has_front_matter: bool, raw: Vec<u8>, bom: bool,
  eol: &'static str, front: yaml::Doc, new_body: Option<String> }`。
  **front matter 块直接交给 `yaml::Doc`**（与 `kite.yaml` 同一个编辑器），body 只存一个 `new_body`。
- `bytes()`：**不脏就把 `raw` 原样吐回来**（`raw.clone()`，一个字节也不重排）；脏了才
  `BOM? + "---" + eol + front.bytes() + "---" + eol + body`（分隔符条件 `!front.is_empty() || has_front_matter`）。
  这条“不脏就不写”是全部保形性的源头：没改的东西不可能被改坏。
- body 的行尾：`join_lines(region, eol, terminated)`——逐行 `strip_suffix('\r')` 再按**文的** eol 拼回去。
  没有 front matter 的文件 body 保留原字节（CRLF 还是 CRLF）。
- TOML（`+++`）今天**明确拒绝**：`frontmatter: TOML front matter is not read by this implementation`。
  Go 有 `tomlFront`（`nested keys in TOML are not edited`），所以这是**已知缺口**（§7-56）。
- 16 个单测：不脏逐字节、改一行只花一行、注释跟着活、无 front matter 的文件 `set` 之后长出块、
  CRLF 文件编辑后仍是 CRLF、BOM 不掩 `---`。

### 刀二：`update.rs` + 路由

- `pub async fn put(state, headers, id, body) -> Response` 镜像 `handleUpdate` 的顺序：
  `writable` → `require_if_match`（428/400/去引号）→ `decodeDraft` → 索引 `Get` → kind 不可改 → 
  `item_of(draft, existing)` → 读当前文件 → **revision 比文件字节** → `stamp` → `Validate` → `Encode` → 写盘 → 
  重新 `decode` 落盘字节 → 200 + `ETag`。
- **`require_if_match` 返回 `Result<String, Box<Response>>`**（clippy `result_large_err`）。
- **`conflict(...)`** 的 `theirs` 是从**磁盘字节**重新解码的 wire item，`actual_revision` 取自它、`ETag` 用 actual。
- `item_of`：`id`/`locator`/`kind`/`created_at` 来自 existing，`updated_at` 为 0，只有
  `declares("updated_at")` 时才填 `now_millis()/1000`——**更新永远不写 `created_at`**（Go 同）。
- 答案从**落盘的字节**重建：写完再 `item::decode`，而不是把请求里的 item 回显——
  “保存写下的”和“读者将看到的”必须是同一份字节。

### 刀三：`keepTypes` 的 Rust 等价物

Go 会在 meta 里把“draft 原样送回的 `time.Time`”恢复成时间类型（`keepType` 逐层递归）。
Rust 没有 `time.Time`，于是用**文本相等**判定：

```
file 里该键是裸标量 (doc.bare)  且  yaml_timestamp(旧文本) == 送来的字符串
  ⇒ Value::Stamp(送来的字符串)   // 裸写
否则 ⇒ Value::from_yaml(String)   // 普通字符串
```

为此把 `time::yaml_timestamp` 定型成 yaml.v3 四 layout 的镜像（§7-54）：`T`/`t` 后必须有 zone、
空格分隔则**不得**有 zone、仅日期 → 午夜 UTC、分数超 9 位截断（`time.Parse` 截到纳秒）。
`date_text` 8 参踩了 clippy 的 7 参阈值 → 日期/时刻打包成 tuple（铁律 #58）。

**结果：这条开销只影响读模型，不影响文件**——yaml.v3 写“看着像时间的字符串”本来就不加引号（铁律 #63），
所以文件里看不出“保住了类型”与“退化成字符串”的区别。真正的验证点在语料里：`event: 2026-01-02T03:04:05Z`
改与不改，两边文件都得是同一行裸时间。

### 对拍修掉的两个真 bug

1. **slug 漂移**：`settle` 的 holder 把自己算进了 `located`，第二次整表单保存（slug 空、标题不变）
   把自己的 slug 当占位 → `second-title-2`（铁律 #61）。
2. **fixture id 撞内置**：`…YZ900` 是 `newProject` 的 about 页，Go 侧直接 500（铁律 #60）。

### 反证（三次）

- `codec` 写 `time::text`（秒）而不是 `text_nanos` → 文件差一个 `.12`，红。
- `update.rs` 把 `updated_at` 写成 `created_at` → **文件对比绿**（两侧都被 drain 成同一个占位）→ 
  于是补 `stampOf`（从文件里读回来、必须是刚过去的两分钟）再反证 → 红。铁律 #62 就是这么来的。
- `impl_parity_test.go` 里 `PUT` 那一行“未搬”的 501 断言：PUT 已经能答了，而且非 `--write` 时
  答案是 **405 `this server is read only`**（Go 也用 405，不是 403）——换成 `DELETE`。

### 验证

- Go：`go test ./internal/serve/ -count=1` **整包绿**（45 个测试，33s）；`go vet` 干净；`gofmt -l` 干净。
- Rust：`kite-site --lib` **134 passed**、`kite-cli --bins` **93 passed**、clippy `-D warnings` 干净。
- `cargo fmt --check` 仍只有存量 diff（§7-52），按铁律 #53 不在这一刀里清。

---

## 5.19 S23:`GET /api/v1/contents/{id}/media` —— 第一条看**内容目录**而不是索引的读

**验收 oracle**：两侧各一份项目，bundle 目录里放上要的/不要的东西，比 **status + 头 + body**；
再比一份单文件条目（`{"bundle":false,"items":[]}`）与一个不存在的 id。
文件：`internal/serve/media_parity_test.go`（2 测试）。

### 为何它便宜：整条链不需要主题，也不需要写

Go 的链是 `Site.Bundle(owner)` → `file.MediaDir(kind, locator)` → `build.BundleFiles(root, dir)` →`fs.Stat` 补 `Size`。
三份逻辑全部只是“文件名与大小”，所以这是第一片能完全脱离渲染与写盘的读（与 S21a 的 `skim` 同一个道理）。

### 刀一：`kite-site/src/bundle.rs`（~260 行 / 4 单测）

- `File { name, path, size }`；`files(root, dir)`：`metadata` 不是目录 → 空表（Go 的 `fs.Stat` gone 就 skip）。
- `walk` 递归按名排序（`entries` 先排序再下降），跳过：隐藏目录/隐藏文件、`.md` 源（`EqualFold`，所以 `README.MD` 也跳）、
  子目录里有 `index.md` 的（那是别的条目的 bundle，不是这一份的文件）。
- `type_of(name)`：**24 条 MIME 表**，查表前 `to_ascii_lowercase`（Go 在调用侧 `strings.ToLower(filepath.Ext(name))`）。
- `paths.rs::media_dir(kind, locator) -> Option<String>` = `LayoutBundle && !is_markdown(locator)` 的那个三元式。

### 刀二：MIME 表按**本机 Go 实测**镜像（不是按 RFC 猜）

`mime.TypeByExtension` 在 Windows 上读注册表，所以它是一个**操作系统相关的函数**。探针实测（`D:/aaa/tmp/mimeprobe`）：
`.woff`/`.woff2` → **空**（Windows 没有这项），`.csv` → `application/vnd.ms-excel`（Linux 上会是 `text/csv`）。
Rust 表照本机结果写，`type` 为空时 `skip_serializing_if` 整格省掉——与 Go 的 `omitempty` 同形。
**这是本迁移里第一处「契约依赖构建机器」的地方**（§7-57）。

### 刀三：`kite-cli/src/media.rs`

`list(state, id)`：`row_of` 查索引 → 找不到 kind 时答空 `MediaList`（`bundle:false`）→ 有 kind 就 `bundle::files`。
`join()` 镜像 `path.Join`（6 条断言：空段、重复斜杠、`..` 不折回）。
`contents::row_of` 从 `GET /contents/{id}` 里抽出来共用——两条路由的 404 是同一句话。

### 反证（两次）

1. 去掉 `|| is_markdown(&name)`（PowerShell 改的，**又带进 BOM**）→ 红：列表里多出 `index.md`。
2. `out.sort_by(|a, b| a.0.cmp(&b.0))` 翻成 `b.0.cmp(&a.0)` → 红：`logo.SVG` 打头、整个顺序倒过来。

改源码被 BOM 咬是**本会话第二次**（铁律 #59 复发），修法照旧：`ReadAllBytes` 看前三字节 `239,187,191` →
`WriteAllText(…, UTF8Encoding($false))`。结论写进纪律：**能让 edit 工具改的就别用 PowerShell 改源码**。

### 验证

Go 整包绿 43.4s；`kite-site --lib` **138 passed**（+4）；`kite-cli --bins` **94**；clippy `-D warnings` 干净。

---

## 5.20 S24:`GET /api/v1/account` 与 `/account/avatar` —— 第一份“描述使用者”的答案，以及被它逼出来的第一道门

**验收 oracle**：`internal/serve/account_parity_test.go`（2 测试）：
① 无账号（开放 studio，`--write` 两种）→ 逐字节；② 账号 + 名字 + 图片（`auth.SetPassword`/`SaveProfile`/`SaveAvatar` 写到项目里）→ 
匿名 401、签名后逐字节、图片的头与字节、删图后的 404；③ 环境账号（`KITE_ADMIN_USER` + `_PASSWORD_HASH`）→ `source:"environment"` 与 `editable:false`。

### 刀一：账户读侧的形状

`AccountInfo` 的字段序 = Go 的字段序（逐字节比）：`protected, user, source, editable, removable, profile_editable,
min_password_length, profile, avatar, session`。四格是**算**出来的，不是读出来的：

- `protected = account.is_some()`
- `editable = profile_editable`，且 `Source::Environment` 恒 `false`（部署给的密码不能从界面改）
- `profile_editable = writable`（`--write`）
- `removable = editable && may_open`（`may_open` = `!reachable_from_elsewhere(addr)`，与 Go `guard.Loopback` 同规则）

`session` 只有**签名者本人**才看得到，且 `expires_at` 是从 token 里读回来的那一刻（不是“现在 + 1 小时”），`remembered` 来自 claims 的 `r`。

### 刀二：图片——地址、类型、字节

- 地址 `/api/v1/account/avatar?v={sha256 前 6 字节 = 12 hex}`：图换了地址才会换，所以能 `immutable` 缓存一年。
- 类型**按字节嗅探**（PNG 签名 / JPEG 三字节 / GIF87a|GIF89a / RIFF+WEBP），不看文件名；SVG 不在四种之内。
- 404 是 `not_found` / `no picture has been chosen`；200 带 `ETag`、`Cache-Control: private, max-age=31536000, immutable`、
  `x-content-type-options: nosniff`、`content-security-policy: default-src 'none'`。

### 刀三：**这道对拍抓到的是一个真缺口——Rust 端口没有门**

第一版测试断言“匿名的 `/account` 是 200 + `protected:true`”，结果**两边都是 401**：Go 的 `allow()`（`api.go` 的中间件）
在路由之前就把未签名的人挡掉了。也就是说，`/account` 是**第一条只有签名者能读**的路由，而 Rust 侧一行门都没有。

于是补了 `api::gate`：`state.account` 存在且路径不在 `PUBLIC`（`/openapi.json`、`/setup`、`/auth/session`、`/auth/login`、`/auth/logout`）
→ 无有效 cookie 就 401 `unauthorized` / `sign in to continue`。位置在**路由之前**（与 Go 的 `allow` 同），因为“不让进”不该先告诉对方哪个端点存在。

**它逼出的第二个教训：反门是观测不到门的。**前端的 Go 自己会拦，所以“经前端比 401”只验了 Go 的门。
反证（把 gate 改成恒 `None`）**第一次是绿的**——这正好证明前端的门挡住了。改成 `askRust()`（直连子实现端口）之后反证才红：

```
the port behind the front answered an anonymous caller 200 {"protected":true,"user":"admin",…}
```

> 纪律：`--impl` 期间，**父进程拥有的东西（会话门、跨站检查、错误形状）在父进程那一侧永远验不到**；
> 要验子端口自己的行为，只能绕开前端直连。

### 反证（两次，都在直连之后）

1. `gate` 恒放行 → 直连 401 变 200（上面的输出）。
2. `version()` 从 `sum[..6]` 改成 `sum[..5]` → `avatar` 地址 12 hex 变 10 hex，`sameAnswer` 红（`…?v=e94797aa98f3` vs `…?v=e94797aa98`）。

### 顺手闭掉的旧尾巴

§7-24 说“Rust 没验过 `remember`”：本轮用 `guard.SignIn(…, remember=true)` 真签一次，`remembered:true` 两侧逐字节相同，
所以 `Claims.r` 的解析已经验过（**铸造**仍未搬：`POST /auth/login` 还在 Go）。

### 验证

- Go：`go test ./internal/serve/ -count=1` **整包绿 35.4s**；`go vet` 干净；新文件 `gofmt` 干净。
- Rust：`kite-cli --bins` **97 passed**（+3）；`kite-site --lib` 138；clippy `-D warnings` 干净。
- `rustfmt -- --edition 2024` 报 `Option 'edition' given more than once` → 继续用 `rustfmt --edition 2024 <files>`。

### 仍未搬（下一片）

`PUT /account/profile`、`GET|PUT|DELETE /account/avatar` 的写面、`PUT|DELETE /account/credentials`、
`DELETE /account/sessions`——它们是**第一条要改密码的写路径**（argon2id 铸盐 + session 轮换），比 `/account` 读贵一档。
再往后是 `DELETE /contents/{id}`（trash+restore）与 `POST /contents/{id}/media`（32 MiB 上传）。

---

## 5.21 S25:`--impl=rust` 的"写后即读"——两道门，一道在代理，一道在打开数据库的方式里

**症状**：`editor.spec.ts:16`（E2E）在 `Ctrl+S` 之后 `GET /contents/{id}` 得 404，而文件确实写下去了。
Rust 侧的日志也证实 GET 到了子进程、子进程答 404。

### 层一：Go 转发器写后不刷新读模型（已修）

Go 自己的 handler 有 `View.Refresh`（`internal/api/source.go:102`），注释写得明白：
*等 watcher 会让"写完立刻读"读到客户端的上一刻*。但 `newForward` 没有——写发生在**另一个进程**里，
Go 的索引要等文件 watcher（`settle = 120ms` 之后全量 reconcile），没有 watcher（`--watch=false`）时则**永远**不刷新。

**修法（D104）**：`newForward(upstream, src SiteSource, log)` 加 `ModifyResponse`：
`isWrite(resp.Request.Method) && resp.StatusCode < 300` → `src().Refresh(ctx)`；失败只记日志（答案已经发出去了）。
`isWrite`：`GET`/`HEAD`/`OPTIONS` 为假。

**新对拍**：`impl_parity_test.go::TestTheRustApiWritesSomethingTheFrontCanReadAtOnce`
（先 `GET /contents` 一次，再 POST，再 GET 那一条）。
**反证**：`refresh != nil && false` → 红（`a read straight after the write got 404`）；还原 → 绿。

### 层二：Turso 看不见另一个进程写进 `-wal` 的行（已修）

Go 侧修完，targeted e2e **仍然红**：`GET` 到 Rust 还是 404。手工复现（`D:/aaa/tmp/repro2`）：
`kite index` 重建索引后，**运行中的** Rust 读者列表里没有新条目、单条 404；**新起一个进程**则全见。
`dbdump.go`（modernc sqlite）读同一个库：数据全在，`journal_mode = wal`。

**三次误判**：

1. "Turso 没开 `experimental_multiprocess_wal`"——文件 stamp 换了之后重开也没用，说明问题不在开关。
2. "`index.db` 的 len/mtime 没变"——对，写全落在 `index.db-wal`（`index.db` 冻在 61440），于是 stamp 加上了 `-wal` 的 len/mtime。
   **stamp 确实变红了、也确实重开了，还是 404。**
3. 于是才发现真正的机制（`turso_core/src/database.rs:1382-1446`）：**Turso 有一个进程级 `DATABASE_MANAGER` 注册表**,
   键是文件的 `(dev, ino)`，值是 `Weak<Database>`。`Builder::build()` 打开同一个文件时，只要那个 `Weak` 还能 upgrade，
   **它就把旧对象原样还给你**——连同里面那份陈旧的 WAL 视图与页面缓存。

所以"重开"这个动作在**旧 handle 还活着的时候**等于什么都没做。

**修法（D105）**：`connect()` 里把 `*slot = None` 放到 `Builder::build()` **之前**——先放掉，再打开。
一句话：*一个在这里被放手的 handle，才是下面这次打开真正会重读的 handle。*

**证据**：repro2 连续三轮（eighth/ninth/tenth 探针）`list` 与 `GET` 都立刻可见；
`TestTheRustApiWritesSomethingTheFrontCanReadAtOnce` 加上"先读一次"之后，把 `*slot = None` 挪回打开之后
→ 红（`a read straight after the write got 404: {"error":{"code":"not_found","message":"content: not found: 01M885PK…"}}`），
挪回之前 → 绿（三次 `-count=3` 全 PASS，0.24s/次）。

### 为什么这仍然是"Rust 写法"

不是照抄 Go 的 `Refresh`：Go 修的是"我有索引，写完自己刷"；Rust 这一侧的事实是**索引不是它的，它只是个读者**。
读者能做的只有一件事——**在文件换了的时候真正重新打开**。所以两边各修各的语义：
父进程负责"写完的那一刻，索引必须已经跟上"，子进程负责"我手上这把 handle 只对某个版本的文件负责"。

### 验证

- Go：`go test ./internal/api/ ./internal/serve/` 绿（29.4s / 18.8s）；`gofmt -l` 干净。
- Rust：`kite-cli --bins` 97 passed；clippy `-D warnings` 干净；`rustfmt --edition 2024 db.rs`。
- e2e（`--workers=1`，3.8 分钟）：**10 failed / 8 passed**（上轮 13/5）。
  **剩下的 10 条全部是"未移植端点"的回响**，不是新 bug：
  `/publish` ×4（`Save options` 按钮要 `canPublish` 为真，而它读 `/publish`）、`POST …/media` ×2、
  `DELETE /contents/{id}` ×1、`/apps` ×2、`PUT /account/credentials` ×1。
  ```
  10) session.spec.ts:5  -> expect(set.status).toBe(200)  Received: 501
  not ported yet: POST /api/v1/contents/01M885BV2VQR0E56PVEDTEQVDA/media
  ```

---

## 5.22 S26:回收站——`DELETE /contents/{id}` 与 `POST /contents/{id}/restore`

**这一刀的形状**：两个端点、一个函数。`delete` 与 `restore` 的差别只有一个布尔——`deleted_at` 是写进去还是拿出去，
`updated_at` 跟着走，其余字节一律不动。所以 `trash.rs::change(state, headers, id, deleted: bool)` 只有一份，
两个公开函数各传一个值；`ChangeSet`/`apply` 那一整套 Go 的写管道没有搬，因为 Rust 今天每一次写都是“读源文件 → 改 → 保形重编码 → 原子写”。

**顺序是语义，不是风格**：Go 的 `deleteContent` 先 `checkRevision` 再看 `DeletedAt != nil`，所以
“拿旧 revision 删一个已删条目”是 **409 conflict** 而不是 400 is already deleted。这一条对拍里专门有一格
（`stale := trunkTag(t, p.goRoot)` 在删除**之前**取），两侧逐字节同答。反过来的顺序在两边都自洽，但线上行为不同，
一个编辑器会看到“冲突”和“它已经在回收站里了”两种完全不同的提示。

**保形**：soft delete 走的是 `codec::encode(&item, &kind.taxonomies, &current)`，也就是 S22 那一套“以磁盘上的字节为准，只改动了的值”。
对拍里钉的三样是作者写过就再也写不出来的东西：值后面的注释（`extra: kept   # the author's note`）、
`summary`、以及 `id`。**但 legacy `draft: true` 会丢**——两侧的 codec 都丢（Go 也一样），所以它不在保留清单里，
这条写进了铁律 #72，免得下一轮有人“修”成一个只有一侧过的测试。

**条目 revision 取谁**：`revisionOfFile` 读 `kite.yaml`（settings 用），条目对拍必须自己哈希条目文件（`trunkTag`）。
拿 settings 的 revision 去删条目，两侧会一起 409——测试自己错了，看起来却像实现错了。铁律 #71。

**验证**：`trash_parity_test.go` 两条（往返 + 四种拒绝）；反证 `deleted_at = ...` → `existing.deleted_at` → 红
（`the files differ … go: "…deleted_at: 0000-00-00T00:00:00Z\n---\n\nOl" rust: "…---\n\nOld body.\n"`），还原 → 绿 11.1s；
targeted e2e `list.spec.ts` **2 passed**（含之前红的 `:57` 批量删除冲突文案）。

---

## 5.23 S27:上传——`POST /contents/{id}/media` 与 `POST /media`

**一个端点两种归属**：有 item 就落在它的 bundle 里（`MediaDir`），单文件条目和站点自己的文件都落在 `static/uploads`；
站点媒体（`POST /media`，主题设置里的 logo 那种）没有 owner。答案里的三个地址各自负责一件事——
`path` 是仓库里的位置，`link` 是进 markdown 的那串，`url` 是发布后浏览器走的那条——而 `static/` 是**发布在站点根**的，
所以站点媒体的 `link` 是 `/uploads/x.png`（`static/` 被摘掉）而不是 `/static/uploads/x.png`。这一格对拍里钉死了。

**名字冲突不覆盖**：`firstFree` 的规则是 `name`、`name-2`、`name-3`…，序号在扩展名之前（`archive.tar.gz` → `archive.tar-2.gz`），
上限 1000 次。这条对拍跑了两遍同一张图：第二张必须叫 `harbour-2.png`，且两张都在磁盘上，两张都被 `GET …/media` 列出来。
**重名不覆盖是约定，不是实现细节**：作者已经贴进正文里的链接不能因为再上传一张同名图就指向别人。

**multipart 的坑（铁律 #74）**：axum 的 `DefaultBodyLimit` 是个 **Layer**，扩展里放的键是 `DefaultBodyLimitKind`；
往 request 的 extensions 里插 `DefaultBodyLimit` 本身**不会报错也不会生效**，于是 2 MB 的默认上限留在那儿，
33 MiB 的上传在流里报错，被我的“读到错误就 500”映射成了 `internal`。对拍第一轮就是这么红的（go 413 / rust 500）。
正解：`DefaultBodyLimit::disable().apply(&mut request)`，然后自己在 chunk 循环里守 32 MiB。

**33 MiB 那一格比的是代理**：Rust 子进程读到 `maxUpload+1` 就答 413，剩下的 body 不读（Go 的 `io.LimitReader` 也不读），
所以这条断言同时验证了“父进程的 `ReverseProxy` 会把一个提前作答的 413 原样送到客户端”。它绿了，这是 S25 之后第二次
“转发边界自己也得对”的证据（#75）。

**已知缺口（§7-63）**：Go 在上传时会调 `img.WithoutLocation`——手机照片里的 GPS 会被抹掉（JPEG/PNG/WEBP/HEIF 四种容器，
941 行）。Rust 侧**没搬**，所以 `location_removed` 恒为 false，上传的原样落盘。对拍里用的都是没有元数据的字节，
并把这个缺口写在文件头的注释里。**Rust 独自开门之前必须补**，否则“同意的发布”会带着作者家的坐标。

**验证**：`media_upload_parity_test.go` 三条（bundle 上传 + 重名、站点上传、拒绝四连：类型/无文件/超限/无此 id）；
`media.rs` 单测加了 `base_name`（浏览器发来的整条 Windows 路径）与 `free_name`（重名、`archive.tar.gz` 的序号位置）。
Rust：`kite-cli --bins` 100 passed、`kite-site --lib` 138 passed、clippy `-D warnings` 干净。

---

## 5.24 S28:`GET /publish`——"内容走到哪了"问的是仓库,不是站点

**为什么先它**:editor 剩下 3 条红全卡在同一处——`usePublish` 读 `/publish`,501 让 `canPublish` 为假,
Ship button 不渲染,`Save options` 里的"Save without publishing"点不到。这个端点不开门,编辑器的写面就有一半摸不到。

**它没有"一次发完"的形态**:`publisher.State()` 是**六步递进**,每一小步都可能改变下一步是否成立,
所以 Rust 侧照的是**同一个顺序**,不是同一个函数:

1. 不是 git 仓库(或根本没装 git)→ `committed/pushed/deployed = not_applicable`,但**有** `checked_at`;
2. `branch` = `symbolic-ref --short -q HEAD`(detached 时为空);
3. `remote` = `rev-parse --abbrev-ref @{upstream}` 按首个 `/` 切;没有 upstream 就 `git remote`:
   含 `origin` 取 `origin`,只有一个取它,**否则空**(几个 remote 选哪个是作者的决定);
4. `dirty` = `status --porcelain=v1 -z --untracked-files=all -- <六个路径>`;失败 → 填 `last_error` **提前返回**;
5. 脏列表空 → `committed = done`;
6. `divergence` = `rev-list --left-right --count branch...remote/branch`(**不 fetch**);失败/无分支/无 remote
   → `pushed = deployed = not_applicable` 并**提前返回**(`committed` 保留);成功且 `ahead == 0` 且不脏 → `pushed = done`。

**顺序即语义**:第 4 步失败时不能继续问 divergence(那会把一个读不出来的仓库报成"已经推上去了"),
第 6 步失败时不能把 `pushed` 留成 `pending`(那是"还没推",事实是"不知道往哪推")。
两种提前返回都是**答案的一部分**,对拍里各有测试(detached、多个 remote)。

**两种"没有仓库"只差一个字段**:非仓库有 `checked_at`(确实看过了),`publish.publisher: none` 没有
(根本没东西可看,`handlePublishState` 在 `Publisher == nil` 时直接返回)。对拍就靠这一格区分两条路。

**porcelain 不能 trim**(行首空格是数据):一条 porcelain 记录是"两位状态 + 空格 + 路径",
未暂存的改动第一位就是空格;`trim()` 会把每个字段左移一格,列表里第一个路径被**改名**。
所以走 `read_raw`,`-z` 切分后取 `entry[3..]`,并用 `from_utf8_lossy`(Go 的 JSON 编码器也把非法字节换成 U+FFFD)。

**只报六个路径**(`content` `static` `themes` `plugins` `kite.yaml` `kite.lock`):一个没提交的 `README.md`
是作者的私事。把整棵工作树报上去,面板就会声称要提交它永远不提交的东西——这两条对拍里都钉了
(把 `README.md` 写脏,`dirty` 仍只有那一个 `content/` 下的文件)。

**`git` 怎么调**:一律跑二进制(用户仓里的 helper/hooks/LFS/签名不能被库替代),`git -C <root>`,
`LANGUAGE=en`(消息是按文本匹配的)、`GIT_TERMINAL_PROMPT=0`、`SSH_ASKPASS_REQUIRE=never`、`GIT_ASKPASS` 指向
`.kite/no-askpass`、`GIT_SSH_COMMAND=ssh -o BatchMode=yes`(仅用户未设时)、只读命令加 `GIT_OPTIONAL_LOCKS=0`,
以及 **stdin = null**——最后这条是本轮最贵的教训(铁律 #77):继承来的 stdin 正是父进程那个 `--exit-with-stdin`
管道,`git` 起来就不退出,现象是 `GET /publish` 挂死、单跑二进制又完全正常。

**错误只有两种名字**:`no_credentials`(靠 stderr 文本认:`terminal prompts disabled` / `could not read Username` /
`Authentication failed` / `Permission denied (publickey)` …)与 `git_failed`(其余,`detail` = `git <args>: <stderr>`)。
后者不是分类癖:前者要告诉作者"去终端跑一次让 credential helper 存下来",后者只能原样转述 git 的话。
Go 侧还有 30s / 5min 两个超时,没搬——`State` 全是不联网的读,超时留给 `POST /publish` 那一刀一起做。

**已知缺口(§7-65)**:`deployed` 恒为 `not_applicable`。Go 这里要问两处:GitHub 的 deployments API(带额度管理、
缓存、暂停)与站点自己的 build stamp(10s 超时、`?t=<base36 nanos>` 绕缓存、`_kite.json` 解码、按 head 包含关系判 done)。
那是一个自带状态机的独立切片,塞进这一刀会让"仓库读得对不对"与"部署到没到"两个失败模式绑在一起。
面板上的文案碰巧正好:`publish.deployedUnknown` = "your host does not report this"——
不会诈称"未部署",所以这一格先留白比编一个 pending 诚实。

**验证**:`publish_parity_test.go` 六条——干净且已推 / 脏→提交后 ahead=1 / 非仓库 / `publisher: none` /
detached HEAD / 多 remote 无 upstream,每条都比整份 body(仅 `checked_at` 整字段 blank)并单独断言
`checked_at` 能被 `time.RFC3339Nano` 解析。建的仓库一律 `git -c user.name=… -c user.email=… -c commit.gpgsign=false`,
**不读也不写**跑测试那个人的 git 配置(一个全局 `commit.gpgsign` 会让提交等钥匙)。
Rust:`kite-cli --bins` 103 passed,clippy `-D warnings` 干净;服务对拍 59 条全绿;e2e `editor.spec.ts` **9/9**。

---

## 5.25 S29:`POST /publish`——"看"和"做"在同一个请求里,409 有三种

**为什么是它**:`publish.spec.ts` 是 e2e 清单里最后一条"用户按下一个按钮、仓库真的动了"的屏幕。
S28 搬完 `GET /publish` 之后 `canPublish` 亮了、Ship button 在,按下去打的却是 501。

**它不是两个端点,是一个端点的两段**(与 `POST /publish/preflight` 共用同一份 `plan()`):

1. `available()` 假 → `git_missing`;`rev-parse --git-dir` 失败 → `not_a_repository`;
2. `--show-superproject-working-tree` 有输出 → `submodule`;`symbolic-ref -q HEAD` 失败 → `detached_head`;
3. `IN_FLIGHT` 五个标记(`MERGE_HEAD`/`REBASE_HEAD`/`CHERRY_PICK_HEAD`/`REVERT_HEAD`/`BISECT_LOG`)→ `operation_in_flight`;
4. `check_paths`:路径必须在项目里(`../`、绝对路径 → `git_failed`,"refusing to publish a path outside the project: …"),
   再按 porcelain 算**要提交的路径**;一个都没有 → `nothing_to_publish`;
5. `diff --name-only --cached` 非空 → **warn** `staged_elsewhere`(作者暂存的东西会跟着这次提交走,他得先知道);
6. `check_lfs`(属性表里有 `filter=lfs` 而 `lfs version` 不认识 → `lfs_missing`)、
   `check_sizes`(>100MB 拒、>50MB warn)、`check_remote`(没有 remote → warn `no_remote` 且不 push;
   behind>0 → warn `remote_moved`,**不 fetch**,看的只是本地那份 remote-tracking 分支)。

**三种 409 是三种不同的话**(D112):`publish_refused`(problems,`message` = 第一条的 `detail`)、
`publish_needs_confirmation`(有 warnings 且没 `force`)、`publish_failed`(`apply` 回来时带着 plan + 那一刻的
`done` + `problem`)。体形是 `{error:{code,message},plan?,done?,problem?}`,**不是** `api::fail` 的
`{error:{code,message,field?}}`——所以走 `api::succeed_with(CONFLICT, Refused)`;共用的是 `go_escape` 与尾换行,不共用形状。

**`skip_hooks` 不是 `--no-verify`**(D111):`git commit --no-verify` 只跳过 `pre-commit`/`commit-msg`,
它仍然用**真实 index**——作者暂存的东西会被卷进这次提交,而这次提交的语义是"只提交我点名的那些路径"。
所以照 `escape.go`:`GIT_INDEX_FILE=<gitdir>/kite-publish.index`(`Scratch` 的 Drop 删 index 与 `.lock`)→
`read-tree <old>`|`read-tree --empty`(unborn 分支)→ `add -- <paths>`(clean filter 与 LFS 照跑)→ `write-tree` →
`commit-tree <tree> -F - -p <old>`(**消息走 stdin**,不落临时文件)→ `update-ref -m "kite: publish" <ref> <made> <old>`
(**CAS**:失败 = 期间有人在终端里提交过 → `git_failed` "{branch} moved while the publish was being committed")→
最后才把真实 index 里那几个路径 `update-index --add --remove --` 跟上(失败回滚 ref)。
一个 hook 都不跑,而作者的 index 一格不动。

**锁与重试**:`.kite/publish.lock`(O_EXCL,写 pid + 时刻,`Drop` 删);陈旧锁**只报不删**
(`locked`,fix "wait for it to finish. If nothing is running, remove .kite/publish.lock yourself.")。
`commit` 那条路还要和作者终端里的 git 抢 index 锁:5 次、50ms 起步的抖动退避,判定看 `<gitdir>/index.lock`
在不在,**不看 git 的措辞**(它不保证稳定)。失败时把 `add --intent-to-add` 留下的条目 `forget` 回去。

**hook 拒绝的文案是拼出来的**:`commit` 失败后若 `<gitdir>/hooks/<name>` 存在(三个会拒绝一次提交的 hook:
`pre-commit`/`prepare-commit-msg`/`commit-msg`;Windows 上没有可执行位,存在就算;多个用 " or " 连),答案是 `hook_refused`,
"the repository's pre-commit hook refused: <hook 自己说的那一行>"——那一行走 stderr 里取**第一条非空、
且不以 `warning: `/`hint: ` 开头**的行(git 自己的行尾/换行提示会先于 hook 的输出)。这句话会原样出现在
studio 的对话框里(下一格的按钮是 "Publish without the hooks"),所以它是契约,不是日志。

**Rust 写法**(铁律 #15):`Git` 是 `Clone` + `with(env)` 的组合(Go 那边是 `literal()` 派生一个新 runner);
`saying(args, stdin)` 单独一条"要读 stdout 的命令"(read-tree / write-tree / commit-tree);
`commit_without_hooks` 的清理交给 `Scratch` 的 `Drop`;`Plan.paths: Option<Vec<String>>`——
`null`(没点名)与 `[]`(点了零个)是两种答案,`carried()` 统一消费。

**这一轮判断错的三处,全在测试里**:

1. **plan 与 finished publish 都是 200**:共享 helper 见到 200 就断言"有 40 位 commit",于是 preflight 红得
   像实现错。helper 得**按形状分辨**(体里有 `"pushed"` 才是做完的那一种)——铁律 #79。
2. **两个仓库永远不会有同一个 commit 哈希**:父提交、树、消息、时刻都参与哈希,而两个 fixture 是先后建的。
   `"commit"` 与 `"at"` 一样要 blank,再单独断言形状是 `[0-9a-f]{40}`——铁律 #80。
3. **`git status --porcelain` 会看见 `.kite/`**:服务器自己建的目录(锁、secrets)是未跟踪项,
   于是"发布后工作树干净"这条断言在**两侧都对**的情况下红。断言要限定路径(`-- content`),
   否则验的是 harness 不是功能——铁律 #81。

**验证**:`publish_write_parity_test.go` 四条——计划(整份 body,`push` 两种)/ 提交并推送(HEAD 动了、
`log -1 --format=%s` == `publish: post-00`、`show HEAD:<file>` == 磁盘上的正文、porcelain 干净、
`remoteHead == HEAD`)/ hook 拒绝(409 逐字节,含 `hook_refused` 与 hook 自己那句话;HEAD 不动、脏仍在;
随后 `force`+`skip_hooks` 成功且两侧文件相同)/ 暂存警告(409 `staged_elsewhere` → 确认后提交、`pushed:false`)。
`kite-cli --bins` **117 passed**,clippy `-D warnings` 干净;服务对拍 **63 条全绿**;e2e `publish.spec.ts` **1/1**
(hook 对话框 → "Publish without the hooks" → Published)。全量 e2e 里**由 Rust 归因**的红从 4 条降到 3 条
(`/apps` ×2、`PUT /account/credentials` ×1);`github.spec.ts` 那条在 Go 上也红(点击目标反复重挂),与本迁移无关。

**已知缺口(§7-66)**:`POST /publish/push` 一行没搬——`remote.go::Push` 的 `NothingToPush` 判定、
`remoteChange`(把 remote 这次进出的提交与 diff 报给作者,`shownCommits=20`、`diffLimit=64<<10`)、
`rebase` 的 `replay()`(scratch index 重建树)是独立一片。`deployed` 仍恒 `not_applicable`(§7-65)。

---

## 5.26 S30：认证与账号的写半边——“会话归谁所有”决定了门在哪一侧

**为什么是它**：`session.spec.ts` 是唯一一条“浏览器被门拦下、写字写一半、登录之后原样接回来”的屏幕。
它按下去的第一个请求就是 `PUT /api/v1/account/credentials`（设密码），而那一条是 501；`GET /account` 的四个
布尔一直是算出来的，却没有一个能被改变——上一轮只搬了读。

**一片搬完的**：

- `auth.rs` 的写半边：claims（`{u,x,n,r}`，`n` 是 8 字节 nonce，`URL_SAFE_NO_PAD`）、`issue`/`verify`
  （双常数时间，用户名错也付 argon2 的钱）、`Phc`/`read_phc`、`Refused` 三种拒绕、`check_user`/`check_password`、
  `set_password`（已有账号复用 secret）、`Account::change`/`rotated`/`save`/`remove`、`Written`（字段序
  version,user,password,secret,updated_at）、`write_private`（目录 0o700、tmp 0o600、rename）、`stamp()`；
- `auth/guard.rs`：`Issued`/`cleared_cookie`/`SignIn`/`Guard`/`Throttle`/`http_date`/`secure`/`spoken`/`seconds`；
- `account.rs`：三大写 handler（`put_credentials`/`delete_credentials`/`end_sessions`）与
  `Change`/`Confirmation`/`check`/`confirm`/`described`/`with_cookie`/`refused_sign_in`/`refused_account`；
- 新 `sessions.rs`：`POST /auth/login`、`POST /auth/logout`（D117）；
- 路由七条；`api::gate` 改走 guard；`api::read<T>` 统一解码（D116）。

**门到底在哪一侧：这一轮唯一的 Go 改动（D118）**。`--impl=rust` 之后，会话是 upstream 签的，而 Go 手里那份
`Guard` 是**启动时读到的一份副本**。账号一改密码，`Guard.Renew` 会把所有旧 session 作废——包括 Go 自己记着的
那些——于是 upstream 刚换发的新 cookie 到 Go 门前就被拒。现场是 `GET /api/v1/account: status: go 200, rust 401`：
拦住它的不是 upstream，是**反代自己**。修法：`allow()` 在 `!Required || publicPaths` 之后加一句
`if s.forward != nil { return true }`——**会话归守住它的那个进程所有**。origin 检查仍在最前，
序列不变（`CheckOrigin` → setup → 公开路径 → 转发 → session）。

**第二个缺口在反代自己身上（D120）**：`httputil.ReverseProxy` 在 `Rewrite` 模式下会**删掉**
`X-Forwarded-Proto`（标准库注释里写着），而 cookie 的 `Secure` 只看这一个头。于是越过这条代理的每一个会话
都是明文 cookie——浏览器在 https 上会把它当普通 cookie 存，而那正是 `Secure` 想防的事。修法：`Rewrite` 里
按“来客在哪一侧”补回去（已有该头就照传，否则看 `r.In.TLS`）。对拍里 `X-Forwarded-Proto: https` 那一格
就是它的现场：两侧都答 `kite_session=…; Secure`。

**`Max-Age` 的时钟基准（D121）**：Go 的 `session.go::cookie` 用的是**写 cookie 那一刻**——
`int(expires.Sub(now).Seconds())`，而 `now` 是 argon2 已经跑完之后取的；所以同一条 30 天的 remember 会话，
答案几乎总是 `Max-Age=2591999`。Rust 原本按“决定登录那一刻”算 → 恒 `2592000`，对拍必然差 1。
**选择让 Rust 跟着 Go**（而不是让 harness 归一化）：浏览器拿到的就是这个数，它是契约。
写法是 `auth::Moment{at, nanos}` 代替裸 `i64`——`until(expires) = expires - at - (nanos > 0)`，
取整规则变成一个方法，`Issued` 只持有一个 `Moment` 而不再持有时刻的两种解释。单测把两半都钉住
（`nanos: 0` → 2592000，`nanos: 400_000_000` → 2591999）。

**账号的写操作结束所有会话，包括发起的那一个（铁律 #82）**：`Guard.Renew` 的注释就是这么写的
（“the one that asked for the change included”），实现是 `account.issue(当前 expires, remember)`——
用旧 expires、旧 remember、**新 secret** 重新签一枚。所以改名/改密码的**同一个答案里**既有新 cookie，
也意味着“旧 cookie 从此 401”。对拍第一版拿旧 cookie 去读 `/account` 就撞在这上面，`cookiesOf(...)[0]` 直接 panic。

**cookie 互通的前提是逐字节相同的 `account.json`（铁律 #85）**：session key 是从 `secret` 与“用户名+密码”的
哈希派生的，而 `salt`/`secret` 是**铸出来**的不是导出来的。所以“两侧看到的 cookie 一样”只在共享同一个文件时
成立（`accountPair` → `auth.SetPassword` + `copyAccount` 复制字节）；任何一侧落盘过新密码之后两侧 key 就分叉，
后续一律**按侧带自己的会话**（`sameSendBoth` + `sessionOf`，D119）。open studio 那条（首次设密码）是反例：
两侧各起一个空项目、各铸一枚，只验自己那一枚。

**throttle 是六次免费，不是五次**：Go 的 `throttle.Refused` 先 `failures++` 再判 `over = failures - free > 0`，
所以第 6 次失败**之后**才设 `blocked`，第 7 次才被拦；而**被拦下的那一次不计入失败**，因此等待不会增长——
“密码对但门关着”那句仍是 `try again in 1s`。`Retry-After` 与句子里那个数必须相同（`ceil`，不小于 1）。Rust 逐字照此。

**五处红：三处在测试，两处在源码**

1. 两侧各建账号 → salt/secret 分叉 → Go 的 cookie 在 Rust 侧 401（铁律 #85，改测法）；
2. 改名之后还用旧 cookie → `an answer of 401 set 0 cookies`（铁律 #82，改测法）；
3. **对拍里“等一会儿”的行为不能交错执行（铁律 #86）**：`sameSend` 是“先 Go 再 Rust”，于是每一侧在自己两步
   之间都等了对方那一步的时间。Go 的 argon2 约 50ms、Rust 的 debug 构建约 1.5s，于是第 7 次猜密码落在 Go 的
   1s 等待之外（答 401）、却落在 Rust 的之内（答 429）。修法不是放宽断言，而是**让每一侧自己把整段脚本一次
   跑完**，再逐条对答案（`script(handler) → []*recorder`）。这条对任何带时间的行为都成立：限流、缓存过期、
   `If-None-Match` 的时钟。
4. **Go `allow()` 用陈旧 guard 拒掉 upstream 的 cookie**（D118，改源码）；
5. **反代删掉了 `X-Forwarded-Proto`**（D120，改源码）。

**验证**：`credentials_parity_test.go` 六条全绿——开台设密码（含尾换行与 `guard.start()` 自动登录）、
改密码（旧会话死、新会话活、两侧 `account.json` 逐字节相同）、拒改环境账号（`account_fixed`）、
删密码（`password_required` + 清除 cookie 的全文）、登录/登出（四种 cookie 形状：plain / remember / secure / cleared）、
失败计数（6 免费 → 第 7 次 429 `Retry-After: 1` → 密码对也关着 → 等完自己开 → 一次成功清零）。
服务对拍 **69 条全绿**；`kite-cli --bins` **122 passed**；clippy `-D warnings` 干净；
e2e `session.spec.ts` **1/1**（Ctrl+S 401 → `/admin/sign-in?redirect=…` → 登录 → 回原地址 →
“Brought back what you wrote” → “Saved at ”），全量 e2e **15 passed / 3 failed**
（`/apps` ×2 + `github.spec.ts` ×1，后者在 Go 上也红）。

**已知缺口**：`PUT /account/profile`、`PUT|DELETE /account/avatar`、`POST /setup` 仍未接（§7-68 的
`http.ServeContent` 面随之还在）；Rust 仍不能独自暴露端口（§7-59 的 cross-origin 门）。

---

## 5.27 S31：`/apps`——签名、索引与“谁说了算的是磁盘”

**为什么是它**：e2e 只剩两条红，都是 `apps.spec.ts`：装一个主题再把它升到新版本，以及一次插件升级要作者
同意新版本会从别的站点加载代码。这一屏同时也是整份 API 里唯一一条“答案依赖第三方签名”的路——
`GET /apps` 的每一行都要先把索引验签，再拿站点上的 `kite.lock` 与磁盘上的文件核对。

**一片搬完的**（10 个新文件，5.2k 行）：

- `requires.rs`——版本区间（`>=a <b || =c`、逗号与空格等价、空分支拒），`described` 去掉 git describe 的
  `-12-g<hash>[-dirty]` 尾巴；**不是 release 的版本不放进区间**（`dev`、纯数字短哈希），而 describe 出来的
  构建**按它描述的那个 tag** 参与比较；
- `lock.rs`——`kite.lock` 的读与写两个半边：`Pin`/`Entry`/`Grant`、`tree`（逐文件 sha256，**字节级 CRLF 归一**，
  不吃 `from_utf8_lossy` 以免毁掉非 UTF-8 的文件）、`checksum`（对文件表的摘要）、`write_entry`/`write_list`/
  `scalar`（引号规则照 yaml.v3）、`Grant::exceeds`；
- `kind.rs`——`Kind::{Theme,Plugin}` 一枚枚举，`dir`/`manifest`/`api_version` 都挂在它身上；两个名字校验器
  （`valid_theme_name`、`valid_plugin_id`）也归这里，`install.rs` 只 re-export；
- `plugin.rs`——全量的 `Manifest`（含 `requires`/`inject`/`hosts`/`hooks`）与 `check()`：校验顺序
  id → name → version → apiVersion 必填 → apiVersion 相等 → inject 与 hooks 不能都空 → inject 的 html 不能空；
  `hosts()` 把声明与**从注入代码里扫出来的**域名并起来；
- `archive.rs`——手写 zip reader（见 D125）：EOCD 回扫、central directory、zip64 extra、method 0/8
  （`flate2::read::DeflateDecoder`）、“单一顶层文件夹”的剥离、`__MACOSX`/`.git`/`.DS_Store` 的忽略，
  错误文案逐字照 Go `archive.Unpack`；
- `apps/mod.rs`——索引的形状（`format`/`generated`/`apps[]`）、`usable`/`find`/`release`、
  `pick`（“这个 Kite 能装的最高版本”）与 `fits`/`matches`、`track`/`status`/`granted`（`Delisted` → `Problem` →
  `Latest` → `Yanked` 的次序 = Go）；
- `apps/sign.rs`——minisign 验签（D124）：主签名覆盖文件字节，全局签名覆盖**主签名字节 ‖ trusted comment
  文本（不含换行）**；公钥行 42 字节 = `0x6445` LE + key id u64 LE + 32 字节 Ed25519，key id 是
  `blake2b-256(pubkey)` 的前 8 字节 LE；
- `apps/client.rs`——取件：`ureq`（D-依赖）、1 小时缓存、`ETag`/`304`、比 `generated` 防回滚、离线回落
  （`offline=true` 用留存副本）、体积上限逐条、图片/图标的嗅探（PNG/JPEG/GIF/WebP）；
- `apps/install.rs`——`fetch` 一个 release（校验 sha256 与 size、解包、`check_theme`/`check_plugin`）、
  `put`（拒空包、拒已装、写新删旧、清空目录、落 lock）、`installed_themes`/`installed_plugins`；
- `apps/handlers.rs`——七条路（`list`/`detail`/`screenshot`/`icon`/`install`/`update_plan`/`update`），
  以及 `AppInfo`/`AppVersion`/`AppDetail`/`UpdatePlan`/`Needs` 这些按 Go 字段序排的 DTO。

**这一轮唯一的真 bug 在“谁说了算的是磁盘”（D122，铁律 #23 的第二次现场）**：第一次跑 e2e 两张全红，
屏幕上是“索引连不上”。原因是 `State` 在启动时读一次 `kite.yaml` 就把 apps client 建好了，而 e2e 是**先起站点、
再改配置指向假索引**（并等 `/settings` 的 ETag 变成新的才往下走）。父进程 Go 每次 `Refresh` 都会按**当前配置**
重建 client（`view()` 里那句 `apps.ClientFor(current.Config.Apps…)`），所以 Go 侧看得见改动、Rust 侧一直问那个
已经死掉的地址。修法不是“重启子进程”，而是把它做成 Rust 的形状：`contents::Apps` 每次**问磁盘要当前配置**，
只在 `(index, key)` 变了时重建 client（`Made{index,key,client}`，`Mutex` 里放着，一次页面画十几行只读一次文件）。
一个配置坏掉的站点仍然照常服务，只是 app center 不在——与 Go 那句“log 之后继续没有 client”同义。

**两处 clippy 决定的形状**：七个 `Result<T, Response>` 的辅助函数触发 `result_large_err`。模块级 `#![allow]`
（D123）而不是逐个 `Box`：拒绕就是“已经做好的那个答案”，每个调用点做的事情一模一样（`Err(response) =>
return response`），box 一次只为让一个没人拆开的值变小。`archive.rs` 的 `entries_of` 从 `Zip::read` 改成自由
函数（E0599/E0308 一轮），`archive.rs:155` 的 `as u32` 去掉（`external` 本来就是 u32）。

**五处红，全在测试自己身上**（铁律 #21 的第五次验证）：

1. `apps::tests` 的 fixture 里 `0.1.0` 没有 `requires`，于是“0.4.0 的 Kite 无版本可装”那条**答对了**（0.1.0 确实
   装得上）——给两个版本都写上 `>=0.5`；
2. `handlers` 的索引 fixture 少了 `"api"`，于是 release 被判“写给别的契约” → `problem` 有值、`version` 是空；
3. `requires` 的单测**把 Go 的语义记反了**：`0.6.0-12-g…` 不是“不被区间约束”，而是**按 `0.6.0` 受约束**；
   拆成两条（源码构建 vs describe 出来的构建），第四条断言因此从 `is_ok` 变 `is_err`；
4. `../theme.yaml` 那个“走出包外”的语料**被放过了**：检查跑在剥掉“单一顶层文件夹”之后的名字上，而那个
   “文件夹”恰好是 `..` → 剥完就合法了。修法是把 `valid_path` 检查提到剥前缀之前（**先验整条归档名，再剥**）；
5. deflate 那条测试**自己写的 zip 是坏的**：central directory 少了 internal-attrs 那 2 字节（44 而不是 46），
   并且 method 写成了 0——于是 reader 按 stored 读，拿回的是压缩流。测试写坏字节等于没测，改的是测试的字节。

**验证**：`kite-cli --bins` **168 passed**（122 → +46）；clippy `-D warnings` 干净；
服务对拍 **68/69**，唯一那条 `TestTheRustApiEditsAFileSomebodyElseWrote` 是**跨秒的假红**（两侧各自 stamp
“现在”，两次写入正好落在同一秒的两侧），复跑即绿（§7-70）；e2e 全量 **17 passed / 1 failed**——
`apps.spec.ts` 两条转绿（装 0.1.0 → 升 0.2.0 → `kite.lock` 与 `themes/paper/theme.yaml` 都跟着变；插件升级要勾选
“loads from cdn.example.com” 才放行、勾完 `kite.lock` 里有那一行），剩下的红只有 `github.spec.ts`（Go 上也红）。

**已知缺口**（§7-71..74）：SVG 图标（Go `harmlessSVG` 的 XML 白名单没搬，Rust 选择**拒**而不是猜）、
AVIF 图片（Go 的 `DetectContentType` 认得，Rust 的魔数表不认）、`ureq` 的 TLS 信任根与离线/代理环境、
手写 zip reader 对真实打包器（Info-ZIP / 7-Zip / Windows 压缩文件夹）的兼容面，以及 `lock::scalar` 的引号规则
只对自己的语料验过。

---

## 5.28 S32：`POST /publish/push`——"已经提交、只差推"的另外一半

**为什么是它**：`POST /publish` 会推，但它的前提是"有东西要提交"；一个已经把改动提好的作者再按 Ship，`plan()`
只会说 `nothing_to_publish`，于是面板就卡在那里。Go 的 `handlePush` 补的就是这个洞（§7-66）。
它也是整份 API 里**唯一一条会改写历史**的路：`rebase:true` 时把作者的那个提交重放到远端之上。

**一片搬完的**（1 个新文件 ~700 行 + 四处改动）：

- `publish/remote.rs`——`push(root, rebase)` 的检查序与 Go 同：没仓库（`not_a_repository`，**两问**：
  `available()` 与 `rev-parse --git-dir`，先答"这台机器没有 git"）→ 分离头（`detached_head` + fix）→
  没远端（`no_remote` + fix）→ 没东西可推（`nothing_to_push`，在抢锁**之前**）→ 抢 `.kite` 的发布锁 →
  `rebase` 则先 `remote_change` 量一遍远端，能重放就 `replay`，不能就把 `blocked` 连同 `remote` 一起交回 → `send`；
- `send`——`send_branch` 只认 `remote_moved` 这一个码（`apply.rs` 的 `push` 已经把 git 的 stderr 分过类），
  其余原样上报；`remote_moved` 时**再** `remote_change` 一次，把答案的 `detail` 从 git 的话换成
  `"{upstream} has {n} commit(s) this branch does not"`；`behind == 0` 说明不是被超车，保留 git 自己的句子（`git_failed`）；
- `remote_change`——`fetch` 只抓那一条 ref、读 `FETCH_HEAD^{commit}`（不用 remote-tracking ref：它能不存在于
  非标准 refspec 的仓库里），`merge-base` 为空 → `unrelated_history`；`behind == 0` 早退；
  `overlap` = 我这一个提交改过的路径 ∩ 远端从 base 之后改过的路径；`unpushed > 1` 或那一个是**合并提交** →
  `unpushed_commits`；`uncommitted(theirs)` 非空 → `local_changes`；都过了才是 `rebase = true`；
  `diff_of` 按字节截断在 64 KiB，并在中间插 `\n[...]\n`；`commits` 最多 `SHOWN_COMMITS = 20` 条，
  日期走 `moment()`（RFC3339 → `%Y-%m-%dT%H:%M:%SZ`，坏日期给 `0001-01-01T00:00:00Z`）；
- `replay`——**不用 `git rebase`**（D130）：scratch index（`GIT_INDEX_FILE=kite-replay.index`）里
  `read-tree upstream` + `ls-tree -r -z <commit> -- <mine>` + `update-index -z --index-info` 重建树，
  `commit-tree` 造提交（作者三件套走 `GIT_AUTHOR_*`，message 走 stdin），`update-ref` 用 CAS（old=原提交）
  改分支；然后只 `restore --source=<replayed> --staged --worktree` 远端改过的那些路径（`--pathspec-from-file=-`
  与 `--pathspec-file-nul`）。`restore` 失败回滚 ref——**分支绝不指向一个工作区对不上的树**；
- `apply.rs` 把底层出借（D128）：`push`/`head`/`short`/`Failure`/`Scratch`/`Lock`/`retry_index_lock` 改成
  `pub(super)`，`remote.rs` 用 `push as send_branch` 别名——同一个实现两处调用，不复制；
- `wire.rs`：`Pushed { rebase }` 与一个手写访客（`null` 体当空请求，未知字段逐字拒），`push` handler 先查
  publisher（`""`/`"git"` 之外 → 501 `read_only` "this project has no publisher configured"）、
  再查 `state.writable`（405 `read_only` "this server is read only"），然后 `decode::<Pushed>`；
  `decode` 因此泛型化为 `decode<T: DeserializeOwned>`，与 `Asked` 共用；
- `api.rs`/`publish.rs`：`POST /publish/push` 的路由（紧接 `/publish`）与 `pub use wire::{post, preflight, push}`。

**两个形状是照 Go 抄的，不是自己设计的**：

1. `Stopper::{Problem, Said}`（D129）——有码的带 `problem` 字段，没码的只带 message。答案 JSON 的差别就在这一字段，
   合成一个“总有码”的枚举就得在 Go 没有码的地方造一个码；
2. `remote_change` 把 fetch 到的远端 commit 一并交回（`(RemoteChange, String)`）——`replay` 必须建在
   **刚刚量过的那一个提交**上，`origin/main` 这种 ref 可能被并发的 fetch 改掉（D130）。

**这一轮的红全在测试自己身上（铁律 #21 的第六次），而且是同一类错的四个面**：

1. 短哈希在**文案中间**：`Your commit 8e05f45b is safe on this branch`——`"(at|commit)":"…"` 这条 blank 规则
   一个也看不见（铁律 #89）。修法是按**句子** blank，且正则要 `(?i)`（`your` 与 `Your` 两种都在语料里）；
2. JSON 会把 `<>` 转成 `\u003c`/`\u003e`：断言 `add one with 'git remote add origin <url>'` 永远不中；
3. 同一个原因让 `malformed body: json: unknown field "nope"` 的断言也写错了（体里是 `\"nope\"`）；
4. `restore` 写回工作区时按 `core.autocrlf` 变成了 CRLF，`"their words.\n"` 读回来是 `\r\n`——`%s` 下不可见（铁律 #90）。

**顺带发现基线的数字是错的**：HANDOFF 一路写的“服务对拍 69 条”，`git grep '^func TestTheRustApi' HEAD` 数出来是 **70**。
上一轮把“+N”加在了错基数上（铁律 #91）。本轮起改用命令数，本轮是 **79**。

**验证**：`kite-cli --bins` **170 passed**（168 + 2 个新单测：提交日期写出 UTC、长 diff 被截断且说了自己截断）；
clippy `-D warnings` 干净；`rustfmt --edition 2024 src/publish/remote.rs`（只此一个文件，`publish.rs` 已干净）；
服务对拍 **79/79 全绿**（含整包 140 条；`-count=1` 一次过，没有再撞上 §7-70 的跨秒假红）；
直接复跑那九条是 25s；e2e 全量 **17 passed / 1 failed**（唯一红仍是 `github.spec.ts`，Go 上也红）。
**本轮 Go 侧一行未改**（只新增 `internal/serve/publish_push_parity_test.go`），故 `bin/kite.exe` 无需重建。

**已知缺口**（§7-75..77）：真实网络面（https + token / SSH / 远端 hook）、`replay` 后没有 `Refresh`（D131）、
以及“一次只许一个发布”只有单侧证据。

---

## 5.29 S33：账号的写面——`PUT /account/profile`、`PUT|DELETE /account/avatar` 与一张图片的“按段给”

**为什么是它**：做到 S32，账号那条线只剩“人自己”没写面 —— 名字、邮箱、头像。它同时是整份 API 里**唯一一条
请求体不是 JSON** 的路（`multipart/form-data`），也是唯一一条**答案不是全新生成**的路：Go 把头像交给
`http.ServeContent`，于是 `If-Match`/`If-None-Match`/`If-Range`/`Range` 这一整套条件答案都在这一条路由上
（§7-68）。

**一片搬完的**（一个新模块 + 一个文件长出 ~800 行）：

- `multipart.rs`（新，~330 行/7 单测）——**手写**解析器，不引 `multer`（D132）：只认浏览器写的形状（CRLF、
  一个 `name` 下一个文件），整包先限界（`most + 64 KiB`）再解析，不合格整体拒；`part()` 返回
  `Result<Vec<u8>, Why>`，`Why::{TooLarge, NoPart}`——**“太大”与“没文件”是两种拒法**，因为 Go 那两处的
  状态码不同（413 / 400）；part 必须有**非空 `filename`**（同 Go `FormFile`：表单字段不是文件）；文件名只用来
  判“是不是文件”，不参与命名落盘;
- `account.rs`——`save_profile`（trim → 空则省略键 → 太长/控制字符/坏邮箱逐字段拒）、`well_formed_email`
  （**只收裸 addr-spec**，D134，语料来自 `net/mail` 探针）、`avatar`（**自己实现 `http.ServeContent` 语义**，D133）、
  `put_profile`/`upload_avatar`/`remove_avatar`、`save_avatar`（判四类字节，`write_private` 落盘）、
  `take_avatar`（**不存在也算成功**）、`wanted`（Go `parseRange` 的语义：单段 206、多段→整份、suffix、
  越界 → `NotOverlapping`、畸形 → `Malformed`）、`range_still_names`（`If-Range` 只认**强** ETag，日期不算）、
  `etag_matches`（`*` / `W/` / 列表 / 垃圾即止）;
- `wire::Profile` 加 `#[serde(default, deny_unknown_fields)]`——`{}` 是合法请求，未知键仍是
  `malformed body: json: unknown field "nickname"`;
- `api.rs`：四条路由（`PUT /account/profile`、`PUT|DELETE /account/avatar`，`GET` 改传 `headers`）。

**两个“看起来该复用、其实不能”的地方**：

1. **`ServeContent` 不引 `tower-http`**（D133）：`ServeFile` 那套的错误文案是 Go 的句子（`invalid range` /
   `invalid range: failed to overlap`），且 416 要**删掉** ETag/Cache-Control/Content-Length（见下），
   一个现成的中间件不会照这个做;
2. **multipart 不引 `multer`**（D132）：它按 RFC 解析一切形状，而这里只需要一种形状；更关键的是
   Go 的“太大”与“没这个 part”是两条不同的检查，第三方库会把它们合成一个错误。

**这一轮新学到的三件事**（都是“Go 的行为藏在库的版本里”）：

1. **`http.ServeContent` 的 416 会删头**：Go 1.23 起 `serveError` 会删 `Cache-Control`/`Content-Encoding`/
   `Etag`/`Last-Modified`。第一次跑对拍红在 `Cache-Control: go "", rust "private, …"`，而 412/304 **不**走
   `serveError`（`If-Match` 不中是直接 `WriteHeader(412)`）——**同一个路由上不同状态码的头集合不同**（铁律 #93）;
2. **`null` 是一个合法请求体**：Go 的 `decodeJSON` 把 `null` 读成“没有字段的结构体”，于是 `PUT /account/profile`
   收 `null` 与 `{}` 等价；Rust 的 serde 会拒（`invalid type: null, expected struct Profile`）。修在 `api::read`
   一处（铁律 #94），因为这是 `decodeJSON` 的语义，不是 profile 的;
3. **`If-Range` 的日期形不算“名字对得上”**：Go 只在值是**强** ETag 时用它，日期一律当不匹配（`modtime` 为零时
   本来也没有 `Last-Modified` 可对）。

**多段 Range 是本轮唯一的“故意不同”**：Go 用 `multipart.Writer` 拼，边界**随机**，两个实现永远不可能字节相同；
浏览器也从不问两段。Rust 侧的做法是**整份 200**，并在对拍里把这一条单独写成“已知不同”，不混进比较（§7-78）。

**对拍的写法**（`internal/serve/account_write_parity_test.go`，2 条）：

- 项目用 `newPair`（`--admin --write`，无密码）：开着的工作室不需要会话就能改自己的名字；
- 两份答案 `sameRecorded` 比，**同时**比盘上的 `profile.json` 与 `avatar` 字节（铁律 #28）；
  `updated_at` 是写入时刻，先验**形状**（`\d{4}-…Z`）再归一化，不把形状一起 blank 掉；
- 图片是**同一份字节**分别喂给两侧（边界在 body 里），`uploadBody` 只造一次；
- `samePictureAnswer` 比 status + CT/CC/ETag/Accept-Ranges/Content-Range/nosniff/CSP + body，
  **只在 200/206 比 Content-Length**——304/412/416 的 `Content-Length` 在 Go 的 recorder 里是被删掉的
  （`httptest` 不会重新算），跨进程的 Rust 答案带着 hyper 写上的那个，这里没有可比的东西;
- 语料覆盖：trim / 空 / `null` / `{}` / 五种邮箱 / 控制字符 / 64·65 字名字 / 未知键 / 两个文档；
  四种图片 + SVG + 文本 + 错名 + 表单字段 + 非表单体 + 1 MiB + 1 字节 + 超整包的 body；
  头像的 200/206/416×3/304×2/412×2/If-Range×2；DELETE 两次。

**验证**：`kite-cli --bins` **182 passed**（170 + 12 个新单测：`multipart` 7 个、账号 5 个——邮箱语料、
profile 落盘、图片按字节认、range 解析、ETag 列表）；clippy `-D warnings` 干净；
`rustfmt --edition 2024` 只碰本轮六个文件（`serve.rs`/`sessions.rs`/`settings.rs` 的既有漂移按 #53 还原）；
服务对拍 **81/81 全绿**（整包 157s，`-count=1` 一次过）；
**e2e 17 passed / 1 failed**（唯一红仍是 `github.spec.ts`，Go 上也红）。
**本轮 Go 侧只改了一处测试**：`impl_parity_test.go` 里拿 `PUT /account/profile` 当“未移植”的样例，
现在它已实现，换成 `POST /api/v1/setup`（仍是 501）。`bin/kite.exe` 无需重建。

**顺带记下的**：`api::read` 的 `null` 处理对它下面四条路都生效（`PUT /account/profile`、
`PUT|DELETE /account/credentials`、`POST /auth/login`），与 Go 的 `decodeJSON` 一致（`null` → 零值），
所以登录里一个 `null` 体也不再是 400 的“体形状不对”，而是“密码是必填的”。

---

## 5.30 S34：`GET|DELETE /github` ——“有没有发布者”不是配置，是服务器

**为什么是它**：发布面板第一屏要说“这个站跟哪个仓库连着、token 从哪里来”。这一题不需要联网：
token 是一个文件或一个环境变量，仓库是远端地址自己说的。真正网络面的 `PUT /github`（建仓库、
开 Pages、推）留给以后（§7-80）。

**搬了什么**：

- `rust/crates/kite-cli/src/publish/github.rs`（新，~380 行/5 单测）——`linked`/`forget` 两条路、
  `described`（一次读文件 + 一次问 git）、`token`（环境变量胜过文件）、`github_repo`（手写的地址解析：
  `git@github.com:` 与 `scheme://[user[:pass]@]host[:port]/path`，host 大小写不敏感、host 只认
  `github.com`/`ssh.github.com`、路径做 `%XX` 解码——Go 的 `url.Path` 是解码过的）、`new_token_url`
  （Go `url.Values.Encode()` 的**按键排序 + `+` 转义**）；
- `publish/wire.rs`：`GitHubState` 五个字段（`token` 恒有、`new_token_url` 恒有，其余空者省），
  `done`/`pages_url`/`warnings` 只有 connect 会写，本轮不出现；
- `api.rs`：`GET /github` 进读区、`DELETE /github` 进写区；`PUT /github` 仍是 501。

**本轮的真发现：“只读服务器没有发布者”**（D139、铁律 #98）

第一次跑对拍，红在一条我以为不用说的用例上：**只读服务器**（`--admin` 不带 `--write`）上 `GET /github`
Go 答 **501 `this project does not publish with git`**，而我答 200 加完整链接。
根因不在 `/github`：Go 的 `view.Publisher` 来自 `current.Publisher()`，而**没有 writer 时 Go 根本不建发布者**：
“服务器不是用来写的”与“项目不发布”在 Go 侧是**同一个 nil**，于是 `githubOf` 的类型断言失败，
连“this server is read only”那句都轮不到。所以 `DELETE /github` 的写门在 Go 侧**永远不可达**：
只读 ⇒ 先 501。（我原以为顺序是 501→405，写完发现 405 是死代码，于是把它删了。）

**第二个小坑：`TrimSpace("Kite "+repo)`**

没有仓库时 Go 的 `name` 是 `Kite` 而不是 `Kite `（`strings.TrimSpace` 在拼接**之后**），
我写成 `format!("Kite {repo}")` 就直接变成 `name=Kite+`——对拍一分钟内抓到（铁律 #99）。

**对拍的写法**（`internal/serve/github_parity_test.go`，7 条）：

- `linking(remote)` 种子 = `committed` + `git remote set-url origin <url>`；十一条地址一桌：https（.git / 无 .git /
  带端口）、`git@github.com:`、`ssh://`、`ssh.github.com:443`、没有仓库名、多一层路径、GitLab（https/ssh）、
  本地裸目录——后六条都该答“没有仓库”，但 `new_token_url` 仍然要给；
- 有 token 的一条：文件带 `login`/`id`/`name`/`updated_at`（connect 写的真实形状）→ `token:"saved"`、`login:"ada"`；
  `DELETE` 两次都 200，且**盘上的文件不见了**、`repo` 不变；答案里自始至终不出现 token 本身；
- 环境变量一条：`t.Setenv` 在**起服务器之前**（Rust 是子进程，只认启动时的环境）→ `token:"environment"`，
  `DELETE` 也不掉它（环境给的不能从工作室拿走）；
- 读不懂的 token 文件（`{"token": 12}`）：两侧都当“没 token”，不是 500（Go 把 unmarshal 错误吞了）；
- `publisher: none`：两侧都 501 `this project does not publish with git`，且文件不动；
- 只读服务器：两侧都 501（就是上面那条发现）。

**验证**：`kite-cli --bins` **187 passed**（182 + 5）；clippy `-D warnings` 干净；
`rustfmt --edition 2024` 只碰本轮四个文件（这次没有别处的漂移要还原）；
服务对拍 **88/88 全绿**（整包 188.8s，`-count=1` 一次过）；**e2e 17 passed / 1 failed**
（仍是 `github.spec.ts`——注意它是**面板的 e2e**，`GET /github` 已经能答，但那条 spec 走的还是
“连不上就报错”的路径，Go 实现上同样红）。本轮 **Go 侧一行未改**，只新增一个对拍文件。

---

## 5.31 S35：`POST /setup` ——“谁拥有这台服务器”，和一道只能直连才能问的门

**为什么是它**：从容器里第一次打开工作室的人，看到的就是这个表单。它是剩下的单位里**唯一一条
未登录调用者能写的路**，也是 Rust 侧最后一条“直接拒绝”（原来 `serve.rs` 遇到非 loopback +
无账号直接退出）。

**搬了什么**：

- `rust/crates/kite-cli/src/setup.rs`（全量重写，~300 行/3 单测）——`Setup { done: AtomicBool }`
  （`new`/`pending`/`finish`，只向一个方向走）、`PATHS`、`get`（pending 时答全形状，否则 `nothing()`）、
  `post`（409 `already_set_up` → 读体 → 405 `read_only` → 逐条 `check_setting` → 密码长度 → 写 settings →
  写账号 → `adopt` → `finish` → `start` → `SessionInfo` + cookie）；
- `settings.rs`：`check_setting` 升 `pub(crate)`；新增 **`write_setup(root, values)`**——复用
  `write_settings(root, "", &stored)`（空 revision，即“没有人在编辑”），`PutError` 映射与写设置一样；
- `wire.rs`：`SetupState` 长成全形状（`required` + `site` + `user` + `min_password_length` + `new_site`，
  各字段按 Go 的 `omitempty` 省）；`SiteSettings` 加 `Deserialize`（表单要读回它）；
- `contents.rs`：`State` 加 `setup: Option<Arc<Setup>>`，`open` 变四参；
- `api.rs`：`POST /setup` 进写区（在 gate 之后，所以这是唯一一条未验证调用者能走的写）、
  `gate()` 开头加 setup 门；
- `serve.rs`：放开非 loopback——`waiting = elsewhere && !claimed`，`waiting && !writ` 报 Go 那三行，
  否则把 flow 交给 `State`；握手行用 `told_where` 把 `0.0.0.0` 说成 `localhost`；
- `internal/serve/impl.go`：新增 **`StartImplOn(ctx, bin, dir, addr, writable, log)`**，`StartImpl` 变一行封装。

**本轮的真发现：正在等待的服务器，只有它自己的端口能问**（D144、铁律 #100）

第一版对拍把“等待期间读草稿被拒”写成 `sameAnswer(fromGo, fromRust)`。它绿了，而且是**假绿**：
`--impl=rust` 时前置 Go 在**转发之前**跑自己的 gate，所以从前面问到的 403 是 Go 的 403，两侧都一样——
比的是同一份代码。要问“Rust 也拒吗”，只能 `http.DefaultClient` 直连子进程端口（`tellRust`）。
同样的原因让“认领之后会话能用”那条在第一版硬红：前置还是 pending，它把 `/account` 拦下了。
**门在前、转发在后**，这条对以后每一条与“门”相关的搬动都成立。

**第二个发现：setup 有两条路，只有一条是“服务器的形状”**

Go 侧 `internal/setup` 里有两个入口：`setup.New(root, guard)`（服务器首跑向导——就是本轮这条）
和 `setup.NewSite(root)`（CLI 在**空文件夹**里建站，`first_run.go`）。后者才设 `new_site:true`。
serve 的 flow 永远是前者，所以 `new_site` 在 serve 上**恒假但仍存在于形状里**；Rust 侧照这样做，
不造假分支（§7-81 记账：空文件夹首跑未搬）。

**第三个（编译期）教训**：`#[serde(default)]` 标在结构体上要求该结构体**实现 `Default`**——
`Form` 忘了 derive，`api::read<T: DeserializeOwned>` 直接不满足约束。

**对拍的写法**（`internal/serve/setup_write_parity_test.go`，2 条 + `rustImplOn`）：

- `waiting(root, write)` 把两侧按这种部署的方式起起来：`Addr: "0.0.0.0:1717"`、`Admin`、`Write`，
  Rust 侧用 `rustImplOn(…, "0.0.0.0", …)`；
- “等待中”一条：`GET /setup` 比整份字节（title 从项目来、`min_password_length:8`、**没有** `new_site`）；
  `contents`/`settings`/`site`/`account` 四条**直连**比 403 `setup_required` 整份答案；
  `setup`/`auth/session` 两条放行且两侧一致；
- “认领”一条：空标题的表单两侧都 400 **字节相同**，且两侧都**没有** `account.json`；填好的表单两侧
  都 200，答案去掉 `expires_at`（两侧启动时刻不同）后相等，cookie 只比属性（`Path`/`Max-Age`/`HttpOnly`/
  `SameSite`）不比 token（密钥各自生成）；`kite.yaml` **逐字节相同**且确实写进了新标题；`account.json`
  去掉 `password`/`secret`/`updated_at` 后相等；第二次 POST 409；各自签发的 cookie 在自己那一侧能读 `/account`。
- `TestTheRustApiSaysWhichRequestItCannotAnswerYet` 的第一个样本从 `POST /setup` 换成 `POST /site/pin`
  （它还必须 501，且是“一个自己有话要说的写”的形状）。

**验证**：`kite-cli --bins` **191 passed**（S34 的 187 + setup 3 + serve 2，减掉旧 setup 里那条
“没有账号就不等待”——它测的是一个不再存在的布尔值）；clippy `-D warnings` 干净
（红过一次 `result_large_err` → D145）；`rustfmt --edition 2024` 只碰本轮七个文件；服务对拍 **90/90 全绿**
（88 + 2，整包 170.1s，`-count=1` 一次过）；**e2e 17 passed / 1 failed**（仍是 `github.spec.ts`，Go 上也红）。

**Go 侧唯一改动**：`internal/serve/impl.go` 加 `StartImplOn`（净增）。这是**测试地基**而不是实现：
没有它就无法在非 loopback 上起一个子进程并知道去哪连。铁律 #13 的例外表里记一笔。

---

## 5.32 S36：站点渲染 —— “浏览器看得见的东西”，逐字节

**为什么是它**：前面 35 块搬的都是“工作室那扇窗”（`/api/v1`）。用户要的是“能写博客”：写完、点发布、
**打开自己的站**。而那段字节从来在 Go 里：`internal/render/{site,theme,markdown,url}`。它也是唯一一块
“验收标准写在屏幕上”的东西：主题是用户能改的，模板是用户能改的，改完长得不一样就是错。

**搬了什么**（`rust/crates/kite-cli/src/render/`，五块，D146）：

- `site.rs`（~1100 行）——`Site::answer(uri)` 把一条路径变成一份 `Ctx`：home/list/page/single/taxonomy/term/404
  七种页面的字段、`nav_links`、分页、taxonomy 聚合（D166）、`displayName` 首字母大写（D159）、
  description 回退 excerpt（D160）、摘要/阅读时长/日期（D147）、`rel()` 与 `external()`（D164）；
- `markdown.rs`——comrak 解析 + `Plugins`（高亮）+ `goldmark()` 三形状改写（D167）+ `footnotes()` 重编号（D168）
  + `closed()` 把高亮块的形状改回 chroma 的（D158/D169）+ TOC 的标题 id 依序注入（D150）；
- `theme.rs`——minijinja 环境：`multi_template`、`keep_trailing_newline`、`t`/`tn`/`url` 三个过滤器、
  以及**复刻 Go 转义表的 `set_formatter`**（D163）；
- `i18n.rs`——主题 `en` → 站点语言 → 语言前缀 → `en` 回退 → 站点 `i18n/` 覆盖的合并顺序（D148）；
- `time.rs`——Go `2006-01-02` 那套布局按“参考时间”反解（D147），token 最长优先；
- `highlight.rs`——syntect + 自写 `SyntaxHighlighterAdapter`（D157）：chroma 的类名映射、相邻同类 run 合并、
  空码/未知语言的形态（D169）。

主题不走磁盘：`build.rs` 走一遍 `themes/default` 生成 `OUT_DIR/theme.rs` 的 `FILES: &[(&str,&str)]`，
`include_str!` 进二进制（D153）。这便是 Go 那边 `go:embed` 的位置。

**本轮的真发现（一个能对上七次的地方，每次都是一字节）**

1. **转义表不同**（D163）：`+` 在 Go 里是 `&#43;`。主题设置里一个 `Noto+Serif+SC` 就让十二页全差一处。
2. **相对路径不能补尾斜杠**（D164）：`href="{{ favicon }}"` 拼出来的是 `/favicon.png/`；而主题 nav 里
   用户填的 `https://example.org` 被当成相对路径拼成了 `/https://example.org/`。两条都只能在“真语料”里
   撞上——site1 只有站内链接，永远撞不上。
3. **taxonomy 的计数是“按 slug 归组、同页只计一次、拼写取多数、按 count 降序再按名字升序”**（D166）：
   直接 `len(pages)` 会在“同一页里写了两次 `#Go` 和 `#go`”这种语料上多算。
4. **三种 HTML 形状两边不一样**（D167）：表格对齐 comrak 写 `align="left"`、Go 写 `style="text-align:left"`；
   tasklist 属性顺序（`checked="" disabled="" type="checkbox"` vs `disabled="" type="checkbox"`）；
   脚注 comrak 写 `<section data-footnotes>` + 字母 id，Go 写 `<div role="doc-endnotes">` + **数字** id（D168）。
   这三处全部放在 `goldmark()` / `footnotes()` 两个后处理里，**不去 fork comrak**。
5. **高亮块的尾巴**（D158）：Go 的 `</code></pre>` 后面**没有**换行，comrak 有；未知语言与无语言的 fence
   **整块不染色**（D169），连 `write_plain` 也只能输出裸转义文本。
6. **空元素**（D170）：comrak 写 `<img … />`，Go 写 `<img …>`——一条 `void_tags()` 后处理，只改 12 个空元素。
7. **裸 HTML 的省略注释**（D171）：两侧其实一样（`<!-- raw HTML omitted -->`），红的是我们自己的旧断言。
   这一条是**先查 Go 的源码**（`goldmark/renderer/html` + `comrak::html`）再改断言，不是改实现去迎合测试。

**对拍的方式（这一轮最贵的一课：语料就是验收）**

两个站点：site1 = 12 页（首页/归档/两篇 post/about/404/主题页…）；site2 = `mk2.mjs` 造的全语料（22 项内容 →
**55 target / 55 rendered / 2 extra**，57 个文件）：分页、多 taxonomy、全主题设置（字体/导航/页脚/参数）、
嵌套列表、引用、表格、tasklist、脚注、9 种 fence（go/js/python/rust/sh/json/未知/无语言/空）。

比法是“Go 的 `kite build` 写盘”对“Rust 的 `kite serve` 应答”：`cmp.ps1` 递归 `public/**/*.html`、
把 `index.html` 映射回目录路径、`404.html`→`nope/`（Go 的 404 路由）、两边 `\r\n`→`\n`、逐字节 `cmp`，
差的行落到 `d-*.txt` + `w.txt`/`g.txt`。**差异从 9 行降到 5 行、4 行、27 行、18 行**，每一次都只修
被指出的那一处；本轮的 `54 of 55` 就是这份账。

**验证**：`kite-cli --bins` **214 passed**；clippy `-D warnings` 干净（红过 4 条：`io::Error::other`、
`&plugins` 不必 mut、一个 `let…else` 可写 `?`、`unwrap_or_else` 用了闭包）；`rustfmt --edition 2024` 只碰
本轮七个文件；site1 **12/12**、site2 **54/55**（唯一差的是 `posts/everything` 的高亮内部 18 行，§7-84）。

**Go 侧改动：零**（探针 `internal/render/markdown/zz_probe_test.go` 用完即删）。这是本轮唯一违反铁律 #13 的
地方，而且是为它自己：站点渲染在 Go 里是一整条链（`build` 命令 → `view` → 模板），把 `kite build` 切给 Rust
是下一块的事，那时才有净删除。记入例外表：**S36 Go 侧零改动**。

---

## 5.33 S37：`POST /api/v1/preview` —— “作者眼前那一页”，逐字节

**为什么是它**：`/preview` 是工作室对作者的一句承诺——“你现在看到的就是发布后的那页”。它把一份
**还没落盘**的草稿送进跟 `kite build` 同一条渲染链：同一个主题、同一份词包、同一个 URL 解析器。
所以它既是屏幕上最后一块空白（写博客的人一天按几百次），也是 `kite build` 能否整块搬走的前置：
`Site::preview` 与 `Site::single` 现在是同一段代码的两种入口。

**Go 的约定**（`internal/api/preview.go` + `server.go:545` + `build/planner.go`）：
草稿 `kind` 空或不是本项目的 kind → 400 `failField("kind", "a preview needs a known kind to choose a template")`；
`slug` 空则写 `"preview"`；`?id=` 指的那条如果还在站里，**保留它在计划里的 Prev/Next**；草稿没有日期
就补 `now().UTC()`；`Target{KindSingle, Type: item.Kind, URL: Resolver.For(item), Layout: LayoutOf(item)}`；
200 三个头 `text/html; charset=utf-8` / `no-store` / 自算 `Content-Length`。

**搬了什么**（`rust/crates/kite-cli/src/preview.rs` 新增 + `render/{theme,site}.rs` 重构）：

- `preview::post`——`draft::read` → `Site::open` → `Site::knows(kind)` → `item_of(&draft)`（服务端字段留空，
  与 `create.rs` 同形）→ slug 补 `"preview"` → `api::parameter(query,"id")` → `Site::preview(item)` →
  `generated(html)` 注入 generator meta → 200；
- **`Theme::render` 拆成 `Theme::draw(kind, type_name, layout, ctx)` + `Theme::template(...)`**：复刻 Go
  `theme/lookup.go::Candidates` 的整条候选链——bases = `[layout, kind]`（都空则 `["single"]`）、
  prefixes = `[type+"/", ""]`（type 空则 `[""]`）、每个 base 先试 `{base}.{lang}.html` 再试 `{base}.html`，
  home/taxonomy/term 追加 `list.html`，全无则 `bail!("the theme has no template for a {kind} page of {type_name}")`
  （**文案逐字**，因为它是 500 的正文）；
- **主题布局改成 `page/single.html` + `page/links.html`**，与 Go 的 `layouts/page/` 对齐，删掉 Rust 的 `page.html`；
  这同时解决了一个没被发现的偏差：`type+"/"` 前缀在 Rust 侧的前一版根本无处可落；
- `site.rs`：`single(at)` 拆成 `single()` + `drawn(&page, neighbours)`，新增 `pub fn preview(&self, item)`；
  `layout_of(&Item)` 校验 Go 的 `ValidLayoutName`（`^[a-z0-9][a-z0-9_-]*$`，不合规即空串——`../base` 就是这么被拒的）；
  `Site::knows(kind)`；
- `api.rs`：`parameter(query,name)` + `unescape`（百分号解码、`+`→空格、非法序列原样），
  因为父进程反代下来的 query 是编码过的，而 Go 的 handler 看到的是解码后的值；`generated` 改 `pub(crate)`。

**三个真发现（每个都只差一行，而每个都不是“预览写错了”）**

1. **skim 把“行首是行内标签”当成了 HTML 块**（D174）。语料 `<b>raw html</b>` 的第一段：Go 的摘要
   `"raw html"`、字数 2；Rust 摘要空、字数 0——于是列表卡片回退到站点 description，阅读时长也不对。
   根因不在 preview，在 `kite_site::skim`：S21a 手写的扫描器只要行首是 `<名字` 就 `skip_html()`，
   而 CommonMark 只有**62 个块级标签**、或**整行只有一个标签**才算 HTML 块；`<b>raw html</b>` 两者都不是，
   它是段落，`raw html` 是段落里的文本节点。同一个坑在**行内**也有一份：`<a title="a>b">x</a>`——
   标签在引号里的 `>` 处断开，于是“文本”变成 `b">x`（`closing_angle()` 才把它读对）。两处都修完，
   `skim_parity_test.go` 补 8 条语料（行首行内标签、整行只有一个标签、行尾行内标签、`<https://…>` 自链接、
   无自闭合的 `<section>`、`<x-note>`、引号里的尖角×2）。
2. **`<!--more-->` 被画到了页上**（D175）。Go 把它在**树上**换成一个“什么都不画”的节点；comrak 走
   `unsafe_=false` 就会输出 `<!-- raw HTML omitted -->`。修法是 `undivided()`：顶层 `HtmlBlock` 节点的
   字面量（大小写无关、`<!-- more -->` 也算）匹配就 `detach()`。**这一条同样是站点渲染的 bug**，
   只是上一轮两套语料里都没有作者写过分隔线。
3. **`neighbors()` 少了 locale 维度**（D176）。Go 的 run 是 `{kind, locale}`：一篇英文 post 的
   Prev/Next 不该是它的中文译本。

**对拍（5 条，全绿）**：`internal/serve/preview_parity_test.go`——①正文语料 10 条（纯段/标题/表格/
   tasklist/脚注/裸 HTML/两种不染色 fence/分隔线）；②模板选择（`post`、`page`、`links` 布局、未知 kind、
   `../base` 这种路径名当 layout）；③`?id=` 的 Prev/Next；④无日期草稿（只把日期本身排除：`<time>` 整段重写）；
   ⑤13 种坏请求（`{}`、`null`、空 body、`[]`、`5`、双文档、`{"kind":1}`、`{"body":{}}`、未知字段、
   `2026-02-30`…）。页面比较前 `\r\n`→`\n`（D172），头只比 `Content-Type`/`Cache-Control`，
   `Content-Length` 各自对本体重算（D177）。**高亮语言的 fence 不在语料里**：那是 §7-84 已接受的差异，
   写进来只会让它变成一条永久红。

**验证**：`go test ./internal/serve/ -count=1` **ok，169.9s**（90 条对拍全绿）；`kite-cli --bins` **214 passed**；
`kite-site --lib` **140 passed**；`go test ./internal/render/markdown/ -run Skim` **ok 2.8s**；clippy `-D warnings` 干净；
site1 **12/12**、site2 **54/55**（改 skim 与 markdown 后复跑，仍只是 §7-84 那一页）；`rustfmt --edition 2024` 只碰本轮文件；`gofmt -l` 空。

**Go 侧改动：只有对拍文件**（`preview_parity_test.go` 新增、`skim_parity_test.go` 加 6 条语料），
实现零改动；探针 `preview_probe_test.go` 用完已删。这是铁律 #13 的第二条例外：**S37 Go 侧零实现改动**。

**下一位注意两件事**（都是本轮踩到的）：`kite-site.exe` 是**另一个二进制**，改了 `kite-site` 只重建
`kite-cli`，skim 对拍会拿旧读者去比（红一次，答案对不上）；`kite serve` 的地址是 **`--addr 主机 --port 端口`**
两个参数——把 `127.0.0.1:1731` 塞进 `--addr`，“本机能到外面”的那道门会把它当成非 loopback 主机而拒绝监听。

---

## 5.34 S38：`rss.xml` / `sitemap.xml` 与 `/previews` —— “同一个站，换个地址也是同一个站”

**为什么是它**：这两块是 `kite build` 之前的最后两块屏幕。`rss.xml` 与 `sitemap.xml` 是 build 写下的
`public/` 里的两个文件，而 `serve_test.go:160-310` 已经把“build 写的每个文件 == server 答的字节”定成了契约
——所以它们不是“顺手加的两个端点”，而是**计划表（plan）本身的第二次拷问**：标题、摘要、封面、taxonomy、
分页页、`lastmod`、排序破平，任何一处与 Go 的计划不同，都会在这里露出来。`/previews` 则是作者按得最多
的按钮：把一个主题或一组设置**套在整个站上**先看一眼，而它同时是 `kite build` 的前置——
`Site::open_as` 就是 `kite build --base-url` 的同一个入口。

**Go 的契约**（`internal/build/build.go::Extras`、`internal/serve/extras.go`、`internal/api/previews.go`、
`internal/serve/previews.go`、`internal/site/themes.go::Variant.With`）：

- extras 是 build 的**最后一步**：先写 `public/` 里所有渲染的页，再写 feed 与 sitemap，**覆盖**同名
  静态文件（`static/rss.xml` 陈旧的那份必须输）。
- server 答 extras 时走 `http.ServeContent(modtime=zero)`：200 全量、206 span（`Content-Range: bytes a-b/size`）、
  416（`invalid range` / `invalid range: failed to overlap`、`Content-Range: bytes */size`、`X-Content-Type-Options: nosniff`、
  **无 `Cache-Control`**——Go 的 `serveError` 在 `net/http/fs.go` 里把这四个头删掉）、HEAD 空体；
  成功路径与站点 404 页都带 `Cache-Control: no-store`。
- 预览 = `project.With(Variant{Theme, Settings, BaseURL})`：复制 Config、改 `Theme.Name`/`Theme.Settings`/
  `Site.BaseURL`，共享只读的 project/index，**不写盘**；站点的**每一条链接都指回预览自己**。
- 预览的四个 handler：`POST /previews`→201 `{token,url}`、`PUT /previews/{token}`→200/404、
  `DELETE /previews/{token}`→**恒 204**、`GET|HEAD /previews/{token}/{…}`→页或 404 页；
  `previewIdle=30min`、`previewLimit=8`，插入前先清 idle 再逐出最老。

**搬了什么**：

- `render/extras.rs`（新）：`Extra{body,content_type}`、`extras()/extra()`、`served()/unsatisfied()`
  （`ServeContent` 语义与 D178 的四个头）、feed 与 sitemap 的**逐字节** XML（两空格缩进、含文本元素单行、
  leaf 双标签、Go `encoding/xml` 的转义表）。
- `render/site.rs`：`Planned`/`PlannedItem`（`written()` 从 meta 里取 description/cover）、`Site::extra()`
  （Go `path.Clean` 语义，D182）、`Variant` + `open_as()`（D184）。
- `previews.rs`（新）：内存 `BTreeMap<token, Drawn{base,site,used}>`、`IDLE`/`LIMIT`、`forget()`、
  token = 16 随机字节 hex（D186）、`unusable()` 的三句文案（D187）、`trial_of()` 的两处默认（D189）。
- `render/mod.rs::page`：**先**问 `site.extra(path)`，**再**落到页；每请求 `Site::open`（不缓存），
  404 与 200 都带 `no-store`。

**四个真发现**

1. **`routes()` 的键不带 base_url 的路径前缀，而 `page.url` 带**（D190）。预览的 prefix 是
   `/api/v1/previews/{token}`，于是 `Single` 路由的键是带前缀的绝对地址、lookup 剥完前缀的地址，
   两者永远不相等——表现是**预览里每一页都好，只有单篇文章 404**。修法：`routes()` 里三种键全部按
   “带前缀的完整 URL”插，`Site::key()` **不再剥 `self.prefix`**；链接/`page.url` 继续保留前缀。
   这条错得很有教育意义：它只在“站点的 prefix 不是空”时才出现，而两个对拍站点的 prefix 都是空。
2. **`HEAD` 是路由表自己的事，不是 handler 的事**：Go 的 mux 把 `HEAD` 交给 `GET` 的 pattern，
   Rust 的 `verdict()` 把 `allow` 只对 `GET` 置真，于是 `HEAD /previews/{token}/` 答 405。修法在
   `answer()` 里把 `HEAD` 当 `GET` 处理（body 由传输层丢弃）。**这条影响的是整份 API 的 HEAD**，
   不只是预览。
3. **`PreviewBody` 的四类坏请求必须说出 Go 的那句话**（D191）：`Deserialize` 派生只会说
   `invalid type: integer 1, expected a string`，而 Go 说
   `json: cannot unmarshal number into Go struct field PreviewBody.theme of type string`；
   `#[serde(default)]` 还会**默默丢掉未知字段**（`{"nope":true}` 在 Go 是 400，在 Rust 是 201）。
   修法是给 `PreviewBody` 手写 `Visitor`（照 `draft.rs` 的先例）：`theme` 要文本、`settings` 要表、
   未知字段点名、`null` 是空体、数组/数字/字符串是“不是 PreviewBody”。
4. **`update_parity_test.go` 的时间戳比较容不下两秒**：两边各读一次钟，同一秒内是巧合而不是契约。
   改成允许 1 秒差（`got.Sub(stamped)`），并把理由写在注释里——**这是测试的松动，不是实现的松动**。

**对拍（新增 6 条，全绿）**：`internal/serve/extras_parity_test.go`（3 条：body 逐字节 + `Content-Range`/
`Accept-Ranges`/`Last-Modified`、`Range: bytes=0-99` 的 206 前一百字节、`bytes=99999999-` 的 416、
`HEAD` 空体、`/blog` 前缀、`feed: false`/`sitemap: false` 后彻底没有）；
`previews_parity_test.go`（3 条：把 token 的绝对 URL 归一成 `PV/` 后比首页/列表/单篇/分类/术语/404/rss.xml
的**整个站**、第二次 `PUT` 的 accent 与 footer_text 到页、`DELETE` 后 404、`PUT` 无 token 404、
两个 `theme` 名称的拒绝、`HEAD` 与自己的 `GET` 的三个头一致）。

**验证**：`go test ./internal/serve/ -count=1` **ok，164.4s**（90 + 3 extras + 3 previews，共 96 条全绿）；
`kite-cli --bins` **216 passed**；`kite-site --lib` **140 passed**；site1 **12/12**、site2 **54/55**（仍只有 §7-84 那一页的
chroma 分词）；clippy `-D warnings` 干净；`gofmt -l`（本轮四个文件）空。

**Go 侧改动：两个对拍文件（新增 `extras_parity_test.go`、`previews_parity_test.go`）+ 两处测试修正**
（`impl_parity_test.go` 把一条已经搬走的读换成还没搬的写、`update_parity_test.go` 的时间戳容差）。
实现零改动——这是铁律 #13 的第三条例外。

**下一位注意**：`kite serve` 不带 `--admin` 时 `POST /api/v1/previews` 一律 404（整个 HTML 页），所以
对拍预览时**两边要分别起**：Rust 默认就答，Go 必须 `--admin`；`curl -I` 的输出不能进 `ConvertFrom-Json`，
取状态用 `-o file -w "%{http_code}"`。

---

## 5.35 S39：`kite serve` 的静态文件层 —— “站点有的文件，读的时候也得有”

**为什么是它**：`kite build` 会把 `static/`、主题的 `static/` 与 `assets/` 拷进 `public/`，但 `kite serve`
在这之前**一个文件都不供**——一个作者的 `style.css`、`favicon.png`、文章里的 `![](/img/x.svg)` 在预览里
全是 404，而 `build` 之后又全都好。这是 §7-90，也是“浏览器看得见的字节”里最后一块没对齐的东西
（铁律 #16）。它同时把三件已经搬过的事串起来：`_index.md` 的 `bundleFile` 映射、
`staticRoots` 的拷贝顺序、以及 `http.ServeContent` 那一整套前置条件。

**Go 的契约**（`internal/serve/server.go::serveFile`/`serveBytes`/`staticRoots`、
`internal/render/theme/theme.go`、`net/http/fs.go::ServeContent`）：

- **两层**：`serveFile` 先问 `routes.bundleFile(rel)`（`build.MediaFiles`，每个 bundle 的
  `path.Join(outDir, within)`，同一个 output 被两个 bundle 拥有时报
  `both own …; rename one, or use the directory url style`），再**依序**问 `staticRoots`:
  项目 `static/` → `Theme.Static` → `Theme.Assets`（前缀 `assets/`）→ 每个插件的 assets（前缀
  `plugin.Dir/ID/`）。
- **主题的两层是 `fs.Sub`**：`themes/default` 只有 `i18n/layouts/screenshot.webp/theme.yaml`，
  `fs.Sub(fsys, "static")` 直接返回 **nil**，于是 `staticRoots` 里连那一条都不加（铁律 #123）。
- **压缩先于 Range**（`serveBytes`，码在 `server.go:958`）：`Vary: Accept-Encoding` 恒加；
  只有 `textLike(path.Ext(name))` 且 `len(data) >= 1024` 才协商；协商成时设 `Content-Encoding` 并把
  **data 换成压缩后的字节**，再交给 `http.ServeContent`——于是 **Range 切的是压缩流**，长度是压缩后的，
  而整份压缩时 `ServeContent` 见 `Content-Encoding` 就**不写** `Content-Length`（铁律 #121）。
- **`ServeContent` 的顺序**：`Last-Modified` → 前置条件（`If-Match`→`If-Unmodified-Since`→
  `If-None-Match`→`If-Modified-Since`，仅 `GET`/`HEAD`）→ 通过之后才设 `Accept-Ranges: bytes` →
  Range 解析 → 200/206。**`304` 与 `412` 没有 `Accept-Ranges`**（铁律 #126）。
- **`serveError`（416/500）删四个头**（`Cache-Control`/`Content-Encoding`/`ETag`/`Last-Modified`），
  但**保留 `Vary`**（铁律 #111）。`writeNotModified`（304）删 `Content-Type`/`Content-Length`/
  `Content-Encoding`，保留 `Cache-Control` + `Vary` + `Last-Modified`（铁律 #122）。
- **顺序是页面先**（`handle()`）：`router.lookup` 命中就是页面；没命中才 `serveExtra`→`serveStatic`→
  `serveMade`，最后 `notFoundTarget` 的 404 页。所以手写的 `static/posts/x/index.html` **不能**盖住真页面
  （铁律 #124）。
- **MIME 由本机注册表决定**（`type_windows.go` 遍历 HKCR）：`.csv`=`application/vnd.ms-excel`、
  `.zip`=`application/x-zip-compressed`、`.woff2`/`.ttf`/`.map`/`.webmanifest` **没有**（铁律 #120）。

**搬了什么**：

- `render/static_files.rs`（新，~520 行）：`Found{body_name,body,content_type,modified}`、
  `Site::static_file(path)`（剥 prefix → `clean()` → bundle 先 → `static_roots` 依序）、
  `Root{Plain,Under}`、`static_roots()`、`bundles()`、本机 MIME 表（`OnceLock`）、`served()` 的整套
  `ServeContent` 语义、`asks_for_anything()`/`non_empty()`/`parse_http_date()`。
- `render/encode.rs`（新）：`Wanted=[Zstd,Brotli,Gzip]`、`negotiate()`、`WORTH_COMPRESSING=1024`、
  `encode()`（gzip=`flate2`、brotli=`CompressorWriter`+`flush()`、zstd=`zstd::bulk`）。
- `render/mod.rs::page`：重排成**页面 → extras → 静态 → 404**（修 #124）；
  **前缀门** `Site::within()`（剥 prefix；`/blog` 本身→`Some("/")`；`/blogroll` 不算）；
  `prefix` 非空且 `within=="/"` → 302；裸 `/` → 302 `home_url()`，body 是 Go `http.Redirect` 的
  `<a href="…">Found</a>.` **逐字节**（`redirect()` + `html_escape()`）；页面压缩与静态文件同一套
  `negotiate`/`WORTH_COMPRESSING`（铁律 #205）。
- `previews.rs`：`Served::File(Found)`；`serve()` 先 `site.static_file(path)` 再 `answer`；
  `page(state,token,path,method,headers)` 签名扩展、`served(file,method,headers)`。**预览整站**，不只页面。

**四个真发现**

1. **Go 的 `handle()` 是页面先、文件后，我一开始反着写**（铁律 #124）。反着的后果只在一种情况下显形：
   一个 `static/posts/x/index.html`（或 `static/rss.xml`）与真页面同名。我当时把 extras 放在最前面，
   理由是“build 覆盖同名静态文件”——但那是 **build 的写盘顺序**，不是 **serve 的读顺序**；build 之后
   磁盘上只剩一份，serve 读到的就是那一份。两条顺序的混淆点在这里，记进 #124。
2. **`http.Redirect` 的正文是契约**：作者在 `kite.yaml` 里写 `baseURL: …/blog/`，裸 `/` 必须 302 到 `/blog/`。
   我一开始只答 `Location` + 空体，Go 答的是 `Content-Type: text/html; charset=utf-8` +
   `Content-Length: 29` + `<a href="/blog/">Found</a>.\n\n`。**`curl` 跟不跟是浏览器的选择，答什么是我们的**。
   逐字节对齐后两边 `Get-FileHash` 相同。
3. **`theme.Static`/`theme.Assets` 在目录不存在时是 nil，不是空 FS**（铁律 #123）。Go 用 `fs.Sub` 的
   nil 返回值来“不加这条根”，Rust 侧必须显式检查目录存在与否，否则一个内层为空的根会在 `static_roots`
   里挡在插件 assets 前面（今天没有插件 assets，所以这条还看不出后果——但它是 `kite build` 前置）。
4. **MIME 只能本机实测**（铁律 #120）。我按记忆写了 `.csv`=`text/csv`、`.woff2`=`font/woff2`，两个都错：
   Windows 的注册表里 `.csv` 是 `application/vnd.ms-excel`，而 `.woff2`/`.ttf`/`.map`/`.webmanifest`
   **根本没有**。写了个 `D:/aaa/tmp/mimeprobe` 把 40 个扩展逐个问 `mime.TypeByExtension` 才对上。
   教训：**平台查表是最不该凭记忆的地方**。

**对拍（新增 6 条，全绿）**：`static_parity_test.go`（5 条：`/style.css` `/favicon.png` `/tiny.css`
× 五种 `Accept-Encoding` 的压缩 200、8 种 `Range` 的 206/416、bundle 自己的 `photo.svg` + `robots.txt` +
miss、6 条越界路径**只断言不泄漏**、6 种 `If-*` 前置条件）；`previews_parity_test.go`（1 条新：
预览内的 `logo.svg`/`fonts/readme.txt`/`missing.svg`，最后一条走预览自己的 404 页所以要按 token 归一）。

**验证**：`go test ./internal/serve/ -count=1` **ok，164.2s，102 条全绿**；`kite-cli --bins` **224 passed**；
`kite-site --lib` **140 passed**；site1 **12/12**、site2 **54/55**（仍只有 §7-84 那一页）；
clippy `-D warnings` 干净；`cargo fmt -p kite-cli` 干净（`kite-site` 的 `codec.rs` 存量差异未动）。
带 `baseURL: …/blog/` 的前缀站三次实测：Go 与 Rust 的 `/`→302、`/blog`→200、`/about/`→404、`/blogroll/`→404
**状态与头与 29 字节正文全部一致**。

**Go 侧改动：只有一个新测试文件**（`internal/serve/static_parity_test.go`）。实现零改动，
这是铁律 #13 的第四条例外。

**下一位注意**：`kite serve` 现在**答静态文件**了，所以“页面 == 文件”这个假设在很多地方不再成立；
若把 `static/` 里的某个路径当护栏用（比如拿 `/style.css` 当“服务活着”的探针），记得它也可能是一个
**页面**，而页面先答。

---

## 5.36 性能实测：`kite serve` —— “先证明两边答的一样，再比谁快”

**为什么是它**：S39 之后 `kite serve` 在功能上齐了，但“齐了”不等于“能用”。用户的要求是**实测**：
真实站点、真实 URL、两边 release 二进制、同并发、同请求数、交替多轮，不看理论。

**前提（铁律 #128）**：数字只有在一侧和另一侧答的是**同一串字节**时才有意义。
四份静态文件（`style.css` 40482B、`app.js` 39522B、`logo.svg` 163B、`img/photo.png` 1414080B）与
`rss.xml`（7744B）**逐字节相同**；页面 CRLF 归一后相同（Go 多 378 个 `\r`）。

**夹具**（全在 `D:/aaa/tmp`，不进仓库）：
`bench/main.go` → `bench.exe`（单进程单 transport、`DisableCompression:true`、`--url/--n/--c/--ae/--warm`）；
`fixtures/main.go` 生成 CSS/JS/SVG/PNG；两份同内容站 `site-go`/`site-rust`（22 篇 md，pageSize:3）；
`run.ps1` 跑 14 个用例、交替两轮取各侧最好成绩。机器 12 物理核 / 20 逻辑核。

**第一轮（改之前）——两处真缺陷**：

| 用例 | Go | Rust | 速度比 |
|---|---|---|---|
| 文章页 c=1 | 166 | 845 | 5.07× |
| 静态 CSS c=12 | 13,429 | **1,512** | **0.11×** |
| `rss.xml` c=12 | 29,294 | **1,845** | **0.06×** |

**根因（铁律 #130）**：Go 的 `serve` 有两层缓存——`Server.project()` 的 `s.mu.RLock` 返回启动时读的
`s.site`，另有 `pagecache.go` 与 `watch.go`。Rust 的 `render::page` **每请求** `Site::open(root)`：
重扫 22 个 md、重编译主题模板，**3.07ms/请求**。差的是缓存，不是语言。

**四次修改，每次都先量再改**：

1. **`Site::shared(root)`**（`render/site.rs`）：`OnceLock<RwLock<Option<(root, stamp, Arc<Site>, ..)>>>`。
   缓存语义已实证：给 `about.md` 追加一行 → **下一次请求即可见**（20/20），改回 → 立即消失。
   文章页 5×→20×，但 `/` 仍 0.46×、CSS 仍 0.29×。
2. **`stamp` 用 `DirEntry` 属性**（铁律 #131）：1.008ms → 346µs。
3. **watcher（`notify`）驱动失效 + `RECHECK` 定期兜底**（铁律 #133）：“找变化”和“确认没变化”一样贵，
   答案是把判断交给内核。`WATCHING: OnceLock<RecommendedWatcher>` 递归盯 `content/` `themes/` `i18n/`
   与 `kite.yaml`，任何事件清空缓存。**但第一版写错了基准**——把 `Instant` 放在缓存元组里、只在
   `Site::open` 时写，于是 10ms 后快路径永久失效。探针量到 `shared=342µs`、计数器量到
   `stamps=60003 of 20000`，两个数字一对就定位了。改成锁外 `AtomicU64` + `LAST_LOOK` 后 **58ns**。
4. **静态文件内容 + 压缩结果缓存**（铁律 #135/#136）：163 字节的 `logo.svg` 曾经只有 8.8k rps，
   而同一框架答 77 字节 JSON 是 34.9k rps（28.6µs）——**差的 85µs 全在 5 次文件系统调用**。
   `Arc<Found>` 按路径缓存（>1MB 不存）+ `Found.packed` 按编码名缓存压好的字节。
   同时修了一个白工：`answer()` 未命中时也画 404 页，而 `page()` 接下来去取文件并丢掉——
   先问 `names_a_page()`（铁律 #134）。

**最终结果（14 个用例，交替两轮取各侧最好）**：

| 用例 | Go | Rust | 速度比 |
|---|---|---|---|
| `/` c=1 | 2,724 | **10,137** | **3.72×** |
| `/` c=12 | 8,995 | **24,179** | **2.69×** |
| `/` c=64 | 12,125 | **35,749** | **2.95×** |
| 文章页 c=1 | 171 | **10,221** | **59.7×** |
| 文章页 c=12 | 1,156 | **24,777** | **21.4×** |
| 文章页 c=64 | 1,670 | **35,066** | **21.0×** |
| 静态 CSS c=1 | 5,770 | **16,883** | **2.93×** |
| 静态 CSS c=12 | 13,575 | **29,418** | **2.17×** |
| 静态 CSS c=64 | 13,418 | **39,493** | **2.94×** |
| CSS gzip c=12 | 13,613 | **29,550** | **2.17×** |
| CSS br c=12 | 11,690 | **29,259** | **2.50×** |
| PNG 1.4MB c=12 | 2,808 | 2,592 | 0.92×（带宽上限） |
| `rss.xml` c=12 | 29,593 | **31,216** | **1.05×** |
| 404 页 c=12 | 13,367 | **23,960** | **1.79×** |

**13/14 反超，1 个持平**。PNG 那一条不是实现问题：2,600 rps × 1.41MB ≈ **3.6GB/s**，是 loopback
带宽到顶了，两侧 p50 都是 4.2ms。1.4MB > `KEPT`（1MB）所以它不缓存，而每次读盘的成本被传输时间
摊薄到看不见。

**回归**：`go test ./internal/serve/ -count=1` **ok 128.5s**（102 条全绿）；`kite-cli --bins` **224 passed**；
clippy `-D warnings` 干净；`cargo fmt -p kite-cli` 干净。**Go 侧零实现改动**（铁律 #13 的第五条例外：
压测夹具全在 `D:/aaa/tmp`，不进仓库）。

**未做的事，以及为什么**：`pagecache.go` 的对应物（渲染好的页面）**不需要**——Rust 渲染“/”（19KB、
22 篇 md 的列表页）只要 ~35µs，而 Go 那一层缓存正是它每请求 5.8ms 的原因之一。**缓存是手段，不是目标**。

---

## 5.37 S40:`order: weight` —— “先把规则读成数据,再让两个实现背靠背陈述”

**为什么是它**:这是 `kite build` 的第一个阻塞问题(§7-88),也是“内容模型”里唯一一处**列表顺序**与
**页间关系**同时被一个字段决定的地方。错一味就会在主线上错很多页。

**先读成数据**(`D:/aaa/tmp/orderprobe`):一个只有 `doc` kind(`dir: docs`、`order: weight`)的站,
四篇文档——`alpha`(20)、`bravo`(5)、`charlie`(无)、`delta`(10)。它们故意每种形状各一个:
最小 weight、中间两个、一个不写。Go `build` 的产物就是 oracle(11 targets/11 rendered/2 extra/13 files),
读出来是三句话:

- 列表:`bravo → delta → alpha → charlie`(weight 升序,**无 weight 的排最后**);
- 阅读序:`bravo → delta → alpha → charlie`,prev 是前一个、next 是后一个;
- 不写 `order` 就是博客:`delta → charlie → bravo → alpha`(newest first 列表,oldest first 读)。

**建模**:`kite_site::types::Order`(`Date` 默认 / `Weight`) + `Kind.order`。同时把 Go
`Registry.Declare` 的八条校验一并搬进 `types::kinds()`,返回 `Err(ConfigError)`(D217)——
因为它本来就是“产出 kind”的那一步,先校验后登记在 Go 侧是一个函数里的两行。

**排序**(D219/D220):`by_weight` 是 Hugo 的语义——有权重且非零在前升序,无/零在后,tie 按 title
再按 id;**`neighbors()` 的索引顺序统一成“读序”**,prev=position-1、next=position+1。
后者看起来只是写法,实际上是“date 的列表要反转、而 prev/next 也要反转”这类错误的唯一屏障。

**对拍三层**:

1. **拒绝串**(13 组坏 `kite.yaml`):`kind: post` / kind 重名 / dir 被占 / dir 重名 / 大写 kind /
   大写 dir / route 无 `:slug` / route 无 `/` / `layout: grid` / `order: size` / `taxonomy: Tags` /
   taxonomy 与 kind 同名 / 空 field key。**13/13 异常与退出码逐字节相同**,包括一个容易写错的细节:
   `route` 报错里的样例是 `as /doc/:slug does`——用 `dir`,而 `dir` 未声明时就是 kind 名。
2. **12 页逐字节**(`orderprobe/cmp.ps1`):列表页 + 四篇正文(每篇带 prev/next)+ taxonomy + 404 等。
3. **常驻测试**(`internal/serve/order_parity_test.go`):两条,一是 listing 与四篇的 prev/next,
   二是“把 `order` 行删了就回到博客”——后者是为了证明**默认值没跟着特性一起进来**。

**两个坑,都是“看不出”的那种**:

- 第一轮 6/12 页差,全都差在**同一行**:一行两个空格。Go 的 `baseof.html` 在 `description` 为空时,
  `{{ with }}` 块整个不出,但块外面的缩进留下了。Rust 主题写的是 `{%- else %}`——minijinja 的 `-`
  剥掉的是**整段连续空白**,不只是换行(铁律 #138)。修法不是加回 `-`,是显式输出 `{{ "\n  " }}`。
- 改完主题**没生效**。原因是 `build.rs` 只对主题**目录**做 `rerun-if-changed`——目录 mtime 只在
  增删文件时动(铁律 #139)。改成逐文件后,主题内容与嵌入字节才重新对上。

**回归**:`go test ./internal/serve/ -count=1` **ok 170.0s**(含两条新条);`kite-cli --bins` **224 passed**;
`kite-site` **143 passed**;clippy `-D warnings` 干净;`orderprobe` **12/12 SAME**、`site1` **12/12 SAME**、
`site2` **54/55 SAME**。

**遗留**:`site2` 的那一页(`posts/everything/index.html`,注 18 行)**与 order 无关**——它在加
`weight` 之前的产物里就存在,归入 §7-84 的高亮分词差异那一类,不是本轮的回归。

---

## 5.38 S41:`kite build` —— "把站读一次,写一次,再对两份字节"

**为什么是它**:前面四十步都在"答一个请求"。`build` 是第一个**把整个站写出去**的命令,
也是 `--impl=rust` 之外唯一能让两个实现背靠背产出**整片目录**的入口。它同时把所有既有切片
(BOM/codec、markdown、theme、url、extras、stamp)从"单页"推到"整站",所以任何一处偏差
都会在几十个文件里同时显形——这是最便宜的验收方式。

**结构**(`rust/crates/kite-cli/src/build.rs`,约 940 行):

- `Build{output,drafts,verify}` → `build()` 的序与 Go `build_cmd.go` 一一对应:
  找根 → `Site::open_for_build` → `pin_notice` → `problems` 拒绝 → 定 out → `check_out_dir`
  → `Staging::begin` → `render` → 读 `files` → `commit` → `Report` → `record_output` → `present`。
- `Staging` 就是 Go `internal/build/emit.go` 的 stage 换入:`<out>.kite-stage` 写满、
  `<out>.kite-previous` 换出、失败不留半成品。
- `Report` 的键序是契约:`targets,rendered,skipped,extra,files,output,took[,verified]`
  `[,next_due][,warnings]`;`took` 走 `duration()`(= Go `Duration.Round(100µs)`)。
- `check_out_dir` 是 Go `output.go` 的**六条拒绝串**逐字搬运(见铁律 #143 的触发条件)。
- `media()` 独立于 `render::site::Site::bundles()`:build 要的是"谁占了哪个文件名",
  server 要的是"这个 URL 该给哪份字节",两者对同一个 bundle 的读法不同(D227)。

**对拍矩阵**(每项都是**整片目录逐字节**,CRLF 归一后):

| 探针 | 站形 | 结果 |
|---|---|---|
| site1 | 12 页,目录式 URL | 14/14 SAME |
| site2 | 55 页,含高亮/多语言 | 57 中 1 处(D173,非回归) |
| orderprobe | `order: weight` | 13/13 SAME + `--verify` 两侧同一句 |
| base1 | `baseURL` 带路径前缀 | 14/14 SAME |
| ndprobe | 一篇 2027 到期的 scheduled | 9/9 SAME |
| warnprobe | 空 `baseURL` | 9/9 SAME + stderr 警告全文相同 |
| mediaprobe | `urlStyle: extension` + bundle 冲突 | 14/14 SAME + 冲突文案相同 |
| idprobe | 缺 `id` | 两侧同一句、exit=1 |
| defout | 默认输出目录 / `-o` / `KITE_BUILD_OUTPUT` | JSON 归一 `took` 后 `same=True` |
| noproj | 无 `kite.yaml` | 同上一条拒绝串 |
| subdir | 从 `content/posts` 里跑 | 14/14 SAME |

**本轮真修掉的两个 bug**:

1. **`urlStyle: extension` 全错**(D230)。`site.rs` 原来把 URL 与输出路径各算一遍,
   两处都写死了 directory 风格。`extension` 风格下产出**错的树**(`notes/one.html` 序号位置
   全偏)、且**不报双主人**——因为冲突检测也走那份错的输出名。修法是把 `Style` 提到
   `url.rs` 一处持有(`Style::of`/`Style::decorate`),`site.rs` 的 `address`/`paginate`/
   `output_of` 全部从它派生。**链接与文件必须同源,不许各算各的**(铁律 #143)。
2. **从子目录跑 build/serve 找不到项目**(本轮收尾时发现)。Go `project.FindRoot`
   逐级向上找 `kite.yaml`,`Rust` 只看当前目录。于是 `cd content/posts && kite build`
   在 Go 侧写整站、在 Rust 侧答 `kite.yaml not found`。补 `project::find_root`
   (`std::path::absolute` + `ancestors()`,**不**canonicalize——Go `filepath.Abs` 也不解析符号链接),
   `build` 与 `serve` 都改从它进门。

**extras 尾斜杠回归**(铁律 #145):url 重构顺手把 `planned()` 改成按 `key` 反拼 URL,
而 `key` 是 `trim_matches('/')` 之后的**路由键**,不含尾斜杠。rss/sitemap 的条目链接正是
读 `planned().url`,于是 `<link>…/posts/post-06</link>` 少了那一个 `/`——每处 1 字节,
`/rss.xml` 3010 vs 3017、`/blog/rss.xml` 1639 vs 1642、`/blog/sitemap.xml` 977 vs 989。
修法是 `planned()` 改回**按 `Route` 重算地址**(`address`/`paginate`/页面自己的 `url`),
不再从 key 反推。教训:`planned()` 的 `url` 是**给人点的地址**,`key` 是**表的索引**,
两者只在 directory 风格、且路径恰好一层时长得一样。

**`--verify` 与 `took`**:`--verify` 的第二次渲染必须复用同一个 `Now`(否则一篇恰好到期的
文章会让两次输出不同);两侧的成功句都是 `verified: two builds produced byte-identical output`,
失败时 `NOT reproducible, N file(s) differ:` + 每行 `  <file>`。对拍时 "took" 与输出目录
**必须同时归一**(铁律 #142)——`output` 是原样回显,两侧用不同目录必然 `same=False`。

**stamp / pin / next_due / warnings 四个旁路**:

- `kite-build.json`:`{"commit":"<40 hex>"}\n`,受 `build.stamp` 门控(D233);
  取值的顺序照 `internal/stamp`: `GITHUB_SHA` → … → `git rev-parse HEAD`。
- `pinNotice`:两行,`note: kite.lock pins Kite X, which the deploy builds with, and this is Y;` +
  `run 'kite wrapper' to build with Y, or ./kitew to run X`(D232)。只在**两侧都是 release 版**
  且 `kite.lock` 钉的版本不同时出现;dev 版不打印。
- `next_due`:只在**非 drafts** 构建时报(D231),JSON 是 `2027-03-01T00:00:00Z`,
  人话是 `next scheduled post is due 2027-03-01T00:00:00Z; build again then to publish it`。
- `warnings`:空 `baseURL` 且 feed/sitemap 至少开一个时,stderr 一行 + JSON 数组一项;
  两侧全文相同。

**回归**:`go test ./internal/serve/ -count=1` **ok 166.3s**;`internal/cli` + `internal/config`
ok;`kite-cli --bins` **228 passed**;`kite-site` **143 passed**;clippy `-D warnings` 干净;
`cargo fmt --all --check` 空。整站口径:site1 14/14、site2 57 中 1(D173)、orderprobe 13/13、
base1 14/14、ndprobe 9/9、warnprobe 9/9、mediaprobe 14/14、subdir 14/14。

**遗留**:见 §7-88 之后新增的 build 项——`--impl=rust` 尚未覆盖 build(只覆盖 serve),
`kite build` 也未接 `--quiet`/插件 hook;`verify` 的 diverged 列表在两侧都还没被真正触发过。

---

## 5.39 S42:`kite new` 与 `kite doctor` —— “一条造名字,一条发身份”

**为什么是它们**:CLI 面还有十几条命令,但只有这两条**只靠已经搬完的东西**就能跑到底:
`new` 走 `create::settle` + `codec::encode_new` + `settings::write_atomically`(与 `POST /contents`
同一条写盘路径),`doctor` 走 `scan::scan`(与 `/site`、`build`、`serve` 同一个读站器)。
它们也是第一次让 Rust 二进制**写内容文件**,而不只是写站点输出。

**结构**:

- `src/new.rs`:`New{kind,title,draft}` → `run()` 里 `project::open_root()` → 找 kind
  (**未知名单按配置顺序 join " "**：`unknown content kind "nosuch" (known kinds: [post page])`)→
  `create::new_id(now.as_millis())` → `Item{status, created_at, published_at, body:"\n"}` →
  `create::settle(..., stored=None, exists=&|_| false)` → `codec::encode_new` → `write_atomically`。
  stdout 一行源路径(非 `--json`);`--json` 是 `{id,kind,locator,slug,written:[…]}`(**key 按字母**,
  因为 Go 答的是 map)。
- `src/doctor.rs`:`Doctor{fix_ids}` → `open_root` → `Project::open` → `scan::scan` →
  `duplicate_ids()` (**直接 bail**,不打印报告)→ `Report{root,items,missingIds,problems,packages,kite,fixed}`。
  人话分六节,顺序 = `unreadable files:` → `themes and plugins:` → `Kite release:` →
  `assigned ids to N file(s):` → `N file(s) have no id:`(+尾行提示)→ `no problems found`。

**对拍矩阵**:

| 项 | 侧 | 结果 |
|---|---|---|
| `new post "Same Title"` ×3 + `new page --draft` | 文件字节(归一 ULID/时间) | SAME ×4,含 `same-title-2`/`-3` 后缀 |
| `new post "Json & <Probe>" --json` | stdout | SAME(`&<>` 转义也一致) |
| `new nosuch "Title"` | stderr + exit | SAME,exit=1 |
| 项目外 `new`/`doctor` | stderr + exit | SAME,含 `run 'kite init' to create one` |
| `doctor`(人话/`--json`) | stdout | SAME,含 `missingIds` 与 `kite` 两节 |
| `doctor --fix-ids` | 文件字节 | SAME(`id` 追加在**末尾**、`updated_at`=原 `created_at`) |
| `doctor`(重复 id) | stderr + exit | SAME,exit=1,两份路径**排序** |
| `doctor`(front matter 坏) | 人话 | 前缀对齐为 `locator: `;YAML 正文**不同**(见下) |

**本轮真修掉的两件事**:

1. **`kite new` 一上手就报 slug 冲突**(D235)。`New` 一开始就把 `item.slug` 填成了 title 的
   slug,而 `create::settle` 判“这个名字被占”的条件是 `stored.slug == item.slug && stored.id != item.id`;
   一个还没身份的新条目 slug 已填,于是**任何重名都变成拒绝**。Go 侧 `settle` 拿到的是**空 slug**,
   由它自己算,“重名”就变成“取下一个编号”。修法是 `slug: String::new()`——**名字是 settle 的活,
   不是命令行的活**。
2. **`item::decode` 报错用 `path` 而不是 `locator`**(铁律 #151)。bundle 下二者不同,
   于是 `doctor` 多吐一级目录。这是从 `scan.rs` 一开始就带过来的,只因 S42 才第一次**被人看见**
   (serve 与 build 都把 problems 藏进 JSON 的一个数组里,没人读过前缀)。

**有一处是明知不同、且不打算修**:坏 YAML 的**描述**来自解析库。Go `yaml.v3` 说
`yaml: line 1: did not find expected ',' or ']'`,Rust `serde_yaml` 说
`did not find expected ',' or ']' at line 2 column 1, while parsing a flow sequence at line 1 column 8`。
两者的**前缀**与**被拒绝的事实**一致,正文是库自己的话。“把 yaml.v3 的错误文本表搬过来”会是一张
无穷尽的表,而且每个新语法错都要补一条。归入“已知不同”(同 help,D7 / 铁律 #152)。

**clap 参数错与 cobra 不同形**(铁律 #152):`kite new post`(缺参)在 Go 是
`kite: accepts 2 arg(s), received 1` exit=1,Rust 是 clap 的 usage 块 exit=2;未知 flag 同理。
这是**入口形状**而不是业务契约,与 help 同类;已记录,不伪造。

**回归**:`go test ./internal/cli/ ./internal/serve/ ./internal/store/... ./internal/index/` 全 ok;
`kite-cli --bins` **235 passed**(新增 7 条);`kite-site` **143 passed**;clippy `-D warnings` 干净;
`cargo fmt --all --check` 空。整站口径未变:site1 14/14、site2 57 中 1(D173)、orderprobe/base1/
ndprobe/mediaprobe 全 SAME。

**遗留**:`doctor` 没搬 `--json` 以外的任何开关(Go 也只有两个);`new` 的 `--kind` 默认值
(Go `new` 不带 kind 时取配置的第一个)已对齐但未单测;`apps.key`/`site.timezone` 类校验仍未接。

---

## 5.40 S43–S45：把构建产物直接发出去 —— “后台重编译,前台只读字节”

**为什么是这一块**。S42 之后 Rust 侧的 `kite serve` 已经比 Go 快一个数量级,但它是**进程内渲染器**:
每个请求都要 `Site::shared` → 命中缓存 → `theme.draw()` 拼整页 → 协商压缩。用户的目标不是“更快”,是
“后台 markdown 预渲染 + 前台近似反向代理”。这两件事不一样:

```
之前：请求 → 内存里的 Site → 模板拼装 → 压缩 → 返回      （每请求都花 ~148µs CPU）
现在：请求 → public/ 里的字节 → 压缩 → 返回              （稳态零系统调用）
      content 变了 → 后台 build → public/ 换一份 → 缓存随站点一起换
```

**三个部件**,各自可单独验收:

1. **`published.rs`(S43)** —— 一个 `OnceLock<RwLock<Option<Arc<Published>>>>`,装着
   `{root, out, prefix, style, files}`。`keep()` 是一个 tokio 循环:启动时先 build 一次,之后每
   一次 watcher 事件 debounce 250ms 再 build;build 还报 `next_due`,所以**排期到点的文章会自己
   出现**,不需要有人恰好存一次盘。build 失败时 `forget()`,请求回落到渲染——作者刚写坏的页面
   他看得见,而不是看着旧版本。
2. **`render::page` 的两条路(S44)** —— `published_page()` 先问 `Published::page_file()`,
   命中就直接 `static_files::served(..., Freshness::ByName)`;未命中才走原来的渲染。页面的
   URL → 文件映射靠 `style`(directory / extension)决定,普通情况**只试一个名字**。
3. **`Freshness`(S45)** —— `served()` 多一个参数:`NoStore`(静态文件,Go 的原语义)与
   `ByName`(页面,`Cache-Control: no-cache` + `ETag: W/"<len>-<mtime_ns>"`)。
   `If-None-Match` 命中答 304(二十几字节),`If-Match` 不中答 412。

**本轮推翻过的两个设计**(都记进了 D 号):

- **“每次请求从 public/ 读文件”更慢**(D240)。同一个二进制、同一个页、同一台机:
  读盘 14,805 rps,c=64 时 16,585;渲染 16,838 / 24,003。原因是 `open+read+close` 三次系统调用
  比“在已解析模型上拼模板”更贵——**这正是 RETRO #135 那条“163 字节的响应慢在五次系统调用”的重演**。
  修法不是回退,是把“读过的那一页”留在 `Published` 里:**build 是唯一的失效器**,换站点就换
  整张表,于是既没有失效判断,也没有每请求的系统调用。修完 34,692 rps(c=64)。
- **watcher 范围原本是项目根递归**(D241)。它把 `public/`、`.kite/`、`.git/` 都算成输入,于是
  build 写 `public/` 就会触发下一次 build。收窄到 `kite.yaml` + `content` + `themes` + `i18n` +
  `static` + `layouts`;`stamp()` 同步加上 `static`/`layouts`(它原本就漏了这两个)。

**对拍**:

| 项 | 结果 |
|---|---|
| 服务器后台重建的 `public/` vs `kite build --output` | **逐字节相同**(61 文件) |
| 服务出的页面 vs Go 服务出的页面 | 去掉 Go 注入的 live-reload `<script>` 后 **home/list/404 逐字节相同**;`posts/everything` 差高亮分词(D173) |
| `style.css` / `rss.xml` / `sitemap.xml` | SAME |
| 整站口径 site1/orderprobe/base1/ndprobe/mediaprobe | SAME;site2 仅 `posts/everything/index.html`(D173,非回归) |
| 改一篇 → 1.6s 内页面变化 | 是;连改 6 次 → 只重建 1 次 |
| 新建一个没有 `id` 的页面 | build 拒绝、`forget()`、回落渲染,页面仍答 200 |
| 稳态 10 秒空闲 | 重建计数 0(不自激) |
| 新项目首启 | 恰好 1 次重建(不是 2 次) |

**性能**(同机、release、14 用例 × 2 轮交替取快者):

| 用例 | 并发 | Go | Rust | 倍数 |
|---|---:|---:|---:|---:|
| 文章页 | 1 | 62 | 12,910 | **210×** |
| 文章页 | 12 | 523 | 25,671 | **49.1×** |
| 文章页 | 64 | 653 | 33,182 | **50.8×** |
| 首页 | 1 | 1,637 | 13,334 | **8.15×** |
| 首页 | 12 | 7,256 | 25,354 | **3.49×** |
| 首页 | 64 | 8,439 | 35,968 | **4.26×** |
| 静态 CSS 40KB | 12 | 11,621 | 19,791 | 1.70× |
| 静态 CSS 40KB | 64 | 11,290 | 28,903 | 2.56× |
| CSS gzip | 12 | 9,239 | 21,143 | 2.29× |
| CSS br | 12 | 6,152 | 20,312 | 3.30× |
| PNG 1.4MB | 12 | 2,485 | 2,472 | 0.99×(带宽到顶) |
| `rss.xml` | 12 | 22,363 | 22,283 | 1.00× |
| 404 页 | 12 | 9,788 | 17,314 | 1.77× |

**12 胜 2 平 0 负**。相对 S42 的纯渲染口径:文章页 c=1 6,733→12,910,c=64 13,075→33,182;
首页 c=64 12,427→35,968。

**回归**:`go test ./internal/cli/ ./internal/serve/ ./internal/store/... ./internal/index/` 全 ok
(serve 68.3s,102 条对拍);`kite-cli --bins` **242 passed**(新增 7 条);`kite-site` **143 passed**;
clippy `-D warnings` 干净;`cargo fmt --all --check` 空。

### 5.41 S46：用户态零拷贝 —— `Vec<u8>` → `Bytes`

**问的问题**:“都是内存上的功能,做到零拷贝或者内核态就能实现吗?要求 Linux?”

**结论先写**:内核态那条对这里**用不上,而且要求 Linux**(`sendfile`/`splice`/`io_uring IORING_OP_SEND_ZC`);
真正能拿到的是**用户态**那份拷贝,不需要 Linux。

| 手段 | 平台 | 为什么这里用不上 |
|---|---|---|
| `sendfile(2)` | Linux | 它把**文件**送到 socket。我们的正文在内存里（而且正因为从盘上读更慢才在内存里）；盘上那条路径可以 `sendfile`，但它本身是慢的那条 |
| `splice(2)` | Linux | 同上，而且要一个管道 |
| `io_uring SEND_ZC` | Linux 6.0+ | tokio 的 io-uring 后端还不成熟；且与 TLS 互斥 |
| `TransmitFile` | Windows | 同样只对**文件** |
| **`Bytes` 而不是 `Vec`** | **全部** | 这才是瓶颈:每请求一次 `Vec::clone()` |

**改了什么**:

- `static_files::Found.body` 与 `packed` 的缓存: `Vec<u8>` → `axum::body::Bytes`(axum 转出的 `bytes::Bytes`,
  不用加依赖)。范围请求从 `body[a..b].to_vec()` 改成 `body.slice(a..b)`。
- `extras::Extra.body` 与 `Site.extras: BTreeMap<String, Vec<u8>>` 同样改成 `Bytes`。
- `encode::encode` 从 `Vec<u8>` 收成 `&[u8]`(失败回退从“把原 Vec 退回去”改成 `to_vec()`)。
- `published::names_a_page()`:地址的**最后一段带扩展名且是站点会发布的类型**(查 MIME 表)时,
  它不是页面,**不去开任何文件**。之前每请求都对 `rss.xml/index.html` 做一次必然失败的 `open`。

**数字**(同机、release、14 用例交替两轮):

| 用例 | 并发 | Go | 改前 | 改后 |
|---|---:|---:|---:|---:|
| PNG 1.4MB | 12 | 2,655 | **760** | **3,529** |
| 静态 CSS 40KB | 12 | 11,209 | 14,609 | 21,309 |
| `rss.xml` | 12 | 22,161 | 16,430 | 23,139 |
| 文章页 | 64 | 645 | 34,692 | 33,122 |
| 首页 | 64 | 8,484 | 35,968 | 34,878 |

**1.4MB 那张图是这一节的全部理由**:760 → 3,529 rps(1.06 GB/s → 4.94 GB/s)。
上一节把它写成“0.99×，带宽到顶”——**那是错的**。“到顶”的是我自己的拷贝,不是带宽。

**最终:14/14 全胜**(之前 12 胜 2 平,`rss.xml` 0.97× 是唯一还丢的那一项;修掉那次
无意义 `open` 后变成 1.04×)。

**遗留**:内核态那条没做,也不需要——剩下的每请求成本是 HTTP 解析、头构造与路由,
不是字节搬运。真要让 1.4MB 再快一个量级,得换协议(HTTP/2 多路复用)或交给 `sendfile`
(只在服务 `public/` 里的静态文件时才成立,而那又是一条比内存慢的路)。

**遗留**:页面与静态文件走两条路(页面 `ByName`、静态 `NoStore`),`ETag` 只对页面生效——
这是有意的,静态文件的 `no-store` 是 Go 的契约;`Published` 的 `files` 上限 32MB,超出后回落读盘;
`serve` 仍不读 `public/` 里**非页面**的文件(图片仍从 `static/`/bundle 内存读)。

---

### 5.42 S47：热状图 —— “先分清哪一件是我的代码”

**问的问题**:“性能向优化，看热状图”。

**先说工具,因为结论取决于它**:本机没有 `perf`/`samply`/`cargo-flamegraph`/`pprof`/`procdump`,
有 `wpr` 但**没有** `wpaexporter`,`pprof`/`inferno` 也不在离线 registry 里。ETL 抓得到、**符号比不了**,
一条平铺不了堆栈的采样曲线不比直接量有用。所以换成**成本分解探针**:往 `render::page` 的每一级
塞时间,把 `publish 之后的答案丢捧`。这种账本不需要栈。

**第一件事实:服务路径早就到地板了。**

| 探针 | 成本 |
|---|---:|
| `published_page` 命中 | **15 ns** |
| `Site::shared` | 117 ns |
| `Site::static_file("/style.css")` | 772 ns |
| `served(style.css, identity)` | 2,859 ns |
| `Site::static_file("/img/photo.png")` | **427,133 ns** |
| `render_page` 回落 | 56,256 ns |
| 页面 gzip 23KB | **~660,000 ns** |

判据是一个**零业务的对照服务器**:Go `net/http` 只回一个固定 23,050 字节的体。

| 并发 | Rust axum 23KB | Go stdlib 23KB | 真实文章页 |
|---:|---:|---:|---:|
| 12 | 21,077 | 19,173 | — |
| 64 | 38,423 | 35,720 | 38,814 |
| 128 | 51,497 | 49,866 | 51,772 |
| 256 | 67,287 | 64,957 | 63,166 |
| 512 | **74,144** | **70,298** | 69,412 |

**这张表改变了上一轮的结论**:以前报的 38k 不是天花板,是曲线中段。c=512 才碰到 74k,
而那时**服务端只用 3.39 核**(`CPU 4.69s / 壁钟 1.4s`),两个客户端并上去只多 3%
(76,458 vs 74,144)——**是 loopback 的墙,不是我的锁**。`8×20k` 同页压力测试 8,576 ns/call、
117k calls/s 聚合,也没有锁病。

**真正改掉的两处,都不在“快路径”上:**

1. **`served()` 里一个写出去再读回来的往返.** `If-Unmodified-Since` 比的那个时刻写成了
   `parse_http_date(http_date(unix))`——HTTP 日期精度是**秒**,所以格式一次再解析回来得到的
   就是 `unix` 本身。删掉:**2,859 → 1,463 ns**。`content_type` 同一处 `clone()` 改 `&str`。
2. **`KEPT = 1 << 20` 把最重要的一种情况搞反了.** 上限是**单文件**,所以 1.4MB 的照片
   **每请求重读一次**——正是缓存存在的理由。改成**总额 32MB**(`Site.kept: AtomicU64` 记总重):
   **427,133 → 838 ns**。占用的内存还有界,而“占不起就不占”的退路还在。
3. 顺手:`static_roots()` 每次请求新建一个 `Vec` 加三个 `PathBuf`——它一个站不变,
   挪进 `OnceLock`。`static_file`: 785 → 611 ns。

**HTTP 层的结果**:

| 用例 | 并发 | Go | 改前 | 改后 |
|---|---:|---:|---:|---:|
| PNG 1.4MB | 12 | 2,543 | 3,529 | **5,852** |
| PNG 1.4MB | 512 | 5,077 | — | 6,135 |
| 静态 CSS 40KB | 12 | 10,739 | 21,309 | 20,190 |
| `rss.xml` | 12 | 20,859 | 23,139 | 21,660 |
| 文章页 | 64 | 646 | 38,113 | 38,113 |
| 首页 | 1 | 1,552 | — | 13,476 |

**14/14 全胜**(最差 `rss.xml` 1.04×、CSS 1.83×、404 1.71×)。PNG 那张从 3,529 到 5,852
不是零拷贝的功劳——是**不再每请求重读 1.4MB 的盘**。

**这一轮反复撞上的同一句话**:我会把“我的代码慢”误读成“机器到顶”。上一轮是 `memcpy`
(铁律 #162),这一轮是**并发数取太小**——c=64 的 38k 被我当成天花板用了好几轮。
量天花板先量**同一台机器上的零业务对照**,并且沿**并发轴**找到拐点,再谈“到顶”。

**验证**:`kite-cli --bins` **243 passed**(+1:`the_instant_a_date_names_is_the_instant_the_file_was_written`);
`kite-site` 143 passed;clippy `-D warnings` 与 `cargo fmt --check` 干净;
Go `./internal/serve/` 68.7s(102 条对拍)、`./internal/cli/` 8.6s;e2e **17/1**(`github.spec.ts` 已知红);
`If-Unmodified-Since` 早/等/晚/非日期、`If-Match` `*`/`"1-1"`、`If-Modified-Since` 九种组合
用 Go 探针与 Go 服务端**逐项同号**(§7-79 至此已对拍)。

**没做的**:内核态零拷贝(结论同 §5.41:要 Linux、且只对文件);gzip 回落的 660µs
只在**冷页**(发布表没有这一页)上出现,而 `Published` 存在时那条路根本不会走;
多段 `Range` 仍是已知不同(§7-78)。

---

### 5.43 S48：四个每请求分配，与一个把账算清了才发现的真相

**问的问题**:“只管 rust 版本”“压到物理极限”。

**先说一件挡住整轮的时**:`wrk` 在本机跑不了。`wg/wrk` 的 GitHub releases **零个二进制**;
前十个移植仓库**没有一个**发 `.exe`;`wrk` 的 `ae.c` 在 Windows 落到 `select()`,
`FD_SETSIZE` 是 64——**连接数上限 64**,而这一轮要量的是 c=32 到 c=512。所以自建了
`loadgen`(tokio 多线程、keep-alive 复用、`-p` 管线、每请求延迟、状态直方图),
并用第三方 `bombardier` 交叉校准(~100k 两边吻合)。

同时建了**一族零业务地板**,因为“快”只有在同一个框架里比较才有意义:

| 地板 | 含义 | 结果(23KB,c=32 p=16) |
|---|---|---:|
| `floor-rs` | 裸 TCP 线程,不解析 HTTP | 421,084 rps = 9.26 GB/s |
| `floor-tokio` | 与 axum 同一个 IOCP 事件泵 | 546,655 rps / 17,486 ns |
| `axum-floor` | 最小 axum,零拷贝 `Bytes` 正文 | ~500,000 rps / ~30,500 ns |

**第一步是把 Go 那边的对比修公平**:Go 版 `serve` 默认注入 1,110 字节的 live-reload 脚本,
`--live-reload=false` 之后两边差 134 字节(就是 §7-84 的高亮分词)。`rss.xml` 两边
7,744 字节逐字节相同。

**第二步找到热路径上的四个每请求分配**:

1. **`Files` 没有按地址记答案.** 每次请求都要从句柄里挑一个候选、拼 `rel/index.html`、
   分配 `PathBuf`。改成 `answers: HashMap<String, Arc<Found>>` **只记命中**——miss 本来
   就走到 404 慢路径,而且那是爬虫唯一能让它无限增长的入口,所以有上限 `ANSWERS = 1 << 16`。
2. **`Found` 上三个头每次都现算.** `ETag` 是 `format!`, `Last-Modified` 是一整串日历
   推算,`Content-Type` 是查表再 `String`。三者都是“文件不变就不变” -> `OnceLock<FoundHeaders>`。
3. **`content_type()` 每次分配一个 `String`** 只为问“这是不是个页面”。新增 `kind_of()`
   从 `'static` 表**借用**,热路径走它;`content_type()` 保留为 `String` 包装给少数要 owned 的调用方。
4. **`encode::negotiate` 每请求 `to_ascii_lowercase()` 一次大写的拷贝,**
   `text_like` 每请求造一个小写扩展名。改成 `holds(value, word)`
   (`windows().any(eq_ignore_ascii_case)`)和 `TEXT_LIKE: [&str; 12]` 常量,就地比。

**第三步是这一轮真正的收获:减法探针.** 既然采不到火焰图,就把 `published_page` 拆成
几级短路,用环境变量选,每级跑一次 c=32 p=16:

| 级 | 到哪一步为止 | rps | ns/req |
|---|---|---:|---:|
| 5 | 固定 23KB 正文,连 `of()` 都不进 | 506,964 | 27,215 |
| 3 | + `published::of()` | 525,725 | 27,068 |
| 1 | + `page_file()` + 纯正文,**无头** | **554,918** | **26,088** |
| 2 | 同上加**一个** `Content-Type` | 505,926 | 27,880 |
| 0 | 完整 `served()`,共七个头 | 439,758 | 31,392 |
| — | `axum-floor` 对照 | 522,458 | 27,574 |

**这张表把上一轮的猜测全推翻了**:

- `of()` 和 `page_file()` 合起来**是负的**(在噪声里)——查找不是成本,那条 `answers` 缓存其实
  答的是“别每请求分配 `PathBuf`”,不是“别每请求查找”。
- **加一个头就掉 49,000 rps**。完整 `served()` 共手个七个头,比“只有正文”贵 **4.8 µs**。
- 所以钱花在**响应头的构造与发送**上,不在我的查找逻辑上。

**改了什么**:`FoundHeaders` 里不再存 `content_type` 的 `HeaderValue`——`content_type`
挂着的是**跨请求共享的字节**,每个请求 clone 它是一次原子引用计数,在二十个线程上全改同一根
cache line。改成每次从 `kind_of()` 借 `&'static str` 写进答案,是一次拷贝、零引用计数。

**试过又推翻的一条**:把 `etag`/`last_modified` 也从 `HeaderValue` 改成 `String`。
理由听上去一样(拷贝比原子便宜),但实测**静态文件变慢了**:CSS 5.31× → 4.38×、
`rss.xml` 1.05× → 0.91×。`String::clone` 是一次 `malloc` + `memcpy`,在二十个线程上
过分配器,tcache 抢得比原子凶。改回 `HeaderValue`,只保留 `content_type` 那一条。

**结果**(`loadgen`,两轮交替取快者,Go 服务重启后测):

| 用例 | 并发 | Go | Rust | 倍数 |
|---|---:|---:|---:|---:|
| `/` | 1 | 1,741 | 26,675 | 15.32× |
| `/` | 12 | 8,222 | 97,766 | 11.89× |
| `/` | 64 | 10,392 | 135,509 | 13.04× |
| 文章页 | 1 | 61 | 26,782 | **439.05×** |
| 文章页 | 12 | 508 | 96,178 | 189.33× |
| 文章页 | 64 | 610 | 126,198 | 206.88× |
| `style.css` | 12 | 11,663 | 61,051 | 5.23× |
| `style.css` | 64 | 11,434 | 77,953 | 6.82× |
| `rss.xml` | 12 | 69,015 | 69,381 | 1.01× |
| `photo.png` 1.4MB | 12 | 2,230 | 5,282 | 2.37× |
| 404 | 12 | 11,850 | 35,277 | 2.98× |
| `rss.xml` gzip | 12 | 72,123 | 76,159 | 1.06× |
| `rss.xml` br | 12 | 71,920 | 76,714 | 1.07× |
| 文章页 gzip | 12 | 498 | 94,312 | 189.38× |

**14/14**,与上一轮一致。

**到没到物理极限——这次能答了**:kite 峰值 **449,726 rps @ c=32 p=16**,
同一个点上 `axum-floor` 是 **518,589**(86.7%)。ns/req 32,763 vs 30,532,**差 2.2 µs**。
CPU 账本:裸 tokio 17.5 µs → axum 框架 +13.0 µs → **kite 自己的代码 +2.2 µs**。
上一轮这个数是 35,497 与 30,860(差 4.6 µs),现在撑到一半。剩下的 2.2 µs 里,
七个头的序列化和 hyper 的 `Response` 组装是同一件事——**再压就是重写 hyper**,不在目标线上。

**顺手发现、没动的**:`/nope-404` 走 `render_page` 全站渲染回落,**35,277 vs 地板 909,271**
——`answers` 只缓存命中,miss 到 404 的路仍然每请求画一遍整站(§7-112)。

**验证**:`kite-cli --bins` **243 passed**;`kite-site` **143 passed**;clippy `-D warnings`
与 `cargo fmt --check` 干净;site1 `build` 对拍(`--ignore-cr-at-eol`)为空;
静态文件与 Go **头与字节全同**(`/style.css`、`photo.png` 1,414,080、`rss.xml` 7,744、
`sitemap.xml` 3,751);e2e **17/1**(`github.spec.ts` 已知红);Go `./internal/serve/`、`./internal/cli/` ok;
条件请求 304/412 实测仍对(§7-79)。

**两个测量教训**:一、Go 服务**重启后要预热**:同一份 `rss.xml` 重启后是 75,362,
连跑一阵后报 87,290(+16%),那一轮 11/14 全是这个假象。二、减法探针比计时探针可靠:
管线上一段的时间会被下一段的重叠、预取、分支预测改掉,而“把它短路掉以后 rps 掉多少”
是能直接相减的。

### 5.44 S49：从“一个博客作者”的位置上走一遍 —— 缺的不是命令，是三处语义

用户问的是**“现在博客还差什么”**,所以我没读代码,而是从一个写博客的人的位置上
把整个流程走了一遍:新建站点 → 写文章 → 本地预览 → 构建 → 发布;每一步都拿
Go 参考实现 `kite-go.exe` 并排跑同一条命令、同一份项目,比输出、比字节、比状态码。

**先摆清缺的名单**(这是用户能看懂的那一半):Rust 侧只有
`version/new/doctor/build/serve` 五个子命令,Go 侧还有
`init/run/publish/list/index/theme/plugin/apps/ping/github/auth/openapi/import/
wrapper/completion/help`。空目录下两个二进制都拒绝启动(`no kite.yaml found`),
但 Go 有 `init` 能从零建站,Rust 没有——**从零建站那条路是断的**。

**但名单不是答案。** 真正有害的是我在走流程时撞到的三件事,它们全都是
**语义**问题,而不是“少了一条命令”:

1. **`description` 没有被当成 markdown 读**(渲染 bug,已修)。
   一个作者的 front matter 写着 `description: Written to stand *alone*.`。
   Go 的列表页显示 `Written to stand alone.`,Rust 显示 `Written to stand *alone*.`——
   星号露在页面上。同一份输入,`&amp;` 还更糟:Rust 输出 `&amp;amp;`,
   即**二次转义**,读者看到的是 `&amp;`。

   根因是 `described()` 的注释写的是“what its front matter says, **and nothing else**”,
   于是它把原文直接交了出去。Go 的 `summarize(description, body)` 是
   `markdown.Excerpt(description)`——**description 与 body 用同一个 markdown 读法**,
   因为它们是同一只手写的。

2. **但修法不能把两件事并成一件**(这是本条更值钱的一半)。
   我第一版把 `described()` 改成返回“读成纯文本”的值,结果对拍立刻反过来:
   site2 的 `posts/note-19` 里,Go 的 `<meta name="description"
   content="Written to stand *alone*.">` **保留星号**,而我的去掉了。

   Go 把两者分得很清楚(`internal/build/build.go:766`、`internal/render/model.go:194`):
   - `Description()` → `item.Meta["description"]` 的**原文**。它进的是 meta 标签,
     是搜索结果里读者第一眼看到的那句话。**替作者删星号就是改他的字。**
   - `Excerpt()` → `markdown.Excerpt(description)`,即**读过的纯文本**。它进的是
     列表和 feed,是离开页面被读的地方,标记在那里只会被看见。

   所以最终是两个函数:`described()`(原文,给 meta)与
   `summary_of()`(读过的,给列表与 feed)。**同一个字段,两个去处,两种读法。**

3. **`kite serve --drafts` 不存在**,而它是“能写博客”的前提(已补)。
   一个作者在草稿上按保存,然后在浏览器里打开 `content/posts/<slug>/`——
   Rust 答 404。Go 答 200,19,387 字节。**一篇文章在发布之前根本看不见。**

   底层其实早就有了:`Site::of(root, config, drafts)` 收 `drafts`,
   `shown()` 按 `IsPublic` 判——`build --drafts` 一直在用它。断的是**中间那段**:
   `Site::shared(root)` 把 `drafts` 硬编码成 `false`,而 `State` 里根本没有这个字段,
   `serve` 也没有这个 flag。所以我补的是一条**已有能力没接上线**的链:
   flag → `State.drafts` → `render::page(.., drafts)` → `Site::shared_with(root, drafts)`
   → `Site::of(root, config, drafts)`。

   **补这条链时唯一的真陷阱:`drafts` 必须进缓存键。**
   `Site::shared` 的缓存键原本只有 `(root, stamp)`。只加参数不修改键的话,
   同一个进程里带不带 `--drafts` 会命中同一份缓存——**要么把草稿放到公开站上,
   要么把草稿从作者眼前藏起来**,取决于哪个先到。所以 `Held` 从
   `(PathBuf, u64, Arc<Site>, Instant)` 变成 `(PathBuf, u64, bool, Arc<Site>, Instant)`。

   实测两边逐项一致:不带 flag 时草稿 404;带 flag 时草稿 200(19,035 字节);
   首页两边**都不**列草稿(首页命中的是构建产物,而构建从不写草稿——这不是 Rust 的缺陷);
   `/api/v1/contents` 两边草稿各出现 3 次。

**顺手补的两件**:`serve --open`(Go 的 `rundll32 url.dll,FileProtocolHandler` /
`open` / `xdg-open`,失败只警告,不阻塞服务)与 **`kite run`**——就是
“serve + drafts + write + open”。`run` 刻意做成 `Run::into_serve()` 而不是
第二份 `run()` 主体:**两个副本会漂移,而漂移的那个是作者每天用的那个。**

**验证**:`kite-cli --bins` **246 passed**(+3:两个 `described`/`summary_of` 分工、
一个 skim 的 description-markdown);`kite-site` **144 passed**(+1);
clippy `-D warnings` 与 `cargo fmt --check` 干净;对拍 **site1 0 / site2 1(仍只有
D173 高亮分词)/ orderprobe 0 / base1 0**;`excerptprobe` 七条 description 语义
(emph/strong/code/link/entity/escaped/tildes)**逐字与 Go 相同**;e2e **17/1**(基线)。

**这一轮的方法论**:名单好列,**语义要撞**。`description` 那条只有把两边渲染成
HTML 放在一起看才会发现——`doctor` 说 `no problems found`,`build` 说
`58 rendered`,测试全绿,而页面上就是有星号。

### 5.44 续：`kite init` —— 把“从零建站”那条断掉的路径接上

上一节盘点出的第一个真缺口是“空目录下两个实现都拒启动,而 Go 有 `init`”。
补它的时候有一条纪律:/**不要重新发明模板**。

`kite init --yes` 在 Go 侧写出六个文件:`kite.yaml`(197B)、`.gitignore`(17B)、
`kitew`(3279B)、`kitew.ps1`(6074B)、`.github/workflows/deploy.yml`(2932B)、
`…/scheduled.yml`(1575B)。前两个是根据答案拼的,后四个是**嵌入的固定文件**——
它们属于项目、属于作者,一个字节都不应该因实现语言而变。

所以后四个直接从 Go 的 `internal/kitew/` 拷进 `rust/crates/kite-cli/src/starter/`,
用 `include_str!` 带进二进制。实测两边产出**六个文件 SHA256 全同**。

`deploy.yml` 里的分支名要从 `@@BRANCH@@` 填成 `main`——而 Go 产出的文件里占位符
已经被替掉了,所以拷完要把 `branches: [main]` 改回 `branches: [@@BRANCH@@]`
才是模板本身。**拷的是成品,用的却是模板,这两个很容易搞反。**

**两个只有对拍才会暴露的细节**:

1. **路径分隔符**。报告里说 `.github/workflows/deploy.yml` 还是
   `.github\workflows\deploy.yml`?Go 用 `filepath.Join`,在这台机器上答案是后者。
   文件本身用 `/` 是对的(那是 YAML 里的路径),**只有报告里的那两行跟着机器走**。
   五组参数对拍第一轮就是栽在这 4 个反斜杠上。
2. **`kite.yaml` 只写被问到的键**。没有 `author` 就不写空行,没有 workflow 就不写
   `publish:` 段。写全默认值是错的:那会把今天的默认冻结进今天建的每一个项目。

**验证**:`kite-cli --bins` **255 passed**(+9:模板字节数、`@@BRANCH@@` 替换、
五条 YAML 引号规则、相对路径、配置只写被问到的键);五组参数
(`--yes` / `--workflow=false` / `--ping=false` / 带标题与作者 / 带语言与地址)
的 `kite.yaml` 与**输出文本全部逐字节相同**;建站 → `new post` → `doctor` →
`build` → `serve` 整条走通(`7 target(s)` 两边同、serve 首页两边 200);
build 产物行尾归一后 **1 个文件不同**且那个文件里只有 ULID 一行(随时刻变)。

---

## 5.41 S50：索引器 —— “CMS 的地基是那个缓存，不是那个界面”

### 起因：后台是空的

用户说要一个能替代 Halo 的 CMS。`web/` 里该有的屏幕全在——仪表盘、内容列表、
编辑器、分类法、媒体、发布、插件、主题、菜单、账号——但把 Rust 的 `kite serve`
挂上去,`/api/v1/contents` 回的是 `{"items":[],...}` 30 字节。同一个站、同一批文件,
Go 那边回 449 字节、里面有一条。

原因不是查询写错了,是**.kite/cache/index.db 不存在**。Rust 侧跑到今天为止只*读*
这个库:`kite-index` 的 302 行里全是 `canonical` / `order_by` / `open` / `tables` /
`count`,外加一个 `dump` 子命令。库没人写,`ReadModel` 就查一张空表。

`site.rs:51` 那句注释原本写着 “This server does not run the reconcile” 
`wire.rs:525` 写着 “There is no indexer here”。两句都是真话,合起来就是一个不
能用的后台。

### 为什么是“缓存”这个身位决定了怎么写

Go 的 `internal/index/index.go` 开头就写死了这个身位:文件是唯一真源,库是缓存,
"deleting it and reindexing must reproduce it exactly"。这一句同时解释了四件事:

1. **可以随便丢**。`SchemaVersion` 不匹配时 Go 是 `reset`——删库重建,不迁移。
   能这么做,正是因为库里没有一个字节是不可推导的。
2. **不需要事务边界**。一次失败的索引不需要回滚,下一次跑就是全量重建。
   这条让 Turso 那条“单写入者”的限制变成不成问题。
3. **增量只能是优化的,不能是正确性的前提**。跳过文件的判据(sizemitme)错了,
   最坏结果是多读一个文件,不是答错。
4. **两个实现可以同写**。谁先跑都行,后跑的那个只会发现“都跳过”。

### 逐字节是门槛,不是目标

新写的 `metajson`(183 行)是这一轮最重要的一块。`meta_json` 是一列,两边都往里
写,一个读法错了就是读到另一个值。它要处理两件 JSON 表达不了的事:

* **一个日期**。YAML 里 `2026-11-24T11:25:26Z` 在 Go 那边读出来已经是 `time.Time`,
  写成裸字符串,拿它格式化的模板就拿到一个不能格式化的东西。格式是
  `{"$time":"..."}`。
* **一个没有小数位的浮点**。`8.0` 必须留着那个 `.0`,否则读回来和 `8` 分不开,
  而模板里 `count == 8` 就开始意外命中。

键按名字排序,因为值是一个 mapping,不排序的话每次 reconcile 都给同一个条目写
不同的字符串。

**实测抓到的第一个差异是时区**。我第一版拿 `kite_site::time::text_nanos` 把瞬间
重算成 RFC 3339,于是 `2026-12-01T08:00:00+08:00` 变成了
`2026-12-01T00:00:00Z`——同一个瞬间,不同的字符串。Go 的 `time.Time` 记得自己被
解析时在哪个时区,`Format(RFC3339Nano)` 原样写回去,而模板打的是作者写下的那个
墙上时间。修法是:**判断是不是时间交给 `time::parse`,一旦是就原样抄过去**,
只有裸日期(`2026-11-24`,本身不是 RFC 3339)补成 `T00:00:00Z`。

**第二个差异是 term 的 slug**。我一开始用了 `paths::slugify`(为一个 URL 段设计
的,会把 `++` 吃掉),于是 `C++` 的 slug 变成 `c`,和 `C` 撞成一个。Go 用的是另一个
函数 `content.TermSlug`:只把字母小写、把 `/` 空格 `\t` 折成 `-`、去掉首尾 `-`,
**其余字符原样留着**——因为 term 是读者写的标签(`C++`、`.NET`、`C#`),而分类页
的 URL 得能说出它叫什么。两套规则,两个函数。

### 改名和复制只差一次 stat

一个 id 已经在另一个路径上了,可能是两件事,而它们必须分开:

* **改名**。旧路径已经没了。这时该让旧行跟着走,新路径接管那个 id。
* **复制**。旧路径还在。这时索引新文件会让原来那条**消失**——复制一个 bundle
  目录(内容是 `posts/x/index.md` 的形态)是作者很自然会做的事,而副本连 id 一起
  复制走了。

分开它们的只有一次 `exists()`。Go 的措辞是
`duplicate id: also claimed by <path>; give one of them a new id`,Rust 逐字沿用。

**一处有意的偏离**:Go 遇到这个问题直接中止整个 `kite index`;Rust 记一条 problem
然后接着索引下一个文件。运维上,一个坏文件不该让其余所有文章都从后台消失——
而"缓存"这个身位正好允许这么做。`Stats.problems` 因此不只是计数。

### 然后 `/admin/` 就有数据了

接进 `serve` 的位置是 `State::open` 之后、`listener` 响应第一个请求之前。这不是
讲究:后台的第一屏就是列表,列表第一屏空、第二屏满,是在对项目撒谎。而索引已经
是最新时这一趟很便宜——它只 stat 文件,只重读变了的那几个。

失败不致命。索引是缓存,front matter 有问题的项目照样要能把页面发出去,后台要
能说出哪里不对;在这里 `bail` 会把“一个坏文件”变成“服务器起不来”。

### 验证

* `kite-index` **28 passed**(+8:`metajson` 六条 + `term_slug` 四条 + schema 切分)
* `kite-cli --bins` **255 passed**、`kite-site` **144 passed**
* 刁钻夹具(`D:\aaa\tmp\idxsync`:日期/带时区的日期/裸日期/浮点 `.0`/嵌套 mapping/
  列表/null/别名/`C++`/草稿/无 id)上,**contents 全 21 列 + terms 逐字节一致**
* 四张表全量 dump:去掉 `indexed_at_ns`(写入时刻,本来就该不同)后**逐字节一致**
* 增量:第二次跑两边都是 `scanned 2, indexed 0, skipped 2`
* 改名:两边同样 `1 改 1 删`,contents 表逐字节一致
* 复制:两边同样报 `duplicate id: also claimed by ...`
* **serve 端到端**:`/api/v1/site`、`/contents`、`/contents?kind=post`、`/taxonomies`、
  `/terms?taxonomy=tags`、`/settings`、`/account`、`/content-types` **8/8 逐字节相同**
* e2e **18/18**(比上一轮的 17/1 更好)

### 顺手抓到一个只在别人机器上出现的 bug

`cargo test` 报两个 init 模板测试失败:**`kitew` 是 3377 字节,不是 3279**。

根因不在这一轮的代码里。`git cat-file -s` 显示仓库里的 blob 是**正确的** 3279;
`core.autocrlf=true` 在检出时把它变成了 CRLF。`.gitattributes` 早就为
`internal/kitew/` 写了两行 `eol=lf`,但 `rust/crates/kite-cli/src/starter/` 下那四个
拷贝没写。

后果不是测试红了这么简单:**`kite init` 在这台机器上写出去的是带 CRLF 的 shell
脚本,在别人机器上是 LF**——同一份源码,两个字节不同的站点。而 shell 脚本带 CRLF
不跑。

修法是给四个文件加同样的四行。

---

### 5.45 S50：把数据库层整个换成 Turso，索引器自己写一遍

（S50 详录见 git `e605f1d` 与会话记录；此处只记结论。）

Turso（Rust 版 SQLite）替掉了原来的只读 rusqlite。索引器写在 `kite-index` 的
`write` 模块，schema 直接 `include_str!` Go 的 `schema.sql`——一个列在任一边变了
就是编译失败或 dump 差异，而不是默默漂移。四张表全量 dump 对拍（去掉
`indexed_at_ns`）逐字节一致，8 个端点逐字节相同。

### 5.46 S51：谁来写这个库 —— 一个单一写入者，与一次被误解的 e2e

这一轮要做的是一件很窄的事：把 `reindex` 接进 `serve` 的保存与监听路径，让
**写盘之后索引跟着变**。做到最后它变成了一次关于**谁拥有一个 SQLite 文件**的
调查，而调查本身的产物比最初的目标有用。

#### 第一步：能看见，但看不见得够快

接法是直觉的：`published::rebuild()` 在构建站点之前先 reconcile。手动验证一遍
——独立 `kite serve`，写 4 个文件，列表 2→6，编辑/删除同步。没问题。

然后写了 `web/e2e/watching.spec.ts` 三条：写盘出现 / 编辑改名 / 删除消失。三条
全红，而失败的形状很怪：页面停在 `32 items`，可服务器日志里明明有
`rebuilt 46 file(s) in 71.3ms from=rust`。

插桩查下去，第一个发现是**我的前提错了**：`DISK 32 / API 32 / MISSING`（空）——
磁盘上的目录数、索引里的条数、一条不缺。没有 “启动时丢了一条”。

第二个发现是**功能是好的**：把等待换成轮询，`POLL 0` 就已经 33 条且含新文章。
所以问题不在索引，在**测试假设了页面会自己变**。后台列表页不轮询，它是一次
绘制的一个答案。

第三个发现是：**去抖 250ms 比 Go 的 120ms 长**。`site.textOf(id)` 是写完立刻
`GET /contents/{id}`，在 Go 下网络往返刚好超过 120ms 所以过得去，在 Rust 下
250ms 窗口里读到旧索引——e2e 报 `GET /contents/...: 404`。这不是性能取舍，是
同一个客户端问两台服务器该得到同一个答案（D276）。

#### 第二步：把去抖改对齐，回归反而变多

改成 120ms，editor 的 9 个用例里仍有 2 个 404。因为 Rust 的 reindex 比 Go
慢一点，120ms 之后还有一段构建时间。

**当时我以为是写路径没搬**：我看到 `POST /contents` 在 Rust 的路由表里，但
grep 写 handler 时只找了 `pub async fn create`/`update`，没找到——于是断定“handler
未实现，写仍在 Go”，并据此把 Go 的 `reconcile` 关掉。

**这个判断是错的**（S52 才发现）。写路径早在 S31–S35 就搬完了，目录叫
`crate::create::post` / `crate::update::put` / `crate::trash::delete`——名字不是
`create`/`update`，我 grep 的是错的关键词。实测：`--impl=rust` 下 `POST /contents`
返 201、`GET /contents/{id}` 立即 200——**根本没有 404**（把去抖改回 120ms 之后）。

而我把 Go 的 `reconcile` 关掉仍然是对的方向：`--impl=rust` 时写和读都在 Rust，
如果 Go 也在写同一个库，就是你一个人吃饭而别人在收拾盘子。只是理由变了：
不是“写在 Go”，而是“**应答者拥有它应答的那个东西**”。

**真正的差别在这里：写和读都在 Rust，索引就得归 Rust。** 而 `--exit-with-stdin`
是个很坏的判据——它指向的是“我是不是子进程”，不是“我是不是应答者”。
S52 把它换成 `--impl` 本身（见 §5.47），因为那才是真的在说的话。

#### 第三步：双写是真的会弄坏库

第一次的修法相反：让 Rust 无条件独占索引。结果：

```
kite: build: load content: reader: load terms: database disk image is malformed (11)
```

Go 的 `reconcile` 和 Rust 的 `reindex` 同时打开 `.kite/cache/index.db`。Turso 没有
`busy_timeout`，两边都不会退让，写坏的是一页。

接着发现更细的一层：**`index.db` 恒为 4096 字节、mtime 数小时不动，而
`index.db-wal` 长到 733KB**。真相全在边车文件里。Turso 可写打开报
`permission denied`——`-shm` 被 Go 占着；只读 `read_only(true)` 映射 WAL 能读到
最新数据（实测 Go 写→Rust API 实时可见 3→4 条）。

再往下是第三个 bug：**只读句柄活过它那一次查询就挡写**。`Database` 被缓存在
`ReadModel` 里，Go 下一次 reconcile 就报 `database is locked (5) (SQLITE_BUSY)`。
`experimental_multiprocess_wal(true)` 试过，更糟（500 错误 + 更多 BUSY），回滚。

#### 第四步：定案

三件事同时成立，答案就唯一了：

1. 写 API 还在 Go（`POST/PUT /contents` 未搬）
2. 索引是 API 的读模型，索引落后 = 后台在撒谎
3. 一个 SQLite 文件只有一个写入者

于是 **索引归应答 API 的那一侧**。`--impl=rust` 时 API 虽是 Rust 应答，**写**
却是 Go 做的，所以 Go 拥有索引、Rust 只读。判据不是标志位的语义，而是这个
进程是怎么起来的：**Go 起子进程时带 `--exit-with-stdin`，独立 `kite serve` 不
带**。

```rust
fn owns_the_index(&self) -> bool {
    !self.exit_with_stdin
}
```

`internal/serve/server.go` 的 `reload()` 回到原样（**Go 侧零改动**，之前那处
`APIUpstream == nil` 的判断是我走错路的痕迹，已删）。

`db.rs` 变成只存路径：

```rust
pub struct ReadModel { path: PathBuf }

async fn reader(&self) -> Result<Option<Reader>> {
    if !self.path.is_file() { return Ok(None); }
    let db = Builder::new_local(path).read_only(true).build()?;
    Ok(Some(Reader { _db: db, conn }))
}
```

`Reader` 随查询 drop。`Stamp`/`stamp_of`/`with_suffix`/缓存的 `Mutex` 全删了——
它们本来的职责是“检测文件变了就重开”，而“每次读都重开”让这个职责根本不需要
存在。

#### 第五步：验证

* 两种模式手动复现：独立 Rust serve 3→4；Go+`--impl=rust` 4→5；**无 BUSY、
  无 malformed**；日志有 `rebuilt 14 file(s) ... from=rust`
* `kite-index` **28**、`kite-cli --bins` **255**、`kite-site` **144** 全绿
* clippy `-D warnings` 干净、fmt 干净
* **e2e 20/21**（唯一红的是 `github.spec.ts` 的 OAuth 链接，即 §7-119 的既有
  未搬端点，与本轮无关）

#### 为什么 e2e 本身是一条值得留下的测试

这个目录里其他所有用例都**通过 API 写**，于是文件和索引一起动——一个从不
重建索引的服务器也能全过，它只是把启动时那份列表一直发下去。

在 API 之外写盘才是作者真实会做的事（编辑器、`git pull`、另一台机器），也是
唯一会走到 watcher 后面那次 reconcile 的路径。所以这三条测试留下来，并且
**不加去抖特判**：页面重新加载就是用户“再看一眼”的动作，而服务器是同一个
进程，没有重启、没有清缓存——这才是这一轮要证的东西。

---

### 5.47 S52：把上一轮的两个误判改正，并把判据从推断变成声明

上一轮（S51）的代码是对的，但它写下的两句解释是错的，而且是我自己编的：
一句在 HANDOFF §5.46，一句在 D273。这一轮先把它们改对，再把那个
“最干净的下一件事”（§7-125：搬写路径）逐个推翻——因为它已经搬完了。

#### 第一步：“写还在 Go”是怎么编出来的

S51 里我看 `api.rs` 的 `ROUTES` 表，看到 `POST /contents` 在里面，然后 grep
`pub async fn create`，没找到，于是断定 handler 未实现。事实是：

```
crate::create::post(state, headers, body)
crate::update::put(state, headers, id, body)
crate::trash::delete / restore
crate::media::upload / upload_site
```

名字是 `post`/`put`，不是 `create`/`update`。**grep 一个猜的名字，得到一个
不存在的结论，然后拿这个结论去改架构。** 实测：`--impl=rust` 下 POST 返 201，
`GET /contents/{id}` 立即 200。

真正让 e2e 的 404 出现的，是**写 handler 不 reconcile**：Go 的 `apply()` 里有
`view.Refresh()`（`internal/api/write.go:171`），写完立刻 `Reload`；Rust 的三个
写 handler 都没有这一步。而 S51 的 120ms 去抖让这个缺口恰好落在 e2e 的重试
窗口里。

#### 第二步：补 refresh，e2e 从 2 红变 5 红

给 `create`/`update`/`trash` 各加一行 `state.refresh().await`（内部是
`published::rebuild`：reindex + build），再给 reindex 和 watcher 各加一把锁。
结果：`watching.spec.ts` 从 **3/3** 变 **1/3**，全套从 **2 红** 变 **5 红**。

同一份改动重跑两次，红的是**不同的**用例（先是三条全红，再是两条，再是一条）
——这不是“某个断言语义不对”，是一个真的竞态。写路径里的 build 与 watcher
的 120ms 去抖撞在同一个 `public/` 上：两边都在往里写页面。

**所以这一行不能这么加。** 但也不能因为“加了会更糟”就把它当成假问题：
Go 有这一步，Rust 没有，那 `POST` 后立即 `GET` 在 Rust 上就是 404，
在 Go 上是 200——两个实现对同一个客户端给了两个答案。这是真缺口，
只是补法不对。§7-127 记下了这个悬而未决的地方。

#### 第三步：把判据从推断变成声明

`owns_the_index()` 原来是 `!exit_with_stdin`：用自己的启动方式回答“我是应答者吗”。
两者在 e2e 里恰好一致，但都是间接的。改成显式 flag：

```
// rust/crates/kite-cli/src/serve.rs
#[arg(long, hide = true)]
omit_index: bool,

fn owns_the_index(&self) -> bool { !self.omit_index }

// internal/serve/impl.go
cmd := exec.CommandContext(ctx, bin, "serve", "--addr", addr, "--port", "0",
	"--exit-with-stdin", "--omit-index")
```

**行为零变动**（Go 仍 reconcile，Rust 仍只读，`watching` 3/3），变的是这句话
从“猜”变成“说”。`--exit-with-stdin` 退回它本来的职责：父进程没了就退出。

注意这一轮**没有**把 `owns_the_index` 翻成 Rust 侧拥有：S52 试过同时改
`server.go`（`APIUpstream == nil` 守卫）+ Rust 拥有索引，结果 `watching` 不稳定
（1–2 红）。**一个改动里只动一个变量**（铁律 #192）。

#### 第四步：验证

- `kite-cli --bins` **255**、`kite-index` **28**、`kite-site` **144** 全过
- clippy `-D warnings` 干净，`cargo fmt --all --check` 干净
- e2e **20/21**（唯一红 = `github.spec.ts` 的 OAuth 链接，§7-119 既有）
- `go test ./internal/serve/ ./internal/cli/` 全过
- `watching.spec.ts` 单独跑反复 **3/3**

---

### 5.48 S53：空目录建站——“删掉 Go 的地基”

前面五十二轮搬的都是“已经有了一个站”之后的事。这一轮搬的是那之前：
**一个空文件夹、一个人、一个浏览器，怎么变成一个项目**。这是最后一块
“没有 Go 就没人能开始”的地基（§7-81）。

#### 第一步：先拆清楚它是几件事

Go 那份写在一个地方，但它其实由四层叠起来：

| 层 | 位置 | 做什么 |
|---|---|---|
| 那台临时服务器 | `internal/cli/first_run.go` | 只开三条路由，其余一律 503 |
| 流程状态 | `internal/setup/setup.go` | 建站一次、只一次，两个表单不互相覆盖 |
| 那两个端点 | `internal/api/setup.go` 的 `NewSite` 分支 | 读表单 / 写项目 |
| 写项目本身 | `internal/cli/init_cmd.go` 的 `plan`+`create` | 与 `kite init` **同一份** |

最后一行是整件事的关键：**浏览器建站和终端建站造出来的是同一个项目**。
Go 是这样（`firstRun` 调 `init` 的那两个函数），所以 Rust 侧也让
`first_site` 走 `init::scaffold`，`Plan` 只多两个字段（`description`、`timezone`）。

#### 第二步：谁该建站——一个只出现在构造点上的区别

`kite run` 会建站，`kite serve` 不会。这不是两条代码路径，是 Go 里一个布尔值：
`commandShape.create` 只在 `newRunCmd` 里为 true。理由是：
**一个“看站”的命令不该在作者没要求的地方造一个站。**

Rust 照同一个理由，但不用第二个子命令，也不用第二个 flag：

```rust
// rust/crates/kite-cli/src/serve.rs
#[arg(skip)]
create: bool,

// 只有一个地方置 true
fn into_serve(self) -> Serve { Serve { create: true, .. } }
```

`#[arg(skip)]` 是“它是字段，不是参数”。三条拒答（目录非空 / 没 `--write` /
监听的不是本机）就按这个顺序，**文案与 Go 逐字相同**——那是作者唯一能得到的解释。

#### 第三步：那台临时服务器不属于真服务器

最容易走错的写法是给 `serve` 加一个“空目录模式”。Rust 的做法是另写一个
`first_site.rs`，理由写在文件头上：**真服务器是从一个项目里打开的，而这一台的意义
恰好在于还没有项目**。所以它不需要页面层、不需要主题、不需要预热、不需要
watcher；它需要的是：

* `/api/v1/setup` GET+POST、`/api/v1/auth/session`、`/api/v1/openapi.json`
* `/admin/` 与它的静态文件（`web::router` 原样挂上）
* 别的 API 一律 **503 `setup_required`**，说“这个文件夹里还没有站，先建一个”
* 别的路径 302 到 `/admin/`

**503 而不是 501**：501 是“这个实现的这个路由还没搬”，503 是“这个服务器现在
做不了这件事”。两句话对作者的意义完全不同。

#### 第四步：什么时候退出

Go 在建站后 5 秒 `Shutdown`，然后同进程转去服务真站。Rust 用
`with_graceful_shutdown(created.answered())`：**只在项目真的写下去之后**才关 listener，
而且 graceful——那保证了写表单的那个请求先拿到应答，浏览器不会在一个刚被拆掉的
地址上等。

**ctrl-c 不是第二条出路。** 它是“退出进程”，不是“结束这个流程”：什么都没写，
也就没有什么要清。这一条让 `first_site` 不必依赖 tokio 的 `signal` feature
（工作区里没有开），也省了一次 `select!` 竞争。

#### 第五步：验证（四组）

| 对拍 | 端口 | 结果 |
|---|---|---|
| 端面（`/setup`、`/auth/session`、`/contents`、`/site`、乱路径、POST contents、`/` 跟随后） | 1941/1942 | 全 same，**唯一 DIFF = `/api/v1/openapi.json`**（§7-82） |
| 写表单（坏 title / 坏 baseURL / 坏 language / 未知字段 / 好表单） | 1951/1952 | 5 例 code+body 全 same，好表单 200 |
| 建出的项目（字节） | — | `kite.yaml` 252B、`kitew` 3279B、`kitew.ps1` 6074B、两个 workflow、`.gitignore` **全 same** |
| 错误体（curl 字节级） | 1961/1962 | 6 例全 same，含“双坏字段时 baseURL 先报” |
| 建完之后（同进程继续服务） | 1971 | `/` 200 18319B、`/posts/` 200 18428B、`/rss.xml` 200 416B、`/api/v1/site` 200 282B、`/admin/` 200 |
| 三条拒答（serve 空目录 / run 非空目录 / run 监听 0.0.0.0） | 1981-1986 | 3/3 same |

**Go 多 `index.db-shm`，Rust 多 `.kite/outputs` + `public/`**：后者是因为 Rust
建完站继续跑，顺手把站预渲染了（S49）。不是建站差异。

#### 这一轮踩到的两个坑

1. **`#[arg(skip)]`**：漏了它，clap 在 debug 构建里 panic（`Argument 'create' is
   positional`），而 release 下**不响**——它会安静地把第一个位置参数吃掉。
   命令行面先用 debug 二进制验一遍（铁律 #196）。
2. **`--addr` 的两种写法**：Go 是 `host:port`，Rust 是 `host` + `--port`。
   对拍脚本里同一个变量不能两边通用，否则会去查一个不存在的解析错误（铁律 #197）。

#### 验证

* `kite-cli --bins` **261**（+6：`first_site` 3 条 + `init` 3 条，含一条**过真 socket**的
  全流程：读表单 → 坏表单被拒且不写盘 → 好表单 → 服务自己停 → `config::load` 认）
* `kite-index` 28、`kite-site` 144 全过
* clippy `-D warnings` 干净、fmt 干净
* `kite init` 产物与 Go **逐字节相同**（`kite.yaml` + 文件清单）
* e2e **20/21**（唯一红 = `github.spec.ts` 的 OAuth 链接，§7-119 既有）

---

### 5.49 S54：`serve` 的 flag 面 —— 把“迁移专用外壳”走进历史

前五十三轮之后，`kite serve` 是唯一还必须有 Go 的地方，而它缺的**不是功能，是**
**那 6 个 flag**。e2e 起服务器的命令行是固定的（`web/e2e/site.ts` L205-218）：

```
kite serve --admin --write --drafts --port 0 --live-reload=false --watch=true
```

这 6 条里 4 条是“是/否”、一条是端口、一条是开关；Rust 侧只有一台“能画页面”的
服务器，没有它们。所以这一轮不是搬一个新功能，是**把外壳里那些开关真的实现**：
有了它们，`KITE_BIN` 直接指向 Rust 二进制就能跑 e2e，`--impl=rust` 这个中介就
可以删了。

#### 第一步：live reload 是一件事，不是一个框架的插件

Go 侧在 `internal/serve/reload.go`，一面是自己的 hub（`map[chan struct{}]` + 一代
计数），一面是注入。Rust 侧新写 `reload.rs`，平面对面：

| 面 | 内容 |
|---|---|
| 路径 | `/_kite/reload` |
| 帧 | `event: hello\ndata: {gen}\n\n`、`event: reload\ndata: {gen}\n\n` |
| 心跳 | 空闲 25s 一句 `: ping\n\n` |
| 注入位 | `</body>` 之前，`</BODY>` 也认；都没有就追加 |

`Events` 是一个手写的 `futures_core::Stream`（D280）：**为一条流不引入
`tokio-stream`/`async-stream`**。它自己持 `Receiver<()>` 和 `Instant`，空闲时
spawn 一个 sleep 把自己叫醒，醒来发一句 ping。依赖只加 `futures-core` 一个。

#### 第二步：注入在哪一层——三处页面，一个位置

页面在 Rust 里有三个来源：build 写盘的、请求时现画的、404。三处都是**浏览器在读**。
所以在 `Pages::injected()`（框架层）注入，不在 renderer（D279）：

```rust
if !content_type.starts_with("text/html") { return response; }
let body = axum::body::to_bytes(body, LIMIT).await?;
let page = crate::reload::inject(body.into(), &[]);
// 重算 Content-Length，删掉 Content-Encoding/Transfer-Encoding
```

只对 `text/html` 做，因为 `rss.xml`/`sitemap.xml`/静态文件里一段 `<script>` 不是
脚本，是内容。

#### 第三步：写完立刻读——一个回执，而不是一个内联 build

S52 已经试过“写 handler 里直接 `published::rebuild`”，结果是 `watching.spec.ts`
从 3/3 变 1/3，而且**每次红的不一样**：两个 builder 在同一个 `public/` 上交错写。
S54 的第一版只 `try_send` 到 watcher 的同一条 channel——方向对了，但**不等**，
于是 `editor.spec.ts` 红了：

```
Error: GET /contents/01M8CFMGHJDCN9WZ7VPXV9MYEW: 404
```

保存的响应回来了，索引还没到。Go 的 `refresh()` 是**同步**的（`s.Reload` + 互斥锁），
所以同一个客户端问同一个服务器两个实现得到两个答案——铁律 #188 禁止。

修法不是“再内联一次”，而是给那条 channel 的每个消息带一个回执地址（D281）：

```rust
pub struct Changed {
    pub done: Option<tokio::sync::oneshot::Sender<()>>,
}
```

* 文件系统来的：`done: None`，没人等
* 写 handler 来的：`done: Some(tx)`，handler `await` 直到这一轮 build 完

`keep()` 在去抖窗口里把**所有**等者的回执收进一个 `Vec`，**一次** build 后统回。
这保住了 S54-2 那一条：一个 builder、一个 schedule。同时补上了那一句契约：
**一个保存被回答时，磁盘已经进了站**。

#### 第四步：三个默认值，两种拼法

Go 的 `--watch` / `--live-reload` **默认 true**（`serveCommand` 的
`defaultWatch`/`defaultReload`）。Rust 的 clap bool 默认 false，所以对拍第一份结果是
`/` go 59745B vs rs 56817B——差的 2928B 就是那段注入脚本。

改成 `default_value_t = true` 之后**又碰一个坑**：clap 的 `ArgAction::Set` 要求
**必须给值**，于是 `--watch` 单独出现就报错，而 Go 把它读成 `--watch=true`。

```rust
#[arg(long, default_value_t = true,
      num_args = 0..=1, default_missing_value = "true",
      action = clap::ArgAction::Set)]
watch: bool,
```

`num_args(0..=1)` + `default_missing_value` 才是同一个 flag 的同一种拼法。
**这是铁律 #196 的变体**：上次漏 `#[arg(skip)]` 让 bool 变位置参数，这次是
默认值让 bool 变必带值。bool flag 在 clap 里始终有三件事要同时说对。

#### 第五步：`--admin=false` 不是“隐藏界面”，是“不挂载”

对拍里唯一剩下的差：`--admin=false` 时 `/admin/` Go 回 **404**，Rust 还画了站点的
404 页。原因在 `Handler()`：Go 只在 `Admin` 为真时 `mux.Handle(web.Path+"/", ...)`，
而不是在 handler 里判断。Rust 侧 `crate::web::router()` 是无条件挂的，所以得在
装配处决定：

```rust
let router = match self.admin {
    true  => crate::web::router().fallback(api),
    false => axum::Router::new().fallback(api),
};
```

一个没挂载的路径会落到站点，站点没有那页，于是答自己的 404——这正是静态主机的行为，
也正是 Go 的行为。

#### 验证：6 个 flag 组合 × 8 条路径

脚本 `D:\aaa\tmp\serve-flags.ps1`（端口 2911/2912，站点从 `site1` 拷贝并清
`public`/`.kite`）：

| 用例 | Go flag | Rust flag |
|---|---|---|
| watch-off | `--watch=false` | 同 |
| watch-on | `--watch=true` | 同 |
| reload-on | 默认（true） | 同 |
| reload-off | `--live-reload=false` | 同 |
| no-admin | `--admin=false` | 同 |
| quiet | `-q` | `--quiet` |

八条路径 `/`、`/posts/`、`/rss.xml`、`/sitemap.xml`、`/admin/`、`/api/v1/site`、
`/api/v1/contents`、`/no-such-page`——**48/48 全 same**，含带注入脚本的 HTML
逐字节相同。

写后读（`serve-writeread.ps1`）：两侧 `POST /api/v1/contents` → 201，紧接
`GET /posts/written-then-read/` → **第一次就 200**，`GET /api/v1/contents?kind=post`
`has-new=True`。§7-127 关闭。

#### 纯血验收：e2e 直接跑 Rust 二进制

```
KITE_BIN=<rust release>/kite.exe   # 不经 --impl，没有 Go 外壳
```

**18/21**。红的三条：

| 测试 | 原因 | 归属 |
|---|---|---|
| `github.spec.ts` OAuth 链接 | 既有（§7-119） | 非本轮 |
| `apps.spec.ts` ×2 | `theme new` / `plugin ...` 子命令未搬 | **下一步** |

`apps` 两条在 Go 下 2/2 绿——所以它们是真的“Rust 还缺命令”，不是环境问题。

* `kite-cli --bins` **267**（+6 reload 单测）
* clippy `-D warnings` 干净、fmt 干净

---

### 5.50 S55：`theme`/`plugin` —— “包”是一个约定，压缩字节不是

S54 结束时纯血 e2e 18/21，红的两条是 `apps.spec.ts`。它们在 Go 下 2/2 绿，用的
只有四条命令：

```
kite theme  new <name>        kite theme  pack <dir> --output <zip>
kite plugin new <id>          kite plugin pack <dir> --output <zip>
```

所以这一轮的目标不是“把 theme 命令搬全”，而是**把包这个约定钉住**：一个作者
在两边敲同一条命令，得到的目录一样；两边打出的包，另一边装得上。

#### 第一步：pack 是写一个 zip，而不是引一个库

Rust 侧读 zip 是手写的（`archive.rs` 的 `unpack`：找中央目录、走它、用 `flate2`
解压，刻意不信任任何声明）。写也照这个做法写：

* 局部头 → 体 → **data descriptor**（flags 位 3），因为流式打包在吐出字节之前
  不知道大小和 CRC；
* 每条带一个 `0x5455` 扩展时间戳（Unix 秒），因为 zip 自己的 16 位日期到 2107
  年就溢出，而且不带时区；
* 中央目录逐条重复同样的字段，偏移量从本地头起算。

**为什么手写而不是引 `zip` crate**：读的是自己写的，写的也是自己写的，一个
“互相同意”的对比，比两个 crate “彼此同意”更强——后者只证明了两个 crate 一致，
而这里要证明的是**和 Go 的包能互换**。

#### 第二步：一个不确定的打包不是打包

Go 的 `archive.pack.go` 里有一句注释：`packedAt` 是**每一个条目**都带的同一个
时刻，`2000-01-01T00:00:00Z`，“so that the same files always pack to the same
bytes and a checksum names a version”。

这句话是约定的一半：**索引按 sha256 认一个版本**（`apps.spec.ts` 自己算
`sha256(data)` 塞进假索引）。一个把时钟写进包里的打包器，每次打出来的 sha256 都
不一样，索引就对不上。

所以 Rust 侧也写死 `PACKED_AT`，并且**不依赖任何顺序**：

| 面 | 做法 |
|---|---|
| 条目顺序 | 文件先按名字排序（`BTreeMap` 天生如此，`package_files` 再显式 `sort`） |
| 目录递归 | `walk` 把每个目录的子项 `sort` 之后再进 |
| 时间 | 常量，不是一个读时钟的调用 |
| 压缩 | 同一个文件 → 同一个 deflate（`flate2` 的同一个级别） |

一条单测钉住这件事（`the_same_files_always_pack_to_the_same_bytes`）：同一个
`BTreeMap` 打两次字节相同，**倒序插进去的同一个 map 也相同**。

#### 第三步：压缩字节不是约定——这条要写下来

第一次对拍，两边打同一个目录：

```
rs=3343 bytes   go=3696 bytes   same=False
sha256 rs=7c1e0e95…   go=8e901a4d…
```

第一处差异在**第 57 字节**，也就是第一个条目的体：头部 56 字节逐字节相同，包括
我不确定的那几个（`0x0008` flags、`0x5455` 扩展、mode 位），但从 deflate 输出
开始就分叉了。

原因是 Go 的 `compress/flate` 和 zlib（`flate2` 背后是 miniz_oxide）**是两个
不同的压缩器**：同一个输入、同一个级别，输出流不同而解压结果相同。这不是 bug，
是格式允许的：zip 规定了字节怎么解，没规定字节怎么产生。

于是这条要写成铁律：**约定是“解开之后拿到什么”，不是“压缩后的字节”**。
验证方式也随之改变——不是比 zip 的 sha256，而是**两边互相解对方的包**：

```
Rust 打的 → Go 的 archive.Unpack  → 8 个文件，字节数逐个相同  ✓
Go 打的   → Rust 的 unpack        → 同样 8 个文件           ✓
```

要做到这一步，Rust 的打包必须**真的合法**，不是“自己能读回来”：`Expand-Archive`
（Windows 的析出）也要能解开它。它解开了，8 个文件全在。

#### 第四步：`theme new` 的模板是文案，也是约定

Go 的 starter 有 8 个文件（`theme.yaml` + 5 个 layout + `i18n/en.yaml` +
`static/style.css`）。我按 Go 的原文抄了 5 个，**自己改了第 6 个的名字**：
`base.html` 而不是 `baseof.html`。

对拍立刻抓到（文件清单少一个多一个）。`baseof.html` 是 Hugo 的名字，也是 Go 侧
的渲染器实际去找的名字——**文件名的约定比文件内容的约定更硬**，因为渲染器是按
名字找的。改回来之后 8 个文件全部逐字节相同（含 `theme.yaml` 的缩进和空行）。

`theme.yaml` 里那一行 `default: "#2f6fdb"` 落进 Rust 的 raw string 时把字符串
提前结束了（`r#"` 遇到 `"#`），编译器报 `expected ';', found '2f6fdb'`。修法是
`r##"…"##`，这也是 rustfmt 不会替你发现的坑。

#### 第五步：文案必须逐字对上

第一个版本里我写了：

```
kite: "Paper Theme" cannot name a theme: use lowercase letters, digits, dots, - and _
                                        ^^^^^^^^^
```

Go 没有 `lowercase` 这个词。对拍抓到了（`23/23` 里红两条）。这里的教训不是
“抄错了”，而是**不要去复用一个名字对、语义不同的校验函数**：
`kind::valid_theme_name` 是给项目配置用的（它确实要求小写），而 `theme new`
接受的目录名不限大小写。铁律 #192 的变体——一次只动一个变量，**一个名字不是
一个语义**。

#### 验证：23 个断言，两条轴

脚本 `D:\aaa\tmp\pack-cmp.ps1`（两侧各自的目录，读同一份输出）：

| 轴 | 断言数 | 内容 |
|---|---|---|
| starter 写的文件 | 10 | `theme new` 8 个 + `plugin new` 2 个，逐字节 |
| 包解开后的文件 | 10 | 两边各自打的包解开，逐字节 |
| 拒绝的文案 | 3 | 无 version / 两个非法名字，stderr 逐字节 |
| **合计** | **23/23 same** | |

单测：`kite-cli --bins` **272**（+5：`what_is_packed_unpacks_to_the_same_files`、
`the_same_files_always_pack_to_the_same_bytes`、starter 两个、license 一个）。
clippy `-D warnings` 干净、fmt 干净。

#### 纯血 e2e：20/21

```
KITE_BIN=<rust release>/kite.exe
```

**20 passed**。`apps.spec.ts` 两条从红转绿（“installs a theme from the index and
updates it”、“asks before a plugin's update loads from another site”）。

剩下的那一条是 `github.spec.ts` 的 OAuth 链接（§7-119），从 S40 就红，与这一轮
无关。**这是第一次纯血二进制跑出与 Go 同分的结果**（Go 21/21 里有这一条绿，因为
Go 那边 `PUT /github` 已搬而 connect 的那一半没搬——§7-80）。

---

### 5.51 S56：一个主题被真的读到了——以及“两个引擎各有各的主题”

这一轮从一条用户指令开始：**“用三方库也没问题”**。三件事，按它们的因果排序：
一次替换、一次发现、一个命令。

#### 第一步：三方库优先，是纪律而不是偏好

`archive.rs` 里手写的 CRC32 表和 `packcmd.rs` 里手写的 SHA-256 十六进制，
都换成了一行调用：`crc32fast::hash`（**依赖树里已经有 1.5.5**）和
`crate::apps::client::sum`（仓库里已经有）。重打 paper 主题 **3615 字节，
与换之前逐字节相同**——因为压缩字节本来就不是约定（D282），而这个事实现在
有了第二个证据。

判断顺序写进了铁律 #207：**依赖树里已有 → 直接用；离线可得 → 加；都没有 →
才自己写**。手写 zip 容器是唯一留在第三种的情况，原因是离线取不到 `zip`
crate（§7-131）。

#### 第二步：`theme.name` 从来没被读过

做 `theme list` 的时候撞上的：`Theme::new(root, language)` 只用编译期
`build.rs` 生成的 `FILES`，**`config.theme.name` 一次都没传进来**。

后果是可测的：`theme.name: bogus` 时 Go 报
`site: theme "bogus" not found in themes/`，而 Rust **静默地用内置主题把站画
完了**。一个说“你写错了”，一个把错的画成对的——后者更糟，因为它把错误
变成了产物。

`Theme::new` 改成 `(root, name, language)`，层叠变成：

```
内置 FILES  ←  themes/<name>  ←  站点 layouts/
```

这与 `static_files.rs::static_roots` 早就有的主题支持是同一个语义：静态文件
从 `themes/<name>/{static,assets}` 取，模板却一直只从内置取。**一个站点的
静态文件可以来自主题，页面却不行**，这个不对称本身就是那个 bug 的形状。

#### 第三步：两个引擎不能共用一个主题目录

`file:line` 这一层之所以是约定边界，是因为它两边都看得见。主题不是：

| | Go | Rust |
|---|---|---|
| 模板在哪 | `themes/<n>/layouts/*.html` | `themes/<n>/*.html` |
| 语法 | `html/template`（`{{ .Site.X }}`、`baseof.html`） | minijinja（`{% %}`、`{{ site.x }}`） |
| manifest | `theme.yaml` | **同一个** `theme.yaml` |

manifest 是共享的（`theme::DEFAULT` 用 `include_str!` 读仓库根那一个），所以
**“这个主题是什么”两边一致，“怎么画”两边不一致**。这不是可以糊过去的分歧：
拿 Go 的模板喂给 minijinja，得到的是解析错误；拿 minijinja 的喂给
`html/template`，得到的是把 `{{ site.x }}` 当字面量印出去。

所以 Rust 侧**按磁盘形状拒绝**，并且给出的是句子而不是解析错误：

```
themes/gomine: this theme is written for Go's templates; this build draws one
with templates at the top of the theme directory
```

判定只看一件事：有没有 `layouts/` 子目录。有 → Go 主题。这比“试着解析、失败了
再说”好，因为失败信息会指向模板里的第几行，而人需要知道的是“这整个主题不是
给这个二进制的”。

#### 第四步：错误的形状是两句话，不是一句

Go 侧 `loadTheme` 有两段：`themeFS` 找不到主题 → 错误原样返回；`theme.Load`
读到了但画不了 → 前面加 `themes/<name>: `。`theme list` 走的是**不加前缀**的
那一段（它已经在表格行里说了是哪个）。

一个 `anyhow::Error` 表达不了这个区别，所以它是一个枚举：

```rust
pub enum Failure {
    Nowhere(anyhow::Error),   // themeFS：这个名字根本没有主题
    Unusable(anyhow::Error),  // theme.Load：有，但画不出来
}
```

build 路径给 `Unusable` 加 origin，`theme list` 一个都不加。**这不是翻译 Go
的控制流，是让类型说出 Go 用两段代码说的事**——加不加前缀不再由调用者记着。

同一步里还有一条容易漏的：`empty` 目录（无 manifest）的文案，Go 是

```
theme: read theme.yaml: open theme.yaml: The system cannot find the file specified.
```

**英文，且在中文 Windows 上也是英文**——`syscall.Errno` 打印的是固定句子，
不跟随 locale。Rust 的 `io::Error` 会跟随系统语言，所以必须映射：

```rust
fn said(err: &std::io::Error) -> &'static str {
    match err.kind() {
        std::io::ErrorKind::NotFound => "The system cannot find the file specified.",
        ...
    }
}
```

消息是约定的一部分时，**“哪个语言说话”也是约定**。

#### 第五步：`theme list` 的 4/5

`D:\aaa\tmp\theme-list-cmp.ps1`，五种站，文本 + JSON 各一遍：

| 站 | 文本 | JSON |
|---|---|---|
| 只有内置 | same | same |
| 非法名字目录 `bad.name!` | same | same |
| 叫 `default` 的目录 | same | same |
| 空目录（无 manifest） | same | same |
| 一个能画的 `good` 主题 | **DIFF** | **DIFF** |

**8/10**。最后两条的差异是**唯一正确的差异**：那个 `good` 主题是 Rust 语法，
Rust 能画（`problem` 空），Go 不能画（
`theme default offers layout "links" to page but has no layouts/page/links.html`）。
两边都在说“相对于我，这个主题是什么”——**这正是它们该说的**。

四个逐字节相同的 case 里，包含：排序、`*` 标记、`builtin` 布尔、
`to_string_pretty` 的两空格缩进、`omitempty` 化的 `title`/`version`/`problem`、
problem 行的五个空格缩进、以及两条错误文案。

#### 一个还没解开的张力

`theme new` 打的是 **Go 语法**的 starter（S55 逐字节对齐的产物），而
`theme list` 说 Go 主题“这个二进制画不了”。

两者都对：`pack` 是**发布工具**（产物要给两边的生态用），`list`/`build` 是
**渲染工具**（画本站）。迁移期它们必然朝着两个方向。纯 Rust 之后 starter
要改成 minijinja 语法，那时这个张力自然消失——**这不是 bug，是过渡态的形状**，
记在这里以免下一轮把它当成 bug 去“修”。

#### 验证

- 单测 `kite-cli --bins` **277 passed**（+5：内置行、active 标记、三条 problem
  文案、Go 主题拒绝、`themes/` 下的散文件不算主题）
- clippy `-D warnings`、fmt 干净
- `theme list` 对拍 **8/10 逐字节相同**，2 条差异已归因
- 自定义主题三情况（缺失/Go 语法/Rust 语法）实测
- site1 逐字节回归 **14/14**（i18n 修复后）
- 纯血 e2e **20 passed / 1 failed**——唯一红是 `github.spec.ts`（§7-119，从 S40
  就红），`watching.spec.ts` 本次绿
- **既有 flake 定量**：`database is readonly` 在 **HEAD（不含本轮改动）** 跑 5 遍
  也 2/15 红（D274/#187 同类）。`D:\aaa\tmp\lockprobe` 证明 turso 同进程读写句柄
  共存不冲突（case 1–4 全部 allowed）——**不当回归追**

---

### 5.52 S57：插件真的把代码放进页面了——“注入”是一件比“配置”深一层的事

上一轮把 `theme list` 搬完，并写下了一句开放的判断（§7-134）：`plugin` 的六条里
`list`/`enable`/`disable` 是“取行、改行”，`add`/`remove`/`verify` 是另一件事。
本轮先做完了第一组，又在做第二组之前发现：**这几条命令都在说一个还不存在的能力**。

`kite plugin enable x` 成功只意味着一行 YAML 里多了 `x`。真正让一个插件有用的动作——
把它的 HTML 放进页面的 `</head>` 或 `</body>`——**在 Rust 里一行都没有**。
Go 有 `internal/plugin/inject.go`（一条可用的管线），Rust 侧的 `plugin.rs` 只有
`Manifest` 和它的校验。

所以本轮的主角不是命令，是那条管线。

#### 第一步：先读尽对面的语义，再写一个字

`inject.go` 全文读完，得到的不是“一份规格”，而是几个**在 Go 里看起来显然、
在 Rust 里必须先做决定**的东西：

| Go 做的事 | Rust 要先决定的事 |
|---|---|
| `html/template` 编译插件片段 | minijinja 不认识 `.Settings.x` 和 `asset "x"`（D293） |
| `PageInfo` 嵌 `content.Item` | `Page` 没有 `title`，`Item` 没有 `params`（#216） |
| `asset` 拼 `plugins/<id>/<name>` | 直觉会写 `plugins/<id>/assets/<name>`（#214） |
| `insert` 找第一 `</head>` / 最后 `</body>` | 要容忍大写、空白、属性（大小写不敏感） |
| 404 也是一个 target | Rust 的 404 有三个出口（D296） |

#### 第二步：`as_jinja` 只桥两处，其余响亮地退

桥就是二十行：`{{ .X }}` 去点，`{{ f "x" }}` 补括号。剩下的 `{{ if }}`/`{{ range }}`/
管道没桥——因为**它们不是同一个东西**：Go 的 `range` 与 minijinja 的 `for` 在上下文、
循环变量、空白控制上全不同，一个“看起来能跑”的 translator 会把一个插件作者的句子
默默改成另一句。模板在 `plugin/{id}/inject/{n}` 名下解析，所以报错带位置：

```
plugin probe: inject 2:1: syntax error: unexpected string, expected end of variable block
```

这正是想要的：**能读值的插件在两个生态里都能用，会写逻辑的插件在自己那一侧就停住**
（铁律 #213）。

#### 第三步：两个引擎都看不到同一份 HTML

写到对拍时撞上一个必须先回答的问题：两个主题语法不同（D287），整页永远不会逐字节同。
那怎么证明注入对？

答：**比注入的那几行**。“有插件”与“没有插件”之间的那部分字节才是本轮要证明的东西
（铁律 #215）。第一次跑出来 `same=0 diff=3` 是预期的；把比较改成“抽出含 `probe-` 的行”
之后，变成 **3/3 逐字节同**（home 3 行、single 4 行、404 2 行）。

这个方法还抓到一个真 bug：404 页一边有一边没有。原因是 Rust 的 404 是 `answer()`
里的一条早退分支，它**在 `injected()` 之前**就返回了。 Go 的 404 是一个 target，
走同一条 `TransformHTML`。修法不是给 404 特判一行，而是把“站点的 404 页 + 注入”
合成一个函数 `not_found_injected`，三处出口全走它（D296）。

#### 第四步：`Injection` 缺了 `at`，所以它的缺失永远不会是一个错误

单测第一次跑，`plugin::validate` 的 fixture 全部失败在 `at` 上——因为它那时只有
`html` 一个字段。Go 对缺失 `at` 报 `inject 1: at is "", want head or body`，
Rust 侧**无从报**：它连这个字段都不存（铁律 #216）。

同时补的是三处，不是一处：字段本身、`validate` 的句子（含 `PAGE_KINDS` 的
`want home, single, list, taxonomy, term, notFound`）、以及**探针 fixture**——
否则探针会在一侧报错、另一侧静默不注入，而两边都“跑通了”。

#### 第五步：`serve` 也要一样

build 写盘与现画页在 Rust 里共用 `Site::answer`，所以 build 绿了不等于 serve 绿：
`serve` 还有一条先手（`published_page`，§7-101）。两边各起一个服务器取同样四个地址：

```
SAME serve /posts/hello/ (4 line(s))     ← single：head + body + skip + two
SAME serve /                (3 line(s))
SAME serve /nope/           (0 line(s))   ← 两边都是空 body 的 404
DIFF serve /404.html                       ← 已知（§7-136）
```

`/404.html` 的差异是**既有的**：Go 答 404 + 空 body，Rust 的 `published_page` 先命中
`public/404.html` 答 200。注入只是让它变得刺眼（Rust 那份带插件代码），没造成它。

#### 验证

- 单测 `kite-cli --bins` **298 passed**（+10：`insert` 5、`as_jinja` 2、`matches` 2、
  `covers` 2、`plugin::validate` 3、`at`/`pages` 各一；实际从 277 → 298 含前面命令的）
- clippy `-D warnings`、fmt 干净
- 注入对拍 `inj-cmp.ps1`：**注入 3/3 逐字节同**，6 个探针标记两侧全同
  （`probe-head` YES、`probe-single` YES、`probe-home` no、`probe-page-kind` no、
  `probe-skip` YES、`“two”` YES），位置也在 `</head>`/`</body>` 之前
- serve 对拍 `inj-serve.ps1`：3/4 同，1 条归因为 §7-136
- `theme use`/`remove` 对拍 **7/11 逐字节** + “两边都能到达的路径” 3/3
- `plugin list`/`enable`/`disable` 对拍 **16/16 全同**

---

### 5.53 S58：把“搬了多少”量出来，并修掉一个只有对拍能看见的错

用户要求“纯 Rust 对比 Go 版本”。这不是又搬一个模块，而是第一次**把覆盖面变成数字**：
在此之前，HANDOFF 里写的是“还剩 ~17 条命令”“注入只落地一半”这种句子，
而句子不能当验收。

#### 第一步：先定义什么算“有”

三条判据，每条都能跑：

| 问题 | 判据 | 为什么是它 |
|---|---|---|
| 命令有没有 | 顶层 `--help` 里有这一行 | 命令面就是 `--help` 的输出 |
| API 有没有 | 这条路由答的是不是 501 | 未搬的 handler 自己说 `not ported yet` |
| 字节对不对 | 同一个站两棵树，`public/` 逐文件 SHA256 | 用户的门槛在 `/api/v1`，最终门槛在字节 |

第一条最容易被高估：Go 的 `--help` 里有 21 条，Rust 有 9 条。第二条最容易做错：
**“路由表里有”不等于“有人答”**——Rust 的 `ROUTES` 是 66 条、与 Go 逐条相同，
但只有 47 条有 handler，剩下 19 条**诚实地说 501**（api.rs 的 `fail(NOT_IMPLEMENTED, …)`）。
这个形状是对的：路由表是 API 的表面，实现进度不是表面。

#### 第二步：对拍抓到的那个错

`build-cmp.ps1` 跑两个语料，`site1`（无插件）**14/14 同**，`inj`（两个插件）**7/9 → 差 7 个页面**。
差的不是内容，是**三行的顺序**：

```
go: <meta name="generator" content="Kite">
    <meta name="probe-head" content="from-settings">
rs: <meta name="probe-head" content="from-settings">
    <meta name="generator" content="Kite">
```

原因在 Go 的注册顺序，不在任何一个渲染函数里：`site.go` 先 `builtin.Register(bus, …)`
（优先级 `hook.DefaultPriority` = 100），随后 `loadPlugins` 把每个插件的注入用
`DefaultPriority+1+i` 注册。总线按 `(priority, order)` 稳定排序，所以**credit 永远在注入之前**。
Rust 写的是 `generated(injected(html))`——两个函数各自都对，合起来次序反了。

修法不是“把 `generated` 挪个位置”，而是**把顺序写成一句话**：`injected(generated(html), …)`，
并在 `not_found_injected()` 里同样先 credit 再注入（404 也是一个 target，D296）。
单测 `the_credit_is_written_before_the_first_plugin_has_its_say` 钉住这条次序——
它断言的不是“有两行”，而是“这两行谁在前”。

#### 第三步：量出来的四个数字

| | 数 | 怎么来的 |
|---|---|---|
| CLI 顶层命令 | Go 21（含 `help`/`completion`）/ Rust 9 | 各自 `--help` |
| 已搬命令的 flag 面 | 13 条命令全等；`serve` 差 5、`run` 差 11 | 同上 |
| API 路由作答 | **47 / 66**（19 条 501），作答的**状态码 0 差异** | `api-cover.ps1` 逐条打 |
| build 产物 | `site1` 14/14、`inj` 9/9 逐字节 | `build-cmp.ps1` |

`api-cover.ps1` 有一个陷阱值得记下来：未搬的路由返回 501，但**“不是 501”不等于“搬对了”**——
所以脚本同时记 Go 的状态码，19 条未搬之外**一条都不一样都没有**。
如果只看 Rust 侧不是 501，会漏掉“两边都答 200 但一个答错”的那类问题。

#### 第四步：缺的那 19 条里，有两条是可见页面

按“用户会不会撞到”排序，最前面的不是边角：

1. `GET /themes`、`GET /plugins` — studio 的**主题页与插件页**（`useThemes.ts`/`usePlugins.ts`）。
   它们在 Rust 上 501 意味着装上纯 Rust 二进制，这两页是空的。
2. `PUT /github` — “Connect GitHub”的提交动作，e2e `github.spec.ts` 红的就是它。
3. `POST /export` — 导出按钮。
4. `GET /openapi.json` — 按 spec 生成的客户端。

**这四条都在读路径上，都是一段 JSON，没有新依赖。** 与“还要接 WASM”不是同一类工作。

#### 验证

- 单测 `kite-cli --bins` **299 passed**（+1：credit 次序）
- clippy `-D warnings`、fmt 干净、release build=0
- `build-cmp.ps1`：`site1` **14/14**、`inj` **9/9** 逐字节同（修前 7/9）
- `api-cover.ps1`：**47 作答 / 19 未搬 / 0 状态码差异**
- `cmd-cmp.ps1`：`theme list`、`plugin list`（含 `--json`）**逐字节同**；`version` 差 `go` 键的值、
  `doctor` 差 `root`（都在预期内，见 §5.53 的表）
- `inj-cmp.ps1` 与 `inj-serve.ps1` 仍 3/3、3/4（§7-136 不变）
- e2e **20/21**（`github.spec.ts` 红，§7-119）

完整报告：`docs/rust/COMPARISON.md`（含复现命令）。

---

### 5.54 S59：studio 的主题页与插件页——两张表，以及“为什么它不能用”那一列

S58 把覆盖面量成了数字，最前面那一行不是边角：`GET /themes` 与 `GET /plugins`
是 studio 的两个**可见页面**（`useThemes.ts` / `usePlugins.ts`）。装上纯 Rust
二进制，那两页是空的。本轮把它们答上——顺带答上了它们的三条详情路由
（`GET /themes/{name}`、`GET /themes/{name}/screenshot`、`GET /plugins/{id}`）。

这一轮的重点不是“多五条路由”，而是这三件事：

| 问题 | 答在哪 |
|---|---|
| 列表写什么 | `themes.rs` / `plugins.rs`，字段与 `omitempty` 逐条对 Go 的 struct tag |
| 一个不能用的主题/插件怎么出现 | **照样列出，带 `problem`**，不是漏掉 |
| 这些话从哪来 | `packs.rs`：`i18n/*.yaml` 的 `theme.title`/`plugin.title`/`theme.settings.accent.label` |

#### 第一步：字段不是“照着填”，是照 struct tag 填

Go 的 `ThemeInfo` 有 12 个字段，8 个带 `omitempty`；`ThemeDetail` 在它上面
嵌了 `Schema`/`Values`/`Stored`/`Layouts`，其中 `schema` 是 `omitempty`、
`values`/`stored` 永远在。Rust 的 `wire::ThemeInfo` 逐一对应，包括：

* `author` 是**结构体**而不是字符串（`ThemeAuthor{name,url}`，`url` 省略）；
  Go 的 `Author{Name,URL}` 就是这么序列化的——一眼看上去像字符串的字段，
  在 wire 上是一个对象。这条对插件同样成立（`PluginAuthor`）。
* `builtin`/`active`/`enabled`/`injects` 四个 bool **不带** `omitempty`：
  `false` 是一个答案（“不用这个”“没开”），不是一个空缺。
* `stored` 永远是数组（可以是 `[]`），`values` 永远是对象（可以是 `{}`）——
  因为 Go 里它们是 `[]string` / `map[string]any`，且没有 `omitempty`。
* 有一个 Rust 自己踩到的细节：`schema` 在没有表单时**整个键不出现**，否则会写出
  `"schema":[]`，而 Go 那边根本不写这个键。`ThemeDetail` 里 `schema` 是
  `wire::Schema`（= `Vec<kite_site::schema::Field>`），空则整键跳过；`layouts` 是
  `skip_serializing_if = "Vec::is_empty"`，与 Go 的 `omitempty` 对齐。

两条单测把键序钉住（`a_theme_detail_writes_its_keys_in_the_go_sides_order`、
`a_plugin_detail_writes_its_keys_in_the_go_sides_order`）：它们比的是
**序列化出来的字符串**，不是字段存在与否。为什么这值得一条单测：JSON 的键序
不是约定（对拍比的是格式化后按语义对齐的 JSON），但**同一份代码的两次输出
必须一样**，而 `serde` 的 flatten 会悄悄改变顺序——测试是唯一能看见这件事的地方。

#### 第二步：不能用的那个，仍然是列表里的一行

`GET /themes` 与 `theme list` 用的是同一个 `themecmd::themes(root)`（两者都吃
`Vec<Installed>`），所以命令行与 studio 不会给出两种答案。区别在 `themes::info`：
它对每个主题都填 `problem`（`"this theme is written for Go's templates; …"` 这类），
并把 `screenshot` 留空——**没有可服务的地址**。
`GET /themes/{name}` 对同一个主题仍然答 200：名字、版本、作者都在，
`schema` 不出现、`values` 是 `{}`。

这是 D299 的理由：一个“因为坏了所以不在列表里”的主题，会让 owner 看到的是
**目录存在但页面上没有**，而那是最难排查的形状。同理 `plugins::installed`
对 `plugin::open` 失败的插件保留 `manifest`（`plugin::manifest(dir)` 只解析不校验），
让那一行还能显示它的名字与版本。

#### 第三步：`layout.for_type("")` —— 空 kind 不是“没有 kind”

`GET /themes/{name}` 的 `layouts` 走的是 `content_types::layouts_for(layouts, "")`。
Go 的 `layoutsFor` 里写的是 `if kind != "" && !l.ForType(kind) { continue }`：
**空 kind 意味着“全部”**。Rust 原来是 `.filter(|l| l.for_type(kind))`，
而 `for_type("")` 在 `types: [page]` 上是 `false`——所以带 `types` 的 layout
（默认主题的 `links`，只给 `page` 用）在详情里**静默消失**。

这是本轮唯一一个“写的时候完全看不出来”的 bug：`for_type` 自己的语义没错
（“这一项能选它吗”），错的是调用点把 `""` 当成了一个 kind。修法是让
`kind.is_empty()` 成为短路条件，并在 `content_types.rs` 的单测里补上这条。
判据很直白：`GET /themes/default` 里 Go 有 `layouts: [{"name":"links",…}]`，
Rust 没有——那是 155 个字节（`,"layouts":[{"name":"links",…}]`），bug 的形状有了尺寸。

#### 第四步：i18n 包——一次读，两处用，但读法不同

主题/插件的“另一种语言”有两个消费者，**文件相同、语义不同**：

| 谁 | 读什么 | 层叠 |
|---|---|---|
| 渲染器（`render::i18n`，已有） | 页面上的词 | 语言 → 英语（缺就回落到英语） |
| studio（`packs.rs`，本轮） | 描述里的词 | 只要这一种语言的包；没有就回答“没有” |

`packs::pick` 的顺序是 Go 的：`zh-cn` → `zh` → 任何一个 `zh-` 开头的包（按名字）。
第三种是 Go 的 `Pack` 在 `zh-CN` 找不到时退到 `zh-*` 的那一步；用 `BTreeMap`
的遍历序兑现“按名字排序”，所以同一个请求两次不会得到两个答案。

一个包**读不出来**（文件名不是语言、YAML 坏了）是**插件/主题不可用**，
不是“没有翻译”：`plugin::open` 在这一步直接返回 Err，于是它在列表里带
`problem`。这与 Go 的 `plugin.Open` 一致——Go 在那儿也读包。

键的形状是点分：`theme.settings.accent.label`、`plugin.settings.word.label`。
`packs::schema` 的规则只有一条：**section 是标题，不加深一层**；group 与
repeat 才加 `fields.`。写错了的后果是“标题翻译了、标题底下的字段没翻译”，
页面上看起来像“翻译了一半”，而实际是**少了一层前缀**。

#### 第五步：主题截图，以及一个不模仿的 panic

`GET /themes/{name}/screenshot` 走的是 `http.ServeContent` 的形状：字节、
`ETag`（字节 sha256 的前 16 位十六进制）、`Cache-Control: no-cache`、
`Accept-Ranges: bytes`、按扩展名的 `Content-Type`。对拍结果：23,220 字节、
SHA256 相同、头部逐条相同。

`GET /themes/broken/screenshot`（清单读不出来的主题）两侧**不同**，且这一次
是 Go 的 bug：

```
go  000  http: panic serving …: runtime error: invalid memory address or nil pointer dereference
rs  404  {"error":{"code":"not_found","message":"this theme has no screenshot"}}
```

`internal/api/themes.go:83`：`findTheme` 在主题坏掉时返回 `one.Theme == nil`，
而 `handleThemeScreenshot` 只在 `if one.Theme != nil` 里取 `name`，
之后的 `fs.ReadFile(one.Theme.Root, name)` 却是无条件解引用。Go 的标准库把
panic 兜在一个连接里，所以客户端看到的只是连接断了（curl 的 `000`）。

Rust 不模仿它。理由不是“我们更好”，而是**模仿一个 nil 解引用需要刻意写一个
会 panic 的分支**——那是唯一一种“为了对拍去制造 bug”的写法。记在 §7-148。

#### 量出来的数字

| | S58 | 本轮 | 怎么来的 |
|---|---|---|---|
| API 作答 | 47 / 66 | **52 / 66** | `api-cover.ps1` |
| 501 | 19 | **14** | 同上 |
| 作答但状态码不同 | 0 | **0** | 同上（Go 的状态码逐条比） |
| 主题/插件 JSON（6 路由 × 2 语言） | — | 8 逐字节 / 4 异 | `theme-plugin-json-cmp.ps1` |
| 头部（列表/详情 × ETag） | — | 4/4 同 | `theme-hdr-cmp.ps1` |
| build 两语料 | 14/14、9/9 | **14/14、9/9** | `build-cmp.ps1` |
| e2e | 20/21 | **20/21** | 唯一红仍是 `github.spec.ts` |
| 单测 `kite-cli --bins` | 299 | **319** | `cargo test -p kite-cli --bins` |

那 4 条 JSON 差异**全部来自同一个对象**：`paper` 是一个 Go 模板主题。
换成 `default` 主题，12 条就是 12/12（§7-133 早就写过“`problem` 是相对本引擎的”，
本轮是它第一次落在 API 上）。**差异要先归到一个对象上，再谈数量**（铁律 #218）。

#### 验证

- `cargo test --workspace`：**496 条全绿**（319 + 3 + 2 + 28 + 144，另 13 条 `#[tokio::test]` 已计入 319）
- clippy `--workspace --all-targets -- -D warnings` 干净；`cargo fmt --check` exit=0
- `api-cover.ps1`：**52 作答 / 14 未搬 / 0 状态码差异**，`session: yes` 两侧
- `theme-plugin-json-cmp.ps1`：8 same / 4 diff（同属 `paper` 一个主题）
- `theme-hdr-cmp.ps1`：4/4 同（列表无 ETag，详情是配置修订号）
- `shot-broken-cmp.ps1`：`/themes/broken` 200/200 同前缀；截图 Go 000（panic）/ Rust 404
- `build-cmp.ps1`：`site1` **14/14**、`inj` **9/9**
- `cmd-cmp.ps1`：4 same / 4 diff（`version` 的 `go` 值、`doctor` 的 `root`）
- e2e：**20 passed / 1 failed**（`github.spec.ts`，`PUT /github` 仍 501）

---

### 5.55 S60：四个显示器之外的 bug —— 索引、交接、压缩，和三处过期的证据

S59 结束时账面上是 52/14、e2e 20/21、全测绿。这一轮本来只打算补文档与测试，结果
**每一个“顺手验一下”都翻出一条真 bug**，而且四条都在 `--impl=rust` 这条路上——也就是
**只有把 Go 当外壳、Rust 当引擎时才会出现的形状**。这让本轮的价值不在新功能，在
“那台机器本来就该这么答”。

#### 第一步：Turso 的“只读”是整个进程的，不是这一次查询的（D303）

`--impl=rust` 起一个 Go 主机 + 一个 Rust 子进程。索引归**答 API 的那一侧**（D273），于是
Rust 既读又写。而 Rust 的读路径一直是“每次读 `Builder::new_local(path).read_only(true)`
开→查→drop”（D274 的修法）。

写的路径是 `reconcile`：watcher 每 settle 一次就走一趟。两条路径在同一个进程里同时活着，
于是 Turso 的注册表把**先开的那个对象**交给后来的 open：读句柄先开、写开拿到的是它，
回答 `database is readonly`。症状不是崩溃，是**那一趟索引更新整段丢**——列表页少一行，
过一会儿又对，因为下一趟读先开。

这条要记的是**错在哪一层**：`read_only(true)` 这句话在“读一个别人写的库”时完全正确，
在“读自己写的库”时是错的。判据不是查询，是**这个进程对这个文件的身份**。
so `ReadModel::new(path, writes)`，`read_only(!self.writes)`，`writes = Serve::owns_the_index()`。

单测 `a_reader_does_not_poison_the_writer_of_its_own_index` 拿“读句柄活着时写开还能成”
当断言——**这条只有在把读句柄跨过写开持有的时候才红**，短命的读永远测不出来。

#### 第二步：`--admin` 没跟着交接走（D305）

S54 把 studio 与 API 的挂载变成旗标：`serve --admin=false` 不挂（铁律 #201）。`--impl=rust`
的 `StartImpl` 起子进程时传的是 `--write`，没传 `--admin`——**于是父进程把 `/api/v1/*`
路由给一个不挂 API 的子进程**，子进程拿站点自己的 404 页回答每一条转发。

这个 bug 有一个很像“设计”的外表：交接走通了（子进程在答）、路由也到了（不是 502/503），
唯一不对的是内容。`serve --port 0` 在 S54 之后就是那个形状——**要哪一半必须说**。

#### 第三步：压缩过的字节被当成页面来编辑（D304）

这一条是三个里最难看的一个。`--impl=rust` 下浏览器问一个页面（带 `Accept-Encoding: gzip`），
`render::page` 协商压缩、`Pages::injected` 往后面追一段 live-reload 的 `<script>`，然后
`headers.remove(CONTENT_ENCODING)`。读者因此拿到：一段压缩流 + 一段明文脚本，且**没有**
任何头说它是压缩的。

Go 的规则在 `writePage`（`internal/serve/server.go:883–910`）：**开着重载时页面注入后按
identity（不压缩）发**；关着重载才协商压缩。两条不是性能取舍，是“这一段字节会不会被编辑”。

修法是把这件事写成类型，而不是写在注释里：`render::Sent::{Negotiated, AsIs}`，由
`Pages::sent()` 决定（有 reload hub 就是 `AsIs`），一路传到 `drawn()` 与 `static_files::served()`。
`AsIs` 只对 **HTML 名字**生效（`encode::is_document`）——`style.css`、`rss.xml`、图片照常压缩，
因为脚本只进页面。`injected` 里那句 `headers.remove(CONTENT_ENCODING)` 换成了
`debug_assert!(…is_none(), "a page carrying the reload script is not compressed")`。

**“把压缩的名字摘掉”不是解压。** 它只把一个已经坏掉的字节序列变得不可诊断；而脚本落在
压缩流之后，浏览器看到的是一页没有重载脚本、也没有正文的页面。

顺带一条：`internal/serve/impl.go` 起子进程时加了 `--live-reload=false`。理由是同一个——
子进程答的页面不是它自己编辑的，一个没有广播者的 `<script>` 只是一个字节。

#### 第四步：三处过期的证据

四条里最贵的不是 bug 本身，是它们**为什么没被更早发现**：

| 证据 | 过期在哪 | 现在 |
|---|---|---|
| `TestTheRustApiIsServedByAChildProcess` 的 `GET /api/v1/site` → 501 | `/site` 在测试写下四小时后（`4a4cc56`）就答 200 | 证人换成 `POST /api/v1/site/pin`（D306） |
| `web/admin_parity_test.go` 的 `startRustServe` 没有 `--admin` | S54 之前 admin 是默认挂载的，之后不是 | 加 `--admin`，并写清 Go 侧对应 `Options{Admin:true}` |
| `internal/cli/impl_e2e_test.go` 调 `implementation()` 少两个参数 | S60 给它加了 `admin` | 补 `false, false` |

README 与文档一直说“交接走通了”，而那条测试在说同一句话的**旧版本**。
**一条绿的测试不能替你说明它验的是哪一版代码。**

#### 怎么会一次全找到：把 `--impl=rust` 真的起起来

这不是“又跑一遍测试”。上一轮之后动过 `impl.go`（S52 的 spawn 参数）与 `serve.rs`（S54 的旗标），
而这些点**只在 `--impl=rust` + 真实浏览器**这条路上同时被踩到：`go test ./...` 里没有一条同时
起 Go 主机与 Rust 子进程并读页面；e2e 的 21 条 spec 里只有 `apps`/`editor` 那几条走真浏览器，
其余的交接路径靠 `internal/serve` 的对拍（`StartImplOn`，本质上与 `serve` 同一个函数）。

探针 `D:\aaa\tmp\s60-probe.ps1`（Go 主机 `--admin --write --impl=rust` + Rust 子进程）读出：

```
GET /  Accept-Encoding: gzip, deflate, br, zstd   200  encoding=  vary=Accept-Encoding  19114 B  first=3c21444f  script=True
GET /  (no accept)                                200  encoding=  vary=Accept-Encoding  19114 B  first=3c21444f  script=True
GET /api/v1/site  gzip                            200  239 B   first=7b227469  script=False
```

`3c21444f` 是 `<!DO`，脚本在页里、长度等于明文长度、没有 `Content-Encoding`——三条同时成立
才叫“页是页”。修之前同一行是 `1f8b08`（gzip 魔数），长度是压缩后的，脚本在末尾。

#### 量出来的数字

| | S59 | S60 |
|---|---|---|
| `cargo test --workspace` | 496 | **500** |
| `kite-cli --bins` | 319 | **323** |
| clippy / fmt | 干净 | 干净 |
| release 二进制 | 48,799,232 | **48,790,016** |
| `go test ./...` | 全绿（除 img 环境红） | 全绿（同一条 img 环境红） |
| `go test ./internal/serve/ -run TestTheRust` | 绿 | 绿（171s） |
| e2e（Go 二进制） | 20 / 1 | 20 / 1 |
| e2e（`--impl=rust`） | 未跑 | 20 / 1 |

#### 验证

- `cargo test --workspace` **500 条全绿**（323 + 3 + 2 + 28 + 144）；clippy `-D warnings` 干净；fmt exit=0
- `go build ./...` / `go vet ./internal/serve/` 干净
- `go test ./internal/serve/ -run TestTheRust` → `ok … 171.266s`（三条对拍全绿，含本轮改的 spawn 参数）
- `go test ./... -count=1`：除 `internal/render/img` 的环境红（§7-8）外全绿
- e2e 两遍（Go 与 `--impl=rust`）：**各 20 passed / 1 failed**，红的是同一条 `github.spec.ts`
- `s60-probe.ps1`：见上表三行

#### 提交形状

这一轮拆成三次提交，一次一个 bug 家族：`a36b399`（只读注册表，S60a）、
`adbcdf5`（`--admin` 交接，S60b）、`f9aad4e`（压缩与注入，S60c）。

拆开之后，一件事只在拆开之后才看得见：`git add` 只看内容差异，不看“这个文件曾经是完整的”。
`a36b399` 里的 `serve.rs` 因此掉了行尾换行，`cargo fmt --check` 在那个 HEAD 上是红的——
工作区里它一直是好的，因为工作区那份是别处拷回来的。`f9aad4e` 一并补回。

所以还多了一个哨兵：`D:\aaa\tmp\sentinel.ps1` 每见到一个新 HEAD，就在一个独立的 worktree 里
按那个提交重跑 `gofmt`/`cargo fmt --check`/`clippy`/`cargo test`/`cargo build --release`/
`go test ./internal/serve/ -run TestTheRust`/`go test ./...`（`internal/render/img` 那条环境红外），
并把每条判据记进 `D:\aaa\tmp\sentinel\sentinel.log`。

---

### 5.56 S61：连 GitHub —— 顺序就是规格，所以拒绝是免费的

`PUT /api/v1/github` 是这 66 条路由里**唯一要问外网的写**，也是到现在为止**一次造出最多状态**的
一条：一个 token 文件、一条 remote、两个 workflow、一个首提、一次 push、Pages。它之所以值得
单独一节，不是因为功能多，而是因为**它把“先后”变成了可以断言的东西**。

#### 第一步：先问完，再写第一个字节

规格按顺序读：

```
parse_repo            名字能不能当仓库名          —— 不走网络
token 规则            环境里的赢，且不可被覆盖
GitHub                GET /user → GET /repos/{owner}/{name}
Lock                  同一个项目只有一个人在连
本站状态              自己是不是别人的子仓库 / detached HEAD / 远端非空 / origin 已指向别处
------ 以上都是“问”；以下才开始“写” ------
账号文件 → init → remote → workflow → commit
Pages（先开）→ push → Pages 重试
```

这个顺序不是随手排的：**每一个能拒绝的问题都在第一个字节落盘之前问完**，于是
“拒绝”这件事是**免费**的——项目仍然逐字节等于拒绝之前。测试直接这么断言：
`a_connect_that_cannot_go_ahead_changes_nothing` 走五种拒绝（token 不对、没 token、看不见仓库、
名字不是仓库、远端非空），每种之后 `git status --porcelain` 为空，且 `.git`、`.github`、
`.kite/secrets/github.json` **都不存在**。

反过来的写法（先 `git init` 再问）会让失败留下半个站，而作者看不出哪一半是它造的。

#### 第二步：`Done` 报的是步骤，不是结论

`GitHubState.done` 是 `["init","remote","workflow","commit","push","pages"]` 里**真正做过的那几步，
按做的顺序**。一个只做到 `commit` 的面板如果显示“已连接”，作者就得自己猜第五步到哪了。

粉笔线画在 Pages 上：**Pages 开不起来是 warning，不是 refusal**（`github_pages`）。理由是
站已经推上去了，页面能不能用是 GitHub 那边的事，而作者能修的（账户计划、仓库设置）会写在
warning 的 `fix` 里。Pages 先开再 push，是因为 push 会触发 workflow，而 workflow 得找得到 Pages。

#### 第三步：它什么都不建

仓库必须先在 GitHub 上存在、对那个 token 可见。名字能当仓库名的规则照 Go（`owner/name`，
owner ≤39 个 `[A-Za-z0-9-]`，name ≤100 个 `[A-Za-z0-9._-]`），`parse_repo` 还认三种写法：
`owner/name`、`https://github.com/owner/name(.git)`、`git@github.com:owner/name(.git)`。
远端非空而本站一个提交都没有 → `github_not_empty`，因为“合并成什么样”是人的决定，不是程序的。
模块注释一句话：**create nothing, ask everything, then write**。

#### 第四步：token 只有一条路

Token 从不进命令行参数，也不进 `.git/config`。它走 `GIT_CONFIG_KEY_n=http.{host}/.extraheader`
+ `GIT_CONFIG_VALUE_n=AUTHORIZATION: basic base64(x-access-token:…)` 进子进程——
`GIT_CONFIG_COUNT` 从**进程环境里已有的那个数**往上数，不是从 0 开始（测试里断言过）。
测试还断言 `.git/config` 里搜不到那个 token 字面量。

环境里给的 token **赢**，而且**不能被 body 里的覆盖**：body 又给一个不同的 token 是
`github_token` 拒绝（`KITE_GITHUB_TOKEN is set, and its token wins over one given here`）。
理由是部署的 token 是容器所有者的意志，一次 connect 悄悄用别的就是拿别人的身份推东西。

#### 两个测试缝，和“对拍比单测窄”这件事

成功路径要真的跑过，所以有两个**只为测试存在**的环境变量：`KITE_GITHUB_API`（假 API 的地址）
与 `KITE_GITHUB_HOST`（假远端的主机），对应 Go 的 `Options.GitHubAPI`/`GitHubHost`。
它们全局只读一次，跑 Kite 的人永远不设。有了它们，成功路径是**真的**：手写的假 API（一个连接
一个请求、`Connection: close`）+ 真的 bare 仓库 + 真的 `git` 进程，9 条 Rust E2E 测试。

而 Go 的 serve **不能**指向假 API。所以对拍只能覆盖“第一次网络请求之前”的拒绝（7 条，逐字节），
成功的连接由 Rust 自己的测试证明。这是本轮唯一一处“对拍比 Rust 单测窄”的地方——
**写在这里，而不是让它看起来像覆盖了全部**。

#### 顺手修的一处：读不懂的账号文件不是“没有账号”

`read_account` 上一轮被抄窄了：解析失败就当没有账号。两个**读**（`GET /github`）能靠它答
“没 token”，而 connect 马上就要重写这个文件——把读不懂的东西覆掉，是让人丢掉他本来想留的东西。
Go 的 `readAccount` 一直是报错的（`git: .kite/secrets/github.json: …`），现在 Rust 也是。

#### 量出来的数字

| | S60 | S61 |
|---|---|---|
| api-cover 作答 / 未搬 | 52 / 14 | **53 / 13** |
| `cargo test --workspace` | 500 | **513**（498 `#[test]` + 15 tokio） |
| `kite-cli --bins` | 323 | **336**（+9 connect E2E、+4 `github.rs` 改写） |
| Rust 行数 | 49,428 | **51,197**（+2 文件） |
| clippy / fmt | 干净 | 干净 |
| release 二进制 | 48,790,016 | **48,844,288** |
| `go test ./internal/serve/` | ok | **ok 272.652s**（含 3 条新的 connect 对拍） |

#### 验证

- `cargo test --workspace` **513 条全绿**；`publish::connect` 单跑 9 条
- `cargo clippy --workspace --all-targets -- -D warnings` 干净；`cargo fmt --all --check` exit=0
- `go build ./...` / `go vet ./...` 干净；LF 副本 `gofmt -l` 空
- `go test ./internal/serve/ -count=1` → `ok 272.652s`
- `go test ./...`：除 `internal/render/img` 的环境红（§7-8）外全绿
- `api-cover.ps1`：**53 作答 / 13 未搬 / 0 差异**
- 交接证人跟着换：`PUT /github` 已答，`impl_parity_test.go` 的 501 列表现在是
  `POST /api/v1/site/pin`、`POST /api/v1/export`、`POST /api/v1/themes`（铁律 #222 的第三次执行）

#### 提交形状

一次提交（`S61`）：`ghapi.rs`（GitHub 的 API，四个问题、20s 边界、1MB 上限）、`connect.rs`
（顺序与它的 9 条 E2E）、`github.rs`（账号读写与 `parse_repo`/`repo_of`）、`wire.rs`（`done`/
`pages_url`/`warnings` 与 `refused_by`）、两个 Go 对拍文件。
**拆不开**：`connect.rs` 没有 `ghapi.rs` 就只在拒绝路径上成立，而一个只测拒绝的 connect
正是 S60 那种“证据在验旧代码”的形状。

---

### 5.57 S62：导出就是构建，和文件开头那个符号不是文档

`POST /api/v1/export` 把站点打成一个 zip。它值得单独一节，不是因为 zip，
而是因为它是**第一个必须与另一个子系统逐字节同意的 handler**：作者下载的站，
必须就是 `kite build` 会写的那个站。

#### 第一步：不给站点留第二个看法

`pack()` 只做两件事：让 `build::perform` 出一份到自己的临时目录（`kite-export-{pid}-{nanos}`，
`Drop` 里删），然后把文件从磁盘读回来写进归档。它**不查索引、不自己扫目录、不自己算 URL**。
于是导出与构建在“哪一页、叫什么、多少字节”上不可能分歧——它们根本没有第二套代码。

这条决定的代价是：导出要走一整趟构建（对一个几百页的站是几百毫秒）。
换来的是：**导出不会搬出一个索引会拒绝的站**。而这正是第一个 bug 的样子。

失败文案里的路径换成 `export`：作者没有 `kite-export-1234-5678` 这个目录，
把临时目录名报给他只是让他去搜一个不存在的东西。

#### 第二步：容器手写，但判据是条目

Go 侧是 `archive/zip` 写的，所以本侧逐字段跟着它：本地头 `0x0403_4b50`、version 20、
flags `0x0008`（长度写在数据描述符里）、按扩展名选 stored 或 deflate（`STORED` 名单：
png/jpg/webp/woff2/zip/gz/mp4/pdf…）、MS-DOS 时间、扩展时间戳 `0x5455`（len 5、flag 1、u32 unix）、
数据描述符 `0x0807_4b50`、中心目录 made-by `0x0314`、外部属性 `0o100_644 << 16`、EOCD `0x0605_4b50`，
deflate 用 `Compression::new(5)`（Go 注册的是 `flate.NewWriter(w, 5)`）。

**但验收只看条目，不看归档字节。** 同一段输入的两条 deflate 流不必相同，归档名里还带着一个钟
（Go 侧冻结在测试里、Rust 侧是真的）。Go 自己的 `TestTheSiteIsExportedAsABuildWritesIt`
也是解开归档再比的。把“归档字节相同”写进断言，会让一个正确的实现因为压缩器的选择而红。

`Content-Disposition` 是 `mime.FormatMediaType` 对一个值的全部规则：token 原样、
非 token 加引号并转义 `"`/`\`、含 printable ASCII 之外的字节走 RFC 2231（`utf-8''` + 大写十六进制）。
`100%.zip` **仍是 token**——`%` 不是 tSpecial，只有进了 2231 分支它才需要转义。

#### 第三步：一个什么都不改的 POST

导出不改站点，所以 `api.rs::handle` 里 `writes` 的判据把它排除：
`parts.method != GET && parts.method != HEAD && path != "/export"`。
于是导完不重建，也不需要 `--write` 旗标（`TestTheRustExportNeedsNoWriteFlag` 就是这条）。
“POST 就等于写”是一个太顺手的假设，而它会让一个只读服务器拒绝一件只读的事。

#### 挖出来的两个真分叉

两个都是**探针挖出来的**，不是读代码读出来的；两个都是“两个引擎对同一个项目给出不同答案”。

| | 症状 | 错在哪 | 修法 |
|---|---|---|---|
| E | 两个文件用同一个 id：`kite build` 在 Rust 上 exit 0，Go exit 1 | 构建扫目录时没做 id 归属检查，索引做了 | `kite_site::claim`（D313） |
| F | 带 BOM 的 `kite.yaml`：Go 建得出来，Rust 报 `deserializing from YAML containing more than one document is not supported` | `serde_yaml` 把 `\u{feff}` 读成**文档边界**，Go 的 yaml.v3 当签名丢掉 | `kite_site::yaml::strip_bom`（D314） |

E 的严重性在于它**顺着导出跑出去了**：导出先构建再打包，所以一个索引会拒绝的站被导成了 zip。
这提醒一件事：**当一个新功能复用旧功能时，旧功能里没被断言过的分歧会顺着新功能跑出去**
（铁律 #223）。

F 只在“BOM + ≥2 个顶层键”时发。一个只有 `site:` 的 `kite.yaml` 两侧都好，
所以它能活到 S62。同一件事在 `themes/`、`plugins/` 的清单上也能复现——
现在四种 BOM 项目（i18n、lock、plugin、theme）两侧同一条命令同一个答案。
见 §7-158。

#### 量出来的数字

| | S61 | S62 |
|---|---|---|
| api-cover 作答 / 未搬 | 53 / 13 | **54 / 12** |
| `cargo test --workspace` | 513 | **528**（513 `#[test]` + 15 tokio） |
| `kite-cli --bins` | 336 | **344** |
| Rust 行数 | 51,092 | **52,181**（+3 文件） |
| clippy / fmt | 干净 | 干净 |
| release 二进制 | 48,844,288 | **48,849,920** |
| `go test ./internal/serve/` | ok 272.652s | **ok 178.001s**（`-run 'TestTheRust\|TestParity\|TestWhoAnswers'`） |

（`go test ./internal/serve/` 不带 `-run` 的完整时间是 93.8s–178s 之间浮动的，见 §7-8 的环境红。）

#### 验证

- `cargo test --workspace` **528 条全绿**；`cargo clippy --workspace --all-targets -- -D warnings` 干净；`cargo fmt --all --check` exit=0
- `go test ./internal/serve/ -run 'TestTheRustExport'` → 3 条 PASS（0.64s / 0.40s / 0.28s）
- `go test ./internal/serve/ -run 'TestTheRust|TestParity|TestWhoAnswers'` → `ok 178.001s`
- `api-cover.ps1`：**54 作答 / 12 未搬 / 0 差异**
- `export-probe.ps1`：真 socket 上两个真二进制，**14 个条目名字相同、14/14 字节相同**，
  三个头逐字节同（`Content-Disposition` 同一分钟）
- `build-cmp.ps1`：两个站 **14/14、9/9 逐字节同**（回归没破）
- 交接证人跟着换：`POST /export` 已答，`impl_parity_test.go` 的 501 列表现在是
  `POST /api/v1/site/pin`、`POST /api/v1/themes`、`POST /api/v1/plugins`（铁律 #222 的第四次执行）
- 哨兵：本轮结束后一轮 **1 failing**（`internal/render/img` 的环境红，§7-8），其余 11 项 PASS

#### 提交形状

一次提交（`S62`）：`export.rs`（776 行，5 条单测）、`claim.rs`（81 行，3 条）、
`tests/bom.rs`（3 条）、`export_parity_test.go`（3 条），加上 `strip_bom` 落在七个读者上的改动与它们的单测。
**拆不开**：`claim.rs` 是导出被构建拒绝的那条路上必经的一环（D313），
而 BOM 是同一个探针在半路撞上的（D314）——拆成三个提交会让“导出对不对”这个问题在中途没有答案。

---

### 5.58 S63：主题的装与删 —— 判完再写，所以拒绝不造半个主题

`POST /api/v1/themes` 收一个 zip 装进来，`DELETE /api/v1/themes/{name}` 拿出去。
studio 的主题页就这两条（`web/src/hooks/useThemes.ts::installTheme(file, replace)` 发的是
一个 `FormData`）。这是**写面**的第一节，也是本仓库第一次把“一个包怎么落进项目”写成类型。

#### 第一步：判完再写

顺序是 Go 的，也是一个人能修的：参数名 → 64 MB → 解包 → 清单能不能读 → 能不能画 /
名字能不能当目录 / 词包能不能读 → 是不是已装（要不要 `replace=true`）→ **才写第一个字节**。
每一个拒绝之后项目逐字节不变，所以一条装坏了的 zip 不会留下一个 `themes/paper/` 里
只写了一半的目录——那种目录在列表页上会长得像个主题，而它什么都不是。

`theme::read` 与 `theme::installable` 分开是这个顺序的产物：前者只答“这是什么”（清单 + 契约 + Kite 版本），
后者答“能不能装”（静态、内置名、目录名合法、词包可读）。`installable` 调 `read`，
所以 handler 只问后者一次。

#### 第二步：存储的那一半是一个函数

主题与插件的写面是同一件事，所以规则写在 `package::put`/`package::remove`：

| 规则 | 句子 |
|---|---|
| 名字是一个目录，不是路径 | `content: invalid: theme name "../etc"` |
| 一个文件都没有 | `content: invalid: theme paper has no files` |
| 文件名不能越界 | `content: invalid: theme file "../theme.yaml"` |
| 同名的已装而没让替换 | `content: invalid: theme paper is already installed` |
| 同名的位置是个文件 | `content: invalid: themes/paper is a file, not a theme` |
| 同名的位置是个链接 | `content: invalid: themes/paper links to a theme kept elsewhere; change it there` |
| 删一个不存在的 | `content: not found: theme paper` |

带 `content:` 前缀是**故意的**：它们经 API 到达客户端，而另一边答的是同一个请求。
`Refusal` 有三个形态，因为 API 把它们答成三种状态：400（你说的不对）、404（它不在）、
500（store 自己坏了，细节进日志——它可能带有本机路径）。

`kite.lock` 跟着磁盘走：装了才记录（从 zip 装的主题没来源，所以把旧记录删掉），删了之后
lock 空了就把文件本身删了。**跟随磁盘而不是跟随请求**是这个函数存在的理由——两条 handler 都
不必知道 lock 的格式。

#### 第三步：上传的主题不落盘也要能描述

409 那份 `uploaded` 是“你发来的那一个”，而它不在磁盘上。所以描述有三个来源
（`Where::{Builtin, Dir, Files}`）：内置的在二进制里、已装的在目录里、刚上传的在**归档的字节**里。
同一个 `describe` 函数对三种来源，于是“409 里那个主题”和“201 里那个主题”不可能描述两种样子。

这个形状的好处是 409 不必先写一个主题再读回来。另一个好处是**同一个描述只写一遍**：
截图判定（`theme::screenshot_in`）、词包（`packs::check`）都跟着 `Where` 走。

词包也是同一件事：`packs::read_one` 同时服务 `load`（目录）与 `check`（归档），因为
**词包的顺序决定一个未列出的区域回落哪个**——两个读者各有一套排序，同一个主题就会在
一个请求里说两种语言。

#### 没抄的那一条，和抄了的那一条

Go 的 `theme.Load` 要求“清单声明的每个 layout 在 `layouts/` 下有模板”。本侧的主题是
**模板在目录顶层**（D287），所以这条检查会拒掉本侧能画的主题、放过本侧不能画的。
`theme::installable` 的注释写明为什么不抄。

抄了的是 `pack.Load`（词包）：它在 Go 里是 `theme.Load`/`plugin.Load` 的一部分，所以一个
`i18n/` 读不出来的包在 Go 上装不进去。本轮之前 Rust 只读过已装主题的词包，没读过**要装的那个**——
那会让一个装进去就描述不出来的主题先落盘。`packs::check` 补上这一条（与 D300 的同一套读法）。

#### 量出来的数字

| | S62 | S63 |
|---|---|---|
| api-cover 作答 / 未搬 | 54 / 12 | **56 / 10** |
| `cargo test --workspace` | 528 | **533**（534 个属性，1 条 `#[cfg(unix)]` 在 Windows 上不跑） |
| `kite-cli --bins` | 344 | **349** |
| Rust 行数 | 52,181 | **53,270**（+1 文件 `package.rs`） |
| clippy / fmt | 干净 | 干净 |
| release 二进制 | 48,849,920 | **48,942,592** |
| `go test ./internal/serve/` 过滤跑 | ok 178.001s | **ok 258.511s** |

#### 验证

- `cargo test --workspace` **533 条全绿**；clippy `-D warnings` 干净；`cargo fmt --all --check` exit=0
- `go test ./internal/serve/ -run 'TestTheRustApi.*Theme'` → 6 条 PASS（装、5 种拒、冲突 + replace、删、删在用、删不存在）
- `go test ./internal/serve/ -run 'TestTheRust|TestParity|TestWhoAnswers'` → `ok 258.511s`
- `api-cover.ps1`：**56 作答 / 10 未搬 / 0 差异**（`POST /themes` 两侧 400、`DELETE /themes/default` 两侧 400）
- `build-cmp.ps1`：两个站 **14/14、9/9 逐字节同**（回归没破）
- 交接证人第五次执行：`impl_parity_test.go` 的 501 列表现在是
  `POST /api/v1/site/pin`、`POST /api/v1/plugins`、`DELETE /api/v1/plugins/paper`

#### 提交形状

一次提交（S63）：`package.rs`（~460 行 + 6 条单测）、`themes.rs` 的 `install`/`remove`
与 `describe`/`Where` 重写、`theme.rs::installable/read/screenshot_in`、`plugin.rs::installable`、
`packs.rs::check`、`themes_write_parity_test.go`（6 条 Go 测试）、两行路由。
`plugin::installable` 与 `packs::check` 的插件那一半是**下一节要用的**（插件写面），
本轮先落地是因为它与主题那半共用 `packs` 与 `Refusal`——拆开会让 `packs::read_one` 的
拆分（一个读者服务两种来源）晚一轮才被真正用上。

### 5.59 S64：门的三问与包写的第二半 —— 把假设变成判断

`POST /api/v1/plugins`、`PUT /api/v1/plugins/{id}/enabled`、`DELETE /api/v1/plugins/{id}`
是 studio 插件页的全部写动作；`origin::cross_site()` 是本侧唯一一处“早就记下来、一直没验”的假设
（§7-59）。两件事在同一轮落地，因为它们都是“把写在文档里的话变成一句会执行的判断”。

#### 一、门的三问，与它的顺序

Go 的检查是三步：**你从哪来 → 这台服务器被认领了吗 → 你是谁**。第三步要读项目，
第一步只要读几个头；把第一步放在后面，“带着合法 cookie 的跨站请求”正好是能过第三步的那一种，
于是这道门在它唯一该拦的场合不存在。

规则逐字照 Go：

| 情形 | 是不是跨站请求 |
|---|---|
| `GET` / `HEAD` / `OPTIONS` | **不是**（读不改变任何东西，链接与预览都靠它） |
| `Sec-Fetch-Site` 与 `Origin` 都没有 | 不是（不是浏览器发的，或老浏览器） |
| `Sec-Fetch-Site: none` | 不是（打出来的地址、书签、桌面应用） |
| `Sec-Fetch-Site: same-origin` | 不是（这是 studio 自己的页面） |
| `Origin` 的 host ≠ 调用方问的 host | **是** |

第四行是“页面不在这道门后面”：站点自己的页面从别处链过来仍然要被读到，
所以这一轮有**两条**断言——一条验“API 拒”，一条验“页面不拒”。用一条暗示另一条，
就是让一个“测试全绿”的实现悄悄把站点锁上。

#### 二、`X-Forwarded-Host`：Go 侧这一轮也动了一处

`Origin` 比的是**调用方问的那个 host**。子实现在代理后面，看到的 `Host` 是代理的
（`127.0.0.1:1981`），而页面里的 `Origin` 是浏览器看到的名字。不把原来那个 host 传下去，
子实现就会拿页面自己的 origin 去比代理的名字，于是 **studio 自己的每一次写都会被拒掉**，
或者更坏：去比一个页面能选的字符串。

`internal/api/api.go` 的 `newForward` 因此在 `Rewrite` 之后补一行：

```go
if host := r.In.Host; host != "" {
    r.Out.Header.Set("X-Forwarded-Host", host)
}
```

用**头**而不是 `Host` 字段，是因为请求必须送到代理自己的地址；而且这个头名下面
页面塞什么都不会穿过 `Rewrite`（标准库先剥转发头）。这是本迁移里 Go 侧净增行的
第二处（第一处是 D118 的 `allow()`），也是第一次“新实现的能力反过来要求旧实现改一行”。

#### 三、三条写，三句判断

| 判断 | 句子 | 状态 |
|---|---|---|
| 同 id 已装而没说替换 | `{id} is already installed; send replace=true to replace it` + `installed`/`uploaded` | 409 |
| 开着的不能删 | `the plugin is turned on; turn it off before removing it` | 409 |
| 跑不了的不能被打开 | `{id} cannot be used: {problem}` | 400 |

存储那一半一行没改——它就是 S63 的 `package::put`/`package::remove`。
**抽函数的回报在这一轮才看得见：`plugins.rs` 351 → 730 行，其中 379 行是三条 handler
与那个自己读的 body 解码器，不是第二份 zip 与第二份 lock。**

#### 四、唯一一处不靠 `derive` 的解码器

`serde` 把一个 JSON 数组按位置读进 struct，所以 `[true]` 会静默变成 `enabled: true`，
把插件打开。Go 说 `json: cannot unmarshal array into Go value of type api.PluginSwitch`。
`Switch::read` 只有三十行，为的就是守住这个形状：

| body | Go | 本侧（第一版） |
|---|---|---|
| `{"enable":true}` | 400 `unknown field "enable"` | 400（`deny_unknown_fields` 就够） |
| `{"enabled":"yes"}` | 400 `cannot unmarshal string into … PluginSwitch.enabled of type bool` | 400，句子不同 |
| `[true]` | 400 `cannot unmarshal array into Go value of type api.PluginSwitch` | **200，插件被打开了** |

不是洁癖：一个把 `enable` 拼成 `enabled` 的客户端，不该被告知插件已经打开了。

#### 五、一次红灯的来历：一条没人比过的断言

origin 检查的第一版对拍里，`sameFile` 把页面的头也一起比了，于是红了三条
（`Cache-Control` / `ETag` / `Last-Modified`）。查下去：它是 S45 用户拍板的偏离
（D242、§7-100，页面层 `no-cache`、API 层逐字节），而 **S45 之后从没有一条测试在页面头
层面上比过**——所以它一直没被记成“红”，也就一直没被读到。

用两个真二进制量出来（`D:\aaa\tmp\page-hdr-cmp.ps1`）：

| 路径 | Go | 本侧 | 字节 |
|---|---|---|---|
| `/` | 200 `no-store`，19,501 B | 200 `no-cache` + `ETag: W/"485d-…"` + `Last-Modified` + `Accept-Ranges`，19,501 B | **逐字节同** |
| `/posts/post-00/` | 404 `no-store` | 404 `no-store` | 同（这个站里那篇文章的地址是 `/posts/post-00` 无尾斜杠） |
| `/tags/` | 200 `no-store` | 200 `no-cache` + `ETag` | 逐字节同 |

结论不是“改掉偏离”，而是**偏离只在“命中了构建产物”的那条路上**：404 页是画出来的，
两边都 `no-store`；构建写出来的页面两边都当成文件，只是本侧多给了一个能换 304 的名字。
所以对拍改成“比页面只比状态与字节”，理由与量据写在测试文件的开头。

#### 六、量出来的数字

| | S63 | S64 |
|---|---|---|
| api-cover 作答 / 未搬 / 差异 | 56 / 10 / 0 | **59 / 7 / 0** |
| `cargo test --workspace` | 533 | **540**（属性 541，1 条 `#[cfg(unix)]` 在 Windows 上不编译） |
| `kite-cli --bins` | 349 | **356** |
| Rust 行数 | 53,160 | **54,411**（+1 文件 `origin.rs`） |
| clippy / fmt | 干净 | 干净（本轮自己引入两处 lint，当轮修掉） |
| release 二进制 | 48,942,592 | **48,984,576** |
| `go test ./internal/serve/` | ok 258.511s | **ok 531.083s** |

#### 七、验证

- `cargo test --workspace` **540 全绿**；`clippy --workspace --all-targets -- -D warnings` 干净；
  `cargo fmt --all --check` exit=0
- `go test ./internal/serve/` **ok 531.083s**（全套，不是过滤跑；比上一轮多 272s：
  本轮两套对拍各起两次子进程，而 `TestTheRustApiCountsFailedSignIns` 一条本身就要 26s——
  那是 Go 侧的 argon2，不是本侧变慢）
- `api-cover.ps1`：**59 作答 / 7 未搬 / 0 差异**
- `build-cmp.ps1`：两个站 **14/14、9/9 逐字节同**（回归没破）
- `cmd-cmp.ps1`：**4 same / 4 diff**，四条差异仍是 `go`/`rust` 工具链名与 `root` 路径（前两轮记过的两类）
- `go test ./web/ -run TestTheRust` → ok（studio 的两边仍然一致）
- 交接证人第六次执行：`impl_parity_test.go` 的 501 列表现在是
  `POST /api/v1/site/pin`、`GET /api/v1/openapi.json`、`PUT /api/v1/contents/{id}/media/{name}`

#### 八、提交形状

三次提交（S64）：

1. `ac2fe71` **门**：`origin.rs`（729 行、7 条单测）+ `origin_parity_test.go`（6 条）+
   `api.rs` 的 `gate` 多一个 `method` + `api.go` 的 `X-Forwarded-Host`。
2. `ebaaf06` **插件写面**：`plugins.rs` +379 行（三条 handler、`Switch::read`、`refused`/`missing`/
   `conflict_answer`/`uploaded_plugin`）、`plugincmd::set_enabled` 提为 `pub(crate)`、
   三行路由、`plugins_write_parity_test.go`（7 条）。`impl_parity_test.go` 的证人同时换掉。
3. `8f9e837` **两条 lint**：`cargo clippy -- -D warnings` 在新代码上红（可省的 lifetime、
   可合并的 guard）。单独一条提交，是因为“新代码带进来的 lint”比“旧代码本来就有的”更该当天清掉。

### 5.60 S65：一个词是一个集合，不是一条记录

`GET` / `PUT` / `DELETE /api/v1/taxonomies/{taxonomy}/terms/{term}` 是 studio 复用域名的
全部动作。三条一起搬，因为它们回答的是同一个问题：**哪些条目携带着这个词，以及怎么改它们**。
这个仓库里词没有自己的存储（D3）：它只是每个条目 front matter 里的一串字，
所以“改名一个词”就是“重写所有携带着它的文件”。

#### 一、三层先立，三条路由薄薄地包住它

| 层 | 它回答的问题 | 它替代的是什么 |
|---|---|---|
| `kite_site::term`（123 行、4 条单测） | 一个词的 slug / 名字 / 其它写法 | Go 的 `content/term.go` 的规则 + `api/terms.go` 的用法 |
| `codec::change_term`（`kite-site`，+3 条单测） | 一个文件怎么改（7 个 case 是从 Go `store_test` 逐条抄的） | Go 的 `store.Codec.ChangeTerm` |
| `excerpt_of`（`kite-index/src/write.rs`） | 列表上那一行摘要从哪里来 | 原来是 `upsert` 内联的两行，现在 API 也调它 |

第三层是第一、二层的直接后果，也是本轮唯一一处“旧代码被新需求逼着抽出一个函数”的地方：
一个**从文件作答**的实现（`written_carriers`）必须算出索引一秒钟后会写下的同一个字符串，
否则“改完马上读”会看到两个不同的 `excerpt`。

#### 二、`carriers()`：两条查询，而不是一条带旗标的

```
第一问：terms_all = {taxonomy: [term]} + include_deleted=true   → 谁携带着它（含回收站）
第二问：terms_all = {taxonomy: [term]} + deleted_only=true      → 其中谁在回收站
```

“改到谁”与“谁在回收站里”是两个问题：第一个要全集，第二个只要一个标记。
写成一个带 `OR` 的查询也能得到两个答案，但在 `--impl=rust` 时读的是 Go 写的库，
而**两条简单查询比一条复合查询在两个引擎上都更容易同答**。改一轮词要触达到回收站里的条目也是规矩：
否则恢复一篇旧文章，那个已经改过名的词会从它那里回来。

#### 三、ETag：盖住整个集合，409 把它带回来

```
term:<sha256(排序后的 "<id> <revision>" 行)[..16 字节]>
```

| 情况 | 答案 |
|---|---|
| 没带 `If-Match` | 428（`require_if_match`，与其他写面同一句） |
| 带的与当前不符 | **409 + 当前 ETag**（`Refusal::Stale(current)`） |
| 检查通过但写的时候文件变了 | 409，同一句但**没有** ETag（`Refusal::Changed`，只在真并发里出现） |
| 改名成一个已经不用的名字 | 400 `name`，`the term already has this name` |
| 名字全由空白/斜杠/破折号组成 | 400 `a term name needs more than spaces, slashes and dashes` |

“409 带回当前指纹”是 Go 的行为，不是本侧发明的：客户端可以直接拿它重试，
不必为了知道新版本而再读一遍。“同名字的改名”则是**一个什么都不改的改**，所以它拒而不是写。
（指纹的涵义写在铁律 #227 与 §7-165；“两个 409”的区分见本节表格第三行与 D325。）

#### 四、一个告警性质的真 bug：`{param}` 匹配了空段

词条的地址里可以有斜杠（`C/C++`），于是“一个段的边界在哪”第一次变成必须回答的问题。
一查就发现本侧的 `matches()` 把 `/contents/` 当成了 `/contents/{id}`（id 为空）——
而 Go 的 mux 的通配符只匹配**非空**的一段。修法与断言：

```rust
if is_param && asked.is_empty() && !segment.starts_with("{*}") { return false; }
```

并往 `TestTheRustApiChangesNothingButWhoAnswers` 加了三条同形状的空段路径
（`GET /api/v1/contents/`、`GET|PUT /api/v1/taxonomies/tags/terms/`），它们必须两侧都是 **404**，
而不是“本侧不认就 501”——**证人的反向也要成立**（§7-167）。

#### 五、量出来的数字

| | S64 | S65 |
|---|---|---|
| api-cover 作答 / 未搬 / 差异 | 59 / 7 / 0 | **62 / 4 / 0** |
| `cargo test --workspace` | 540 | **552**（属性 553，1 条 `#[cfg(unix)]` 在 Windows 上不编译） |
| `kite-cli --bins` | 356 | **361** |
| Rust 行数 | 54,411 | **55,693**（+2 文件：`terms.rs` 843 行、`term.rs` 123 行） |
| clippy / fmt | 干净 | 干净 |
| release 二进制 | 48,984,576 | **49,102,336** |
| `go test ./internal/serve/` | ok 531.083s | **ok 589.413s** |

#### 六、验证

- `cargo test --workspace` **552 全绿**；`clippy --workspace --all-targets -- -D warnings` 干净；
  `cargo fmt --all --check` exit=0（`api.rs` 一条 fmt 差已在提交前修）
- `go test ./internal/serve/` **ok 589.413s**（全套）
- `api-cover.ps1`：**62 作答 / 4 未搬 / 0 差异**
- `build-cmp.ps1`：**14/14、9/9 逐字节同**（回归没破）
- `cmd-cmp.ps1`：**4 same / 4 diff**，四条差异仍是 `go`/`rust` 工具链名与 `root` 路径
- `go vet ./...` 与 `gofmt -l`（LF 归一后）干净；`go test ./web/ -run TestTheRust` ok
- 词条对拍 `go test ./internal/serve/ -run 'TestTheRustApi.*Term'` **18 条 ×2 遍全绿**
- 交接证人第七次执行：501 列表仍是 `POST /api/v1/site/pin`、`GET /api/v1/openapi.json`、
  `PUT /api/v1/contents/{id}/media/{name}`；同时新增两条**必须 404** 的空段路径（见第四节）

#### 七、提交形状

一次提交（S65）：`terms.rs` / `term.rs` / `codec::change_term` / `wire` 的两种投影 /
`excerpt_of` / 三条路由 + `matches()` 的修正 + `terms_parity_test.go`（204 → 1040 行，
18 条 `func Test` 里 14 条是本轮新加的）+ 证人（501 列表未变，另加三条空段路径）。
（S64 是三次提交，因为那时 lint 是新代码自己带进来的；本轮的 `cargo fmt` 差在提交前就清掉了。）

### 5.61 S66：四份 slug 规则，错的是唯一没有证人的那一份

S65 的 RETRO 记下的债是"三份 slug 规则"。真正数的时候是**四份**，而错的那份恰好是
`terms.slug` 这一列的唯一写手。

| 位置 | 当时的写法 | 结论 |
|---|---|---|
| `kite-site/src/term.rs::slug`（S65 新写） | 只折 ASCII `A–Z` | 对（Go `content.TermSlug` 就是只折 ASCII） |
| `kite-cli/src/db.rs::term_slug` | 只折 ASCII | 对 |
| `kite-cli/src/render/site.rs::term_slug` | 只折 ASCII | 对 |
| `kite-index/src/write.rs::term_slug` | `ch.to_lowercase()` | **错**：Unicode 折叠，`ÉTÉ` → `été`，Go 写 `ÉtÉ` |

#### 一、为什么它能活到今天：读的对拍不覆盖写

`internal/index` 原有两条对拍都在**读**：`dump_parity_test.go` 读 **Go 写的**库，
`verify_parity_test.go` 读 Go 写的库再问"谁该重读"。两条都假设库已经是对的。
`kite-index write`（`rust/crates/kite-index/src/main.rs` 的 `Write`）**从来没有被任何测试调用过**。
所以四份副本里唯一错的那一份，也是唯一没有证据的那一份。

#### 二、补上写侧对拍：`internal/index/write_parity_test.go`（281 行，2 个子用例）

主轴是一句话：**同一批字节写两棵树，两份 dump 逐列比**。

```go
// Go 写第一棵（index.Open + Reconcile），Rust 写第二棵（kite-index write）
assertSameDump(t, maskIndexedAt(t, fromGo), maskIndexedAt(t, rustDump(t, bin, dirs[1]))
```

| 细节 | 为什么这么做 |
|---|---|
| 只遮 `files.indexed_at_ns`（成 `i~`） | 那是"这一遍何时开始"，两侧本来就有权不同；其余每一列（含 `meta`）都必须同 |
| `os.Chtimes` 把两棵树的 mtime 钉成同一瞬间 | 否则 `files.mtime_ns` 这一列会替两侧说话，语料本身就成了差异 |
| 语料里有 `ÉTÉ` | 一个 dump 从没见过非 ASCII 大写的对拍，会在两侧一起错的同时通过 |
| Go 用 `dumpIndex(t, ix.DB())`，Rust 用 `kite-index dump` | 两侧读的是**同一个 dump 格式**，所以一条 dump 差就是一条行差 |
| 起点断言 `stats.Scanned == 3 && stats.Indexed == 3` | 一份"什么都没索引"的 dump 也会一模一样 |

第一遍跑就红（这正是本轮的主要发现）：

```
go:   row s"…" s"tags" s"ÉTÉ" s"ÉtÉ" i0
rust: row s"…" s"tags" s"ÉTÉ" s"été" i0
```

#### 三、合并：19 处生产调用点改成一个名字

删掉三份副本，`db.rs`（2 处）、`url.rs`（3）、`settings.rs`（1）、`render/site.rs`（11）、
`render/extras.rs`（1）、`write.rs`（1）改读 `kite_site::term::slug`。注意 `write.rs` 的单元测试里
有 15 处字面量调用（`slug("C++")` 之类），它们换成 `use kite_site::term::slug;` 后函数体不变。

**这不是去重**：slug 同时是 URL 段（`url::Resolver::for_term`）、是 `terms.slug` 列
（`kite-index::write::upsert`）、是"分类名是不是只有空白斜杠破折号"的判断依据
（`settings.rs::check_category` 的那句 400）。三个消费者本来就该读同一个函数。

#### 四、同一条测试的第二个子用例抓到：本侧的写不看 git

语料是**同尺寸、同 mtime、不同字节**的两次修订（`tags: [One]` → `tags: [Two]`）。
stat 永远说 `current`，只有 `git diff <prev> <head> -- content` 能说"这个文件被换过"。
补之前它红在两份 dump 的 `contents.revision` 列（Go 是新摘要，本侧还是旧的）。
复用同一句 `Write` 之外的第二个测试辅助是**硬依赖本机 git**：没有 git 的机器上它**失败**而不是跳过，
因为语料的两份 commit 是在测试里 `git init/commit` 出来的，跳过它就等于什么都没验。

新增 `rust/crates/kite-index/src/git.rs`（125 行，1 条单测 `parse`）：

| 细节 | 为什么 |
|---|---|
| `TIMEOUT = Duration::from_secs(5)`，`try_wait` 轮询 25ms + `kill` | 与 Go 的 `gitTimeout` 同名同值：卡住的仓库不能阻塞交互命令 |
| stdout 由独立线程 `read_to_end` 抽干 | `git diff --name-only` 在上千文件时填满管道；卡在写管道上的子进程会被自己的超时判成"没答" |
| `GIT_TERMINAL_PROMPT=0`、`GIT_OPTIONAL_LOCKS=0`，stdin 为 null | 不在服务里等凭据、不拿仓库锁，与 Go 的 `cmd.Env` 逐项对应 |
| 一切失败都是 `None` | 不是仓库、没装 git、exit 非零、超时、非 UTF-8——全部等价于"没答"；stat 走查仍是权威 |

`Writer` 侧两个新函数：

```rust
// stat 之前问：git 说变了就不看 stat
for entry in entries {
    if !forced.contains(&item.path) && let Some(prev) = known.get(&item.path) && !needs_reread(...) { skip }
}
// 写完整遍之后才记：跑了但没 diff 成的那一遍，下次仍会重读
stats.problems = problems.len();
self.record_git_head().await?;
```

`meta.git_head` 因此成了 read model 的一列——**写侧对拍必须比整个 dump，包括 `meta`**
（只比 `contents`/`terms`/`files` 会漏掉"本侧根本没记 head"这一整类分歧，铁律 #230）。

顺带看见一个一直存在的错：Rust 的 `rebuild` 清的是 `meta.schema_version`（写空字符串），
Go 清的是 `meta.git_head`。空 `schema_version` 会让**下一遍打开数据库**时判"版本不符"、丢库重建，
等于把一次 rebuild 变成两次。改成 `META_GIT_HEAD = ""`（D331）。

#### 五、一条间歇红的测试，修的是判据而不是实现

`TestTheRustApiReadsATermsTrashAsTheGoSideDoes` 本轮 5~10 次里红 1~2 次：
两边各删一次同一个条目，`deleted_at` 落在**不同秒**时两个文件就不逐字节同 → 两个 revision 不同 →
**两个词的 ETag 本就该不同**，而它当时用的是 `sameTermRead`（要求两个 tag 逐字符相同）。
改法是把这一处换成新加的 `termReadOnEachSide` + `sameTermAnswer`（比标签**形状**不比数字），
`sameTermRead` 的精确比较仍留在其余 7 处调用点——那里两侧文件确实逐字节同（D330）。
把"两个 tag 必须不同"写成断言是猜时机（CLI 与子进程常常落在同一秒），所以没那么写。

#### 六、量出来的数字

| | S65 | S66 |
|---|---|---|
| api-cover 作答 / 未搬 / 差异 | 62 / 4 / 0 | **62 / 4 / 0**（未变：本轮不动路由） |
| `cargo test --workspace` | 552 | **553**（属性 554，1 条 `#[cfg(unix)]` 在 Windows 上不编译） |
| `kite-cli --bins` | 361 | **361**（未变） |
| Rust 行数 | 109 文件 / 55,693 | **110 文件 / 55,782**（+`git.rs` 125；`kite-cli` −51，`kite-index` +140，合计 +89） |
| clippy / fmt | 干净 | 干净 |
| release `kite.exe` | 49,102,336 | **49,126,912** |
| release `kite-index.exe` | — | **33,791,488**（首次记） |
| `go test ./internal/serve/` | ok 589.413s | **ok 514.104s** |
| `go test ./internal/index/` | — | **ok 11.155s（前一遍 11.441s）** |
| Go 测试行 | 129 / 38,829 / 851 | **130 / 39,128 / 852**（+`write_parity_test.go` 281 行） |

#### 七、验证

- `cargo test --workspace` **553 全绿**；`cargo clippy --workspace --all-targets -- -D warnings` 干净；
  `cargo fmt --all --check` exit=0
- `go test ./internal/index/` **ok 11.155s（前一遍 11.441s）**（`TestTheRustWriterWritesTheSameIndex` ×2 子用例 ×2 遍）
- `go test ./internal/serve/` **ok 514.104s**（全套，`KITE_RUST_BIN`/`KITE_RUST_INDEX_BIN` 都指向 release）
- `api-cover.ps1` **62 / 4 / 0**；`build-cmp.ps1` **14/14、9/9**；`cmd-cmp.ps1` **4 same / 4 diff**
- `go vet ./internal/index/ ./internal/serve/` 干净；`gofmt -l`（LF 归一后的副本）干净
- 两个真二进制的 rebuild 序列：`write --rebuild` 两遍都写 `schema_version=6`、`git_head=""`（不丢库）
- 间歇红的那条：改判据后 `-count=6` 连绿（`TestTheRustApiReadsATermsTrash…` +
  `ReadsATermAsTheGoSideDoes` + `RenamesEverySpelling` 一起跑）

#### 八、提交形状

一次功能提交 + 一次文档提交。功能提交含：`git.rs`（新）、`write.rs` 的 `forced_by_git`/`record_git_head`/
`rebuild` 修正/`slug` 合并、四处副本删除与 19 处生产调用点改写、`write_parity_test.go`（新 281 行）、
`terms_parity_test.go` 的 `termReadOnEachSide`（+24/−6）。

**没做到的**：`kite-index verify` 仍只看 stat 不看 git（§7-168）；`git.rs` 的 `head`/`changed`/超时/
抽干管道只有 Go 侧那一条 subtest（§7-169）。

### 5.62 S67：钉子——一条答案取决于别人怎么答的写

`POST /api/v1/site/pin` 是 S67 之前剩下四条 501 里按 §7 优先级排第二的那一条。它把本进程自己那个 release 写进
`kite.lock`，让 `kitew` 与它的部署流程用"预览时那个 Kite"来构建站点。搬它不是靠新地基，
而是把已有的两块（`release::names_release` 与 `lock::File::bytes`）接上一条网络调用。

#### 一、三个问题，顺序是规格

| 顺序 | 问题 | 答 | 句子 |
|---|---|---|---|
| 1 | 这个部署能写吗 | 405 `read_only` | `this server is read only` |
| 2 | 这个二进制有名字吗 | 409 `conflict` | `this Kite, <version>, is a build from source, which no release stands for` |
| 3 | 这个 release 有 `checksums.txt` 吗 | 200，记 `sha256:<hex>` | — |
| 3' | 同上，但答 404 | 409 `no_release` | `no such release: Kite <v> was never released` |
| 3'' | 同上，但答 500 / 清单里没有本 release 的归档 / 线程消失 | 200，只钉版本 | `checksums:false` |

第 3'' 类是 Go 的 `kitew.Pin` 原本就有的：`bytes.Contains(data, "  kite_<v>_")` 那一行不是装饰。
搬到 Rust 时它是两处很具体的对齐：

| Go | Rust | 为什么必须一致 |
|---|---|---|
| `io.LimitReader(body, 1<<20)` | `reader.take(1 << 20)`，读完照算摘要 | 超限是**截断**，不是"拒绝" |
| `bytes.Contains(data, …)` | `data.windows(needle.len()).any(…)` | 搜索在**字节**上，不在重新解码的文本上 |
| `context.WithTimeout(ctx, 20*time.Second)` | `ureq::…timeout(TIMEOUT)`，`spawn_blocking` 里跑 | 一个答人的服务器不该被一次往返扣住一个 async 线程 |

**答复不是钉子，而是 `GET /site` 那份 release 描述的全文**——它就是刚写下的文件读回来的，
所以 studio 不发第二次请求就能重画面板：

```
{"pinned":"0.1.7","checksums":true,"running":"0.1.7","wrapper":false}
```

#### 二、测试的形状：先问二进制，再定地址，最后起 pair

`Rust` 侧是子进程（`serve.StartImplOn` 不传 `Env`），继承的是**启动那一刻**的环境；
而下载地址要按 release 拼，release 只有问二进制才知道。所以顺序不能反：

```go
running := rustRelease(t)                                     // kite version --json → kitew.Release
if running == "" { t.Skip("...stamp KITE_VERSION=0.1.7...") }
p := pinPair(t, true, aReleaseServer(t, running, aListOf(running)))   // Setenv 在 start 之前
```

第一版把顺序写反了（先 `pinPair`，后 `t.Setenv`），然后加了一个 `KITE_DOWNLOAD_URL_PAIRED`
的断言去"补救"。**删掉那句断言测试仍然绿**，说明顺序对了就不需要补救（铁律 #231）。

五个用例，两层证人：

| 用例 | dev 二进制 | stamped 二进制 |
|---|---|---|
| `RefusesAPinItMayNotMake`（405 `read_only`） | PASS | PASS |
| `RefusesToPinABuildFromSource`（409 `conflict`） | PASS | SKIP（它已经不叫源码构建了） |
| `PinsTheReleaseItRuns`（200 + 摘要） | SKIP | PASS |
| `RefusesAPinTheDownloadsDoNotHave`（409 `no_release`） | SKIP | PASS |
| `PinsWithoutADigestWhenTheListCannotBeFetched`（200 + 无摘要） | SKIP | PASS |

**两种运行都要跑过**：SKIP 不是 PASS。stamped 那一份用独立 target 目录编（`D:\aaa\tmp\s67-stamped`），
不改仓库的 `rust/target`：

```powershell
cd rust; $env:KITE_VERSION='0.1.7'; $env:KITE_COMMIT='ac43ef9'; $env:KITE_DATE='2026-01-02T03:04:05Z'
$env:CARGO_TARGET_DIR='D:\aaa\tmp\s67-stamped'
cargo build -p kite-cli --release     # 4m 14s
```

#### 三、变异测试：改回来不等于变绿

把 `Answer::Missing => Err(Refusal::NeverReleased(...))` 改成 `Ok(pin)`，
"从未发布"那条红成 `go 409 / rust 200`。把文件 `Copy-Item` 拷回去再 `cargo build`，
28 秒的编译被短路成 **0.68s Finished**，测试**仍然红**。`(Get-Item pin.rs).LastWriteTime = Get-Date`
之后再编 28s 才绿：**size 与 mtime 都没变的"改回来"，cargo 看不见**（铁律 #232）。
同一件事在 `git add` 上也有（S66 的 stat-cache 陷阱），这里是它的 Rust 版。

#### 四、量出来的数字

| | S66 | S67 |
|---|---|---|
| api-cover 作答 / 未搬 / 差异 | 62 / 4 / 0 | **63 / 3 / 0** |
| `cargo test --workspace` | 553 | **557**（属性 558，1 条 `#[cfg(unix)]` 不在 Windows 上编） |
| `kite-cli --bins` | 361 | **365** |
| Rust 行数 | 110 / 55,782 | **111 / 56,098**（`pin.rs` 308 + `api.rs` 5 + `main.rs` 2） |
| 测试属性 | 539+15 | **543+15** |
| release `kite.exe` | 49,126,912 | **49,131,008** |
| `go test ./internal/serve/` | ok 514.104s | **ok 499.906s** |
| Go 测试行 | 130 / 39,128 / 852 | **131 / 39,473 / 857** |

#### 五、没做到的

- **"1 MiB 是截断不是拒绝"没有证人**（§7-170）：假服务器只发几十字节，两处对齐都是读 Go 源码读出来的。
- **"`kite.lock` 读不出来就 500"没有对拍**（§7-171）：句子逐字对上（`file store: …; fix the file, or delete it…`），
  但没有任何一条测试比过"锁坏了"这条路上的两侧答案。
- **`/site/pin` 的 CLI 面没做**：Go 的 `kite wrapper` 也钉 release 并写脚本，本轮只搬了 API 那一半。
### 5.63 S68：最后两条写、会描述自己的那份文档，与命令行上的两条索引命令

这一轮的形状与前几轮不同：**没有"下一片路由"了**。`api-cover.ps1` 的第三列第一次全是 0：

```
answered by rust: 66, not ported: 0, answered-but-differs: 0
```

所以这一轮的工作分成四块，只有一块是"搬路由"。

#### 一、附件的两条写：一句问读者，一句问存储

`PUT|DELETE /api/v1/contents/{id}/media/{name}`（`media.rs` 的 `replace`/`remove`，
`api.rs` 的 `media_of` 派发）。两侧的 404 句子不同，而这不只是措辞（D337）：

- 替换先问**读者**：`content: not found: {id}`（索引里没有这一条）。
- 删除先问**存储**：`content: not found: media owner {id}`（文件树上没有这一条的目录）。

替换是**一次查找**，不是一次选择：名字必须已在包的清单里，否则 404
`this item keeps no file called {name}`；上传的名字只贡献字节与一句 `same_kind`
（小写扩展名相等，或 `bundle::type_of` 的 mime 相等），所以 `.jpeg` 能替换 `.jpg`（D338）。
删除的路径校验照抄 Go 的 `bundleFile`（`clean_path` + `ValidPath` 的拒绝 + `index.md` +
点开头 + `.DS_Store` → 400 `content: invalid: …`），且是幂等的（`remove_file` 宽容
`NotFound`，204 就是"现在没有这个文件"，D339）。

对拍：`internal/serve/media_write_parity_test.go`（432 行，5 条测试，**ok 15.605s**）；
探针 `D:\aaa\tmp\media-probe.ps1` 两支二进制各 31 行、0 处不同。

#### 二、那份文档：抄它的输出，不抄它的生成器

`GET /api/v1/openapi.json` 在 Go 那边是 943 行生成器现算的。抄 943 行等于把一份规则写两遍
（铁律 #229 的病），所以抄的是**它的输出**：`rust/crates/kite-cli/assets/openapi.json`，
90,656 字节、一行 JSON、末尾一个 LF，唯一随版本变化的一处换成 `@VERSION@`，服务时用
`kite_core::VERSION` 填回去（`openapi.rs`）。

两条断言：`TestTheRustApiDescribesItselfAsTheGoSideDoes`（两个真二进制的响应体与头逐字节比）
与 `TestTheOpenAPIAssetIsTheDocumentTheGoSideGenerates`（资产与当前生成器按解码 JSON 比，
版本按 `dev`）——后一条是把资产钉在生成器上的带子：生成器一改它就红。

同时 `impl_parity_test.go` 那张 501 清单**空了**，于是换成
`TestTheRustApiAnswersEveryRouteItHasANameFor`：遍历路由表、把 `{id}` 填上实打、
要求无一 501。**一张会变短的清单与一条会自己走一遍的断言不是同一种证据**。

#### 三、e2e 抓到一个对拍永远抓不到的 bug

这一轮最早红的是 e2e，且只在 Rust 二进制上红（10 条里 7 条）。查下去不是实现差异：
`web/src/features/deploy/index.tsx` 把 `GitHubCard` 画在两条由 `/api/v1/publish` 的答案
选择的树里，`/publish` 比一次 GitHub 连接的 `done` 步骤晚到时，React 重挂载这张卡、抹掉步骤清单。

量出来的数：`/api/v1/publish` Go **798–855 ms**、Rust **586–632 ms**；Rust 快的那 70 ms
缩短了窗口。修法**与实现无关**：`delivery` 一到就画一棵固定的树（已随 `0266148` 提交）。

`--workers=4` 在两台机器上都零星红，`--workers=2` 是确定性绿：全套 **22/22**；
`github.spec.ts` 在 Rust 与 Go 上各 **10/10**。

#### 四、命令行：`index` 与 `list`（三条只有真跑才会发现的规则）

Go 的 `internal/cli/index_cmd.go` 133 行；Rust 现在是
`rust/crates/kite-cli/src/indexcmd.rs`（396 行）+ `meta.rs`（262 行，数字的写法）。

1. **`list -j` 不是 API 的形状。** Go 直接序列化内部 `content.Page[content.Summary]`：
   键是 `Items`/`NextCursor`/`HasMore`，每条从 `ID` 到 `ModifiedAt` **字段全在**
   （空 `Taxonomies` → `null`，零时间 → `0001-01-01T00:00:00Z`）。Rust 第一版抄的是 API
   形状，**85 行里错 84 行**（铁律 #234、D340）。
2. **`index -j` 的 `took` 是 `Duration.Round` 的字符串**：四舍五入到 0.1 ms
   （`(ns + 50_000) / 100_000`），`50µs → "100µs"`。按截断写，单测当场红（铁律 #235）。
3. **`Meta` 里的数字要按 `encoding/json` 写**（D341）：`8.0 → 8`、`1e20 →
   100000000000000000000`、`1e-7 → 1e-7`。`serde_json::Number` 做不到，于是打开
   `arbitrary_precision`（让 `Number` 保住读到的原文），float 的文本交给
   `meta::go_float` 自己算；6 条用例各是一个实测的 `json.Marshal` 输出。
4. **一条本轮才知道是契约的规则**（D342）：cursor 的值个数 ≠ sort key 个数时，Go 拒答
   `content: unsupported query: cursor does not match the sort order`；Rust 的
   `cursor_clause` 原来返回 `None`（静默答第一页）。对拍抓出来的。

对拍 `internal/cli/index_list_parity_test.go`（413 行，2 条测试，**ok 14.36s**）：
- `TestTheRustCommandWritesTheIndexTheGoOneWrites`（10.55s）：两个项目副本各跑一遍 `index`，
  比日志（遮 `(took)`）+ 索引库两张表（`contents` 全列与 `terms` 的四个列，直连 SQL，
  因为 `dumpIndex` 在 `package index_test` 里不可导入）。
- `TestTheRustListSaysWhatTheGoListSaysOfEachItem`（3.46s）：一份 Go 建的索引、两支二进制
  各读一遍，比 `list`/`-j`/`--kind page`/`--limit 1`/`--tag beta`。

探针：`s68-cli-cmp.ps1` 七条命令里 6 条 `same`，只有 `index -j` 差 `took`；
`s68-cli-script.ps1` 143 行 / 143 行，差异只剩两个时长、两个二进制名前缀、PowerShell 的
`+ CategoryInfo` 续行、以及 malformed cursor 里解码器自己的措辞（D343）。

#### 五、量出来的数字

| | S67 | S68 |
|---|---|---|
| api-cover 作答 / 未搬 / 差异 | 63 / 3 / 0 | **66 / 0 / 0** |
| `cargo test --workspace` | 557 | **566**（374 + 3 + 2 + 29 + 156 + 2） |
| `kite-cli --bins` | 365 | **374** |
| Rust 文件 / 行 / 测试属性 | 111 / 56,098 / 543+15 | **114 / 57,192 / 551+16** |
| Go 测试文件 / 行 / `func Test` | 131 / 39,473 / 857 | **134 / 40,487 / 866** |
| release `kite.exe` | 49,131,008 | **49,519,104** |
| `go test ./internal/serve/ -run TestTheRustApi` | ok 520.492s | **ok 467.011s** |
| `go test ./internal/cli/`（含两条新对拍） | 无对拍 | **ok 14.36s** |
| clippy / fmt | 干净 | 干净 |

#### 六、没做到的

- **`TestTheRustApiIsServedByAChildProcess` 现在红**：它拿 `/api/v1/site/pin` 当"尚未移植"的
  见证，而 S67 已搬完。它测的是 `--impl=rust` 这套转发机制本身，那正是要退役的东西——
  等 Go 下线时整个 `impl_e2e_test.go` 一起消失，**不在此之前给它换一根新的梁**（D344）。
- **CLI 还有 10 条**：`apps`、`auth`、`completion`、`github`、`help`、`import`、`openapi`、
  `ping`、`publish`、`wrapper`。
- **GPS 剥离仍未搬**（`internal/render/img`：941+283+244+137 行，五种容器）。
- `.github/workflows/ci.yml` 的 e2e 任务仍编 Go 二进制；`Makefile` 的 `e2e-rust` 已改成纯 Rust
  （`rust-build` + `KITE_BIN=$(RUST_BIN)`），CI 那一处待改。

#### 七、验证

```
cd D:\aaa\git\github\kite\rust; $env:CARGO_TARGET_DIR='D:\aaa\tmp\s68-rust'
cargo test --workspace          # 566
cargo clippy --workspace --all-targets -- -D warnings   # 干净
cargo fmt --check                                        # 干净
cargo build -p kite-cli --release

cd D:\aaa\git\github\kite
$env:KITE_GO_BIN='D:\aaa\tmp\kite-go-s68b.exe'
$env:KITE_RUST_BIN='D:\aaa\tmp\s68-rust\release\kite.exe'
go test ./internal/cli/ -run 'TestTheRustCommandWritesTheIndexTheGoOneWrites|TestTheRustListSaysWhatTheGoListSaysOfEachItem'
go test ./internal/serve/ -run TestTheRustApi        # ok 467.011s

powershell -File D:\aaa\tmp\api-cover.ps1           # 66 / 0 / 0
```

e2e（`KITE_BIN` 指向 Rust 二进制，`--workers=2`）：**22/22**。
### 5.64 S69：钉子有了命令行，而"建站时的钉子"少了半件事

`kite wrapper` 是 S67 留下的那一格（§7-172）：`POST /api/v1/site/pin` 答了大半年，
命令行上把它接到作者手上这一步一直空着。搬它的过程里发现了第二件事，那件事在 Rust 侧
一直错着，只是从没有人问过——**`kite init` 钉版本时从来不记摘要**。

#### 一、三份答案，只有两份是拒绝（D345）

Go 的 `newWrapperCmd` 里三条结局：

1. `--version` 指的不是一个 release（`latest`、`v0.1.6-3-gabc`）：在任何文件被读之前拒绝，
   `--version "latest" names no release; give one such as 0.1.6`。
2. 这个 release 从未发布：404，`no such release: Kite 9.9.9 was never released`。
3. **其余一切取不到 `checksums.txt` 的失败**（网络断、镜像 500、清单里没有本 release 的归档）：
   **不是拒绝**。版本照钉，只是没有摘要；一句 note 说明这条承诺弱在哪里，
   `kitew` 于是改用 release 自己服务的那份清单校验下载。

第三种最容易写错：它看起来像失败，而它是一个**更弱的成功**。写成拒绝会让一台没有网的机器
写不出项目。note 的句子带 `: {reason}`，那串 reason 是请求库自己的错误文本——语言自己的措辞
（同 D343 的 malformed cursor），所以对拍比前缀不比整句。

#### 二、`--json` 是那个 map，不是这个 struct

Go 写 `map[string]any`，`encoding/json` **按键排序** map，于是文档是
`checksums`、`version`、`written`。Rust 第一次写 struct（声明顺序 → `version`、`checksums`、
`written`），对拍第一例就红。**键的顺序在一个脚本能读的文档里不是排版**——铁律 #234
（`kite list -j`）的第二次执行。

#### 三、`kite init` 的钉子少了摘要，而且一直没露出来

Go 的 `pinNew` 取 `checksums.txt`（10 秒期限，失败照建）；Rust 从 S49 起只写 `version`，
`checksums` 永远空——那个函数当时是同步的，而取摘要要一段网络。

它没被任何测试抓住的原因很干净：`init` 的落盘字节只在一个地方比过，而那个地方比的是
"两份 init 的输出"，**两边都不带摘要时是相等的**（铁律 #238，铁律 #229 的第八次执行）。

补法：`pin::pinned_now(version, timeout)`——`pinned` 去掉 runtime 的那一半（命令行不是服务器，
不该为一个钉子起一个 runtime），与 `pinned` 共用 `checksums(addr, version, timeout)`。
`init` 的输出也因此多了一行 `kite 0.1.7, which ./kitew runs`，Rust 从来没有打印过它。

#### 四、写脚本的规则：同字节 ≠ 什么都不做（D346）

`kitew::write` 与 Go 的 `kitew.Write` 逐条对上的四种情形：

| 字节 | 模式 | 做什么 |
|---|---|---|
| 对 | 对 | 什么都不做（不移动 mtime，作者可能正在读它） |
| 对 | 错 | `chmod`，并报告这个文件"变了" |
| 不同 | — | 写，然后设模式 |
| 任意 | Windows 上没有模式 | 字节对就是"什么都不做" |

第二行是唯一反直觉的：`kitew` 以 `sh ./kitew` 跑，一次丢了可执行位的 checkout 就是一次
坏的部署，**模式是内容的一部分**。

#### 五、`release.rs` 少了自己的第二份副本

`release.rs` 里原有一份 `SCRIPTS`、一份 `WORKFLOW`、一份 `wrapper_installed`、
一份 `deploy_of`，与新的 `kitew.rs` 是同一套规则写两遍。搬完立刻改成调 `kitew`、把两份常量
删掉——S66 立的规矩（一份规则只写一遍）在本轮的第一次执行（铁律 #237）。

#### 六、量出来的数字

| | S68 | S69 |
|---|---|---|
| api-cover 作答 / 未搬 / 差异 | 66 / 0 / 0 | **66 / 0 / 0** |
| `cargo test --workspace` | 566 | **573**（381 + 3 + 2 + 29 + 156 + 2） |
| `kite-cli --bins` | 374 | **381** |
| Rust 文件 / 行 / 测试属性 | 114 / 57,192 / 551+16 | **116 / 57,627 / 574+16** |
| Go 测试文件 / 行 / `func Test` | 134 / 40,487 / 866 | **136 / 40,818 / 871** |
| release `kite.exe` | 49,519,104 | **49,585,152** |
| `go test ./internal/serve/ -run TestTheRustApi` | ok 467.011s | **ok 462.228s** |
| `go test ./internal/cli/` | ok 14.36s | **除 D344 那条外全绿** |
| 新对拍 | — | wrapper 3 条（0.57s + 0.24s）、init 2 条（0.15s + 2.18s） |
| clippy / fmt | 干净 | 干净 |

#### 七、探针

`s69-wrapper-probe.ps1`：7 例里 6 例逐字节相同。第七例不是实现差异——**同一条命令、两个时刻
的网络状态不同**：Go 那一刻取到了真实 GitHub 的摘要，Rust 超时，于是句子里的 reason 与
文件里的摘要都不同。这正好是"reason 是实现自己的"（D343）的又一次执行。

`s69-init-probe.ps1`：遮掉目录名后 stdout 逐字节相同；两侧 `kite.lock` 逐字节相同且都带
mirror 的摘要 `sha256:9220081e…`。（探针第一次跑时 Rust 的 `init` 用了 Go 的 `--workflow site`
语法、exit 2，那是**探针写错了**，不是实现差异。）

#### 八、没做到的

- CLI 还剩 9 条：`apps`、`auth`、`completion`、`github`、`help`、`import`、`openapi`、
  `ping`、`publish`。
- GPS 剥离（`internal/render/img`，1,605 行）仍未搬。
- `TestTheRustApiIsServedByAChildProcess` 红着，等 `--impl` 退役（D344）。

#### 九、验证

```
cd D:\aaa\git\github\kite\rust; $env:CARGO_TARGET_DIR='D:\aaa\tmp\s69-rust'
$env:KITE_VERSION='0.1.7'
cargo build -p kite-cli --release      # 两支二进制都 stamped 0.1.7

cd D:\aaa\git\github\kite
$env:KITE_GO_BIN='D:\aaa\tmp\kite-go-s69.exe'
$env:KITE_RUST_BIN='D:\aaa\tmp\s69-rust\release\kite.exe'
go test ./internal/cli/ -run 'TestTheRustWrapper|TestTheRustInit'
go test ./internal/serve/ -run TestTheRustApi   # 要用两支 dev 二进制，不是 stamped 的

powershell -File D:\aaa\tmp\s69-wrapper-probe.ps1
powershell -File D:\aaa\tmp\s69-init-probe.ps1
```

**stamped 二进制不能用来跑 serve 对拍**：Go 那一支的 `version` 仍是 `dev`，Rust 的是 `0.1.7`，
`GET /api/v1/site` 的 `version` 与 `kite.running` 两列就不同——那不是回归，是两支二进制不同版本。
serve 对拍要用 `D:\aaa\tmp\s69-rust-dev` 与 `kite-go-s68b.exe`（两支都是 `dev`）。

---

### 5.65 S70：一个命令面的活，和一条早已搬过来的代码里被对拍翻出来的缺口

`POST /api/v1/publish` 从 S28 起就作答，而 `kite publish` 是剩下九条命令里的一条。它背后的
模块早在（`publish/{plan,apply,remote,state}.rs` 共 4,731 行），缺的只是作者能读的形状。

#### 一、命令面什么都不决定（D347）

`publishcmd.rs`（342 行）只做三件事：摆 flag、把计划印成人读的样子、把哈希截到八位。计划与
它所有的拒绝句子都来自 `publish::look`——**一条命令若自己判断"要不要拒绝"，它就成了第二个关于
"这个项目是什么"的意见**（同 S69 的 `wrapper`、S68 的 `index`）。

`--all` 的路径取自 `publish::repository`，也就是回答 `GET /publish` 的那个函数。面板的按钮与
命令行的 flag 于是不可能意味着两次不同的发布。

`Stop(String)` 取代枚举（D348）：一次发布在印完计划之后停下的，**计划就是它的解释**，
剩下的那一句是给脚本读的，只该说一次。

#### 二、`apply` 的 push 失败不取 remote（这一轮唯一动到已搬代码的地方）

`kite publish content --push` 在一个远程已经往前走了的仓库上，Go 印出远程有什么与"可以放到它
上面"的提示；Rust 只印 `committed <hash>`。差别不在命令行，在 `apply`：Go 的 `Apply` 在 push
被拒后填 `Result.Remote`，Rust 的 `apply` 只回一个 `Problem`。

**它为什么在 API 那一轮没被发现**：`POST /api/v1/publish` 走 `apply`（缺 `Remote`），
`GET /publish` 与 `--push` 走 `remote::push` 的 `send`（填 `Remote`），而面板读的是后者。
**一个模块有两条门进同一条路，只有一条门后的东西被比过**（铁律 #240）。

修法：`apply` 在 `remote_moved` 时问 `remote_change`（原为私有，本轮变 `pub(super)`），
一次 `kite publish` 与一次 `kite publish --push` 于是用同一段话说同一个远程。

#### 三、比不了的两个哈希

一个提交哈希命名的是它被做出来的那一刻；两个仓库差一秒各做一次提交，不可能共享一个哈希。
对拍遮两类：`  committed <hash>` / `  pushed <hash>`，以及远程解释里的
`    <hash> <subject> (<author>)`。

遮罩写错两回：第一版漏了远程那段；第二版按 `line[8] == ' '` 判哈希，而八位哈希占 4..11、
第 12 位才是空格，于是把提示行 `    kite publish --push --rebase` 也遮成
`<hash>lish --push --rebase`。**遮罩把不该遮的东西遮掉，是最难发现的一种测试通过**（铁律 #239）。

#### 四、量出来的数字

| | S69 | S70 |
|---|---|---|
| api-cover 作答 / 未搬 / 差异 | 66 / 0 / 0 | **66 / 0 / 0** |
| `cargo test --workspace` | 573 | **574**（382 + 3 + 2 + 29 + 156 + 2） |
| `kite-cli --bins` | 381 | **382** |
| Rust 文件 / 行 / 测试属性 | 116 / 57,627 / 574+16 | **117 / 57,998 / 575+16** |
| Go 测试文件 / 行 / `func Test` | 136 / 40,818 / 871 | **137 / 41,245 / 877** |
| release `kite.exe` | 49,585,152 | **49,616,896** |
| `go test ./internal/serve/ -run TestTheRustApi` | ok 462.228s | **ok 490.485s** |
| `go test ./internal/cli/` | 除 D344 外全绿 | **除 D344 外全绿（98.885s）** |
| 新对拍 | — | publish 7 条（**ok 60.553s**） |
| clippy / fmt | 干净 | 干净 |

#### 五、没做到的

- CLI 还剩 8 条：`apps`、`auth`、`completion`、`github`、`help`、`import`、`openapi`、`ping`。
- GPS 剥离（`internal/render/img`，1,605 行）仍未搬。
- `TestTheRustApiIsServedByAChildProcess` 红着，等 `--impl` 退役（D344）。

#### 六、验证

```
cd D:\aaa\git\github\kite\rust; $env:CARGO_TARGET_DIR='D:\aaa\tmp\s69-rust'
$env:KITE_VERSION='0.1.7'
cargo build -p kite-cli --release

cd D:\aaa\git\github\kite
$env:KITE_GO_BIN='D:\aaa\tmp\kite-go-s69.exe'
$env:KITE_RUST_BIN='D:\aaa\tmp\s69-rust\release\kite.exe'
go test ./internal/cli/ -run TestTheRustPublish     # ok 60.553s
go test ./internal/cli/                            # 只剩 D344

# serve 对拍要用两支 dev 二进制（stamped 的 version 不同）
cd rust; Remove-Item Env:KITE_VERSION; $env:CARGO_TARGET_DIR='D:\aaa\tmp\s69-rust-dev'
cargo build -p kite-cli --release
cd ..; $env:KITE_RUST_BIN='D:\aaa\tmp\s69-rust-dev\release\kite.exe'
$env:KITE_GO_BIN='D:\aaa\tmp\kite-go-s68b.exe'
go test ./internal/serve/ -run TestTheRustApi -count=1    # ok 490.485s
```

**`cargo test` 会覆盖 stamped 二进制。** 用同一个 `CARGO_TARGET_DIR` 跑 `cargo test` 或
不带 `KITE_VERSION` 的 `cargo build`，`release/kite.exe` 就变成 `dev`，而 Go 那一支仍是
`0.1.7`——于是 `TestParity/version`、`wrapper`、`init` 那几条全红，看起来像回归。本机踩过一次，
`init_pin_parity_test.go` 报"the report does not name the pinned release"就是这个。
标了版本目录与测试目录要分开（`s69-rust` 与 `s69-rust-dev`）。

---
### 5.66 S71：六条命令补上，而"还缺 8 条"这个账本身是错的

S70 收尾时记下的是"CLI 还缺 8 条：`apps`、`auth`、`completion`、`github`、
`help`、`import`、`openapi`、`ping`"。这一轮把其中七条做完了（`apps` 算一条，
它有两个子命令），而在做的过程中发现**这个账记错了**。

错的地方不是数字，是**数的东西**：

```
$ kite --help                      go 21 / rust 20
$ kite theme --help   go: add list new pack remove use verify   rust: new pack list use remove
$ kite plugin --help  go: add disable enable list new pack remove verify
                      rust: new pack list enable disable
$ kite serve --help   go: --addr --admin --cache --cache-query --drafts --impl --live-reload
                          --open --pprof --rust-bin --watch --write
                      rust: --addr --watch --live-reload --write --drafts --admin --open
```

**"8 条"是顶层子命令的数，不是能用的命令的数。** 真实的缺口是：

| 面 | Go | Rust | 缺 |
|---|---:|---:|---|
| 顶层命令 | 21 | 20 | `import` |
| `theme` 子命令 | 7 | 5 | `add`、`verify` |
| `plugin` 子命令 | 6 | 4 | `add`、`remove`、`verify` |
| `serve` 旗标 | 12 | 7 | `--cache`、`--cache-query`、`--pprof` |

（`--impl`/`--rust-bin` 是 Go 专有的交接旗标，方向是 Go→Rust，删 Go 时一起走。）

这一轮的七条命令，落在七个新文件里：

| 命令 | 文件 | 行 | 新依赖 |
|---|---|---:|---|
| `ping` | `ping.rs` | 664 | —（`ureq` 已有） |
| `openapi` | `openapicmd.rs` | 177 | — |
| `auth` | `authcmd.rs` | 282 | — |
| `github` | `githubcmd.rs` | 219 | — |
| `help` | `helpcmd.rs` | 70 | — |
| `completion` | `completioncmd.rs` | 65 | `clap_complete 4.6.12` |
| `apps search`/`outdated` | `appscmd.rs` | 359 | — |

`cargo test --workspace`：**574 → 595**。`go test -run Parity ./internal/cli/`：
3 个测试 → **9 个，35 个 PASS 行，8.337s，全绿**。

---

#### 一、`ping`：XML-RPC 的请求体，三个读者

`internal/publish/ping` 169 行 + `ping_cmd.go` 83 行。两件事：写一个 XML-RPC
调用、读它的答复。

**第一版的 bug 是单测抓不到的那一类。** 我把每个 `<param>` 各套了一个
`<params>`：

```
我的  <params><param>…</param></params><params><param>…</param></params>…
Go    <params><param>…</param><param>…</param><param>…</param></params>
```

单测绿了——我断言的是"`<string>` 出现两次"，而重复的 `<params>` 恰好也是两个
字符串。**断言的是我想到的形状，不是线上的形状。**

抓到它的是本地一台 `HttpListener`：让 Go 和 Rust 各发一次，两具请求体并排看。
修完之后，除 `User-Agent` 里的版本号（dev 对 0.1.7），**逐字节相同**。

读答复那半边同样：第一版没查根元素名，于是 `<html>404</html>` 变成"答复里没有
result"。Go 的 `xml.Decode` 按根名匹配，名字不对就是 "not an XML-RPC response"。
补上根名检查之后 `an_answer_that_is_not_xml_is_refused_whole` 才绿。

**铁律 #241**：XML 里"重复的容器"和"重复的内容"只差一个字节的位置。按自己写的
形状断言的单测永远发现不了；要么用真实解析器读回来，要么让两个实现对着同一台
监听器各发一次。

---

#### 二、`openapi`：`MarshalIndent` 不是"美观打印"，是"只加空白"

`GET /api/v1/openapi.json` 答**紧凑** JSON（`json.Marshal`），`kite openapi` 打
**缩进** JSON（`json.MarshalIndent`）。Rust 侧只有前者（asset 嵌在二进制里，
`openapi.rs::body()` 与 HTTP 共用）。

省事的写法是 `to_string_pretty(from_str(asset))`。**它会过测试，但它是错的**：
`serde_json::Value` 是 `BTreeMap`，往返一趟所有对象按 key 排序；Go 是**结构体按
声明顺序、map 按排序**，同一份文档里两种顺序都有。排序后的文档对任何 JSON 解析器
**语义等价**——所以"语义相等"的测试会绿，逐字节的会红。

所以不往返，**只加空白**：Walk 一遍已经正确的字节，在 Go 加空白的位置加空白，
令牌顺序原样保留。这样 `indent(marshal(x))` ≡ `MarshalIndent(Marshal(x))`，
不需要理解任何类型。

第一版还有差，在 `}` 的处理上：我用"前一个字符是不是 `{`"判断该不该换行，而正确
的问题是"这个容器**开在当前行**吗"。改成 `opened_empty` 标志位后，**7,327 行 /
336,826 字节逐字节相同**，只有版本那一行不同（dev 对 0.1.7）。

**铁律 #242**："语义相等"是最容易过的测试，也是最容易骗人的。文档的字节里有
声明顺序，那是作者的选择；往返一趟丢了，而丢掉的顺序不会让任何解析器报错。

---

#### 三、`auth`：账号文件是两边的共同财产

`auth.rs` 早就搬完了（argon2id、session、`Source`），这一轮只加命令行门面：
`status`、`set-password`、`remove`。

做完第一件事不是比对输出，是**双向可读**——同一个文件，两个实现：

```
rust 写 → go 读    ✓ user admin / from .kite/secrets/account.json
go 写 → rust 读    ✓ user admin / from .kite/secrets/account.json
```

`remove` 这一处两边**不一样，而不一样是对的**：`auth::remove`（服务器用）是幂等的
（文件不在 = 已经是想要的状态）；命令行的 `Remove` 是**拒绝**的（"there is no
stored account to remove"）。所以没有改 `auth::remove`，而是在门面里先看文件在不在。

**铁律 #243**：同一个函数、两个门（人和进程），可以对"空"有两种看法。幂等与拒绝
的差别是调用者要什么，不是实现想什么。

`set-password` 的交互式那一条写了 Windows 的 `GetConsoleMode`/`SetConsoleMode`/
`ReadConsoleW`：`ENABLE_ECHO_INPUT` 关掉、`ReadConsoleW` 读、`Drop` 里无条件恢复。
**`Drop` 而不是每条返回路径上手写恢复**——panic 也会让 `Drop` 跑，而一次 panic 里
留一个看不见的终端，是这次改动能造成的最坏结果。

---

#### 四、JSON 里的 `&`：一个出口漏了一件事，所有命令一起错

`kite github -j`：Go 写 `\u0026`，Rust 写 `&`。Go 的 `encoding/json` **默认转义
`<`、`>`、`&`**（为了能直接嵌进 HTML），`serde_json` 不转义。Rust 侧早就有
`wire::go_escape` 知道这件事——但只用在 HTTP 层，而 `indexcmd::write_json` 是所有
命令行 JSON 的出口。

于是**任何带 `&` 的 URL 都会错**，`github` 的 `new_token_url` 恰好带五个。修在出口：

```rust
text = String::from_utf8(crate::wire::go_escape(text.as_bytes())?)?;
```

**铁律 #244**：一个出口函数做过的事，第二个出口函数没做，就是全局的洞。这次是
`&`；下次可能是 `\u003c`，或者数字格式。`write_json` 是唯一出口，所以也必须是
唯一的修补点。

同一处的第二个表现：`github disconnect -j`。我的实现自己拼了一个 state，而 Go 是
**删完文件再调 `GitHub()` 读回来**。没有 token 时两者一样，有 token 时不一样。
改成读回来之后逐字节相同——**和 S69 的"答案是锁的读回"是同一个道理。**

---

#### 五、`help` 与 `completion`：文案可以不一样，退出码不可以

这一轮唯一没有做到逐字节的两条。原因具体：

- cobra 的根帮助有 `Available Commands:` / `Use "kite [command] --help"`；
  clap 是 `Commands:` / `Options:`，且 `-h` 与 `--help` 的说明文字不同。
- cobra 的 bash 补全 426 行，clap 736 行，两者补全同样的命令。

要逐字节，就得在 clap 旁边**再写一个 cobra 模板渲染器**——一份代码两处维护，
服务的是一个即将被删掉的参考实现。D349 因此记下：**帮助与补全比"行为"，不比"文案"。**

但"行为"是具体的：

- `help build`：退出码 0，答案在 **stdout**，首行是那条命令的摘要。`build` 与
  `doctor` 的摘要已经是 Go 那句，所以进 `alignedHelp` 名单——**一旦漂移就失败**。
- `help nope`：**退出码 0，句子和帮助都写 stderr**。第一版我把句子写 stderr、
  帮助写 stdout，测试立刻红。Go 把两者写**同一条流**：脚本读 stdout 找答案时
  不该收到一份它没要的文档。
- `completion` 无参：退出码 0 + 列出四个 shell。
- `completion bogus`：**退出码 0**，不是错误。第一版用 clap 子命令，于是它是
  `unrecognized subcommand` + 退出码 2。改成"可选字符串参数 + 自己查表"才对——
  因为 Go 那边不是一个错误，是一个问题。

**铁律 #245**：框架的**文案**不一样可以接受，框架的**退出码**不一样不可以。
前者是人读的差异，后者是脚本的行为。

---

#### 六、`apps`：Go 的 nil slice 是 `null`，而 Rust 的 `Vec` 不认

`apps search`/`outdated` 读网络上一份签名 JSON。底层（`Index`、`Client`、`sign`、
`install`）早就搬完，缺的是命令。

第一次对拍，测试里手工造了一份索引并签名——这是第一次**由 Go 的类型序列化出来、
再由 Rust 的类型反序列化**的字节：

```
kite: the index … could not be read: … invalid type: null, expected a sequence
      at line 1 column 324
```

Go 的 `Release.Loads []string`、`Hooks []string`、`Archive.URLs []string`、
`App.Versions []*Release` **都没有 `omitempty`**，所以没填这些字段的结构体 marshal
出来是 `null`；Rust 的 `Vec<T>` 读 `null` 直接报错。

**真实发布的索引永远填了这些字段**，线上从没出过问题——但"只有真实数据才满足的
契约"是脆的。给四个字段加 `deserialize_with = "nulls_as_empty"`。

**铁律 #246**：Go 的 nil slice 是 `null` 不是 `[]`。一个机器生成、机器读取的格式，
必须两边都能由空值生成。测试里手造数据不是作弊——真实索引太重，而且恰好绕开了
这条差异。

同一轮还照出三处**读源码才发现的**文案差异（不是猜的）：

- 官方包**不加**备注，社区包加 `community`（我原来给官方加 `(official)`）。
- 空结果句是 `nothing in the index matches`。
- delisted 的包在 `search` 里**跳过**（它的版本还在索引里，是给 `outdated` 用的）。

---

#### 七、留下的账

1. **`import`**：最后一条顶层命令，也是**唯一一条会写内容文件的迁移器**。要
   `internal/importer/hexo` 整个搬（`front.go` 159 + `hexo.go` 623 = **782 行**：
   front matter、permalink 映射、资源目录、别名、无时区日期的读法）。它的对拍
   不能只比 stdout，要比**迁移之后的整个项目树**（S66 是目录级字节对比）。
2. **`theme add`/`verify`、`plugin add`/`remove`/`verify`**：要的是 `apps::install`
   那条写入路径的第二个门，和 `auth remove` 同类——**一个函数、两个门，而人那个门
   要的话更多**（`--force`、`--yes`、变更确认）。
3. **`serve --cache`/`--cache-query`/`--pprof`**：`--cache` 是 S71 那个 QPS 对比
   里 Go 侧公平比较的前提（Go 默认每请求重渲染），所以它不只是一个旗标。

---

#### 八、本轮的数字

| 项 | 数 | 怎么得到的 |
|---|---:|---|
| Rust 单测 | **595** | `cargo test --workspace`（403+3+2+29+156+2） |
| 上一轮 | 574 | S70 |
| Rust 源文件 | **124** | `kite-cli` 95 + `kite-site` 20 + `kite-index` 7 + `kite-core` 2 |
| Rust 行 | **60,139** | 46,448 + 11,696 + 1,834 + 161 |
| Rust 测试属性 | **580 + 16** | `#[test]` 391+158+29+2，`#[tokio::test]` 16 |
| Go 非测试 | **152 / 41,133** | `internal/` + `cmd/` |
| Go 测试 | **143 / 42,172 / 891** | 文件 / 行 / `func Test` |
| parity 测试 | **9 个 / 35 PASS 行 / 8.337s** | `go test -run Parity -v ./internal/cli/` |
| release 二进制 | **49,945,088** | `kite.exe`（S70 是 49,616,896） |
| 新增对拍代码 | **927 行** | 六个新 `*_parity_test.go` |

`clippy -D warnings` 干净，`fmt --check` 干净。

---

### 5.67 S73：镜像是第一台"外来用户"，它一启动就暴露了 `--addr` 的两种拼法

用户的要求是**只用 Rust 版本的镜像**：构建阶段 `alpine:latest`，运行阶段
`busybox:musl`，通过 GitHub Actions 发到 GitHub 上。

本机没有 Docker、Docker Hub 不可达（代理也连不上），所以这轮**不能本地构建或运行
镜像**。能做的是两件事：把 Dockerfile 写到不需要本地验证也站得住，以及在本地把
镜像**会踩到的每一个运行时前提**逐条实测。

#### 一、`--addr`：一个会让镜像启动即死的差异

`docker/entrypoint.sh` 一直是这一行：

```
exec kite serve --admin --write --addr "0.0.0.0:$port" "$@"
```

这是 Go 的拼法（`host:port` 一个字符串），也是 `docs/reference.md` 对用户公开的
拼法。Rust 的 `--addr` 一直是**裸主机名**，端口走 `--port`。实测：

```
$ kite serve --addr 0.0.0.0:1891          # rust
kite: 不知道这样的主机。(os error 11001)     # 把整个 "0.0.0.0:1891" 当主机名解析
$ kite serve --addr 0.0.0.0:1892          # go
time=... level=INFO msg=listening addr=http://[::]:1892      GET / -> 200
```

用这个镜像做出来的容器会是「启动 → 退出 → 重启」的死循环。这个分歧在
`LLM_HANDOFF.md` 里记过两次（#109、#197），一直被当成"两种写法，各用各的"；
**当 Go 退场、文档和 entrypoint 都用 Go 拼法时，它就不是分歧了，是 bug。**

修法：Rust 接受两种拼法，`--addr host:port` 里的端口压过 `--port`（正是 Go 的
`resolveAddr` 语义：`--addr` 非空就原样返回，根本不看 `--port`）。四种拼法实测：

```
--addr 0.0.0.0:1893            -> serving http://localhost:1893     GET / 200
--addr 127.0.0.1:1894          -> serving http://127.0.0.1:1894     GET / 200
--addr 0.0.0.0 --port 1895     -> 正确拒绝（非 loopback + 无账号 + 无 --write）
--addr 127.0.0.1:1896 --port 1897 -> 监听 1896（addr 里的端口胜出）
```

#### 二、修这个 bug 时踩出更坏的：9 分钟的挂起

第一版解析器把"没有端口"和"有冒号但端口非法"混成一个 `None`，于是
`--addr 127.0.0.1:http` 落进"裸主机"分支 —— 整个字符串被送去 DNS 解析，**进程挂起
9 分钟**（parity 测试的 10 分钟超时就是这样炸的）。一个 `Option` 表示两种含义的代价。
改三态枚举：

```rust
enum Spelled { Both { host: String, port: u16 }, Host, Broken }
```

`Broken` 在任何解析器被问到之前就报错，实测 0 秒：

```
$ kite serve --addr 127.0.0.1:http
kite: serve: invalid --addr "127.0.0.1:http": a colon with no port after it;
      write `--addr host:port`, or `--addr host --port 1717
```

顺带量到 Go 的真行为（不是猜的，写了个 probe 跑 `net.SplitHostPort`）：它**不校验
端口内容**——`127.0.0.1:http` 返回 `err=nil`，然后 `net.Listen` 把 `http` 当**服务名**
解析成 80，报的是 `listen tcp 127.0.0.1:80: bind: ...`，**不是关于 flag 的错误**。
所以两边都拒绝，但说的不是同一句话；测试只断言"都拒绝"，差异写在注释里。

#### 三、镜像：运行阶段为什么自己编一个 git

`busybox:musl` 没有包管理器、没有 git，而 `kite` 有**三处** shell 出去调 git
（`build.rs:1006`、`init.rs:409`、`publish/connect.rs:811` via `git.rs:71`）。所以
`Dockerfile` 有一个独立阶段从源码编**静态** git（`NO_OPENSSL=1 NO_CURL=1 NO_EXPAT=1`，
`LDFLAGS=-static`），只把那个二进制搬进运行阶段。

运行阶段其余的东西都从 build 阶段搬：`/usr/share/zoneinfo`（tzdata）、
`/etc/ssl/certs/ca-certificates.crt`（publish 走 https）。`/etc/passwd` 直接写
（busybox 没有 `apk add`）。

**关键取舍**：build 阶段**故意不**用 `--platform=$BUILDPLATFORM`。musl 交叉编译需要
`aarch64-linux-musl-gcc`，Alpine 的 `build-base` 没有；为绕开 QEMU 而拉一整套交叉
工具链是更差的交易。让目标平台自己的 rustc 在 buildx 模拟下原生编译，
`zstd-sys`/`turso_core` 的 C 代码就会和链接它的是同一个 `cc`，也就不需要 `--target`。

#### 四、本机能验证到哪一步（边界）

- **C 依赖确实能在 musl 目标下编过**：`cargo build --release --locked -p kite-cli
  --target x86_64-unknown-linux-musl` 编完了 brotli/zstd/tantivy/turso/kite-index 全部
  crate，**只在最后链接失败**，原因是 Windows 上 mingw 的 `ld` 不认识 Linux 的
  `--eh-frame-hdr`。Alpine 上 `cc` 就是 musl-gcc，这一步不会发生。**这只能证明"能编"，
  不能证明"镜像能跑"。**
- **镜像里的每条命令面都实测存在**：`init --yes --workflow=false`（干净目录 exit 0）、
  `serve --admin --write --addr 0.0.0.0:1717`（`/` 200、`/admin/` 200 的 setup 页）、
  `version`、`--addr host:port` 四种拼法。
- **不能验证的**：镜像 build 本身、`busybox:musl` tag 是否存在（Docker Hub 不可达，
  按用户指定使用）、arm64 在 QEMU 下的耗时。

镜像**只发 GitHub 制品库**（`ghcr.io/<owner>/kite`），没有第二个仓库：
`GITHUB_TOKEN` 本来就能推，Packages 页签直接就有，不需要任何 secret，
也没有一处需要保持同步。

最终验证只能靠 GitHub Actions。`pull_request` 上**不推送**，改为 `load: true` 单平台 +
两个冒烟步骤（`version` 和 `git --version`），把"能编"和"能跑"分开断言；
`push`/`workflow_dispatch` 才双平台推送。

#### 五、顺带修掉一个已提交的 CI 破损

`ci.yml` 第 116 行是 `name: Modules tidy    runs-on: ubuntu-24.04` —— 两个键挤在一行，
**整个工作流 YAML 解析失败**。它已经在 `bd8b794` 里，也就是 origin 上的 CI 一直是坏的：

```
$ python -c "import yaml; yaml.safe_load(open('.github/workflows/ci.yml'))"
yaml.parser.ParserError: mapping values are not allowed here, line 116 column 34
```

拆成两行后三个工作流全部可解析。这个破损是 S68 带进来的，**没有任何检查拦住它**——
README 里"CI 会跑"的承诺在一个解析不了的文件上是空的。

#### 六、e2e：并行红、串行全绿 —— 是机器，不是产品

```
$ KITE_BIN=s73-stamped playwright test            -> 12 passed, 9 failed
$ KITE_BIN=s73-stamped playwright test --workers=4 -> 13 passed, 8 failed
$ KITE_BIN=s73-stamped playwright test --workers=1 -> 21 passed (3.2m)
```

**用上一轮那个已知绿的旧二进制（`s72-rust`）并行跑，同样 7 个红**，所以不是本轮
改动造成的。单跑任意一个绿，串行全绿。失败全是 `expect(locator).toBeVisible()` 撞
10s 超时——这台机器同时跑着 OBS 录制、v2rayN、AweSun、两个 Pi Desktop，每个 e2e 站点
都要 `rebuilt 46 file(s)`，13 个并发把 CPU 抢到超时。

**没有改测试的并发设置**：`fullyParallel: true` 是仓库的决定，CI 的 runner 不是这台
满载的桌面。这一条如实记下来，而不是把 `--workers=1` 写进配置让本机变绿。

#### 七、数字（本轮跑的）

| | 值 | 出处 |
|---|---|---|
| `cargo test --workspace` | **598**（406+3+2+29+156+2） | S71 是 595，+3 |
| Rust 源码 | **124 / 60,297** | 60,139 → +158（`serve.rs` 801→826 + 5 条单测） |
| Rust 单测 | **583 `#[test]` + 16 tokio** | 580+16 → +3；`kite-cli` 那列 394→397 |
| Go 非测试 | **152 / 41,133** | 未动 |
| Go 测试 | **144 / 42,510 / 894** | 143/42,172/891 → +1 文件 +338 行 +3 测试 |
| parity（cli） | **26 PASS / 1 FAIL** | 唯一红是 D344 `TestTheRustApiIsServedByAChildProcess` |
| 新增对拍 | **3 个测试 / 338 行** | `serve_address_parity_test.go` |
| stamped release | **49,957,888** | `0.1.7/72b2a3f/2026-12-01`，仅差 toolchain 名 |
| e2e 串行 | **21 passed / 3.2m** | `--workers=1` |
| Dockerfile | **4 阶段 / 93 条指令** | admin / build / gitsrc / 运行 |

`clippy -D warnings` 干净，`fmt --check` 干净。

#### 八、留下的账

1. **镜像能不能跑，只能等 CI**。本地没有 Docker，这一条无解。
2. **`busybox:musl` tag 未经在线验证** —— 按用户指定；不存在的话 CI 会在第一条
   `FROM` 就失败，报错很直接。
3. `--addr` 的 Rust 侧现在是**单向超集**（Go 拒绝裸 host，Rust 接受）。方向对：
   没有一条 Go 命令行会被 Rust 拒绝。测试里三种情况分开断言，没有伪装成 parity。
4. 旧 `Dockerfile`（Go 版）已删除，`docker.yml` 改成 Rust + `rust` 分支、只推 ghcr，
   删掉了并存的 `rust-image.yml` —— 按"只要 Rust 版本"，一个 Dockerfile、一个镜像工作流。
5. `docs/reference.md` 的 `--addr 0.0.0.0:1717` 现在对 Rust 也成立，文档不用改。

#### 九、铁律

- **#247**：一个 `Option` 表示两种含义时，"没有"和"非法"会走同一条路——把一个无法
  解析的地址当成主机名送进 DNS，代价是 9 分钟挂起而不是一行错误。
- **#248**：两套拼法并存不是"各用各的"，是**迟早会撞**。判据不是"两种都写过文档"，
  而是"哪一个是文档和脚本实际在用的那个"——Go 退场后，答案只剩一个。
- **#249**：`SplitHostPort` 成功不等于端口合法。Go 的 `http` 是**服务名**，会被解析成
  80；"双方都拒绝了"和"双方说了同样的话"是两回事，不能混着断言。
- **#250**：CI 工作流本身没有任何东西在检查它能不能被解析。一个 YAML 语法错误可以让
  "CI 会跑"这句话沉默地失效几个月。
- **#251**：e2e 并行红、串行绿时，先换一个已知绿的旧二进制对比——它把"产品变了"和
  "机器忙了"分开，而这正是上一轮那个二进制存在的意义。

---


## 5.42 S90：CNB 编译镜像，e2e 在镜像里跑，纯 Rust（D356–D372）

用户的要求是四个词：“镜像 CNB 编译 / 不要空跑 / e2e 也要 / 纯 rust”。
落到这一轮就是四件事，每一件都有一个“不做会怎样”的具体后果。

**一、镜像能用 Debian 编出来，而且 Debian 是唯一的选择。**
旧的 Dockerfile 是 Alpine + 静态 git + busybox 运行时。但 web/e2e 那套 Playwright
套件必须在镜像里跑（理由见下），而 Linux 版 Chromium 是 glibc 的：在 Alpine 上跑要
`gcompat` 加整套 glibc 依赖，等于在**被测物底下垫一层翻译层**。所以构建与运行都换成
`debian:bookworm-slim`，git 用发行版的那个（D372）。从源码静态编 git 的那个阶段最终
没留在文件里——它不参与构建，而一段不参与构建的配方会腐。留下来的只是那四个不多见的
事实（`zlib-static`、`NO_REGEX=NeedsStartEnd`、`-std=gnu17`、以及 gcc 15 的 C23 把
`thread_local` 变成关键字而 git 2.47.1 拿它当结构体名），已经记在 D372 里。

**二、e2e 在 `--target e2e` 里跑，不是节点上的一步。**
旧流水线是编完镜像再 `docker run -v $PWD:/src` 跑套件——测的是工作树里的文件。
现在 `--target e2e` 与最终镜像**共用每一层**，`KITE_BIN` 指向刚编出来的二进制，
所以浏览器驱动的字节就是镜像要发的字节（D364）。套件 21 条，四个 spec 之外的
都会被跑到。

**三、浏览器装得上，而且两个架构都装得上。**
这是这一轮唯一真正卡过的地方，三份实测写成了 D361/D362/D363：Playwright 自己的 CDN
37 KB/s；它的国内镜像有 `linux64/` 但没有 `linux-arm64/`；同一个浏览器的 Google 桶
被镜像在 `cdn.npmmirror.com/binaries/chrome-for-testing/`，两个架构都有、字节数逐一相同。
于是 `docker/browsers.sh` 读 `playwright install --dry-run`（不下载）拿到「装到哪」和
「从哪下」，只把 origin 换掉，装完再问一次 Playwright 并断言每个目录都被填过。
两个标记文件都写，“下载成功”变成“浏览器能跑”的那一步是可执行文件真的答了 `--version`。

**四、每个构建参数都真的传下去。**
`docker/build-check.py` 与 `docker/cnb-check.py` 就是这么来的：前者断言每个 stage 声明
它读的每个变量（漏一个就是静默退回官方主机，然后四十分钟），后者断言两条架构的 job
**步骤完全相同**（一条少一步就是绿的但什么都没测）。两个都在 `browsers-test.sh` 旁边
变成一个不需要 Docker 的阶段，在传输层之前跑完。

写的时候抓到的真错（不是猜的，都是跑出来的）：

- `source.crates-io` 的 replacement 不写 `sparse+` 时，cargo 当它是 git 索引，
  12 秒后报 `got 404; class=Net (12)`，不提 URL 也不提协议（D358）。
- `.cnb.yml` 的冒烟步骤原本写着 `--addr 127.0.0.1:1717`，在本机旧二进制上被读成
  `[127.0.0.1:1717]:1717`；两段式不会歧义，而且 entrypoint 用的就是它（D371）。
- 同一处本来写着 `docker run "$IMAGE" git --version`，而 entrypoint 对不认识的命令
  会在 `/data` 里建站。问一次 git 版本不该留下一个站点（D371）。
- `browsers-test.sh` 第一版断言“ffmpeg 不该被装”，**这个断言是错的**：Playwright 对
  每个有 `browserName` 的浏览器都会顺带装 ffmpeg（`resolveBrowsers`），而它是 2 MB。
  脚本不把自己的真相源猜第二遍。

还没做、留给下一轮的（§7 有编号）：真机上的首次 CNB 构建、arm64 的 `CHROME` 在
`--version` 那一步的实测、`docker-compose.yaml` 还指着 `ghcr.io` 而 CNB 发的是自己的
registry（两处 `:latest` 会各自漂移，和 D355 同一类问题）。

### 落盘之前真跑过的两件事

除了上面三份检查，这两件事是在本机真跑的，因为它们能真跑：

1. **一份完整的 release 构建**：空 `CARGO_HOME` + `sparse+` rsproxy + 干净 target 目录 +
   真源码树，`cargo build --release --locked -p kite-cli`，**5m23s 成功**，
   `kite version` 打出构建参数里的 `v0.1.12-124-gd2443a1 (d2443a1, 2026-12-03...)`。
   这证明 Dockerfile 的 Rust 段（除了 Debian 本身）是对的：锁文件没有动、镜像源能用、
   `zstd-sys`/`turso_core` 的 C 能编。
2. **`clang-sys` 的陷阱**：依赖树里 `turso_sdk_kit → bindgen → clang-sys`，而 `clang-sys`
   的 build script 找不到 libclang 时会 panic，报错点名 `LIBCLANG_PATH`，看起来像
   “这个镜像少装了一个包”。**不是。** `bindgen` 的默认 feature 里有 `runtime`，
   它映射到 `clang-sys/runtime`，于是 clang-sys 用 `libloading` 在**运行时**加载，
   构建期不链接。两边都实测了：`bindgen = "0.69.5"` 在一台**没有任何 libclang**、
   `llvm-config` 也不在 PATH 上的机器上能编完（只打一句 warning）；
   换成 `default-features = false` 就在同一个构建脚本里 panic。本仓库的真实依赖图
   实测带着 `runtime`（`cargo tree -e features -i clang-sys`），所以那条 warning 是预期的。
   这一段写进了 Dockerfile 里 `rustup` 那一层旁边，因为下一个看见 warning 的人会
   想装 LLVM。
3. **冒烟那三条断言**，对刚编出来的二进制：`/api/v1/site` 200 且含 `"store":"file"`、
   `/admin/` 含 `<div id="root">`、`/` 200。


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
| D7 | 11-24 | **help / usage 不算契约**，parity 只比 stdout + stderr + 退出码 | cobra 与 clap 的排版不可能逐字节一致，硬对齐等于手写一个 cobra |
| D8 | 11-24 | HTTP 框架定 **axum 0.8.9** | 已在本机 cache 里，与 tokio/hyper 同一生态 |
| D9 | 11-24 | read model 用 **turso 0.9.0-pre.6**，不用 rusqlite | 纯 Rust、无 C 依赖；实测能读写 Go 生成的 WAL 库，SQL 面也够用（RETRO S2） |
| D10 | 11-24 | turso 版本**精确锁定**（`="0.9.0-pre.6"`），且只在一个模块里出现 | 它是 pre-release，`limbo`→`turso` 已经改过一次名；换回 rusqlite 应该是改一个文件 |
| D11 | 11-24 | **Rust 侧用 Rust 的写法，不逐行翻译 Go**（见铁律 #15） | 逐行翻译会把 Go 的缺陷和形状一起搬过来，还会让后面每一步都多一次重写 |
| D12 | 11-24 | 以后的 DTO **从 spec 生成**（TS/OpenAPI → Rust 类型），不从 Go 结构体手抄 | 手抄 270 个字段必有遗漏，且遗漏不会报错；生成器至少会在 spec 变动时重跑 |
| D13 | 11-24 | admin 的验收标准 = **浏览器能观测到的字节**（状态码/重定向/缓存头/正文） | 用户的标准是“UI 一样就行”；内部重写自由，反射面必须一样 |
| D14 | 11-24 | “这台机器没有 Node”不是拒绝构建 admin 的理由：假 dist + 两个二进制就够了 | 真 admin 需要 pnpm；不拥有它就不能等它才能对拍 |
| D15 | 11-24 | `--impl=rust` 换的是**整份 API**，不是端点级混编（没有任何“一部分走 Go 一部分走 Rust”） | 半个 API 会从两处读同一个项目，调用方看不出自己拿到的是哪一份；开关是一刀切，才可能逐字节对拍 |
| D16 | 11-24 | 子实现的端口**由子实现自己报**（打印 `serving http://…`），不在两边约定固定端口 | 约定端口 = 两个进程同时跑就撞；操作系统给的端口是唯一没人占的 |
| D17 | 11-24 | 子进程靠 **stdin EOF** 退出（`--exit-with-stdin`） | Windows 没有信号、`CommandContext` 只杀直接子进程；管道关闭是两个平台都成立的死亡通知 |
| D18 | 11-24 | **read model 先于端点**：端点先搬的路走不通，因为每条路由都挂在整项目快照 `View` 上 | 连 `wordcount` 都要整条渲染链；先做 `kite-site dump` 把“项目是什么”变成可对拍的契约，再谈 `/api/v1/site` |
| D19 | 11-24 | 对拍的顺序是**值 → 行为**：先比“解析/归一化之后是什么”，再比“拿它做了什么”（S9 是 config 的值，S7 之前是索引的行） | 值的差异能落在一行 diff 上；行为差异要跑一整个站点才知道。同一个理由也适用于浮点（只打 `f*`）和 schema（不进 v1） |
| D20 | 11-24 | dump 里**映射与 taxonomy 一律按名排序**，时间一律是 **Unix 秒**，正文只比**字节长度** | 映射没有顺序：文件里写的次序是排版，不是值；同一个映射换个写法就应当是同一条 diff。时间只比瞬间，格式化的字符串是各自的排版。正文本身留给下一步（渲染），今天比它等于提前搬渲染器 |
| D21 | 11-24 | Rust 读**同一份** `.kite/cache/index.db`，但**惰性打开**：启动时不存在不是错，每个请求一条新连接 | 索引器还是 Go，库可能在服务器跑起来之后才被创建；而“缓存了一个没有索引”的服务器会一直到重启前都说“没这篇文章”。每请求一条连接顺便让读看到索引器的最后一笔写 |
| D22 | 11-24 | 索引里的 **Unix 0 = 没有这个时间**，不是 1970 | `reader.fromUnix(0)` 返回零值 `time.Time`，而 `omitzero` 把它整格省掉；真 epoch 是另一个值。把 0 当 1970 会让界面上出现作者没写过的日期 |
| D23 | 11-24 | Rust 写 JSON 时**按 Go 的转义规则**再转一遍（`<` `>` `&` U+2028/9） | `encoding/json` 默认替 HTML 安全；`serde_json` 不。序列化之后按字节替换，是因为这三个字符在合法 JSON 里只可能出现在字符串里 |
| D24 | 11-24 | 单条 `GET` **不带 `excerpt`**，列表才带 | 不是偏心：Go 的单条投影来自 `Content.Summarize()`，它不填 Excerpt。两边形状必须同源，不能因为“库里明明有”就多发一格 |
| D25 | 11-24 | 游标里「没有时间」的值是**零值 `time.Time` 的 Unix**（`-62135596800`），不是 `0` | 游标携带的是排序**比较过的那个值**，不是时间的语义。`0` 是 DB 里的写法，`-62135596800` 是比较时的写法；换成 `0` 会让「第二页」和「第一页」的边界落在两处。对拍优先于好看（D19） |
| D26 | 11-24 | 请求参数的三种失败**形状不同**：未知参数 `invalid_request`+`field`；不认识的排序/状态/游标 → `unsupported_query`（无 `field`）；`count` 读不成布尔 = 没问 | 前两种是调用方的两类错（拼错 vs 值不合法），客户端需要靠形状区分“改名字”与“改值”。`count` 不是过滤器，它只是个“要不要多跑一条查询”的开关，猜错它不该让整页失败 |
| D27 | 11-24 | 列表对拍**连拒绝一起比**，且拒绝的正文必须是能说明问题的长度 | 只比 200 的话，搬一半的实现（把所有 400 都变成 500）也能绿；错误体是客户端唯一能据以纠正的信息 |
| D28 | 11-24 | `--write` 由**父进程下传**给子实现（`StartImpl` 多一个参数） | `writable` 是部署的决定，不是实现的属性；子实现不知道就会把可写站点说成只读，studio 据此把编辑器藏起来 |
| D29 | 11-24 | Rust 的 `/setup` 恒 `required:false`，同时 `kite serve` **拒绝非本机地址** | 无账号的 studio 只能给本机看；Go 对同一情况的答案是多开一个首跑窗口（容器场景）。拒绝比开窗更接近这个实现的真实能力：密码/会话都还没搬 |
| D30 | 11-24 | 路径参数**先 percent-decode 再交给 handler**，解码失败 = 这条路由不命中；错误正文也走 Go 的 JSON 转义 | 父进程反代把编码原样送下来，而 Go 的 handler 看到的是解码后的值；不解码会让带转义的 id 变成另一个 id。错误里引用的就是调用方发来的东西，不转义则两边正文在 `&`/`<` 上分叉 |
| D31 | 11-24 | `/site` 里两格在 Rust 恒空：`problems`（reconcile 在 Go 跑）、`latest`/`latest_url`/`container`（联网查 release 在 Go 跑） | 「说没有」优于「猜一个」：这两格要么要扫整个项目、要么要联网。Once 里它们的空值语义也是「没有」，所以今天不构成虚假 |
| D32 | 11-24 | `kite.lock` 的 `lockfileVersion > 1` → 当**没有 pin**（不报错） | Go 的 `lock.Read` 会拒，而 `/site` 把读到错当「没 pin」：这个答案关于站点，不该为一个可无的文件整个失败 |
| D33 | 11-24 | session key = `HMAC(secret, "kite auth v1/session key:<user>:<PHC 串>")`——把**密码哈希**也系进派生 | 服务端一张会话表都不存，改密码要能签出所有浏览器，只能让旧密钥自己失效。两边必须逐字节同构，否则 Go 签的 cookie 在 Rust 那边不认（S15 反证过） |
| D34 | 11-24 | `expires_at` 按**调用方本地时区**输出（为此引入 `chrono`）；内容时间戳仍是 UTC | Go 的 `time.Time` 就是本地，`omitzero` 只省零值；同一瞬间用 `Z` 写出来在屏幕上会显示成另一个钟点。不手算偏移：夏令时那一小时一定错 |
| D35 | 11-24 | 账号文件**形状不对 = 启动失败**，不是「当作没有账号」 | 说「开门」的那个服务器不能是因为读不懂「门」才说的；与 D29 同一条纪律的两面 |
| D36 | 11-24 | 明文 `KITE_ADMIN_PASSWORD` 下**两边的会话互不相认**（各自随机盐），`KITE_ADMIN_PASSWORD_HASH` 形态没这个问题 | 盐必须随机；要兼容就得共享一个固定盐，那是把安全换成方便。今天不痛（登录还没搬），搬完登录必须重评 |
| D37 | 11-25 | 不分页的列表也走同一个 `wire::List<T>`，用 `List::whole(items)` 造：`has_more` **恒出现**，`next_cursor` 省略 | Go 的 `List[T]` 就是泛型，`HasMore` 没有 `omitempty`。客户端不该为两种列表写两个读法；`/taxonomies`、`/content-types` 是声明出来的集合，本来也没有下一页 |
| D38 | 11-25 | `/taxonomies` 的 `terms` 是 **distinct slug 的个数**，不是行数 | 词的地址（slug）不是词的写法：`Go` 和 `go` 是一个词，词表里只画一行。反证过：去掉 `DISTINCT` 后 fixture 上 `tags` 从 2 变 6 |
| D39 | 11-25 | 字段 schema 的 dump 升到 **v2**，且 `min`/`max`/`step` 只打**存在性**（`f*`/`~`），不打数字 | 那个数字的文字是 Go `strconv.FormatFloat` 的；Rust 要么复习它就是比数字本身更重要，要么不比。存在性已足够钉住“这个字段有没有边界”，而 `default`（可能真是数字）走 `dumpAny` 全量 |
| D40 | 11-25 | 表单写进 `kite.yaml` 的字段 schema **先校验再收**（与 Go 同规则、比读取时更严） | 读取时静默忽略一个错字段，会在前端表现为“表单丢了一行”——那是最难查的一类问题。写的时候拒，错误就在手边 |
| D41 | 11-25 | Rust 只搬主题的**描述符**（`theme.yaml`），词包（packs/翻译）不搬 | 翻译只影响 label 文字；未翻译的 label 按主题原文答。搬词包需要主题 FS 的整套布局语义（R5），而 `/content-types` 不需要那里面的任何东西 |
| D42 | 11-25 | 内嵌默认主题用 `include_str!("../../../../themes/default/theme.yaml")`，**与 Go 的 `go:embed` 共用仓库那一份** | 两份 `theme.yaml` 就是两个契约；共一份时“无主题的站两边必同答”，而且改主题的人不会忘改第二处 |
| D43 | 11-25 | `Any` 的 `Serialize` 把整值浮点写成整数（`go_f64`，整值且在 2^53 内） | Go 的 `encoding/json` 把 `float64(1)` 写成 `1`，主题里的 `min: 1` 不能在 studio 里变成 `1.0`；刚刚 S17 对拍就红在这里 |
| D44 | 11-25 | 主题缺失/坏 manifest = **打开项目失败**，不回落默认 | 同 Go 的 `loadTheme`：一个站写了一个不存在的主题名，静默地换成默认主题就是“看着能开、实际不是你的站” |
| D45 | 11-25 | `Schema` 是 `Vec<Field>` 的别名 → schema 的读取方法挂在 **`pub trait Values for [Field]`** 上（Rust 不许给别名做 inherent impl，E0116） | 为了“类型别名也是 schema”就把 `Schema` 改成 newtype，会把 270 个字段的序列化形状、`serde` 行为和 dump 全缡进去；trait 是 Rust 对这一格的写法（铁律 #15）。代价：调用处必须 `use kite_site::schema::Values` |
| D46 | 11-25 | **`go_float_text` 与 `go_f64` 分开**：前者镜像 Go `%v`（0→`"0"`；`1e-4≤\|x\|<1e6` 十进制；其余 `e±NN`），只用于“数字当文本”；后者只用于 JSON 序列化 | 同一个 `float64` 在两个地方被 Go 写成两种文字：`encoding/json` 写 `1`，`fmt.Sprint` 写 `1e+06`。合成一个函数必定在一个方向上错，而错的那一边是一个主题设置值 |
| D47 | 11-25 | `/settings` 的 **ETag = 引号化的 `"sha256:<hex>"`**，摘要来自打开项目时对 `kite.yaml` 字节的 sha256（`Project.revision`） | 表单保存要带 `If-Match`，而 Go 的 `etag()` 就是把 `ConfigRevision` 加引号；不加引号是一个强验证器变成两个弱字串 |
| D48 | 11-25 | `Values::field`/`defaults`/`resolve` 必须**摊平 section**（走 `values_of`） | Go 的 `Schema.values()` 明确说“section 的字段就像 section 不在一样”：section 是表单里的小标题，不是值。不摊平则 section 里的字段一个都读不到，而两边 dump 依旧一样 |
| D49 | 11-25 | 项目**跟着文件走**，但只跟**两份**：`kite.yaml` 与它点名的 `theme.yaml`；比的是**字节的 sha256**，不是 mtime | ① 不搬 Go 的 watcher（那是 R3）：要的只是“一份答案只取决于某些字节”；② 比字节是因为同一时钟滴答内的保存也是保存，mtime 会漏；③ 只跟这两份是因为其余答案来自**实时查的索引库**（内容改动 Go 索引器写完就可见），而“任何文件变了就重算路由”属于站点渲染 |
| D50 | 11-25 | 一个词的**名字**是**用得最多的写法**，其余写法按用量降序进 `variants`（同量按字节序）；整张表按 `count` 降序、同量按名字 | `Go` 与 `go` 是同一个词，它的名字不能取决于“哪个字符码小”——那会让站的词表名字变成某个作者的输入习惯。而 `variants` 的顺序决定作者在界面上看到哪个备选在前 |
| D51 | 11-25 | 词的聚合 **`count` 数的是条目**（distinct `content_id`），不是 `terms` 表的行数 | 一篇写了 `[Go, GO]` 只算一篇；行数会把“作者试了几种写法”当成热度。D38 是同一个事实的分子，这里是分母 |
| D52 | 11-25 | `terms` 与 `contents` **共用 `contents::asked`**；拒绝用一个小枚举 `Refusal` 表达，再到调用处变成 `Response` | 同一套参数必须同一句拒绝，否则同一个错在两条路上会给出两个答案。而把 `Response`（128 字节）装进 `Err` 是拿每个调用处的栈去补一条错误路径——`Refusal` 自己知道怎么变成回答，“拒绝长什么样”仍然只有一处 |
| D53 | 11-25 | Rust 的 YAML 编辑器以 Go 探针的**字节输出**为验收基准（引号选择、块标量/flow 继承、行尾注释保留、相等即 no-op） | 保存后的文件是作者要 `git diff` 的东西，也是下一次读的输入；“看起来一样”不是契约，字节才是 |
| D54 | 11-25 | **手术式** YAML 编辑器**手写**，放 `kite-site::yaml`（库），不引第三方编辑 crate；同一算法服务 `kite.yaml` 与内容 front matter | 第三方 YAML 编辑器要么不管注释（解→重组就丢），要么自带一套风格偏好；而要的只是“把这一行改掉”。放库是因为 front matter 写路径（下一片）用的是同一份能力 |
| D55 | 11-25 | 排序发生在**解码边界**：`from_json`/`from_yaml`/`from_any` 生成 `Map` 时按 key 排序；菜单这类**结构形状**保持字段序 | 一份值只有一种写法，“同一个变更集总是同一份字节”才是可证的；而菜单链接的字段序是 Go `MenuEntry` 的结构序，不是字母序 |
| D56 | 11-25 | 相等按**解码值**判定（canonical 字符串）；`dirty()==false` 时 `bytes()` 原样返回原始字节 | “按两次保存不是一次编辑”：值没变就不该让文件的 mtime/摘要跳一格，也不该赌自己的发射器能把原文重建得一模一样 |
| D57 | 11-25 | **保存校验与读文件校验共用一个函数**：`config::valid_menus` 提为 `pub`（错误串**不带** `config: menus: ` 前缀，loader 自己加）、`schema::Field::check` 提为 `pub` | 存进 `kite.yaml` 的值必须保证 loader 还能读出来；两条路径两套规则必然漂移，漂移那天表现为“保存成功、站点打不开” |
| D58 | 11-25 | **`api::handle` 收整个 `Request`**，不再收 `(method, uri, headers)` | 写路由要 body，那三个参数里没有地方放它；不为写路由单开第二个处理器，也不在 dispatcher 里特判 body |
| D59 | 11-25 | 写盘失败用**小枚举** `PutError{Conflict{actual}, Invalid(String), Broken(String)}`，不把 `Response` 放 `Err` | clippy 的 `result_large_err` 说得对：`Response` 128 字节，装进 `Err` 是让每个调用处（包括会成功的那部分）为一条错误路径付费；三个变体刚好对应三种应答 |
| D60 | 11-25 | **`revision_of_bytes` 独立于 `digest_of`**：前者返回带 `sha256:` 前缀的完整 revision（写路径比对 `If-Match` 用），后者返回裸 hex（`revision_of` 自己加前缀，不可读文件时退化为 `"sha256:"`） | 合并过一次，结果是 `sha256:sha256:…`：同一个摘要的两种表示（带前缀/不带）是两个不同的问题，不应共享一个函数名 |
| D61 | 11-25 | 插件相关的两个校验（`plugins.enabled` / `plugins.settings.<id>.<key>`）**无条件拒**，文案镜像 Go 的“未装”分支（`no plugin of that id is installed: <id>`） | Rust 侧没有插件系统，任何 id 都不存在；而“有插件但装坏了”那一支今天不可能发生。等插件系统真的搬了再改这里，不要现在就假装能验 |
| D62 | 11-25 | `markdown.Skim` 的字节契约由 **`kite-site skim` 子命令**表达：stdin 读 JSON 数组、stdout 每行一条 `{"excerpt","words","cjk","images"}` | Skim 不产出 HTML，所以它能在渲染还没搬时单独对拍（D18 的反例：这一条不需要整项目快照）。一次进程读多条，既省时间又顺便把“批量协议”变成契约；单条仍然支持，因为差分要能指名道姓 |
| D63 | 11-25 | HTML5 实体表**由 Go 侧生成**（`entities_generate_test.go`，`KITE_WRITE_ENTITIES=1` 才写文件），生成器**留在仓库** | 手写 2124 条必漏，而漏掉的那一条会在某个作者写 `&hellip;` 那天变成词数差 1。生成器与 `entities.rs` 一起提交，是因为“表从哪来”必须是可复现的；它默认跳过，因为一次跑测试就改写源文件不叫测试 |
| D64 | 11-25 | 短代码**按结构配对、不猜主题**：`{{< name >}}` 下方有 `{{< /name >}}` 就成对，对内文字“读而**不引**”（算词、不进摘录） | Rust 侧没有主题的 `shown` 列表，猜“这个标签显示吗”只能靠名字白名单，而白名单属于主题（§7-45）。结构配对在默认主题上逐 case 对拍全绿；剩下的是已知缺口，不是猜出来的答案 |
| D65 | 11-25 | 引用链接的**定义表全 body 预扫**（`[name]: addr`），label 折叠 = 空白合并 + 小写；嵌套引用（quote 里的 Scan）共享同一张表 | CommonMark 的定义可以在用到它的地方之后；一次预扫让“先引用后定义”与“先定义后引用”同解，也让 quote 里的 `[text][ref]` 不变成方括号原文（本轮对拍抓到的第一个差分） |
| D66 | 11-25 | 请求体的解码**手写 `Visitor`，不用 `derive`**：按文档键序读，并把 Go 的三种错误句子逐字产出 | Go 的 `encoding/json` 顺序报错、`serde_json::Value` 的键是排序的；而 `Draft` 的拒绝文案会被客户端显示给作者。derive 能拿到的只有 serde 自己的句子，这一层就不可能对上 |
| D67 | 11-25 | `published_at` **自带一套 RFC3339 读法**（`draft::instant`），不复用 `kite_site::time` | 后者答“是不是一个时刻”，前者还得答“是哪个部分错了”，因为那句话会原样发给客户端；且 Go 的 `time.Parse` 按当月天数校验（`2026-02-30` 是拒绝），`time.rs` 的 `civil()` 只到 31。两个问题不同，函数也不同 |
| D68 | 11-25 | `json_kind` 表**单一来源在 `wire.rs`**（`settings.rs` 改用 `use crate::wire::json_kind`） | 两张表拷贝会漂移，而这两张表决定的是拒绝句里的一个词 |
| D69 | 11-25 | `POST /wordcount` 是第一条**读草稿**的路由，词数直接数 `kite_site::skim` | 它是 S21 主干的解码器在前、落盘在后的一半；先搬它能把“请求体是文档”这一层单独钉死 |
| D70 | 11-25 | 对拍 harness 抽出 `sameRecorded(t, what, want, got)`（铁律 #28 接口化） | 新路由只需要造两份 `ResponseRecorder`，不必再抄一遍八个头；报错头统一成“方法 + 路径” |
| D71 | 11-25 | **创建接口的验收 oracle = `TestCreateOracle` 的 201 全响应 + 落盘文件字节**，探针取到即删（铁律 #24） | 创建是“无中生有”：slug、folder、建建键序、时间戳回退全在那一份输出里；凭直觉写语料必错（S21b 的教训） |
| D72 | 11-25 | **YAML 引号规则分两层**（铁律 #42）：`Quote::Plain` 只引 null/真 bool/数字/时间；`Quote::Free` 还按 `is_old_form` 引 YAML 1.1 旧 bool 与 base60 | 同一个字符串在“采用旧值”与“writer 自选风格”两种语境下该不该引号不同；一层判定必在一侧错 |
| D73 | 11-25 | **flow 上下文的裸写判定独立**（铁律 #43）：`plain(text, flow)` 的 flow 参数让 `:`/`,[]{}` 不可裸；`flow_items` 逐项 `text_scalar_in(…, true)` | flow 里的冒号是标点、块式里是文本；一个参数决定两件事，就不会又写成两套 |
| D74 | 11-25 | **`Item.published_at_nanos` 只随 `published_at` 有意义**：`first_stamp` 一次读出秒+分数，`time::text_nanos` 写回，无小数不带点 | 时间不能拆成两个独立的 `Option`（一个空一个非空是非法状态）；且 Go 把纳秒写在同一个格式串里 |
| D75 | 11-25 | **Rust 无 indexer，create 的 201 体由落盘文件重建**：`wire::item_from` 从 `item::decode` 回来的 `Item` 组装 | 不靠内存里的 `Item` 拼响应，就不可能出“响应说写了 A、磁盘上是 B”；并天然继承“无 `updated_at` → `created_at`”的解码回退 |
| D76 | 11-25 | **`codec::encode_new` 的 meta 按键序写**（铁律 #48） | Go 把 map 编成有序键；`item.meta` 的插入序是调用方的，不是文件的 |
| D77 | 11-25 | **create 的身份在服务端铸造**：ULID 26 字符（50 bit 毫秒 + 16 位熵，`OsRng`），`created_at` 截断到秒，响应前重新 decode 落盘文件 | Go 的 `NewID()` 就是服务端行为；把 id 交给客户端等于把地址簿交给客户端 |
| D78 | 11-25 | **`settle` 镜像 Go `writer.settle`**：stored locator 胜出；typed slug 撞车且非 kept → 拒绝；空 slug → `key_base(title)`；folder 只在首次放置时跟 slug；重试 `base, base-2 … base-1000` | 地址是作者分享出去的东西：作者填的 slug 被撞就该报错，而不是默默换成另一个地址 |
| D79 | 11-25 | **create 对拍的时间归一化在 harness 里做**（铁律 #41/#47）：把 ULID 文本、`created_at`/`updated_at`、`sha256:` 摘要换成**同长度**占位符再比 | Go 的 writer 时钟不可注入（`NewWriter` 里 `time.Now` 写死），不归一化就只能每天红；同长度是故意的：体长不同就还是红 |
| D80 | 11-25 | **正文的行尾归一化归读模型（`item::decode::body_of`），不归写盘** | Go 写文件时把调用方的 `\r\n` 原样写进去，读回来才按“区域第一行的行尾”归一（铁律 #50）；放到写入侧会让“答案对、文件错”，正是对拍能抓到的那类 |
| D81 | 11-25 | **每一侧先对自己的文件负责，再比两侧**（铁律 #51） | 两侧同错时“字符串相等”会绿；而“revision 不是你自己写的字节的摘要”这句报错直接指明断在哪一环 |
| D82 | 11-25 | 对拍不等时用 **`differ()` + `%q`** 打第一个不同字节的位置（铁律 #52） | 行尾差异在 `%s` 下不可见，拿到的日志会让人以为两边一模一样 |
| D83 | 11-25 | **`frontmatter::Document` 是“分隔符 + `yaml::Doc` + body”三层**：front matter 块交给与 `kite.yaml` 同一个保形编辑器，body 只存一个 `new_body` | 写侧要的是“改一个键只花一行”，自己写一个 YAML 发射器等于把 S20 那一刀重做 |
| D84 | 11-25 | **`bytes()` 不脏时逐字节返回 `raw`** | 保形性的源头：没改的东西不可能被改坏；也让“保存而没改”这种动作天然零成本（语料里有断言） |
| D85 | 11-25 | **`yaml::Value::Stamp(String)`**：时间是 YAML 的值类型，裸写；`canonical()` 与同文本 `Text` 相等 | 文件里已写好的时刻不能被“保存一次”换成另一种写法； canonical 相等保证没改的键不进 diff |
| D86 | 11-25 | **codec 只有一个 `encode(item, taxonomies, existing)`**，新文件 = `existing: b""`；`encode_new` 是包装 | Go 的 `Encode` 也是这份活儿；两个编码器迟早分叉，而分叉的那一天就是文件与答案对不上的那天 |
| D87 | 11-25 | **meta 为 null 时只删“原本非 null”的键** | 文件本来就写 `key: null` 的，保存一次无关编辑不该碰那行（D84 的具体例子） |
| D88 | 11-25 | **`require_if_match` 的拒绝是 `Box<Response>`**，调用点 `return *refusal`（铁律 #56） | `Result<T, Response>` 过不了 clippy `result_large_err`，而这个门真的要返回完整响应 |
| D89 | 11-25 | **`conflict(...)` 的 `theirs` 从磁盘字节重新解码**，`actual_revision` 取自它、`ETag` 用 actual | 冲突回答必须描述“现在磁盘上是什么”，不是“索引记得上一次是什么” |
| D90 | 11-25 | **`item_of` 从 existing 拿 `id`/`locator`/`kind`/`created_at`，`updated_at=0`**；只有 `declares("updated_at")` 时才填 `now_millis()/1000` | 地址与身份不是一次编辑能改的东西；`updated_at` 加到原本没有这行的文件里会把“改一个词”变成“两行 diff” |
| D91 | 11-25 | **`keepTypes` 的 Rust 等价物 = `doc.bare(key)` + `yaml_timestamp(旧文本) == 送来的字符串` → `Value::Stamp`** | Rust 没有 `time.Time` 可保，但能保“写出同一行”——而对拍比的就是文件 |
| D92 | 11-25 | **`keepTypes` 落在 `codec::encode` 的 meta 循环里**，只覆盖顶层 meta 键 | 语料里的时间全在顶层；嵌套/整数保型等出现真实需求时再加，不预先写一条没验证的递归 |
| D93 | 11-25 | **`yaml_timestamp` 的形状 = yaml.v3 四 layout 的镜像**：`T`/`t` 后必须有 zone、空格分隔禁 zone、仅日期→午 UTC、分数超 9 位截断 | 它不是“随便认一下时间”，而是“认出 yaml.v3 会把它当时间的那一串文本”；差一格就会把一个普通字符串当成时间 |
| D94 | 11-25 | **`settle` 的 holder 排除自身 id**（Go `takenSlugs(located, item.ID)` 的直接镜像） | 不修则“改标题不搬家”的第二次整表单保存会漂 slug——而这是普通用户点击最多的路径 |
| D95 | 11-25 | **`update_parity_test.go` 的 fixture id 用 `…YZF00`**（铁律 #60） | `newProject` 的内置 id 段占了 `…YZ900/901/950/951/000/B00`，撞了就是 Go 侧 500，报错长得像 Rust 的错 |
| D96 | 11-25 | **drain 过的值要在“每侧对自己负责”那一层再钉一次**（`stampOf`） | drain 是为了容时间抖动，不是为了宽恕“没动”；不补这一钉，`updated_at` 不写也能绿（铁律 #62） |
| D97 | 11-25 | **媒体清单的 MIME 表以本机 Go 实测为准**，不以 RFC 为准（`.woff`/`.woff2` 空、`.csv` 是 `application/vnd.ms-excel`） | `mime.TypeByExtension` 读的是操作系统的注册表：写一份“正确”的表就等于在两个 OS 上各自分叉一次（§7-57） |
| D98 | 11-25 | **`bundle.rs` 只有“文件名 + 大小”，不读文件内容** | 清单是给上传/删除界面用的，不是给读者用的；把字节读进来会让一条列表请求变成整个目录的 IO |
| D99 | 11-25 | **`contents::row_of` 抽出来共用**（`GET /contents/{id}` 与 `/media`），且返回 `Box<Response>`（铁律 #56 延伸） | 两条路由的 404 是同一句话；而 `Response` 进 `Err` 过不了 clippy `result_large_err` |
| D100 | 11-25 | **会话门（`api::gate`）搬到 Rust 侧**，位置在路由之前，`PUBLIC` 之外一律 401 | 它是“谁能问”而不是“问什么”；子实现自己暴露端口那天（D29 的将来）不能靠前端代它值班 |
| D101 | 11-25 | **`AccountInfo` 的四个布尔值是算的**（`protected`/`editable`/`profile_editable`/`removable`），且 `may_open` 由 `serve` 算好传进 `State::open` | 它们必须来自同一份“这个服务器是什么”，而不是三个函数各自回答一个；`may_open` 写在 `serve` 里才能与 Go 的 `guard.Loopback` 共用同一份地址规则 |
| D102 | 11-25 | **图片地址 = `?v=` + sha256 前 6 字节的 hex（12 字符）**，类型按字节嗅探（四种），不按文件名 | 内容哈希是 `immutable` 缓存成立的前提；嗅探与 Go 的 `http.DetectContentType` 在四类边界上的差已记在 §7-58 |
| D103 | 11-25 | **`Source` 是枚举**（`File` / `Environment`），不是 Go 那样的字符串 | 同一个概念只有两个值，枚举让“忘了一个分支”变成编译错；字符串形状只在 `wire` 边界上写一次 |
| D104 | 11-25 | **反代写后刷新在代理边界做**：`newForward` 的 `ModifyResponse` 对写方法（非 `GET`/`HEAD`/`OPTIONS`）且 2xx 时调 `src().Refresh` | Go 自己的 handler 有 `View.Refresh`（“写完立刻读必须新”）；写现在发生在**另一个进程**里，handler 自己刷不了，只能由帧代劳。失败只记日志——答案已经发出去了 |
| D105 | 11-25 | **Turso 重开必须先把旧 handle 放手**（`*slot = None` 在 `Builder::build()` 之前） | `turso_core` 的 `DATABASE_MANAGER` 是进程级注册表，键 `(dev, ino)` 值 `Weak<Database>`：旧对象还活着时，同文件再打开会把**旧对象原样还回来**，连同陈旧的 `-wal` 视图。铁律 #68 |
| D106 | 11-26 | **delete 与 restore 是同一个函数**（`change(…, deleted: bool)`） | 两者只差 `deleted_at` 写进去还是拿出去、`updated_at` 跟着走；其余字节交给 S22 的保形重编码。写两份 = 两份会分叉的顺序（revision 先于状态判定） |
| D107 | 11-26 | **上传只落盘，元数据清除先立字段**（`location_removed` 恒 false） | `img.WithoutLocation`（JPEG/PNG/WEBP/HEIF 的 EXIF/XMP 定位清除）是 941 行独立逻辑；塞进这一刀会让“存储”与“隐私处理”两个失败模式绑在一起。缺口进 §7-63，独自开门前补 |
| D108 | 11-26 | **`GET /publish` 只做仓库半边，`deployed` 恒 `not_applicable`** | 部署那半边要 GitHub API（额度、缓存、暂停）+ 站点 build stamp（10s 超时、绕缓存、按 head 包含关系判定）= 自带状态机的独立切片；先让 `canPublish` 与 Ship button 亮起来，缺口进 §7-65。前端文案 `publish.deployedUnknown` 正好是“your host does not report this”，留白不撒谎 |
| D109 | 11-26 | **对拍里的 git 仓库一律用 `git -c user.name/email/commit.gpgsign=false` 建** | 跑测试那台机器的全局 git 配置不是被测对象：一个 `commit.gpgsign` 会让 `git commit` 等钥匙，一个 `init.defaultBranch` 会让分支名随机器变。全部写在命令行上，两侧与作者环境都无关 |
| D110 | 11-26 | **`publish.rs` 拆成目录模块** `publish/{git,state,plan,apply,wire}.rs`，按 Go 包自己的接缝切 | 五件事的失败模式互不相干（问仓库 / 看 / 做 / 说 / 跑 git）；一个两千行的文件会让“改一句拒绕文案”与“改 CAS”落在同一个 diff 里。`Git` 用 `Clone` + `with(env)`，不照搬 Go 的 `literal()` 派生 |
| D111 | 11-26 | **`skip_hooks` = scratch index + `commit-tree` + CAS `update-ref`**，不是 `--no-verify` | `--no-verify` 仍然用真实 index：作者暂存的东西会被卷进来，而这次提交的语义是“只提交点名的路径”。scratch index 让 clean filter/LFS 照跑、一个 hook 都不跑、作者的 index 一格不动（Go `escape.go` 的语义） |
| D112 | 11-26 | **409 的体形是 `{error,plan?,done?,problem?}`**，走 `api::succeed_with(CONFLICT, Refused)`，不走 `api::fail` | 三种拒绕（`publish_refused` / `needs_confirmation` / `failed`）带的东西不一样，而 `fail` 的体只能装一句话。共用 `go_escape` 与尾换行，不共用形状 |
| D113 | 11-26 | **`asked()` 的检查序 = Go**：publisher 非 git → 501 `read_only`；`!writable` → 405；解码；ids 解析（404 由 `contents::row_of` 出）；paths 空 → 400 field `ids` | 顺序决定“一个只读服务器收到坏 body”答什么，而这些都是作者能看见的：501 说“这个站没有发布器”，405 说“这台服务器只读”，400 说“你没说要发什么” |
| D114 | 11-26 | **session 的铸币半边独立成 `auth/guard.rs`**；`Guard` 用 `RwLock<Option<Arc<Account>>>` + `tokio::sync::Mutex<()>` 串行 argon2 | 账号是“读多写少、写要独占”（一次改密码要能原子地换掉整份）；`spawn_blocking` 让 argon2 不占 worker 线程，与 Go 的 `verifying.Lock()` 同语义 |
| D115 | 11-26 | **cookie 的字节以 Go `http.Cookie.String()` 实测为准**；只有 remember 带 `Expires`/`Max-Age`；清除用 epoch+1s；`Secure` 只看 `x-forwarded-proto` | 浏览器看到的就是这一串，所以它是契约；`kite_session=; Path=/; Expires=Thu, 01 Jan 1970 00:00:01 GMT; Max-Age=0; …` 里那个 `01` 秒是 Go `time.Unix(0,0)` 的既成事实 |
| D116 | 11-26 | **请求体解码统一走 `api::read<T>` → `Result<T, Box<Response>>`**，错误文案逐字照 Go `decodeJSON` | 三种坏体都是契约（`malformed body: EOF`、`the body carries more than one document`、`malformed body: json: unknown field "x"`）；`Box` 是因为 `Response` 太大（clippy `result_large_err`） |
| D117 | 11-26 | **登录/登出拆独立的 `sessions.rs`** | 它们只做一件事——铸或丢 cookie——并且是唯一两条不带会话也能回答的路由；与 `account.rs`（要有会话才回答）分开，免得“公开”这件事藏在账号的 handler 里 |
| D118 | 11-26 | **`--impl` 转发模式下 Go `allow()` 不再查自己的 session**（`s.forward != nil → true`） | 会话归 upstream 所有；Go 那份 guard 是启动时的副本，一次改密码就全部过期，会把 upstream 刚签发的 cookie 拒在门外。origin 检查仍在最前，序列不变。**这是本迁移唯一一处 Go 侧净增行的改动** |
| D119 | 11-26 | **账号写操作之后的对拍按侧带会话**（`sameSendBoth` + `sessionOf`） | 只有两侧持有逐字节相同的 `account.json` 时 cookie 才能跨侧比；`salt`/`secret` 是铸的不是导的，写一次就分叉（铁律 #85） |
| D120 | 11-26 | **反代补回 `X-Forwarded-Proto`**：来客已给的照传，否则看 `r.In.TLS` | 标准库在 `Rewrite` 模式下**删除**这个头，而 cookie 的 `Secure` 只看它；不补则越过代理的每个会话都是明文 cookie（浏览器在 https 上会存下一枚本该拒的） |
| D121 | 11-26 | **`Max-Age` 跟 Go 一致：按写 cookie 的时刻算**，用 `auth::Moment{at, nanos}` 承载“秒 + 已过去的零头” | 浏览器读的就是这个数，它是契约；`until(expires) = expires - at - (nanos > 0)` 把取整规则写成一行方法，同一条 30 天会话因此常见 2591999 而不是 2592000 |
| D122 | 11-27 | **apps client 跟着磁盘上的 `kite.yaml` 走**：`contents::Apps` 每次 `get()` 读一次配置，`(index, key)` 没变就交回同一个 `Arc<Client>`（`Made{index,key,client}`） | 命名索引是作者在 studio 里做的事（e2e 就是先起站点再改配置，等 `/settings` 的 ETag 才往下走）；启动时建一次就等于“改完必须重启”，而 Go 侧本来每请求重建（`view()`）。用缓存的理由不是省 CPU，是**一次页面画十几行时不要读十几次文件** |
| D123 | 11-27 | **`apps/handlers.rs` 用模块级 `#![allow(clippy::result_large_err)]`**，不把 `Response` 装箱 | 拒绕就是“已经做好的那个答案”，每个调用点都只做 `Err(response) => return response`；装箱是每次拒绝一次分配、换一个没人拆开的值变小。与 `api::read` 的 `Box<Response>`（D116）分工：那里调用者要 `?` 并把错误继续传 |
| D124 | 11-27 | **minisign 验签用 `ed25519-dalek 3.0.0-rc.0` 默认 features + `blake2 0.10`**；公钥/签名字节手解，不引 `minisign` crate | 认的形式只有两种（公钥行、`.minisig` 四行），而 key id 是 `blake2b-256(pubkey)` 前 8 字节 LE——这是**格式事实**，不是某个库的选择；依赖面小到能逐行读 |
| D125 | 11-27 | **zip 用手写 reader（`archive.rs`），不用 `zip` crate** | 这里要的是 Go `archive.Unpack` 的**错误句子与选取规则**（EOCD 回扫、单一顶层文件夹、`__MACOSX` 忽略、每条上限），而不是一个通用 zip API；只用 stored/deflate，`flate2` 已为它在这里 |
| D126 | 11-27 | **`Kind` 枚举统一 theme/plugin**（`dir`/`manifest`/`api_version`/两个名字校验器都挂在它身上） | 两者的差异只有三个常量与一条校验，却出现在取件、装包、lock、七条 handler 里；两套平行函数就是两份会走样的错误文案 |
| D127 | 11-27 | **取件失败拆四类 `Fault::{Untrusted,Unreachable,Answered,Other}`**，`fail_apps` 只做一次映射（502 `index_untrusted` / 502 `index_unreachable` / 400 `invalid_request`） | 浏览器要根据码说不同的话（“签名不对”与“网络不通”对作者的建议完全不同）；分类在产生错误的地方，映射在造 HTTP 答案的地方，中间不丢信息 |
| D128 | 11-28 | **push 的底层从 `apply.rs` 出借，不复制**：`push`/`head`/`short`/`Failure`/`Scratch`/`Lock`/`retry_index_lock` 以 `pub(super)` 可见，`remote.rs` 用 `push as send_branch` 别名 | “把分支推上去”与“把发布提交推上去”必须是**同一条命令、同一句错误文案**；复制一份就是两份会分叉的 `remote_moved` 分类。`pub(super)` 而不是 `pub`：出借的是 publish 内部，不是 crate API |
| D129 | 11-28 | **`Stopper` 两形照 Go 的两形**：`Problem`（带码）/ `Said`（只有 git 说的话） | 答案 JSON 的差别恰好就是 `problem` 这个字段在不在。把它合成一个“总是有码”的枚举，就得在 Go 没有码的地方造一个码——那是新增契约 |
| D130 | 11-28 | **`remote_change` 把 fetch 到的远端 commit 一并交回**（`Result<(RemoteChange, String)>`）；`replay` 拿它当父，不用 `git rebase` | 要重建的那棵树必须建在**刚刚量过的那一个提交**上（而不是 `origin/main` 这些可能被并发的 fetch 改掉的 ref）；`git rebase` 会碰作者的工作区与 reflog，`--autostash` 也做不到“只 restore 远端改过的文件” |
| D131 | 11-28 | **push 成功后 Rust 不调 `Refresh`**（Go 在 `result.Rebased` 后调 `view.Refresh`） | Rust 的页面每次按需读盘，而 `replay` 已经把树、ref 与工作区写成了要答的样子；“刷新”在 Go 里是因为它手上有一个索引快照，在 Rust 里没有可刷的东西（§7-76 记账：哪天加了缓存在这里补） |
| D132 | 11-29 | **multipart 手写解析器**（`multipart.rs`），不用 `multer` | 要复刻的是 `r.ParseMultipartForm` 的**拒绝形状**（离包限制、缺 part、filename 为空、跳过的 part），而 `multer` 的自定义错误面比解析本身还大；浏览器只发它自己的那一种，手写两百行就够（§5.29） |
| D133 | 11-29 | **avatar 的 GET 自实现 `http.ServeContent` 语义**，不走 `tower-http` | 要逐字节对齐的是**头集合**（`If-Match`→412、弱比较 `If-None-Match`→304、`If-Range` 只认强 ETag、416 还删头，铁律 #93）；现成中间件每一处差一点，拼起来就不是一个答案 |
| D134 | 11-29 | **`well_formed_email` 只收裸 addr-spec**（oracle = `net/mail` 语料） | “合法”在 Go 那里是一句库语义（铁律 #92）：只收“解析后再写出来一模一样”的地址，引号 local part 会被重写，所以不算 |
| D135 | 11-29 | **两个 `Refused` → 本地那个改名 `Refusal`** | 同一个文件里两个同名错误类，读的时候分不清谁是谁；名字相同不是复用 |
| D136 | 11-29 | **`github_repo` 手写 URL 解析 + `percent_decoded`**（`kite-cli` 不加 `url` crate） | `url` 会带一整套依赖，而这里要的只有“scheme、host、path 三样”；离线 cache 里也没有它（铁律：不顺手加依赖） |
| D137 | 11-29 | **`GET|DELETE /github` 只答本机可答的两问**（token 来源、remote 指向），`PUT` 没搬 | connect 要建仓库、写 workflow、开 Pages、push，全是真网络面；那两个答案**零网络**、不会转圈，先让发布面板第一屏有真数据（§7-80） |
| D138 | 11-29 | **非 git 发布者 → 501 `read_only` “this project does not publish with git”**，且先于写门 | 照 Go 的 `githubOf` 先于 `writable` 的顺序；**离线结论**：这条在只读服务器上也成立——“没有发布者”与“不能写”在 Go 侧是同一个 nil（§5.30） |
| D139 | 11-29 | **`published_here = state.writable && publisher ∈ {"", "git"}`**，`DELETE /github` 不再单设写门 | Go 没有 writer 就不建 publisher（铁律 #98），所以“只读”这一支在 `/github` 上不可达；写一个永远不跑的分支就是骗自己 |
| D140 | 11-30 | **setup flow 只在 `elsewhere && !claimed` 时存在，且 `--write` 是前提** | 与 Go `server.go` 的三个条件一一对应；只读 + 非 loopback + 无账号仍报错，那三行文案逐字对齐（§5.31）。flow 的“有没有”决定 gate，而不是“该不该” |
| D141 | 11-30 | **`POST /setup` 的顺序：settings → account → adopt → finish → start**（与 Go `Setup.Post` 一致） | 写账号成功才关 flow：任何一步失败，留下的都是一个可以重试的表单，而不是一个进不去的服务器。`finish` 在 `adopt` 之后、`start` 之前——先承认“这台服务器已被认领”，再把会话发出去 |
| D142 | 11-30 | **gate 白名单 `PATHS = ["/openapi.json", "/setup", "/auth/session"]`**，其余（含读）403 `setup_required` | 先到先得的窗口只够认领空工作室，不够读草稿；三个例外都是“认领它的人必须先看见”的东西 |
| D143 | 11-30 | **`SetupState` 的"没有"用 `nothing()` 构造；`site` 复用 `wire::SiteSettings`** | `GET /setup` 与 `GET /settings` 描述同一个站，形状必须由同一个类型给（skip-if-empty 一致）；`nothing()` 是一个构造器而不是零值，让“不是 setup 服务器”写出来就是 `{"required":false}` |
| D144 | 11-30 | **`StartImplOn(ctx, bin, dir, addr, writable, log)`；“听地址”与“连地址”分开** | 子实现要对“被给的地址”负责（Go 侧同一条：`StartImpl` 现在只是 `StartImplOn(…, "127.0.0.1", …)` 的一行封装）。`told_where` 把 `""`/`0.0.0.0`/`::` 映射成 `localhost`（对齐 Go `displayURL`），带冒号的 host 方括号化——测试靠这个找到它 |
| D145 | 11-30 | **`described_values` 的拒绝是 `(field, problem)`，不是 `Response`** | clippy `result_large_err`：把一个 128 字节的答案背在**成功**返回值上，代价由每次调用付；答案的形状是调用者的事（铁律 #15：Rust 写法） |
| D146 | 12-01 | **渲染拆五块：`render::{site,markdown,theme,i18n,time}` + `highlight`**，`Theme` 持 `Arc<Words>` | 四份模板共享一份词表；`site` 只造 ctx、`theme` 只渲染，两边没有对方的字段（铁律 #15） |
| D147 | 12-01 | **日期布局按“参考时间字段”解析，token 最长优先** | Go 的布局串是声明式而双向的（`01` 是月、`2006` 是年）；不复刻这套就得把每个键的格式写死，用户换一个主题就错 |
| D148 | 12-01 | **词表合并顺序 = 主题 `en` → 站点语言 → 语言前缀 → `en` 回退 → 站点 `i18n/` 覆盖** | 与 Go `theme.Lang` 一致：越靠近站点优先级越高；缺键的页不是空行而是英文 |
| D149 | 12-01 | **`Site::answer` 的错一律落 404 页（`found:false`）** | Go 那边一条坏 front matter 也只让这一页变 404，不让整站 500；渲染是读者的事，不是运维的事 |
| D150 | 12-01 | **标题 id 不用 comrak 的 `header_ids`**：`named()` 按序注入 + 数量守卫 | comrak 生成的 id 与 Go `goldmark` 不同（后者的 id 来自它自己的 heading 钩子），而目录链接是浏览器看得见的；数量不一致时把 TOC 清空而不是错配（铁律 #15：不为了对齐抄一个框架的插件） |
| D151 | 12-01 | **站点页面路由并进 `api::handle`**：`strip_prefix(PREFIX)` 失配即 `render::page(root, uri)` | 一个服务器一条路由链；`/api/v1` 与站点页共享 `State`，不开第二个 router（也就不用把状态克隆两份） |
| D152 | 12-01 | **minijinja 必开 `multi_template`；`/`→`&#x2f;` 用 `\|url`/`\|safe` 消除** | 不开就根本不能 `extends`；开了之后默认转义会把每个 `/` 变成 `&#x2f;`（HTML 语义一样，字节不一样） |
| D153 | 12-01 | **`style.css` 直接从 Go 的渲染产物提取（14667B）** | 它是主题文件的一份副本；手写一份就永远差一处（铁律 #15：不重写一份数据） |
| D154 | 12-01 | **generator meta 用后处理注入** | Go 它在 `buildinfo` 里（`dev`→`Kite`）；模板里写死会把版本身份写进主题，主题就不可移植了 |
| D155 | 12-01 | **theme 的 `url` 过滤器复刻 Go 的 scheme 拒绝 → `#ZgotmplZ`** | 用户能在设置里填 `javascript:`；Go 会把它变成 `#ZgotmplZ`，长得一样才算一样（D164 的另一半） |
| D156 | 12-01 | **`set_keep_trailing_newline(true)`** | Go 模板把文件末尾那个换行也写出去；不开就差那一字节 |
| D157 | 12-01 | **高亮 = syntect + 自写 `SyntaxHighlighterAdapter`**（`default-features=false, features=["default-syntaxes","regex-fancy"]`） | chroma 的 279 份 `RegexLexer` XML 是 .NET 正则（变长 lookbehind），移植它等于写一个 regexp2；纯 Rust 的 syntect 无 C 依赖，类名词表手写（D173/§7-84） |
| D158 | 12-01 | **`closed()`：高亮块 `</code></pre>` 后的 `\n` 剥掉** | Go 的 chroma `PreWrapper` 不在块尾多写换行；comrak 会 |
| D159 | 12-01 | **列表标题 = Go `displayName(dir)`**（首字母大写、`-`/`_` 处分词） | 列表页的 `<h1>` 是目录名，不是 front matter；一页之差全页之差 |
| D160 | 12-01 | **page description 回退 excerpt**（复刻 `model.go:194`） | `meta description` 与 RSS 用同一个值；不回退就少一段 |
| D161 | 12-01 | **taxonomy term 链接 = `{taxonomy_slug}/{term_slug}`** | 与词页路由同一套前缀（`taxonomies.rs` 已经这么答了） |
| D162 | 12-01 | **404 页也带 `nav_links`**（`not_found(path)`） | Go 的 404 走同一个 `view`，导航不能因为是 404 就消失 |
| D163 | 12-01 | **minijinja `set_formatter` 复刻 Go `htmlReplacementTable`**（含 `+`→`&#43;`、NUL→U+FFFD；`Value::is_safe()` 的值不转） | 默认转义表是“另一个引擎的意见”；这七项是 Go 契约（铁律 #101） |
| D164 | 12-01 | **文件路径与主题 nav 走 `rel()`**（前缀 + 原路径、**不补尾斜杠**、`external()` 豁免 `#`/`?`/`//`/`scheme:`）；目录式 URL 仍走 `join()` | 补尾斜杠让 `/favicon.png` 变 `/favicon.png/`；不豁免会把用户填的 `https://example.org` 拼成 `/https://example.org/` |
| D165 | 12-01 | **`base.html` 补 `font_stylesheet` 块**（`media="print" onload="this.media='all'"` + `<noscript>`） | 主题用这个块做“字体不阻塞首屏”；少一个块就是一整段 `<link>` 消失 |
| D166 | 12-01 | **taxonomy 计数 = Go `CountTerms` 语义**：按 slug 分组、同页同 slug 只计一次、拼写取多者、列表 `count desc → name asc` | 直接数页数会在“一页里 `#Go` 与 `#go` 各一次”上多算；名字取哪个拼写也影响链接 |
| D167 | 12-01 | **`goldmark(html)` 后处理**：表格 `align=`→`style="text-align:"`、checkbox 属性序、脚注 `<section>`→`<div role="doc-endnotes">` + `<hr>` | 这三处是 Go 的 `goldmark` 扩展的输出形状；改 comrak 的 fork 不划算，后处理只看自己认识的标记 |
| D168 | 12-01 | **脚注 id 用数字（`fn:N`/`fnref:N`）**：先扫引用拿 `label→number`，渲染后一次性替换 id 与回链（`&#x21a9;&#xfe0e;` 前加 `&#160;`） | Go 编的是序号、不是 label；锚点上差一个字符，跳转就断 |
| D169 | 12-01 | **未知/无语言 fence 不走 adapter 的染色形态**：`closed()` 用 `HIGHLIGHT.knows(lang)` 判定，未知语言改写成 `<pre><code class="language-x">`、无语言 `<pre><code>`；`write_plain` 输出裸转义文本 | chroma 对这两种情况**一个 span 都不写**；给它写 span（哪怕是 `line/cl`）就是整块不同 |
| D170 | 12-01 | **空元素 ` />` 写成 `>`**（`void_tags()`，12 个名字） | Go 的 `goldmark` 与手写 HTML 都不写斜杠；它是 CommonMark 规范用法的差异，不是我们的选择 |
| D171 | 12-01 | **裸 HTML 的省略注释两侧一致**（`<!-- raw HTML omitted -->`） | 先读了两边的渲染器源码（`goldmark/html.go`、`comrak/html.rs`）再下的结论；错的是我们旧的断言 |
| D172 | 12-01 | **行尾不是契约**：比较渲染字节前 `\r\n`→`\n` | Go 写的是主题文件的原字节，而主题文件的字节由 `core.autocrlf` 决定（§5.32、铁律 #105） |
| D173 | 12-01 | **高亮分词不追 chroma**，止步于“结构 / 类词汇 / 未知语言即纯文本”三条 | 移植 279 份 .NET 正则词法就是写一 个 regexp2；而词法差异在页面上是 3 处颜色（§7-84），不是“看得见的错” |
| D174 | 12-02 | **行首的行内标签开的是段落，不是 HTML 块**：`is_html` 只认 CommonMark 那 62 个块级标签，或“整行就是一个标签” | Go 的 skim 用真解析器，`<b>raw html</b>` 是一个段落，`raw html` 是文本；手写扫描器把它当块，就会让摘要空、字数 0（§5.33） |
| D175 | 12-02 | **`<!--more-->` 在 AST 上摘掉**（`undivided()`，大小写无关，允许 `<!-- more -->`），不在输出文本上做替换 | Go 是 `ReplaceChild` 成一个不画的节点；在渲染后的文本上删会误伤代码块里的同名行，而 AST 只认真正的顶层块 |
| D176 | 12-02 | **Prev/Next 的 run 按 `{kind, locale}` 分组** | 一篇 post 的邻居不该是它的译文；Go 的 `planner.neighbors` 就是这么分组的 |
| D177 | 12-02 | 对拍页面时 **`Content-Length` 各自对本体重算**，不与对方比；头只比 `Content-Type` 与 `Cache-Control` | 行尾不是契约（D172），所以两个长度本来就可以相差；但“声明值与自己的正文不符”永远是一个 bug |
| D178 | 12-03 | **extras 的服务语义 = `http.ServeContent`（零 modtime）**：200 全量、206 span（`Content-Range: bytes a-b/size`）、416（`Content-Range: bytes */size`、nosniff、**无 `Cache-Control`/`Accept-Ranges`**）、HEAD 空体 | `serve_test.go` 已经把“build 写的字节 == server 答的字节”定为契约；Range 是浏览器缓存与下载器真实会用的那一半，不是加菜 |
| D179 | 12-03 | **Range 解析复用 `account.rs::wanted()`**（升 `pub(crate)`，`Wanted{start,length}` 公开字段） | 服务器只能有一个 Range 解析器；两份就会在两处报不同的 416 文案 |
| D180 | 12-03 | **`PlannedItem` 的 description/cover 由 `written()`（meta 字符串 trim）取**，cover 空就不写 `<media:content>` | Go 的 `PlannedItem` 读的是 meta 里的字符串，不是回退后的显示值；空串与“没有封面”在 feed 里是两件事 |
| D181 | 12-03 | **`Planned.kind` 不建模**（无人读）；`Planned.excerpt = Page.skim_excerpt` | 模型只装读它的东西；`description|summary→开篇` 的回退链归 plan 侧，不归 `Planned` 侧 |
| D182 | 12-03 | **extras 路径按 Go `path.Clean` 查**：split `'/'`、空/`"."` 跳过、`".."` pop、join | `//rss.xml` 与 `/a/../rss.xml` 在 Go 都到同一个文件；不归一就会把一个能访问的地址变成 404 |
| D183 | 12-03 | **HTML 对拍只在 `Content-Type` 是 `text/html` 时 `\r\n`→`\n`**；头比较白名单不含 `Content-Length`/`Vary` | 行尾不是约定（D172）；`Vary` 是压缩协商的实现细节，不是屏幕上能看见的东西 |
| D184 | 12-03 | **预览绘制 = Rust 版 `Variant.With`**：`Site::open_as(root, &Variant)` 复制 Config、改三处，共享只读 project/index，**不写盘** | 预览的全部意义就是“不落盘地看一遍”；写盘会让“看一眼”变成一次发布 |
| D185 | 12-03 | **`Previews` 存内存 `BTreeMap<token, Drawn{base,site,used}>`**；`IDLE=30min`、`LIMIT=8`；插入前 `forget()`（先清 idle、再逐出最老），serve 时刷新 `used` | 与 Go 同数据同语义；一条 LRU 规则只在一个函数里。`BTreeMap` 而非 `HashMap` 是因为“取最老”要可重现 |
| D186 | 12-03 | **token = 16 随机字节 hex（32 字符，`OsRng`）** | 不是秘密、只是不可猜；与 `auth.rs`/`create.rs` 的先例一致（不用 ULID：预览不排序） |
| D187 | 12-03 | **`unusable(theme)` 的三句文案**：builtin→可画；无 manifest→`"no theme of that name is installed"`；有 manifest→`"this theme cannot be used: this server draws the built-in theme"` | 只画内置主题是当前实现的边界；**诚实作答**比冒充画一个没读的主题好，而作者能靠这句话分清“没装”与“装了但这里画不了” |
| D188 | 12-03 | **预览 URL 前缀 = `{scheme}://{host}{PREFIX}/previews/`**，scheme 由 `x-forwarded-proto: https`（`auth::secure`）定，host 取 `Host` 头 | 预览链接要能被外面的人点开；反代后面的服务器看到的 `Host` 才是作者浏览器认识的 |
| D189 | 12-03 | **`trial_of` 补默认**：空 theme→配置里的主题名、settings None→配置里的 settings 克隆；错误用 `Box<Response>` | 一个只关心 settings 的表单不该被迫把 theme 也抄一遍；`Box` 对齐 `api::read` 的 `Err` 形 |
| D190 | 12-03 | **`routes()` 的键与 lookup 同一口径（都**不**剥前缀）**：键是带 base_url 路径前缀的完整地址，`Site::key()` 只去 `?`/`#` 与两端 `/` | 上一版把“剥前缀”放在自家 `key()` 里，于是 Single 路由（`page.url` 带前缀）与 lookup（剥完前缀）永远不相等——预览里只有单篇页 404。**只看 prefix 为空的站点永远看不见** |
| D191 | 12-03 | **`PreviewBody` 手写 `Visitor`**（不靠 `#[derive(Deserialize)]` + `#[serde(default)]`） | 派生文案不是 Go 的话（`invalid type: integer 1` vs `cannot unmarshal number into Go struct field …`），而 `default` 会默默丢掉未知字段——`{"nope":true}` 在 Go 是 400、在派生版是 201 |
| D192 | 12-04 | **MIME 表 = 本机 Windows 注册表实测**（不是 Go 的 `builtinTypesLower`） | `mime.TypeByExtension` 在 Windows 走 `type_windows.go`（遍历 HKCR，`.js` 的特殊处理在这里不生效），与本机得到的表既是“Go 会答什么”的唯一真相，也是两边对拍的基线。凭记忆写的 `.csv`=`text/csv`、`.woff2`=`font/woff2` 都错 |
| D193 | 12-04 | **静态层查找顺序 = bundle 文件 → 项目 `static/` → 主题 `static/` → 主题 `assets/`（前缀 `assets/`）；插件 assets 未实现** | 与 Go `staticRoots` 的依次遍历一致（D193 先例：build 的拷贝顺序）；插件 assets 是 `kite build` 前置，但今天没有装插件的路径，记缺口 |
| D194 | 12-04 | **`Found.body_name` 记 rel 名**，压缩判定走名字的扩展（`text_like(body_name)`） | 等价 Go `path.Ext(name)`：`serveBytes` 收的是 `name` 而不是内容，压缩只按“它叫什么”决定，不嗅字节 |
| D195 | 12-04 | **压缩在 `ServeContent` 语义之前**（对压缩后字节算 Range/长度），`Vary` 恒加，整份压缩时省略 `Content-Length` | 逐条对齐 Go `serveBytes`+`serveContent`：Range 作用于压缩流是 Go 的已知行为（铁律 #121），不是待修的 bug |
| D196 | 12-04 | **依赖 `zstd 0.13 default-features=false` + `brotli 9`**；gzip 复用既有 `flate2` | 离线注册表里三个编码器全部就位；`zstd` 关掉默认 feature 是为了不拉 bindgen/legacy 一大片 |
| D197 | 12-04 | **`account::scan_etag` 升 `pub(crate)`** 供静态层复用 | 两条“剥引号取名字”的写法应该只有一份；它已经有测试 |
| D198 | 12-04 | **前置条件按“无 ETag 的文件”实现**：`If-Match` 具体名→412、`*` 通过；`If-None-Match` 具体名→不匹配继续、`*`→304；`If-Modified-Since` 仅 `GET`/`HEAD`；日期解析三种格式 | Go 静态文件没有 ETag（`serveFile` 不设），所以 `If-Match`/`If-None-Match` 只剩 `*` 的语义；日期三种格式是 HTTP 的 `TimeFormat`/`RFC850`/`ANSIC` |
| D199 | 12-04 | **`served()` 先建统一 `builder` 框架，前置条件返回 `builder.status(...)`** | 412 是“200 的整套框架减 `Accept-Ranges`”（铁律 #126），共用一个 builder 就不会漏头 |
| D200 | 12-04 | **304 的 `untouched()` 自建 builder**：`no-store` + `Vary` + `Last-Modified`（有 modified 时）；不含 `Content-Type`/`Encoding` | `writeNotModified` 删的正是 CT/CL/CE；`Cache-Control` 与 `Vary` 保留 |
| D201 | 12-04 | **previews 的 `Served::File(Found)` + `page()` 收 `method/headers`** | 预览是**整站**而不只是页面：作者在预览里点一个 `/logo.svg` 也得看到它 |
| D202 | 12-04 | **预览页与站点页都恒加 `Vary: Accept-Encoding`** | 预览随编辑重渲染，压缩版本会过期；而缓存看见 `Vary` 才知道两种 Asking 不是一份答卷 |
| D203 | 12-04 | **越界路径测试只断言“不泄漏”，不比状态码** | Go 的 `ServeMux` 在 handler 之前把 `/../kite.yaml` 清洗成 307 重定向，Rust 看到原样路径答 404——两者都守住了“不泄漏项目文件”这个真契约，状态码是框架的偶然（铁律 #125） |
| D204 | 12-04 | **Range 测试不叠压缩** | 压缩流的一段不是可解压文件；要看格式就整个比（已由压缩那条测试覆盖）。这是测试的边界，不是实现对不齐 |
| D205 | 12-04 | **页面压缩门槛/协商与静态文件同一套**（`negotiate`/`WORTH_COMPRESSING`） | 等价 Go `writePage` 走 `page.encoded(e)` 与 `serveBytes` 共用的那两个函数；两套门槛是两份可以走开的不一致 |
| D206 | 12-05 | **`Site::shared(root)`：按 `(root, stamp)` 命中共享 `Arc<Site>`**，失效后整站重读 | 等价 Go `Server.project()` 的“启动时读一次、之后只换不修改”；整站重读（3ms）在“有人存了一行”的频率上根本不是成本，而增量重建是另一个项目 |
| D207 | 12-05 | **`stamp` = FNV-1a 折 `kite.yaml` + `content/` + `themes/` + `i18n/` 的 name+len+mtime**，不折 `public/` | 这三处变了才会改变一个页面的字节；`public/` 是 `kite build` 的输出，serve 不读它（读的是 `routes`）。`public/` 里写文件不该让 serve 丢掉自己的缓存 |
| D208 | 12-05 | **`notify` watcher 驱动失效 + `RECHECK` 定期 stamp 兜底**：找变化交给内核 | 轮询 3ms 一次和直接不缓存一样贵（铁律 #133）；而 watcher 起的失败模式是“变慢”而不是“错”——`RECHECK` 就是那个兵底 |
| D209 | 12-05 | **`notify = "8"`**（离线 8.2.2） | 它就是 Go 那边 `fsnotify` 在 Windows 下的同一个机制（`ReadDirectoryChangesW`）；换一个库等于换一套漏事件的性格 |
| D210 | 12-05 | **watcher 回调 = 任何事件清空整个 `CACHE` 并把 `LAST_LOOK` 归零**；递归盯 `""`/`content`/`themes`/`i18n`；watcher 起不来不报错 | “改了什么”不重要——整站重读很便宜，而判断“这个事件影响哪些缓存”正是不想写的那段代码。`kite.yaml` 靠根目录递归盯到 |
| D211 | 12-05 | **`Site.extras: OnceLock<BTreeMap<String, Vec<u8>>>`**，访问器 `written()` | 对齐 Go `internal/serve/extras.go` 的 `sync.Once`：feed/sitemap 一个站只生成一次；`BTreeMap` 而不是 `HashMap` 是因为顺序免费去重 |
| D212 | 12-05 | **`Site.files: RwLock<HashMap<PathBuf, Arc<Found>>>`**（`>KEPT=1MB` 不存），访问器 `files()` | 静态文件是热路径上最贵的一次系统调用（铁律 #135）；1MB 这个阀是因为一张照片可能比站点其余全部加起来还大 |
| D213 | 12-05 | **`LAST_LOOK: AtomicU64`（ms，自 `SHARED_FROM: OnceLock<Instant>`）+ 锁外快路径** | 时间戳必须放锁外且**每次命中都刷新**，否则 RECHECK 只在“刚好 10ms 后”活一瞬（铁律 #133）；原子读是 1ns 级，读锁不是 |
| D214 | 12-05 | **`key()` 借用返回 `&'a str`（`trim_matches('/')`）+ `Site::names_a_page()`** | 路由查找是每请求都走的一段，为它 `to_owned()` 一个 `String` 是纯亏；而“有没有这一页”与“画出这一页”是可分的两件事（铁律 #134） |
| D215 | 12-05 | **`Found.packed: Mutex<HashMap<&'static str, Vec<u8>>>` 缓存压缩结果** | 同内容 → 同压缩字节，这是确定的；brotli q9 对 40KB 是 ~200µs，而拷贝 3KB 是 0.2µs。压缩后体积小，所以拷贝比零拷贝更简单且一样快 |
| D216 | 12-05 | **不做 `pagecache`（渲染完的页面）** | Go 那一层是因为它渲染慢（每请求 5.8ms），Rust 渲染只要 ~35µs——“别忘了那个缓存”不等于“也要那个缓存”（铁律 #137） |
| D217 | 12-06 | **`types::kinds()` 返回 `Result<Vec<Kind>, ConfigError>`，校验在 `kinds()` 里做** | 对齐 Go `Registry.Declare`（先校验后登记）：把校验放在产出 kind 的地方，调用方（`Project::open`/`render::site`/`items`）想忘记也忘不了；四条错误串（`unknown layout`/`unknown order`/`a kind is named by`/`the kind is declared twice`）13 组坏 `kite.yaml` 两侧逐字节同 |
| D218 | 12-06 | **`Order` 是 enum（`Date` 默认 / `Weight`），非法值在 `declared_ok` 里按原串判** | 先前的 `Kind` 只有合法值，所以“`order: size` 要报什么”只能看未解析的 YAML 原串；用 `as_str()` 回读原串，错误消息里的值跟用户写的一模一样 |
| D219 | 12-06 | **`by_weight` 的语义是 Hugo 的：有权重且非零在前升序，无/零在后，tie 按 title 再按 id** | 纯升序会让“没写 weight”的 page 排到最前（因为它当 0）；而 tie 没有定序则两次 build 可能不同字节——而“同一个站两次 build 字节相同”是这个项目的承诺 |
| D220 | 12-06 | **`neighbors()` 的索引顺序统一成“读序”（weight 升序 / date 反转成 oldest-first），prev=position-1、next=position+1** | 与 Go `planner.go::neighbors` 同构：两个方向的分歧只在“数组是怎么排的”，不在“prev 是哪个下标”；同时它使“反转列表”与“反转相邻关系”不可能冲突 |
| D221 | 12-06 | **Rust 主题 `base.html` 守 Go `baseof.html` 的空白：description 为空时显式输出 `{{ "\n  " }}`** | `{%-` 会剥掉整段连续空白（铁律 #138），“那两空格”只能显式写出来；行尾不是约定但空白是——浏览器看不见，字节看得见 |
| D222 | 12-07 | **`Site::of(root, config, drafts)` 是唯一的读站器，`open`/`open_for_build`/`open_as` 都过它** | 一个站只有一种读法，差别全在 `config`（variant 覆盖）与 `drafts`；分开写就会出现“serve 看到的站”和“build 看到的站”两份真话 |
| D223 | 12-07 | **`shown()` 就是 Go 的 `IsPublic`：drafts=false 时只认 `published`，drafts=true 全给** | build 与 serve 对“哪些页存在”必须同一张口，否则预览与产物会在同一篇草稿上分歧 |
| D224 | 12-07 | **`next_due` 在**读站时**就算好，存在 `Site` 上** | 它是站的一个属性（最早一篇到期的 scheduled），不是 build 的属性；serve 也要它（`/site` 答它） |
| D225 | 12-07 | **`draws_404()`/`drawn_404()` 分开：前者“这个站要不要写 404”，后者“写哪一份”** | 404 页不属于任何路由，但它的存在取决于“有没有内容”与主题是否提供模板；把它们塞进一个函数就只能二选一 |
| D226 | 12-07 | **build 拒 `Site.problems()` 非空（索引对不上的那些行）** | 与 Go 一致：半读到的站写出去，比不写更糟——产物会静默地少几页，而 `kite` 的承诺是“写了就是对的” |
| D227 | 12-07 | **`media()` 独立于 `Site::bundles()`：build 要“谁占了哪个文件名”，serve 要“这个 URL 给哪份字节”** | 同一个 bundle 在两个场景下的读法不同：build 要看**冲突全貌**才能拒绝，serve 只看**命中**；硬合成一个函数会让其中一边丢信息 |
| D228 | 12-07 | **`copy_theme` 对**内建**主题零输出（只有主题自带 static/assets 才拷）** | 内建主题的 CSS/JS 已经嵌在二进制里、由 serve 直接答；写一份出来只会多一堆无人引用的文件，还会让“输出文件数”两边不等 |
| D229 | 12-07 | **build report 的 JSON 用 `to_string_pretty` + 手写 `&<>` 转义，不用 serde_json 的 escape 开关** | Go `encoding/json` 的 `MarshalIndent` 把 `&<>` 转成 `\u0026`/`\u003c`/`\u003e`；serde 默认不转，而路径与文案里出现这三个字符是可能的（警告串里有） |
| D230 | 12-07 | **`Style` 由 `url.rs` 统一持有（`Style::of`/`Style::decorate`），`site.rs` 的 `address`/`paginate`/`output_of` 全部从它派生** | 两个字段决定风格（`site.urlStyle`/`build.output`），但它同时决定**链接**与**输出文件名**；各算一遍就会在 `extension` 风格下静默产出错的树且不报双主人（铁律 #143） |
| D231 | 12-07 | **`next_due` 只在**非 drafts** 构建计算** | Go `IncludeDrafts` 时 `NextDue` 是零值（`--drafts` 已经把将来的那篇写进去了，再说“它到期了”是自相矛盾）；本轮真把 drafts 泄漏进了 JSON，已修 |
| D232 | 12-07 | **`pin_notice` 在 build 开始前打印，`names_release` 与 Go `kitew.Release` 同规则** | 三段数字 + 可选预发布，`-dirty` 不算 release；dev 版（`None`）不打印。“哪个 Kite 会部署这个站”是**开始跑之前**就该知道的事 |
| D233 | 12-07 | **`build.stamp: false` 时不写 `kite-build.json`** | 对齐 Go `site.stampOf`：stamp 是给部署工具看“这是哪个 commit 的产物”，关闭它的站就是不想让产物带 git 信息 |
| D234 | 12-07 | **项目根靠 `project::find_root` 向上找 `kite.yaml`，不 canonicalize** | 与 Go `project.FindRoot` 同构；只看当前目录会让 `cd content/posts && kite build` 在两个实现里是两件事（铁律 #147） |
| D235 | 12-09 | **`kite new` 不预设 `slug`，留空交给 `create::settle`** | `settle` 的重名判断靠 `stored.slug == item.slug && stored.id != item.id`；命令行先填 slug 等于“我一上来就声称这个名字”，于是第二个同名标题变成拒绝而不是 `-2`。Go 侧同样留空（铁律 #149 同源） |
| D236 | 12-09 | **项目根的发现与那句建议共用 `project::open_root()`** | Go `openProject()` 供所有命令共用，`doctor` 与 `new` 的拒绝必然同文。`new` 一开始各写一遍就漏了 `\n\nrun 'kite init' to create one`（铁律 #150） |
| D237 | 12-09 | **`item::decode` 的错前缀用 `locator`，不用 `path`** | Go `Codec.Decode(t, loc, data)` 报 `%s: %w` 用的是 locator；bundle 下 `content/posts/x` 与 `content/posts/x/index.md` 是两个名字，前者才是条目的地址（铁律 #151） |
| D238 | 12-09 | **YAML 语法错的具体措辞不追平（已知不同）** | 它来自 `yaml.v3` / `serde_yaml` 内部，前缀与“被拒绝”已一致；追平等于维一张无穷的错误文本表。与 help/usage 同类（D7、铁律 #152） |
| D239 | 12-09 | **`--json` 一律 `to_string_pretty` + `\n`，不用 `to_vec`** | Go `writeJSON` 是 `json.NewEncoder(w)` + `SetIndent("", "  ")`，每层两个空格、末尾一个换行。紧凑 JSON “读得出”但不是同一份字节（铁律 #148） |
| D240 | 12-10 | **读过的页留在 `Published` 里，build 是唯一的失效器** | 每请求从 `public/` 读比内存渲染**更慢**（14,805 vs 16,838；c=64：16,585 vs 24,003）：`open+read+close` 三次系统调用比在已解析模型上拼模板贵，与 RETRO #135 同因。留一页的代价与 `Site.files` 完全同类，而失效不需要判断：换站点就换整张表（铁律 #155） |
| D241 | 12-10 | **watcher 只看 6 个输入，不看项目根** | 看根递归等于把 `public/`、`.kite/`、`.git/` 都算成输入，build 写 `public/` 会触发下一次 build。`stamp()` 同步补上 `static`/`layouts`（它原本就漏了，watcher 是唯一通知渠道）（铁律 #156） |
| D242 | 12-10 | **页面与静态文件用不同的 `Freshness`** | 页面：`Cache-Control: no-cache` + `ETag: W/"<len>-<mtime_ns>"` → 304；静态：`no-store`（Go 的原语义，逐字节对拍不能动）。**这是对 Go 的已知偏离**：Go 的页也是 `no-store`（铁律 #157） |
| D243 | 12-10 | **build 失败时 `forget()`，回落渲染** | 上一版“保留上一份好站点”会让作者看到自己刚改掉的旧页面。回落到渲染后他看见的是现在这份项目（与 Go 一致）；代价是一次 `Site::shared`，而那是出错路径（铁律 #158） |
| D244 | 12-10 | **`build::perform()` 拆出不打印的入口** | `kite build` 要打印报告，服务器后台重建不能每存一次盘就吐一行。`Written{site,out,prefix,style,next_due,report}` 把“写了什么”与“怎么念出来”分开 |
| D245 | 12-10 | **`next_due` 进重建循环** | 排期文章在 Go 侧是“每请求现算”自然出现的；一旦站点是构建产物，不同时唤醒就永远不出现。build 已算出这个时刻，只需在 `keep()` 里 `select!` 它 |
| D246 | 12-10 | **URL → 文件由 `style` 决定，不试三种拼法** | 先写成了“三候选 + 逐个 `is_file()`”，等于每请求 3 次 `metadata`。`style` 在 build 时已知，随 `Written` 带过来，普通情况只试一个名字，且用 `open` 而不是 `metadata`（铁律 #159） |
| D247 | 12-11 | **正文字节一律 `axum::body::Bytes`** | `Found.body`/`Found.packed`/`Extra.body`/`Site.extras` 全换掉。axum 已经转出 `bytes::Bytes`，不必新增依赖。范围请求从 `body[a..b].to_vec()` 改 `slice()`——一个 `Bytes` 是“一整块内存 + 一个窗口”，开窗口不搬字节 |
| D248 | 12-11 | **`encode::encode` 收 `&[u8]`** | 原来收 `Vec` 好让 Identity 与失败回退“原样退回”。但两个调用点都先判了 `encoding != Identity`，那两条胳膊根本没人走；改引用后调用点不用再为“字节还在不在我手上”纠结。回退改 `to_vec()` |
| D249 | 12-11 | **`published::names_a_page()`：查表定“是不是页面”** | 页面只写成 `.html`/`index.html`，所以“最后一段扩展名是站点认识的类型且不是 HTML”就不是页面，**不去 `open`**。之前 `rss.xml` 每请求一次必然失败的 `open`（2.7% 之差就在这里）。反向要求：“未知扩展名”算页面，否则 `v1.2-release` 这类带点 slug 会落到渲染慢路径 |
| D250 | 12-12 | **静态文件缓存的上限是总额，不是单文件** | `KEPT = 1 << 20` 是每个文件的上限，于是**1.4MB 的照片每请求重读一次**——正是缓存该避免的那种读。改为全站共 32MB（`Site.kept: AtomicU64` 记总重），超了就不存、不驱逐：猜作者下一张要看哪张图不是个值得作的猜 |
| D251 | 12-12 | **`If-Unmodified-Since` 比的是 `file.modified` 本身** | 原来是 `parse_http_date(http_date(unix))`——HTTP 日期精度是**秒**，所以写出去再解回来得到的就是 `unix`。删掉往返：`served()` 从 2,859 降到 1,463 ns。单测 `the_instant_a_date_names_is_the_instant_the_file_was_written` 把这个等价关系钉住，因为它在代码里是**看不见**的 |
| D252 | 12-12 | **`static_roots()` 进 `OnceLock`** | 它一个站不变，却每请求新建一个 `Vec` 加三个 `PathBuf`：三次分配去说一件自上请求从未变过的事。`static_file`: 785 → 611 ns |
| D253 | 12-13 | **`wrk` 不可用 → 自建 `loadgen` 与一族零业务地板** | `wg/wrk` 无二进制，`ae.c` 在 Windows 落 `select()`、上限 64 连接。工具：`loadgen`（tokio，keep-alive 复用、`-p` 管线、每请求延迟、状态直方图）+ `bombardier` 交叉校准（~100k 吻合）。地板必须**与待测服务同框架同拷贝语义**：`floor-rs`（1,000 rps 级裸 TCP）、`floor-tokio`（同一个 IOCP 泵）、`axum-floor`（最小 axum，`Bytes::clone()` 正文）。`axum-floor` 初版用 `to_vec()` 复制 23KB，导致 kite 显得比空服务还快 —— 这条坑写进铁律 #162 的同一条提醒里 |
| D254 | 12-13 | **`Files.answers` 按地址记答案，只记命中** | `HashMap<String, Arc<Found>>`，上限 `ANSWERS = 1 << 16`。miss 不记：miss 反正走 `render_page` 404 慢路径，且是爬虫唯一能无界增长的入口。落地时先试过 `Candidate<'a>` 借用枚举 —— **方向错误**：它无法表达 `rel/index.html` 的 join，且按地址缓存后分配本来就只发生一次，回退 `Vec<PathBuf>` 简单写法。实测这个缓存**不是在省查找**（减法探针：`of()`+`page_file()` 在噪声里），而是在省每请求的 `PathBuf` 分配 |
| D255 | 12-13 | **`FoundHeaders` 只存算出来的两个头，`Content-Type` 借表** | `etag`/`last_modified` 存 `HeaderValue`（算一次，之后是原子加一）；`content_type` **不进** `FoundHeaders`，改为 `kind_of()` 返回 `&'static str` 直接写进答案。曾把三个头全改成 `String`（理由：拷贝比原子便宜），实测**全面变慢**（CSS 5.31× → 4.38×）—— `String::clone` 是 `malloc`，在二十线程上过分配器 |
| D256 | 12-13 | **`kind_of()` 从 `'static` 表借用** | `content_type()` 保留为 `String` 包装给少数要 owned 的调用方；热路径（`names_a_page`、`served`）走 `kind_of` 零分配。表内键已小写，表外扩展名当页面（失败方向安全，§7-106） |
| D257 | 12-13 | **`encode` 的大小写比较就地做** | `negotiate` 用 `holds(value, word)`（`windows().any(eq_ignore_ascii_case)`），`text_like` 用 `TEXT_LIKE: [&str; 12]` + `eq_ignore_ascii_case`；原实现每请求各一次 `to_ascii_lowercase()` 分配 |
| D258 | 12-14 | **`described()` 返回原文（给 meta），`summary_of()` 返回读过 markdown 的纯文本（给列表与 feed）** | 直接把描述当纯文本交出，页面会露出 `*alone*` 与 `[docs](url)`，且 `&amp;` 被二次转义成 `&amp;amp;`；但把 `described()` 整体改成“读过”又会让 meta 标签里的星号消失——而 Go 保留它。同一个字段两个去处，必须两种读法（铁律 #173） |
| D259 | 12-14 | **`Site::shared_with(root, drafts)`；`Held` 元组加 `bool`** | 原 `shared()` 把 `drafts` 写死为 `false`，而底层 `Site::of` 一直支持它：断的是中间那段。**这个 bool 必须进缓存键**，否则带不带 `--drafts` 的两个服务器（或同一进程的两种启动）会共用一份站（铁律 #175） |
| D260 | 12-14 | **`serve --drafts` / `--open`；`kite run` = `Run::into_serve()`** | `run` 写成第二份 `run()` 主体会与 `serve` 漂移，而漂移的那个是作者每天用的。`--open` 在监听器绑定后调用平台命令（`rundll32`/`open`/`xdg-open`），不等子进程、失败只警告，“没有浏览器的机器”仍然能服务 |
| D261 | 12-14 | **`render::page` 直接收 `drafts`（不保留无参包装）** | 包装函数一旦没人调就是 `dead_code`；而“默认 `false` 的隐式入口”正是遗下 `--drafts` 那个洞的同一个形状。参数显式传到底 |
| D262 | 12-14 | **`init` 的四个固定文件用 `include_str!` 嵌入 `src/starter/`，直接从 Go 的 `internal/kitew/` 拷** | 它们是项目的一部分、属于作者；重写一遍就是赌自己能把 3279 字节的 shell 和 2932 字节的 YAML 写得一模一样。实测六个产出文件 SHA256 全同 |
| D263 | 12-14 | **`init` 不提问（无交互面试）**：只走 `--yes` 等价的默认路径 + flags | 当前会话的目标是“路能走通”；一个需要终端才能在 CI 里卡死的面试会在 Dockerfile 里永远等下去。Go 的 `interactive()` 也把管道当“没人可问”。交互层不阻塞能力层 |
| D264 | 12-14 | **`init` 不写 `kite.lock`（构建自源码时）**，并在报告里说为什么 | 与 Go 一致：`kitew` 在，但没有 release 可钉；`doctor` 报的是同一句“run 'kite wrapper'”。实测两边 `doctor` 输出逐字相同 |
| D265 | 12-16 | **索引器写在 `kite-index` 的 `write` 模块，用 Turso 写同一个 schema** | schema 已经是 `include_str!` Go 的 `schema.sql`；一个列在任一边变了就是编译失败或 dump 差异，而不是默默漂移。两实现同写同一个库，是“文件是真源、库是缓存”这个身位允许的 |
| D266 | 12-16 | **`meta_json` 自己写（`metajson`），不走 `serde_json::to_string`** | 两件 JSON 表达不了的事：日期要写成 `{"$time":"..."}`（否则模板拿到一个不能格式化的字符串），`8.0` 要留着 `.0`（否则读回来和 `8` 分不开）。键必须排序，不然同一个条目每次 reconcile 写出不同字符串 |
| D267 | 12-16 | **是不是时间交给 `time::parse` 判，一旦是就原样抄** | 重算成 UTC 会丢掉 `+08:00`——同一个瞬间、不同的字符串，而模板打的是作者写的墙上时间。Go 的 `time.Time` 记得解析时的时区。只有裸日期需要补 `T00:00:00Z`（铁律 #181） |
| D268 | 12-16 | **term 的 slug 用新的 `write::term_slug`，不用 `paths::slugify`** | `slugify` 为 URL 段设计，会把 `++` 吃掉；`C++` 于是变成 `c`、和 `C` 撞成一个。`term_slug` 只小写 + 折 `/` `空格` `\t` 成 `-` + 去首尾 `-`，其余字符原样留着，与 Go `content.TermSlug` 同构（铁律 #182） |
| D269 | 12-16 | **`id_taken` 用一次 `exists()` 分开“改名”与“复制”** | 旧路径还在 = 复制（拒绝，措辞沿用 Go）；旧路径没了 = 改名（旧行让位）。复制一个 bundle 目录会连 id 一起复制走，是作者很自然会做的事（铁律 #183） |
| D270 | 12-16 | **`reconcile` 遇到坏文件记 problem 并继续，不中止** | 与 Go 不同（Go 中止整个 `kite index`），这是有意的：运维上一个坏文件不该让其余所有文章从后台消失。缓存身位正好允许这么做（铁律 #184） |
| D271 | 12-16 | **索引在 `serve` 里跑在 `State::open` 之后、第一个请求之前** | 后台第一屏就是列表；第一屏空、第二屏满，是在对项目撒谎。失败不致命：front matter 有问题的项目照样要能发页面 |
| D272 | 12-16 | **`.gitattributes` 必须盖住每一处嵌入点** | `kitew` 被 Go 的 embed 和 Rust 的 `include_str!` 各嵌一次；只给 `internal/kitew/` 写 `eol=lf`，`autocrlf=true` 的机器就把 `starter/` 下的拷出成 CRLF，于是 `kite init` 在两个机器上写两种字节（铁律 #185） |
| D273 | 12-17 | **一个索引只有一个写入者，且必须是应答 API 的那一侧** | 双写实测不收敛：`database disk image is malformed (11)`、`SQLITE_BUSY (5)`。这不是重试能解决的竞争——Turso 与 Go 的 SQLite 在 Windows 上连同一个 WAL 库的 `-shm` 都共享不了。提醒：本行最初写的理由（“`POST/PUT /contents` 未搬，写 API 仍在 Go”）**是错的**——写路径早在 S31–S35 就搬完了（`crate::create::post`/`update::put`/`trash::delete`），S52 已实测 `--impl=rust` 下 POST 返 201、GET 立即 200。去抖 120ms 那一步才是 e2e 404 的真因（D276）。**结论（谁写索引）仍成立**，因为它只依赖“一个文件一个写入者”，不依赖写路径在哪里。判据是 `--exit-with-stdin`：Go 起子进程时带它，独立 `kite serve` 不带（铁律 #186、#191） |
| D274 | 12-17 | **读句柄的生命周期是一次查询，不缓存 `Database`** | Turso 的只读句柄仍映射 `-shm`，活过它那一次查询就让 Go 写入者拿到 `database is locked (5)`。`ReadModel` 只存路径，`reader()` 每次 `Builder::new_local(path).read_only(true)` 开→查→drop（铁律 #187） |
| D275 | 12-17 | **不用 `experimental_multiprocess_wal`** | 试过：500 错误 + 更多 BUSY，比不用更糟。只读跨实现读 WAL 是可用的正路 |
| D276 | 12-17 | **watcher 的去抖与 Go 同为 120ms** | 原来是 250ms。`textOf(id)` 这类“写完立刻读”的调用在 250ms 窗口里读到旧索引，e2e 于是 404。不是性能取舍——是同一个客户端问同一个服务器，两个实现该给同一个答案（铁律 #188） |
| D277 | 12-18 | **“谁写索引”用显式 `--omit-index`，不用 `--exit-with-stdin` 推断** | 子进程这个身份不能回答它是不是应答者：一个转发所有请求（包括写）的父进程，等于把索引留给了没人。S52 之前 `owns_the_index()` = `!exit_with_stdin`，两者在 e2e 里恰好一致，但都是间接的。`--exit-with-stdin` 退回它的本职（父进程没了就退出）。**行为零变动**，变的是这句话从推断变成声明（铁律 #191） |
| D278 | 12-19 | **空目录建站归 `kite run`，不归 `kite serve`；它是独立服务器，不是真服务器的一个 mode** | 两条都是“行为归属”的判断。第一条：第一次运行是一个**动作**（作者的第一次），不是服务的一个属性——一个“看站”的命令不该在作者没要求的地方造一个站（铁律 #198）。在 Rust 里它是 `Serve` 上一个 `#[arg(skip)]` 字段，只在 `Run::into_serve` 里置 true，而不是第二个子命令：除这一条行为外，两者完全相同。第二条：真服务器是从一个项目里打开的，而这台的意义恰好在于**还没有项目**——它没有页面层、没有主题、没有 watcher，别的 API 一律 503（不是 501：501 是“没搬”，503 是“现在做不了”）。两条合成一件事：**第一次打开不该要一个已经存在的项目** |
| D279 | 12-19 | **live-reload 的注入在框架层（`Pages::injected`），不在 renderer** | 页面在 Rust 里有三个来源：build 写盘的、请求时现画的、404。三处都是**浏览器在读**，所以注入点必须比它们都高；放在 renderer 里就只能盖住现画的那一条。只对 `text/html` 注入也是同一个理由：`rss.xml` 里一段 `<script>` 不是脚本，是内容 |
| D280 | 12-19 | **`Events` 手写 `futures_core::Stream`，不为一条流引入 `tokio-stream`/`async-stream`** | 它只做三件事：先发一句 greeting、在 `Receiver` 有信号时发一帧 reload、空闲到 25s 发一句 ping。用两个依赖去表达这个，是把一个可读的状态机换成一个宏。依赖只加 `futures-core`（lock 里已有） |
| D281 | 12-19 | **写后重建请求携带回执，handler 等唯一 builder 的下一次 pass** | S52 已实测过“写 handler 内联 rebuild”的后果：两个 builder 在同一个 `public/` 上交错写，`watching.spec.ts` 每次红得不一样。但只发信号不等也不行——`editor.spec.ts` 会因为读不到刚存的 id 而 404。把 `oneshot::Sender` 放进 channel 消息里，去抖窗口内把所有等者的回执收进一个 `Vec`、一次 build 后统回：**一个 builder、一个 schedule，且一个保存被回答时磁盘已经进了站** |
| D282 | 12-19 | **zip 的压缩字节不是约定，解开之后拿到什么才是** | Go 的 `compress/flate` 与 `flate2` 对同一个输入产生不同字节（3696 vs 3343），而两边都能解开。zip 规定了怎么解，没规定怎么产生。所以 `theme pack`/`plugin pack` 的对拍**不比归档的 sha256**，而是两边互相解对方的包并比解开后的文件。代价：归档的字节不同，；收获：两边打出的包能互相安装（已实测 Rust→Go 与 Go→Rust 双向 8/8、2/2） |
| D283 | 12-19 | **pack 的 zip 容器自己写，不引 `zip` crate** | 读的 `unpack` 已经自己写了（刻意不信任何声明：大小按字节数、路径查越界、非普通文件拒）。写的如果引一个 crate，就变成“两个 crate 彼此同意”，而这单要证明的是“与 Go 的包能互换”。容器写出 data descriptor（flags 位 3）+ `0x5455` 扩展时间戳，因为流式打包在吐字节前不知道大小和 CRC |
| D284 | 12-19 | **打包的每一个不确定源都要么写死要么排序** | `packedAt` 是常量（Go 侧就是），条目名排序、目录递归排序、压缩级别固定。一条单测钉三件事：两次打包字节相同、倒序插的同一个 map 也相同。理由在 Go 的注释里：sha256 要能命名一个版本 |
| D286 | 12-20 | **`Theme::new` 带 name：内置 → `themes/<name>` → 站点 `layouts/`** | 与 `static_files.rs::static_roots` 的既有语义对齐。改动前 `theme.name` 一次都没被读过，`theme.name: bogus` 静默画成内置主题——**把错误变成产物，比报错更坏** |
| D287 | 12-20 | **Go 语法的主题显式拒绝，判定看 `layouts/` 目录在不在** | 两个引擎的目录布局与语法都不同（Go `layouts/` + `html/template`；Rust 顶层 + minijinja），不能共用一个主题目录。用磁盘形状判定并给出完整句子，好过让模板解析失败在第 37 行 |
| D288 | 12-20 | **主题失败分两类：`Nowhere` / `Unusable`，前缀由类型决定** | Go 用两段代码表达（`themeFS` 的错误裸返，`theme.Load` 的错误加 `themes/<name>: `）。`theme list` 走不加前缀的那一段。一个 `anyhow::Error` 表达不了这个区别，所以它是枚举 |
| D289 | 12-20 | **消息是约定时，“哪个语言说话”也是约定** | Go 的 `syscall.Errno` 打印固定英文（中文 Windows 上也是），Rust 的 `io::Error` 跟随 locale。`said()` 把 `NotFound` 等几类映射成 Go 的句子，否则同一份输出随机器语言变化 |
| D285 | 12-19 | **三方库可以用，自研不是目标**（用户显式解除约束） | 判断顺序：① 依赖树里已有 → 直接用；② 离线可得 → 加；③ 都不成 → 自己写。本轮临时换掉的两处：逐位 CRC → `crc32fast`（已在树中，字节零变化）；重写的 sha256-hex → 复用 `apps::client::sum`。**手写 zip 容器（D283）保留，理由是 `zip` crate 不在离线树里，不是偏好**——将来能联网时应该重新评估 |
| D293 | 12-21 | **注入模板跨引擎只桥两件事：前导点与单参数调用**（`as_jinja`） | Go 写 `{{ .Settings.x }}`，本引擎写 `{{ Settings.x }}`；Go 写 `{{ asset "x.css" }}`，本引擎要括号。这两条是一个“只读值”的注入的**全部内容**，所以桥它们让插件包在两个生态里都能用。`{{ if }}`/`{{ range }}`/管道是两套语言，桥不了，也不桥：解析时带着引擎自己的句子失败。**半懂不懂的兼容比不兼容更坏**（铁律 #213） |
| D294 | 12-21 | **注入器在 `Site::of` 里建，失败进 `problems`；渲染失败退成 404** | 打不开的插件（目录/清单不符、`at` 缺失、模板语法错）在**读站点时**就成立，所以它是一行构建问题，不是第一次访问该页时的惊吓。`apply` 失败则整页不发布，改答站点的 404：一页带半个插件的 HTML 既不是主题画的，也不是插件想给的。**两种失败都是响的** |
| D295 | 12-21 | **`asset "x.css"` 指向 `plugins/<id>/x.css`，没有 `assets/`** | Go 是 `links.Rel(path.Join(plugin.Dir, id, name))`。直觉会写成 `plugins/<id>/assets/<name>`——那样在 Go 侧指向一个不存在的文件，而页面上只是图片不显示。**地址是约定，路径拼法是约定的实现**（铁律 #214） |
| D296 | 12-21 | **404 也注入：`pages: [notFound]`** | Go 的 404 是一个 target，走同一条 `TransformHTML`。Rust 的 404 有三处出口（`answer` 未命中、`answer` 渲染失败、`drawn_404`），三处都过 `not_found_injected`。页在 `answer` 里漏掉 404 是对拍抓出来的（`public/404.html` 一边有注入一边没有），不是想到的（铁律 #215） |
| D297 | 11-27 | **“搬了多少”要能跑出来，不能写成句子** | 三条判据各自可执行：命令看 `--help` 的行、API 看是不是 501（未搬的 handler 自己会说）、字节看两棵树的 SHA256。第二轮 `api-cover` 抓到 19 条 501，其中 `GET /themes`/`GET /plugins` 是两个**可见页面**不是边角；“还剩 ~17 条命令”这种句子以前掩盖了这件事 |
| D298 | 11-27 | **`generated` 在插件注入之前施加（次序是字节，不是风格）** | Go 的次序是 hook 注册序的产物：`builtin.Register` 用 `DefaultPriority`(100)，插件注入用 `101+i`，总线按 `(priority, order)` 稳排 → credit 永远先写。Rust 原来 `generated(injected(…))`，两边各自都对、合起来错。修法是把它写成 `injected(generated(…), …)` 并在 `not_found_injected` 里同样次序，单测断言“谁在前”而不只是“有两行”（铁律 #215/#216） |
| D299 | 11-27 | **一个用不了的主题/插件照样进列表，带 `problem` 一列** | 从列表里消失，owner 看到的是“目录在、页面上没有”——最难排查的形状。`themes::info` 与 `theme list` 共用一个函数，所以命令行与 studio 不会给出两种答案；坏主题的 `screenshot` 留空表示“没有可服务的地址”，不是“没截过图”（§7-146） |
| D300 | 11-27 | **studio 的 i18n 与渲染器的 i18n 是两个模块（`packs.rs` vs `render::i18n`）** | 同一个 `i18n/*.yaml`，两种读法：渲染器要**合并**（缺词回落到英语，页面上不能出现空字符串），列表页只要**这一种语言的包**、没有就照清单原文写。一个带参数的函数会把两种语义压成一个，于是“回落到英语”会悄悄漏进描述里 |
| D301 | 11-27 | **Rust 不模仿 Go 在坏主题截图上的 nil panic** | `internal/api/themes.go:83` 在 `one.Theme == nil` 时仍解引用；标准库把 panic 关在一个连接里，客户端看到的是断连（curl 的 `000`）。模仿它要**刻意写一个会 panic 的分支**——那是唯一一种“为了对拍制造 bug”的写法。Rust 答 404 并说清为什么（§7-148） |
| D302 | 11-27 | **`layouts_for` 的空 kind 是“全部”，不是“没有 kind”** | Go 的 `layoutsFor` 写 `if kind != "" && !l.ForType(kind)`；Rust 原来直接 `.filter(for_type(kind))`，于是只给 `page` 的 `links` 在详情里静默消失（155 字节）。`for_type("")` 自己的语义没错——错的是调用点把 `""` 当成了一个 kind（§7-149） |
| D303 | 11-28 | **读索引的旗标跟着“谁写这个文件”走，不跟着这一次查询走** | Turso 每进程每文件一个 `Database`，`lookup_in_registry` 把已有对象交给下一次 open，不管它要什么旗标。于是“读永远 read_only”在 `--impl=rust` 下让本进程自己的写开拿到只读对象（`database is readonly`），那一趟 reconcile 整段丢。`ReadModel::new(path, writes)`，`read_only(!self.writes)`；判据是单测“读持有中写入者仍能开”（铁律 #219、§7-152） |
| D304 | 11-28 | **“会不会被编辑”是渲染器的入参，不是后处理** | 页面在压缩之后被注入脚本、再删掉 `Content-Encoding`，结果是压缩流后面接一段脚本——读者从未被告知这是压缩。修法是把 `Sent::{Negotiated, AsIs}` 从调用方（`Pages::sent()`，有 hub 则 `AsIs`）一路传到 `drawn`/`served`；`injected` 只断言“没被压缩”，不再摘编码。**“把压缩的名字摘掉”不是解压**（铁律 #221、§7-154） |
| D305 | 11-28 | **开关也要向下传：`admin` 与 `write` 一起进子进程** | `--impl=rust` 的父进程把 API 路由给子进程，子进程就得挂同一套 API。S54 把 studio/api 的挂载变成 `--admin` 旗标，而 `StartImpl` 没跟——父进程路由、子进程答站点 404。`StartImpl`/`StartImplOn` 收 `writable, admin`，`serve` 把 `admin` 传下去（铁律 #220、§7-153） |
| D306 | 11-28 | **交接测试的证人是“仍然 501 的那条路由”，不是“当初那条”** | `GET /api/v1/site` 在测试写下四小时后就答了 200，断言却留了 4 天。这条测试绿着时它证明的是路由表，不是交接。证人换成 `POST /api/v1/site/pin`（本轮仍 501），并写进铁律：**每搬一条路由，交接测试的证人要换一条**（铁律 #222、§7-155） |
| D307 | 11-28 | **连 GitHub 的规格就是顺序：问完再写，所以拒绝是免费的** | `PUT /github` 一次造出一堆状态（token 文件、remote、两个 workflow、首提、push、Pages）。把每一个能拒绝的问题都排在第一个落盘动作之前，于是“拒绝”之后项目逐字节不变——测试用 5 种拒绝断言 `.git`/`.github`/`.kite/secrets/github.json` **仍然不存在**。反过来的写法（先 `git init` 再问）会让失败留下半个站（`publish/connect.rs`、§5.56） |
| D308 | 11-28 | **`Done` 报的是做过的步骤，不是结论** | `["init","remote","workflow","commit","push","pages"]` 里只列真正做过的那几步、按做的顺序。一个只到 `commit` 的面板说“已连接”，作者就得自己猜第五步。**Pages 开不起来是 warning 不是 refusal**（`github_pages`）：站已经推上去了，而作者能修的东西写在 `fix` 里（`wire::GitHubState.done`、§5.56） |
| D309 | 11-28 | **环境里的 token 赢，且不能被 body 覆盖** | body 给了另一个 token 是 `github_token` 拒绝，而不是“用它试试”。部署的 token 是容器所有者的意志，一次 connect 悄悄用别的就是拿别人的身份推东西。Token 也不进命令行、不进 `.git/config`：走 `GIT_CONFIG_KEY_n=http.{host}/.extraheader`（`GIT_CONFIG_COUNT` 从进程环境里已有的数往上数）（`publish/connect.rs::credentials`、§5.56） |
| D310 | 11-28 | **对拍的缝可以不齐，但必须写出来** | 连 GitHub 的成功路径要假 API，而 Go 的 serve 指不过去，所以 Go/Rust 对拍只覆盖“第一次网络请求之前”的 7 条拒绝（逐字节）；成功路径由 Rust 自己的 E2E（假 API + 真 bare 仓库 + 真 `git`）证明。**一处“对拍比单测窄”的地方，写进文档，不让它看起来像覆盖了全部**（§5.56） |
| D311 | 11-28 | **读不懂的账号文件是错误，不是“没有账号”** | 两个**读**（`GET /github`）可以用“没 token”回答一个手改坏的文件；而 connect 马上就要重写它——把读不懂的东西覆掉，是让人丢掉他本来想留的东西。Go 的 `readAccount` 一直返回 `git: .kite/secrets/github.json: …`，Rust 上一轮抄窄了，本轮对齐（`publish/github.rs::read_account`） |
| D312 | 11-28 | **测试缝是环境变量，且只读一次** | `KITE_GITHUB_API` / `KITE_GITHUB_HOST` 对应 Go 的 `Options.GitHubAPI`/`GitHubHost`；`Options.env` 是 `Box<dyn Fn>` 参数，不是 `std::env`——一个要改进程环境才能证明自己写对了的测试，是在替同一个二进制里的所有其他测试改环境。这两个变量**跑 Kite 的人永远不设**（`publish/connect.rs::Options`、`publish/github.rs::api/host`） |
| D313 | 11-28 | **导出就是构建：它不给站点留第二个看法** | `POST /export` 先 `build::perform` 到自己的临时目录，再把文件读回来打包——不查索引、不自己扫目录、不自己算 URL。于是导出与 `kite build` 在“哪一页、叫什么、多少字节”上不可能分歧。代价是一次整构建；换来的是**导出不会搬出一个索引会拒绝的站**（而这正是本轮 bug E 的样子）。失败文案里的临时目录名换成 `export`（`export.rs::pack`、§5.57） |
| D314 | 11-28 | **BOM 只剥一次，所有读者共用那一次** | 一个带 `EF BB BF` 的 YAML 在 Go 上正常、在 `serde_yaml` 上被读成**文档边界**（于是 ≥2 个顶层键 = 两份文档 = 拒绝）。规则只有一份：`kite_site::yaml::strip_bom`，config/config、`theme.rs`、`plugin.rs`（两处）、`lock.rs`、`release.rs`、`packs.rs`、`render::i18n` 都调它。**不要在调用点重新写 `strip_prefix('\u{feff}')`**——第七个读者会忘（§7-158） |
| D315 | 11-28 | **id 的归属规则也只有一份（`kite_site::claim`）** | 构建扫目录时没有“别人已经认领了这个 id”这个概念，索引用自己的 `id_taken` 有——于是同一个项目在两条路上两种答案。`claim::check(id, path, &mut BTreeMap)` 让两者共用一句话：`NO_ID` 裸句、duplicate 带 Go 的 `content: ` 前缀。**拒绝的句子就是契约**，所以它不写成两条相近的字符串。Doctor 的 `duplicate_ids` 保留自己的措辞（它是报告，不是拒绝） |
| D316 | 11-28 | **包写入的那一半是 `package::put`/`package::remove`，不是两个 handler** | 主题与插件的写面做同一件事（写文件、改 `kite.lock`、删时一起删），而它们的拒绝句子**经 API 到达客户端**（Go 的 `content: invalid: …` / `content: not found: …`）。写成两个 handler 就是两套规则两套句子，漂移只会出现在其中一边。`Refusal` 三个形态对应三个状态：400/404/500。抽的是规则，不是文案（§5.58） |
| D317 | 11-28 | **一个要装的包，先读它的词包再落盘** | Go 的 `theme.Load`/`plugin.Load` 里都有 `pack.Load`，所以 `i18n/` 读不出来的包在 Go 上装不进去。本轮之前 Rust 只读过**已装**主题的词包，于是“装进去就描述不出来”的包会先落盘。`packs::check` 在 `installable` 里跑，与 D300 的读法同一个（`read_one` 服务目录与归档两种来源）。**可以在装的时候失败的检查，不要留到描述的时候**（§5.58） |
| D318 | 11-28 | **上传的包不落盘也要能描述（`Where::{Builtin, Dir, Files}`）** | 409 的 `uploaded` 是“你发来的那一个”，它不在磁盘上；先写再读回来会让一次拒绝留下半个主题，而把描述写两遍会让 201 与 409 描述两种样子。同一个 `describe` 对三种来源（二进制、目录、归档字节），截图判定与词包也跟着它走。**一个拒绝不该造出它拒绝的东西**（§5.58） |
| D319 | 11-28 | **Go 的 `layouts/` 检查不抄** | Go 的 `theme.Load` 要求清单声明的每个 layout 在 `layouts/` 下有模板；本侧的主题是模板在目录顶层（D287）。抄它就会拒掉本侧能画的主题、放过本侧不能画的。不抄的理由写在 `theme::installable` 的注释里，不默漏（§5.58） |
| D320 | 11-30 | **一个声明了 hook 的插件：本侧装得进、跑不了** | Go 的 `plugin.Load` 会编译 WASM 模块，所以一个 hook 声明错的插件在 Go 上装不进去；本侧不跑 hook，所以只写不跑。于是一个在 Go 上会被拒的包，在本侧会装进去并在列表里写出 `problem: this build runs no hooks`。与 D319 方向相同、与 D310 相反；**两个方向都要写出来**，否则下一轮不知道该补哪一头（§5.59） |
| D321 | 11-30 | **页面级的 `Cache-Control` 偏离仍然成立（D242），但它现在是被测到的** | `sameFile` 把页面的头也一起比，于是一次新加的对拍红了三条（`no-store` vs `no-cache`+`ETag`+`Last-Modified`）。查下去它是 S45 用户拍板的偏离（§7-100）：页面层 `no-cache`、API 层逐字节。改法是“比页面只比状态与字节，头写进注释”，并用两个真二进制量出来（`page-hdr-cmp.ps1`）。**一条没人比过的断言不是“通过”，是“没测”**（§5.59） |
| D322 | 11-30 | **`X-Forwarded-Host` 是反代的义务** | origin 检查比的不是这台服务器答的 host，而是**调用方问的 host**（Go 的 `net/http` 也是这样）。子实现在代理后面，看到的 `Host` 是代理的；不把原来那个 host 传下去，它就会拿页面自己的 origin 去比代理的名字，于是 studio 自己的每一次写都会被拒。这是本迁移里 Go 侧净增行的第二处（第一处是 D118） |
| D323 | 11-30 | **词条的三条共用 `kite_site::term` 与 `codec::change_term`** | 路由只做“读/改/去掉”的编排：slug、名字、其它写法在库层，一个文件怎么改在 codec 层。三个 handler 各写一遍这两个规则，漂移只会出现在其中一边（铁律 #225 的第四个执行，§5.60） |
| D324 | 11-30 | **集合对象的 `If-Match` 比的是集合的指纹，冲突时 409 带回当前指纹** | 词没有自己的记录（D3），所以一个词的版本只能是“哪些条目、各自的 revision”的摘要（`term:` + sha256 前 16 字节）。Go 在 stale 时答 409 并带上当前 ETag，本侧照办——客户端能直接重试，不必再读一遍（§5.60） |
| D325 | 11-30 | **`Stale(当前指纹)` 与 `Changed` 是两个拒绝，不是一个** | 前者是“你拿的不是现在的集合”（能算出现在的指纹，带回 ETag），后者是“检查通过之后、写之前文件变了”（算不出，不带 ETag）。两侧状态码与句子相同，唯一的差别是那个头——而它恰好是客户端下一次请求需要的那个值（§5.60） |
| D326 | 11-30 | **`excerpt_of` 在 `kite-index` 里只写一遍** | `upsert` 与 API 的投影都是一个条目的摘要表，而一个从文件作答的接口必须算出索引一秒钟后会写下的同一个字符串；两处各写一次，“改完马上读”就会有两条正确的答案（铁律 #228、§5.60） |
| D327 | 11-30 | **`{param}` 永远不匹配空段（Go 的 mux 是规格）** | 词条名里可以有斜杠，所以“一个段从哪到哪”第一次变成必须回答的问题；查下去本侧的 `matches()` 把 `/contents/` 当成了 `/contents/{id}`（id 为空）。修的是匹配器，不是某条路由，因为所有 `{param}` 共用它（§5.60） |
| D328 | 12-01 | **`kite_site::term::slug` 是唯一的词 slug 规则** | 四份副本（`db.rs`、`render/site.rs`、`kite-index/write.rs`、`kite-site/term.rs`）里前三份结论对、第四份错（`to_lowercase()` 是 Unicode 折叠，`ÉTÉ` → `été`），而错的偏偏是 `terms.slug` 这一列的唯一写手。删三份、19 处生产调用点改读一份。**一份规则写 N 遍，漂移的只会是没有证人的那一份**（铁律 #229，§5.61） |
| D329 | 12-01 | **`kite-index` 自己跑 git，且任何失败都等价于“没答”** | Go 的 `Reconcile` 在 stat 走查之外还会为 `git diff prev..head -- content` 说变了的文件强制重读。一次 checkout 可以把文件换成同尺寸、同 mtime 的字节，所以 stat 不是权威。`git.rs` 的 5 秒超时、抽干管道、`GIT_TERMINAL_PROMPT=0`/`GIT_OPTIONAL_LOCKS=0` 逐项对上 `git.go`；不是仓库/没装 git/exit 非零/超时/非 UTF-8 全部算 `None`，因为 stat 走查仍能盖住（§5.61） |
| D330 | 12-01 | **比 ETag 的“数字”还是“形状”，取决于两侧文件是否逐字节相同** | `sameTermRead` 要求两个 tag 逐字符同，只适用**两侧文件逐字节相同**的读（本轮 7 处）；一次各自发生的写（删除各自登 `deleted_at`、可能落在不同秒）之后，两个 revision 本就不同，比的是标签的形状（`sameTermAnswer`）。把它写成“两个 tag 必须不同”是猜时机（CLI 与子进程常落在同一秒），所以不那么写（§5.61） |
| D331 | 12-01 | **`rebuild` 清 `meta.git_head`，不清 `meta.schema_version`** | Rust 的 `rebuild` 原来写 `schema_version = ""`（Go 写的是 `git_head = ""`）。空 `schema_version` 会让下一遍打开数据库时判“版本不符”、丢库重建，等于把一次 rebuild 变成两次；而旧 head 留在全量重读旁边，会让下一遍再 diff 同一批文件一次。（§5.61） |
| D332 | 12-01 | **`POST /site/pin` 的问法是按固定顺序的三个问题，顺序就是规格** | 先 read-only（不读任何东西）→ 再“二进制有没有名字”（不碰网络）→ 最后才取摘要。Go 的 `handlePin` 就是这个顺序，而它保证了两件小事：只读部署上的源码构建答 `read_only` 而不是 `conflict`；而一个源码构建永远不会因为网络慢而先答 500（§5.62、铁律 #226） |
| D333 | 12-01 | **取摘要失败分三类而不是两类** | 404 = 这个 release 从未发布（409 `no_release`，句子是 store 的 `no such release: Kite <v> was never released`）；**200 但清单里没有本 release 的归档**与**其余一切失败**（500、网络断、线程消失）都归“答不出摘要”，于是只钉版本 + `checksums:false`。多出来的第三类是 Go 的 `kitew.Pin` 原本就有的：`bytes.Contains(data, "  kite_<v>_")` 不是装饰 |
| D334 | 12-01 | **钉子的写不复用 `package::write_lock`** | 后者是 private 且会“空则删文件”；一个钉子永远非空（`kite:` 这一个键就在），所以两个写法的产物逐字节相同。这不是“懒得复用”，是“复用会多一条不可能走到的分支”。取摘要那次读取则必须照抄 Go 的两处边界：`take(1<<20)` 是截断不是拒绝，搜索在字节上而不是重新解码的文本上 |
| D335 | 12-01 | **答复是刚写下文件读回来的 `KiteRelease`，不是那个 pin** | 与 `/site` 的答复同一个投影（`KiteRelease::of`），所以 studio 不必再发一次请求就能重画面板；而“写完之后立即读回”也让这条路由顺手验了自己的写（对比 D323 的词条投影：同一个道理，同一把尺子） |
| D336 | 12-01 | **需要一段网络的测试：先问二进制，再定地址，最后起子进程** | `serve.StartImplOn` 不传 `Env`，子进程继承**启动那一刻**的环境；而 `KITE_DOWNLOAD_URL` 要按 release 拼。第一版把这顺序写反了还加了一条“补救断言”——删掉它测试仍然绿，这就是该删的理由（铁律 #231、§5.62） |
| D337 | 12-01 | **一个端点问"A 还是 B"不是风格：它报告的是哪件事** | 替换单个附件先问读者（`content: not found: {id}`），删除先问存储（`content: not found: media owner {id}`）。两个句子都照抄，因为作者要做的下一步不同；把它们统一成一句会让一条路由报告另一条对象的状态（铁律 #233） |
| D338 | 12-01 | **替换是一次查找，不是一次选择** | 名字必须已在包的清单里，否则 404 `this item keeps no file called {name}`；上传的名字只贡献字节与 `same_kind`（小写扩展名相等**或** mime 相等），所以 `.jpeg` 能替换 `.jpg`。允许"改名替换"等于让一个 PUT 变成 POST，而它的地址里没有新名字 |
| D339 | 12-01 | **删除是幂等的，于是 204 的意思是"现在没有这个文件"** | `remove_file` 宽容 `NotFound`，与 Go 的 `os.Remove` 后忽略不存在同规则；第二次 DELETE 不报 404——那个 204 描述的是**删除之后的状态**，不是"这次删除做了事" |
| D340 | 12-01 | **`kite list -j` 的键是那个命令的协议，不是格式化偏好** | Go 的 CLI 序列化内部 `content.Page[content.Summary]`：`Items`/`NextCursor`/`HasMore`，每条 `ID`…`ModifiedAt` 字段全在，空 map → `null`，零时间 → `0001-01-01T00:00:00Z`。与 API 的 `omitempty` 是两套约定；把 API 形状当命令行形状，对拍 85 行里错 84 行（铁律 #234、§5.63） |
| D341 | 12-01 | **数字的文本需要另一个序列化器** | Go 把 `float64` 写成 `8`/`1e20`=`100000000000000000000`/`1e-7`；`serde_json::Number` 保不住（`1e20` 读回来变 `1e+20`）。办法是打开 `arbitrary_precision` 让 `Number` 留住原文，再由 `meta::go_float` 按 Go 的分界（`1e-4 ≤ |x| < 1e21` 用十进制，否则指数带符号）算出文本（铁律 #235） |
| D342 | 12-01 | **cursor 的值个数与 sort key 个数不等时必须拒答** | Go 答 `content: unsupported query: cursor does not match the sort order`。Rust 的 `cursor_clause` 原来返回 `None`，于是它安静地答了第一页——**一个"多安静"的差别，只要它改变答案就是契约**（§5.63） |
| D343 | 12-01 | **malformed cursor 的内层措辞是实现自己的** | 对拍只比 exit code（=1）与前缀 `kite: content: malformed cursor: `，解码器自己的那句话不抄。这与"键是契约、值是噪声"同一条规则（D4）：能被脚本读的是前缀与退出码，不是语言内部的诊断文本 |
| D344 | 12-01 | **不给要拆的架子换梁** | `TestTheRustApiIsServedByAChildProcess` 的"尚未移植"见证已经被搬完，它现在断言一个不存在的事实。修它的两条路：换一条新的 501 见证（但没有 501 了），或删掉那个文件（但它测的 `--impl=rust` 还没退役）。**取第三条：让它红着、写进文档**——它红的原因正是它该消失的时刻（§7-174） |
| D345 | 12-01 | **取不到不是不能做，取决于做完之后还能不能兑现承诺** | `kite wrapper` 的第三条结局看起来像失败：`checksums.txt` 取不到。但版本仍能钉、`kitew` 仍能跑（它用 release 自己服务的清单校验下载），所以这不是拒绝，是一次**更弱的成功**——照做，并把弱点说出来。写成拒绝会让一台没有网的机器写不出项目（铁律 #236） |
| D346 | 12-01 | **同字节不等于什么都不做，模式是内容的一部分** | `kitew.Write` 的四种情形里第三条反直觉：字节对、模式错时要 `chmod` 并报告"这个文件变了"。`kitew` 以 `sh ./kitew` 跑，一次丢了可执行位的 checkout 就是一次坏的部署。Windows 上没有模式，于是"字节对"就是"什么都不做"（铁律 #237 是它旁边那条：搬走的规则要在原处删掉） |
| D347 | 12-01 | **`--all` 与面板的按钮必须是同一份路径清单** | `kite publish --all` 的路径取自 `publish::repository`，也就是回答 `GET /publish` 的那个函数。命令自己实现一遍 `git status --porcelain` 会让"发布什么"有两个答案；对拍里 `--all` 不带 `notes.txt` 这条绿，正是因为那份共享是真的 |
| D348 | 12-01 | **停下来的句子只写一次** | `Stop(String)` 而不是枚举：一次发布在印完计划之后停下的，**计划就是它的解释**，剩下那一句是给脚本读的。若枚举里再加一个"已说过了"的分支，同一个原因会被打印两次，而第二次永远不会与第一次一致 |
| D349 | 12-02 | **帮助与补全比"行为"，不比"文案"** | cobra 与 clap 的模板不同（`Available Commands:` 对 `Commands:`、`Use "kite [command] --help"` 对 `Options:`），补全脚本 426 行对 736 行。要逐字节就得在 clap 旁边再写一个 cobra 渲染器，服务的是一个即将删掉的参考实现。所以比的是：退出码、答案在哪条流、未知题材的处理、`completion` 无参时列出四个 shell。`build` 与 `doctor` 的摘要为 Go 那句，进 `alignedHelp` 名单，漂移即失败 |
| D350 | 12-03 | **`--addr` 收两种拼法，`host:port` 优先** | Go 的 `--addr` 是 `host:port`（`resolveAddr` 非空即原样返回、根本不看 `--port`），Rust 一直是裸主机名。当 Go 退场、`docs/reference.md` 与 `docker/entrypoint.sh` 都用 Go 拼法时，这不是"两种写法各用各的"，是"镜像启动即死"。收两种是**单向超集**：没有一条 Go 命令行会被 Rust 拒绝。Go 拒绝裸主机这件事作为差异被测试断言，没有伪装成 parity |
| D351 | 12-03 | **只留一个 Dockerfile、一个镜像工作流，而且它是 Rust 的** | 用户要求"只要 Rust 版本"。两个 Dockerfile 并存意味着 `docker build .` 有两个答案；两个镜像工作流意味着 `:latest` 有两个来源。旧 Go Dockerfile 与并存的 `rust-image.yml` 一并删除，`docker.yml` 改成 Rust + `rust` 分支 |
| D352 | 12-03 | **构建阶段不用 `--platform=$BUILDPLATFORM`** | musl 交叉编译需要 `aarch64-linux-musl-gcc`，Alpine 的 `build-base` 没有。为绕开 QEMU 而拉一整套交叉工具链是更差的交易。让目标平台自己的 rustc 在 buildx 模拟下原生编译，`zstd-sys`/`turso_core` 的 C 代码就和链接它的是同一个 `cc`，也就不需要 `--target` |
| D353 | 12-03 | **PR 上的镜像只编不推，并且真的跑一次** | 一个 fork 的 PR 不能写本仓库的 Packages，所以 `push` 在 PR 上是 false。但"能编"不等于"能跑"：PR 上改为 `load: true` 单平台 + 两个冒烟步骤（`version` 与 `git --version`），把两件事分开断言。`push`/`workflow_dispatch` 才双平台推送 |
| D354 | 12-03 | **e2e 并行红时不改并发配置** | 本机并行 9 红、`--workers=4` 8 红、串行 0 红；用上一轮那个已知绿的旧二进制并行跑同样 7 红，所以不是本轮改动。`fullyParallel: true` 是仓库的决定，CI 的 runner 不是这台同时跑 OBS/v2rayN/AweSun 的桌面。改 `--workers=1` 会让本机变绿而 CI 变慢，是用配置掩盖环境（铁律 #251） |
| D355 | 12-03 | **镜像只发 GitHub 制品库，不推 Docker Hub** | 一个仓库、一处可看、零 secret：`GITHUB_TOKEN` 本来就能写 `ghcr.io`，镜像直接出现在本仓库 Packages 页签。推第二个仓库要两套凭据并让两处的 `:latest` 各自漂移，没有换回来任何东西 |
| D356 | 12-04 | **每架构一个节点，一次 buildx 不跨架构** | 两个架构塞进一条 pipeline 时在 20m38s 被杀：平台对「十分钟没有输出」的阶段直接杀，而模拟出来的 arm64 那一半正好静默了那么久。`cnb:arch:arm64:v8` 节点存在，于是 arm64 在自己的机器上原生编译，`--platform` 只有一个值，没有模拟 |
| D357 | 12-04 | **CNB 是构建的地方，npm 与 cargo 都走镜像** | 本仓库的 fork 在 GitHub 上不跑 Actions（页面原话是 usage scale），所以「谁编镜像」有唯一答案。实测：`static.crates.io` 65 KB/s、`rsproxy.cn` 2.2 MB/s（本树 451 个 crate）；`apk add` 977 秒后因静默被杀。镜像地址全部是 build-arg，空值退回官方主机，产物不依赖它 |
| D358 | 12-04 | **`source.crates-io` 的 replacement 必须写 `sparse+`** | 不写的时候 cargo 把 replacement 读成 **git** 索引，去要 `https://rsproxy.cn/index` 的 git 协议，rsproxy 答 404，报错是 `failed to receive HTTP 200 response: got 404; class=Net (12)`——既不说哪个 URL，也不说它以为是哪种协议。同一个 `cargo fetch --locked` 实测：裸 URL 12 秒失败，`sparse+` 45 秒拉完 451 个 crate |
| D359 | 12-04 | **不用 `CARGO_REGISTRIES_CRATES_IO_INDEX`，用 `source.crates-io` replacement** | 前者是给源**改名**，而 `Cargo.lock` 有 451 处写着 `registry+https://github.com/rust-lang/crates.io-index`；改名等于重写锁文件，replacement 不用改。锁文件是契约，不能为了迁就一次构建动它 |
| D360 | 12-04 | **构建与运行都是 `debian:bookworm-slim`，不用 Alpine** | web/e2e 的浏览器套件在镜像里跑：放到节点上跑要多装 Rust/Node/pnpm/Chromium 四样东西，各有各的镜像问题，而且测的二进制不是镜像里的那个。Linux 版 Chromium 是 glibc 的；在 Alpine 上跑要 `gcompat` 加整套 glibc 依赖，**在被测物底下垫一层翻译层**，这是测试最不能有的东西。Debian 把 glibc、apt 的 Chromium 依赖和 Rust 工具链放在同一个发行版里 |
| D361 | 12-04 | **浏览器由 `docker/browsers.sh` 装，不用 `playwright install`** | 两条实测：`cdn.playwright.dev` 307 到 `storage.googleapis.com`，37 KB/s，196 MB 要九十分钟；`cdn.npmmirror.com/binaries/playwright/` 有 `builds/cft/153.0.8010.12/linux64/` 而**没有 `linux-arm64/`**（148/151/152 也没有，159 才有）。同一个浏览器的 Google 桶被镜像在 `cdn.npmmirror.com/binaries/chrome-for-testing/`，两个架构都有，四个文件的 `Content-Length` 与上游逐一相同 |
| D362 | 12-04 | **浏览器目录与版本从 `playwright install --dry-run` 读，不在这里重算** | Playwright 的目录名是 `<name 里的 - 换 _>-<revision>`，版本在装好的 `browsers.json` 里；这两条规则写在 `playwright-core/lib/coreBundle.js` 的 `readDescriptors` 和 `_downloadURLs` 里。**在脚本里再写一遍就是第二个真相源**，Playwright 一升级就漂。`--dry-run` 不下载，只打印「装到哪」和「从哪下」，所以脚本只改写 origin，别的都跟着它走；最后一步再问一次并断言每个目录都被填过 |
| D363 | 12-04 | **`INSTALLATION_COMPLETE` 与 `DEPENDENCIES_VALIDATED` 两个标记必须写** | 不是装饰。前者是 Playwright 判断「这个目录装完了」的唯一依据，缺了它下次 install 会删掉整个目录、启动也会拒绝；后者阻止每次启动都重新 `ldd` 一遍。后者只在可执行文件真的跑起来并答了 `--version` 之后才写——这正是「下载成功」变成「浏览器能跑」的那一步，架构错了或缺库会在这里停，并指名道姓 |
| D364 | 12-04 | **e2e 是 Dockerfile 的 `--target e2e`，不是节点上的一个步骤** | 之前的做法是编完镜像再 `docker run -v $PWD:/src` 跑套件——那测的是工作树里的文件，不是镜像里的字节。`--target e2e` 是同一批层，`KITE_BIN` 指向刚编出来的 `/src/target/release/kite`，于是**浏览器驱动的二进制与镜像要发的是同一份**；而且第二次 `docker build` 直接复用全部层，只多一个 runtime 阶段 |
| D365 | 12-04 | **`admin` 阶段不再钉 `$BUILDPLATFORM`** | 钉它本来是「产物每个平台一样，编一次就够」，但那只有在**一台机器编两个目标**时才成立，而现在是一个架构一个节点（D356），那里两者本来就相等。钉着在一个架构上没有任何收益，在模拟下反而会悄悄编出错的东西——`pnpm install` 已经挂过一次。不钉就是原生 |
| D366 | 12-04 | **每个 stage 重复写一遍 ARG 默认值** | 第一个 `FROM` 之前声明的 `ARG` 只是 `FROM` 行的默认值；一个 stage 不重新声明就拿到**空字符串**，而空的 `DEBIAN_MIRROR`/`NODE_MIRROR` 会静默退回官方主机。`docker build .` 不带任何参数时必须是快的那条路，不是慢的那条 |
| D367 | 12-04 | **三个装 Node 的 stage 共用一个 `docker/node.sh`** | 同一个 Node 版本出现在 admin、build、e2e 三个 stage 里；抄三遍就要修两次。真正必须一致的是那一行版本回读（`node --version` 对上 `NODE_VERSION` 才继续），因为镜像来源过期就是「admin 悄悄变了」 |
| D368 | 12-04 | **job 超时 4h，并每 60 秒打一次心跳** | 平台默认 2h、且「十分钟没输出就杀」。镜像构建二十分钟、套件几分钟，两件事在一个 job 里做完，所以两个限制一起抬。心跳是给静默的层打的：`--progress=plain` 只在步骤开始和结束说话，中间那段就是十公里的沉默 |
| D369 | 12-04 | **``$`` 兜底分支发布，``"cnb-*"`` 只编不推** | 这个仓库的第一个分支就是默认分支，它的名字在它存在之前没人知道，所以 ``$`` 是唯一能命中它的写法。工作分支必须能证明镜像编得出来、跑得起来，但不能覆盖默认分支发过的 tag（D353 的同一条理由） |
| D370 | 12-04 | **push 只要 `docker` 服务，`vscode` 只给 workspace 条目** | 实测：带 `services: [vscode, docker]` 的 push 在 35 分钟后仍是 `pending`，arm64 那一半已经是 `skipped`——开发环境在等人接上来。push 不该等一个人，所以两个入口分开 |
| D371 | 12-04 | **冒烟步骤用 `--addr 127.0.0.1 --port 1717`，且 `git --version` 绕过 entrypoint** | 一是 `--addr 127.0.0.1:1717` 在旧二进制上被读成 `[127.0.0.1:1717]:1717`（`spelled_addr` 修好之前），两种拼法都收（D350）但两段式不会歧义。二是 entrypoint 对不认识的命令会在 `/data` 里建站；问镜像「你的 git 是哪版」不该留下一个站点 |
| D372 | 12-04 | **镜像里必须有 git，且用发行版那个** | `kite` 有三处 shell 出去调 git：`build` 记下 HEAD、`init` 打第一个 commit、`publish` 提交内容。为此从源码静态编一个 git 是能做的（本轮真写过、也真编过），但它要 `zlib-static`、`NO_REGEX=NeedsStartEnd`、`-std=gnu17`（gcc 15 的 C23 把 `thread_local` 变成关键字，而 git 2.47.1 拿它当结构体名）。用 apt 的 git 就一条依赖，而且 `git --exec-path` 打出来就能证明没有第二份。那个阶段最后**没留在 Dockerfile 里**：不参与构建的配方会腐，而它要绕的四个坑已经写在这条里了 |
| D373 | 12-04 | **三份不需 Docker 的检查住在镜像的 `check` 阶段里** | 它们以前是 `.cnb.yml` 的节点步骤：`python3 docker/dockerfile-check.py`。CNB 的节点镜像里没有 `python3`，于是 18 秒 `exit 127`、`0/2`，镜像构建那一步从未开始。根因不是检查写错，而是**它们依赖了一个只在开发机 PATH 上的解释器**。现在节点只跑 `docker buildx build --target check .`，解释器（`python3` + `python3-yaml` + `curl` + `unzip`）由该阶段自己 apt 装，跑的还是同样的三份脚本。`unzip`/`curl` 不是多写的：`browsers.sh` 要它们，而 debian-slim 两个都没有 |
| D374 | 12-04 | **`cnb-check.py` 静态拒绝 stages 里的解释器** | 上一轮的三份检查全绿，却漏了“节点上有没有这个程序”，因为没有一份检查看过 `.cnb.yml` 的**字符串**。现在 `cnb-check.py` 把 stages 的 script 按行扫，见到 `python*`/`perl`/`node`/`cargo`/`go`/`make` 之类在命令位置出现就报错并退出非零。它故意是 deny-list（黑名单）而不是 allow-list（白名单）：白名单要为 `echo "..."` 里的单词建模引号，而一个一直误报的检查最后会被关掉。验证方式是**把旧那行放回去看它真报错**（确实报了 22 条，退出码 1），不是只看它不报 |
| D375 | 12-05 | **`RUST_VERSION` 跟随锁文件实际需要的版本（1.100.1，不是 1.90.0）** | 镜像里 `cargo build --release --locked` 红在 `notify-types@2.3.1 requires rustc 1.91`，退出码 101。`1.90.0` 是我自己钉的，而 `rust/Cargo.toml` 没有 `rust-version`，开发机是 `1.100.1`——所以本地两年都绿。教训不是“把版本改大”，而是：**一个低于锁文件实际要求的工具链版本，不是“保守”，是一个从未被执行过的构建**。依赖树要什么不能看直接依赖：`notify` 声明 1.88，它的 `notify-types` 却浮到 2.3.1 要 1.91。升工具链不需要改 `Cargo.lock`（里面不记 MSRV），所以 `--locked` 仍成立 |
| D376 | 12-05 | **`include_str!` 跨出 `rust/` 的文件要 COPY 到 `/`，不是 `/src`** | `kite-index` 嵌 `../../../../internal/index/schema.sql`，`kite-cli` 嵌 `../../../../themes/default/{theme.yaml,screenshot.webp}`。从 `crates/<crate>/src` 往上数四级，在仓库里是仓库根，**在镜像里却是 `/`**，因为 `WORKDIR /src` + `COPY rust/ ./` 把原来的 `rust/` 压成了 `/src`。所以目标目录要 `COPY internal/ ../internal/`，写成 `./internal/` 会深一层、照样红。本地永远测不到：仓库里这两个目录本来就在。`dockerfile-check.py` 现在扫 `rust/crates` 的 `include_str!`，不在 `rust/` 下的就要求有对应 `COPY`（验证：删掉 `COPY themes/` 它会报两条并退 1） |
| D377 | 12-05 | **`build.rs` 的 `../../../web/dist` 也要 COPY 到 `/`，而且它失败时不报错** | 上一轮 D376 修了四级上溯的 `include_str!`（`internal/`、`themes/`），漏了三级上溯的 `web/dist`：`CARGO_MANIFEST_DIR` 是 `/src/crates/kite-cli`，三个 `..` 是 `/`，所以 `COPY --from=admin /src/web/dist ./web/dist` 落在 `/src/web/dist`，`build.rs` 看不见。区别在于**这一条不会红**：`collect()` 里 `read_dir` 失败等于“没有后台”，`cargo build` 绿、镜像绿、`kite serve` 绿，只有浏览器看不出页面——21 条 e2e 全报 `element(s) not found`，而服务器自己的日志说 `this build has no admin`。判别式是二进制大小：38,714,184 对 50,076,160。`dockerfile-check.py` 改成**按镜像布局规范化每条跨出 `rust/` 的路径**（`rust/` = `/src`，`..` 越过 `/` 停在 `/`），再要求某条 COPY 落在该目录或其祖先上；三处路径、两个层级、`build.rs` 的 `Path::join` 同一条规则。这一条检查器本身也错了两次：`CARGO_MANIFEST_DIR\)\)?` 匹配不到 `env!("CARGO_MANIFEST_DIR")).join(`，于是它扫到零个路径、报告零个问题；`landed` 先是全局集合，`check` 阶段的 `COPY . ./` 让 `/web/dist` 看起来已被覆盖。两次都靠“把坏的 Dockerfile 放回去看它 exit 1”才发现 |
| D378 | 12-05 | **“编译期输入”与“跨阶段产物”是两件事，检查器要分开问** | `64aba61` 的 `check` 阶段红了：`build.rs reaches for a file that is not in the tree: ../../../web/dist`。检查器问的是“构建上下文里有没有这个文件”，但 `web/dist` 在仓库里只有 `.gitkeep` 占位（`git ls-files web/dist` 只一行），设计上就该由 `admin` 阶段产出；本地绿只是因为开发机上残留着一份 `pnpm build` 结果（`index.html` + 138 个资源，从未提交）。区分：`include_str!` 的目标缺失是**硬错误**（cargo 直接报 `couldn't read`），`build.rs` 的 `Path::join` 路径缺失是**静默空嵌入**（`collect()` 把 `read_dir` 失败当空目录）。两条分开报，文案不同。另加一条**产物断言**：`build` 阶段编完 `grep -qa 'kite-route' /out/kite`，不命中就 exit 1——`kite-route` 只出现在 `build.rs` 嵌进去的 JS 里（`rust/crates` 里 0 次，`web/dist/assets` 里 9 次），本机 72 MB 的 `kite.exe` 命中、`kite-index.exe` 不命中并 exit 1 |
| D379 | 12-05 | **一条“写成功了但版本没变”的失败，错误信息必须说清是三层里的哪一层** | `cnb-kas-1k9182076` 的 e2e 是 **16 passed / 5 failed**，四条的文案都是 `the server never read the new content/posts/.../index.md`。这句话只说“没等到”，而同一句背后是三种完全不同的事实：写入没落到盘上（字节没变）、watcher 没看见（盘比索引新）、索引是新的而 API 答的还是旧行。`site.ts` 的 `change()` 现在在超时那一刻读一遍磁盘字节算 sha256、把文件的 size/mtime 一起写进错误，再 `GET` 一次那条路由把状态码、ETag 和响应体的前 400 字节写进去，最后附上服务器日志的末尾 2000 字符。判据是**一次构建就能定性**，而不是再一次猜代码 |
| D380 | 12-05 | **e2e 在镜像里用 `--workers=1`，并且这个数字旁边写着理由** | CNB 的 runner 是 `cpus: 4`（`.cnb.yml` 的 61–62 行），而套件每条测试都起一个真的 `kite serve` 加一个真的 Chromium：两个 worker 时，一条测试的站点 watcher 被另一条测试的浏览器饿着，写到磁盘的改动在 10 秒 deadline 之后才进索引。S73 在有 20 核的桌面上量过同一件事（4 worker 时 13 passed / 8 failed，1 worker 时 21 passed），当时的结论是“红的是机器不是代码”——**四核的镜像就是那台机器**。所以这里是 1，并且理由写进 Dockerfile 注释，不是靠重试把红抹掉 |
| D381 | 2026-12-05 | `published::watch()` 挂 watch 的失败不再用 `let _ =` 吞掉；成功时打 `watching {n} place(s)`，事件回调第一次触发时打 `first change: {kind}` | `recommended_watcher()` 返回 `Ok` 不等于挂上了 watch —— 真正的 `watch()` 调用才可能失败，而 inotify 的配额（`max_user_instances` 128 / `max_user_watches` 8192）是宿主共享的，CI 节点上被其它任务分完时，服务器照样启动、照样服务、照样把每个保存答成 201，只是索引从此停在启动那一刻的版本。这种失败没有症状，只有“改了文件但 API 不说” |
| D382 | 2026-12-05 | 新增 `KITE_WATCH_LOG` 环境变量：置位后打印每个通知（过滤前）、被目录过滤丢掉的、以及每次唤醒重建循环；不置位时什么都不打印 | “磁盘改了索引没跟上”有三种截然不同的原因（没挂上 watch / 挂上了但内核不投递 / 投递了但被过滤器吞了），而原来的日志在三种情况下**完全一样**——只有两次 `indexed`。诊断代码留在源码里、由环境变量开关，比每轮改代码加 `println!` 再等十分钟便宜，而且这一轮的坏样本证明它真的会说话 |
| D383 | 2026-12-05 | `web/e2e/site.ts` 的 `environment()` 显式放行 `KITE_WATCH_LOG`，其余 `KITE_*` 仍挡在外面 | e2e 为了让每次运行不受机器配置影响，会剔除所有 `KITE_*` 变量；新加的诊断开关因此从来没到过 `kite serve`，上一轮的构建日志里一条事件都没有，而我差点把它读成“事件真的没到”。**加开关的那一轮必须验证开关真的到达了子进程**，否则开关比没有更糟——它让沉默看起来像证据 |
| D384 | 2026-12-05 | 监视器丢弃 `Access` 事件：`pub fn is_a_change(kind) -> !matches!(kind, Access(_))` | inotify 对每次 `open` 都发 `IN_OPEN`，而重建本身要读项目文件——一个读事件请求一次重建，重建又产生读事件，自我维持。容量 64 的通道被读事件长期占满，`try_send` 的 `let _ =` 于是丢掉真正的写事件，索引停在风暴开始时的 revision。Windows 的 `ReadDirectoryChangesW` 不发 `Access`，所以本机探测 `after 0 reads` 永远为 0，这个 bug 在 Windows 上不可能复现——**跨平台测试的意义不在于同一份代码跑两遍，而在于两个内核告诉你的话不一样** |
| D385 | 2026-12-05 | 容器里不要 GPU：`launchOptions.args = ["--no-sandbox", "--disable-gpu", "--disable-software-rasterizer"]`；**但它不是解药**——参数确实到达了子进程（stage 日志里 argv 末尾可见），浏览器仍然启动即崩。真正的诊断手段是 D386 | arm64 节点上 Chromium **启动即 SIGSEGV**（`Received signal 11 SEGV_MAPERR 000000000000`，一轮 9 次），21 条测试**全部**在 `browserType.launch` 失败，无一落在断言上。同一次运行里 `kite serve` 完全正常（`indexed 32 file(s)`、`serving`、`rebuilt 46 file(s)`）——坏的是浏览器，不是产品。amd64 节点同一提交是绿的，所以这条只在该架构显形：**双架构不是把同一份代码跑两遍，是两个内核/平台告诉你不同的话** |
| D386 | 2026-12-05 | e2e 阶段先跑 `docker/browsers-preflight.mjs`：**用真实启动**逐个试候选参数组（开页面 + 读回文字），把第一个能用的写进 `/tmp/kite-browser-args.json` 给 `playwright.config.ts` 读；全都不行就在这里停，并打印内核/CPU/内存/`mmap_rnd_bits` 和每组的原话 | 第一版 preflight 问的是 `--version`，**它在跑不起来的那台节点上通过了**——打印版本从不创建 GPU 进程，所以它问的不是套件要问的问题（#266 的现场）。套件照样 `21 failed`。第二版改成“能不能开一个页面”，把“能不能用”从推理变成测量：**能被问住的问题才是真问题**，而一个永远回答“OK”的检查器比没有检查器更糟 |
| D387 | 2026-12-05 | arm64 的浏览器要 `--no-zygote --in-process-gpu --disable-gpu`；写在 `docker/browsers-preflight.mjs` 的候选表里，由它在本节点实测选出，`playwright.config.ts` 从 `/tmp/kite-browser-args.json` 读 | **根因是 zygote 派生 GPU 子进程失败**（`GPU process launch failed: error_code=1002`）。前两组候选：`--in-process-gpu` 单独用仍然 FAILED（Playwright 协议层 assert 把进程带走），`--no-zygote --in-process-gpu --disable-gpu` 0.8 秒开出页面。去掉的是**两次 fork**，不是 GPU 本身。D385 的 `--disable-gpu` 单用无效，因为它关的是“用”，而失败发生在“派生” |
| D388 | 2026-12-05 | e2e 步骤**无论成败都打印** `test-results/**/error-context.md`，退出码先存进 `code` 再用 `test "$code" -eq 0` 判；**保留 `retries: 1`** | arm64 上重试吞掉的失败是会**累积**的：`c63c3cf` 干净 `21 passed`，`a91ed05` 是 `20 passed + 1 flaky`，`abc8fe1` 是 **`19 passed + 2 flaky`**（`editor.spec.ts:198`、`list.spec.ts:26`、`watching.spec.ts:106` 轮流中招）。退出码全是 0。**`--reporter=line` 只留断言和栈，不留下“当时页面长什么样”**，而那个快照 Playwright 本来就写了（`error-context.md`），只是构建结束容器就没了。所以让产出它的那一步自己打印。**`flaky` 不是“通过了一次”，是“失败了一次并且没被追究”** |
| D389 | 2026-12-05 | **read model 从 `turso =0.9.0-pre.6` 替换为 `rusqlite = "0.42"`（`default-features = false, features = ["bundled"]`）**（取代 D9/D10）；`Index` 用 `Mutex<Connection>` + `busy_timeout(5s)`，`reconcile`/`rebuild` 整体跑在单次 `BEGIN IMMEDIATE` 事务 + 单文件 `SAVEPOINT` 中 | 实测拆解 PE 段与 COFF 符号表：`turso` 单库净增 **~29.5 MB**（`kite-site.exe` 2.69 MB vs `kite-index.exe` 32.23 MB），其默认 `fts` 还拉进了未使用的 Tantivy，外加 `turso_core`/ICU4X/`aegis`/`bindgen`/`mimalloc` 共 200 个 crate，且 pre-release 存在进程级 `DATABASE_MANAGER` 缓存污染与无事务 delete/insert 空窗。**为什么不换 `redb`**：`redb` 打开即持独占文件锁、不支持 `kite serve` 与 `kite list`/`index` 多进程并发，且需重写 `db.rs` 整套 SQL 筛选/排序/cursor/聚合并放弃 SQLite 格式兼容；而 `rusqlite (bundled)` 仅增 ~1.5 MB、零 SQL 改写、原生 WAL 多进程安全与真 ACID 事务，且 `Dockerfile` 原本就因 `zstd-sys`/`ring` 装了 `build-essential`。结果：依赖树 **455 → 255 crates**，`kite-index.exe` **32.23 → 2.22 MB**，Go-Rust 索引对拍全部逐字节通过 |
| D390 | 2026-12-05 | **`[profile.release]` 开启完整体积优化**：`opt-level = "s"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, `debug = false` | 旧配置只设 `strip = "symbols"` + `debug = false`，默认 `lto = false`、`codegen-units = 16`、`panic = "unwind"` 导致 `core`/`alloc`/`hashbrown` 跨 crate 泛型重复膨胀 ~9.4 MB、unwind 表 ~3.0 MB。配合 D389 后，内嵌完整 `web/dist`（3.25 MB）的 `kite.exe` 从 **69.08 MB 压到 12.87 MB**（`.text` 33.89 → 6.53 MB），比 Go 版（34.38 MB）小 2.7 倍。`cargo test` 走 `dev` profile，不受 `panic = "abort"` 影响 |
| D391 | 2026-12-05 | **补齐索引/API 双侧诊断与等待契约**：`KITE_WATCH_LOG` 下 `upsert` 与 `contents::get` 同口径打印 `revision` + `tail_of(body, 60)`；`web/e2e/site.ts` 的 `Site::change()` 在 ETag 变化后新增 `waitedFor()` 校验正文真正落地 | S98f 现场显示 `site.edit()` 等到了 ETag 变化但页面读到旧正文——原因之一是旧 `upsert` 先 delete 后 insert 无事务导致 `before = ""` 提前放行。D389 用 `BEGIN IMMEDIATE` + `SAVEPOINT` 治本，D391 让双侧日志和测试断言把任何“索引与磁盘分叉”当场钉死 |
---

## 7. 未决问题

1. ~~help 是否属于契约~~ → **已拍板，不算（D7）**。
2. **parity 的适用范围**：CLI、admin、index、config、内容树（items）已覆盖（S3/S5/S6/S9/S10）；
   API 覆盖到「路由存在性」（S7）+ **十条读 + 两条写**逐字节（S12 `GET /contents/{id}`、S13 `GET /contents`、
   S14 `GET /site` 与 `GET /setup`、S15 `GET /auth/session`、S16 `GET /taxonomies`、S17 `GET /content-types`、
   S18 `GET /settings`、S19 `GET /taxonomies/{taxonomy}/terms`、S20 `PUT /settings`、S21a `markdown.Skim` 的读法、
   S21b `POST /wordcount`、S21 `POST /contents`、S22 `PUT /contents/{id}`、S23 `GET /contents/{id}/media`、
   S24 `GET /account` 与 `GET /account/avatar`、S26 `DELETE /contents/{id}` 与 `POST /contents/{id}/restore`、
   S27 `POST /contents/{id}/media` 与 `POST /media`、S28 `GET /publish`、S29 `POST /publish` 与 `POST /publish/preflight`、
   S30 账号写面（`PUT|DELETE /account/credentials`、`DELETE /account/sessions`、`POST /auth/login|logout`）、
   S31 `/apps` 全部七条（列表/详情/截图/图标/装/预看升级/升级）、
   S32 `POST /publish/push`、S33 账号写面（`PUT /account/profile`、`PUT|DELETE /account/avatar`）、
   S34 `GET|DELETE /github`、S35 `POST /setup` 与等待中的门、S36 站点渲染（逐字节，两站 67 页）、
   S37 `POST /preview`、S38 `rss.xml`/`sitemap.xml`（含 Range/416/HEAD）与 `/previews` 全部四条（开/重画/关/看）。
   **S42 开始搬 CLI 面**：`kite new` 与 `kite doctor` 已逐字节（含 `--fix-ids` 的落盘字节与拒绝串/exit code）。
   **S53 搬了空文件夹首跑（§7-81）**：三条拒答文案、`/setup` 的读与写、建出项目的落盘字节、
   建完之后同进程继续服务，全部逐字节。
   写路径的对拍比读多一层：比**落盘的字节**，所以每个 case 起两份同字节的项目（§5.14/§5.17）。
    **S59 答上了 studio 的两张列表页**（`GET /themes`、`GET /plugins` 与它们的三条详情）。
    **S62 答上了 `POST /export`**（§5.57）。
    剩下的单位仍是屏幕：`POST /site/pin`、`/api/v1/openapi.json`（§7-82）、
    `/themes` 与 `/plugins` 的写面（装/删/开关，6 条）、`kite serve` 的 flag 面（§7-115/116）、
    CLI 剩余 ~12 条命令、develop 模式的 live-reload（§7-86）。
3. ~~`--impl` 是 Go 侧开关还是 Rust 侧开关~~ → **Go 侧**（D15），Rust 侧只多一个隐藏的 `--exit-with-stdin`。
4. **增量重建的归属**：见 RETRO S1-5。这条是 rust-port.md §3.1 的主要立命理由，但 Go 侧补起来只需要几百行。**在 R2 之后必须用实测数据再拍一次**，否则整个迁移的理由是空的。
5. **谁是 indexer**：turso 与 Go 不能同时写同一个库（RETRO S2 风险 R2）。R2 期间建议「Go 写、Rust 只读」，R3 之后再换手。
6. **`-wal` 的归属**：turso 关闭时不 checkpoint（RETRO S2-6）。需要定一条：谁负责 checkpoint、什么时候 dump。
7. ~~真 admin 在本机无法构建~~ → **已解决（S11）**：Node/pnpm 装在 D 盘，`web/dist` 能编出来，浏览器 E2E 已跑通（见 §5.5）。
   仍未验证的是：CI 里 `make web` 的产物与本机 dist 是否逐字节一致（哈希会随工具链变），以及四个与本机环境有关的 e2e 红。
8. **本机有一个与迁移无关的已知红**：`go test ./internal/render/img` 的 `TestAPictureIsTheSameOnEveryMachine`
   （PNG 编码器摘要与本机 Go 版本不符，`fill to png made e970…, want 2bb6…`）。它没被本轮改动碰过，别去追。
9. **`Cargo.lock` 在离线下改写过**：加 `serde_yaml` 时 cargo 把 `rand 0.8.8→0.8.6`、`rustix 1.1.6→1.1.5`
   降级了，因为本地缓存里只有那两个版本。联网后要重新 `cargo update -p rand -p rustix` 再跑一遍全测，
   这不是语义变更，但一个提交里的 lock 差异要能解释。
10. ~~三项校验 Rust 侧还没做~~ → **S20 补齐两项**：`content.defaultCategory`（`check_category`，两句文案逐字）
   与 `site.timezone`（形状检查，`"Local"` 那句也逐字镜像）；**`apps.key` 仍未搬**，而且时区少了一层 tzdb
   （见 §7-39）。搬的时候照老规矩：和 Go 同一句话。
11. **YAML 里裸写的日期落在 `meta` 时没对拍**：Go 的 yaml.v3 把 `date: 2019-05-06` 解成 `time.Time`，
   Rust 的 `serde_yaml` 给的是文本 `"2019-05-06"`。今天的选择是**不假装一致**：Go 侧渲染成 `t<unix>`、
   Rust 侧是 `s"…"`，一旦有 fixture 踩到就会红。要么让 Rust 也把“能当时间读的标量”标成时间（等于复刻 yaml.v3 的
   解析表），要么在 Go 侧把它保留成原文——这是下一步要拍的一件事。
12. **TOML front matter 在 Rust 侧是明确拒绝的**（`frontmatter.rs`：`+++` 直接报错，不静默当正文）。
   理由：读它的正确形状是「保注释的往返编辑」（`toml_edit`），而读只有一半的 TOML 会在写回时丢掉用户的注释。
   所以 TOML 与写一起做，不单独做读。**S21 补充：`POST /contents` 永远落在空 locator 上（`settle` 只挑没人占的名字），
   今天碰不到已存在的 TOML 文件；`PUT /contents/{id}` 一搬就会碰到——那是下一个必须先确认的事。**
13. **Rust 的 `serve` 能验会话，但还签不出会话**（S12 提出，S14/S15/S24 三次更新）：
   S15 之后它认得 `.kite/secrets/account.json` 与 `KITE_ADMIN_*`，能验 cookie 的 HMAC、过期、账号绑定；
   **S24 补了门**（`api::gate`，D100）：有账号时除 `/auth/*`、`/setup`、`/openapi.json` 之外一律要会话，答案是 401。
   仍缺两样：`POST /auth/login`、`POST /setup`、`kite auth set-password` 一行没搬（验得了会话、**签不出**会话），
   以及门的另一半——跨站检查（§7-59）。所以它的端口仍然**不能**直接暴露（D29 照旧）。
14. ~~`GET /contents` 列表还没搬~~ → **已搬（S13）**。三问的答案：`Text` 是 **SQL LIKE** 不是 FTS5；
    term 匹配走 `TermSlug`（ASCII 折小写、空格/斜杠/制表符 → 一个 `-`）；游标**双向兼容**已由 `TestTheRustApiContinuesAGoCursor` 守着。
    下一片是 **`/site`**（浏览器套件的门），顺序与 D18 一致：它需要的计数/问题列表已经在 read model 里。
    → **S14 已搬 `/site` 与 `/setup`**；实测下一道门是 `/auth/session`（见 §5.8）。
15. ~~`kite serve` 现在要求一个项目~~ → 保留（S12）：`Config::load` 失败就不启动。将来若要「只发 admin 不看项目」的模式，得显式加。
16. **`make e2e-rust` 的红是「屏幕」不是「端点」**（S13 提出，S14/S15 三次验证）：每页先问 `/site`，
    再问 `/setup`，再问 `/auth/session`；前两次都是 18 红、都是同一张 500 屏幕，**只看红数是看不出来的**。
    证据只能从 `test-results/*/trace.zip` 里的 `*.network` 读：过滤 `status >= 400`，那一行就是下一扇门。
    纪律：**红数不动不代表这一片没进展**；每次搬完先读那一个请求，再谈归因。
    → S15 后是 **16 红 / 2 绿**（第一次有屏幕转绿），且下一道不再是单条：一屏并行问五条读。
    → S22 后是 **13 红 / 5 绿**，trace 里剩下三条 501 是 `GET /account`、`GET /publish`、`GET /contents/{id}/media`；
    S23/S24 把其中两条答了（`/media`、`/account`），`/publish`（Publisher + git）是剩下那一扇门。
17. **Rust 的 `/contents` 对 malformed `meta_json` 不报错**：Go 的 `metajson.Unmarshal` 失败会让整页 500，
    Rust 只是读不到 `pinned`。索引器写的一定是合法 JSON，所以今天不构成差异，但它是一条**已知的不对称**。
18. **`/site` 的两格在 Rust 恒空**（D31）：`problems` 与 `latest`/`latest_url`/`container`。
    二者都不是「忘了填」，是「另一个进程才有的信息」。什么时候搬 reconcile / release 检查，什么时候才能填；
    在那之前，`/site` 的对拍只覆盖其余字段，那几格比的是「两边都没有」。
19. **`GET /setup` 只搬了「不需要」那一半**：`POST /setup`（建账号 + 写 site 设置 + 当场登录）属于写路径 + 认证，一行没搬。
    所以对拍只能走「已配置」的 fixture；一台真的未配置服务器在 Rust 下不会存在（D29）。
20. **`kite.lock` 的向上兼容未对拍**：Rust 把 `lockfileVersion > 1` 当「没有 pin」（D32），
    Go 是 `lock.Read` 报错后当「没有 pin」——今天两边答案一样，但真拿一份新版 lock 文件试过的不存在（写进 RETRO 未验证假设）。
21. **明文 `KITE_ADMIN_PASSWORD` 下两边签出的会话互不相认**（D36）：各自 argon2id + 随机盐，所以同一个密码得到两个密钥。
    今天无害（登录未搬），但**搬完 `/auth/login` 就必须重拍**：要么只支持 `KITE_ADMIN_PASSWORD_HASH`，要么接受「切实现时全体重登」。
22. **时区只测了一个样本**：`SessionInfo.expires_at` 现在是本机时区（D34），对拍只在本机 `+08:00` 下验过；
    CI（UTC）上会退化成 `Z`，那一路**没实测**。`chrono::Local` 与 Go 在 Windows 上读时区的方式只在一个偏移上比过。
23. **`parse_phc` 比 Go 略严**：Go 用 `fmt.Sscanf`，`v=19x` / `m=65536x` 之类带尾巴的数它能过，Rust 的 `parse()` 不行。
    只会**多拒**一个我们自己写的文件，今天不可能发生；但若拿一个手改过的账号文件去试，两边会一个开机一个不开。
24. **会话只验了「签名/过期/用户」，`nonce` 与 `remember` 未验** → **S24 把 `r` 验了**（`guard.SignIn(…, remember=true)`
    真签一次，`remembered:true` 两侧逐字节相同）。仍未验的是 `n`（nonce）：搬 `/auth/login` 时必须把它也**铸造**出来
    （逐字节同形），否则 Go 的 `Parse` 在别的路线上就对不上。
25. ~~`content.types[].fields` 两边形状不一致~~ → **已销（S17）**：`schema::Schema` 建好，dump 升 v2 并把它渲染进去，
    两侧对拍绿。顺手解决了它下面那颗雷：空的 `default`、`required: false`、`showIf` 的形状现在都有对拍盯着。
26. ~~`/wordcount` 与 `/taxonomies/{t}/terms` 以前不在清单里~~ → **`/terms` 已搬（S19）**；盯住的两条全链成立：
    词表在最便宜的一类里（只读索引，不要主题也不写盘），且它顺手把 S16 留下的 `CountTerms.variants`、
    被删条目不计 terms、`slug <> ''` 三个尾巴一起收了。`/wordcount` 仍在原地：它的贵不在词数，
    而在 `decodeDraft`/`draftItem`（没有 id 时造一个、有 id 时继承 Locator/CreatedAt/Meta）+ 稿件元数据的合并。
    → **S21a 先把 `markdown.Skim` 搬了（§5.15）**：`/wordcount` 剩下的只有 draft 那一半。
27. **主题 layout 的“有没有模板”Rust 侧不查**（S17）：Go 的 `theme.Load` 会因
    `offers layout "wide" to every type but has no layouts/wide.html` 而不让站点打开，Rust 只看 manifest。
    今天无害（D29：项目总得被 Go 先打开一次），但**Rust 独自开门那天必须补**；内嵌默认主题的模板在 Go 二进制里，
    真要查得先把整个 `themes/default/` 嵌进 Rust（`include_bytes!` 没有 glob，得 build.rs 生成文件表，同 `web.rs`）。
28. **主题词包（packs/翻译）没搬**（D41）：主题里声明的 label 翻译在 Rust 侧答原文。
    今天没有站点用词包，但这意味着“主题切换后同一个字段的中文名”在两边会不一样。搬 `/settings` 时要重看一眼。
29. **Go `dumpSchema` 的 min/max/step 走 map 迭代**（未验证假设）：`internal/config/config_parity_test.go` 里
    `range map[string]*float64` 的顺序是随机的，若一个字段同时声明了多个边界，dump 行序会抖。
    Rust 侧是 `push` 后按行排序，所以**单次全绿不能排除 flake**；若复跑偶红，先看这里。
30. **`include_str!` 的相对路径只在 workspace 里成立**（未验证假设）：`kite-cli/src/theme.rs` 用
    `../../../../themes/default/theme.yaml` 拿到仓库那一份；把 crate 单独拷出去构建会失败。
    与 `kite-index` 吃 `internal/index/schema.sql` 是同一类依赖，写法一致，但建构契约要写进 README。
31. ~~`/settings` 只搬了读~~ → **S20 把写也搬了**（§5.14）：保形 YAML 编辑器、15 条路径的校验、`If-Match`、
    原子写盘全部逐字节对拍过，`settings.spec.ts` 整屏转绿。这条留下的是它的两半尾巴：
    `write_atomically` 没有 `syncDir`（§7-40），时区校验没有 tzdb（§7-39）。
32. **`Live` 与 Go 的 watcher 不是同一件事**（D49）：Go 任何文件变了就 `Reload` 并重算路由，
    Rust 只盯 `kite.yaml` 与主题描述符的字节，其他变动靠“反正索引是实时查的”与“渲染还没搬”。
    **一旦 Rust 当索引器或开始渲染，这一条就要重拍**：那时“内容变了”也得让某个东西重算。
33. **`Live` 的失败只在 stderr 说一次**（未验证假设）：Go 把 reload 失败记进它的日志（同一句 `reload failed` + `err`），
    Rust 是一行 `eprintln!`，且**只在该磁盘状态第一次被拒时说**。没有对拍验过失败路径：
    它不改变任何响应（老项目继续答），但“两边日志同形”从未被当成契约。
34. **`theme.values` 的键序靠 `BTreeMap`**（S18）：Go 那边是 `map[string]any`，`encoding/json` 输出时按**排好序的键**，
    所以对一个 `BTreeMap` 逐字节相同；但这条依赖只在 `TestTheRustApiResolvesAThemesOwnSettings` 的一张“多键”表上验过，
    `go_float_text` 的指数分支（`1e+06`）只在 Rust 单测里验过，**没有与 Go 对拍过**。
35. **`/terms` 只对拍了 `status`/`term`/`cursor`/`limit`**（S19）：`q`、`published_from/to`、`updated_from/to`、
    `include_deleted`、`deleted_only`、`kind`、`locale`、`sort` 在词表上没被一个个试过。
    风险低（`where_clause` 与 `/contents` 共用，那边对拍过）但并非零：聚合把 `where_clause` 摊在**子查询**里，
    形状与列表查询不同，一套新的 SQL 就可能带出一套新的边界。
36. **词表的分页形状是“永远不翻页”**（S19）：Go 的 `CountTerms` 要么返回全集、要么不答；没有 `limit`/游标。
    今天两边一样（对拍带了 `limit=1` 也只得到全量），但一个词过万的站在界面上会一次推回一万行；
    什么时候需要翻页，是两边一起拍的事，不是 Rust 单方面加。
37. **`api::capture` 只记得最后一个参数**（S19）：它用 `found = Some(...)` 覆盖，单参数路由（今天的全部）刚好对，
    但 `/taxonomies/{taxonomy}/terms/{term}`、`/previews/{token}/{*path}` 一上来就会拿错值。
    要么改成 `captures() -> Option<Vec<String>>`，要么在第一个需要两个参数的路由前把它拆开；**不要靠“反正只有一个参数”**。
38. **词的名字取决于**整张站**的写法分布**（D50，未验证假设）：一个站把 90% 的篇写 `go`、10% 写 `Go`，
    那一行的名字就是 `go`，而不是 `Go`。这是 Go 的行为，也对，但它意味着“发布了一篇新文章”可以改变另一篇文章的
    词页**标题**；对拍只在一个固定的 fixture 上验过，没有验过“加一篇之后名字变了”的那一瞬。
39. **`site.timezone` 的校验没有时区库**（S20）：Go 用 `time.LoadLocation`，那是一份真的 tzdb；离线 registry 里
    只有 `rowan`/`toml_edit`/`yaml-rust`，没有 `chrono-tz`/`tzfile`/`tzdb`/`jiff`。所以 Rust 今天只做**形状检查**
    （`Area[/Area[/Area]]`，每段字母开头、字母数字`_`/`-`/`+`），`Foo/Bar` 这种“形状对、时区不存在”的值
    Rust 会收、Go 会拒——对拍只试了形状错的那几种。两条出路：联网后加一个**读系统 tzdb** 的库（与 Go 同源），
    或者把规则改成“只认一段写死的名字表”（那就要两边同时改）。**在补上之前，不要把这一条当成已迁移。**
40. **`write_atomically` 没有 `syncDir`**（S20，**S21 仍在**）：Go 在 `rename` 之后还 `syncDir(filepath.Dir(target))`，
    Rust 只到 `rename`。断电时目录项可能丢，进程不崩就看不出来；对拍看不见这一层。补的时候要两套写法：
    `std::fs::File::open(dir)` 在 Windows 上直接失败（需要 `OpenOptions::write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS)`），
    Unix 上才是 `open(dir)` + `sync_all`。
41. **探针里那个怪形还没对齐**（S20）：探针的 `html-block` case 是 `'<a>\n\n    <b>\n\n  '`（单引号包多行 + 空行），
    Rust 的 `block_of` 对任何含 `\n` 的文本都出块标量。今天没有任何设置会带这种形状（`headHTML` 是文本框，能带，但没人那样写），
    所以没对拍。另外 `TestProbeNumbers` 的输出没看全（探针文件已删，只留在 `D:/aaa/tmp/probe-*.txt`）；
    若要重开，从那份输出开始。
42. **并行跑 e2e 会撞端口**（S20）：`site.ts` 选端口的办法是“听一个 0 号端口、记下号、关掉”，两个 worker 同时开
    就会拿到同一个号，`kite serve` 于是 `bind: Only one usage of each socket address`。`--workers=1` 下稳定；
    这条与本迁移无关，但**并行跑出来的红数不可信**（S20 并行跑多出一个假红，正好是 settings 那一屏，串行是绿的）。
43. **菜单 `params` 里的大整数两边不同**（S20，未验证假设）：`params` 过 `serde_json` 后是 `Any::Int(i64)`，
    Rust 能保住 `9007199254740993`；Go 把它解成 `float64`，写完就是 `9007199254740992`。
    对拍的 `params` 只有 `weight: 2`/`new_tab: true`，没摸过 2^53；真有人把时间戳写进 `params` 就会分叉。
    （这与 D43 同一个根源：Go 的 JSON 数字只有一种类型。`Any` 有 `Int` 是 Rust 更准确的写法，所以这里
    要先决定“跟着 Go 掉精度”还是“承认这一处 Rust 更好”，而不是默默选一边。）
44. **换主题后的 `theme.schema` 没对拍**（S20）：`PUT /settings` 里 `theme.name` 切换会先验目标主题、
    再拿它的 schema 量 `theme.settings.*`，答完重读一遍。但 fixture 里只有内建主题，所以只验了
    “名字不存在”→ 400 那一支；真正换成一个装在 `themes/<name>/theme.yaml` 的主题、并且两个主题的字段集不同，
    这一路没跑过。第一个带自定义主题的站点出现时重看一次。
45. **主题“不显示”的短代码，Rust 不知道**（S21a，D64）：Go 的 Skim 用 `hiddenTag(n)` 决定要不要 `WalkSkipChildren`，
    也就是**主题的 `shown` 列表**参与词数；Rust 只按结构配对。默认主题上 59 条语料全绿，因为那里面出现的
    `note`/`figure`/`mark`/`raw` 都是主题要显示的。一个**隐藏**短代码里写了正文时，Go 不算词、Rust 算——今天没有站这样写，
    但主题一换就可能出。补的时候要把 `shown` 列表从 `theme.yaml` 读进来（和 `GET /content-types` 同一份描述符）。
46. **十六进制数字实体没上语料**（S21a）：`&#169;` 在 `escapes and entities` 那条里验过；`&#x1F600;` 这种没验。
    Rust 的 `entity()` 解数字实体，Go 的 `literal()` 走 goldmark 的 `ResolveEntityNames`（只解命名实体）后再看文本——
    两边在十六进制上是否同解**没实测**。
47. **三张字符表的区间是抄的，不是穷举的**（S21a）：`is_cjk`/`is_digit`/`is_letter` 按 Go 的 unicode 表写成区间，
    只在语料上验过（中文、日文、emoji、nbsp、拉丁字母数字）。一个生僻字的边界错一个码点就会让两边词数差 1，
    而反证已经证明：**1 个字符的差不一定落在可观测的地方**（220 vs 219 不红），所以“全绿”不等于“逐码点相同”。
    真要证，得写一个跑全 unicode 面的对拍（逐区间发一个样例字）。
48. **`/wordcount` 在带短代码的正文上与 Go 分叉**（S21b）：Go 数的是**渲染后的页面**（`renderBody` → `doc.WordCount`），
    也就是短代码先被主题展开、隐藏标签整段不计；Rust 数的是正文本身（`kite_site::skim`），短代码内的文字按 D64
    算词。对拍语料刻意不含短代码（含了必红）。这条不是 Rust 的猜测，是**渲染还没搬**的必然缺口；
    等 `render` 进 Rust，`/wordcount` 要改成走渲染链，届时要先把这一段语料补上。
49. **坏 JSON 的语法错误句子两边不同**（S21b，未验证假设）：Go 说 `unexpected EOF` / `invalid character 'x'…`，
    Rust 说 serde 的 `EOF while parsing an object` / `expected value`。对拍里只钉了三种“语义”拒绝
    （有多余文档、空 body、类型错），**没有一条钉语法错的措辞**——那条要真对齐，等于重写 Go 的 JSON 扫描器。
    今天没有客户端依赖它：`useWordCount` 把失败吞掉，写路径的 400 只显示“保存失败”。若有人开始照抄这句话，先看这里。
    另：`without_position` 靠切 `" at line "` 去掉 serde 的位置信息，若 serde 改这句话的写法，切点会静默失效。
50. **创建的时间归一化是“打掉”而不是“冻结”**（S21，铁律 #41/#47）：`create_parity_test.go` 把 ULID 文本、
    `created_at`/`updated_at`、`sha256:` 摘要换成同长度占位符再比，所以它**验不了“时间写对了没有”**——
    只能验“两个文件除了那三样之外逐字节相同”。每侧自己那一条（`created_at == updated_at` 且在两分钟内）
    是唯一把时间绑到真实时钟的断言。若哪天 Go 的 `NewWriter` 接受一个 `now`，应把这一段收紧成冻结时钟。
51. **读模型的行尾规则只对“区域以换行开头”的文件有单测**（S21，D80）：`body_of` 镜像 Go 的
    `frontmatter.joinLines`（第一行定 `eol`、逐行去尾 `\r`），两个单测分别钉住“front matter 之后有空行”（→ LF）
    与“没有 front matter”（→ 保留原行尾）。第三条分支——“有 front matter 但正文紧接在关闭分隔符下一行且是 CRLF”——
    只有实现与 Go 阅读一致，**没有对拍语料**（手写这种文件的人极少，但 Hugo 迁移过来的文件可能长这样）。
52. **`cargo fmt --check` 仍有存量 diff**（S21，铁律 #53）：`api.rs:123`、`settings.rs:292/336/821`、
    `config.rs:766`、`entities.rs:2167`（生成物）、`skim.rs` 多处、`yaml.rs` 多处。本轮只格式化了碰过的六个文件；
    剩下的要单独一刀（`entities.rs` 是生成物，得先改生成器的输出或直接加 `#[rustfmt::skip]`）。
53. **`POST /contents` 的 `If-None-Match`/`If-Match: *` 没上语料**（S21）：Go 的 create 对 `If-Match` 只看
    “非空”，所以 `*` 与一个具体 revision 同一句拒；对拍只试了一个具体值。今天没人会用 `*` 建稿，但 `PUT`
    的 `*` 有真实语义（换取“只要存在就写”），搬到 `PUT` 时得单独验。
    → **S22 补上了 `*`**：两侧都是 400 `* would overwrite whatever is there; send a revision`（`update_parity_test.go`
    的 `a star` 行）。create 的 `*` 仍然没上语料。
54. **`yaml_timestamp` 的 zone 形状已按 yaml.v3 四 layout 定型，`Format` 归一化仍是一处软肋**（S22）：
    `2006-1-2 15:4:5`（空格分隔、无 zone）在 Go 里 resolve 成 UTC 的 `time.Time`，`h.Format(RFC3339Nano)`
    会给出带 `Z` 的文本——与文件里那串**不是同一串**。所以“同文本”判定只在客户端回送 `Format` 结果时成立；
    今天语料里的裸时间都是带 `Z` 的完整写法。补的时候要么把 `date_text` 的结果也拿来比一次（“解析—格式化一圈”），
    要么承认这一格的差异。
55. **`PUT` 答案里的 `published_at` 是秒精度**（S22）：Go 从索引读（`view.Reader.Get`），Rust 的
    `wire::item_from` 也是 `timestamp(秒)`；而**文件里保留着分数**（`.12Z`）。两条断言必须分层：
    答案断言 `…05Z`，文件断言 `.12Z`。这一条在 S22 之前就有（create 的 201 也如此），只是到了写分数时才撞上。
56. **TOML front matter 在 `PUT` 上是一个真缺口**（S22，§7-12 的延续）：`frontmatter::parse` 对 `+++` 明确报错，
    所以一个已经有 TOML front matter 的文件在 Rust 侧会变成 `scan::Problem`（被跳过、列表里不见），
    而 `PUT` 会 500；Go 两边都正常（`tomlFront`，但不能编辑嵌套键）。**Rust 独自开门之前必须补**：
    读用 `toml_edit`（保注释）、写只编辑顶层键，并逐字镜像 `nested keys in TOML are not edited`。
57. **媒体清单的 `type` 依赖构建机器**（S23，D97）：`mime.TypeByExtension` 在 Windows 读注册表、在 Linux 读 `/etc/mime.types`，
    所以同一份 `.csv` 在 CI（Linux）上会答 `text/csv`、在本机答 `application/vnd.ms-excel`；`.woff` 在本机为空（`type` 整格省掉）、
    Linux 上有值。**这是本迁移第一处“契约取决于操作系统”**：要么两边都改成内建表（那就动了 Go 的契约），
    要么接受对拍只在同一台机器上成立（写进 CI 前必须拍）。
58. **头像嗅探与 Go 的 `http.DetectContentType` 只在四类边界上验过**（S24）：Rust 看 PNG 八字节签名、JPEG 三字节
    `\xff\xd8\xff`、GIF `GIF87a`/`GIF89a`、RIFF 加第 8–11 字节 `WEBP`；Go 用的是标准库那张表。语料里只有一个真 PNG，
    另三种图与三种拒（SVG、WAVE、截断）只在 Rust 单测里，**没有与 Go 对拍过**：一个只有两字节前缀的 `jpeg`、
    或 `RIFF` 后长度不够的文件，两边可能一个 200 一个 415。接 `PUT /account/avatar`（上传面）时补。
59. ~~**跨站检查（CSRF）没搬**~~ **已销解（S64）**：见 `origin::cross_site()` 与 `origin_parity_test.go`（6 条）、
    D322（`X-Forwarded-Host`）与 §5.59。原文留着，因为它记录的是一个真漏洞：“Rust 侧当时什么都不查：
    一个带 `Origin: https://evil.example` 的写请求，Go 回 403 `cross_origin`、Rust 会照做。”
    它在文档里挂了好几轮、每轮都说“还没搬”，本轮才变成一句会执行的判断。
60. **"看见了文件变了"不等于"看见了里面的新行"**（S25，已部分销解）：一个在写入前后都活着的 `Database` 会继续从
    自己那份 `-wal` 视图与页面缓存答，即使 `Builder::new_local(same_path).build()` 再调一次（D105）。
    剩下没验的是：**并发**下两个请求同时遇到 stamp 变化；以及**每次写都重开**在真实负载下的开销
    （今天一条写入后紧跟一两条读，量小到看不出来）。另一个未测的方向是 `experimental_multiprocess_wal(true)`：
    它或许能让不重开的 handle 也看见外部帧，但那是 Turso 的 experimental 面，且会改变 WAL 锁的归属。
61. **谁是 indexer 仍然悬着**（S25）：今天的安排是 **Go 写索引、Rust 只读**（D105 的修法靠这个前提），
    所以 `--watch=false` 时索引只在 Go 侧 `Refresh` / 手动 `kite index` 之后才新。
    一旦 Rust 要当索引器（或两个进程都能写），Turso 与 Go 的 `modernc.org/sqlite` **不能同时写同一个库**：
    `-wal` 的 checkpoint 归属、`-shm` 的映射格式两边都未对拍过。S25 只是把读者那一半弄对了。
62. **e2e 剩下的红全是“未移植端点”**（S25）：`/publish` ×4（`Save options` 要 `canPublish`，而它读 `/publish`）、
    `POST …/media` ×2、`DELETE /contents/{id}` ×1、`/apps` ×2、`PUT /account/credentials` ×1。
    这意味着“反代写后读”这条链已经全绿，而 e2e 从现在起可以直接当“下一刀搬什么”的清单用：
    **每搬一片，红数就该降**；某一刀搬完红数不降，就是那一刀没接上（而不是“还差得远”）。
    （S26/S27/S28/S29/S30 验过五次：trash → `list.spec.ts` 2 passed；media → `editor.spec.ts` 6 passed / 3 failed，
    剩下那 3 条全是 `/publish`；`GET /publish` → `editor.spec.ts` 9/9；`POST /publish` → `publish.spec.ts` 1/1；
    `PUT /account/credentials` → `session.spec.ts` 1/1。
    此刻剩下的红：`/apps` ×2——都是未移植端点（`GET /apps`、主题/插件的签名与索引）。
    （S31 已销解：两条转绿，全量 e2e **17 passed / 1 failed**，剩下那一条仍是 `github.spec.ts`。）
    另有一条与迁移无关的假红：`github.spec.ts` 在 Go 实现上也超时（`Connect` 按钮反复重挂），归因时先排除它。）
63. **手机照片里的 GPS 还没抹掉**（S27, D107）：Go 在 `handleUpload` 里调 `img.WithoutLocation`
    （JPEG 的 `FFD8`、PNG 的 `\x89PNG`、`RIFF….WEBP`、HEIF 按签名分派，`internal/render/img/location.go` 941 行），
    **Rust 侧没搬**：`Received.located` 恒 `false`，`wire::Media.location_removed` 永远省掉，上传的字节原样落盘。
    对拍用的都是没有元数据的字节，所以两侧一致——但一个真从手机来的 JPEG 不一致，而且差的是**隐私**。
    **Rust 独自开门之前必须补**；补的时候四种容器的坏数据分支（截断、声明长度不对）也要同时搬，
    否则“拒一个坏文件”与“放过一个坏文件”两边不同。
64. **提前作答只在本机的 HTTP/1.1 上验过**（S27）：33 MiB 那格证明了 `ReverseProxy` 会把子进程的 413 送到客户端，
    但没验过**客户端还在发**时连接会不会被复用成脏状态（本机 loopback 上写完也就一瞬）。
    真部署过 HTTP/2 或慢上行时，一处“不读剩余 body 就作答”的行为可能要重看——Go 自己的 handler 也是这么做的，
    所以这一格的不对称风险归零，**但它是共享行为，不是被验证过的行为**。
65. **Rust 不报部署到没到**（S28, D108）：`GET /publish` 的 `deployed` 恒为 `not_applicable`。
    只要站点 `baseURL` 是个公开地址（不是 localhost / 私网 / `example.*` / `*.test` 这类保留名），
    Go 就会去读站点自己盖的 build stamp（`<addr>/_kite.json?t=<base36 nanos>`，10s 超时，按 head 包含关系判 done），
    并用 GitHub 的 deployments API 补上“主机那边怎么说”（额度管理、缓存、暂停）。两处都没搬。
    影响是只在一行文案上（`publish.deployedUnknown`），**不影响 `canPublish`/Ship button**（那读的是 `pushed`）。
    e2e 与对拍的 fixture 都是 `https://example.com`（`publicAddress` 的保留名单里），所以两侧恰好一致；
    真站点换成 Rust 时会显示“your host does not report this”，不是错报成“未部署”。
    **Rust 独自开门之前补**，顺序：先 `internal/stamp` 解码 + 站点自报（无状态、可单测），再 GitHub（要缓存与额度）。
66. ~~`POST /publish/push` 没搬~~（S32 销解）：`publish/remote.rs` 已逐字节搬完（`push`/`send`/`remote_change`/`replay`），
    九条 `publish_push_parity_test.go` 全绿（仓库外的四种形状、普通推送、`remote_moved` + `remote` 载荷、
    `rebase:true` 的 replay、`remote_overlap` 带 diff、`unpushed_commits`）。
    501（无 publisher）与 405（只读）两道门与 `/publish` 同一条，没在这批里重测。剩下的面见 §7-75..77。
67. ~~`checkCredentials` 的字段错误码形状没确认~~（S30 销解）：Go 的 `checkCredentials(w, user, password, required)`
    先查名再查密码，落码是 `invalid_request` + `field: "user"|"password"`，文案不带 `auth: ` 前缀。
    `credentials_parity_test.go` 那条“双空 / 名字太短 / 密码太短”的格逐字节钉住了它；Rust 侧
    `auth::check_user`/`check_password` 与 Go 同序（名字先于密码、`required=false` 时空值放过）。
68. ~~头像的传输面还没搬~~（S33 销解）：`PUT|DELETE /api/v1/account/avatar` 与 `PUT /account/profile` 已搬，
    `http.ServeContent` 的语义也一并搬（D133）：`If-Match` 不中 412、`If-None-Match` 命中 304（弱比较）、
    `If-Range` 只认强 ETag、单 `Range` 206 + `Content-Range`、畸形 416 `invalid range`、
    不重叠 416 `invalid range: failed to overlap` + `bytes */size`，且 **416 会删掉 ETag/Cache-Control
    （与 Go 1.23 的 `serveError` 一致，铁律 #93）**。`account_write_parity_test.go` 十四条条件答案逐字节钉住了它。
70. **对拍里“两侧各自 stamp 现在”会跨秒假红**（S31，铁律 #78 的另一面）：`TestTheRustApiEditsAFileSomebodyElseWrote`
    断言两侧写入后的 `updated_at` 相同，而每一侧都是在**自己那一步**取现在——两次写入正好落在同一秒的两侧时，
    断言的是一秒的差（`04:48:30` vs `04:48:29`）。它在本轮 69 条里红过一次、单独复跑即绿。
    **修法不是放宽断言**（那里“时间变了”是真契约），而是像 create 那样把它归一：两侧的时间在同一次运行里相差不超 1 秒
    就视为同一个。今天先记着：看到它红，先看是不是秒边界，别去改写入逻辑。
71. **SVG 图标没搬**（S31）：Go 的 `apps/svg.go` 先 XML 解码再放行——根必须是 `svg`，拒 `script`/`foreignobject`/
    `iframe`/`object`/`embed`/`audio`/`video`、拒 `on*` 属性、拒会取 CSS 的东西、`href` 只放 `#…` 与 `data:image/…`。
    Rust 的 `icon()` **直接拒 SVG**（代码里写明了“做不到这个检查的一侧选择拒，而不是猜”），所以一个用 SVG 图标的包在
    两边的答不一样（Go 200 + `image/svg+xml`，Rust 415）。浏览器上图标是装饰（装了包才看得到），e2e 不踩。
    **Rust 独开门之前补**，补的时候白名单不是“黑名单加一条”，而是**只要不认的就不放**。
72. **AVIF 不认**（S31）：Go 的 `http.DetectContentType` 认得 `ftypavif`，Rust `client.rs` 的魔数表只有
    PNG/JPEG/GIF/WebP。一个用 AVIF 截图的包在 Rust 侧会 415（Go 200）。与 §7-58/§7-71 同一条线：
    **图片嗅探是两边各自写的表**，差在表上，不在逻辑上。要么把 AVIF 认上（`ftyp` + brand 在 4–12 字节），
    要么两边都不认；别只补 AVIF 而让 HEIC/JXL 继续分叉。
73. **`ureq` 的 TLS 信任根与代理环境没验过**（S31）：取件走 `ureq 2`（`default-features=false, features=["tls","gzip"]`），
    而 Go 走 `net/http` + 系统信任库。两者在**本机、离线、`HTTPS_PROXY` 已设**三种环境下是否同答，没有语料：
    对拍的假索引都是 loopback 上的 http。真差异会出现在自签/企业中间人证书上（Go 可能过、Rust 可能拒）。
    另：`gzip` 开了但 `Accept-Encoding` 的交互没测；`MaxAge` 的 1 小时与 `?refresh=true` 的叠加只有单测。
74. **手写 zip reader 的兼容面只是自己喂的语料**（S31，D125）：enforced 的是 Go `archive.Unpack` 的**选取规则与句子**，
    但真实打包器会带上：data descriptor（流式写 zip 时 central 与 local 的 crc/大小不一致）、UTF-8 文件名标志、
    zip64 的**两种**写盘方式、以及目录条目的各种 external attrs。今天只有自建字节与 e2e 的 FakeIndex（也是自建）验过。
    拿 Windows “发送到 → 压缩文件夹”、7-Zip、`git archive --format=zip` 各做一个包跑一遍，是补这一格的最小代价。
    同一轮的旁证：`lock::scalar` 的引号规则（空串、含 `:` 或 `#` 的串、看起来像数字的名字）只对自己写的语料验过，
    没跟 yaml.v3 逐字节对过一份“刁钻字符串”的 lock。
75. **push 的真实网络面没验过**（S32）：九条对拍的远端全是 `git init --bare` 的**本地目录**，于是 `fetch`/`push`
    走的是文件传输。https + token（`no_credentials` 的分支在 Go 里靠 git 的 stderr 认）、SSH（`GIT_SSH_COMMAND`
    在两侧都设成 `BatchMode=yes` 时没有 key 会立刻失败）、远端 hook 拒（`hook_refused`、非快进 push 的分类）
    这三种只在 Go 的单测里跑过。今天两侧同形（都只把 git 的句子装进 `git_failed`），但**句子是 git 说的**：
    换一个 git 版本或语言（对拍里靠 `LANGUAGE=en`）就不一样。
76. **`replay` 之后 Rust 侧没有 `Refresh`**（S32, D131）：Go 在 `result.Rebased` 后调 `view.Refresh` 让读模型跟上；
    Rust 页面每次按需读盘，而 replay 已经把树、ref 与工作区写成了要答的样子。**哪天真给 Rust 加了页面缓存，
    这里必须补**；今天的证据只有九条对拍在同一秒里读，以及 e2e 不踩 `rebase`。
77. **“一次只许一个发布”只有单侧证据**（S32）：Go `publish/git/lock.go` 用 `.kite/publish.lock` + `O_EXCL`
    拒第二个发布（`operation_in_flight`），Rust `apply::Lock` 照抄。对拍从不并发，所以“第二个请求在两侧
    都拿到 `operation_in_flight`”没有语料；两个进程抢同一个 lock 时的行为、以及**陈旧的 lock 文件**
    （进程被杀在 lock 上）怎么收也没有语料。
78. **多段 `Range` 是故意不同的**（S33）：一次问两段时 Go 答 206 + `multipart/byteranges`，边界是
    `multipart.Writer` **随机**的——两个实现永远不可能字节相同（铁律 #97）。Rust 答 **200 整份**（`wanted`
    见多段就 `Ok(None)`），对拍里把它单列为“已知不同”。浏览器与代理都不问候两段；哪天真的需要，
    补的时候只能比**形状**（解析每段的头与字节），不能比字节。
79. **`HEAD /api/v1/account/avatar` 没对拍**（S33）：Go 的 `mux` 给 `GET` 模式自动配 `HEAD`，`ServeContent`
    在 HEAD 上会把 body 丢掉但**保留 `Content-Length`**；Rust 的 axum 也给 `get()` 配了 HEAD，但一层代理 + hyper
    对 HEAD 的 `Content-Length` 是“照写”还是“重算”没实测。同样没测的还有 `If-Unmodified-Since`
    （两侧的 `modtime` 都是零，该当没有）。浏览器发 GET，所以 e2e 不踩；一个 `curl -I` 或一个预检代理会看出差别。
69. **`X-Forwarded-Proto` 的信任面**（S30, D120）：反代现在“来客给了就照传”。伪造它的代价只是“在一台 http
    服务器上拿到一枚 `Secure` cookie”（浏览器会拒存），所以选了最省事的写法。**但真部署时这条链上有几跳
    （负载均衡 → 反代 → API）决定了谁该覆盖它**：如果最前面那一跳会覆盖成自己的 `https`，这里的“照传”就是
    多余的；如果不会，`http` 的来客就可能自己声明 `https`。上线前要看一眼部署图的头处理。
80. **`PUT /api/v1/github`（connect）未搬**（S34, D137）：它建仓库、写 workflow、开 Pages、装 deploy key，
    每一步都是 GitHub API 与真网络的组合；`GitHubState` 里的 `done`/`pages_url`/`warnings` 三个字段只有它会写，
    所以那三个键现在是“永远不出现”而不是“答成空”。同样没搬的还有它写的 `.kite/secrets/github.json` 的
    **创建**（对拍里是测试直接写这个文件，形状按 `githubAccount`）。哪天搬它，需要一套能“假装成 GitHub”的
    本地服务（或录制的响应），否则对拍只能比“拒绝的那一支”。
81. ~~**空文件夹首跑未搬**~~ → **已完成（S53，D278）**：`first_site.rs` 是一个独立的服务器
    （`/setup` GET+POST、`/auth/session`、`/admin/` 与静态文件；其余 API 503 `setup_required`，
    其余路径 302 到 `/admin/`），用 `init::Plan::described` + `init::scaffold` 写项目，
    所以**浏览器建站与终端建站是同一个项目**。`Serve` 新增 `#[arg(skip)] create`，
    只在 `Run::into_serve` 里置 true：`kite serve` 在空目录仍原样报 `find_root` 的错误。
    三条拒答与 Go 逐字相同；建出的 `kite.yaml`/`kitew`/`kitew.ps1`/两个 workflow/`.gitignore`
    逐字节相同。仍未相同的一件是**建完之后那台服务器自己的行为**：Go 继续用它的 serve
    面板，Rust 走 `serve::run`（面板文本是页面层，D242 允许不同）；`/api/v1/openapi.json`
    仍是 501（§7-82），这是本轮对拍唯一一条 DIFF。
82. **setup 的白名单里 `openapi.json` 没对拍**（S35）：gate 放行它（与 Go 的 `setupPaths` 一致），
    但 Rust 侧根本没有这份文档的生成器（它是 Go 的 spec 派生出来的）。现在直连 Rust 问
    `/api/v1/openapi.json` 拿到的是 404/501，而 Go 是 200。**任何一个客户端都不在等待期间读它**，
    所以对拍没把它列进两边都能答的那一组；哪天搬 spec 生成，这条自动到期。
83. **setup flow 的两条启动文案只有 stderr**（S35）：只读 + 非 loopback + 无账号时 Go 报三行、
    `waiting && !write` 报同样的三行，都是 `bail!`。对拍拿不到它（子进程退出才说），只能靠人手比。
    实际上这一轮也没跑过只读非 loopback 的 e2e：`--admin --write` 才是面板的常态。
84. **高亮块内部与 chroma 不同**（S36, D173）：site2 的 `posts/everything` 一页差 18 行，全部在
    `<pre class="chroma">` 里；其中真正看得见颜色差异的 3 处：JSON 的键（`nt` vs `s`）、
    shell 的内建命令（`nb` vs 无类）、python 的函数名（`nf` vs `p`），其余是空白落在哪个 span 里（不可见）。
    剩下的选择：接受 / 为常用语言手写 chroma 词法 / 写一个 .NET 正则引擎——前两个都需要语料，第三个不划算。
    现在是“接受 + 记账”。
85. **渲染对拍的语料不在仓库里**（S36）：`D:/aaa/tmp/site1`、`site2` + `cmp.ps1` 是本轮手搓的，
    `git clone` 之后没有了。下一位接手者拿不到这 67 页的基准，就無法判断“我这一改是不是又差回了 9 行”。
    下一块要把语料变成 fixture（Go 侧 `internal/serve/site_render_parity_test.go` 或 `testdata/`）并接进 `make check`。
86. **Go serve 的 live-reload 未搬**（S36）：`--dev` 时 Go 会 watch 项目、给每页注入一段 `<script>`（SSE）、
    文件一变就刷。Rust 的 `serve` 既不 watch 也不注入，所以拿 Rust 当开发服务器时：改了模板看不到、
    字节上也少那一段。`kite build` 的字节不受影响（本来就是开发模式才有的东西）。
87. **主题文件的行尾随仓库 checkout**（S36, D172）：“用户在主题里写的行尾”与“页面字节”在 Go 侧是同一件事，
    所以同一份代码在 LF 与 CRLF 两个 checkout 上产出不同字节。已用 D172 归一化对拍；若哪天要求
    “在任何 checkout 上字节一致”，那就必须在 `build.rs` 里把行尾固定下来（并且 Go 侧也要改）。
88. ~~`order: weight` 的 kind 没建模~~ → **已解决（S40）**：`kite_site::types::Order`（`Date`/`Weight`）+`Kind.order`，
    `kinds()` 顺手把 Go `Registry.Declare` 的 8 条校验全搬了（kind 名/dir 名/dir 占用/taxonomy 重名/route 形状/
    layout/order/字段 schema），13 组坏 `kite.yaml` 两侧报错与退出码逐字节相同。列表与 Prev/Next 都按读序：
    `weight` 升序（无 weight、或 weight 为 0 的排最后；同 weight 按 title 再按 id），`date` 仍是 newest first 列表、
    oldest first 读。oracle 是 `D:/aaa/tmp/orderprobe`（4 篇 doc，12 页逐字节同），并已变成常驻测试
    `internal/serve/order_parity_test.go`（两条：按 weight、以及“不写 order 就还是博客”）。
    顺带修了两个一直在那儿的洞：`build.rs` 只盯主题目录的 mtime（改模板内容不重编译），
    以及 `site.description` 为空时 Rust 少输出一行两空格（`{%-` 会吃掉整段空白，不只是换行）。
89. **预览的“地址”只看 id 与 slug**（S37）：`?id=` 找不到（草稿还没存过、或已被删）就等于没有 id，
    Go 也一样（`planned` 返回 nil）。但**数据同一个库、两个进程**的问题仍在（§7-61）：预览读的是 Rust 侧
    自己打开的项目，草稿若刚被 Go 侧的索引器写进库，两边看到的 Prev/Next 可能差一拍。对拍里两个实现各自
    读同一份磁盘，所以这条只在“真双跑”时才可见。
90. ~~`kite serve` 还不供静态文件~~ → **已解决（S39）**：`render/static_files.rs` 搬了 `serveFile`
    （bundle → 项目 static → 主题 static → 主题 assets）、`serveBytes`（压缩先于 Range、`Vary` 恒加）、
    与 `http.ServeContent` 的前置条件全套；`render/mod.rs::page` 的顺序改成**页面 → extras → 静态 → 404**
    （铁律 #124）。**仍缺**：插件 assets 那条根（`plugin.Dir/ID/` 前缀）、`serveMade`
    （`Images.Lookup` 的模板生成图——预览侧同缺）、跨源门。
91. ~~裸 `/` 在带路径的站点上不回 302~~ → **已解决（S39）**：`Site::within()` 剥前缀，
    `within=="/"` 且 prefix 非空 → 302；裸 `/` 且 prefix 非空 → 302 `home_url()`，正文是
    Go `http.Redirect` 的 `<a href="…">Found</a>.` 逐字节。实测 `baseURL: …/blog/` 六条路径两边全同。
92. **用户插件那一圈没接**（S41）：Go `site.go` 在 `builtin.Register` 之后还调 `loadPlugins`——
    每个 `plugins.enabled` 里的插件把它的 hook 挂到同一条 bus 上（`plugins.settings` 传参），
    于是它会改写 markdown、向 HTML 注入 `<link>`/`<script>`、往输出里写 `plugin/<id>/` 下的资源。
    Rust 侧 `plugin.rs` 只读了 manifest（`installed`/`manifest`/`check`），**build 与 serve 都不跑它们**。
    内建那四个（sitemap/feed/build-stamp/generator）已在 `render/extras.rs` 与 build 里原生实现，
    缺的是**用户插件**；它们与 §7-90 的“插件 assets 根”是同一件事的两半。
93. **`--impl=rust` 只换 serve，不换 build**（S41，按设计）：`kite build --impl=rust` 不存在
    （Go `build` 没这个 flag）。所以 build 的 A/B 只能靠“两个二进制各跑一次 + diff 目录”，
    没有单进程内的对拍。S41 的八个探针都是这么跑的；将来若要让 CI 也能 A/B，得给 build 加一个
    隐藏开关（与 `serve --impl` 同一个门）。
94. **`verify` 的 `diverged` 列表在两侧都从未被真正触发**（S41）：两侧都比较“两次渲染是否逐字节
    相同”，但没人造出过一个会 diverge 的站。它是失败路径，一旦文案不一致就要在 CI 里才看得到
    （`build is not reproducible: N file(s) differ between two runs`）。
95. **build 的环境变量只验了三条**（S41）：`internal/config` 的 `applyEnv` 共九条
    （`SITE_TITLE`/`SITE_BASEURL`/`SITE_LANGUAGE`/`THEME`/`BUILD_OUTPUT`/`BUILD_URLSTYLE`/
    `BUILD_PAGESIZE`/`APPS_URL`/`APPS_KEY`），Rust `apply_env` 九条也都在，但只有
    `SITE_BASEURL`/`BUILD_OUTPUT`/`BUILD_URLSTYLE` 被实际对拍过（本轮）。剩下的
    （尤其 `BUILD_PAGESIZE` 的整数解析失败行为）应补一轮环境矩阵。
96. **clap 的入口错与 cobra 不同形**（S42，已记录不伪造）：缺参/未知 flag 在 Go 是
    `kite: accepts 2 arg(s), received 1` / `kite: unknown flag: --x`，exit=1；clap 是
    `error: …` + usage 块，exit=2。与 help/usage 同类（D7、铁律 #152）。业务拒绝（未知名单、
    slug 冲突、重复 id、项目外运行）逐字一致，那才是契约。
97. **YAML 语法错的措辞不同**（S42，D238）：`yaml.v3` 给 `yaml: line 1: did not find expected…`，
    `serde_yaml` 给 `did not find expected… at line 2 column 1, while parsing…`。前缀
    (`content/posts/x/index.md: content/posts/x: frontmatter: `) 已逐字对齐，正文不追。
98. **CLI 还有 ~17 条命令**（S42）：已搬 `version`/`build`/`serve`/`new`/`doctor`，剩下
    `init`/`import`/`index`/`list`/`publish`/`ping`/`github`/`auth`/`openapi`/`run`/`theme`/
    `plugin`/`apps`/`wrapper`。其中 `index` 卡在 §7-61（谁是 indexer）；`theme`/`plugin`/`apps`
    已有一半在 API 层（`/apps` 七条已搬），可以复用 `apps::install`。
99. **`new` 的 kind 默认值未单测**（S42）：Go `new` 不带 kind 时取配置的第一个 kind，
    Rust 侧对齐了但没写单测；`doctor` 只有 `--json`/`--fix-ids` 两个开关，已全覆盖。
100. **页面 `Cache-Control` 与 Go 不同（S45，D242，已知偏离）**：Go 的页答 `no-store`，
     Rust 答 `no-cache` + `ETag`，于是 `If-None-Match` 能拿到 304。这是用户拍板的“页面层偏离、
     API 层继续逐字节”。静态文件仍是 `no-store`，没有偏离。
101. **`serve` 只从 `public/` 取页面，不取静态文件**（S44）：图片/CSS 仍走
     `Site::static_file`（内存 `Found` 缓存），不读 `public/`。好处是静态文件那条本来已是最快
     的路；代价是 `public/` 里的字节与服务器发出的字节在大文件上可能来自两个不同的读。
102. **`Published.files` 上限 32MB**（S44）：超出后按键不缓存、回落读盘（仍正确，只是慢）。
     未测：一个页超 32MB 的站会把内存吃满吗（单页上限靠 `KEPT_BYTES` 的整张表算，不是单文件）。
103. **`static/` 里的 `.html` 会被当成页面**（S44）：如果作者手写
     `static/posts/x/index.html`，它会与渲染出的页同名。当前 `public/` 优先，但因为 build 也是
     “页面覆盖 static”，两边答案相同；未单独验证过。
104. **后台重建的 `next_due` 未做端到端验证（S45）**：只验了“重建循环会 `select!` 这个时刻”
     的代码形状，没造一个“10 秒后到期”的站看它自己出现。
105. **`git diff --no-index --name-only` 不是差异的可靠判据**：目录对目录时它会把**所有**文件
     列出来（S43–S45 本轮踩过，误以为 61 个文件全变）。用 `--stat` 或裸 `diff`，两者为空才是
     SAME。
106. **`names_a_page()` 的排除靠 MIME 表，表外一律当页面**（S46）：这是故意的失败方向——
     猜错只会多开一个文件（慢），猜对就省一次 `open`。如果反过来（未知扩展名当文件），
     `v1.2-release` 这类 slug 会被静默归到渲染快路径之外（仍正确，但每次多一整个 `Site` 访问）。
107. **1.4MB 那张图是本轮唯一被“误诊为带宽到顶”的项**（S46）：改前 760 rps = 1.06 GB/s，
     改后 3,529 = 4.94 GB/s；两次 `memcpy` 被吃掉后剩下的才是真的。**报“到顶”之前先算一下
     这个数是不是刚好等于 `size × rps × 拷贝份数`。**
108. **本机采不了真正的火焰图（S47）**：没有 `perf`/`samply`/`cargo-flamegraph`/`procdump`，
     有 `wpr` 但**没有** `wpaexporter`，`pprof`/`inferno` 也不在离线 registry 里。ETL 抓得到但
     符号比不了。**替代方案：成本分解探针**——往 `render::page` 每一级埋计时、把答案丢掉，
     能拿到“哪一级多少 ns”，拿不到“哪一行热”。下次要真火焰图得先联网装 `samply`。
109. **`KEPT` 是总额 32MB，单文件可以不限（S47，D250）**：所以一个 40MB 的视频不会被缓存（超总预算），
     而一个 20MB 的图会（独占大半预算，把后面的静态文件挤出去）。未测：一个有很多中等图片的站
     在预算边缘的行为——退路是“占不起就不占”，仍正确，只是每次读盘。
110. **gzip 回落的 660µs 只在冷页上出现（S47）**：`Published` 里有这一页时根本不走 `render_page`，
     所以它不是在线成本。真正会撞上的是：刚改完稿、还没重建完的那 <1.6s，或者关掉后台构建时。
     想再快得对“渲染出来的页”做持久化压缩缓存，而那与 S43 的“页面就是构建产物”重叠。
111. **`static_roots()` 的 `OnceLock` 在主题被换掉时不会自己失效（S47）**：它随 `Site` 一起换（`Site` 是
     按 `stamp()` 重建的），而 `stamp()` 看过 `theme` 目录，所以换主题会重建站点——路径成立，
     但没有单独拿“运行时换主题”测过。
112. **404 走 `render_page` 全站渲染回落（S48）**：`answers` 只记**命中**，所以 `/nope-404`
     每请求把整站读一遍再画。`35,277` vs `axum-floor` 的 `909,271` rps。修法要么缓存绘出的 404、
     要么在 `render_page` 里给 404 一条快速通道；没动，因为爬虫扫的地址本来就该慢。
113. **`Found.answers` 的上限 `1 << 16` 没测过边界（S48）**：一个站不可能有 65,536 个地址，
     但没有造那种站验证过超过上限后的行为（只是不再写回，不是错）。
114. **同一份 `rss.xml` 在 Go 服务“预热”前后差 16%（S48）**：重启后 75,362，连跑一阵后 87,290。
     没查清是 GC 稳定、还是文件缓存/端口重用；所以**每轮对比两侧都要重启**（铁律 #171）。
115. **`serve --drafts` 与 `--open` 已补（S49）**，但 `serve` 仍缺 `--watch`/`--live-reload`/
     `--quiet`/`--cache`/`--cache-query`/`--impl`/`--rust-bin`/`--pprof`；`--watch` 与
     `--live-reload` 对 Rust 是**恒开**（`published::start` 的 watcher 不可关），而 Go 能关——
     “关掉热重建”目前做不到。
116. **`--admin` 的默认方向两边相反（S49）**：Go `serve` 不加 `--admin` 时 `/admin/`、`/api/v1/*`
     **全 404**（只答址站页面）；Rust 恒挂载。所以无 flag 对拍时会看到“Rust 200 / Go 404”一大片。
     对拍时必须给 Go 加 `--admin`（已写入 S49 流程）；是否要把 Rust 改成同默认待拍板——
     改了会让“直接跑起来就有后台”这个便利消失。
117. **Rust CLI 缺子命令（S49）**：`init` 与 `run` 已补；仍缺 `publish`
     （`--all`/`--push`/`--rebase`）、`list`/`index`/`theme`/`plugin`/`apps`/`ping`/`github`/
     `auth`/`openapi`/`import`/`wrapper`/`completion`。**从零建站到发布：前两个已通，发布还断着。**
118. ~~**`kite new` 不去重 slug（S49）**~~ —— **误报，已测证为两边一致**（S49 末）。
     在空的内容目录下连续两次 `new post 'my first post'`，Rust 与 Go 都得到
     `content/posts/my-first-post/index.md` 与 `content/posts/my-first-post-2/index.md`。
     `new.rs` 里本来就有三个去重测试（`a_second_title_of_the_same_name_gets_the_next_number` 等）。
     当时看到“不去重”是拿旧二进制跑旧项目得到的。**教训：现象先归因到二进制，再归因到代码。**
119. **`GET /api/v1/github` 方向相反（S49）**：Rust 答 200/241B，Go 答 501。同一个请求，
     一个说“有已知发布者”，一个说“这条路没实现”。需查 Go 为何 501。
     `/api/v1/publish` 大小差（165 vs 121）同待解释。
120. ~~**`/api/v1/contents` 在 `serve` 无 `--write` 时只 30B（S49）**~~ —— **已修（S50）**。
     不是权限问题，是**索引器根本不存在**：`kite-index` 只能读，`.kite/cache/index.db` 没人写，
     `ReadModel` 查的是空表。写侧已补齐（`write.rs` + `metajson.rs`，四表逐字节对拍），并在
     `serve` 的 `State::open` 之后、第一个请求之前跑（D271）。现在不带 `--write` 也有完整列表，
     与 Go 8/8 端点逐字节相同。
121. ~~**`serve` 的 `--watch` 还没接到索引器（S50）**~~ → **已实现（S51）**：
     `published::rebuild()` 在构建站点之前调 `site::reindex`，`serve` 启动时也跑一趟。
     e2e `web/e2e/watching.spec.ts` 三条（写盘出现 / 编辑改名 / 删除消失）全绿。
122. ~~**Turso 与 Go 不能同时写同一个 `.kite/cache/index.db`**~~ → **已定案（S51/S52，D273）**：
     **唯一写入者 = 应答 API 的那一侧**。`--impl=rust` 时写和读都在 Rust（写路径
     S31–S35 已搬），所以 **Rust 拥有索引、Go 跳过 reconcile**。判据是 `--impl` 本身
     能不能成为 `--exit-with-stdin` 的别名（S52 还要把后者换掉）。
123. **`site.problems` 仍恒为空（S50 遗留，未动）**：索引器已经知道哪些文件读不了（`Stats.problems`），
     但 `State` 没有存它的地方，`/api/v1/site` 回的还是 `[]`。需要一个
     `Arc<RwLock<Vec<Problem>>>` 或在启动时写进某个可读位置。
124. ~~**索引器的 mtime 精度没在真机上量过**~~ → **已作废（S51）**：`Stamp`/`stamp_of`/
     `with_suffix` 整套缓存机制已删除，每次读都重新 `Builder::new_local(...).read_only(true)`。
     没有跨查询的 mtime 判断，也就没有精度问题（代价是每次查询多一次 open，实测不在热路径）。
125. ~~**`--impl=rust` 下写路径仍全在 Go（S51 误判）**~~ → **已作废（S52）**：写路径
     早在 S31–S35 就搬完了——`crate::create::post`、`crate::update::put`、
     `crate::trash::delete`/`restore`、`crate::media::*` 都在 `api.rs` 的分发表里。
     S51 看错了，因为我 grep 的是 `pub async fn create`，而它们的名字是 `post`/`put`。
     实测：`--impl=rust` 下 `POST /contents` 返 201、`GET /contents/{id}` 立即 200。
126. ~~**`owns_the_index()` 的判据要换成 `--impl`（S52 待做）**~~ → **已完成（S52，D277）**：
     `Serve` 新增 `--omit-index`（hide），`owns_the_index()` = `!omit_index`；
     `internal/serve/impl.go` 起子进程时显式传它。`--exit-with-stdin` 退回它本来的职责
     （父进程没了就退出），不再兼职回答“谁写索引”。**行为零变动**（Go 仍 reconcile），
     变的是这句话从推断变成声明。
127. ~~**写 handler 不 reconcile（S52 新开）**~~ → **已关闭（S54，D281）**：
     修法不是内联 build，也不是只发信号——是给那条 channel 的每个消息带一个
     `oneshot` 回执，写 handler `await` 唯一 builder 的下一次 pass。实测：
     两侧 `POST /contents` → 201，紧接 `GET /posts/<slug>/` **第一次就 200**，
     `?kind=post` 列表 `has-new=True`（`serve-writeread.ps1`）。
128. **`serve` 还剩三条 flag 未定去留（S54）**：`--cache` / `--cache-query`（Go 的页面缓存，
     默认 `strict`）与 `--pprof`（Go 专属 127.0.0.1:6060）。前两条是 Go 侧的性能优化，
     Rust 的 serve 在 S48 已测到 **14/14 反超**，不存在“把它搬过来才能追上”的必要；
     `--pprof` 是 Go runtime 的可观测面，Rust 对应物是 perf/flamegraph，不是同一个东西。
     **待定**：是文档化不搬，还是改叫 `--cache` 也接上来。
129. **`theme`/`plugin` 还剩 11 个子命令（S55 新开）**：`pack`/`new` 四条已搬（e2e 只用这四条）。
     剩下：`theme list/add/remove/use/verify`（5）、`plugin list/add/remove/switch（on/off）/verify`（6）。
     其中的 `add`/`remove`/`switch` 是**写磁盘 + 改 `kite.yaml`** 的那一半，
     与 studio 的 `apps` 页做的是同一件事；`list`/`verify` 是只读面。
     搬运顺序建议：先 `list`/`verify`（只读，无副作用，对拍容易），
     再 `use`/`remove`（改配置），最后 `add`（要接 index 与 `kite.lock`）。
130. **`pack` 的字节与 Go 不同（S55 已知，非缺陷）**：同一个目录两边打出 3343 vs 3696 字节，
     sha256 不同，而解开后的文件逐个字节相同。这是 D282 的后果，不是残留 bug。
     如果将来有一个**按归档 sha256 校验发布**的外部流程，它会只认其中一边——到那时才需要
     决定“谁的 deflate”。在那之前，互换性（D282 的实测）就是判据。
131. **`zip` crate 与离线依赖树（S55 新开，小事但会再撞）**：`archive::pack` 的容器是手写的
     （D283），而 D285 把“三方库可以用”当成了前提——两者不矛盾，但需要写下来：
     **`zip` 不在 `Cargo.lock` 里，本机离线加不上**。所以下一次有人要改打包逻辑、
     或者要读一种当前 reader 不支持的 zip（如 zip64 大文件、加密条目），
     第一件要查的是**能不能联网**，而不是“怎么写”。
     能联网时的行动：把容器换成 `zip`，但保留 `packedAt` 常量与排序（D284），
     并用 `pack-cmp.ps1` 的 23 条重跑一遍（它比的是解开后的文件，所以换实现不阻力）。
132. **`theme new` 打的是 Go 语法，`theme list` 说它不能用（S56 新开，过渡态）**：
     starter 是 Go 目录布局 + `html/template`（S55 逐字节对齐的产物），而 Rust 的渲染器
     只画顶层 + minijinja。两者都对：`pack` 是**发布工具**（产物给两边生态用），
     `list`/`build` 是**渲染工具**（画本站）。迁移期它们必然朝两个方向。
     纯 Rust 之后 starter 要改成 minijinja 语法（同时 `pack` 的对拍目标从“与 Go 相同”
     变成“能被这一侧解开”）——**在那之前不要把它当 bug 修**。
133. **`theme list` 的 `problem` 是相对本引擎的（S56 定型）**：对拍 8/10，差的 2 条
     是同一个 Rust 语法主题：Rust 说能画，Go 说
     `offers layout "links" to page but has no layouts/page/links.html`。
     这不是“还差两条要对上”，而是**这一列本来就是相对量**。任何把 `theme list`
     输出当成环境无关事实的下游（脚本、CI 断言）都会在这里错。
134. **`theme verify`/`add`/`use`/`remove` 与 plugin 六条尚未搬（S56 续）**：
     `list` 已进（`themecmd.rs`）。`verify`（Go: `internal/themecheck` 321 行，build 与
     serve 两路逐字节比）在 Rust 侧不平凡——Rust 的 build 与 serve 共用 `Pages`，
     但 serve 会注入 live-reload（D279），所以差异真实存在，verify 要能把它论证成
     “只差注入那一块”。`add`/`use`/`remove` 是写磁盘 + 改 `kite.yaml`，与 studio 的
     `apps` 页同一件事，应该共一条写路径。
     **S57 更新**：`use`/`remove` 已完成（`themecmd.rs`），`list`/`enable`/`disable` 已完成
     （`plugincmd.rs`）。剩下 `theme verify`、`theme add`、`plugin add`/`remove`/`verify`。
135. **插件注入已落地，但只有 `inject` 那一半（S57 新开）**：`render::inject` 覆盖
     `at`/`pages`/`kinds`/`when`/`skip`/`html` 全部选择器，`asset` 可调，上下文是
     `{Settings, Site, Page}`（D294/D295）。**未跑的是另一半**：`plugin.yaml` 声明了 `hooks`
     的插件被 `plugin::open` 直接拒（D291），所以 WASM 侧一个都没跑——`kite.lock` 里的
     权限（`hosts`/`grant`）算得出来、也没有执行者。这不是“没搬完”，是**这个构建没有那个能力**，
     拒得响亮是正确形状。对拍证据：`inj-cmp.ps1` 两边各自建三页（home/single/404），
     注入的 3+4+2 行逐字节同；`inj-serve.ps1` 现取 `/` 与 `/posts/hello/` 也逐字节同。
     没覆盖的选择器：`when` 的嵌套 map 值、`skip` 对 bool 与 list 的 Go `fmt.Sprint` 语义——
     各有一条单测，但没造过真项目。
136. **`serve` 的 `/404.html` 两边不同（S57 发现，既有，非注入引入）**：Go 答 404 + 空 body，
     Rust 答 200 + `public/404.html` 的字节。原因是 Rust 的 `render::page` 先试
     `published_page()`（§7-101 的同一个设计），而 `public/404.html` 在 build 之后确实是个文件。
     注入让这条差异变得刺眼（Rust 那份有插件代码，Go 那份连页面都没有），但差异本身与注入无关。
     **不要拿本轮的树去复现它**：它需要一个跑过 `kite build` 的项目。
137. **`as_jinja` 的空白保留是刻意的（S57，单测钉住）**：`{{ .X }}` → `{{X }}`（点与点前的空白都去），
     但 `{{ X }}` → `{{ X }}`（本来就没有点，一个字节都不动）。两种写法在 minijinja 里读到同一个值，
     所以“改哪个”不是对错问题；选“不动”是因为它让“我只改我必须改的”成为可检查的规则。
     第一条单测写错过这个期望（以为是“总是去空白”），红了一次——**测试写错与实现写错长得一样**。
138. **覆盖面就是三条可执行的判据（S58 定型）**：命令看 `--help` 的行数、API 看是否 501、
     字节看两棵树的 SHA256。三条都不能用“读代码”代替：读代码会得出“`ROUTES` 有 66 条所以 66 条都有”，
     实际上 47 条作答。反面也一样：47 条不许胜过“也不是 501”就收工，还要与 Go 的状态码逐条对——
     0 差异那一条才是结论。
139. **按“用户会不会撞到”排序，而不是按模块排序（S58）**：19 条 501 里最前面的不是边角，
     是 studio 的两个列表页（`GET /themes`、`GET /plugins`）——装纯 Rust 二进制，那两页就是空的。
     按模块排会把它们放在“themes/plugins 族”里，看起来和 `PUT /github` 同级；按撞击面排，
     它们前面没有任何东西。
140. **两个引擎各自都对、合起来错的那类 bug，只有对拍能抓（S58，D298）**：generator 与插件注入
     的次序不是任何一侧的 bug——Go 的次序是 hook 注册序的产物，Rust 的两次调用各自正确。
     差的是一个**组合关系**。单测能做到的是把组合写成断言（`credit < plugin`），
     做不到的是“想到要断这条”——那是 `build-cmp.ps1` 的 9 个文件差异指过来的。
141. **`serve` 差 5 个 flag、`run` 差 11 个，两边不是同一类差异（S58 量出）**：
     `serve` 的 `--impl`/`--rust-bin` 是**迁移期外壳**，删 Go 时必须消失，不是待补项；
     `--cache`/`--cache-query`/`--pprof` 是待定（§7-128）。
     `run` 的 11 条不同：Rust 的 `run` 是“固定预设 + `--no-open`”，Go 的把 serve 全部 flag 摊开。
     **行为等价**（都开 drafts/admin/watch/live-reload/write），但**命令面不等**：Go 能写
     `kite run --watch=false`，Rust 只能 `kite run`。这是可以补的，不是设计分歧，但补之前要先定
     “`run` 到底是预设还是全旗标”。
142. **19 条 501 里，前四条是一整层使用面（S58）**：`GET /themes`、`GET /plugins`
     （studio 两个**可见页面**）、`PUT /github`（Connect GitHub）、`POST /export`（导出）。
     前四条都在**读路径**上、都是一段 JSON、都没有新依赖，与“还要接 WASM”不是同一类工作。
     排在它们后面的才是 `theme add`/`verify`（要接索引与 `kite.lock`）与 12 条 CLI。
     **判据是“用户会不会撞到”，不是“模块搬完没”——按模块排会把可见页面放在边角位置。**
143. **`api-cover.ps1` 的 66 条是路由表，不是实现表（S58）**：Rust 的 `ROUTES` 与 Go 逐条相同，
     但只有 47 条有 handler。未搬的 handler 自己说 `501 not ported yet: METHOD /api/v1/path`——
     **诚实地说不行**是正确形状，因为它让“搬没搬”成为一个可测的布尔量，而不是读代码。
     反例：若未搬的路由直接回 404，这 19 条就会被当成“路由不存在”而不是“还没做”。
144. **loopback 上根本没有 setup 流程，探针站必须从环境变量拿账户（S58）**：`POST /setup` 在
     `--admin` + loopback 下两侧都回 `409 already_set_up`——因为 `setup.New` 只在“studio 从外部
     可达且无密码”时才建（`internal/serve/server.go` L221）。这不是版本差，是设计：
     “把服务器给一个账户才能从外部可达”在那个窗口里是唯一的事。
     所以 API 探针要登录就必须给 `KITE_ADMIN_USER`/`KITE_ADMIN_PASSWORD`，不能指望 setup 表单。
     **一个在测试里看着像版本差的东西，可能是一个让人在设计上就不该走的路。**
145. **`help` 在 Go 是一条命令，在 clap 里不是（S58 对比时发现）**：`kite help` 在 Go 里 exit 0、
     打印完整帮助；Rust 报 `error: unrecognized subcommand 'help'`、exit 2。所以“顶层命令
     21 vs 9”里那 12 条包含了 `help`——它与 §7-96 是同一类（入口形状不同）。
     既然 help/usage 文本不算约定（用户已裁），`help` 也不应该算必须逐字节对齐的命令；
     但**“21 条都试过”这件事要写清楚**，否则 21 这个数字会被读成“Rust 真撑不住 12 条”。

146. **主题/插件列表的“能不能用”是相对本引擎的（S59 第一次落在一个 API 上）**：
     对拍语料里有个 `paper` 主题，它是 Go 模板形状（`layouts/` 下是 `html/template`），
     Rust 按 D287 判它不能画、`problem` 写那句“this theme is written for Go's templates…”
     并且**不读它的 i18n 包**（一个不能画的主题没有可服务的词）。于是 12 条 JSON 里 4 条不同：
     `screenshot` 为空、`schema` 换成 `values`、标题回落到清单原文。
     **这不是回归**：换成 `default` 主题，12 条就是 12/12。与 §7-133 是同一件事，
     只是以前它落在 `theme list` 的一行里，现在落在 API 上（铁律 #218）。
147. **API 作答 52 / 66，14 条仍 501（S59 量出）**：66 条路由，52 条真的作答且**状态码与 Go
     零差异**；14 条 501 是 `GET /openapi.json`、`POST /site/pin`、`PUT /github`、`POST /export`、
     `PUT|DELETE /contents/{id}/media/{name}`、`GET|PUT|DELETE /taxonomies/{t}/terms/{term}`、
     `POST /themes`、`DELETE /themes/{name}`、`POST /plugins`、`DELETE /plugins/{id}`、
     `PUT /plugins/{id}/enabled`。判据仍是铁律 #143：未搬的 handler 自己说 `501 not ported yet`。
     下一轮按撞击面排：`PUT /github` → `POST /export` → 主题/插件的写面。
148. **坏主题的截图：Go panic（连接断，000），Rust 404（S59 记录，不模仿）**：
     `internal/api/themes.go:83` 在 `findTheme` 之后无条件解引用 `one.Theme`，一个 `screenshot:`
     都读不出来的主题就让整个连接断掉（`runtime error: invalid memory address or nil pointer
     dereference`）。Rust 答 `404 {"code":"not_found","message":"this theme has no screenshot"}`。
     **为什么不用对拍把这条也弄绿**：模仿一个 nil 解引用要刻意写一个会 panic 的分支，
     那是唯一一种“为了对拍去制造 bug”的写法（D301）。
149. **`layouts_for` 里空 kind 是“全部”（S59 修，D302）**：`GET /themes/{name}` 的 `layouts`
     走 `content_types::layouts_for(layouts, "")`。Go 的 `layoutsFor` 用
     `if kind != "" && !l.ForType(kind)` 跳过，所以空 kind 不筛；Rust 原来无条件
     `.filter(for_type(kind))`，而 `for_type("")` 对“只给 page”的 layout 答 false——
     默认主题的 `links` 于是从详情里静默消失。修法是 `kind.is_empty() ||` 短路，并补一条
     断言“空 kind 给全部”的单测（原来只有“page 只给 page”那一条，**它证明的是筛选生效，
     不是筛选的上界**）。
150. **e2e 里没有 `/themes`/`/plugins` 的 spec（S59 发现）**：`web/e2e/` 的 21 条 spec
     覆盖编辑器、保存后索引、发布、设置、会话、列表、装应用、release——没有一条打开主题页
     或插件页。所以这两页 501 时整套 e2e 仍只红一条（`github.spec.ts`）。**这不是“页面能用”，
     是“页面没被看过”（铁律 #217）**。要补的话是一次真正的 studio 点击，不是再写一个 HTTP 探针。
151. **同一个 `i18n/*.yaml`，两个消费者两种读法（S59，D300）**：渲染器的 `render::i18n`
     要**合并**（语言 → 英语，缺词回落，页面上不能出现空字符串）；studio 的 `packs.rs`
     只要**这一种语言的包**，没有就照清单原文写描述。写“主题的另一种语言”时如果只想到
     渲染器，`GET /themes?language=zh-CN` 就会开始返回英语——而它看起来完全正常。

152. **一个共用句柄的注册表会把“只读”变成进程的旗标（S60，D303）**：Turso 的 `DATABASE_MANAGER`
     一个文件一个 `Database`，`lookup_in_registry` 把已有的那个**无论新开的人要什么旗标**都交给他。
     于是 Rust 侧“每次读都 `read_only(true)` 开一个”在 `--impl=rust` 下变成：读句柄留在注册表里，
     接着 `reconcile` 的写开拿到的是那个只读对象，答 `database is readonly`，那一趟索引更新就整段丢了。
     **错的是把旗标当成每次 open 的属性，而它其实是整个进程对这个文件的身份的一部分。**
     修法不是让读容忍错误，是让读按“谁写这个文件”来开（`ReadModel::new(path, writes)`，
     `read_only(!self.writes)`）。判据是一条单测：读句柄活着时写开还能成（D303、§5.55、铁律 #219）。
153. **“把子进程起起来”和“子进程能答”是两件事（S60）**：`--impl=rust` 的交接在 S54 之后少了 `--admin`，
     于是父进程把 API 路由到子进程、子进程答的是站点自己的 404 页——**路由在、内容不在**。
     这不是子进程坏了，也不是代理坏了；是同一扇门两侧各占一半：`serve --port 0` 不带 `--admin`
     就是“不挂 studio/api”（S54 把它变成旗标）。**任何把 `serve` 起在测试或脚本里的地方都要说清
     它要答哪一半**——`web/admin_parity_test.go` 与 `internal/serve/impl_parity_test.go` 各缺一次，
     两个测试的读法也因此必须各自补一行才成立（铁律 #220）。
154. **压缩过的字节不能被当成“还没压缩的”再编辑（S60，D304）**：`--impl=rust` 下页面是 gzip/br/zstd 之后
     才 `inject` 的，而注入随后把 `Content-Encoding` 删掉——读者拿到的是一段“没说自己是压缩的”压缩流，
     脚本落在流之后而不是页面里。Go 的规则在 `writePage`（`server.go:883`）：开着重载就注入并**不压缩**，
     关着重载才协商压缩。**“把压缩的名字摘掉”不是解压**：它只让一个已经坏掉的字节序列变得不可诊断。
     修法是把这件事写进类型（`render::Sent::{Negotiated, AsIs}`）并在 `injected` 里断言它没被违反（D304、铁律 #221）。
155. **搬完的路由会让指向它的测试过期（S60）**：`TestTheRustApiIsServedByAChildProcess` 从 `d14cb60`（11-24 17:49）
     起一直拿 `GET /api/v1/site` 当“还没搬”的证据，而 `/site` 在 `4a4cc56`（11-24 21:37，四小时后）就答 200 了。
     那条测试此后绿着，但它证明的是“交接走通了”，不是“子进程在答”——直到这一轮实测红。
     判据是 **`--impl=rust` 的交接测试必须指向一条仍然 501 的路由**，并且每搬一条就换一条（D306、铁律 #222）。
156. **一次写的外面顺序就是它的规格（S61，D307）**：`PUT /github` 一次造出 token 文件、remote、
     workflow、首提、push、Pages。Go 与 Rust 的写法都是“先把每一个能拒绝的问题问完，再落第一个字节”，
     于是**拒绝之后项目逐字节不变**——测试用 5 种拒绝断言 `.git`/`.github`/`.kite/secrets/github.json`
     仍然不存在。反过来的写法（先 `git init` 再问）会把失败留成半个站，而作者看不出哪一半是它造的。
157. **对快门不齐时，把门写出来（S61，D310）**：Go 的 serve 不能指向假 GitHub API，所以
     `PUT /github` 的对拍只覆盖“第一次网络请求之前”的 7 条拒绝（逐字节）；成功路径由 Rust 自己的
     E2E（假 API + 真 bare 仓库 + 真 `git`）证明。**一处“对拍比单测窄”的地方写进文档，
     不让它看起来像覆盖了全部**——否则下一个人会以为成功路径也被对拍过了。
158. **一个项目能建，两边就都要能建（S62，D313/D314）**：`kite build` 在 Rust 上接受两个文件
     用同一个 id（Go exit 1），而导出会把这个站打成 zip 交给人；带 BOM 的 `kite.yaml` 在 Go 上
     建得出来、在 Rust 上报“more than one document”。两个都是**同一个项目的两份答案**。
     判据不是“新功能对不对”，是 **`build-cmp`（逐字节）+ `export-probe`（条目）+ 四种 BOM 项目**
     三条一起跑；把旧路上的断言拿来给新路做前置（铁律 #223/#224）。
159. **归档名里的钟不是字节，条目才是（S62，D313）**：`POST /export` 的 zip 里，
     `Content-Disposition` 带一个到分钟的钟（Go 侧测试冻结、Rust 侧是真的），deflate 流也允许不同。
     **验收只看条目名与条目字节**；把“归档字节相同”写进断言，会让一个正确的实现因为压缩器的选择而红
     （Go 自己的导出测试也是解开再比）。
160. **一个装包的对拍不比归档字节（S63）**：`themes_write_parity_test.go` 比的是状态、头部、正文
     与磁盘上的文件，**不比 zip 本身**——两个实现读 zip 用的不是同一个库，而安装的判据是
     “文件落在了哪里、是不是逐字节”（与 §7-159 的导出同一条规则）。
161. **一条写面的“测什么”要写出来（S63）**：主题写面对拍里有两件事**不**比：Go 的 `layouts/`
     检查（本侧不抄，D319）、上传主题的截图（Go 从一个已经加载的主题服务，本侧从归档字节里看）。
     两条都写在测试文件的开头，因为“没比”和“比过了”在报表上长得一样。
162. **新代码带进来的 lint 当天修（S64）**：`cargo clippy --workspace --all-targets -- -D warnings`
     在 S64 新写的 `origin.rs` 上红了两条（可省 `'a`、可合并的 `Some((_, z)) if z.is_empty()`）。
     单独一条提交，因为“旧代码本来就有的”与“本轮带进来的”代价不同：后者会让下一个人以为 clippy
     在这个仓库里是可选项，而它正是这个仓库用来代替“逐行翻译”的基础设施之一。
163. **一条没人比过的断言不是“通过”，是“没测”（S64，D321）**：`sameFile` 把页面的头也一起比，
     于是一次新加的对拍红了三条（`Cache-Control`/`ETag`/`Last-Modified`）。查下去它是 S45 用户
     拍板的偏离（D242）：页面层 `no-cache`、API 层逐字节。**偏离本身没错，错在它从 S45 之后
     没有任何一条测试比过它**，于是它既不是“绿”也不是“红”，只是没人看。
164. **门的作用可能是另一道门的顺序（S64）**：origin 检查与会话检查各自都能“工作”，
     但只有 origin 在会话**之前**，它才能拦住“带合法 cookie 的跨站请求”——而那正是它唯一
     该拦的场合。所以验门不能各验各的，要验“先问什么、后问什么”（铁律 #226）。
     同理反方向：站点页面**不在这道门后面**，要用另一条断言验，而不是用“API 拒了”暗示。
165. **一个对象没有自己的记录时，它的版本属于整个集合（S65，D324）**：词只是每个条目
     front matter 里的一串字，所以一个词的 ETag 不能是“某一行”，只能是“哪些条目、各自多新”
     的摘要（`term:` + sha256 前 16 字节）。若只盖住一行，“另一个条目也开始写这个写法”那种改动
     就不会被发现——而它恰好是接下来那次改名要重写的文件之一。
166. **从文件作答的实现，要算出索引一会儿后会写下的那个字符串（S65，D326）**：
     `--impl=rust` 时子进程不拥有索引（`--omit-index`），所以改完一个词条的答复从刚写下的文件投影。
     而 `excerpt` / `modified_at` 必须与索引下一轮 reconcile 写的那个一模一样，否则“改完马上读”
     会看到两个不同的值，而两个都“看起来是对的”。
167. **证人的反向也要成立（S65，D327）**：`impl_parity_test.go` 的 501 列表本轮没变（那三面仍是 501），
     但同时加了三条**必须 404** 的空段路径（`/contents/`、`GET|PUT /taxonomies/t/terms/`）。一个“未搬”的证人
     只证明“本侧还没做这一条”；它不证明“本侧不会把一条不存在的路径当成它”。
168. **`kite-index verify` 仍只看 stat，不看 git（S66，未验）**：`verify` 报的是“这个文件的 size/mtime/racy
     与记忆不同”，而 Go 的 `Reconcile` 还会为 `git diff` 说变了的文件强制重读一次。写侧对拍盖住了这条
     （整棵 dump 一致），但 `verify` 自己那份报告没有：一个 checkout 之后它仍然会说 `current`。
     要不要让 `verify` 也跑 git，得先回答“verify 问的是哪两件事”——它与 reconcile 不是同一个问题（§5.61）。
169. **`git.rs` 只有 `parse()` 有单测（S66，未验）**：`head`/`changed`/5 秒超时/抽干管道都没有自己的测试，
     它们第一次被跑是在 `go test ./internal/index/` 里（`after a checkout` 那条）。这不等于没证：那条
     subtest 跑了真 git；但“超时时答 None”与“大 diff 不会把自己卡死”两件事没有任何一条测试直接问过。
170. **"1 MiB 是截断不是拒绝"没有证人（S67，未验）**：`pin::checksums` 用 `take(1 << 20)` 截断，超过的部分
     不进摘要——与 Go 的 `io.LimitReader` 同规则（D333）。第一版写成了"超限就 `Answer::Other`"，
     是读 Go 源码读出来的，不是测试抓到的：假 release 服务器只发几十字节。要证它得让假服务器发
     1 MiB + 1 字节的两份清单（一份把目标行放在前 1 MiB 里、一份放在它之后），
     并断言前者记下的摘要对、后者与 Go 一样"找不到这个归档"。
171. **"`kite.lock` 读不出来"这条路上没有对拍（S67，未验）**：Go 的 `pinKite` 在读不出锁时返回 `lockError`，
     被 `failErr` 兜底成 500 `internal`；本侧 `record()` 返回 `anyhow` 再 `internal()`，句子逐字对上
     （`file store: …; fix the file, or delete it to forget where packages came from`），
     但没有任何一条测试比过这条路上的两侧答案。写一个坏锁再 POST 一次，两行就能验。
172. **`/site/pin` 的 CLI 面（S69 已补）**：`kite wrapper` 已搬（`kitew.rs` + `wrapper.rs`，
      对拍 `internal/cli/wrapper_parity_test.go`），`POST /site/pin` 于是有了作者能按的那一面。
      搬的时候发现旁边的 `kite init` 从不记摘要——那条不是 API 的缺口，是 CLI 的，已在同一轮补上
      （`pin::pinned_now`）；详见 §5.64。
173. **`Answer::Other` 的三种成因在日志里分不开（S67）**：500、清单里没有本 release 的归档、网络断
     都归到同一个 `checksums:false`，答案上这是对的（Go 也一样），但排查时看不出是哪一种。
     要不要在日志里分开记，等真有人问起再说。

174. **`TestTheRustApiIsServedByAChildProcess` 红着（S68，已知，等退役）**：它拿
     `/api/v1/site/pin` 当"尚未移植"的见证，S67 搬完了，于是它断言一件勾选过的事实。
     它测的是 `--impl=rust` 这套转发（Go 主机 + Rust 子进程）本身；那是要退役的机制。
     删它的正确时机是 Go 下线，与 `impl_e2e_test.go`、`--impl`、`--rust-bin` 同一次删。
     **在退役前给它挑一条新的"未移植"证人是不可能的**——因为一条都不剩了（D344）。
175. **浏览器套件现在只跑 Rust（S68，已改，未在 runner 上验）**：`web/e2e/global-setup.ts`
     优先用 `KITE_BIN`（解析成绝对路径、`access` X_OK），没有它时**编 Rust 二进制**
     （`CARGO_TARGET_DIR` 指向临时目录，所以嵌进去的正是刚编的 studio），不再编 Go。
     `.github/workflows/ci.yml` 的 e2e 任务也换成 `dtolnay/rust-toolchain@stable` +
     `cargo build --release -p kite-cli`，并**故意不装 Go**：套件若不再由 Rust 服务，这个任务
     会失败而不是安静地回落。`Makefile` 的 `e2e-rust` 早已是 `rust-build` + `KITE_BIN=$(RUST_BIN)`。
     本机验过两条：CI 那条构建命令 4m10s 出 `target/release/kite.exe`；不设 `KITE_BIN` 时
     fallback 自己编出二进制后 `session.spec.ts` 绿（1 passed）。**没验的是 GitHub runner 上的
     结果**（Rust 工具链、Chromium、studio 的 `dist` 三样都依赖 runner 环境）。
176. **GPS 剥离仍是最大的"非 CLI"缺口（S68，未搬）**：`internal/render/img` 共 1,605 行
     （`location.go` 941、`process.go` 283、`processor.go` 244、`recipe.go` 137），
     覆盖 JPEG APP1 EXIF/XMP、PNG `eXIf`/`tEXt`/`zTXt`/`iTXt`、WebP、HEIF/AVIF。
     它是"上传的图片里带着拍摄地"的唯一一道门；两边测试 504/311 行。
     这是 Phase B 的隐私面，不是"少一条命令"。
177. **`-j` 里 `Meta` 的空列等于 `null` 还是 `{}`（S68，已按实测对上，但没有穷举）**：
     `of("{}")`、`of("")`、`of("null")` 三种空列在本轮只对拍过前两种（front matter 总是对象）。
     若某个条目写了 `meta: null`，Go 的列里会出现什么，没有实测。

178. **`kite init` 从不记摘要（S69，已修）**：Go 的 `pinNew` 取 `checksums.txt`（10 秒期限，
      失败照建），Rust 从 S49 起只写 `version`、`checksums` 永远空。它没被任何测试抓住，因为
      `init` 的落盘字节只在一个地方比过，而那里比的是"两份 init 的输出"，**两边都不带摘要时是
      相等的**（铁律 #238）。`init_pin_parity_test.go` 现在断言 lock 逐字节且带 mirror 的摘要；
      也断言**关着端口的项目仍被建出来**（钉着没摘要的版本）。
179. **`wrapper` 的 note 句子带请求库自己的错误（S69，已知差异，不抄）**：抓不到 `checksums.txt`
      时 Go 打 `%v`（`Get "URL": dial tcp …`），Rust 打 ureq 的文本。这是语言自己的措辞，
      同 D343，对拍比前缀 `… could not be fetched: ` 不比整句。**它同时是一个探针的陷阱**：
      `s69-wrapper-probe.ps1` 第一次跑时，Go 那一刻真的取到了 GitHub 的摘要、Rust 超时，
      于是第七例"不同"——那是网络状态不同，不是实现不同。这类用例要么开着 mirror 跑，
      要么约定不比较。
180. **`kitew` 的模式那三条测试本机只有 Windows 那一半在跑（S69）**：`kitew.rs` 用
      `#[cfg(unix)]` / `#[cfg(not(unix))]` 分支（`set_mode` 90/95 行、`mode_moved` 107/117 行），
      三条模式测试也各自 `#[cfg]`。本机是 Windows，于是**只有 `#[cfg(not(unix))]` 那一份跑过**；
      unix 那一份的正确性本轮没有证人（CI 里 `cargo test` 那一步在 ubuntu 上会跑到它，
      但本轮没看那次输出）。"模式变了也算变了"这条规则因此是**按代码写进去的，不是按运行验过的**。

181. **`apply` 的 push 失败不填 `Remote`（S70，已修，但同类缺口可能还有）**：`POST /api/v1/publish`
      与 `kite publish --push` 走 `apply`，`GET /publish` 与 `kite publish --push`（无路径时）
      走 `remote::push`。两条走同一个推，只有后者填 `Result.Remote`，所以前者的答案一直缺
      "远程往前走了"那段（§5.65、铁律 #240）。已让 `apply` 在 `remote_moved` 时问
      `remote_change`。**没有做的是把这个模块的每一条路都列一遍**：还有没有别的地方
      两条门进一条路、只比过其中一条，没有查。
182. **`--rebase` 的成功重放没有对拍（S70）**：本轮比的是"远程往前走但没碰这次发布文件"时
      两侧都**拒绝**（并且不丢提交）。`--rebase` 真的把提交放到远程之上、且两侧结果一致，
      这一半没有测试：造那样的用例要让两边分别 `git fetch` 到同一个上游状态，而上游提交
      的哈希又因时间不同而不同，遮罩得比现在更深。Rust 侧的 `remote::replay` 自己有单测，
      但没有 Go 对拍。
183. **`publishcmd.rs` 的 JSON 只比了 dry-run（S70）**：`--dry-run --json` 与 Go 逐字节相同，
      但 `--json` 用在真发布的路径上（`payload` 带 `at`/`commit`/`committed`）没有对拍——
      那两个字段里的哈希与时刻都是本机自己的。要验它得先定下"哪些字段是形状、哪些是事实"，
      这与 §7-179 的 note 句子是同一类问题。


233. **`import hexo` 还没搬（S71）**：`internal/importer/hexo` 782 行（`front.go` 159 +
     `hexo.go` 623）：front matter、permalink 映射、资源目录、别名、无时区日期的读法。
     它是唯一一条**会写内容文件**的命令，所以对拍要比**迁移之后的整个项目树**，
     不能只比 stdout（S66 的做法是目录级字节对比，这里还可以多一层：两边各 build
     一次，比 404 与 permalink）。

234. **`theme add`/`verify`、`plugin add`/`remove`/`verify` 还没搬（S71）**：要的是
     `apps::install` 那条写入路径的第二个门。和 `auth remove` 同类（D343、
     铁律 #243）：一个函数、两个门，人和进程对“空”与“冲突”要的话不一样
     （`--force`、`--yes`、变更确认）。

235. **`serve --cache`/`--cache-query` 还没搬（S71）**：`--cache` 是 S71 那个 QPS
     对比里 Go 侧公平比较的前提（Go 默认每请求重渲染，比出来 233× 是功能差不是
     速度差）。搬它不只是搬一个旗标：它要的是“预渲染进内存池”那条路。

236. **`serve --pprof` 还没搬（S71）**：只有性能调优才撞到；本机也没有可用的采样器
     （S71 之外那段：`samply` 的 ETL 处理失败、`xperf` 拒绝、`wpr` 要提权）。

237. **`write_json` 的转义是全局修补（S71）**：`go_escape` 现在在出口做，但
     `wire::go_escape` 只覆盖 `<`/`>`/`&`。若哪天发现 Go 还转义了别的
     （比如 `U+2028`/`U+2029`），要改的是同一个地方（铁律 #244）。

238. **镜像从来没有被 CI 之外的东西构建过（S73）**：本机没有 Docker，Docker Hub 不可达。
    所有本地验证都是"逐个运行时前提实测"，不是"镜像跑起来了"。第一道真检验是
    `rust` 分支上的 `docker.yml`。若它红，读的是 `build-push-action` 的输出——
    `busybox:musl` 那个 tag 是否存在会是第一条 `FROM` 的错误。

239. **`--addr` 的超集方向要守住（S73）**：Rust 现在接受 Go 拒绝的裸主机。方向对
    （没有一条 Go 命令行被 Rust 拒绝），但任何未来对 `--addr` 的改动都要保住这条。
    `TestABareHostIsTheRustSuperset` 是那个守卫：它同时断言 Go 拒绝（带
    `missing port in address`）和 Rust 接受。

240. **`ci.yml` 的 YAML 没有解析检查（S73）**：S68 一处键挤在同一行让整个工作流
    解析失败，而在 `bd8b794` 上它已经存在。没有 lint 会发现它。加一条
    `python -c "yaml.safe_load(...)"` 式的检查是值得的，代价几乎为零。

241. **`busybox:musl` 里的 `-h`/`whoami` 没被测过（S73）**：`/etc/passwd` 是手写的，
    `USER 1717:1717` 是数字形式，所以运行时不依赖它。但这只测过 `version` 与
    `git --version`。`kite auth set-password` 在容器里要读终端，那条路没走。

242. **`--cache` 是公平对拍的前提（S73 仍然未做）**：Go 默认每请求重渲染，
    没有 `--cache` 的 Rust 数字不能与它比。这一条在 §9 表里排第 6，但它也是
    §7 里唯一一条"做了才能做别的"的。

243. **arm64 的实际耗时不详（S73）**：build 阶段故意跑 QEMU 原生编译，
    `turso_core`/`tantivy` 在这种模式下可能要很久。`cache-from: type=gha` 会缓解
    第二次，但第一次是未知的。如果它超过 runner 的 6 小时，改法是给 arm64 一份
    单独的 `CARGO_TARGET_DIR` 缓存，而不是回到交叉编译。


244. **`release.yml` 的 verify 还在验 Go，而它 gate 的 image 已经编 Rust（S73）**：那个 job
    跑 `go test -race ./...` 并 `go build ./cmd/kite` 后再 `build --verify`，而 `image`
    job 构建的是 `Dockerfile`——现在是 Rust 的。**gate 验的不是它 gate 的东西。** 只要
    Go 还在树里，这条不算致命（Rust 有自己的 CI job），但 `--impl` 一退役就必须一起改：
    verify 换成 `cargo test --workspace` + `cargo build --release --p kite-cli` + 对 Rust
    二进制跑 `build --verify`。S73 只修了 registry（只推 ghcr），没有碰这条。

245. **新的 `Dockerfile` 还没在真机上编过一次（S90）**：本机没有 Docker，所以能做的都做了——
    `docker/dockerfile-check.py`（指令完整、COPY 源存在、每个 stage 声明它读的变量）、
    `docker/cnb-check.py`（六个 job 步骤一致、mirror 一个不少）、`docker/browsers-test.sh`
    （真跑 `browsers.sh`，用替身顶 Playwright），加上一份**完整的 release 构建**
    （空 `CARGO_HOME` + `sparse+` rsproxy + 干净 target，5m23s 成功，版本戳对）。
    **没做的：`docker build .`。** 第一推要盯三处：`apt-get update` 在 bookworm 上的
    `-security` 路径、`rustup` 在 `rsproxy` 上的 `RUSTUP_DIST_SERVER`、以及 arm64 上
    Chromium 的 `--version` 是否真能起来。

246. **`docker-compose.yaml` 指着 `ghcr.io`，而 CNB 发的是自己的 registry（S90）**：
    GitHub Actions 在这个 fork 上不跑（D357），所以 `ghcr.io/bailangvvkruner/kite:latest`
    只会在有另一条路径推它时存在。两处 `:latest` 各自漂移是 D355 反对过的事，只是现在
    多了一个真正的第二处。要么 compose 改指 CNB 的地址，要么在 `$` 分支上同时推两处。
    改一条文档里的默认地址，比同时维护两个 registry 便宜。

247. **`gitsrc` 阶段已被删掉，留下的只有它要绕的四个坑（S90）**：本轮试过从源码静态编
    git（`zlib-static`、`NO_REGEX=NeedsStartEnd`、`-std=gnu17`、C23 的 `thread_local`
    撞上 git 2.47.1 的结构体名），它真编过，但最终改成用 apt 的 git（D372）。那个阶段
    **不在文件里**，因为不参与构建的配方会腐。这四个事实记在 D372 里；下次真要静态 git
    就从那里重新搭一遍。

248. **e2e 的 21 条没有被 `--target e2e` 逐个确认过（S90）**：套件的条数是从
    `web/e2e/*.spec.ts` 的 `test(` 数出来的（2+9+1+2+1+1+1+1+3=21），不是从一次真实的
    运行里读出来的。第一次 `--target e2e` 成功之后应该把这个数字写进这里，之后仍然是
    21 就是没漏跑、变了就是套件改了。

249. **`clang-sys` 的 `LIBCLANG_PATH` 报错会让人去装 LLVM，而本仓库不需要（S90）**：    依赖树里有 `turso_sdk_kit → bindgen → clang-sys`，而 `clang-sys` 的 build script
    在找不到 libclang 时会 `panic!`，报错点名 `LIBCLANG_PATH`。这一点已经写进 Dockerfile
    的 `rustup` 那一层旁边（原因：`bindgen` 的默认 feature 含 `runtime`，走 `libloading`
    在运行时加载）。但**这仍然是个只能靠注释拦住的陷阱**：如果哪天有人把 `bindgen` 的
    `default-features` 关掉，或者在 workspace 里开 `static`，构建就会在 clang-sys 里
    panic，而报错不会说“你不该装 LLVM”。触发它的症状是 `clang-sys` 的 build script
    退出码 101 加一行 `called \`Result::unwrap()\` on an \`Err\` value: "couldn't find any
    valid shared libraries matching: ['libclang.so', ...]"`。

250. **S90 的这一次推送（`acb843b`，2026-12-04 20:33）是这套流水线的第一次真实运行，结果是红的（S90）**：
    本机没有 Docker，所以 `docker build .` 从没被执行过。这一推之后在 CNB 上看到了真结果：
    两次 push 的构建都在 **17.5s / 18s** 失败，`× 0/2`（两个架构都没过），失败在第一或
    第二步，**镜像构建那一行根本没开始**。

    日志原话（`cnb-isa-1k90nrj88`）：
    ```
    set -eu
    python3 docker/dockerfile-check.py
    python3 docker/cnb-check.py
    sh docker/browsers-test.sh
    sh: line 2: python3: command not found
    Finished, code: 127, duration: 0.1s
    ```

    根因很蠢但很致命：**CNB 的节点镜像里没有 `python3`**。这台写脚本的机器把同一个程序
    叫 `python`（`D:\aaa\Python\python.exe`），而我是一直用它手跑这三个脚本的，所以
    `.cnb.yml` 里那行 `python3` **一次都没被真正执行过**。本地 `python3 --version` 同样
    是 `command not found`——这个差异一直摆在眼前，但“我本地跑通了”把它盖住了。

    修法：三份检查搬进 Dockerfile 的 `check` 阶段（D373），节点只跑
    `docker buildx build --target check .`；`docker/cnb-check.py` 增加一条静态检查，
    见到 stages 里调用解释器就报错（D374）；`make check-image` 跑同一条命令。

    **修完之后又红了两次，每次都是新的一层，每次都比上一次深：**

    第二次（`f34ef7d`，37.8s）已经跑到了 `--target check`，python3 装上、脚本跑起来，
    然后 `dockerfile-check.py` 报 `COPY source does not exist: web/package.json`（十三条）。
    **检查器是对的，它站的位置错了**：`check` 阶段只 COPY 了 `docker/` 和两个文件，
    所以那些源码确实不在。改成 `COPY . ./`（与真构建用同一份 `.dockerignore`）。

    第三次（`98fad02`，2m35s）过了全部检查，**镜像构建第一次真的开始了**：rustup 装了
    `1.90.0`，`cargo fetch --locked` 拉完 451 个 crate，然后
    ```
    error: rustc 1.90.0 is not supported by the following package:
      notify-types@2.3.1 requires rustc 1.91
    ```
    退出码 101。**`RUST_VERSION=1.90.0` 是我自己随手钉的，不是项目要求的**：
    `rust/Cargo.toml` 没有 `rust-version`，而这台开发机跑的是 `1.100.1`，所以本地
    一直绿。`notify` 只要 1.88，但它的 `notify-types` 浮到了 2.3.1，要求 1.91——
    依赖树上层的版本声明并不能说明整棵树要什么（D375）。改成 `1.100.1`，与 rsproxy
    上的 stable 和本机一致（`https://rsproxy.cn/dist/channel-rust-1.100.1.toml` 200，
    它的 tarball 307 到自己 CDN）。

    第四次（`0421182`，5m3s）工具链对了，编到 `kite-index` 才红：
    ```
    error: couldn't read `crates/kite-index/src/../../../../internal/index/schema.sql`:
           No such file or directory (os error 2)
    ```
    **这是 Rust 树反向依赖仓库根目录的文件**（`include_str!`）。而且不止一个：还有
    `kite-cli/src/theme.rs` 的 `../../../../themes/default/{theme.yaml,screenshot.webp}`。
    从 `crates/<crate>/src` 往上数四级落到的**不是仓库根，而是镜像的 `/`**，
    而 `rust/` 在镜像里是 `/src`——所以这两个目录要放到 `/` 下，即 `COPY ... ../`，
    不是 `./`。我第一次写成了 `./internal/`（深了一层，仍然会红），靠把路径
    逐个 `GetFullPath` 算一遍才发现（D376）。

    `dockerfile-check.py` 现在会扫 `rust/crates` 里所有 `include_str!`，把目标解析成
    绝对路径，凡落在 `rust/` 之外的就要求有一条 `COPY` 把它落到对应位置。
    **验证方式是删掉 `COPY themes/` 看它报错**（报了两条，建议的 `../themes/` 是对的，
    退出码 1），不是只看它绿。

    第五次（`5930dd9`，14m22s）**一路走完了整条流水线**：`check` 绿、`admin` 的
    `pnpm build` 产出 138 个资源、`build` 编出二进制、`e2e` 阶段真的在镜像里启动了
    21 条 Playwright 用例，然后 **21 条全红**，每条都是
    ```
    Error: element(s) not found
    ```
    而 `kite.log` 附件里有一行，是服务器自己说的：
    ```
    this build has no admin: (cd web && pnpm build) and rebuild
    ```

    **镜像的二进制里没有后台界面。** 成因和上面那条 `include_str!` 是同一族，
    差一级：`build.rs` 从 `CARGO_MANIFEST_DIR` 往上数 **三** 级（`crates/kite-cli`
    → `crates` → `/src` → `/`），落点是 `/web/dist`，而 Dockerfile 写的是
    `COPY --from=admin /src/web/dist ./web/dist`，落在 `/src/web/dist`。
    上一轮我把 `internal/`、`themes/`（四级）改成了 `../`，却把这一个（三级）
    留在 `./`——**同类错误只修了一半，因为那一半会报错、这一半不会**。

    这是本轮最该记住的一条：**`build.rs` 找不到 `web/dist` 时不报错，它嵌一个
    空列表**（`collect` 里 `read_dir` 失败就等于“没有后台”），于是 `cargo build`
    绿、镜像构建绿、`kite serve` 也绿——只有浏览器看不出页面。二分法在这里失效，
    因为没有任何一层失败。判别式是**二进制大小**：38,714,184 字节（无 admin）
    对 50,076,160（有 admin），差 11 MB 恰好是那 138 个资源和它们的内联数据。

    `dockerfile-check.py` 现在覆盖它（D377）：不再是“扫 `include_str!` 并要求 COPY”，
    而是**把路径按镜像布局规范化**（`rust/` = `/src`，`..` 越过 `/` 就停在 `/`），
    再要求某条 COPY 落在同一个目录或它的祖先上。三处路径、两个层级、一个 build.rs
    的 `Path::join` 都在这一条规则下，不再需要按层级手算。

    这一条本身也修了三次才对：正则 `CARGO_MANIFEST_DIR\)\)?...` 匹配不到
    `env!("CARGO_MANIFEST_DIR")).join(`（引号在括号之前），**于是它匹配到零个路径、
    报告零个问题**——一个永远绿的检查；而 `landed` 一开始是全局集合，
    `check` 阶段的 `COPY . ./` 落到 `/src`，让 `/web/dist` 看起来被覆盖了。
    两次都是“检查器说自己没问题”，两次都是靠**把坏的 Dockerfile 放回去看它红不红**
    发现的（`./web/dist` 必须 exit 1）。铁律 #255 说“测试断言错比脚本错更难发现”，
    这里是它的第三次现身：检查器错的时候，唯一的证据是它对着一个已知的坏样本说 OK。

    第六次（`64aba61`，2026-12-05 02:52）**红在 check 阶段，而它本来应该是绿的**：
    ```
    problems:
      rust/crates/kite-cli/build.rs reaches for a file that is not in the tree: ../../../web/dist
    ```
    上一条说对了镜像里没有 `web/dist`，但没说对**为什么本地是绿的**：
    `web/dist` 在 git 里只有 `.gitkeep` 一个空占位（`build.rs` 的注释原话是
    “committed empty so that a build works on a machine with no Node”），
    而**这台开发机上有一份 `pnpm build` 的残留**——`index.html` 加 138 个资源，
    `git ls-files web/dist` 只返回 `.gitkeep`。于是同一个脚本在本地绿、在镜像里红：
    检查器问的是“这个文件在构建上下文里存不存在”，而 `web/dist` 的答案在设计上
    就该是“不存在，它由 admin 阶段产出”。**我把一个跨阶段的产物当成了编译期输入。**

    这条错误还解释了一个更早就该问的问题：既然 `web/dist` 在仓库里只有 `.gitkeep`，
    那么上一轮 `COPY --from=admin /src/web/dist ../web/dist` 修好之后，
    **本地 `dockerfile-check.py` 凭什么绿？** 答案是它绿在一个从未提交过的目录上。
    这是铁律 #263 的又一次：判据不能来自“我这台机器上它成立”。

    修法：`build.rs` 的路径**缺失不算构建错误**，因为 `collect()` 把读不到的目录
    当空目录（这正是 D377 的静默那一半）；`include_str!` 的目标缺失才是硬错误。
    现在两类分开报，文案也不同（“reaches for a file that is not in the tree” vs
    “walks ..., and no COPY puts anything at ...: the build would silently embed
    nothing there”）。

    **而且加了一条产物断言**（D378）：`build` 阶段编完之后，`grep -qa 'kite-route'
    /out/kite` 必须命中，否则 exit 1。`kite-route` 是 studio 自己的模块名，
    只出现在 `build.rs` 嵌进去的那 138 个文件里（`rust/crates` 里 grep 到 0 次，
    `web/dist/assets/*.js` 里到 9 次）。两个方向都验过：本机带 admin 的
    `kite.exe`（72,435,621 字节）命中、`kite-index.exe`（无 admin）不命中并 exit 1。

251. **e2e 剩下的四条失败：watcher 在镜像里一个事件都没收到（S91/S92）**：
    进度：`cnb-kas-1k9182076`（`a076147`）16 passed / 5 failed → `cnb-leo-1k91b8t7tj`（`733fc5e`，
    `--workers=1`）17 passed / 1 failed / 1 flaky → `cnb-q2q-1k91f2b82`（`b0ecd79`）**17 passed（2.4m），
    四条失败**（`editor.spec.ts:83`、`editor.spec.ts:198`、`list.spec.ts:57`、`watching.spec.ts:92`）。

    **`scanned`/`skipped` 一句话就排除了两个候选**。`b0ecd79` 的镜像日志：
    ```
      indexed 32 file(s), 0 removed, 0 problem(s), of 32 scanned, 0 skipped
    serving http://127.0.0.1:39647
      indexed 32 file(s), 0 removed, 0 problem(s), of 32 scanned, 0 skipped
    rebuilt 46 file(s) in 5.4ms
    ```
    `of 32 scanned, 0 skipped` —— 那个文件**被扫到了、没被跳过**，`scan` 和 `needs_reread` 都是对的。
    上一轮我把 `indexed 32` 读成“索引里有 32 条”，整整一轮在 `scan`/`kind.dir` 上找 bug，方向全错。

    **日志只有四行，这才是答案**：`indexed` 在启动时一次（`serve.rs:307`）、`keep` 首句一次
    （`published.rs:322` 的 `rebuild`），然后**再也没有第三次**。编辑文件之后 `keep` 没有被唤醒 ——
    事件根本没到 `changes.recv()`。`scan` 从来没跑第二遍。

    **候选收窄到两处，但它们症状相同、必须靠日志分开**：
    （a）`notify::Watcher::watch()` 失败。`watch()` 用五个 `let _ =` 挂 watch，
    错误被整个吞掉：`recommended_watcher()` 照样返回 `Ok`，`start_telling` 的错误分支因此不打印，
    `keep` 等一个永远不会响的 receiver。容器里 `fs.inotify.max_user_instances`（128）和
    `max_user_watches`（8192）是**宿主共享**的，CI 节点上其它任务的浏览器分完就没剩。
    （b）watch 挂上了，但内核不投递事件（overlayfs 的 `IN_MOVED_TO` 语义、事件被 `all()` 丢、等）。

    本轮把这两条都变成可读的（`published.rs`）：
    - `watch()` 不再用 `let _ =`：`PathNotFound`（或目录不存在）仍然静默，但 `MaxFilesWatch`
      单独点名 `the kernel's watch limit is spent`，其它错误逐条 `eprintln!`；
      一个都没挂上就返回 `Err`，`start_telling` 会打 `kite: rebuild: watching ...`。
    - 成功时打 `  watching {n} place(s) under {root}`（本机实测 5：`kite.yaml` + `content`
      `themes` `layouts` `static`，`i18n` 不存在所以跳过）。
    - 事件回调**第一次**被调用时打 `  the watcher saw its first change: {kind}`
      （`AtomicBool` 保证只一次，本机实测 `Remove(Any)`）。

    下一轮读三行就能定死：(1) 没有 `watching N` → 配额，`watch()` 失败；
    (2) 有 `watching N` 但没有 `first change` → 内核没投递，去看 overlayfs/`all()`；
    (3) 有 `first change` 但没 `indexed` → `keep`/`rebuild` 自己的问题。

    已排除的（都对）：`scan` 无缓存（每次 `fs::read`）；`upsert` 先 delete 再 insert；
    `item.revision` = 整份文件 sha256（`item.rs:130`）；`locator_for` 与 `scan` 同用 `kind.dir`；
    `cwd` 与 `Site.root` 同一个 `realpath`。**本机（Windows/NTFS/ReadDirectoryChangesW）全绿**：
    日志 `watching 5 place(s)` + `first change: Remove(Any)` + `indexed` 增行 + ETag 跟随。

252. **`b0ecd79`/`5e7efc2` 的两轮读数：三行日志把范围压到了“事件是不是被过滤掉”**：
    `5e7efc2`（`cnb-648-1k91gvnpg`，9m29s）**16 passed / 2 failed / 1 flaky（2.6m）**——
    从 `b0ecd79` 的四条降到两条（`list.spec.ts:57`、`watching.spec.ts:92`），
    `editor.spec.ts:83`/`:198` 转绿；`editor.spec.ts:61` 成了 flaky。

    三条新日志全部出现，值也对：
    ```
      indexed 32 file(s), 0 removed, 0 problem(s), of 32 scanned, 0 skipped
      watching 5 place(s) under /tmp/kite-e2e-YeSxNp/site
    serving http://127.0.0.1:41657
      the watcher saw its first change: Access(Open(Any))
      indexed 32 file(s), 0 removed, 0 problem(s), of 32 scanned, 0 skipped
    rebuilt 46 file(s)...
    ```
    按 §7-251 的判定表：有 `watching 5`、有 `first change`、**没有第三次 `indexed`** →
    落在第三种（`keep`/`rebuild`），但 `first change` 的种类指向更具体的东西：
    **`Access(Open(Any))` 是 e2e 的 `read()` 产生的（`change()` 先读后写），不是写事件。**
    所以唤醒 #1 是读、唤醒 #2（rename）**没到或没被转成唤醒**。

    **注意 stdout/stderr 交错不可信**：`kite.log` 是 playwright 合并两个描述符写的，
    `first change` 的位置不能当成时间顺序的证据。真正能数的是行数：两次 `indexed`（一次
    `serve.rs:307`、一次 `keep` 首句）、没有第三次。

    **本轮加入 `KITE_WATCH_LOG`**（`published.rs`，D382）：置位后
    - 每个通知在**过滤之前**打 `  a notification arrived: {kind} for {paths:?}`（前 50 条，第 51 条打一句封顶）；
    - 被目录过滤丢掉时打 `  dropped as folders only: {paths:?}`；
    - `keep` 每次被唤醒打 `  a change woke the rebuild loop`。
    不置位时每个事件两次 relaxed load，不打印；生产服务器不叙事。

    **本机坏样本已验证（铁律 #265）**：`Move-Item -Force` 覆盖 `content/posts/note/index.md`，
    输出
    ```
      a notification arrived: Remove(Any) for [...note\index.md]
      a change woke the rebuild loop
      a notification arrived: Modify(Any) for [...note]
      dropped as folders only: [...note]
      a notification arrived: Create(Any) for [...note\index.md]
      a notification arrived: Modify(Any) for [...note]
      dropped as folders only: [...note]
      a notification arrived: Modify(Any) for [...note\index.md]
    ```
    **Windows 上 rename 覆盖 = `Remove` + `Create`；Linux/inotify 上应是 `Modify(Name(To))`。**
    下一轮镜像日志要回答的就一句：那个 `Modify(Name(To))` 出现了没有；
    出现了却被 `dropped as folders only` 吞掉，就是这个过滤器的 bug；
    完全没出现，就是 overlayfs 对“rename 到已存在文件”不发 `IN_MOVED_TO`，要在 `keep` 里加兜底。

    Dockerfile e2e RUN 改成 `KITE_WATCH_LOG=1 pnpm exec playwright test ...`（注释写明理由）。

253. **`KITE_WATCH_LOG` 被 e2e 自己吃掉了（S94）**：
    `7ee11c4`（`cnb-icb-1k91ijsjp`，8m53s）**18 passed / 3 failed（2.2m）**——通过数历史最高
    （`editor.spec.ts:198` 稳了），失败：`editor.spec.ts:83`、`list.spec.ts:57`、`watching.spec.ts:92`。

    **但 `kite.log` 里一条 `a notification arrived` 都没有**，只有：
    ```
      indexed 32 file(s), 0 removed, 0 problem(s), of 32 scanned, 0 skipped
      watching 5 place(s) under /tmp/kite-e2e-lAQKtY/site
    serving http://127.0.0.1:33271
      indexed 32 file(s), 0 removed, 0 problem(s), of 32 scanned, 0 skipped
    rebuilt 46 file(s) in 4.8ms
      indexed 32 file(s), 0 removed, 0 problem(s), of 32 scanned, 0 skipped
    rebuilt 46 file(s) in 6.7ms
    ```
    `watching 5` 说明 watch 挂上了、且那一行不受开关控制；`indexed` 出现三次说明**有一轮是被某次
    事件唤醒的**。所以事件是到的，只是叙述被吞了。

    **根因：`web/e2e/site.ts` 的 `environment()` 主动剔除所有 `KITE_*` 变量**：
    ```js
    if (!key.startsWith("KITE_") && !key.startsWith("GIT_")) env[key] = value;
    ```
    这是对的（`KITE_BIN`/`KITE_SERVE_IMPL` 是作为参数传的，不该从环境漏进来），
    但它把 `KITE_WATCH_LOG` 也一并挡在门外了。Dockerfile 里 `KITE_WATCH_LOG=1 pnpm exec playwright test`
    对 `kite serve` 无效。**这是本轮新加开关自己踩的坑：加开关时没验证它真的到达子进程。**

    修：`environment()` 里显式放行这一个（注释写明为什么它是例外）。**`KITE_WATCH_LOG` 不配置 kite，
    它只是让 kite 叙述 watcher 收到了什么**，所以它跟被挡掉的那些不是一类。

    **三次构建的事件日志对比（同一段代码，`733fc5e` vs `7ee11c4`）**：
    - `733fc5e`（`first change` 版本，无开关）：`the watcher saw its first change: Access(Open(Any))`
    - `7ee11c4`（开关版，开关未生效）：没有任何事件行
    - 下一轮（开关生效后）：应能看到每个 gift 的 kind 与 paths

    顺带记下 `18 passed` 这个事实：`editor.spec.ts:198`（文件名带空格的链接）已稳，
    `editor.spec.ts:83`（磁盘与编辑器同时改）这轮又红——它依赖的是 `Access` 之外真正的写事件。

254. **读不是变化：`Access` 事件把写事件挤出了通道（S95，真根因）**：
    `e85d435`（`cnb-l3f-1k91jqbtu`，9m）拿到**和上一轮完全相同**的 `18 passed / 3 failed`：
    `editor.spec.ts:83`、`list.spec.ts:57`、`watching.spec.ts:92`。开关这次真的到达了服务器
    （`the watcher will say what it is handed` 出现），于是第一次看到 watcher 收到的东西：
    ```
      the watcher will say what it is handed
      a notification arrived: Access(Open(Any)) for [".../site/content/pages"]
      dropped as folders only: [".../site/content/pages"]
      a notification arrived...
    ```
    以及 Retry #1 里成片的：
    ```
      dropped as folders only: [".../content/posts/garden-note-21"]
      dropped as folders only: [".../content/posts/garden-note-22"]
      ...
    ```

    **注意第一条：`Access(Open(Any))`。** inotify 的 `IN_OPEN` —— 一个**读**事件。
    Windows 的 `ReadDirectoryChangesW` 不发这个，所以本地探测 `after 0 reads` 永远是 0，
    这个 bug 在本机根本不可能出现。

    **机制（自我维持的重建风暴）**：
    1. 服务一个页面 → 读 `content/` 下的文件 → inotify 发 `Access(Open)`
    2. `Access` 过过滤器（它不是目录）→ `try_send` 成功 → `keep` 被唤醒
    3. `keep` 重建 → 重建又读 `content/` → **又一批 `Access`** → 回到 1
    
    `changes` 通道容量 64。风暴开始后它**长期是满的**；`try_send` 满时返回 `Err`，
    而那一行是 `let _ = changes.try_send(...)` —— **静默丢弃**。
    于是真正携带写入的那个通知，排在几十个读事件后面，被丢掉了。
    索引停在风暴开始时的 revision，而磁盘已经变了 —— 正是 `watching.spec.ts:92` 的
    `the server never read the new content/posts/garden-note-24/index.md`。

    **这也解释了为什么三条失败是一组**：`editor:83`（磁盘与编辑器同时改）、
    `list:57`（批量报冲突）、`watching:92`（改盘等 API）都要靠“磁盘变了→索引跟上”，
    而风暴让这条链在最关键的时刻断。`editor:198` 之所以稳，是因为它等的是渲染产物而不是索引。

    **修法：`Access` 不是变化。**
    ```rust
    pub fn is_a_change(kind: &notify::EventKind) -> bool {
        !matches!(kind, notify::EventKind::Access(_))
    }
    ```
    在闭包里、过滤目录之前返回。抽成函数是为了能在没有（也不可能有）两种文件系统语义的
    环境里检查这个答案——`a_read_is_not_a_change` 断言 `Access(Open/Close/Read)` 全假、
    `Create/Modify/Remove/Modify(Name(To))/Any` 全真。

    **验证（#265 铁律：新规则对坏样本跑一次）**：把 `is_a_change` 临时改成 `true`，
    测试立刻红：`assertion failed: !is_a_change(&Access(Open(Any)))`。改回后 407 + 3 全绿。

    **本地坏样本 kprobe7**（真二进制、`KITE_WATCH_LOG=1`、rename 覆盖）：
    ```
      a notification arrived: Create(Any) for [.../probe/index.md] (after 0 reads)
      a notification arrived: Modify(Any) for [.../probe/index.md] (after 0 reads)
      a change woke the rebuild loop
      a notification arrived: Remove(Any) for [.../probe/index.md] (after 0 reads)   <- rename 覆盖
      a change woke the rebuild loop
    rebuilt 9 file(s) in 149.3ms
    ```
    `after 0 reads` 是**结构性**证据：Windows 上一个 `Access` 都没有，所以本机从没能暴露这个 bug。

    **顺带纠正诊断设计**：`a notification arrived` 原来把 `Access` 一起打，`Access` 数量是写事件的
    上百倍，前 50 条必然被它占满，真正要找的 `Modify(Name(To))` 永远排在封顶线之后。
    现在 `Access` 只计数（`(after N reads)`），非 `Access` 才逐条打。

    **教训**：`let _ = try_send(...)` 只有在“通道里装的都是真正的变化”时才安全；
    一旦有什么东西能让通道被无意义的事件填满，这行就从“去重”变成“丢弃”。


255. **双架构的读数会骗人：先看节点，再看数字（S97）**：
    `cnb-s9q-1k91m2993`（`6ffb750`）第一次让我看清 CNB 是**两个节点并行**跑同一份
    pipeline：`image (amd64 node)` 和 `image (arm64 node)`，各自独立，最后
    `join the two architectures` 只在两边都成功时才过。

    `build/status` 接口给出的独立判据（不是从日志里猜的）：

    | 节点 | `stage-2`（构建镜像 + 在镜像里跑浏览器套件） |
    |---|---|
    | amd64 | **success**，568307 ms（9m29s） |
    | arm64 | **error**，658294 ms（10m58s） |

    **`amd64` 的 e2e 是绿的。** 这一条很重要，因为我此前把连续三轮的
    “18 passed / 3 failed”都当成了整体读数，而它们全部来自 **arm64** 节点。
    `is_a_change`（D384）的效果因此被低估了一轮：它在 amd64 上是 21/21。

    **arm64 的失败与代码无关，是浏览器起不来**：
    ```
    [pid=2918][err] Received signal 11 SEGV_MAPERR 000000000000
    [pid=2918][err] FATAL:content/browser/gpu/gpu_data_manager_impl_private.cc:417]
                    GPU process isn't usable. Goodbye.
    Error: browserType.launch: Target page, context or browser has been closed
    ...
    21 failed
    ```
    - 9 次 `SEGV_MAPERR 000000000000`，分布在 5 个 pid（2918 / 2995 / 3072 / 3148 / 3224）
      —— **每次启动都崩**，不是跑着跑着崩
    - `21 failed` 里**没有一条**是断言失败，全部是被这个启动崩溃带走的
    - 每次启动都在 `--enable-unsafe-swiftshader`（Playwright 自带参数）之下，
      说明软件光栅化也没救回来
    - 同一份日志里 `[pid=...][err] Failed to connect to the bus: Failed to connect to
      socket /run/dbus/system_bus_socket: No such file or directory` —— 容器里没有 D-Bus

    **所以修的是索取，不是产品**：套件只读文字、点按钮，从来不需要 GPU。D385 加三个参数：
    `--no-sandbox`（Playwright 已给，写明是为了让人在一个地方看全）、
    `--disable-gpu`、`--disable-software-rasterizer`。

    **读日志本身也踩了一次坑**：`--reporter=line` 的失败列表在 `21 failed` 之后**只列 10 条**
    （剩下的被 `...` 截断），而 CNB 的 UI 把子构建日志折叠在节点卡片里、点三角还会被
    浮动提示挡住。最后走通的是 **OpenAPI**：
    `GET /{repo}/-/build/status/{sn}` 拿 stage 列表，
    `GET /{repo}/-/build/logs/stage/{sn}/{pipelineId}/{stageId}` 拿该 stage 的完整
    `content` 数组（已做 ANSI 转义剥离）。**这比截图可靠，而且能 grep。**

    **教训**：`join` 阶段的 `amd64=1 arm64=0` 只说明“有一半没到”，不说明是哪一半坏了、
    坏在哪一步；`build/status` 的 `stages[].status` 才是那条独立判据（#263）。
    另外 CNB 的 stage 日志有 102400 字节上限，**开头的构建输出会被截掉**，
    所以任何“日志里没看到 X”都不能单独当作 X 没发生的证据（#266）。

    **待验证（S97 提交后）**：`--disable-gpu` 是否真让 arm64 起来。本机没有 node/Docker，
    这个配置无法在本地被真解析过；`chk-pw4.py` 只证明了括号平衡（且对三个坏样本都报错），
    它问的不是构建真正会问的问题。



256. **一次没修好，就把“修”改成“问”——但问题必须问对（S98）**：
    `ffb04f3`（`cnb-ma0-1k92dquc9`）加 `--disable-gpu --disable-software-rasterizer`。
    **没修好**：`21 failed` 照旧，`SEGV_MAPERR` 从 9 次涨到 15 次。

    关键是**参数确实到达了子进程**（S95 铁律的独立验证）——stage 日志里 argv 的尾部：
    ```
    --no-sandbox --no-sandbox --disable-gpu --disable-software-rasterizer
    --user-data-dir=/tmp/playwright_chromiumdev_profile-UDgglA
    --remote-debugging-pipe --no-startup-window
    ```
    所以这不是“开关没传到”，是“传到了，猜错了”。

    **崩溃的真实顺序**（此前只看到尾巴）：
    ```
    ERROR:content/browser/gpu/gpu_process_host.cc:1048]
      GPU process launch failed: error_code=1002
    WARNING:...gpu_process_host.cc:1506] The GPU process has crashed 3 time(s)
    FATAL:...gpu_data_manager_impl_private.cc:417] GPU process isn't usable. Goodbye.
    [pid=2843][err] Received signal 11 SEGV_MAPERR 000000000000
    Error: browserType.launch: Target page, context or browser has been closed
    ```
    `error_code=1002` 是**平台层面拒绝创建进程**，而 `--disable-gpu` 并不会让 Chromium
    停止索取——GPU 进程仍然被创建、仍然失败三次，然后整个浏览器被 `Goodbye` 带走。
    所以 `--disable-gpu` 是**容器里正确的请求**，但不是这个崩溃的解药。两条事实分开记，
    否则下一轮又会以为“我已经修过 GPU 了”。

    **第一版 preflight 问错了问题，并且在错的地方通过了。**
    `5559ee2`（`cnb-u2f-1k92fmefe`）加了 `docker/browsers-preflight.sh`，
    它问浏览器 `--version`。结果是这本轮最重要的一条读数：
    ```
    #38 0.680 the kernel this runs on
    #38 0.681   release:        5.4.241-1-tlinux4-0025.17
    #38 0.681   machine:        x86_64
    #38 0.682   cpus:           4
    #38 0.682   memory:         8192 MiB
    #38 0.683   seccomp:        2
    #38 0.693   bare                         ok -- Google Chrome for Testing 153.0.8010.12
    #38 0.702   --disable-gpu                ok -- Google Chrome for Testing 153.0.8010.12
    #38 0.712   the suite's own flags        ok -- Google Chrome for Testing 153.0.8010.12
    #38 0.721 the browser answers --version; the suite runs next
    #39 74.87   21 passed (1.2m)
    ```
    **`--version` 只是打印版本就退出，从不创建 GPU 进程**，所以它不可能以套件的方式失败。
    它在“浏览器起不来”的那台节点上**照样通过**，然后套件又跑了 10 分钟、又 21 条全红。
    这是 #266 的现场：检查器问的不是构建真正会问的问题。**一个永远回答 OK 的检查器，
    比没有检查器更糟**——它给了我一轮“已经诊断过了”的错觉。

    **第二版改成“能不能开一个页面”（D386）**：`docker/browsers-preflight.mjs`
    - 读 `/proc/sys/vm/mmap_rnd_bits`、`mmap_rnd_compat_bits`、
      `unprivileged_userns_clone`、`Seccomp`、内核 release、CPU、内存，逐条打印
      （读不到也打印 `(not present)`——缺一条也是事实，不说会显得报告是完整的）
    - 逐个候选参数组**真启动** `chromium.launch()` → `newPage()` → `setContent()`
      → `textContent()` 读回，30 秒超时；唯一的 `ok` 判据是**页面真的渲染出了那段文字**
    - 第一个成功的写进 `/tmp/kite-browser-args.json`，`playwright.config.ts` 读它
    - 全都不行就退出 1，并说明“这不是测试失败，跑套件只会把它复现二十一次”

    候选组的顺序来自错误本身，不是随机试：`--in-process-gpu` 排第一，因为失败叫
    **`GPU process launch failed`**——GPU 是独立进程，创建它才是返回 `error_code=1002` 的动作，
    把它放进浏览器自己的进程，是**取消那次启动**而不是要求它成功。
    但这也只是候选，所以每一组都**测**而不是信。

    **两个会让 preflight 自己挂掉的 bug，写的时候就被找出来了**：
    1. `import("playwright-core")` —— 它是**传递依赖**，pnpm 不会把它链接到顶层
       `node_modules`；改成直接依赖 `@playwright/test`
    2. 脚本放在 `/usr/local/lib/kite/` —— Node 的裸说明符按**文件自身位置**向上查找，
       从那里找不到 `/src/web/node_modules`，第一行就会失败；改成 `COPY` 到配置文件旁边

    **本地验证（能验的都验了）**：`sh -n` 通过；旧版脚本好样本（`cmd.exe`）退出 0、
    坏样本（`find.exe`）退出 1 并打出那段话；新版 JS 括号平衡。
    **没验的**：新版 JS 的语法和真实启动——本机没有 node、没有 Docker。
    这个风险由构建自己承担：如果它语法错，`RUN node ./browsers-preflight.mjs` 立刻红，
    而且报的是语法错而不是测试失败，两者在日志里分得很开。


257. **测量仪器不能跟着被测对象一起死（S98c）**：
    `b1eaba5`（`cnb-4lv-1k92h2nov`）的 preflight 换成真启动之后，arm64 上**1.4 秒就红了**：
    ```
    #38 0.912 the node this runs on
    #38 0.913   kernel:         5.4.241-24.0017.44.3 arm64
    #38 0.933   cpus:           4
    #38 0.934   memory:         8192 MiB
    #38 0.934   mmap_rnd_bits: (not present)
    #38 0.934   mmap_rnd_compat_bits: (not present)
    #38 0.935   unprivileged_userns_clone: (not present)
    #38 0.935   seccomp:        2
    #38 0.936 can it open a page, under each flag set?
    #38 0.936   gpu in the browser's own process   .../coreBundle.js:838
    #38 1.448 Error: Assertion error
    #38 1.448     at assert (coreBundle.js:838:11)
    #38 1.448     at _CRSession._onMessage (coreBundle.js:35014:11)
    #38 ERROR: process "/bin/sh -c node ./browsers-preflight.mjs" did not complete successfully: exit code: 1
    ```
    **它红得对，但原因是它自己死了**：第一个候选一启动，浏览器的崩溃通过 Playwright 的
    协议处理器**异步**回来，处理器 assert，那个 assert 从 `try`/`catch` 外面把整个 Node
    进程带走。于是我只得到一组的答案，剩下六组根本没被问。

    **这条比那个 bug 更值得记**：测量仪器和被测对象在同一个进程里，
    被测对象把仪器一起带走的时候，你会得到一条看起来像结论的报错。
    修法是把每个候选放进**子进程**（`spawnSync(process.execPath, [self, "--try", i])`）：
    子进程死了只是一个候选失败，父进程继续问下一组。父进程是从子进程的
    stdout 里 parse 那一行 JSON；parse 不出来，就把子进程自己的话（`Received signal` /
    `Assertion` / `error_code`）当答案。

    **顺带得到两个此前不知道的事实**：
    - 这台 arm64 节点的内核是 `5.4.241-24.0017.44.3 arm64`，**`mmap_rnd_bits` 不存在**
      （读不到会打 `(not present)`）。所以我此前怀疑的“ASLR 熵太高”在这台机器上
      **连那个旋钮都没有**——这个假设被排除了，不是被我否定，是被节点的输出否定。
    - 4 cpus / 8192 MiB，和 amd64 节点一致；`seccomp: 2` 也一致。
      所以差异不在配额，也不在 seccomp。

    **教训**：一个会跟着被测对象一起崩的检查器，比不合格的检查器更危险——
    它至少还会给出一个看起来像答案的东西。测“某物能不能起来”的工具，
    本身必须活到把“不能”写完。


258. **arm64 的答案是两次 fork（S98d，本轮解决）**：
    `c63c3cf`（`cnb-i28-1k92ivfbl`）—— `Finished, code: 0`，`amd64` 和 `arm64` 都 success。
    arm64 的 e2e `21 passed (1.4m)`，是这台节点**第一次**把套件跑完。

    preflight 的输出把答案直接写了出来：
    ```
    the node this runs on
      kernel:         5.4.241-24.0017.44.3 arm64
      cpus:           4
      memory:         8192 MiB
      mmap_rnd_bits: (not present)
      mmap_rnd_compat_bits: (not present)
      unprivileged_userns_clone: (not present)
      seccomp:        2

    can it open a page, under each flag set?
      gpu in the browser's own process   FAILED (0.9s)
          Error: Assertion error
      no zygote, no separate gpu process ok (0.8s)

    the browser opens a page with: no zygote, no separate gpu process
      args: ["--no-sandbox","--no-zygote","--in-process-gpu","--disable-gpu"]
      written to /tmp/kite-browser-args.json; the suite runs next
    ```
    然后 `[1/21]` 到 `[21/21]`，`21 passed (1.4m)`。

    **根因：这台 arm64 节点上 zygote 派生 GPU 子进程失败。**
    两组候选的差别正好把范围夹住了：
    - `--in-process-gpu` **单独**用：FAILED（0.9s，Playwright 协议层 assert）。
      所以“把 GPU 放进主进程”还不够——zygote 仍然在 fork。
    - 加上 `--no-zygote`：ok（0.8s）。**去掉的是第二次 fork，不是 GPU 本身。**

    这也解释了 D385 为什么无效：`--disable-gpu` 关的是“**用**”，
    而失败发生在“**派生**”（`GPU process launch failed`）。两个动词，两种处方。

    **这次值得记的不是修法，是修法怎么被找到的**：
    三轮里我猜了两次（`--disable-gpu`，然后是一个问错问题的 preflight），
    第三次改成**列举 + 实测 + 落盘**：七组候选各跑一次真启动，
    哪个开得出页面就用哪个，结果写进文件给套件读。
    从“推理该用什么参数”变成“让这台机器自己说”，一次就中。

    **`--no-zygote --in-process-gpu` 的安全含义要说清楚**：它确实比默认配置弱
    ——同一进程里跑渲染器意味着渲染器的崩溃等于浏览器的崩溃。
    这里接受它是因为：(1) 它只在**镜像内的测试阶段**生效，
    发布出去的 `kite` 二进制不带任何浏览器；(2) 不这样这台节点跑不了套件，
    而跑不了套件就等于这条流水线在该架构上是空的。**这是测试环境的例外，不是产品的配置。**


259. **“20 passed + 1 flaky”不是“21 passed”（S98e）**：
    `a91ed05`（`cnb-7lm-1k92jvktc`）两次连续 `Finished, code: 0`，但两次的 arm64 读数不同：
    ```
    #39 82.75   1 flaky
    #39 82.75     [chromium] › e2e/editor.spec.ts:198:1 › a link to a file whose name holds spaces survives an edit beside it
    #39 82.75   20 passed (1.3m)
    ```
    上一轮（`c63c3cf`）同一节点是干净的 `21 passed`。所以这不是“修好了”，
    是**修好了一半**：浏览器能起来了，但有一条测试在 arm64 上偶尔失败。

    **失败本身**：
    ```
    Error: expect(locator).toBeVisible() failed
    Locator: locator('[contenteditable="true"]').getByRole('link', { name: 'tides' })
    Expected: visible | Timeout: 10000ms | Error: element(s) not found
    202 | await expect(bodyOf(page).getByRole("link", { name: "tides" })).toBeVisible();
    ```
    重试一次就过了（`[22/21] (retry #1)`），所以是**间歇性**的，不是必现。

    **能排除的**：写入路径没问题。`site.edit()` 里的 `change()` 会等到 API 的 ETag 变成新值才返回
    （10 秒 deadline，超时会抛 `why()`）；它没抛，说明服务端已经读到磁盘上的新内容。
    所以失败发生在“读到之后、页面渲染出来之前”这一段。

    **不能排除的**：arm64 这次负载更重（arm64 13m39s vs amd64 10m12s，
    `Finished release` 5m57s vs 3m49s）。可能是页面加载慢，可能是真的渲染竞态。
    只有一次样本，区分不了。

    **三次 amd64 对照**（`6ffb750` / `b1eaba5` / `c63c3cf`）都是干净的 `21 passed`，
    所以这条不是全平台问题，也不是我这几轮改动引入的回归    （`is_a_change`、`KITE_WATCH_LOG`、浏览器参数都不在渲染路径上）。

    **读法**（D388）：`N passed` 这一行**必须**和它上面那行一起看。
    Playwright 把重试通过的算 `passed`、单独计一条 `flaky`、退出码 0。
    只看 `21 passed` 或只看退出码，就会把一个间歇性失败读成一次成功
    ——这正是我上一轮刚写下的那条“一个永远回答 OK 的检查器比没有更糟”，
    只不过这次 OK 是 `flaky` 行替我回答的。

    **暂时不改成 `failOnFlakyTests`**：会让流水线随机红，而在还不知道原因时红，
    只是把同一个问题换成另一种噪音。但这是**记账**，不是遗忘——复发时按 S98 的办法，
    建仪器（把错误快照 `error-context.md` 取回来），不猜参数。


260. **重试吞掉的失败会累积（S98f）——三次 arm64 读数排在一起才看得见**：
    单看每一轮都是 `Finished, code: 0`。三次排在一起：
    ```
    c63c3cf   arm64   21 passed                    <- 说“修好了”的那一轮
    a91ed05   arm64   20 passed + 1 flaky
    abc8fe1   arm64   19 passed + 2 flaky          <- 本轮
    ```
    **每轮都绿，数字每轮都更差。** 三条不同的测试轮流中招：
    ```
    editor.spec.ts:198   getByRole('link', { name: 'tides' })     element(s) not found
    list.spec.ts:26      expect(page.getByText("32 items"))      element(s) not found
    watching.spec.ts:106 删除后的列表                             element(s) not found
    ```
    形状完全一致：**页面在 10 秒内没渲染出预期内容**。重试一次就过。

    这不是三个 bug，是**一台机器上的一个现象**。同一时段 amd64 三次都是干净的
    `21 passed`。arm64 那台明显更慢（14m5s vs 10m44s，`Finished release` 5m57s vs 3m49s）。

    **为什么之前看不见**：`--reporter=line` 会打印断言和栈，但“页面当时长什么样”
    在 `test-results/**/error-context.md` 里。Playwright 一直在写这个文件，
    而构建一结束容器就没了。**我三次都在猜一个已经写在磁盘上、
    却在读之前被丢掉的文件。**

    所以 D388 的改法不是调参数，是**让产出它的那一步自己打印**：
    ```sh
    code=0; \
    KITE_WATCH_LOG=1 pnpm exec playwright test --reporter=line --workers=1 || code=$?; \
    snapshots="$(find test-results -name error-context.md 2>/dev/null | wc -l)"; \
    echo "the suite left $snapshots page snapshot(s) under test-results (exit $code)"; \
    find test-results -name error-context.md 2>/dev/null | sort | \
      while read -r file; do echo "----- $file"; cat "$file"; echo; done; \
    test "$code" -eq 0; \
    echo "the browser suite passed against $KITE_BIN"
    ```
    三个细节都是必需的：
    - `code=0 ... || code=$?` 先把退出码接住，否则后面的 `cat` 会决定这一步的成败
      ——**这正是“红变绿”的标准写法**，只是这次它是被故意写成安全的
    - **成功时也打印**：flaky 的第一次失败只在成功那一轮留下现场，失败那轮反而
      因为 `--reporter=line` 不列全部名字更难读
    - `test "$code" -eq 0` 放在最后，`echo "...passed"` 之前：说“通过了”的那一句
      只能在真的通过之后执行

    **本地验证**（`.git/e2e-step-test.sh`，`sh` 真跑三种情况）：
    ```
    failed: 1 page snapshot(s) under test-results (exit 3)   -> 步骤 exit 1，没有打印“passed”
    passed: 1 page snapshot(s) under test-results (exit 0)   -> 打印了 flaky 那次的现场
    passed: 0 page snapshot(s) under test-results (exit 0)   -> 没有 test-results 也不报错
    ```
    第一条是关键：**失败没有被后面的打印步骤洗成成功**。

    **顺带修了检查器自己的一个错**：新加的 `while read -r file` 被
    `docker/dockerfile-check.py` 判成“读了没有声明的构建参数”，exit 1。
    那是它不认识 shell 的循环变量和 `$REPLY`。**检查器对正确输入报错，
    和漏报一样有害**——它会教人加一个毫无意义的 `ARG`，或者干脆不看它的输出。
    修完之后按 #265 双向验了五个样本：
    ```
    $KITE_NOPE（真未声明）      want=True  got=True
    $REMOVED_ARG（真未声明）     want=True  got=True
    while read -r; $REPLY      want=False got=False
    while read -r file; $file  want=False got=False
    code=0; $code              want=False got=False
    ```
    **放宽必须同时在两个方向上有样本**，否则“修检查器”就是“把检查器关掉”。


261. **S99 切换 `rusqlite` 压体积与后续 AI 防踩坑清单（D389–D391）**：
    本轮做了三件事，并明确后续会话**不要回退或误改**的边界：
    - **不要把 `rusqlite` 换回 `turso`，也不要换成 `redb`（D389）**：
      `turso =0.9.0-pre.6` 实测单库净增 ~29.5 MB（且带入未使用的 Tantivy、ICU4X、bindgen、mimalloc 共 200 个 crate，另有进程级 `DATABASE_MANAGER` 污染与无事务 delete/insert 窗口）；`redb` 打开即拿独占文件锁，与 `kite serve` 运行期间另开终端跑 `kite list`/`kite index` 的多进程用法冲突，且需重写 `db.rs` 整套 SQL 查询并放弃 SQLite 格式兼容。`rusqlite = "0.42"`（`default-features = false, features = ["bundled"]`）仅增 ~1.5 MB、零 SQL 改写、原生 WAL + `busy_timeout(5s)` + `BEGIN IMMEDIATE` / `SAVEPOINT`，且 `Dockerfile` 原本就装有 `build-essential`。
    - **不要随意删减 `[profile.release]` 的体积选项（D390）**：
      `opt-level = "s"` + `lto = true` + `codegen-units = 1` + `panic = "abort"` + `strip = true` 把内嵌完整前端的 `kite.exe` 从 **69.08 MB 压到 12.87 MB**（`kite-index.exe` 32.23 → 2.22 MB，比 Go 版 34.38 MB 小 2.7 倍）。
    - **`.cnb.yml` 保持双原生 4 核节点（`cpus: 4`）**：
      `cnb:arch:amd64` + `cnb:arch:arm64:v8` 各自原生编译并跑 e2e 后由 `docker buildx imagetools create` 合并多架构 manifest。不要照搬 `minihuber/hugo-docker/.cnb.yml` 改成单节点 `--platform` QEMU 模拟（Rust + Chromium 在 4 核 QEMU 模拟下会超时被杀，见 D356）或擅自拉高核数。
    - **改完 `Cargo.toml` 必须保持 `--locked` 可过**：
      `Dockerfile` 的构建阶段强制 `cargo fetch --locked` 与 `cargo build --release --locked`。本地改依赖后务必先更新 `rust/Cargo.lock` 并跑一遍 `cargo test --offline --locked --workspace` 与 `cargo clippy --offline --locked --workspace --all-targets -- -D warnings`。
    - **本轮本地验证基线**：
      - `cargo test --offline --locked --workspace`：602 passed / 0 failed（含新增 `a_failed_upsert_rolls_back_its_savepoint`）
      - `cargo clippy --offline --locked --workspace --all-targets -- -D warnings`：0 warnings
      - `go test -count=1 -v ./internal/index/ -run "Parity|Rust"`：全绿（`dump`/`verify`/`write` 逐字节一致）
      - `python docker/dockerfile-check.py` & `python docker/cnb-check.py`：全绿
      - `rust/target/release/kite.exe`：12.87 MB，`has kite-route: True`
      - 待 CNB 验证：Linux amd64/arm64 镜像内体积、编译耗时与 21 条 Playwright e2e（含 S98f arm64 flaky 是否因事务原子性一起消失）。

262. **S100 容器火焰图微优化 + 文章导入全套能力（D392–D393）**：
    - **容器内火焰图指向的微优化（`1c1fa6e`）**：在目标 Linux 容器内以 500 篇文章基准压测并采样火焰图，定位并消除热路径开销（SQLite 语句缓存 / 扫描与渲染分配热点）：500 篇 `index --rebuild` 152.9→61.3 ms、增量 `index` 86.7→5.2 ms、`build` wall 410→254 ms；Linux 镜像内二进制 13.8 MB。
    - **Rust CLI `kite import hexo <hexo-site> [dir]`（`crates/kite-cli/src/import.rs`，D392）**：完整移植 Go 的 Hexo 导入器（`_config.yml`、`source/_posts`、`source/_drafts`、`source/` 页面、同名资产目录与静态文件、`permalink` 转 `aliases`、`{% asset_img/link/path %}` 改写、`--workflow`/`--ping`/`--json`）。
    - **Web Studio 后台文章导入（`POST /api/v1/import?kind=<kind>` + `ImportDialog`，D393）**：
      - 后端：`api.rs` 注册 `POST /import`（受 `origin` → `claimed` → `session` 写门保护）并在 `assets/openapi.json` 补齐 `importContent` 描述；`multipart::parts` 支持多文件上传（单次 64 MB 上限）；`archive::unpack_any` 支持无 manifest 的任意 ZIP 安全解包（路径穿越/符号链接/macOS 垃圾过滤/文件数与解压体积限制）；自动解析 Kite/Hugo/Hexo（含无 `---` 开头）/纯 Markdown、分配新 ULID、自动规避 slug 与路径冲突、保留 bundle 图片与 Hexo 同名资产目录，并立即 `site::reindex`。
      - 前端：`web/src/features/contents/components/import-dialog.tsx` + `web/src/features/contents/index.tsx` + `en.ts`/`zh-CN.ts`，在可写模式的内容列表顶栏与空态提供「导入 / Import」按钮，支持拖拽/多选 `.md`/`.markdown`/`.zip`，导入后刷新 React Query 列表与分类标签缓存。
    - **本轮本地验证基线**：
      - `cargo test --offline --locked --workspace`：全绿（`kite-cli` 411 + `kite-site` 156 + `kite-index` + `kite-core` + `bom`，含 `import::tests::*` 与 `openapi::tests::every_route_the_table_declares_is_described`）
      - `cargo clippy --offline --locked --workspace --all-targets -- -D warnings`：0 warnings
      - `pnpm --dir web lint` & `pnpm --dir web build`：全绿
      - `python docker/dockerfile-check.py` & `python docker/cnb-check.py`：全绿
      - 注意：`assets/openapi.json` 新增了 `POST /import`（Rust 侧拓展能力，Go 侧尚未实现）；若未来需要跑 Go 侧 `openapi_parity_test.go`，需同步在 Go 侧补齐或调整该对拍。

263. **S101 容器架构切换为 Alpine 编译 + `busybox:musl` 运行（D394）**：
    - `Dockerfile` 的 `build` 阶段改为 `alpine:3.21`（通过 `ALPINE_MIRROR=https://mirrors.cloud.tencent.com/alpine` 安装 `build-base ca-certificates curl git linux-headers tzdata`），用 rustup `1.100.1` 编译出**纯静态 musl ELF**（构建内由 `readelf -l /out/kite` 强制校验无 `PT_INTERP`）。
    - `e2e` 阶段改为 `FROM node AS e2e`（Debian + Chromium 原生 glibc，零 `gcompat`）并通过 `COPY --from=build /out/kite /usr/local/bin/kite` 直接驱动同一份 Alpine 编译出的静态 musl 二进制跑完 21 条 Playwright 浏览器测试。
    - 最终运行阶段改为 `busybox:musl`，仅拷入静态 `/usr/local/bin/kite`、Alpine 的 `git`（含 `git-remote-https` 及其 `ldd` 收集的 musl 动态库与 `ld-musl`）、`zoneinfo`、`ca-certificates.crt` 与 `entrypoint.sh`；`HEALTHCHECK` 与 `.cnb.yml` 冒烟测试改用 BusyBox 内置 `wget`。
    - `.cnb.yml` 与 `docker/cnb-check.py` 补齐 `ALPINE_MIRROR`，仍保持双原生 4 核（`amd64` + `arm64`）。

264. **S102 站点搬家级导入/导出（Markdown + 配置备份包 + `.tar`/`.tar.gz` 兼容，D395）**：
    - **导出升级（`POST /api/v1/export?format=backup`）**：保留默认 `?format=site` 静态 HTML 导出，新增 `?format=backup`（含 `kite.yaml`、`kite.lock`、`content/**`、`static/**`、`themes/**`、`plugins/**` 与 `kite-backup.json`，支持 UTF-8 中文文件名，严格排除 `.kite/` 密码/密钥/索引、`public/`、`.git/`）。
    - **归档解包升级（`archive::unpack_archive`）**：零新增 crate（复用已有 `flate2`），新增 POSIX USTAR + GNU LongName + PAX UTF-8 长路径 `.tar` / `.tar.gz` / `.tgz` 解析，并支持单层嵌套归档（兼容 Docker 卷导出的 `posts.tar.gz.tar`）。
    - **导入升级（`POST /api/v1/import?kind=&restore_config=&conflict=`）**：自动剥离 `data/` 等外层目录、按 `content/<dir>/` 路由全部内容类型、对原生 Kite Markdown 字节级无损保留 front matter（含 `id`/`slug`/`created_at`/`published_at`/`deleted_at`/`aliases`/注释），支持 `restore_config` 校验并还原 `kite.yaml` + `static/` + `themes/` + `plugins/`（绝不覆盖 `.kite/` 密码）和 `conflict=skip|overwrite|rename`。
    - **Web Studio UI**：`/admin/deploy` 页「导出 zip」卡片拆分为「导出搬家备份包（Markdown + 配置）」与「导出静态网站（HTML zip）」，新增并列「导入 / 还原」标签页（与 `/admin/content/$kind` 共用 `ImportPanel`）。

265. **S103 修复多次访问卡死（SSE 连接耗尽）+ 完整纯 Rust WASM 插件运行时（D396–D397）**：
    - **根因定位与修复（`reload.rs`，D396）**：用户在 `http://192.168.10.183:1717` 多次打开/跳转页面后站点完全无响应，排查为每个页面注入的 `new EventSource("/_kite/reload")` 在页面切后台/跳转时从未 `close()`，在 HTTP/1.1 明文端口下迅速耗尽 Chrome 的单源 6 连接上限，同时服务端 `Events::poll_next` 在每次 `Poll::Pending` 时 `tokio::spawn(sleep_until(...))` 泄漏孤立任务且 `Hub::subscribe` 从不清理已断开的发送端。现已在客户端监听 `visibilitychange`/`pagehide`/`pageshow`/`beforeunload` 立即释放/按需重连 `EventSource`，服务端改为持有单个 `Pin<Box<Sleep>>` 并在 `subscribe`/`broadcast` 清理已关闭连接。
    - **Web Studio 外链防盗链图片修复（`web/index.html`）**：加入 `<meta name="referrer" content="same-origin" />`，使外链图床（如 `r2.lovelyy.eu.org`）在 Studio 编辑器预览中也不再因带局域网 `Referer` 被 403。
    - **完整 WASM 插件系统（`crates/kite-cli/src/wasm.rs`，D397）**：
      - 引入纯 Rust 解释器 `wasmi = "2"`（`features = ["std", "validate", "simd", "auto-dispatch", "deterministic"]`，仅增 9 个轻量纯 Rust crate，零 C 依赖，兼容 Alpine 静态 musl amd64/arm64）。
      - 实现 Extism v1 Host ABI（`extism:host/env` 全套内存/输入输出/错误/配置/变量/日志，拒绝 `http_request`）+ 确定性沙箱 WASI preview1（`clock_time_get` 实时返回 `0`、单调时钟返回 `1` 满足 Go `nanotime != 0`，SplitMix64 固定种子 `random_get`，无文件系统预打开目录，捕获 `stderr` 用于诊断报错），64 MiB 内存与主机分配上限 + `wasmi` fuel 计量防死循环 + SHA-256 模块编译缓存与线程安全实例池。
      - 完整接入 3 个 Kite 钩子（`transform_markdown`、`transform_html`、`build_complete` 含 `within()` 路径逃逸拦截）、`plugin::open`/`installable` 的 `plugin.wasm` 编译与导出校验、`kite build` 发布 `plugins/<id>/assets/` 与 `build_complete` 产出文件，以及实时预览 `Site::static_file`/`Site::extra` 同步提供插件资源与 `build_complete` 产物。
      - 已通过真实 Go 1.27 编译的 `internal/plugin/testguest`（`GOOS=wasip1 GOARCH=wasm`，4.49 MB `extism/go-pdk` 模块）全量端到端验证（`transform_markdown`、`transform_html`、`build_complete`、8 线程并发、跨次构建字节级确定性、`escape`/`fail`/`fetch`/`spin` 沙箱拦截）。
