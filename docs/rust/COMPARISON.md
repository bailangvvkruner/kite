# 纯 Rust 与 Go：对齐状态

日期 2026-12-01。分支 `rust`，HEAD `0266148`（S68，已提交），本轮改动未提交。
Go 二进制 `D:\aaa\tmp\kite-go-s68b.exe`，Rust `D:\aaa\tmp\s68-rust\release\kite.exe`。

所有数字都是本轮（S68）跑出来的，不是估的。每条都注明了怎么跑、跑在哪棵树上。

---

## 一句话

**能跑同一个站、写同一份博客、出同一份字节**——但 **CLI 还少 8 条命令**，
**API 的 66 条路由全部真的作答**（0 条 501）。studio 的两个可见列表页
（`GET /themes`、`GET /plugins`）在 S59 答上了；“连 GitHub”在 S61 答上了（§5 的连 GitHub 一节），
“导出站点”在 S62 答上了（§5 的导出一节），S63 答上的是**主题的装与删**，
S64 答上的是**插件的装、删、开关**与**门的第一次问“你从哪来”**，
S65 答上的是**词条的三条**（读一条词、改名、去掉；§5.60），S67 答上的是**钉子**（§5.62），
S68 答上的是**改/删单个附件**与**那份会描述自己的文档**，以及命令行上的**`index` 与 `list`**；
S69 答上的是命令行上的**`wrapper`**——`POST /site/pin` 终于有了作者能按的那一面（§5.65）。
S70 答上的是命令行上的**`publish`**——`POST /publish` 有了作者能按的那一面（§5.66）。
API 这一面已经没有"还差一条"了。

S66 没有新增一条路由，它动的是**索引的写**：词条的 slug 规则原来写了四份，
而其中唯一没有证人的那一份是错的（Unicode 折叠 vs Go 的 ASCII 折叠），§5.61。
S67 搬的是**唯一一条答案取决于别人怎么答的写**：`POST /site/pin` 要问网络有没有这个 release，
所以它有两种都不算失败的结局（钉上版本并记摘要，或只钉版本），§5.62。
S68 留下的不是三条路由，是两件事：**`-j` 的输出是那个命令的协议**（§5.63），
以及**对拍证明两份后端说同一句话，e2e 才证明那句话摆在能用的界面上**（§5.64）。

S66 没有新增一条路由，它动的是**索引的写**：词条的 slug 规则原来写了四份，
而其中唯一没有证人的那一份是错的（Unicode 折叠 vs Go 的 ASCII 折叠），§5.61。
S67 搬的是**唯一一条答案取决于别人怎么答的写**：`POST /site/pin` 要问网络有没有这个 release，
所以它有两种都不算失败的结局（钉上版本并记摘要，或只钉版本），§5.62。

---

## 1. 命令行：21 → 20

| | Go | Rust |
|---|---|---|
| 顶层命令 | 21 | 20 |
| 子命令（`theme`） | 7 | 5 |
| 子命令（`plugin`） | 8 | 5 |

（都是 `--help` 里数出来的，`kite` 那行是标题不是命令。）

Go 有、Rust 没有的**一条**顶层命令：

| 命令 | 做什么 | 卡点 |
|---|---|---|
| `import` | 从别的站（Hexo）导入内容 | `internal/importer` 848 行，未搬（§9 第一行） |

`theme` 缺 `add`、`verify`；`plugin` 缺 `add`、`remove`、`verify`。
这五条都是 `apps::install` 那条写入路径的第二个门（§9 第二行）。

**flag 面**（`--help` 里数出来的，含 `-h/--help`）：

| 命令 | Go | Rust | 只在 Go |
|---|---:|---:|---|
| `serve` | 16 | 11 | `cache` `cache-query` `impl` `pprof` `rust-bin` |
| `run` | 16 | 5 | 上列 + `admin` `drafts` `live-reload` `open` `quiet` `watch` `write`（Rust 用 `--no-open` 取反） |
| `new` `init` `doctor` `build` `version` `wrapper` `publish` + `theme`/`plugin` 五条 | — | — | 无差异 |

`serve` 那 5 条：`--impl`/`--rust-bin` 是迁移期开关，**迁移完成后应当消失**
（它们就是"由谁作答"这件事本身）；`--cache`/`--cache-query`/`--pprof` 是待定项
（§7-128）。

`run` 的 11 条差异要分开看：Rust 的 `run` 是"serve 的固定预设 + `--no-open`"，
Go 的 `run` 是把 serve 的全部 flag 都摊开再给默认值。**行为等价**（都开
drafts/admin/watch/live-reload/write），但**命令面不等**：Go 可以
`kite run --no-open=false`，Rust 只能 `kite run`。这是可以补的，不是设计分歧。

**`--addr` 的两种拼法**（S73）：Go 是 `host:port` 一个字符串，Rust 历史上是
裸主机名 + `--port`。S73 起 Rust **两种都收**，`host:port` 里的端口压过 `--port`
（与 Go 的 `resolveAddr` 一致）。Go 拒绝裸主机（`missing port in address`），
所以这是一个**单向超集**：没有一条 Go 命令行会被 Rust 拒绝，反过来有一条。

---

## 2. 命令的逐字节对拍（跑过的）

8 条命令，两条同源树、两个二进制各跑一次（`D:\aaa\tmp\cmd-cmp.ps1`）：

| 命令 | 结果 |
|---|---|
| `theme list` / `theme list --json` | **逐字节同** |
| `plugin list` / `plugin list --json` | **逐字节同** |
| `version` / `version --json` | 差一处：`"go": "go1.27.4"` vs `"go": "rust1.100.0"`（键名是约定，值是事实） |
| `doctor` / `doctor --json` | 差一处：`root` 是各自的目录（对拍脚本用了两棵树） |

S67 重跑：**4 same / 4 diff**，四条差异全是上面这两类（各两条，即 `--json` 与其文本形式）。

---

## 3. build：逐字节

两套语料，每套两棵独立树（`D:\aaa\tmp\build-cmp.ps1`）：

| 语料 | 文件 | 同 | 异 | 只在一边 |
|---|---|---|---|---|
| `site1`（无插件，2 篇文章 + 1 页面） | 14 | **14** | 0 | 0 |
| `inj`（插件 probe + two，注入 head/body/404） | 9 | **9** | 0 | 0 |

S67 重跑，未变。S58 在这里抓到的 `generator` / 插件注入次序 bug 已修（D298）：
Go 把 generator 注册在 hook bus 的 `DefaultPriority`（100），插件注入是 `101+i`，
所以注入行永远在 credit **之后**；Rust 现为 `injected(generated(…))`，两处出口同次序。

---

## 4. serve：同一批路径

`D:\aaa\tmp\inj-serve.ps1`（两棵树各起一个 server，比"注入的那几行"）：

| 路径 | 结果 |
|---|---|
| `/posts/hello/` | 同（4 行） |
| `/` | 同（3 行） |
| `/nope/` | 同（0 行） |
| `/404.html` | **异**——Go 404 + 空 body，Rust 200 + `public/404.html` 19322 字节（§7-136，既有行为：`published_page()` 先命中） |

---

## 5. API：66 条路由，全部真的作答

`D:\aaa\tmp\api-cover.ps1`：同一个站起两个 server，逐条打 66 条路由。
判据是"501 还是不是"——未搬的 handler 返回 `501 {"code":"internal","message":"not ported yet: …"}`，
所以"搬没搬"就等于"是不是 501"。

**66 条作答，0 条 501，作答的状态码与 Go 一条不差（0 差异）。**
（S58 是 47/19；S59 答上 5 条（`GET /themes`、`GET /themes/{name}`、
`GET /themes/{name}/screenshot`、`GET /plugins`、`GET /plugins/{id}`）；
S61 答上 `PUT /github`（§5.56）；S62 答上 `POST /export`（§5.57）；
S63 答上 `POST /themes` 与 `DELETE /themes/{name}`；
S64 答上 `POST /plugins`、`DELETE /plugins/{id}`、`PUT /plugins/{id}/enabled`——
这三条在 S64 之前彼此相关：装与删共用 `package`，开关写 `plugins.enabled`；
S65 答上词条的三条（`GET`/`PUT`/`DELETE`，§5.60），它们也是三条一起动的：
一条词是一个集合，读它、改名、去掉都要先算清“谁在携带着它”；
S67 答上 `POST /site/pin`（§5.62）——它是这 66 条里**唯一一条要问另一台服务器**的写。)

3 条 501：

| 路由 | Go 答什么 |
|---|---|
| `GET /openapi.json` | 200（§7-82） |
| `PUT /contents/{id}/media/{name}` | 404 |
| `DELETE /contents/{id}/media/{name}` | 404 |

**一个必须说清楚的限度**：登录是通的（`session: yes`，靠 `KITE_ADMIN_USER`/`KITE_ADMIN_PASSWORD`——
**loopback 上根本没有 setup 流程**，表单只在 studio 从外部可达时才开，所以 `POST /setup` 两侧
都是 409 `already_set_up`）。所以这 66 个状态码是**登录面**上的应答，除了 `/setup` 自己。
**还不算数的**：登录后的写面（PUT/POST 的 body、版本冲突、幂等）这一表只比了状态码，
那部分靠仓库里的 `internal/serve/*_parity_test.go`。

