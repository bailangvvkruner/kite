# 纯 Rust 与 Go：对齐状态

日期 2026-11-27。分支 `rust`，HEAD `3a66697` + 本轮（S58）。
Go 二进制 `D:\aaa\tmp\kite-go.exe`，Rust `rust\target\release\kite.exe`。

所有数字都是本轮跑出来的，不是估的。每条都注明了怎么跑、跑在哪棵树上。

---

## 一句话

**能跑同一个站、写同一份博客、出同一份字节**——但 **CLI 少了 12 条命令**，
**API 少了 19 个 handler**（66 条路由里 47 条真的作答）。缺的那部分不是页面的问题，
是“除了写博客以外的运营动作”：导入、发布到 GitHub、查索引、开 API 文档、装应用。

更重要的是其中两条：**`GET /themes` 与 `GET /plugins` 是 studio 的主题页与插件页**。
装上纯 Rust 二进制，那两页是空的。

---

## 1. 命令行：21 → 9

| | Go | Rust |
|---|---|---|
| 顶层命令 | 21 | 9 |
| 子命令（theme） | 7 | 5 |
| 子命令（plugin） | 8 | 5 |

Go 有、Rust 没有的 12 条：

| 命令 | 做什么 | 卡点 |
|---|---|---|
| `apps` | 查索引里的主题/插件，列出可升级的，升级 | 索引客户端已在 `apps/client.rs`，只差 CLI 面 |
| `auth` | 设置/删除 studio 密码，报告是否需要密码 | `auth.rs` 有整套账号存储，缺 cobra 的八字命令 |
| `completion` | 生成 shell 补全脚本 | clap 有自己的（`clap_complete`），要不要逐字节对齐要定 |
| `github` | 显示/连接/断开 GitHub 仓库 | 读（GET）已搬；写（PUT）与 token 存储未搬 |
| `help` | 打印帮助（`kite help` 在 Go 是**真命令**，exit 0；Rust 报 `unrecognized subcommand`、exit 2） | clap 只给 `--help`，不给 `help` 子命令（§7-145） |
| `import` | 从别的站（Hexo）导入内容 | `internal/importer` 848 行，未搬 |
| `index` | 重建索引 | **依赖已就位**（`site::reindex`，serve 内部在用），只缺 CLI 面 |
| `list` | 从索引里列内容 | `contents.rs`/`query.rs` 有查询，缺 CLI 面 |
| `openapi` | 打印 API 描述 | Rust 侧路由表是数据，生成器未搬 |
| `ping` | 向 ping 服务通告新内容 | `internal/latest` 251 行，未搬 |
| `publish` | 提交指定路径，按需推送 | `publish/*` 已在 API 里跑，缺 CLI 面 |
| `wrapper` | 钉住 release 并写 `kitew`/`kitew.ps1` | `release.rs`/`kitew` 知识已在，缺写脚本 |

Go 有、Rust 也有的 9 条，**flag 面**：

| 命令 | go | rust | 只在 Go |
|---|---|---|---|
| `new` | 3 | 3 | — |
| `init` | 10 | 10 | — |
| `doctor` | 3 | 3 | — |
| `build` | 5 | 5 | — |
| `serve` | 16 | 11 | `cache` `cache-query` `impl` `pprof` `rust-bin` |
| `run` | 16 | 5 | 上列 + `admin` `drafts` `live-reload` `open` `quiet` `watch` `write`（Rust 用 `--no-open` 取反） |
| `version` | 2 | 2 | — |
| `theme new/pack/list/use/remove` | 2/3/2/2/2 | 同 | — |
| `plugin new/pack/list/enable/disable` | 2/3/2/2/2 | 同 | — |

`serve` 那 5 条：`--impl`/`--rust-bin` 是迁移期开关，**迁移完成后应当消失**；
`--cache`/`--cache-query`/`--pprof` 是待定项（§7-128）。

`run` 的 11 条差异要分开看：Rust 的 `run` 是"serve 的固定预设 + `--no-open`"，
Go 的 `run` 是把 serve 的全部 flag 都摊开再给默认值。**行为等价**（都开 drafts/admin/watch/live-reload/write），
但**命令面不等**：Go 可以 `kite run --no-open=false`，Rust 只能 `kite run`。这是可以补的，不是设计分歧。

---

## 2. 命令的逐字节对拍（跑过的）

8 条命令，两条同源树、两个二进制各跑一次（`D:\aaa\tmp\cmd-cmp.ps1`）：

| 命令 | 结果 |
|---|---|
| `theme list` / `theme list --json` | **逐字节同** |
| `plugin list` / `plugin list --json` | **逐字节同** |
| `version` / `version --json` | 差一处：`"go": "go1.27.4"` vs `"go": "rust1.100.0"`（键名是约定，值是事实） |
| `doctor` / `doctor --json` | 差一处：`root` 是各自的目录（对拍脚本用了两棵树） |

