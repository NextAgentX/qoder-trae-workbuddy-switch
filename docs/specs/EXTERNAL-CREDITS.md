# 第三方积分来源

> 状态：现行 · 2026-12-01 · 三家余额查询、OpenAI / Anthropic / Responses 本机网关及五入口共享 UI 规范已实现；豆包图片/视频/音乐生成接口已接入；**三家登录方式已补齐**（网页登录授权 / 从本机导入 / 导入备份文件，见「登录方式」）

## 目标与边界

豆包、Loomy、商汤小浣熊各有独立平台路由和「概览 / 账号 / 用量 / 网关 / 设置」入口。页面复用应用统一的页头、`StatTiles`、账号空态与弹窗、用量 `Tabs`、`SettingsGroup` / `SettingsFieldRow` 及卡片布局。余额保留各服务自己的单位，不进入 WorkBuddy 积分统计。余额查询仅读取余额，不执行签到、登录或其他会改变账户状态的动作。

## 本机直接代理

三家消费账号使用独立的本机监听端口：豆包 `57896`、Loomy `57897`、小浣熊 `57898`，仅绑定 `127.0.0.1`。各自的 API Key 保存在应用私有目录的 `external_gateway_{provider}.key`。支持 `/v1/models`、`/v1/chat/completions`、Anthropic `/v1/messages`、OpenAI Responses `/v1/responses` 和网关账本 `/v1/usage`；豆包另支持 `/v1/images/generations`、`/v1/video/generations`、`/v1/audio/generations`。应用的用量页面通过宿主 API 读取请求账本，避免直接从 WebView 跨源访问本机网关。认证支持 `Bearer <API Key>` 和 `x-api-key`。启动前必须先添加该 provider 的账号；请求只从对应 provider 的账号池轮询。

Loomy 通过消费客户端使用的 OpenAI 兼容模型服务转发；小浣熊使用 `/api/web/llm/v2` 消费模型服务，并以实际 `model_catalog` 构建模型目录。豆包使用 DoubaoWork 私有 `/chat/completion` SSE 协议转成 OpenAI 聊天响应，模型映射对齐 Doubao2API 的开源注册表。Anthropic 与 Responses 请求使用本仓协议转换器转成 Chat Completions，再将上游 SSE 转回对应协议；三家流式文本响应均边收边转换。豆包支持 base64 data URL 和远程 HTTPS 图片输入，并通过 DoubaoWork 上传接口转成附件。远程图片只接受解析到公网 IP 的 HTTPS 域名，不跟随重定向，固定 DNS 解析地址避免重绑定，限制 PNG/JPEG/WebP 且最大 8 MiB；音频输入和工具调用暂不支持。媒体生成提供 `/v1/images/generations`（模型 `doubao-image`，每次一张）、`/v1/video/generations`（模型 `doubao-video`，同步等待上游异步任务完成）和 `/v1/audio/generations`（模型 `doubao-music`，生成音乐）。图片比例支持 `1:1`、`16:9`、`9:16`、`4:3`、`3:4`。图片、视频和音乐生成协议参考 Doubao2API 的 Apache-2.0 公开客户端流程，未复制其实现代码；生成能力仍基于豆包非官方消费客户端私有接口，可能随上游版本变化。

请求仅在选中的账号返回错误状态或连接失败、且响应尚未开始时，按同一 provider 的账号池顺序重试；已开始发送的流绝不跨账号重放，以免重复消费。网关请求账本单独保存最近 500 条记录，记录 provider、协议、模型、HTTP 状态、完成时间及上游实际回报的 input/output tokens。上游未报告 token 用量时字段为空；该账本不代表平台扣点账单。它不接入现有 WorkBuddy / Trae / Qoder 网关账本。余额页仍另外呈现余额和本机采样差值，不把差值当作请求消费。

## 登录方式

三家平台在账号页「添加账号」抽屉里提供**三种方式**（与 WorkBuddy / Trae / Qoder
同名同义）：**网页登录授权**、**从本机导入**、**导入备份文件**。三种方式的**底层形态
完全不同**，不要试图用一条流程统一：

