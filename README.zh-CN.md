<p align="center">
  <img src="docs/assets/logo.svg" alt="Kite" width="84" height="84">
</p>

<h1 align="center">Kite</h1>

<p align="center">
  <b>用 Markdown 写作，在浏览器里管理，发布到你想去的地方。</b>
</p>

<p align="center">
  一个 Go 程序就是一整套博客，写作后台内置其中：<br>
  有 CMS 的顺手，文件始终是属于你自己的 Markdown。
</p>

<p align="center">
  <a href="https://github.com/kite-plus/kite/releases/latest"><img src="https://img.shields.io/github/v/release/kite-plus/kite?style=flat-square&color=4a77d6&label=release" alt="最新版本"></a>
  <a href="https://github.com/kite-plus/kite/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/kite-plus/kite/ci.yml?branch=main&style=flat-square&label=CI" alt="CI 状态"></a>
  <a href="go.mod"><img src="https://img.shields.io/github/go-mod/go-version/kite-plus/kite?style=flat-square&logo=go&logoColor=white&color=00ADD8" alt="Go 版本"></a>
  <a href="https://github.com/kite-plus/kite/pkgs/container/kite"><img src="https://img.shields.io/badge/ghcr.io-kite--plus%2Fkite-4a77d6?style=flat-square&logo=docker&logoColor=white" alt="容器镜像"></a>
  <a href="https://github.com/kite-plus/kite/releases"><img src="https://img.shields.io/github/downloads/kite-plus/kite/total?style=flat-square&color=4a77d6" alt="下载量"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/kite-plus/kite?style=flat-square&color=4a77d6" alt="许可证"></a>
</p>

<p align="center">
  <a href="https://www.kite.plus"><b>官网</b></a> ·
  <a href="docs/reference.zh-CN.md"><b>文档</b></a> ·
  <a href="https://github.com/kite-plus/kite/releases/latest"><b>下载</b></a> ·
  <a href="README.md">English</a> · 简体中文
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/zh-CN/dashboard-dark.webp">
    <img src="docs/assets/screenshots/zh-CN/dashboard-light.webp" alt="Kite 写作后台的仪表盘：草稿、定时、待发布和已上线的篇数，最新文章和一年的写作节奏" width="900">
  </picture>
</p>

## 为什么用 Kite

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>浏览器里的后台</h3>
      <p>可视化编辑器直接读写 Markdown，一键切换源码。拖入图片，设置分类和标签，保留草稿，定时发布。</p>
    </td>
    <td width="50%" valign="top">
      <h3>文件始终属于你</h3>
      <p>每篇文章都是磁盘上的一个 Markdown 文件。保存时只改写真正变化的部分，key 的顺序和注释原样保留，改个标题，<code>git diff</code> 只有一行。</p>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>发布方式由你选</h3>
      <p>导出静态页面放到任意托管平台，连接 GitHub 让 Pages 自动部署每次推送，或者在自己的服务器上运行站点，用不用 Docker 都行。</p>
    </td>
    <td valign="top">
      <h3>一个程序，别无他物</h3>
      <p>后台、支持深浅色的默认主题和 SQLite 驱动都已编译进这一个程序，不用再装 Node、数据库服务或别的运行环境。</p>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>按名字装主题和插件</h3>
      <p>评论、统计、站内搜索、公式与图表都有官方插件，另有文档站和个人站主题。应用中心负责安装和更新；插件可以往页面里加代码，也可以在构建时于沙箱中运行 WebAssembly。</p>
    </td>
    <td valign="top">
      <h3>构建可以复现</h3>
      <p><code>kite.lock</code> 固定站点构建用的 Kite 版本，由 <code>kitew</code> 运行，部署时用的就是你预览时的那个 Kite。有新版本时，Kite 会提醒你。</p>
    </td>
  </tr>
</table>

## 快速开始