---

## 3. build：逐字节

两套语料，每套两棵独立树（`D:\aaa\tmp\build-cmp.ps1`）：

| 语料 | 文件 | 同 | 异 | 只在一边 |
|---|---|---|---|---|
| `site1`（无插件，2 篇文章 + 1 页面） | 14 | **14** | 0 | 0 |
| `inj`（插件 probe + two，注入 head/body/404） | 9 | **9** | 0 | 0 |

**本轮在这里抓到一个真 bug 并修了**（提交前的树是 7/9）：generator meta 与插件注入的
**先后顺序**反了。Go 把 generator 注册在 hook bus 的 `DefaultPriority`（100），
插件注入是 `101+i`，所以注入行永远在 credit **之后**；Rust 原来是 `generated(injected(...))`，
credit 跑到注入行后面。7 个页面因此差 3 行——同样三行、不同顺序，就是不同的文件。
改成 `injected(generated(...))`，两处（`answer()` 三出口、`not_found_injected()`）都按 Go 的次序；
单测 `the_credit_is_written_before_the_first_plugin_has_its_say` 钉住。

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

## 5. API：66 条路由，47 条真的作答

`D:\aaa\tmp\api-cover.ps1`：同一个站起两个 server，逐条打 66 条路由。
判据是"501 还是不是"——未搬的 handler 返回 `501 {"code":"internal","message":"not ported yet: …"}`，
所以"搬没搬"就等于"是不是 501"。

**47 条作答，19 条 501，作答的状态码与 Go 一条不差（0 差异）。**

19 条 501：

| 路由 | Go 答什么 |
|---|---|
| `GET /openapi.json` | 200（§7-82） |
| `POST /site/pin` | 409 |
| `PUT /github` | 400 |
| `POST /export` | 409 |
| `PUT /contents/{id}/media/{name}` | 404 |
| `DELETE /contents/{id}/media/{name}` | 404 |
| `GET/PUT/DELETE /taxonomies/{t}/terms/{term}` | 404 ×3 |
| `GET/POST /themes`、`GET/DELETE /themes/{name}`、`GET /themes/{name}/screenshot` | 200/400/200/400/200 |
| `GET/POST /plugins`、`GET/DELETE /plugins/{id}`、`PUT /plugins/{id}/enabled` | 200/400/404/404/404 |

**一个必须说清楚的限度**：登录是通的（`session: yes`，靠 `KITE_ADMIN_USER`/`KITE_ADMIN_PASSWORD`——
**loopback 上根本没有 setup 流程**，表单只在 studio 从外部可达时才开，所以 `POST /setup` 两侧
都是 409 `already_set_up`）。所以这 66 个状态码是**登录面**上的应答，除了 `/setup` 自己。
**还不算数的**：登录后的写面（PUT/POST 的 body、版本冲突、幂等）本轮只比了状态码，
那部分靠仓库里的 `internal/serve/*_parity_test.go`。

47 条作答的逐条状态码（Go = Rust）：

```
GET  /setup 200                POST /setup 409
GET  /auth/session 200         POST /auth/login 401
POST /auth/logout 204          GET  /account 200
PUT  /account/profile 200      GET  /account/avatar 404
PUT  /account/avatar 400       DELETE /account/avatar 200
PUT  /account/credentials 409  DELETE /account/credentials 409
DELETE /account/sessions 409   GET  /site 200
GET  /content-types 200        GET  /publish 200
POST /publish 400              POST /publish/preflight 400
POST /publish/push 409         GET  /github 200
DELETE /github 200             GET  /settings 200
PUT  /settings 200             GET  /contents 200
POST /contents 400             GET  /contents/x 404
PUT  /contents/x 404           DELETE /contents/x 404
POST /contents/x/restore 428   POST /preview 400
POST /wordcount 200            GET  /contents/x/media 404
POST /contents/x/media 404     GET  /taxonomies 200
GET  /taxonomies/t/terms 404   POST /media 400
GET  /apps 200                 GET  /apps/theme/default 404
GET  /apps/.../screenshot 404  GET  /apps/.../icon 404
POST /apps/.../install 404     GET  /apps/.../update 404
POST /apps/.../update 404      POST /previews 201
PUT  /previews/t 404           DELETE /previews/t 204
GET  /previews/t/index.html 404
```

其中几个值得看一眼的：`POST /contents/x/restore` 两侧都是 **428**（缺 `If-Match`）、
`PUT /account/credentials` 两侧都是 **409**（这个账户来自环境变量，改不了）——
这些都是“一个 handler 看了请求并拒绝了”，而不是“还没做”。

三条值得单独说：