63 条作答的逐条状态码（Go = Rust；这张表是从 `api-cover.ps1` 本轮 66 行输出里没标 NOT PORTED 的 63 条直接生成的，
不是手改的）：
```
GET    /setup                           200         POST   /setup                           409
GET    /auth/session                    200         POST   /auth/login                      401
POST   /auth/logout                     204         GET    /account                         200
PUT    /account/profile                 200         GET    /account/avatar                  404
PUT    /account/avatar                  400         DELETE /account/avatar                  200
PUT    /account/credentials             409         DELETE /account/credentials             409
DELETE /account/sessions                409         GET    /site                            200
POST   /site/pin                        409         GET    /content-types                   200
GET    /publish                         200         POST   /publish                         400
POST   /publish/preflight               400         POST   /publish/push                    409
GET    /github                          200         PUT    /github                          400
DELETE /github                          200         POST   /export                          200
GET    /settings                        200         PUT    /settings                        200
GET    /contents                        200         POST   /contents                        400
GET    /contents/x                      404         PUT    /contents/x                      404
DELETE /contents/x                      404         POST   /contents/x/restore              428
POST   /preview                         400         POST   /wordcount                       200
GET    /contents/x/media                404         POST   /contents/x/media                404
GET    /taxonomies                      200         GET    /taxonomies/t/terms              404
GET    /taxonomies/t/terms/a            404         PUT    /taxonomies/t/terms/a            404
DELETE /taxonomies/t/terms/a            404         POST   /media                           400
GET    /themes                          200         POST   /themes                          400
GET    /themes/default                  200         DELETE /themes/default                  400
GET    /themes/default/screenshot       200         GET    /plugins                         200
POST   /plugins                         400         GET    /plugins/probe                   200
DELETE /plugins/probe                   409         PUT    /plugins/probe/enabled           200
GET    /apps                            200         GET    /apps/theme/default              404
GET    /apps/theme/default/screenshot   404         GET    /apps/theme/default/icon         404
POST   /apps/theme/default/install      404         GET    /apps/theme/default/update       404
POST   /apps/theme/default/update       404         POST   /previews                        201
PUT    /previews/t                      404         DELETE /previews/t                      204
GET    /previews/t/index.html           404
```

（两列的状态码分别落在第 40 列与第 92 列，逐行量过：63 个单元格里没有一格跑偏。
`GET /openapi.json` 与单个附件那两条 PUT/DELETE 不在这里，它们就是上表的 3 条 501。）

其中几个值得看一眼的：`POST /contents/x/restore` 两侧都是 **428**（缺 `If-Match`）、
`PUT /account/credentials` 两侧都是 **409**（这个账户来自环境变量，改不了）——
这些都是“一个 handler 看了请求并拒绝了”，而不是“还没做”。词条的三条在同一个站上都是 **404**，
因为那个 fixture 里没有任何条目写 `a` 这个词：404 的句子是 `no item carries the term: a`，
两侧逐字相同。

`/themes` 与 `/plugins` 的 GET 在 S58 还是 studio 的两个空页面，S59 答上（§5.54）。
`PUT /github` 在 S59 还是 501，S61 答上（§5.56）——**它是这 66 条里第一条要问外网的**。
`POST /export` 在 S61 还是 501，S62 答上（§5.57）。
`POST /themes` 与 `DELETE /themes/{name}` 在 S62 还是 501，S63 答上（§5 的主题写面一节）。
`POST /plugins`、`DELETE /plugins/{id}`、`PUT /plugins/{id}/enabled` 在 S63 还是 501，S64 答上（§5.59）。
词条的三条（`GET`/`PUT`/`DELETE /taxonomies/{t}/terms/{term}`）在 S64 还是 501，S65 答上（§5.60）。
S66 没动这一表：62 条仍然 62 条，那一轮动的是索引的写上那一条对拍（§5.61）。
S67 答上 `POST /site/pin`（Go 409 = Rust 409，§5.62）：63 条作答、3 条 501。
它也是这 66 条里第二条要问网络的：上一条是 `PUT /github`（连 GitHub 的 API），
而 pin 问的是**下载服务器有没有这个 release**——两边都不只是“发个请求”，差别在
拒绝的句子能不能从网络那里拿回来（§5.62）。

### 这一轮在 `--impl=rust` 上抓到的四个 bug

上一轮之后楼里动过 `impl.go`（S52 的 spawn 参数）与 `serve.rs`（S54 把 studio 变成旗标）。
这一轮把 `serve --impl=rust` 真的起起来读页面，四个 bug 全部落在这条路上——**只有「Go 当外壳、
Rust 当引擎」才会出现的形状**，`go test ./...` 与 e2e 都没有一条同时踩到它们。

| # | 症状 | 错在哪 | 判据（可执行） |
|---|---|---|---|
| A | `--impl=rust` 下索引更新整段丢（列表页少一行，下一趟又对） | Turso 每进程每文件一个 `Database`，先开的读句柄（`read_only(true)`）被后来的写开拿到，答 `database is readonly` | 单测「读句柄活着时写开还能成」（D303） |
| B | 父进程把 `/api/v1/*` 路由给子进程，子进程每条都用站点自己的 404 页回答 | `StartImpl` 起子进程时传了 `--write` 没传 `--admin`；S54 之后不带 `--admin` 就是不挂 API | `go test ./internal/serve/ -run TestTheRust` 与 `web/` 的对拍（D305） |
| C | `--impl=rust` 下页面是「一段 gzip 流 + 末尾一段明文脚本」，且没有 `Content-Encoding` | 渲染器先协商压缩，注入再往压缩流后面追加并摘掉编码头 | `s60-probe.ps1`：`first=3c21444f`（`<!DO`）、脚本在页内、无 `Content-Encoding`（D304） |
| D | 交接测试绿了 4 天，而它证明的事早就不成立 | 证人 `GET /api/v1/site` 在测试写下四小时后（`4a4cc56`）就答 200，此后断言等于空转 | 证人换成仍 501 的 `POST /api/v1/site/pin`（D306、§7-155） |

前三条不是新功能，是**这台机器本来就该这么答**：一条读的旗标、一个没传下去的开关、一句「把压缩的名字
摘掉」。第四条是它们的共同原因——**三处过期的证据**（交接测试的证人、两个测试里的 `serve` 调用各少
一次 `--admin`）让 S54 之后的这些改动都没有被读到过。

修法都写进了类型或旗标，不写在注释里：`ReadModel::new(path, writes)` → `read_only(!self.writes)`；
`StartImpl(…, writable, admin bool, …)` → `--admin`；`render::Sent::{Negotiated, AsIs}` → `AsIs` 时
页面按 identity 发、`injected` 断言「带重载脚本的页面不是压缩的」。

---

### 连 GitHub：问完再写，所以拒绝是免费的（S61）

S61。`PUT /api/v1/github` 是 API 上**第一条要问外网的写**，也是第一条**会一下子造出一堆
状态**的写：一个 token 文件、一条 remote、两个 workflow、一个首提、一次 push、Pages。
所以它的规格就是**顺序**：

```
parse_repo（能当仓库名吗）        不走网络，拒绝时不碰磁盘
  → token 规则（环境里的赢，且不可被覆盖）
  → GitHub：GET /user → GET /repos/{repo}（可见吗）
  → Lock（同一个项目只有一个人在连）
  → 自己是不是别人的子仓库 / detached HEAD / 仓库非空 / origin 已指向别处
  → **到了这里才开始写**：账号文件 → init → remote → workflow → commit
  → Pages（先开，让 push 起的那一走找得到它）→ push → Pages 重试
```

`Done` 报的是**做过的步骤的名字与顺序**（`init`/`remote`/`workflow`/`commit`/`push`/`pages`），
因为一个只走了四步就说「已连接」的面板是在让作者猜第五步到哪了。
**Pages 开不起来是 warning，不是 refusal**（`github_pages`）：站还是推上去了。

拒绝后项目**逐字节不变**，测试是这么断言的：每次拒绝之后 `git status --porcelain` 为空、
`.git`、`.github`、`.kite/secrets/github.json` **仍然不存在**（`a_connect_that_cannot_go_ahead_changes_nothing`，5 种拒绝）。

**它不建任何东西。** 仓库得先在 GitHub 上存在、对那个 token 可见；空的可以直接推，非空而本站
一个提交都没有就是 `github_not_empty`。模块注释写的是 “create nothing, ask everything, then write”。

| 拒绝码 | 何时 | 文案（与 Go 逐字节同） |
|---|---|---|
| `github_repo` | 名字不是 `owner/name` | `not a repository on GitHub: {asked}` |
| `github_token` | 没有 token / 环境里有一个而 body 又给了一个 | `connecting needs a token` / `KITE_GITHUB_TOKEN is set, and its token wins over one given here` |
| `github_unreachable` | token 被 GitHub 拒（非 401 的网络/状态） | GitHub 说的那句 `message`，否则 `{status} {reason}` |
| `github_not_empty` | 远端有提交、本站没有 | `{repo} already has commits, and this site has none of them` |
| `remote_elsewhere` | 站点在别人的仓库里 / origin 指向别处 | `the site is inside the repository at {top}` / `origin points to {existing}` |
| `detached_head` | HEAD 不在分支上 | `HEAD is not on a branch` |
| `github_pages` | **警告**：Pages 开不起来 | GitHub 那句 + 修法 |

#### 两个测试缝，和一条 token 的路

`KITE_GITHUB_API` / `KITE_GITHUB_HOST` 是**只为测试**存在的两个环境变量（对像 Go 的
`Options.GitHubAPI`/`GitHubHost`），全局只读一次，跑 Kite 的人永远不设。有了它们，
成功路径才**真的被跑过**：假 API + 真 bare 仓库 + 真 `git` 进程（9 条 Rust E2E 测试）。

Go 的 serve 不能指向假 API，所以**对拍只能覆盖“第一次网络请求之前”的拒绝**（7 条，逐字节）；
成功的连接由 Rust 自己的测试证明。这是 S61 唯一一处“对拍比 Rust 单测窄”的地方，写在这里而不是藏着。

Token 从不进命令行参数，也不进 `.git/config`：它作为 `http.{host}/.extraheader` 的
`GIT_CONFIG_KEY_n`/`GIT_CONFIG_VALUE_n` 传给子进程（`AUTHORIZATION: basic base64(x-access-token:…)`），
测试断言 `.git/config` 里搜不到那个 token。