| 平台 | 网页登录授权 | 从本机导入 | 导入备份文件 |
|:---|:---|:---|:---|
| 豆包 | 应用内浏览器登录网页版 → 收割 Cookie | 桌面客户端 cookie 库（只读） | ✅ |
| Loomy | 手机号 + 短信验证码（账号平面） | 桌面客户端登录态（v1 `auth-session.json` / v2 加密缓存，只读） | ✅ |
| 商汤小浣熊 | 官方 browser-authorize + 本机 loopback 回调 | 桌面客户端登录态（走授权页） | ✅ |

### 豆包：网页登录取 Cookie（**没有第三方 OAuth**）

豆包**确实**有官方 OAuth（`accounts.doubao.com/open-apis/authen/v1/authorize`），
但那是**开放平台 OpenAPI 体系**（需 ISV 资质、建应用、后台配 `redirect_uri`），
换到的 `user_access_token` 与 `www.doubao.com/alice/*` 的鉴权域**不同**——
没有任何来源显示它能直接调网页端额度接口。

而网页端登录态是**passport cookie jar**（`sessionid` / `sessionid_ss` / `sid_guard` /
`passport_auth_status` 等），本仓的余额端点
`POST /alice/ug/campaign/v3/detail/` 就是吃 `Cookie` 头的。

⇒ 豆包的「OAuth 授权」= **在应用内浏览器里登录网页版 → 收割 Cookie**。

- 登录发生在**应用内窗口**（`external_login_webview`），用户不跳出应用；
  窗口**每次登录新建**（cookie store 是进程级共享的，复用窗口会让「登 B 顶掉 A」）；
  Windows 每窗口一份 WebView2 数据目录，其它平台用 `incognito`。
- 收割**只保留白名单 cookie**：身份类（`sessionid` / `sessionid_ss` / `sid_guard` /
  `sid_tt` / `uid_tt` / `passport_auth_status` / `passport_csrf_token`）+
  **设备指纹类**（`ttwid` / `msToken` / `s_v_web_id` / `odin_tt`）。
  设备类**必须一起带上**：社区实测缺 `ttwid` 时豆包风控会拒。
- 关窗前**先收割再销毁**（`cookies()` 在 Windows 上于同步上下文会死锁，
  必须 async + `spawn_blocking`）；凭据**不经过前端**。

### 豆包：从本机客户端导入（Chromium `v10` + DPAPI）

客户端运行时 cookie 库被**独占锁定** ⇒ 先**复制**到临时文件再读（只读复制，
不碰原库），文件位置两代布局都试：`Default/Network/Cookies`（Chromium 113+）
与 `Default/Cookies`。

解密复用本仓已有的通用实现 `vscode_cn_inject::decrypt_electron_safe_storage`
（DPAPI / Keychain / secret-tool 三条平台分支与 `v10` 布局**收敛在一处**）：

- Windows：密钥取自同 profile 根目录 `Local State` → `os_crypt.encrypted_key`
  （`DPAPI` 前缀 + DPAPI 密文）⇒ 32B 密钥；cookie 密文是
  `[前缀 3B "v10"][nonce 12B][AES-256-GCM]`。

★ **Chrome 130+ 的域绑定 cookie**：解密出的明文**不是**原值，而是
`[SHA-256(host_key) 前 32 字节][真正的值]`。不剥掉这 32 字节，拿到的就是一段
二进制前缀 + 值 —— 发给上游会被判为无效凭据，而错误文案完全指不到真因。
剥除判据**可证伪**：前缀**等于** `sha256(host_key)` 前 32 字节才剥；
**不等于**说明是老版 Chromium（明文即原值），原样返回 —— **绝不无条件剥前 32 字节**
（那会把老布局的 cookie 砍掉开头，变成看着像随机串的坏凭据）。

实测（Windows / 豆包客户端 147.0.7727.149）：成功读出 14 枚 cookie
（身份 7 + 设备 4 + CSRF 2 等），余额端点返回 `remaining=1400`。

### Loomy：短信验证码（account 族凭据）

Loomy 有**两族**凭据，不能混：

- **account session**（`account.xfinfr.com` 签发，14 天）：桌面端
  `auth-session.json` 的 `session`，打 `loomyad.xunfei.cn/api/v1`（**本仓在用**）；