1. **`/themes` 与 `/plugins` 的 GET 是 studio 的主菜单**（`useThemes.ts`/`usePlugins.ts`），
   不是可选装饰。它们在 Rust 上 501，意味着**装上纯 Rust 的二进制，studio 的主题页和插件页是空的**。
   e2e 里 `apps.spec.ts` 走的 `/admin/apps` 是 `/apps` 那条（已搬、200），所以 e2e 绿；
   但 `/admin/settings/theme` 与 `/admin/plugins` 会撞 501。
   **这是本轮发现的、比"19 条未搬"更具体的一件事：缺的不是边角，是两个可见的页面。**
2. `PUT /github` 是 studio 里"Connect GitHub"的提交动作，e2e `github.spec.ts` 红的就是它（§7-119）。
3. `POST /export` 是"导出站点"按钮。

---

## 6. studio 的页面：能看到几个真页面

e2e 21 条（`--workers=1`，`KITE_BIN` 指向 Rust 二进制）：**20 绿 1 红**。
红的是 `github.spec.ts`（`PUT /github` 501）。

绿的 20 条覆盖：编辑器读写（`editor`）、保存后索引跟随（`watching`）、发布面板（`publish`）、
设置（`settings`）、会话（`session`）、列表（`list`）、安装应用（`apps`）、release 提示（`release`）。
**这意味着"能写博客"这条链路在纯 Rust 二进制上是完整的**：建站 → 登录 → 写 → 存 → 索引 → 预览 → 构建 → 页面。

---

## 7. 代码规模

| | 文件 | 行 | 测试 |
|---|---|---|---|
| Go 非测试 | 152 | 41,094 | — |
| Go 测试 | 124 | 36,376 | 814 个 `func Test*` |
| Rust `kite-cli` | 72 | 34,275 | — |
| Rust `kite-site` | 17 | 11,221 | — |
| Rust `kite-index` | 6 | 1,683 | — |
| Rust `kite-core` | 2 | 161 | — |
| **Rust 合计** | **97** | **47,340** | **475 个 `#[test]`** |

Rust 的单测数（475）只有 Go（814）的 58%，但 Rust 有 Go 没有的对拍脚本
（`inj-cmp`、`build-cmp`、`api-cover`、`cmd-cmp`…），补的是"两个引擎之间的差"这一类
Go 单测天生测不到的东西。

`kite-cli --bins` **299 全绿**；clippy `-D warnings` 干净；fmt 干净。

---

## 8. 还差什么（按"用户会不会撞到"排序）

| 排序 | 缺的东西 | 撞到的场景 |
|---|---|---|
| 1 | `GET /themes`、`GET /plugins` | studio 的主题页、插件页空白 |
| 2 | `PUT /github` | studio 连不上 GitHub（e2e 唯一红） |
| 3 | `POST /export` | 导出按钮 |
| 4 | `GET /openapi.json` | 任何按 spec 生成的客户端 |
| 5 | `theme add` / `plugin add` / `verify` | 从索引装主题/插件 |
| 6 | 12 条 CLI | 自动化脚本、CI 里的 `kite index`/`kite publish` |
| 7 | `--cache`/`--pprof` | 只有性能调优时 |
| 8 | `run` 的 11 个 flag | 只有要 `kite run --watch=false` 这种组合时 |

前 4 条都在**读路径**上，且都是"一个 handler + 一段 JSON"，没有新依赖。
第 5 条要接索引与 `kite.lock`。第 6 条里 `index`/`list`/`publish` 的底层都已就位。

---

## 9. 结论

- **"用 Rust 写博客"是完整的**：建站、写、存、索引、预览、构建、serve 都通，构建输出逐字节同。
- **"替代 Halo 的 CMS"还差一层**：studio 的两个插件/主题列表页、GitHub 连接、导出。
- **"纯 Rust、可删 Go"还差 CLI 面的 12 条命令**，其中 `index`/`list`/`publish` 只缺外壳；
  这 12 条包括 `help`——它在 Go 是真命令、在 clap 里只是 `--help`，不算必须对齐的那类。
- 本轮修掉的 `generator` 顺序问题是**只有对拍能抓**的那一类：两个引擎各自都对，合起来才错。

---

## 10. 复现

```powershell
# 构建输出逐字节
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\build-cmp.ps1

# API 覆盖（47/66，501 = 未搬）
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\api-cover.ps1

# 命令逐字节
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\cmd-cmp.ps1

# 注入（build 侧 / serve 侧）
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\inj-cmp.ps1
powershell -ExecutionPolicy Bypass -File D:\aaa\tmp\inj-serve.ps1

# e2e（KITE_BIN 指向 Rust 二进制）
cd D:\aaa\git\github\kite\web
$env:PATH = "D:\nodejs\node-v26.13.1-win-x64;" + $env:PATH
$env:CI = '1'; $env:KITE_BIN = 'D:\aaa\git\github\kite\rust\target\release\kite.exe'
node node_modules\@playwright\test\cli.js test --workers=1
```