**顺手修的一处**：`read_account` 现在对**读不懂的文件报错**，而不是当成“没有账号”。Go 那边两个读
（`GET /github`）能靠它答“没 token”；而 connect 马上就要把这个文件重写，
把读不懂的东西覆掉是让人丢掉他本来想留的东西。（Go 的 `readAccount` 本来就是这样，是上一轮的 Rust 抄窄了。）

---

### 导出：导出的就是构建（S62）

S62。`POST /api/v1/export` 把站点打成一个 zip 交给作者。整个设计就一个决定：
**它不对“站点是什么”有第二个看法**。`pack()` 先对 `build::perform` 说一句“出一份到我的临时目录”，
再从磁盘把文件读回来写进归档，所以导出不可能在某一页、某个文件名或某个字节上与 `kite build` 不一致。
测试拿一份**另跑的构建**与归档逐条比。

容器是手写的，不是 zip crate：Go 那边是 `archive/zip` 写的，客户端会去对比。
本地头、数据描述符、中心目录的 made-by `0x0314`、扩展时间戳 `0x5455`、外部属性
`0o100_644 << 16`、deflate level 5，以及“这个扩展名本来就压缩过了”的 stored 名单，全部跟着 Go。
**但判据是条目，不是归档字节**：同一段输入的两条 deflate 流不必相同，归档名里还带着一个钟
（Go 侧冻结、Rust 侧是真的）。Go 自己的导出测试也是这么读的。

`format_attachment` 就是 `mime.FormatMediaType` 对一个值的全部规则：是 token 就原样，
不是就用引号括起来并把引号和反斜杠转义，含 printable ASCII 之外的字节就走 RFC 2231、
字节写成大写十六进制。`100%.zip` **仍是 token**——`%` 不是 tSpecial，转义它反而会让浏览器
拿到一个本来没有的百分号。

| 属性 | Go | Rust |
|---|---|---|
| 状态 | 200 | 200 |
| `Content-Type` | `application/zip` | 同 |
| `Cache-Control` | `no-store` | 同 |
| `Content-Disposition` | `attachment; filename=example.com-20261129-0014.zip` | 同（同一分钟，格式同一个正则） |
| 条目 | 14 | 14（名字集合相同） |
| 条目字节 | — | **14/14 逐字节相同** |
| 归档本体 | 54,239 B | 52,479 B（deflate 流不同，不入判据） |

（`D:\aaa\tmp\export-probe.ps1`：真 socket、真两个二进制、真 unzip，Go 与 Rust 各起一次。）

导出是个**什么都不改的 POST**，所以 `api.rs` 的 `writes` 把它排除掉：导完不重建，
也不需要 `--write` 旗标。这也让交接证人又得换一次——样例现在是 `POST /api/v1/plugins`。

构建这条路上 S62 勘出两个**真分叉**（不是探针的问题，是实现的问题）：

| # | 症状 | 错在哪 | 判据 |
|---|---|---|---|
| E | 两个文件用同一个 id，`kite build` 在 Rust 上 **exit 0**，Go **exit 1**；而导出先构建再打包，于是导出了一个索引会拒绝的站 | 构建的扫目录没做 id 归属检查，索引做了 | `kite_site::claim`：一句拒绝词、一份实现，构建与索引都调；三面探测（`twin`/`noid`/`badparse`）逐字节 |
| F | 一个带 BOM 的 `kite.yaml`：Go 能建，Rust 报 `deserializing from YAML containing more than one document is not supported` | `serde_yaml` 把 `\u{feff}` 读成**文档边界**（Go 的 yaml.v3 当作签名丢掉）；只在 BOM + ≥2 个顶层键时发 | `kite_site::yaml::strip_bom`，每个从磁盘读 YAML 的读者都用：config、主题/插件清单、lock、release pin、词包、语言包 |

BOM 这条是**探针写文件时写出来的**（PowerShell 的 `Set-Content -Encoding utf8` 一律带 BOM），
不是读代码读出来的。它只在“两个顶层键”时才发，所以一个只有一个键的 `kite.yaml` 两侧都好——
这就是它能活到 S62 的原因。同一件事在 `themes/` 与 `plugins/` 的清单上也能复现（四种 BOM 项目
现在两侧同一条命令同一个答案）。

---

### 主题的装与删：判完再写，所以拒绝不造半个主题（S63）

S63。`POST /api/v1/themes` 收一个 zip，把它写成 `themes/<name>/`；`DELETE /api/v1/themes/{name}`
把它拿掉。studio 的主题页就是这两条（`web/src/hooks/useThemes.ts::installTheme(file, replace)`
发的是一个 `FormData`）。

顺序就是规格，和连 GitHub 那条一样：

```
multipart 里的 file               不是 zip 的参数名 → 400 file
  → 64 MB 上限                      → 413
  → unpack（解包。路径、大小、条目数） → 400 file
  → theme::read（清单能不能读）      → 400 file
  → theme::installable（能画/名字能不能当目录/词包能不能读） → 400 file
  → 已装而没有 replace=true          → 409，两边各一份描述
  → package::put                     ← 到这一步才写第一个字节
```

**判完再写**的好处和上一节一样：每一个拒绝之后项目逐字节不变。一条失败的安装不会
留下一个 `themes/paper/` 只写了一半的目录——那种目录在列表页上会长得像个主题，而它什么都不是。

#### 存储的那一半是一个函数，不是两个 handler

主题和插件的写面做的是同一件事（把一个包的文件写进项目、跟着改 `kite.lock`、删的时候一起删），
所以规则写在 `package::put` / `package::remove`，两条 handler 共用：

| 规则 | 句子（与 Go 的 store 逐字节同） |
|---|---|
| 名字是一个目录，不是路径 | `content: invalid: theme name "../etc"` |
| 一个文件都没有 | `content: invalid: theme paper has no files` |
| 文件名不能越界 | `content: invalid: theme file "../theme.yaml"` |
| 同名的已装而没让替换 | `content: invalid: theme paper is already installed` |
| 同名的位置是个文件 | `content: invalid: themes/paper is a file, not a theme` |
| 同名的位置是个链接 | `content: invalid: themes/paper links to a theme kept elsewhere; change it there` |
| 删一个不存在的 | `content: not found: theme paper` |

这些句子带 `content:` 前缀是**故意的**：它们经 API 到达客户端，而另一边答的是同一个请求。
`install` 在攻坚目录时会跟随链接，所以一个指向别处的 `themes/paper` 必须被拒绝，
否则“装一个主题”会写到项目外面去（有一条 `#[cfg(unix)]` 的单测钉这这件事）。

`kite.lock` 跟着磁盘走：装了才记录（从 zip 装的主题没来源，所以把旧记录删掉），
删了之后 lock 空了就把文件本身删了。这与 Go 的 `writeLock` 同一个行为。

#### 上传的主题不落盘也要能描述

409 那份 `uploaded` 是“你发来的那一个”，而它不在磁盘上。所以描述只剩三个来源
（`Where::{Builtin, Dir, Files}`）：内置主题在二进制里、已装的在目录里、刚上传的在**归档的字节**里。
描述、截图判定、词包都是同一个函数对三种来源。

这样 409 不必先写一个主题再读回来（那样一旦 409 就是个“写了一半”的项目），也不必把
同一个描述写两遍。词包也是同一件事：`packs::read_one` 同时服务 `load`（目录）与 `check`（归档），
因为**词包的顺序决定一个未列出的区域回落哪个**，两个读者不能各有一套排序。

#### 没抄的那一条

Go 的 `theme.Load` 要求“清单声明的每个 layout 在 `layouts/` 下有模板”。本侧的主题是
**模板在目录顶层**（D287），所以这条检查会拒掉本侧能画的主题、放过本侧不能画的。
`theme::installable` 里写明了为什么不抄，而不是默默漏掉一项。

#### 搬迁证人：没有一条 501 可指了（S68）

`impl_parity_test.go` 的 501 列表原来是三条：`POST /api/v1/site/pin`、`GET /api/v1/openapi.json`、
`PUT /api/v1/contents/{id}/media/{name}`（铁律 #222 的第七次执行）。S67 与 S68 把这三条都搬完，
于是**这张列表空了**：`TestTheRustApiAnswersEveryRouteItHasANameFor` 现在遍历路由表，
把 `{id}` 这类参数填上实打，要求**无一 501**。

这不是"证人不见了"，是**证人换了形状**：一张会变短的清单，和一个会自己走一遍的断言，
不是同一种证据。前者每轮要人记得删一行；后者每轮自己回答"还有没有被落下的一条"。
原来那条 `TestTheRustApiIsServedByAChildProcess` 用 `/api/v1/site/pin` 当"尚未移植"的见证，
它现在断言的是一件不存在的事（跑起来是红的）；那个文件测的是 `--impl=rust` 这套转发机制本身，
等 Go 下线时整个文件跟着消失，**不在此之前为它挑一条新的"未移植"证人**——那等于给一个
要拆的架子换一根梁。

| | S69 | S70 |
|---|---|---|
| api-cover 作答 / 未搬 / 差异 | 66 / 0 / 0 | **66 / 0 / 0** |
| `cargo test --workspace` | 573 | **574** |
| `kite-cli --bins` | 381 | **382** |
| Rust 文件 / 行 | 116 / 57,627 | **117 / 57,998** |
| Rust 测试属性 | 574+16 | **575+16** |
| Go 测试文件 / 行 / `func Test` | 136 / 40,818 / 871 | **137 / 41,245 / 877** |
| clippy / fmt | 干净 | 干净 |
| `go test ./internal/serve/ -run TestTheRustApi` | ok 462.228s | **ok 490.485s** |
| `go test ./internal/cli/` | 除 D344 那条外全绿 | **除 D344 那条外全绿（98.885s）** |
| release 二进制 | 49,585,152 | **49,616,896** |

### 5.63 `kite index` 与 `kite list`：两条命令，三种只有真跑才会发现的形状（S68）

`internal/cli/index_cmd.go` 两条命令、133 行。它们不是"只缺外壳"：搬完并逐字节对上，
靠的是三件在别处都已经有答案、在这里答案不同的事。