从[最新版本](https://github.com/kite-plus/kite/releases/latest)下载对应系统的压缩包，解压后把 `kite` 放进 `PATH`。然后在一个空文件夹里启动：

```bash
mkdir blog && cd blog
kite run
```

浏览器会打开建站页面，填上站点名称和你的名字，就进入了[写作后台](http://localhost:1717/admin/)。之后在同一个文件夹里运行 `kite run` 即可。想在终端里回答这些问题，可以改用 `kite init`。

<details>
<summary><b>在 macOS 上</b></summary>

下载的程序第一次运行会被系统拦下，运行 `xattr -d com.apple.quarantine kite` 即可放行。每个压缩包都可以用版本附带的 `checksums.txt` 校验。

</details>

## Docker 部署（推荐）

官方多架构镜像同时支持 `linux/amd64` 与 `linux/arm64`（`docker.cnb.cool/minihuber/kite:latest`），内置写作后台、默认主题、Git 与 SQLite，无需额外部署数据库或 Node 环境。

### 1. 最小启动（通过浏览器完成初始化）

```bash
docker run -d \
  --name kite \
  --restart unless-stopped \
  -p 1717:1717 \
  -e TZ=Asia/Shanghai \
  -v kite-data:/data \
  docker.cnb.cool/minihuber/kite:latest
```

- 站点前台：`http://<服务器IP>:1717/`
- 写作后台：`http://<服务器IP>:1717/admin/`（首次启动若 `/data` 为空会自动初始化，打开 `/admin/` 按向导设置站点与账号即可）
- 若前方使用 Nginx / Caddy 做 HTTPS 反向代理，建议把端口映射改为 `-p 127.0.0.1:1717:1717`，避免绕过反代直连。

### 2. 局域网其他电脑访问 `1717` 端口

想让同一局域网里的其他电脑 / 手机访问服务器上的 Kite（例如服务器局域网 IP 为 `192.168.1.100`）：

```bash
docker run -d \
  --name kite \
  --restart unless-stopped \
  -p 0.0.0.0:1717:1717 \
  -e TZ=Asia/Shanghai \
  -e KITE_SITE_BASEURL=http://192.168.1.100:1717 \
  -v kite-data:/data \
  docker.cnb.cool/minihuber/kite:latest
```

- **局域网访问地址**：
  - 前台站点：`http://192.168.1.100:1717/`
  - 写作后台：`http://192.168.1.100:1717/admin/`（未设环境变量账号时，在局域网浏览器打开即可走首次设密引导）
- **关键注意事项**：
  1. 端口映射必须是 **`-p 0.0.0.0:1717:1717`**（或 `-p 1717:1717`），**不要**写成 `-p 127.0.0.1:1717:1717`（后者仅本机可访问）。
  2. 建议设置 `-e KITE_SITE_BASEURL=http://<服务器局域网IP>:1717`，避免 RSS / Sitemap / 页面链接指向 `localhost:1717`。
  3. 确保服务器防火墙已放行 TCP `1717` 端口（如 Linux `ufw allow 1717/tcp` / `firewall-cmd --add-port=1717/tcp --permanent && firewall-cmd --reload`，或 Windows 入站规则放行 TCP 1717）。
  4. **不用 Docker、本机直接跑二进制**供局域网访问时，`kite run` 默认只监听 `127.0.0.1:1717`，需改用：
     ```bash
     kite serve --admin --write --addr 0.0.0.0:1717
     ```
     （监听 `0.0.0.0` 时必须带 `--write` 走浏览器建账号，或提前用 `kite auth set-password` / `KITE_ADMIN_USER`+`KITE_ADMIN_PASSWORD` 设好账号。）

### 3. 完整生产启动示例（自定义端口 + 常用 `-e` 环境变量）

```bash
docker run -d \
  --name kite \
  --restart unless-stopped \
  -p 8080:1717 \
  -v /srv/kite/data:/data \
  -e TZ=Asia/Shanghai \
  -e KITE_SITE_BASEURL=https://blog.example.com \
  -e KITE_SITE_TITLE="我的博客" \
  -e KITE_SITE_LANGUAGE=zh-CN \
  -e KITE_ADMIN_USER=admin \
  -e KITE_ADMIN_PASSWORD="change-me-strong-password" \
  -e KITE_GITHUB_TOKEN="ghp_xxxxxxxxxxxx" \
  docker.cnb.cool/minihuber/kite:latest
```

> **端口与目录权限提示**
> - **改对外端口**：直接改 `-p <宿主机端口>:1717`（如 `-p 8080:1717`）最稳妥；如果同时改容器内监听端口（`-e KITE_PORT=8080` + `-p 8080:8080`），注意镜像自带的 `HEALTHCHECK` 默认探测 `127.0.0.1:1717`，需同步加 `--health-cmd="curl -fsS -o /dev/null http://127.0.0.1:8080/ || exit 1"`。
> - **宿主机目录权限**：容器以非特权用户 `1717:1717` 运行。若挂载宿主机目录（`-v /srv/kite/data:/data`），请先执行 `mkdir -p /srv/kite/data && chown -R 1717:1717 /srv/kite/data`；使用命名卷（`-v kite-data:/data`）则无需手动改权限。
> - **传入额外启动参数**：容器默认等价执行 `kite serve --admin --write --addr 0.0.0.0:${KITE_PORT:-1717}`；如需一并展示草稿或关闭文件监听，可在镜像名后追加 `serve --drafts` 或 `serve --watch=false`。

### 4. `-e` 环境变量全表

| 类别 | 环境变量 | 默认值 | 说明 |
|---|---|---|---|
| **容器与网络** | `KITE_PORT` | `1717` | 容器内 HTTP 服务监听端口（绑定 `0.0.0.0:$KITE_PORT`） |
| | `KITE_DATA` | `/data` | 容器内站点数据与 `.kite/` 索引缓存目录 |
| | `TZ` | `UTC` | 容器时区（如 `Asia/Shanghai`），影响文章时间、定时发布与日志 |
| **后台认证** | `KITE_ADMIN_USER` | *(空)* | 预设管理员用户名；须与 `KITE_ADMIN_PASSWORD` 或 `KITE_ADMIN_PASSWORD_HASH` 配对，优先级高于 `.kite/account.json` |
| | `KITE_ADMIN_PASSWORD` | *(空)* | 预设管理员明文密码（设置后将跳过浏览器建站账号向导，且后台不可修改） |
| | `KITE_ADMIN_PASSWORD_HASH` | *(空)* | Argon2id 密码哈希，可替代明文 `KITE_ADMIN_PASSWORD` |
| **站点配置覆盖** | `KITE_SITE_BASEURL` | *(读 `kite.yaml`)* | 站点完整公网 URL（如 `https://blog.example.com`），进入 RSS、Sitemap 与规范链接，生产建议必填 |
| | `KITE_SITE_TITLE` | *(读 `kite.yaml`)* | 覆盖站点标题 |
| | `KITE_SITE_LANGUAGE` | *(读 `kite.yaml`)* | 覆盖站点语言（如 `zh-CN`、`en`） |
| | `KITE_THEME` | `default` | 覆盖启用的主题名称 |
| | `KITE_BUILD_OUTPUT` | `public` | 覆盖 `kite build` 静态输出目录 |
| | `KITE_BUILD_URLSTYLE` | `directory` | 覆盖 URL 风格：`directory`（`/posts/foo/`）或 `extension`（`/posts/foo.html`） |
| | `KITE_BUILD_PAGESIZE` | *(读 `kite.yaml`)* | 覆盖列表分页每页文章数 |
| **GitHub 与应用中心** | `KITE_GITHUB_TOKEN` | *(空)* | GitHub Token，用于后台连接仓库并自动推送发布 |
| | `KITE_GITHUB_API` | `https://api.github.com` | 自定义 GitHub API 地址（企业版或反代） |
| | `KITE_GITHUB_HOST` | `github.com` | 自定义 GitHub 主机名 |
| | `KITE_APPS_URL` | *(官方索引)* | 自定义应用中心索引 URL（离线或内网镜像） |
| | `KITE_APPS_KEY` | *(官方公钥)* | 对应自定义应用中心索引的 Minisign 公钥 |
| **诊断日志** | `KITE_WATCH_LOG` | *(关闭)* | 设为 `1` 时打印文件监听、索引写入与 API 读取日志，排障时开启 |

### 5. 常用容器运维命令

```bash
# 查看容器内 Kite 版本
docker exec kite kite version

# 手动全量重建索引 / 静态构建 / 体检
docker exec kite kite index --rebuild
docker exec kite kite build
docker exec kite kite doctor

# 在线重置后台密码（未使用 KITE_ADMIN_PASSWORD 环境变量时）
docker exec -it kite kite auth set-password
```

更完整的反向代理、HTTPS 与 Docker Compose 配置见[部署说明](docs/reference.zh-CN.md#部署)。

<details>
<summary><b>从源码构建</b></summary>

需要 Git、Make、Go 1.26.4+、Node.js 22.19.0 和 pnpm 10.11.1，构建会使用项目指定的 Go 工具链。

```bash
git clone https://github.com/kite-plus/kite.git
cd kite
make web
make install
```

把 Go 的二进制目录（通常是 `~/go/bin`）加入 `PATH`。想自己构建容器镜像，在克隆的目录里运行 `docker build -t kite .`。

</details>

从其他博客程序迁移过来？Hugo 站点的内容原地就能打开；`kite import hexo ../old-blog blog` 会把 Hexo 站点连同旧地址一起导入一个新站点；也可以直接在后台内容列表右上角点「**导入**」，上传 `.md`、`.markdown` 或包含文章与图片的 `.zip` 压缩包。详见[从 Hugo 迁移](docs/reference.zh-CN.md#从-hugo-迁移)和[从 Hexo 迁移](docs/reference.zh-CN.md#从-hexo-迁移)。

## 看一看

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/screenshots/zh-CN/editor.webp" alt="编辑器：文章的封面、摘要和属性在正文上方">
      <p><b>编辑器。</b>封面、摘要和属性都在正文上方。一个按钮负责发布；只保存放在它的菜单里，也可以按 <kbd>⌘S</kbd>。</p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/screenshots/zh-CN/site.webp" alt="默认主题里的一篇文章，左半是浅色，右半是深色">
      <p><b>站点。</b>默认主题自带浅色和深色，有目录和阅读时间，不用任何配置。</p>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/screenshots/zh-CN/categories.webp" alt="分类卡片，每张带一年的发布节奏和最新文章">
      <p><b>分类。</b>每个分类一张卡片，带一年的写作节奏和最新的文章。改名、合并或删除，用到它的文章都会一并改写。</p>
    </td>
    <td valign="top">
      <img src="docs/assets/screenshots/zh-CN/tags.webp" alt="标签平铺成一面墙，点开一个查看它的文章">
      <p><b>标签。</b>平铺成一面墙，带着篇数；点开一个，就能看到它的文章并修改它。</p>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <img src="docs/assets/screenshots/zh-CN/deploy.webp" alt="部署页：一次推送从保存到部署的进度，旁边是上线前检查">
      <p><b>部署。</b>推送到 Git 或导出 zip，看着改动从保存走到部署，上线前检查站点地址、内容和 Kite 版本。</p>
    </td>
    <td valign="top">
      <img src="docs/assets/screenshots/zh-CN/apps.webp" alt="应用中心，列出带截图的主题">
      <p><b>应用中心。</b>从签过名的索引按名字安装、更新主题和插件，<code>kite.lock</code> 记下每一个的来源。</p>
    </td>
  </tr>
</table>

## 工作方式

<p align="center">
  <img src="docs/assets/workflow.svg" width="100%" alt="一篇 Markdown 文章经过 kite 产生三种输出：kite build 把静态 HTML 写入 public/，kite run 在 localhost:1717 提供站点和后台，kite publish 通过 Git 提交并推送">
</p>

Markdown 文件是唯一的真相源。后台直接编辑这些文件，Kite 在 `.kite/` 下维护的索引只是缓存：删掉、重建，得到的数据完全一样。同一份文件，用 `kite build` 生成静态页面，用 `kite run` 运行站点，用 `kite publish` 提交到 Git。

- **导出静态页面**：在后台「部署」里把网站导出成 zip，上传到任何地方；命令行里 `kite build` 会把同样的文件写到 `public/`。
- **通过 Git 部署**：在后台用一个只限一个空仓库的 token 连接 GitHub，Kite 会把站点推送上去、写好工作流并开启 Pages。之后每次发布都会提交并推送，站点自动上线。
- **在服务器上运行**：在自己的机器上提供站点和后台；域名、HTTPS 和 Docker 见[部署说明](docs/reference.zh-CN.md#部署)。

## 主题和插件

| | 名字 | 做什么 |
|---|---|---|
| 主题 | [风标 Vane](https://github.com/kite-plus/theme-vane) | 文档站：首页、按顺序排列的文档树、新闻和搜索 |
| 主题 | [年鉴 Almanac](https://github.com/kite-plus/theme-almanac) | 个人站：杂志式刊头下面是一列卡片，另有项目、书影等书架 |
| 插件 | [评论 Comments](https://github.com/kite-plus/plugin-comments) | 每篇文章下面的评论区，支持 Giscus、Waline 和 Twikoo |
| 插件 | [搜索 Search](https://github.com/kite-plus/plugin-search) | 在读者的浏览器里搜索，不用运行任何服务 |
| 插件 | [公式 Math](https://github.com/kite-plus/plugin-math) | 用普通的 Markdown 写 TeX 公式和 Mermaid 图表 |
| 插件 | [统计 Analytics](https://github.com/kite-plus/plugin-analytics) | 用 Umami、Plausible、Google Analytics 或百度统计记录访问 |

在后台的应用中心里安装，或者在终端里按名字安装：`kite theme add vane`、`kite plugin add search`。更多主题和插件见 [awesome](https://github.com/kite-plus/awesome)；[自己写主题](docs/reference.zh-CN.md#主题)就是按冻结的契约 `kite/v1` 写 Go 模板。

## 路线图

- **已完成**：静态构建、实时预览服务、浏览器后台和 Git 发布（M0–M4）；WebAssembly 插件（M8）；冻结的主题契约 `kite/v1`（M5）；带签名索引的应用中心；用 `kite.lock` 和 `kitew` 固定构建版本（M6 的一部分）；连接 GitHub；以及 0.1.12 起的新版本提醒。
- **接下来**：跳过没有变化的部分的增量构建（M6 剩下的部分），以及基于 SQLite 的动态模式（M7）。

完整的里程碑列表见[详细使用说明](docs/reference.zh-CN.md#路线图)，逐项进度见[路线图与实现现状](docs/design/roadmap.md)。Kite 还年轻：0.1 的各个版本之间仍可能有变化，每次的发布说明都会写明如何升级。

## 参与贡献

- **反馈问题或提出想法**：[提交 Issue](https://github.com/kite-plus/kite/issues)，写明版本、系统和复现步骤。
- **提交改动**：先阅读[参与贡献说明](docs/reference.zh-CN.md#参与贡献)，提交 PR 前运行 `make check`。与[设计文档](docs/design/)冲突的改动，先改文档，再改代码。

## 许可证

Kite 以 [Apache License 2.0](LICENSE) 发布。