- **web session**（`loomy.xunfei.cn` 的 `loomy_web_session` cookie）：打
  `loomy.xunfei.cn/web/api/*`，**另一族凭据**。

⇒ Loomy 的「网页登录」必须走**短信验证码**（account 族），不能去收割
`loomy_web_session` —— 那是另一族凭据，拿它打本仓余额端点必然 401。

- 账号平面 `/login/phone/sendMsgCode` → `/login/phone/checkCode`，HMAC-SHA1 九行签名；
  签名凭证**运行时**从客户端 `.env.prod` 解密（`LOOMYENC1:` = scrypt + AES-256-GCM），
  只在内存里用，不内置副本、不落盘、不进日志。
- 发码有 60 秒冷却；会话有效期 14 天（与官方一致，**无 refresh**）。
- **从本机导入按两代客户端布局探测**（只读：不回写、不刷新、不删除客户端文件）：
  - v1：`auth-session.json` 的 `session`；
  - v2（`loomy-desktop-v2` 2.x）：`<userData>/Cache/official-models/session.enc`，
    Electron `safeStorage` 加密（macOS 钥匙串服务 `Loomy Safe Storage`，首次读取需在
    系统弹窗中允许访问）。解密后的 `value.session` 与 `value.baseUrl`
    （必须为 `https://loomyad.xunfei.cn/api/v1`）即本仓使用的模型服务凭据；
    `value.expiresAt` 已过期时拒绝导入并提示先打开客户端刷新。该凭据不会被本仓刷新，
    过期后需在客户端刷新后重新导入。

### 小浣熊：官方 browser-authorize + 本机 loopback

本机回环**随机端口**起一次性接收器，打开官方授权页 `https://xiaohuanxiong.com/authorize`
（`login_source=desktop`、`desktop_callback=loopback`、`redirect` 指向本机
`/auth/callback`、`state` 为 64 位十六进制）。用户在网页里登录并同意后，服务端按
`redirect` 把**一次性** `authorization_code` 投回本机；换码在 Rust 侧完成后
**直接写入账号库——凭据不经过前端**。

接收器规则（缺一不可）：只收 `GET`、`Host` 自等、源地址回环、`Origin` 在场须同名、
`Sec-Fetch-Dest` 在场须 `document`、路径恰为 `/auth/callback` 且 query 键只允许
`code`/`state` 各一次、`state` 常量时间比对、`code` 非空且无控制字符；
回调一次性：收下后接收器立即关闭（端口释放）。换码成功门与官方一致：IAM 型令牌校验
`iss/sub/exp`，非 IAM 型必须带 refresh token，否则拒收（不留到期即死的半对凭据）。
`state`/`code` 绝不出现在响应体、日志或错误文案里。

★ 授权页现在在**应用内浏览器**打开（用户 2026-12-01 的明确要求），失败自动退回
系统浏览器——授权页照常能完成。

### 导入 / 导出备份文件

外部平台的账号与凭据可以导出成 JSON 备份文件（**换机 / 备份**用），
也可以把这份文件再导入回来。

- 文件形状是**带信封的 JSON 对象**（**不是**裸数组——裸数组是三个主平台的形状，
  两者故意不同，互相导入时立刻能被 `kind` 校验挡住）：
  `{ kind: "buddy-switch-external-accounts", formatVersion: 1, appVersion, exportedAt, accounts: [...] }`。
- 每个 account 记录：`provider` / `name` / `credential` / `refreshCredential`。
- ★ 文件**含凭据**（与主平台的 `accounts_export` 同语义：那是「给自己 / 换机」的
  产物，不是「给他人」）。导出对话框顶部有醒目告警；**导出与导入的凭据全程在
  Rust 侧**（桌面端走 `export-to-path`，凭据不经过渲染层）。
- 导入**预览不回显凭据**，只给名称、平台与「是否带凭据」；**不支持的平台**
  如实标出而**不静默丢弃**（丢弃会让用户以为「文件里没有这个账号」）。
- 导入按**同 provider + 同凭据**去重：命中既有账号就**更新名称**（不新增）。
  判据用凭据而**不是** id——文件里的 id 是导出那台机器的本地 id，换机后毫无意义；
  用 id 去重会让「换机导入」凭空多出 N 个副本。