**一、`kite list -j` 不是 API 的形状。** Go 直接把内部结构 `content.Page[content.Summary]`
序列化出来，于是键是 `Items`/`NextCursor`/`HasMore`，每一条从 `ID` 到 `ModifiedAt`
**每个字段都在**：空的 `Taxonomies` 是 `null`，零时间是 `0001-01-01T00:00:00Z`，
没有的 `PublishedAt` 是零值而不是省略。API 的 wire 形状是 `omitempty` 那一套。
Rust 第一次写的是 API 的形状，对拍 85 行里错了 84 行——**一个命令行的输出是协议，
不是格式化偏好**（铁律 #234）。

**二、`took` 是 `time.Duration` 的四舍五入字符串。** Go 的 `Round(time.Millisecond/10)`
是**五入**：50 µs 变成 `100µs`，不是 `50µs`。Rust 第一次按截断写，单测当场红。
这不是"浮点误差"，是 Go 的 `Round` 定义：half away from zero（铁律 #235 的邻居）。

**三、`Meta` 里的数字要按 `encoding/json` 写。** Go 存列时给整数留一个 `.0`，读回来是
`float64`；`json.Marshal` 把 `8.0` 写成 `8`、把 `1e20` 写成 `100000000000000000000`、
把 `1e-7` 写成 `1e-7`。`serde_json::Number` 做不到：`1e20` 读回来就变成 `1e+20`。
办法是打开 `arbitrary_precision`（让 `Number` 保住它读到的原文），再把 float 的文本交给
`crate::meta` 自己算（`go_float`），六个用例各是一个实测的 `json.Marshal` 输出。

**四、还有一条规则，是本轮才知道它是"契约"的。** 一个 cursor 的值个数与 sort key 的个数
不等时，Go 拒答 `content: unsupported query: cursor does not match the sort order`；
Rust 的 `cursor_clause` 原来返回 `None`（静默给第一页）。对拍把它抓了出来。
**一个"多安静"的差别，只要它改变答案就是契约。**

对拍文件 `internal/cli/index_list_parity_test.go`（413 行）分成两条：

- `TestTheRustCommandWritesTheIndexTheGoOneWrites`（**10.55s**）：两个项目副本、两支二进制
  各跑一遍 `index`，比日志（遮 `(took)`）与索引库本身（`contents` 全列 `ORDER BY id`、
  `terms` 的 `content_id/taxonomy/term/position`，直连 SQL 读，因为 `dumpIndex` 在
  `package index_test` 里不可导入）。
- `TestTheRustListSaysWhatTheGoListSaysOfEachItem`（**3.46s**）：一份 Go 建的索引、
  两支二进制各读一遍，比 `list`、`list -j`、`--kind page`、`--limit 1`、`--tag beta`。

修完形状之后，`D:\aaa\tmp\s68-cli-cmp.ps1` 的 7 条命令里 6 条 `same`，只有 `index -j`
差在 `took`（`217.6ms` vs `246.8ms`）；而 `s68-cli-script.ps1` 的 143 行 / 143 行只差
四处已分类的：两个时长、两个二进制名前缀、一段 PowerShell 的 `+ CategoryInfo` 续行、
以及 malformed cursor 里解码器自己的措辞（铁律 #236）。

### 5.64 一条对拍永远抓不到的 bug：e2e 在 Rust 二进制上红了七条（S68）

这一轮最早开工的不是移植。e2e 在纯 Rust 二进制上 10 条红 7 条，而 Go 上 10/10 绿。
查下去不是实现差异：studio 把 `GitHubCard` 画在两条由 `/api/v1/publish` 的答案选择的树里，
当 `/publish` 比一次 GitHub 连接的 `done` 步骤晚到时，React 重挂载这张卡，把那次变更的
步骤清单抹掉（`web/src/features/deploy/index.tsx`）。

量出来的数：`/api/v1/publish` Go **798–855 ms**、Rust **586–632 ms**。Rust 快的那 70 ms
缩短了窗口，于是同一份前端在 Go 上绿、在 Rust 上红。修法与实现无关：`delivery` 一到就画
**一棵固定的树**。

**这是这一轮最值钱的证据**：对拍证明两份后端说同一句话，e2e 才证明那句话摆在一个能用的
界面上。`--workers=4` 在两台机器上都零星红（20 核 / 32 GB 的机器争用），`--workers=2`
是那个确定性的绿；`github.spec.ts` 在 Rust 与 Go 上各 10/10。
### 5.65 `kite wrapper`：钉子有了命令行，而"建站时的钉子"少了半件事（S69）

`POST /api/v1/site/pin` 从 S67 起就答得对，命令行上把它接到作者手上这一步空到了 S69
（§7-172 的那一格）。搬它的时候发现两件事，第二件不是它自己的。

**一、三份答案，只有两份是拒绝**（D345）。`--version` 指的不是 release、release 从未发布，
这两条是拒绝，且都在写第一个字节之前问完。第三条不是：**其余一切取不到 `checksums.txt`
的失败**（网络断、镜像 500、清单里没有本 release 的归档）照样把版本钉上，只是不带摘要——
`kitew` 于是改用 release 自己服务的那份清单校验下载。把它写成拒绝，会让一台没有网的机器
写不出项目；而 Go 的行为是"照写，说清楚少做了什么"（铁律 #236）。

**二、`--json` 是那个 map，不是这个 struct。** Go 写 `map[string]any`，`encoding/json`
按键排序，所以文档是 `checksums`、`version`、`written`；Rust 写成 struct（声明顺序），
第一例对拍就红。**键的顺序在一个脚本能读的文档里不是排版**（铁律 #234 的第二次执行）。

**三、`kite init` 的钉子少了摘要，而且一直没露出来。** Go 的 `pinNew` 取 `checksums.txt`
（10 秒期限，失败照建）；Rust 从 S49 起只写 `version`，`checksums` 永远空——那个函数当时
是同步的，而取摘要要一段网络。它没被任何测试抓住的原因很干净：**`init` 的落盘字节只在一个
地方比过，而那个地方比的是"两份 init 的输出"，两边都不带摘要时是相等的**
（铁律 #238，铁律 #229 的第八次执行）。补法是 `pin::pinned_now`——`pinned` 去掉 runtime
的那一半，命令行不是服务器，不该为一个钉子起 runtime。`init` 的输出也因此多了一行
`kite 0.1.7, which ./kitew runs`，那是 Rust 从没打印过的。

**四、写脚本的规则里，同字节不等于什么都不做**（D346）。字节对、模式对：什么都不做
（不移动 mtime）；字节对、**模式错**：`chmod` 并报告；字节不同：写 + 设模式；
Windows 上没有模式可比。第二条是唯一反直觉的：`kitew` 以 `sh ./kitew` 跑，
一次丢了可执行位的 checkout 就是一次坏的部署，**模式是内容的一部分**。

**五、`release.rs` 少了自己的第二份副本。** 那个文件里原有一份 `SCRIPTS`、一份 `WORKFLOW`、
一份 `wrapper_installed`、一份 `deploy_of`，与新的 `kitew.rs` 是同一套规则写两遍。
搬完立刻改成调 `kitew`、把两份常量删掉（铁律 #237，S66 立的规矩的第一次执行）。

对拍（`internal/cli`）：

- `wrapper_parity_test.go`（3 条）：一个 fake mirror 服务两个 release 的 `checksums.txt`；
  四个钉法比 stdout/stderr/exit **与三个被写的文件**；两条拒绝比 exit + 脚本读的那句 +
  "什么都没写"；第二次 wrapper 必须一个文件都不报（两个文件本来就是对的那份字节）。
  摘要那条断言是必需的——**两份都没取到摘要的 pin 是相等的**。
- `init_pin_parity_test.go`（2 条）：lock 逐字节且带 mirror 的摘要；报告里那行名字；
  两个脚本；以及一个对着**关闭的端口**建出来的项目（照建，钉着没摘要的版本）。

探针 `D:\aaa\tmp\s69-wrapper-probe.ps1`：7 例里 6 例逐字节相同。第七例是**同一条命令、
两个时刻的网络状态不同**：Go 那一刻取到了真实 GitHub 的摘要，Rust 超时——句子里的 reason
不同，文件里的摘要也不同。这不是实现差异，而正好是"reason 是实现自己的"（D343）
那条规则的又一次执行。`s69-init-probe.ps1`：遮掉目录名后 stdout 逐字节相同，两侧
`kite.lock` 逐字节相同且都带 `sha256:9220081e…`。

### 5.66 `kite publish`：命令面是新的，而"远程往前走了"那句话一直缺着（S70）

`POST /api/v1/publish` 从 S28 起就在作答，`kite publish` 是剩下九条命令里的一条。它背后的
模块早就在——`publish/{plan,apply,remote,state}.rs` 共 4,731 行——缺的只是一个作者能读的形状。

**一、命令面什么都不决定。** `publishcmd.rs`（342 行）只做三件事：摆出 flag、把计划印成人
读的样子、把哈希截到八位。计划与它所有的拒绝句子都来自 `publish::look`。`--all` 的路径取自
`publish::repository`——**回答 `GET /publish` 的那个函数**——于是面板的按钮与命令行的 flag
不可能意味着两次不同的发布（D347）。`Stop(String)` 取代枚举（D348）：一次发布在印完计划之后
停下的，**计划就是它的解释**。

**二、对拍翻出来的那一条不是新功能。** `kite publish content --push` 在一个远程已经往前走了的
仓库上，Go 会印出远程有什么（`origin/main has 1 commit(s)…` 与"可以放到它上面"的提示），
Rust 只印 `committed <hash>` 然后 `committed, but not pushed`。差别不在命令行，在 `apply`：
Go 的 `Apply` 在 push 被拒后填了 `Result.Remote`，Rust 的 `apply` 只回了一个 `Problem`。

