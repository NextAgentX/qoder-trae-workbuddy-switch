<p align="center">
  <img src="public/icon-transparent.png" alt="Buddy Switch 图标" width="120" />
</p>

<h1 align="center">Buddy Switch</h1>

<p align="center">
  <b>20 个 Agent 插件的本地工作台 · 账号 / 额度 / 会话 / 网关 / 路由 / 扩展</b><br />
  把「用哪个 Agent、登的是哪个号、额度还剩多少」收进一个本地面板
</p>

<p align="center">
  <img alt="平台" src="https://img.shields.io/badge/%E5%B9%B3%E5%8F%B0-macOS%20%7C%20Windows%20%7C%20Linux-2ea043" />
  <a href="https://github.com/NextAgentX/qoder-trae-workbuddy-switch/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/NextAgentX/qoder-trae-workbuddy-switch?label=%E6%9C%80%E6%96%B0%E7%89%88%E6%9C%AC" /></a>
  <a href="./LICENSE"><img alt="许可" src="https://img.shields.io/badge/%E8%AE%B8%E5%8F%AF-PolyForm%20Noncommercial-4c8bf5" /></a>
  <a href="https://github.com/NextAgentX/qoder-trae-workbuddy-switch/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/NextAgentX/qoder-trae-workbuddy-switch?style=social" /></a>
</p>

<p align="center">
  <strong>简体中文</strong> ·
  <a href="README.en.md">English</a>
</p>

一个**本地运行**的多 Agent 工作台：把 **20 个 Agent 插件**——6 个账号型（WorkBuddy / Trae / Qoder / 豆包 / Loomy / 小浣熊）与 14 个接入型（Claude Code / Codex / Gemini 等）——的账号、额度、会话、网关、供应商、路由、配置与扩展收在一处。所有数据只放在你自己的机器上。

|  |  |
| --- | --- |
| 🪪 **20 个 Agent 插件，一屏管完** | 6 个账号型 Agent 各有独立账号库与 2API 端口；14 个接入型 Agent 贡献绑定与用量。扩展页可逐个开关，全站联动 |
| ✅ **该做的事自己冒出来** | 概览把「临期积分 / 需重新登录 / 今日未签到 / 配置漂移 / 待授权插件」按影响 × 紧急度排进行动收件箱，每条带 Agent 徽标，点一下直达处理 |
| 🔀 **一个网关管供给与路由** | 统一网关 `127.0.0.1:57892`：76 条内置供应商预设 + 自定义端点、命名空间模型、密钥 / 模型目录 / 账号池 / 请求日志与决策解释；规则、中间件与 What-if 仿真在「路由」页 |
| 🧩 **配置与扩展不止账号** | MCP 服务器（17 客户端矩阵）、Skills（主副本 + 多仓库发现）、插件（7 客户端 CLI）、项目配置 `.buddy/profile.json`，以及 14 个 Agent 的绑定 / 漂移 / 回滚 |

> **定位与使用边界**
>
> 本项目是作者**个人自用与学习**的产物——为解决自己多账号、多 Agent 切换的麻烦而写。**欢迎参考、fork 与改进，但不承诺维护**：不提供商业支持、SLA 或特定客户端版本的兼容性承诺。
>
> 许可为 **PolyForm Noncommercial 1.0.0**：**仅允许个人非商业使用，禁止任何形式的商业使用**（含企业内部商业项目、SaaS / 托管服务、售卖与捆绑分发）。商业使用须事先取得作者书面授权。

> ⚠️ **非官方 · 非商业**：与 WorkBuddy、CodeBuddy、Trae、Qoder、豆包、Loomy、小浣熊等及其权利人不存在隶属、授权、赞助或背书关系；**不得商用**。它会读写本机客户端的认证与配置文件、按你的配置自动发起请求，并可通过本地端口转发额度。使用前请读完 **[免责声明](docs/policies/DISCLAIMER.md)**。

## 界面预览

<table>
  <thead>
    <tr><th>概览（浅色）</th><th>概览（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/overview-light.png" alt="概览页（浅色）" /></td>
      <td><img src="docs/images/v4/overview-dark.png" alt="概览页（深色）" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>账号（浅色）</th><th>账号（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/accounts-light.png" alt="账号页（浅色）" /></td>
      <td><img src="docs/images/v4/accounts-dark.png" alt="账号页（深色）" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>额度（浅色）</th><th>额度（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/quota-light.png" alt="额度页（浅色）" /></td>
      <td><img src="docs/images/v4/quota-dark.png" alt="额度页（深色）" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>网关（浅色）</th><th>网关（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/gateway-light.png" alt="网关页（浅色）" /></td>
      <td><img src="docs/images/v4/gateway-dark.png" alt="网关页（深色）" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>扩展（浅色）</th><th>扩展（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/plugins-light.png" alt="扩展页（浅色）" /></td>
      <td><img src="docs/images/v4/plugins-dark.png" alt="扩展页（深色）" /></td>
    </tr>
  </tbody>