账号经上述入口添加，凭据保存在本机 `~/.buddy-switch/external_credit_accounts.json`，
使用核心配置模块的私有目录与原子写入。读取列表接口不会返回凭据。单账号失败时保留
最后一次成功余额并显示错误，不把失败伪装成 0。

用量页在上游余额刷新成功时记录本机余额快照（保存在浏览器本地存储，按平台和账号隔离）。快照差值只表示两次采样之间的余额变化，不代表上游逐笔消费，也不推算历史消耗。设置页可为每个平台独立配置余额自动刷新间隔与低余额提示阈值，阈值为 0 时关闭提醒。

## 数据来源

| 服务 | 凭据 | 余额接口 / 字段 |
|:--|:--|:--|
| 豆包 | 网页 Cookie | `POST www.doubao.com/alice/ug/campaign/v3/detail/` 的 `data.progress.total_amount` |
| Loomy | Web session token | `GET loomyad.xunfei.cn/api/v1/points/records` 的 `availableBalance`；缺失时按 `balance + dailyBalance` 计算 |
| 商汤小浣熊 | `xhx_token`（或包含该 Cookie 的整段 Cookie） | `GET xiaohuanxiong.com/api/web/points/v1/balance` 的 `available_points` |

小浣熊兼容旧版 `raccoon_refresh_token` Cookie：需要时调用同站 `/api/web/auth/v1/refresh`，并保存轮换后的 refresh token。新式 `xhx_token` 作为 Bearer 直接查询；不需要也不应强制用户提供 refresh token。

## 安全与失败处理

- 余额和模型上游仅访问代码中固定的 HTTPS 地址。为图片识别下载用户提交的 HTTPS URL 时，不发送账号凭据、不跟随重定向，只连接经校验并固定的公网 DNS 地址，限制图片类型和大小。
- Cookie 与 token 不放入查询响应、错误文本或日志。请求设有 15 秒超时。
- 401/403 和服务端业务错误显示重新登录或上游错误提示；余额字段缺失时不覆盖最近一次成功值。
- 查询余额不会调用每日签到，也不会自动执行积分领取。

## ZCode Start Plan

Issue #219 另提到「如果可以」自动领取 ZCode Start Plan。本应用没有 ZCode 官方登录态或受支持的领取 API。公开客户端流程要求先完成安全验证，再以 OAuth JWT、设备标识和验证参数请求领取；相关 issue 仍报告验证失败。部分开源代理尝试复刻无感验证码流程，但这不是 ZCode 官方支持的无交互接口，本应用不自动求解或伪造验证参数，也不直接复放领取请求。此可选项目前不实现；如果 ZCode 提供官方授权桥接或用户主动发起的受支持集成，再评估接入。

## 参考实现

- [AIcivilization/dsh-checkin-all](https://github.com/AIcivilization/dsh-checkin-all)：豆包凭据与小浣熊旧版 token/签到协议参考（MIT）。本功能只实现余额读取，不复制签到行为。
- [Patrick130306/loomy2api](https://github.com/Patrick130306/loomy2api)：Loomy session、积分字段与可用余额计算参考。只参考协议，不复制实现代码。
- [wicm84266964/Buddy2api](https://github.com/wicm84266964/Buddy2api)：消费级客户端登录态、Loomy / 小浣熊通道及网关管理参考。
- [7Crimson7/Agent2API](https://github.com/7Crimson7/Agent2API)：Loomy / 小浣熊的模型请求、模型清单、余额与请求报表参考。其 README 标注接口来自非官方客户端通信观察，可能随上游变化。
- [2951461586/Doubao2API](https://github.com/2951461586/Doubao2API)：豆包积分/历史与兼容网关端点参考（Apache-2.0）。
- [wangchuxiaoji-oss/doubao2api](https://github.com/wangchuxiaoji-oss/doubao2api)：豆包图片上传、附件和图片生成的客户端协议参考（Apache-2.0）；其 README 说明豆包客户端不支持原生工具调用。
- [zai-org/ZCode](https://github.com/zai-org/ZCode)：官方 Start Plan 客户端运行时与授权流程依据。