它没在 API 那一轮被发现，原因值得写下来：**一个模块有两条门进同一条路，只有一条门后的东西
被比过**。`POST /api/v1/publish` 走 `apply`（缺 `Remote`），`GET /publish` 与 `--push` 走
`remote::push` 的 `send`（填 `Remote`），而面板读的是后者。修法是让 `apply` 在 `remote_moved`
时问 `remote_change`，不是"在命令里补一段打印"（铁律 #240）。

**三、两个哈希比不了。** 一个提交哈希命名的是它被做出来的那一刻；两个仓库差一秒各做一次提交，
不可能共享一个哈希。所以对拍遮两类：`  committed <hash>` / `  pushed <hash>`，以及远程解释里
`    <hash> <subject> (<author>)` 的那个。

遮罩写错了两回：第一版漏了远程那段，第二版按 `line[8] == ' '` 判哈希——而八位哈希占的是
4..11、第 12 位才是空格——于是把提示行 `    kite publish --push --rebase` 也遮成了
`<hash>lish --push --rebase`。**一个遮罩把不该遮的东西遮掉，是最难发现的一种测试通过**
（铁律 #239）。判据因此是"八位十六进制 + 一个空格"，不是缩进。

**四、两条只有真跑才发现的形状。** `--all` 不带 `notes.txt`（因为 `repository()` 只列
`WATCHED`；命令若自己实现一遍 `git status --porcelain`，这条才会红）；`--rebase` 在一个远程
往前走了但没碰这次发布文件的仓库里，两侧都**拒绝推送并且不丢提交**——一条只比退出码的
`--rebase` 测试，在两个都成功重放的世界里也会绿，这里断的是**没重放**这个状态。

对拍 `internal/cli/publish_parity_test.go`（7 条测试 / 402 行 / **ok 60.553s**），每个用例都
从同样的字节与同样的历史建两个仓库：计划、dry run、dry run 的 JSON、空请求的拒绝；提交、
带消息的提交、提交并推送（比 stdout 遮哈希、比 log 的 `%s|%ae`、比之后的工作树、比远程有
什么）；`--all`；远程往前走；推一个没有东西可推的。

---


---


---


---

## 6. 主题与插件：12 条 JSON 对比，8 条逐字节

`D:\aaa\tmp\theme-plugin-json-cmp.ps1`：6 条路由 × 2 个 `Accept-Language`（无 / `zh-CN`）。
JSON 按**格式化后**比，键序不是约定。

| 路由 | 无语言 | `zh-CN` |
|---|---|---|
| `/themes/default` | **逐字节**（2948 B） | **逐字节**（2922 B） |
| `/plugins` | **逐字节** | **逐字节** |
| `/plugins/probe` | **逐字节** | **逐字节** |
| `/plugins/two` | **逐字节** | **逐字节** |
| `/themes` | 异（Rust 1084 vs Go 1007 B） | 异（1107 vs 947 B） |
| `/themes/paper` | 异（Rust 589 vs Go 2946 B） | 异（589 vs 2868 B） |

（括号里是 Rust vs Go：`/themes` 上 Rust **更大**，因为那句 `problem` 比 Go 的截图地址长；
`/themes/paper` 上 Rust **更小**，因为 Go 给了 `schema` 表单而 Rust 只给 `values:{}`。）

4 条差异是**同一个主题**：`paper` 是一个 Go 模板主题，Go 说能画、Rust 说
`this theme is written for Go's templates; this build draws one with templates at the top of the theme directory`。
所以 `/themes/paper` 的 `screenshot` 与 `schema` 换成了 `problem` 与空表单，
`/themes` 列表里那一行也跟着变。**换成 `default` 主题，就是 12/12**（§7-133 的同一件事，§7-146）。

头部也对过（`theme-hdr-cmp.ps1`）：列表两条（`/themes`、`/plugins`）两侧都**没有 ETag**，
详情两条（`/themes/default`、`/plugins/probe`）两侧都是 `"sha256:7ad6c3d1…a0989798"`，
与 `GET /settings` 的 ETag 逐字节相同——因为它是配置文件的修订号。

主题截图（`GET /themes/default/screenshot`）：两侧 23,220 字节、SHA256 相同，
`image/webp`、`etag="c48901e1d4615c5b"`、`cache-control: no-cache`、`accept-ranges: bytes`。

### 插件的装、删、开关：同样的 store，三句新的判断（S64）

`POST /api/v1/plugins`、`PUT /api/v1/plugins/{id}/enabled`、`DELETE /api/v1/plugins/{id}`
是 studio 插件页的全部写动作。存储那一半在 S63 就抽好了，S64 新的只有三句判断：

| 判断 | 句子（与 Go 逐字节同） | 状态 |
|---|---|---|
| 同一个 id 已装而请求没说替换 | `{id} is already installed; send replace=true to replace it`，并带 `installed`/`uploaded` 两份描述 | 409 |
| 开着的插件不能删 | `the plugin is turned on; turn it off before removing it` | 409 |
| 一个跑不了的插件不能被打开 | `{id} cannot be used: {problem}` | 400 |

开关那一条还有一个形状上的细节：**它不排序**。`plugins.enabled` 的次序就是构建跑它们的次序，
所以“打开一个”是 append，而不是把它插到字母序里。写这一格的是 `plugincmd::set_enabled`——
命令行与 API 共用同一个写手（S63 的同一个教训：两条写面做同一件事时，规则要抽出来）。

**body 是这一轮唯一一处“不靠 derive 的解码器”**。`serde` 把一个 JSON 数组按位置读进 struct，
所以 `[true]` 会变成 `enabled: true`，把插件打开；Go 说
`json: cannot unmarshal array into Go value of type api.PluginSwitch`。
`Switch::read` 就是为这三句拒绝写的（`[true]` / `{"enabled":"yes"}` / `{"enable":true}`）。
这不是洁癖：一个把 `enable` 拼成 `enabled` 的客户端，不该被告知插件已经打开了。

### 门的三问：origin 在前，认领在中，会话在后（S64）

origin 检查是本侧唯一一处“早就记下来、一直没验”的假设（§7-59）。S64 写成
`origin::cross_site()`，规则是 Go 的逐字；它的位置也在这一轮才被**当成一条断言**：
带着合法 cookie 的跨站请求恰好是能过会话那一关的，所以它必须在会话之前。
反过来，站点自己的页面**不在这道门后面**——一条断言验“API 拒”，另一条验“页面不拒”，
而不是用一条暗示另一条。

反代因为这条改了 Go 侧一处：`X-Forwarded-Host`。不传它，子实现就会拿页面自己的 origin
去比代理的名字，于是**studio 自己的每一次写都会被拒**。这是本迁移里 Go 侧净增行的第二处
（第一处是 D118 的 `allow()`）。

### 词条的三条：一个词是一个集合，不是一条记录（S65）

`GET` / `PUT` / `DELETE /api/v1/taxonomies/{taxonomy}/terms/{term}` 是 studio 复用域名的
全部动作。词在项目里**不是一条记录**（D3）：它只是每个条目 front matter 里的一串字，
所以改名或去掉它，就是重写**所有携带着它的文件**。三条一起搬，因为它们的规则是同一套。

三条路线自己带来的东西：

| 问题 | 本侧的做法 | 为什么 |
|---|---|---|
| 哪些条目携带着这个词？ | 拿 slug 去问索引（`terms_all`），**把回收站也包进来**（`include_deleted`），再拿去一条 `deleted_only` 问哪些在回收站 | 改一个词要改到回收站里的那些，否则恢复一篇就会带回一个已经改过名的词 |
| 它叫什么？ | `kite_site::term::spellings`：**用得最多的写法**，名字第一、其余进 `variants`；同量按**字节序**（`GO` 在 `go` 前） | 名字不能取决于哪个码小（D50）；而一个只在回收站里出现的词也要有名字，所以只在没活条目时才回落到全量 |
| 改的凭据是什么？ | `ETag: "term:…"` = `sha256(排序后的 "id revision" 行)[..16 字节]` | 改一条词条要改一整个集合，所以指纹必须盖住整个集合：任何一个条目变了、或集合多一个少一个，都是另一个版本 |
| 冲突时Client怎么办？ | 409 **带着当前 ETag**（`Refusal::Stale(current)`） | Go 就是这么答的：客户端可以直接重试，不必先再读一遍才知道新版本是什么。 `require_if_match` 缺失仍然是 428 |
| 名字会被什么拒？ | 空（`a term needs a name`）、控制字符、slug 为空（`a term name needs more than spaces, slashes and dashes`）、**已经是这个名字**（400 `name`） | 四条句子是 Go 的逐字；最后一条不是格式错，是一个**什么都不改的改**，所以它拒而不是写 |
| 答案从哪里来？ | 从**刚写下的文件**（`written_carriers`），不从索引 | `--impl=rust` 时子进程不拥有索引（`--omit-index`），所以它不能读回自己还没 reconcile 的东西；而它发出去的 ETag 必须是文件现在的那个 |

#### 顺序：判完再写（第三次）

`apply` 先扫一遍项目，把每一个要改的文件都算出来：条目还在不在、它的 kind 还认不认这个 taxonomy、
磁盘上的字节摘要是不是客户端看到的那一个。全部对上之后才写第一个字节；任何一条不对，
整个改动就不发生（S61 的连 GitHub、S63 的主题写面是前两次）。

这带来一个**每次拒绝都是免费的**性质，也是这轮测试数的东西：`sameFiles` 逐个文件比两边的项目
（不是“目录里文件数一样”，是**每一个文件的字节**）。

#### 一个词条的地址里可以有斜杠

`C/C++` 是一个标签，而它在路径里是一个段：客户端把名字转义进一个段，本侧解开再比。
`matches()` 在这一轮也修了一个真 bug：`{param}` **不能匹配空段**，所以 `/contents/` 不等于
`/contents/{id}`（id 为空），`/taxonomies/t/terms/` 也不是一条词条——这正是 Go 的 mux 的判断，
S65 拿 `TestTheRustApiChangesNothingButWhoAnswers` 里三条空段路径把它钉住了。