</table>

<details>
<summary><b>更多截图（会话 / 配置与接入 / 供应商 / Agent 绑定 / 路由 / 自动化 / 隐私与安全 / 设置）</b></summary>

<table>
  <thead>
    <tr><th>会话（浅色）</th><th>会话（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/sessions-light.png" alt="会话页（浅色）" /></td>
      <td><img src="docs/images/v4/sessions-dark.png" alt="会话页（深色）" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>配置与接入（浅色）</th><th>配置与接入（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/config-light.png" alt="配置与接入页（浅色）" /></td>
      <td><img src="docs/images/v4/config-dark.png" alt="配置与接入页（深色）" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>供应商（浅色）</th><th>供应商（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/providers-light.png" alt="供应商页（浅色）" /></td>
      <td><img src="docs/images/v4/providers-dark.png" alt="供应商页（深色）" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Agent 绑定（浅色）</th><th>Agent 绑定（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/agent-binding-light.png" alt="Agent 绑定页（浅色）" /></td>
      <td><img src="docs/images/v4/agent-binding-dark.png" alt="Agent 绑定页（深色）" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>路由（浅色）</th><th>路由（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/routing-light.png" alt="路由页（浅色）" /></td>
      <td><img src="docs/images/v4/routing-dark.png" alt="路由页（深色）" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>自动化（浅色）</th><th>自动化（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/automation-light.png" alt="自动化页（浅色）" /></td>
      <td><img src="docs/images/v4/automation-dark.png" alt="自动化页（深色）" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>隐私与安全（浅色）</th><th>隐私与安全（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/trust-light.png" alt="隐私与安全页（浅色）" /></td>
      <td><img src="docs/images/v4/trust-dark.png" alt="隐私与安全页（深色）" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>设置（浅色）</th><th>设置（深色）</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/settings-light.png" alt="设置页（浅色）" /></td>
      <td><img src="docs/images/v4/settings-dark.png" alt="设置页（深色）" /></td>
    </tr>
  </tbody>
</table>

</details>

> 图由 `scripts/gen-readme-shots.mjs` 从演示构建（`VITE_DEMO_MODE=1`）自动生成，账号、积分与请求记录均为虚构数据；界面改版后重跑一次即可同步。

## 全景

```mermaid
flowchart TB
    subgraph AG["20 个 Agent 插件"]
        direction LR
        AC["6 个账号型<br/>WorkBuddy · Trae · Qoder<br/>豆包 · Loomy · 小浣熊"]
        CL["14 个接入型<br/>Claude Code · Codex · Gemini …"]
    end
    subgraph CORE["本机核心 · ~/.buddy-switch/"]
        direction LR
        ACC["账号库<br/>凭据 · 回收站 · 凭据健康"]
        AU["自动化<br/>签到 · 保活 · 轮换"]
        QU["五本账<br/>积分 · Token · 会话 · 网关 · 独立"]
        SE["会话<br/>浏览 · 搜索 · 续跑"]
        GW["统一网关<br/>供应商 · 密钥 · 路由"]
        CF["配置中心<br/>MCP · Skills · 插件"]
    end
    subgraph UI["13 个目的地"]
        direction LR
        P1["工作台<br/>概览 · 账号 · 额度 · 会话"]
        P2["连接<br/>网关 · 供应商 · Agent · 路由"]
        P3["配置 / 安全与扩展<br/>配置与接入 · 自动化 · 扩展 · 隐私与安全 · 设置"]
    end
    AC --> ACC
    AC --> GW
    CL --> CF
    CL --> GW
    ACC --- AU --- QU
    ACC --- SE
    GW --- QU
    CF --- UI
    ACC --- UI
```

**三条硬纪律**，贯穿全部功能：数据只落本机、凭据只存本机（系统钥匙串 / 加密落盘）、任何写入前先备份（写失败可回滚）。

## 四种形态