#### 一个共享的函数，与一个共享的句子

摘要（`excerpt`）在索引器和 API 两处都要算，所以它只有一份：`kite_index::write::excerpt_of`
（`description` 优先，否则正文的开头）。一个**从文件作答**的实现必须算出索引一秒钟后会写下的
同一个字符串，否则改一个词条、马上读它，`excerpt` 会变成另一句话。

#### 搬迁证人换了第七次

`impl_parity_test.go` 的 501 列表现在是 `POST /api/v1/site/pin`、`GET /api/v1/openapi.json`、
`PUT /api/v1/contents/{id}/media/{name}`（铁律 #222）。上一轮的证人里 `PUT|DELETE /taxonomies/...`
在 S65 就搬了，而证人的**反向**也要同时成立：又加了两条**不该被 501 的空段路径**
（`GET /taxonomies/t/terms/`、`PUT /taxonomies/t/terms/`），它们必须两侧都是 404，
而不是“因为本侧不认就报 501”。

| | S64 | S65 |
|---|---|---|
| api-cover 作答 / 未搬 | 59 / 7 | **62 / 4** |
| `cargo test --workspace` | 540 | **552**（553 个属性，1 条 `#[cfg(unix)]` 在 Windows 上不编译） |
| `kite-cli --bins` | 356 | **361** |
| Rust 行数 | 54,411 | **55,693**（+2 文件 `terms.rs`/`term.rs`） |
| clippy / fmt | 干净 | 干净 |
| `go test ./internal/serve/` | ok 531.083s | **ok 589.413s** |
| release 二进制 | 48,984,576 | **49,102,336** |

### 索引的写：四份 slug 规则，错的是没证人的那一份（S66）

上一轮记下的债是"三份 slug 规则"。真正去数的时候是**四份**：

| 位置 | 写法 | 结论 |
|---|---|---|
| `kite-site/src/term.rs::slug`（S65 新写） | 只折 ASCII `A–Z` | 对的（Go 就是只折 ASCII） |
| `kite-cli/src/db.rs::term_slug` | 只折 ASCII | 对的 |
| `kite-cli/src/render/site.rs::term_slug` | 只折 ASCII | 对的 |
| `kite-index/src/write.rs::term_slug` | `ch.to_lowercase()` | **错的**：Unicode 折叠，`ÉTÉ` → `été` 而不是 `ÉtÉ` |

三份对、一份错，而错的偏偏是 `terms.slug` 这一列的唯一写手——**`/api/v1/taxonomies` 答的就是这一列**。
它能活到今天，是因为 `internal/index` 的两条对拍都是"读"：`dump_parity_test.go` 读 **Go 写的**库，
`verify_parity_test.go` 读 Go 写的库再问"谁该重读"。两条都假设库已经是对的，所以 `kite-index write`
从来没有被问过一句话。

S66 的证据是一次量出来的，不是推理：同一批字节写两棵树，Go `Reconcile` 写第一棵，
Rust `kite-index write` 写第二棵，两份 dump 逐列比（只把 `files.indexed_at_ns` 遮成 `i~`）：

```
go:   row s"…" s"tags" s"ÉTÉ" s"ÉtÉ" i0
rust: row s"…" s"tags" s"ÉTÉ" s"été" i0
```

修法是把三份副本删掉、19 处生产调用点改读 `kite_site::term::slug`（它本来就是 S65 抽出来的唯一一份）。
这不是去重：slug 同时是 URL 段、是 `terms.slug` 列、是“分类名不能只是空白斜杠破折号”的判断依据
（`settings.rs` 的那句 400 就靠它）。三个消费者本来就该读同一个函数，**四份副本里错的那一份
恰好就是写库的那一份**——这是"没证人的副本"能漂多远的一个样本（铁律 #229，D328）。

### 同一条测试顺手抓到的第二处：本侧的写不看 git

写侧对拍的另一半（`after a checkout`）用同一尺寸、同一 mtime、不同字节的两次修订：
stat 永远说 `current`（size 与 mtime 都没变），而 `git diff <prev> <head> -- content` 能说"这个文件被换过"。
补之前它红在两份 dump 的 `contents.revision` 列（Go 写上了新摘要，本侧还留在旧行），补之后转绿。
拟合的办法是 `kite-index/src/git.rs`（125 行）：

| 细节 | 为什么 |
|---|---|
| 5 秒超时（`try_wait` 轮询 + `kill`） | 与 Go 的 `gitTimeout` 同名同值：一个卡住的仓库不能阻塞交互命令 |
| stdout 由独立线程抽干 | 上千文件的 `--name-only` 会把管道填满；卡在写管道上的子进程会被它自己的超时判成“没答” |
| `GIT_TERMINAL_PROMPT=0`、`GIT_OPTIONAL_LOCKS=0` | 不在服务里等凭据、不拿仓库锁 |
| 一切失败都是 `None` | 不是仓库、没装 git、exit 非零、超时、非 UTF-8——全部等价于“没答”，因为 stat 走查仍是权威 |

`meta.git_head` 因此成了 read model 的一列：写侧对拍必须比**整个** dump，包括 `meta`。
它同时还露了一个一直存在、这轮才被看见的错：Rust 的 `rebuild` 清的是 `meta.schema_version`，
Go 清的是 `meta.git_head`——写空 `schema_version` 会让下一遍打开数据库时判“版本不符”、丢库重建，
等于把一次 rebuild 变成两次（D331）。

### 钉子：一条答案取决于别人怎么答的写（S67）

`POST /api/v1/site/pin` 把本进程自己那个 release 写进 `kite.lock`，让 `kitew` 与它的部署流程
用"预览时那个 Kite"构建站点。它搬完之前是本仓库剩下的 4 条 501 之一（S67 之后剩 3 条）。

三个问题，按顺序问，**顺序就是规格**（D332）：

| 顺序 | 问题 | 答 | 句子 |
|---|---|---|---|
| 1 | 这个部署能写吗 | 405 `read_only` | `this server is read only` |
| 2 | 这个二进制有版本吗 | 409 `conflict` | `this Kite, <version>, is a build from source, which no release stands for` |
| 3 | 这个 release 有 `checksums.txt` 吗 | 200，记 `sha256:<hex>` | — |
| 3' | 同上，但答 404 | 409 `no_release` | `no such release: Kite <v> was never released` |
| 3'' | 同上，但答 500 / 清单里没有本 release 的归档 / 网络断 | 200，只钉版本 | `checksums: false` |

第 3'' 类是这一轮唯一"两边都不算失败"的地方：`kitew` 下载时会拿 release 自己服务的清单再核一次，
所以没有摘要只是"弱一点的承诺"。Go 的 `kitew.Pin` 原本就分这三类（`bytes.Contains` 那一行不是装饰），
本侧照抄（D333）。

回答的不是钉子，而是 `GET /api/v1/site` 那份 release 描述的**全文**，因为它就是从刚写下的文件读回来的：

```
{"pinned":"0.1.7","checksums":true,"running":"0.1.7","wrapper":false}
```

#### 一、两行代码，两种"看起来更严谨"的错法

取摘要那段第一版写错了两处，都是读 Go 源码读出来才改对的：

| 写法 | Go 要的 | 本侧第一版 |
|---|---|---|
| 1 MiB 的边界 | `io.LimitReader` 只是**截断**，超过的部分丢掉、摘要照常算 | `.take((1 << 20) + 1)` 且 `len > 1<<20` 就 `Answer::Other`（=不记摘要） |
| 搜索在什么上 | `bytes.Contains(data, "  kite_<v>_")` —— **原始字节** | `String::from_utf8_lossy(&data).contains(...)` —— 重新解码的文本 |

两处都**没有任何测试抓到**：假 release 服务器只发几十字节的 ASCII 清单。这是 §7-170，
而它记在这里的理由是，**"读源码读出来的对齐"与"测试证明了的对齐"是两件事**。

#### 二、测试的形状：先问二进制，再定地址，最后起 pair

`Rust` 侧是子进程，`serve.StartImplOn` 不传 `Env`，所以它继承的是**启动那一刻**的环境；
而下载地址（`KITE_DOWNLOAD_URL`）要按 release 拼出来，release 只有问二进制才知道：

```go
running := rustRelease(t)      // kite version --json → kitew.Release
if running == "" { t.Skip("...stamp KITE_VERSION=0.1.7...") }
p := pinPair(t, true, aReleaseServer(t, running, aListOf(running)))  // Setenv 在 start 之前
```

第一版把顺序写反了（先 `pinPair`，后 `t.Setenv`），然后加了一个 `KITE_DOWNLOAD_URL_PAIRED`
的断言去"补救"。**删掉那句断言之后测试仍然绿**，说明顺序对了就不需要补救（铁律 #231）。

五个用例，两层证人（下面这组是本轮真跑的）：

```
--- PASS: TestTheRustApiRefusesAPinItMayNotMake (1.05s)
--- SKIP: TestTheRustApiRefusesToPinABuildFromSource (0.04s)   # 它已经不叫源码构建了
--- PASS: TestTheRustApiPinsTheReleaseItRuns (1.58s)
--- PASS: TestTheRustApiRefusesAPinTheDownloadsDoNotHave (1.06s)
--- PASS: TestTheRustApiPinsWithoutADigestWhenTheListCannotBeFetched (1.60s)
ok  github.com/kite-plus/kite/internal/serve  5.411s
```

换回仓库里那个 `dev` release 二进制，前两条 PASS、后三条 SKIP（各带一句原因）：

```
--- SKIP: TestTheRustApiPinsTheReleaseItRuns (0.04s)
    pin_parity_test.go:227: the rust binary is a build from source; stamp KITE_VERSION=0.1.7 to compare a pin
ok  github.com/kite-plus/kite/internal/serve  2.284s
```

**两种运行都要跑过**：SKIP 不是 PASS。

#### 三、变异测试给的另一课：改回来不等于变绿

把 `Answer::Missing => Err(Refusal::NeverReleased(...))` 改成 `Ok(pin)`，"从未发布"那条红成
`go 409 / rust 200`；把文件 `Copy-Item` 拷回去、再 `cargo build`，28 秒的编译被短路成
**0.68s Finished**，测试**仍然红**。`(Get-Item pin.rs).LastWriteTime = Get-Date` 之后再编 28s 才绿。
**size 与 mtime 都没变的"改回来"，cargo 看不见**（铁律 #232）。

#### 四、两个数字的量

| | S66 | S67 |
|---|---|---|
| api-cover 作答 / 未搬 / 差异 | 62 / 4 / 0 | **63 / 3 / 0** |
| `cargo test --workspace` | 553 | **557**（属性 558，1 条 `#[cfg(unix)]` 不在 Windows 上编） |
| `kite-cli --bins` | 361 | **365** |
| Rust 行数 | 110 / 55,782 | **111 / 56,098**（`pin.rs` 308 + `api.rs` 5 + `main.rs` 2） |
| clippy / fmt | 干净 | 干净 |
| release `kite.exe` | 49,126,912 | **49,131,008** |
| `go test ./internal/serve/` | ok 514.104s | **ok 499.906s** |
| Go 测试行 | 130 / 39,128 / 852 | **131 / 39,473 / 857**（`pin_parity_test.go` 345 行） |

**"不能作答"的列表现在是两条**（`GET /openapi.json`、`PUT|DELETE /contents/{id}/media/{name}`），
`impl_parity_test.go` 里那条 501 断言从 3 条改名成 2 条，并加了一句注释说 `S67` 把 pin 搬走了。

#### 五、一条只在这个二进制上成立的证据

后三个用例需要**真的说了版本**的二进制，而 `cargo build` 默认是 `dev`。所以本轮额外编了一份：

```powershell
cd rust; $env:KITE_VERSION='0.1.7'; $env:KITE_COMMIT='ac43ef9'; $env:KITE_DATE='2026-01-02T03:04:05Z'
$env:CARGO_TARGET_DIR='D:\aaa\tmp\s67-stamped'
cargo build -p kite-cli --release        # 4m 14s（首次，独立 target 目录）
```

`...\s67-stamped\release\kite.exe version` → `kite 0.1.7 (ac43ef9, 2026-01-02T03:04:05Z)`。

### 一个不模仿的差异

`GET /themes/broken/screenshot`（一个读不出清单的主题）：

| | 答案 |
|---|---|
| Go | **000**：`http: panic serving …: runtime error: invalid memory address or nil pointer dereference`（`internal/api/themes.go:83`，`one.Theme` 在 `findTheme` 之后仍为 nil） |
| Rust | 404 `{"error":{"code":"not_found","message":"this theme has no screenshot"}}` |

Go 的这条是**上游的 bug**：一个 `screenshot: x.webp` 都不带的坏主题能让整个连接断掉。
Rust 不会去模仿一个 nil 解引用；这条差异记录在 §7-148，不修，也不藏。

---

## 7. studio 的页面：能看到几个真页面

e2e 21 条（`--workers=1`）：**20 绿 1 红**。S60 跑了两遍——`KITE_BIN` 指向 Go 二进制、
以及 `KITE_SERVE_IMPL=rust` 让 Go 主机驱动 Rust 子进程——**两遍是同一条红**；
S61 又拿 `--impl=rust` 跑了一遍（`2.2m`），**还是那一条**。

红的是 `github.spec.ts`，但**红的原因不是 `PUT /github`**：那条 spec 自己用 `page.route`
把 `**/api/v1/github` 打桩了，两个实现都不会被问到。它红在 `github.spec.ts:58` 的 Connect 点击——
超时，调用记录是 `element was detached from the DOM, retrying`，即一个**前端定位竞态**。
`PUT /github` 501 在 S60 是真的（当时那 14 条里的第一条，S61 已经答上了），
但**它从来不是这条 spec 红的原因**。一个在两种实现下都以同样方式变红的测试，不能当实现差异的信号。
**注意这一条的代价**：`PUT /github` 真的搬完了，而那条 spec 仍然红——如果拿 e2e 当验收，
这一步的进展会被记成 0。

绿的 20 条覆盖：编辑器读写（`editor`）、保存后索引跟随（`watching`）、发布面板（`publish`）、
设置（`settings`）、会话（`session`）、列表（`list`）、安装应用（`apps`）、release 提示（`release`）。
**这意味着"能写博客"这条链路在纯 Rust 二进制上是完整的**：建站 → 登录 → 写 → 存 → 索引 → 预览 → 构建 → 页面。

S59 还发现：`web/e2e/` 里**没有任何 spec 碰 `/themes` 或 `/plugins`**。所以这两个页面
在 S58 是 501 时 e2e 仍然全绿（除了 `github`）；它们是靠 `api-cover.ps1` 与
`theme-plugin-json-cmp.ps1` 验的。**e2e 绿只代表被测过的那几条路。**（§7-150）

---

## 8. 代码规模

| | 文件 | 行 | 测试 |
|---|---|---|---|
| Go 非测试（`internal/` + `cmd/`） | 152 | 41,133 | — |
| Go 测试 | 144 | 42,510 | 894 个 `func Test*` |
| Rust `kite-cli` | 95 | 46,606 | 397 + 16 |
| Rust `kite-site` | 20 | 11,696 | 158 |
| Rust `kite-index` | 7 | 1,834 | 29 |
| Rust `kite-core` | 2 | 161 | 2 |
| **Rust 合计** | **124** | **60,297** | **583 个 `#[test]` + 16 个 `#[tokio::test]`** |

一次 `cargo test --workspace` 跑的是 **598 条**（406 + 3 + 2 + 29 + 156 + 2；属性一共 583+16，
差的 1 条是 `package.rs` 里只在 unix 上编译的那一个）。

（S71 结束时是 124 / 60,139 / 580+16、跑 595。本轮 Rust 侧只动了 `serve.rs`（801 → 826 行，
`--addr` 的两种拼法）与 5 条单测，**+158 行不是新功能，是一个既有 flag 的语义缺口**。）

Go 侧本轮**只新增了一个对拍文件**（`serve_address_parity_test.go`，338 行 / 3 个测试），
一行 handler 未动。它比前几轮的对拍都长，因为**它必须真的把服务器启起来**：
解析器的单测抓不住这个 bug，那个解析器当时是自洽地错的。

Rust 的单测数（583+16）是 Go（894）的 67%，但 Rust 有 Go 没有的对拍脚本，补的是
"两个引擎之间的差"这一类 Go 单测天生测不到的东西。

clippy `-D warnings` 干净；fmt 干净；stamped release 二进制 **49,957,888** 字节
（S71 是 49,945,088，+12,800 来自 `--addr` 的三态解析）。


---

## 9. 还差什么（按"用户会不会撞到"排序）

| 排序 | 缺的东西 | 撞到的场景 |
|---|---|---|
| 1 | `kite import hexo` | 从 Hexo 搬过来的人 |
| 2 | `theme add`/`verify`、`plugin add`/`remove`/`verify` | 在命令行装主题与插件 |
| 3 | `--cache`/`--pprof` | 只有性能调优时 |
| 4 | `run` 的 11 个 flag | 只有要 `kite run --watch=false` 这种组合时 |
| 5 | 照片的 GPS 剥离 | 上传的图片带着拍摄地（隐私） |
| 6 | `serve --cache` 的公平对拍 | 只有做性能对比时（Go 默认每个请求重绘，没有 `--cache` 的 Rust 数字不能和它比） |

S73 补了第六行，同时把 `--addr` 的一个**会让镜像启动即死的语义缺口**修掉了：
`docker/entrypoint.sh` 和 `docs/reference.md` 用的都是 Go 拼法 `--addr 0.0.0.0:1717`，
而 Rust 的 `--addr` 一直是裸主机名 —— 拿那个拼法启 Rust 会得到
`不知道这样的主机 (os error 11001)` 然后退出。现在两种拼法都收，`host:port` 里的
端口压过 `--port`（与 Go 的 `resolveAddr` 同）。**这一条不是新功能，是一个早就存在、
只是没有镜像去踩它的缺口。**

S71 把这张表的第一行从「8 条 CLI」换成了「1 条 + 5 个子命令 + 3 个旗标」，
因为**"8 条"是按顶层子命令数的，不是按能用的命令数的**：

| 面 | Go | Rust | 缺 |
|---|---:|---:|---|
| 顶层命令 | 21 | 20 | `import` |
| `theme` 子命令 | 7 | 5 | `add`、`verify` |
| `plugin` 子命令 | 6 | 4 | `add`、`remove`、`verify` |
| `serve` 旗标 | 12 | 7 | `--cache`、`--cache-query`、`--pprof`（`--impl`/`--rust-bin` 不搬） |

S71 做掉的六条（`ping`、`openapi`、`auth`、`github`、`help`、`completion`、`apps`）
里，两条是**逐字节**的（`ping` 的请求体、`openapi` 的 7,327 行），四条是行为面，
而行为面的两条（`help`、`completion`）破例的理由写在 D349。

词条的三条在 S65 做完了，是 studio 复用域名的全部动作；它们的价值不在“三条路由”，
而在**一个词是一个集合而不是一条记录**：指纹盖住整个集合，409 带回当前 ETag，
而 400 的四种拒绝句子是 Go 的逐字。**API 一侧已经没有 501 了**（S68 那 66 条作答里，`not_ported` 一个都不剩）。
`GET /openapi.json` 不需要写：它是一份**运行时从路由表生成**的描述（Go 侧 943 行），
其余两条是同一个 handler 的两个方法（改/删单个附件）。`PUT /github` 已经把 `ureq` 带进依赖树，
后面的网络面（`ping`、`apps`）也跟着有了路；而钉子是第一个不只要发请求、还要读懂答复的路由。