| 形态 | 获取方式 | 说明 |
| --- | --- | --- |
| **桌面 App** | [GitHub Releases](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/releases/latest) 下载安装包 | Tauri 打包，推荐日常使用 |
| **webui** | [Releases 的 CLI 裸二进制](docs/guides/LINUX-WEBUI-FALLBACK.md)或从源码构建（见下） | 与桌面 App 同一份前端产物，走本地 HTTP 通道 |
| **Docker** | 拉预构建镜像 `ghcr.io/nextagentx/buddy-switch`（amd64 / arm64） | 容器内是 **headless 服务端**（webui + API 网关），**不是**桌面切换器；见 [Docker 部署](docs/guides/DOCKER.md) |
| **在线演示** | [GitHub Pages](https://nextagentx.github.io/qoder-trae-workbuddy-switch/) | 只读演示，账号与用量均为虚构数据 |

> Linux 上若桌面「创建密钥」弹窗无响应，可改用 [本机 WebUI 备用方案](docs/guides/LINUX-WEBUI-FALLBACK.md)。
>
> npm 包尚未发布，`npm i -g` 暂时装不到；webui 可直接使用 Releases 提供的 CLI 裸二进制，或按下面步骤从源码构建。
>
> Docker 形态只跑**服务端**：切换客户端登录态、启动客户端、托盘、悬浮窗这些依赖**同机图形客户端**的能力在容器里一律不可用（webui 上会显示为不可用/无数据）。

## 快速开始

**桌面 App**：从 Releases 下载对应平台的安装包。

| 平台 | 安装包 | 安装 |
| --- | --- | --- |
| macOS Apple Silicon（arm64） | `BuddySwitch_<版本>_aarch64.dmg` | 打开 DMG，把 `BuddySwitch.app` 拖进「应用程序」 |
| macOS Intel（x86_64） | `BuddySwitch_<版本>_x86_64.dmg` | 同上 |
| Windows x64 | `BuddySwitch_<版本>_x64-setup.exe` | 运行安装程序 |
| Linux x64 | `BuddySwitch_<版本>_amd64.deb` / `.AppImage` | 装 `.deb`，或给 AppImage 加执行权限后直接运行 |

> **下错了？** Release 资产列表里还有 `buddy-switch-cli-*` 文件，那是 **webui 形态的命令行程序**（裸二进制），**不是安装包**。它的特征是没有扩展名、30 MB 上下，下载后双击打不开（下载过程会丢掉执行位）—— 要用它得先 `chmod +x`，见 [本机 WebUI 备用方案](docs/guides/LINUX-WEBUI-FALLBACK.md)。桌面 App 一定带 `.dmg` / `-setup.exe` / `.deb` / `.AppImage` 扩展名。

**webui（源码构建）**：前端产物在**编译期**被服务端嵌入（`rust-embed`），所以顺序不能反。

```bash
npm install
npm run build                                    # 1) 前端 → dist/
cargo build --release -p buddy-switch-server     # 2) 编译服务端（把 dist/ 嵌进去）
./target/release/buddy-switch                    # 3) 起服务并打开浏览器（默认 127.0.0.1:57890）
```

```bash
buddy-switch              # 起服务 + 打开浏览器
buddy-switch serve        # 只起服务（--port 指定端口）
buddy-switch status       # 终端查看当前账号
buddy-switch version      # 版本号
```

<details>
<summary><b>macOS 提示「已损坏」／「无法验证开发者」／切换时提示无权限</b></summary>

- **提示「BuddySwitch 已损坏，无法打开」**（Gatekeeper 对**已下载但未签名**的应用会给这句，而不是「无法验证开发者」）：
  把应用拖进「应用程序」后执行 `xattr -dr com.apple.quarantine /Applications/BuddySwitch.app`，再正常双击打开。
  这条命令只删「从网络下载」这个标记，不改动应用本身。
- 无法验证开发者：Finder 里按住 Control 点击应用 → 「打开」，或到「系统设置 → 隐私与安全性」→「仍要打开」。
- 切换账号需要写入客户端认证文件：在「系统设置 → 隐私与安全性」的 **App 管理**（或 **完全磁盘访问**）中授权 BuddySwitch，然后重启应用。设置页的「权限检测」可随时验证。
- webui 形态的权限跟随启动服务的终端进程。
- **macOS 反复弹出「允许访问钥匙串」**：客户端（Qoder / CodeBuddy IDE）的 Safe Storage 主密钥存在系统钥匙串里，首次读取必然要一次授权，点「始终允许」即可；同一进程内只会读一次（已缓存，见 issue #104）。
  若每次操作都弹，通常是应用被移动过或重新安装导致签名身份变化 —— 在「钥匙串访问」里把该条目删除后，重开一次客户端与 Buddy Switch，重新授权一次即可。

</details>

## 20 个 Agent 插件

**所有 Agent 都是插件，只是功能集不同**。扩展页 20 张卡统一平铺：前 6 个提供账号与 2API，后 14 个提供接入与用量。每张卡都带功能集徽标（2API / 签到 / 额度 / 配置 / 自动化 / 隐私 / 接入 / 用量）与开关；关闭某个插件后，它的账号、筛选 chips、用量记录与绑定一起隐藏（但不会删除账号、配置、Key 或历史）。

| Agent | 账号作用域 | 2API 端口 | 登录方式 | 签到 |
| --- | --- | --- | --- | :---: |
| **WorkBuddy** | `wb-cn` / `wb-global` | `57891` | 浏览器 OAuth · 粘贴凭据 · 本机导入 | ✅ |
| **Trae** | `trae-cn` / `trae-global` | `57894` | 浏览器 OAuth · 粘贴凭据 · 本机导入 | ✅ |
| **Qoder** | `qoder-cn` / `qoder-global` | `57895` | 设备码授权 · 粘贴凭据 · 本机导入 | ✅ |
| **豆包** | `doubao-cn` | `57896` | 浏览器 OAuth · 粘贴凭据 · 本机导入 | ✅ |
| **Loomy** | `loomy-cn` | `57897` | 短信验证码 · 本机导入 | — |
| **小浣熊** | `raccoon-cn` | `57898` | OAuth 回调 · 粘贴凭据 | — |

6 个账号型 Agent 各有独立账号库与独立账本（WorkBuddy / Trae / Qoder 走平台积分与 Token，豆包 / Loomy / 小浣熊是独立账本）；`wb-*` / `trae-*` / `qoder-*` 两两之间账号库、配置与网关 Key 互不混用。

**14 个接入型 Agent**：Claude Code · Codex · OpenCode · DSH · Kimi · ZCode · CodeBuddy · Gemini · GitHub Copilot · Pi · Grok Build · MiniMax Code · Antigravity · Oh My Pi。它们默认贡献「接入」与「用量」；其中 Kimi / ZCode / Gemini / GitHub Copilot / Pi / MiniMax Code 已接通 2API 上游（MiniMax Code 还支持每日签到），其余为待接线适配位，不会显示成可用。

## 13 个目的地

侧栏按 4 组 + 底部「设置」组织 13 个目的地；页头「?」随时说明这一页是什么、怎么用、边界在哪。

| 分组 | 目的地 | 一句话 |
| --- | --- | --- |
| 工作台 | **概览** | 行动收件箱 + 今日状态卡 + 各 Agent 运行状态 + 快捷操作（每日签到 / 路由仿真 / 诊断包 / 自动化规则 / 命令面板） |
| 工作台 | **账号** | Agent 筛选条、搜索与状态筛选、卡片 / 表格双视图、多选批处理、导入导出、登录、设为当前（存活确认）、回收站（30 天） |
| 工作台 | **额度** | 「额度 / 用量 / 成本」三个 tab；账本覆盖条说明命中了哪几本账、什么没被算进去；五本账各算各的、不相加 |
| 工作台 | **会话** | 本机各 Agent 的会话记录：应用筛选、按时间 / 按项目分组、阅读器、终端续跑、复制恢复命令、正文搜索与批量删除 |
| 连接 | **网关** | 6 项子视图：概览 · 命名空间 · 密钥 · 模型目录 · 账号池 · 请求日志 |
| 连接 | **供应商** | 供给端：API Key / OAuth / 本机模型；76 条内置预设 + 自定义端点；Agent 账号池只读视图 |
| 连接 | **Agent** | 需求端（Agent 绑定）：把本机 Agent 的 Base URL / Key / 模型指向供应商命名空间；已生效 / 已漂移 / 未绑定 |
| 连接 | **路由** | 策略规则 · 中间件管线 · 路由组 · What-if 仿真；草稿经仿真与回放校验后才能应用 |
| 配置 | **配置与接入** | MCP 服务器 · Skills · 插件 · 通用能力（项目配置 / 客户端接入 / 内容库 / 预设包） |
| 配置 | **自动化** | 按 Agent 的定时任务与签到策略；通用能力：自动化规则 / 通知渠道 / 运行历史 |
| 安全与扩展 | **扩展** | Agent 插件 20 张统一卡 + 功能插件；按用途筛选，第三方插件先审权限再授权 |
| 安全与扩展 | **隐私与安全** | 通用能力：隐私遮罩 / 审计 / 诊断包 / 出站监视 / 同步与远程 / 危险操作；Agent 分区：权限与诊断 / 日志 / 存储与缓存 |
| 底部 | **设置** | 外观（浅色 / 深色）、紧凑模式、侧栏折叠、桌面悬浮窗、启动与更新、备份与关于 |

### 额度页的五本账

额度页只分 **额度 / 用量 / 成本** 三个 tab，顶部一条 Agent 筛选（全部 + 20 个 Agent 图标）是三个 tab 共用的唯一「选谁」筛选。账本覆盖条列出当前命中的账本：**WB 积分账本**（积分）、**统一 Token 账本**（Token，仅参考）、**会话用量账本**（USD）、**网关流水账本**（Token / 积分）、**独立账本**（豆包 / Loomy / 小浣熊自己的额度）——五本账由不同数据源产生，**不相加**；空值 ≠ 0（加载中「…」，未采集「—」并写原因）。

## 切换账号是怎么做的

```mermaid
flowchart LR
    A["选中账号"] --> B["备份当前登录态"] --> C["凭据刷新"] --> D["上游 200 存活"] --> E["写入并校验登录态"] --> F["切号已确认"]
    E -->|失败| G["自动还原"]
```

- **当前账号按 Agent 分区**：每个 Agent / 作用域分别维护「当前」，把某账号设为当前只影响它所属的分区。
- **切号前先确认存活**：凭据刷新 → 上游 200 存活 → 登录态生效，三步通过后才提交默认账号；账号卡出现「切号已确认」徽标即表示存活 / 登录态已确认。
- **先备份后写入**：认证文件、Trae 登录态快照、会话覆盖前，都会先留一份可回滚的副本。
- **写后校验**：写入失败自动还原；客户端运行中直接拒写，避免退出时把内存里的旧登录态写回覆盖。
- **删除是软的**：账号先进回收站保留 30 天，按作用域隔离、可随时恢复；永久删除才连带清凭据与快照。
- **凭据健康**：刷新成功与吊销事件写入本机 `credential_health.json`（只存 SHA-256 指纹，不存令牌），并归因「外部吊销 / 复用可疑 / 未知」；账号级可单独「暂停自动任务」。

## 模型额度网关

把账号额度、供应商与接入型 Agent 账号统一暴露成**兼容接口**：OpenAI 兼容（`/v1/models`、`/v1/chat/completions`、`/v1/responses`）+ Anthropic 兼容（`/v1/messages`），都支持 SSE 流式；默认只监听 `127.0.0.1`，Key 必填。

```mermaid
flowchart LR
    C["本机 AI 工具 / CLI"] --> G["统一网关<br/>127.0.0.1:57892"]
    C -.-> W["WorkBuddy 网关 :57891"]
    C -.-> T["Trae 网关 :57894"]
    C -.-> Q["Qoder 网关 :57895"]
    C -.-> E["独立账本 2API<br/>豆包 :57896 · Loomy :57897 · 小浣熊 :57898"]
    G --> S["供给源<br/>供应商命名空间 · 平台账号池<br/>接入型 Agent 账号（57910–57929，一账号一口）"]
```

| 端口 | 用途 |
| --- | --- |
| `57890` | webui 管理面 |
| `57891` / `57894` / `57895` | WorkBuddy / Trae / Qoder 独立网关（兼容旧客户端） |
| `57892` | **统一网关**：跨作用域、跨供应商的一个入口 |
| `57893` | 客户端会话 hook（接收端） |
| `57896` / `57897` / `57898` | 豆包 / Loomy / 小浣熊 独立账本 2API |
| `57910`–`57929` | 接入型 Agent 账号的上游 2API 端口（一账号一口） |

- **Key 前缀同族**：`sk-uni-` · `sk-wb-` · `sk-trae-` · `sk-qoder-`，看一眼前缀就知道该配哪个端口；明文只在创建时返回一次，库里只存 sha256 与前 4 / 后 4 位。
- **Key 三态与配额**：吊销 · 恢复 · 删除（仅已吊销可删）；每把 Key 可设「上限 × 重置周期」（单位二选一：token / 请求数；周期：不重置 / 每日 / 每周 / 自然月），并限定只能落到哪些账号（可按分组整组选取）。超额返回 429 `quota_exceeded`；白名单内一个都不可用时返回 401 `no_credential`，**不回退全池**。
- **命名空间**：模型名写成 `<命名空间>/<模型>`——供应商命名空间来自供应商 id，平台命名空间来自作用域（`wb-cn` / `wb-global` / `trae-cn` / …）。裸模型名一律 400 并列出可用前缀；旧客户端配置里的 `:` 格式请求仍兼容。
- **供应商**：从 **76 条内置预设**挑一个，或自定义 OpenAI / Anthropic 兼容端点；保存后生成 `<id>/` 命名空间。每张卡可测试连接、拉取模型、启停、编辑或删除（删除前列出受影响的 Agent 绑定与 Key）。
- **账号池**：按余额与限流状态挑账号，可排除不可用账号、可做「账号 × 模型」限流探测，恢复后一键复活。
- **路由与可解释**：确定性规则（内置硬约束先于一切规则、按 order 首条命中、零模型调用）+ 中间件管线 + 路由组 + What-if 仿真；请求日志记录每条请求的事实，点「解释」看决策时间线。
- **Agent 绑定（14 个受管目标）**：选供应商与模型后「应用绑定」——写入托管块并生成一把 Agent 专用 Key；配置被外部改动会显示漂移差异，可「重新应用」；写入后下次新会话生效，其它用户配置原样保留。

> 架构与决策：[UNIFIED-GATEWAY-ARCH.md](docs/specs/UNIFIED-GATEWAY-ARCH.md) · [GATEWAY-ALL-SOURCES.md](docs/specs/GATEWAY-ALL-SOURCES.md) · 接入片段：[guides/GATEWAY-CLIENT-INTEGRATION.md](docs/guides/GATEWAY-CLIENT-INTEGRATION.md)

## 自动化

计划任务支持**分钟粒度**时点（如 `09:37`）、多个时点，以及**随机抖动**——让每天的实际触发时刻错开，而不是整点齐发。定时任务失败不重试超过 1 次；每条执行写入运行历史（最近 50 条）与审计。

| 侧 | 任务 |
| --- | --- |
| WorkBuddy（5 类） | 自动签到 · 自动旅行（猫猫）· 活跃地图上报 · Token 保活 · 夜猫子领取 |
| WorkBuddy（循环） | 自动旅行 / 自动轮换（独立后台循环，不是排程表里的一项） |
| Trae（2 类） | 自动签到（默认关，opt-in）· JWT 自动续期（默认开） |
| Qoder（2 类） | 自动签到（默认关，opt-in）· 令牌保活（默认开） |
| 豆包 | 自动签到 |
| MiniMax Code | 每日签到 |

通用能力里的 **自动化规则** 动作白名单只有四种：发送通知、切换默认账号、暂停自动任务、生成诊断包；规则默认关闭。**通知渠道** 全 Agent 共用一份（`notify.json`，默认关闭，不进诊断包）。

<details>
<summary><b>自动轮换策略（WorkBuddy，防积分过期）</b></summary>

后台定时把**后续会话启动**的默认账号设为「最紧迫」的账号（最早到期且仍有剩余积分）。依次判定：有效账号（查询成功、未过期、有剩余积分）→ 紧迫度 → 是否已是目标 → 冷却期 → 活跃保护（最近有对话不切）→ 最低剩余积分过滤 → 防抖动。

**生效边界**：只更新后续会话使用的默认账号，不热切换当前会话——需重新加载会话或重启 CLI。与账号页、自动化页读写同一份后端配置，避免两处漂移。

</details>

## 配置与接入

| 分区 | 做什么 |
| --- | --- |
| **MCP 服务器** | 一份统一 MCP 库（`mcp_center.json`），按 **17 客户端矩阵**写入各自原生配置（JSON / JSONC / TOML / YAML 原位编辑）；未管理条目发现导入、批量连接测试、写失败台账与重试 |
| **Skills** | 主副本（默认 `agent-skills/store`，可迁移到 `~/.agents/skills`）+ copy / symlink 投影到 17 客户端；GitHub / GitLab / Gitea / Forgejo / skills.sh 发现与安装、ZIP 安装、卸载备份（保留最近 20 份）、仓库令牌存系统钥匙串 |
| **插件** | 通过 7 个客户端 CLI（Claude Code / Codex / Grok Build / MiniMax Code / OpenClaw / Pi / Antigravity）管理已安装、发现与市场；CLI 不在 PATH 时明确提示，不做降级读写 |
| **通用能力** | **项目配置**：`.buddy/profile.json` 继承链 + 个人覆写层 `profile.local.json`（可提交 Git，不放密钥）；**客户端接入**：14 个受管目标的 plan / apply / verify / restore、漂移明细与回滚；**内容库** 与 **预设包** |

17 客户端：Claude · Codex · Gemini · Grok Build · OpenCode · Agy · Copilot · Kimi · CodeBuddy · MiniMax Code · Hermes · DSH · WorkBuddy · Pi · Oh My Pi · ZCode · Qoder CLI。

## 扩展

**Agent 插件** 20 个统一平铺、不再分组；**功能插件** 按用途筛选（平台适配 / 客户端接入 / 协议 / 中间件 / 路由引擎 / Wiring / 摘要导出）——内置插件随应用提供，第三方外部插件（sidecar）先审阅权限再授权。

插件治理：平台与插件都走声明式清单（`platforms/<id>/manifest.json`、`plugins/<id>/manifest.json`），权限逐项声明（`readConfig` / `writeConfig` / `switchAccount` / `checkin`）；未信任不执行、哈希钉扎不符拒绝、每次裁决留审计（`plugin_audit.jsonl`）。本阶段不做远程插件市场，插件只来自随仓内置与本机外部目录。详见 [插件与平台清单贡献指南](docs/guides/plugins.md)。

## 隐私与安全

- **隐私遮罩**：`mask` / `warn` / `block` 三种模式，出站前生效；同值同占位（`{{KIND_8位}}`），原值不落盘；另有出站监视查看命中记录。
- **审计**：只记元数据，不落原值；自动化执行、危险操作与插件裁决都会留痕。
- **诊断包**：只写本地文件，从不自动上传；不含账号凭据明文与隐私原值。
- **凭据健康**：按账号记录刷新成功 / 被吊销的时间线并归因，可单账号「暂停自动任务」。
- **危险操作**：重置客户端状态、重置设备标识等不可逆动作集中在这里，需二次确认并写审计。
- **同步与远程**：GitHub 仓库 / 代理配置与同步边界策略（目前仅本地策略配置；多设备同步与远程只读尚未接入 v4，不提供假开关）。
- **Agent 分区**：WorkBuddy / Trae 的权限与诊断、日志、凭据健康，以及 WorkBuddy 的存储与缓存清理。

## 数据与隐私

- 全部数据落在本机 `~/.buddy-switch/`，不上传任何第三方服务；界面偏好只存本地。
- 账号库与快照走静态加密（AES-256-GCM，主密钥 `master.key` 按当前用户收紧权限）；账号库按 Agent 与作用域分开存放。
- 凭据存入系统钥匙串（Windows 凭据管理器 / macOS 钥匙串 / Linux `secret-tool`，不可用时退回仅当前用户可读的本机文件），不进入备份与诊断包。
- **加密备份** `.buddy-backup`：PBKDF2-HMAC-SHA256（600,000 轮）+ AES-256-GCM；导入两阶段（只读预览 → 事务导入）；支持跨机迁移冻结标记。
- 导出备份**默认不含 token**；显式勾选并二次确认后才会写明文，页面同步警告该文件可直接用于登录。
- 网关 Key 只存 sha256 摘要与前缀；仓库不提交本地数据，发布前会扫描 token 模式。
- 运行日志留在本机，且**写盘前脱敏凭据**（token 参数、`Bearer` 值、JWT）；保留 7 天，单文件 4 MiB、每天最多 4 个分片。本机路径照原样保留——那正是让一份反馈可定位的关键。

## 开发

```mermaid
flowchart TB
    FE["src/ · React 19 + Vite<br/>v4 壳层 · 13 个目的地 · src/lib/api 双通道"] --> H["宿主：Tauri commands ｜ HTTP (axum)"]
    H --> CORE["crates/buddy-switch-core<br/>账号 · 认证 · 供应商 · 配置中心 · Agent 绑定 · 会话"]
    H --> GW["crates/buddy-switch-gateway<br/>WB / Trae / Qoder / 统一网关 / 供给源"]
    CORE --> DATA[("~/.buddy-switch/")]
    GW --> DATA
```

```bash
npm install
npm run tauri dev     # 桌面端开发
npm run dev:demo      # 纯前端演示模式
npm run build         # 类型检查 + 契约 / 作用域 / 平台 / 原型门禁 + 单测 + vite 构建
npm run check:api     # 只校验前端 API 契约
npm run test:unit     # vitest 全量单测
```

```
crates/
  buddy-switch-core/     # 账号、认证、供应商、配置中心、Agent 绑定、自动化、会话、加密
  buddy-switch-gateway/  # OpenAI / Anthropic 兼容网关 + 供给源（统一 / WB / Trae / Qoder）
  buddy-switch-server/   # HTTP server + CLI（axum API + rust-embed 内嵌前端）
  buddy-switch-vault/    # SQLCipher 解密通道（仅此 crate 编 SQLCipher）
src-tauri/               # 桌面宿主（Tauri command 薄包装 + 托盘 + 网关宿主）
src/                     # 前端：v4（壳层 / pages / features）、原页面、lib、locales
platforms/               # 6 个账号型 Agent 的平台清单（manifest.json）
plugins/                 # 外部插件目录（只随仓放示例）
npm/                     # npm 包（尚未发布）
```

## 文档

完整索引在 [docs/README.md](docs/README.md) —— 按生命周期分区：指南 / 现行规格 / 只读历史 / 原型。最常翻的几份：

| 文档 | 讲什么 |
| --- | --- |
| [guides/DEVELOPMENT.md](docs/guides/DEVELOPMENT.md) | 环境要求、本地开发、门禁清单、发布流程、目录约定 |
| [guides/DOCKER.md](docs/guides/DOCKER.md) | 容器部署：预构建镜像 / 源码构建、端口与安全、排障 |
| [guides/GATEWAY-CLIENT-INTEGRATION.md](docs/guides/GATEWAY-CLIENT-INTEGRATION.md) | 把 Codex / Claude Code / 其它客户端接到本机网关 |
| [guides/plugins.md](docs/guides/plugins.md) | 按声明式清单接入一个新平台 / 插件 |
| [specs/EXTENSION-GUIDE.md](docs/specs/EXTENSION-GUIDE.md) | 现行架构 + 扩展指南：新增 API 命令 / 页面 / Provider / Agent 插件 |
| [specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md](docs/specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md) | 功能逻辑总览：13 个目的地、模块逻辑与状态模型 |
| [specs/UNIFIED-GATEWAY-ARCH.md](docs/specs/UNIFIED-GATEWAY-ARCH.md) | 统一网关：命名空间模型与多监听兼容 |
| [specs/GATEWAY-ALL-SOURCES.md](docs/specs/GATEWAY-ALL-SOURCES.md) | 四类供给源统一接入：供应商 / 平台账号池 / 外部账本 / 接入型账号 |
| [specs/AT-REST-ENCRYPTION.md](docs/specs/AT-REST-ENCRYPTION.md) | 凭据静态加密与加密备份 |
| [specs/](docs/specs/) / [policies/](docs/policies/) | 现行架构与决策 / 许可与免责声明 |

## 参与贡献

**这个项目的形态就是被贡献推着长出来的**：Qoder、统一网关、随机抖动、多 Agent 插件、多语言 README，都来自 Issue 与 PR。不需要"很懂"才能参与：

| 你可以做的事 | 起点 |
| --- | --- |
| 🐞 **报 Bug**（附版本 + 日志截图） | [新建 Issue](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/new) |
| 🧩 **接新平台 / 插件** | 新增 `platforms/<id>/manifest.json`（或 `plugins/<id>/manifest.json`）+ 一个适配器文件，见 [插件与平台清单贡献指南](docs/guides/plugins.md) |
| 🌍 **修翻译 / 补语言** | 界面文案在 `src/locales/domains/*.zh.ts` ↔ `*.en.ts` 一一对应；README 中英两版也欢迎校订 |
| 📸 **更新截图** | `node scripts/gen-readme-shots.mjs` 一条命令重拍 13 页浅 / 深色图（见文件头注释） |
| 🧪 **补测试** | 仓里大量护栏测试都是贡献者补的；先读 `docs/guides/DEVELOPMENT.md` 的门禁清单 |

完整指引（能做什么、PR 自检清单、代码约定）见 **[CONTRIBUTING.md](CONTRIBUTING.md)**（[English](CONTRIBUTING.en.md)）。

## 致谢

- [changexbc/workbuddy-switch](https://github.com/changexbc/workbuddy-switch) — 借鉴 WorkBuddy 账号数据格式与多账号切换思路。
- [Sliverkiss/workbuddy2api](https://github.com/Sliverkiss/workbuddy2api) — 借鉴把模型额度封装成 OpenAI 兼容接口的思路。

以上项目各自遵循其自身许可；本项目为独立实现，与它们不存在隶属、合作或背书关系，相关名称与商标归各自权利人所有。

## 相关项目

- **[NextAgentX/omni-game-studio-codex](https://github.com/NextAgentX/omni-game-studio-codex)** — 面向 Codex 的**游戏开发工作室插件**：20 个技能覆盖策划、引擎工程（Cocos / Unity / Godot / Unreal）、美术与音频生产、QA 与发布，另有一条软著申报流水线；配 G1–G5 里程碑与文档门禁，让 Codex 交出「可运行的构建」而不是只有纸面计划。

以上为生态内独立项目，与本项目不存在隶属、合作或背书关系，其许可与使用条件以该项目自身为准。

## 支持这个项目

Buddy Switch 免费、开源，且仅授权个人非商业使用。如果它每天帮你省下几分钟，可以扫码请作者喝杯饮料：

<table>
  <tr>
    <td align="center"><img src="docs/images/donate-wechat.png" alt="微信支付收款码" width="220" /><br /><sub>微信支付</sub></td>
    <td align="center"><img src="docs/images/donate-alipay.jpg" alt="支付宝收款码" width="220" /><br /><sub>支付宝</sub></td>
  </tr>
</table>

也可以走 **[爱发电](https://ifdian.net/a/NextAgentX)**。

不想花钱也完全没问题：**给项目点个 Star** 同样有用——它是作者继续维护下去最大的动力。

> **打赏与功能无关**：所有功能对所有人一致，打赏**不解锁、不影响、也不改变**任何功能或授权。它属自愿赠与，不构成购买、订阅、付费服务、商业授权或技术支持承诺，亦不构成任何对价关系；不因打赏获得优先响应、定制开发或任何额外权益。软件许可与使用条件仍完全以 [LICENSE](./LICENSE) 为准，见[许可](#许可)一节。

## 免责声明

完整条款见 **[docs/policies/DISCLAIMER.md](docs/policies/DISCLAIMER.md)**（[English](docs/policies/DISCLAIMER.en.md)），共 7 条：非官方第三方工具、服务条款与合规自理、数据写入与备份、自动化行为风险、API 网关暴露风险、按「原样」提供、用途限制（不得商用、不得转售或共享额度）。使用即表示已阅读并同意；如不同意，请立即停止使用并卸载。

## 许可

**[PolyForm Noncommercial License 1.0.0](./LICENSE)**：个人非商业使用允许，**商业使用不被授权**。

- 条款全文：[LICENSE](./LICENSE)
- 白话说明与常见问题：[docs/policies/LICENSING.md](docs/policies/LICENSING.md)（[English](docs/policies/LICENSING.en.md)）
- 商业授权请通过本仓库 Issues 联系作者。
- **捐赠与授权无关**：赞助属自愿赠与，不构成付费购买、商业授权或任何服务承诺。
- 本项目为**个人项目**，不提供商业支持、SLA 或维护承诺；Issue 与 PR 会尽力回应，但不保证时限。

## Star 趋势

<a href="https://www.star-history.com/?repos=NextAgentX%2Fqoder-trae-workbuddy-switch&type=date&legend=top-left">

 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=NextAgentX/qoder-trae-workbuddy-switch&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=NextAgentX/qoder-trae-workbuddy-switch&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=NextAgentX/qoder-trae-workbuddy-switch&type=date&legend=top-left" />
 </picture>
</a>