S66 没有新增一条可作答的路由，它把上一轮记下的债还了：**三份 slug 副本删成一份**（§5.61）。
顺带补上了 `kite-index write` 的第一条对拍，而它一上来就报了两个真分歧（Unicode 折叠、写不看 git）。

S67 又把钉子搬了（§5.62）：它是这 66 条里唯一一条**答案取决于别人怎么答**的写。
所以这张表从 4 条 501 降到 3 条，而剩下三条里两条是同一个 handler 的两个方法。

---

## 10. 结论

- **"用 Rust 写博客"是完整的**：建站、写、存、索引、预览、构建、serve 都通，构建输出逐字节同。
- **studio 的两个列表页在 S59 补齐**：主题页与插件页现在都能读出内容——包括“这个主题/插件为什么不能用”。
- **"替代 Halo 的 CMS"还差一层**：主题的**装/删**、插件的**装/删/开关**、连 GitHub、导出站点都有了。
  插件仍然只有 `inject`，没有 WASM hooks（D320：声明了 hook 的插件在本侧就装得进、跑不了）。
- **"纯 Rust、可删 Go"还差 CLI 面的 12 条命令**，其中 `index`/`list`/`publish` 只缺外壳；
  这 12 条包括 `help`——它在 Go 是真命令、在 clap 里只是 `--help`，不算必须对齐的那类。
- S59 量的 12 条 JSON 里 4 条差异全部来自**一个 Go 模板主题**：这不是 8/12 的进度，
  是“换一把尺子就是 12/12”。**对拍的差异必须先归到一个对象上，再谈数量**（铁律 #218）。
- Go 在 `/themes/broken/screenshot` 上的 nil panic 是上游 bug，Rust 不模仿（§7-148）。
- S60 一个 handler 都没搬，但 `--impl=rust` 这条路上的**索引写、API 挂载、页面压缩**三个真 bug 修掉了。
  它们此前都「看起来是对的」，因为它们各自的证据在验旧版本的代码（D303–D306）。
- S61 搬了一条 handler，而它的价值在**顺序**：所有能拒绝的问题都在第一个字节写入之前问完，
  所以每一次拒绝都是免费的（项目逐字节不变，5 种拒绝各有断言）。这是这个仓库里
  第一处“副作用的顺序本身就是规格”的地方（D307）。
- S62 的导出没给站点留第二个看法：它先走 `build::perform`，再把文件读回来打包，
  所以**归档就是构建**。两个真分叉是它挖出来的：构建不查 id 归属（Go 查）、BOM 让 YAML 变成
  两份文档（Go 当签名丢掉）。两条都是“两个引擎对同一个项目给出不同答案”，不是新功能（D313–D315）。
- S63 的写面与 S61 同构：**判完再写**。zip 解开、清单读过、名字验过、冲突问过，才写第一个字节；
  所以每个拒绝之后项目逐字节不变（6 种拒绝各有断言）。存储的那一半被抽成
  `package::put`/`package::remove`，因为同一套规则（名字是一个目录、不跟链接、同名不覆盖、
  lock 跟随磁盘）接下来要服务插件与 CLI。
- S64 两件事，两件都是“把已经写下的假设变成会执行的判断”：
  **门的顺序**（origin → 认领 → 会话，顺序错了这道门就不在它唯一该拦的场合存在），
  与**包写的第二半**（插件三条接上 `package`，各自只需三句 Go 的判断）。
  顺带得到一个印证：`sameFile` 把页面的头也一起比，于是红了三条，而那三条是 S45 用户拍板的偏离（D242）
  ——**一条没人比过的断言不是“通过”，是“没测”**。
- S65 的三条路由是同一个对象的三个动作，而它们的坑都在**怎么算一个词的边界**上：
  不是“写一个 handler 然后改三个”，是先把 `kite_site::term`（slug/写法/名字）、
  `codec::change_term`（一个文件怎么改）、`excerpt_of`（摘要从哪里来）三层立起来，
  再让三条路由共用它们。**改一个词条而马上读它，`excerpt` 与 `modified_at` 必须与索引一秒钟后写下的
  一模一样**（D325–D327）。
- S66 一条路由都没新增，所以“进度”只能看另一个方向：**上一轮记的债（三份 slug 规则）还了，
  而还债时发现的是四份，错的恰好是唯一没证人的那份**（`kite-index/src/write.rs` 的 `to_lowercase()`）。
  真正的醒是“读的对拍不覆盖写”：两条已有的索引对拍都在读 **Go 写的**库。补上写侧对拍之后，
  同一条测试立刻又报出“本侧的写根本不看 git”——两个真分歧，一个测试文件，281 行。
  **一个没人问过的副本不会“保持一致”，它只会默默不同**（铁律 #229–#230，D328–D331）。
- S67 搬的是唯一一条**答案取决于别人怎么答**的写：它先问 read-only、再问二进制有没有名字，
  最后才碰网络；而网络给的结局有三种（有摘要、404 = 从未发布、其余一切 = 只钉版本）。
  两个教训都不在实现里：**顺序有依赖的测试只能在依赖满足后才写**（铁律 #231——先起子进程再设地址
  写了再多断言也只是在解释一个错前提）；**“改回来就变绿”必须有强制重编**（铁律 #232——
  size/mtime 都没变的恢复，cargo 看不见，0.68s 的 Finished 不是证人）。

---

## 11. 复现

```powershell
# 构建输出逐字节
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\build-cmp.ps1

# API 覆盖（66/66，0 = 未搬）
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\api-cover.ps1

# 页面头的两边（S64：no-store 与 no-cache+ETag 的偏离，逐条量出来）
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\page-hdr-cmp.ps1

# 导出（两个真二进制的两个归档：条目名、条目字节、头部）
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\export-probe.ps1

# 主题与插件的 JSON（12 条，按格式化 JSON 比）+ 头部
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\theme-plugin-json-cmp.ps1
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\theme-hdr-cmp.ps1
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\shot-broken-cmp.ps1

# 命令逐字节
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\cmd-cmp.ps1

# 注入（build 侧 / serve 侧）
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\inj-cmp.ps1
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\inj-serve.ps1

# `--impl=rust` 的一台机器：页面是不是页面、脚本在不在页里、索引写有没有丢（S60）
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\s60-probe.ps1

# 交接的三条对拍（Go 主机 + Rust 子进程）
cd D:\aaa\git\github\kite; $env:KITE_RUST_BIN = "D:\aaa\git\github\kite\rust\target\release\kite.exe"
go test ./internal/serve/ -run TestTheRust

# 连 GitHub 的对拍（只在假 API 上跑：那是 Rust 自己的 E2E）
go test ./internal/serve/ -run 'TestTheRustApiRefusesAConnect|TestTheRustApiWillNotConnect|TestTheRustApiSaysAConnect'

# 导出的三条对拍
go test ./internal/serve/ -run 'TestTheRustExport'

# 词条的三条对拍（读/改名/去掉，以及 6 种拒绝）
go test ./internal/serve/ -run 'TestTheRustApi.*Term'

# 索引的写对拍（S66：两份 dump 逐列比，只遮 indexed_at_ns）
cd D:\aaa\git\github\kite; $env:KITE_RUST_INDEX_BIN = "D:\aaa\git\github\kite\rust\target\debug\kite-index.exe"
go test ./internal/index/ -run TestTheRustWriterWritesTheSameIndex

# 钉子的五条对拍（S67）。后三条需要一个**说了版本**的二进制：
#   cd rust; $env:KITE_VERSION='0.1.7'; $env:CARGO_TARGET_DIR='D:\aaa\tmp\s67-stamped'
#   cargo build -p kite-cli --release
# 在 dev 二进制上前两条 PASS、后三条 SKIP（带原因）。
go test ./internal/serve/ -run 'TestTheRustApi.*Pin|TestTheRustApiPinsWithout'

# e2e（KITE_BIN 指向 Rust 二进制）
cd D:\aaa\git\github\kite\web
$env:PATH = "D:\nodejs\node-v26.13.1-win-x64;" + $env:PATH
$env:CI = '1'; $env:KITE_BIN = 'D:\aaa\git\github\kite\rust\target\release\kite.exe'
node node_modules\@playwright\test\cli.js test --workers=2

# 命令行的两条索引命令（S68：日志 + 索引库里两张表 + list 的五种说法）
cd D:\aaa\git\github\kite
$env:KITE_GO_BIN = "D:\aaa\tmp\kite-go-s68b.exe"
$env:KITE_RUST_BIN = "D:\aaa\tmp\s68-rust\release\kite.exe"
go test ./internal/cli/ -run 'TestTheRustCommandWritesTheIndexTheGoOneWrites|TestTheRustListSaysWhatTheGoListSaysOfEachItem'
cd D:\aaa\git\github\kite
$env:KITE_GO_BIN = "D:\aaa\tmp\kite-go-s72.exe"
$env:KITE_RUST_BIN = "D:\aaa\tmp\s73-stamped\release\kite.exe"
go test ./internal/cli/ -run "TestTheSameAddressStartsBothServers|TestABareHostIsTheRustSuperset|TestAnAddressThatCannotBeListenedOnIsRefused" -v

# 手工复现那个会让镜像启动即死的差异（修复前 rust 退出，go 200）
$b = "D:\aaa\tmp\s73-stamped\release\kite.exe"
SET: $b serve --admin --write --addr "0.0.0.0:1893"

# S73：e2e 串行（本机并行会因 CPU 争用超时，见 §10）
cd D:\aaa\git\github\kite\web
$env:PATH = "D:\nodejs\node-v26.13.1-win-x64;" + $env:PATH
$env:KITE_BIN = "D:\aaa\tmp\s73-stamped\release\kite.exe"
node node_modules\@playwright\test\cli.js test --workers=1

# S73：镜像（本机没有 Docker，只能在 CI 里跑；见 Dockerfile 与 .github/workflows/docker.yml）
# docker build -t kite .

```