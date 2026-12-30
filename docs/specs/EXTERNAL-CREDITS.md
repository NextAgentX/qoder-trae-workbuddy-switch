# 第三方积分来源

> 状态：现行 · 2026-12-27 · 三家余额查询、OpenAI / Anthropic / Responses 本机网关及五入口共享 UI 规范已实现；豆包图片/视频/音乐生成接口已接入；三家登录方式已补齐（网页登录授权 / 从本机导入 / 导入备份文件，见「登录方式」）；**豆包 / Loomy / 小浣熊每日签到、账号治理状态机、网关选号降级、账号卡片同构与详情、独立网关分区与统一网关 `doubao` 命名空间（含 token 配额回写）已接入**；**2026-12-15 完成五页与 WorkBuddy 的 1:1 视觉/交互对齐，并补齐账号回收站（软删除 / 恢复 / 30 天自动清理）**；**2026-12-27 小浣熊账号页接入官方当日积分消耗**；**2026-12-28 小浣熊接入聚合账号页（其他外部平台与全局备份范围不变）**

## 与 WorkBuddy 的 1:1 对齐边界

「1:1」指**同一件事用同一套骨架、同一套文案口径、同一个交互出口**，不是给外部平台伪造 WorkBuddy 独有的数据。对照矩阵：

| 能力 | WorkBuddy | 豆包 / Loomy / 小浣熊 | 结论 |
|:--|:--|:--|:--|
| 概览 | 待办卡 + 四块统计 + 趋势 + 其他作用域 + 能力卡 | 同骨架；待办含未签到 / 低余额 / 账号错误 / 网关错误 | ✅ 等价 |
| 账号页 | `AccountWorkbench` + 卡片/表格 + 排序分组 + 批量条 + 回收站 + 右侧详情 | 同一 `AccountWorkbench`；列按外部字段裁剪（账号 / 状态 / 余额 / 今日剩余 / 签到 / 更新） | ✅ 等价 |
| 账号详情 | `AccountDetailDrawer`（右侧 Sheet） | `ExternalAccountDetailDrawer`（右侧 Sheet，内容按外部字段裁剪） | ✅ 等价 |
| 用量 | 趋势 / 模型 / 会话 / 密钥 / 积分 | 趋势 / 模型 / 请求 / 密钥 / 积分（外部无会话副本能力，用请求账本替代） | ✅ 等价（会话→请求） |
| 网关 | 独立网关 + 统一网关两组类型 | 只有独立网关；外部统一入口由统一网关的 `doubao` 命名空间承担，不在本页重复配置 | ✅ 等价（隐藏类型切换） |
| 设置 | 多分区设置 | 账号 / 签到 / 诊断 / 日志 / 备份五个有真内容的分区 | ✅ 等价（按能力裁剪） |
| 客户端切换 / 程序位 / 会话保留 / 自动轮换 | 有 | 平台无对应 API 或不是同一概念 | ⛔ 不伪造，保持空态或隐藏 |

## 目标与边界

豆包、Loomy、商汤小浣熊各有独立平台路由和「概览 / 账号 / 用量 / 网关 / 设置」入口。页面复用应用统一的页头、`StatTiles`、账号空态与弹窗、用量 `Tabs`、`SettingsGroup` / `SettingsFieldRow` 及卡片布局。余额保留各服务自己的单位，不进入 WorkBuddy 积分统计。余额查询仅读取余额，不执行签到、登录或其他会改变账户状态的动作；每日签到是独立的显式功能，只在用户点击或启用排程后运行（见「每日签到与账号治理」）。

### 聚合账号页边界（2026-12-28）

`/aggregate` 使用独立的 `AGGREGATE_SCOPES = [...CORE_SCOPES, "raccoon-cn"]`（7 个来源），**不改 `CORE_SCOPES`**，因此核心作用域仍为 6 项、全局 `SCOPES` 仍为 10 项，全局备份和其他核心范围逻辑不扩大。豆包、Loomy、MiniMax 仍不进入聚合账号页，也不改变它们独立的账号库、路由或导出格式。

小浣熊的账号读取复用 `getExternalCreditProviderAccounts("raccoon")`，签到与完整历史复用 `getExternalCheckinStatus("raccoon")`，并在分组末尾作为第 7 组参与搜索、持久化筛选、平铺、选择和顶栏计数。账号卡由独立外部账号页与聚合页共用的受控 `ExternalAccountCard` 渲染，详情使用 `ExternalAccountDetailDrawer`，保留余额、今日剩余、今日消耗、签到记录、启停与自动签到语义；不注入备注、自由分组、程序位切换或「建议优先」。核心三平台继续使用原卡片、`AccountDetailDrawer` 和 `aggregate-detail.ts`。

写操作沿用现有外部 API 并在完成后同步重拉账号快照与签到信号：签到重试仅针对可重试状态，批量签到只串行处理启用、今日未签且非 `needs_login` 的小浣熊账号；余额刷新的底层仍是 provider 级刷新，因此整页或批量路径每个 provider 只发一次。删除先确认，撤销按来源分流：小浣熊调用 `restoreExternalCreditAccount("raccoon", id)`，核心账号仍调用 `accountRestore`。导出复用 `ExternalExportAccountsDialog` 并预选目标账号，不与其他平台的凭据文件合并。单组读取失败只显示该组重试态，不影响其余来源。

## 本机直接代理

三家消费账号使用独立的本机监听端口：豆包 `57896`、Loomy `57897`、小浣熊 `57898`，仅绑定 `127.0.0.1`。各自的 API Key 保存在应用私有目录的 `external_gateway_{provider}.key`。支持 `/v1/models`、`/v1/chat/completions`、Anthropic `/v1/messages`、OpenAI Responses `/v1/responses` 和网关账本 `/v1/usage`；豆包另支持 `/v1/images/generations`、`/v1/video/generations`、`/v1/audio/generations`，以及 `POST /v1/probe/chat` 对话连通探针（真实向豆包对话接口发一条最小消息，返回 `ok/kind/message/code/requestId`，与只校验本地 Key / 余额接口的「测试连接」区分）。应用的用量页面通过宿主 API 读取请求账本，避免直接从 WebView 跨源访问本机网关。认证支持 `Bearer <API Key>` 和 `x-api-key`。启动前必须先添加该 provider 的账号；请求只从对应 provider 的账号池轮询。

Loomy 通过消费客户端使用的 OpenAI 兼容模型服务转发；小浣熊使用 `/api/web/llm/v2` 消费模型服务，并以实际 `model_catalog` 构建模型目录。豆包使用 DoubaoWork 私有 `/chat/completion` SSE 协议转成 OpenAI 聊天响应，模型映射对齐 Doubao2API 的开源注册表。Anthropic 与 Responses 请求使用本仓协议转换器转成 Chat Completions，再将上游 SSE 转回对应协议；三家流式文本响应均边收边转换。豆包支持 base64 data URL 和远程 HTTPS 图片输入，并通过 DoubaoWork 上传接口转成附件。远程图片只接受解析到公网 IP 的 HTTPS 域名，不跟随重定向，固定 DNS 解析地址避免重绑定，限制 PNG/JPEG/WebP 且最大 8 MiB；音频输入和工具调用暂不支持。工具调用判据只认**非空** `tools` / `tool_calls`（或 `role: "tool"` 消息）：空数组、`null`、空 `tool_calls` 按纯文本对话处理，不再触发「豆包上游当前不支持工具调用」501。媒体生成提供 `/v1/images/generations`（模型 `doubao-image`，每次一张）、`/v1/video/generations`（模型 `doubao-video`，同步等待上游异步任务完成）和 `/v1/audio/generations`（模型 `doubao-music`，生成音乐）。图片比例支持 `1:1`、`16:9`、`9:16`、`4:3`、`3:4`。图片、视频和音乐生成协议参考 Doubao2API 的 Apache-2.0 公开客户端流程，未复制其实现代码；生成能力仍基于豆包非官方消费客户端私有接口，可能随上游版本变化。

**小浣熊网关转发身份（风控 200109）**：小浣熊 token 由桌面端授权页签发（`login_source=desktop`、IAM 签发），聊天转发必须呈现官方桌面客户端身份；浏览器端逆向的那套（Chrome UA、`x-client-device-id`、`Origin`/`Referer`）配在桌面签发的会话上自相矛盾，会被上游按「非官方客户端」定性，触发 `200109 检测到异常调用行为`。网关发往 `/api/web/llm/v2/chat/completions` 的头对齐官方客户端逆向结果：UA `AsyncOpenAI/Python 2.8.0`、完整 `X-Stainless-*` SDK 指纹、`X-Client-Name: @raccoon/office-desktop`、`X-Client-Platform: desktop-<os>-<arch>`、`X-Client-Version: v1.2.9`、`X-Client-Channel: official`，并每轮携带 `X-RACCOON-Session-ID`（同一段对话稳定，按账号 + 首条用户消息哈希派生）与 `X-RACCOON-Turn-ID`（每轮新生成）；`/model_catalog` 只读目录只带 `Authorization` 与 `Accept`。签到 / 余额等 Web 会话接口仍走 Web 身份（见「每日签到与账号治理」），与聊天链路互不混用。

请求仅在选中的账号返回可重试错误状态（401/403/402/429/5xx）或连接失败、且响应尚未开始时，按同一 provider 的账号池顺序重试；已开始发送的流绝不跨账号重放，以免重复消费。网关请求账本单独保存最近 500 条记录，记录 provider、协议、模型、最终 HTTP 状态、完成时间、上游实际回报的 input/output tokens，以及每次请求实际发生的每次上游尝试 `attempts`（`accountId / accountName / status / latencyMs / outcome / action`）。上游未报告 token 用量时字段为空；该账本不代表平台扣点账单。它不接入现有 WorkBuddy / Trae / Qoder 网关账本。余额页仍另外呈现余额和本机采样差值，不把差值当作请求消费。

**Loomy / 小浣熊切号与错误选择策略**（豆包分支沿用已接入的持久状态机，保持原行为）：
- **持久层拉黑**：收到 401/403 写 `mark_account_failure`（`state=needs_login`），后续选号由 `gateway_account_routable` 直接跳过，需重新登录或验证恢复；`ready` 恢复只在请求成功且该账号此前带非干净状态时调用 `mark_account_success`。
- **内存冷却**（存在网关进程内 `StateData.cooldowns`，不写持久 `state` 字段，重启后清空）：
  - 429 限流：15s 起步指数退避（15/30/60/120s 封顶，单次进程内连续失败次数计数），不用豆包的 5 分钟持久 `rate_limited`，避免把讯飞算力池秒级波动的繁忙误判成长期限流；
  - 402 额度不足：冷却 2 小时（原地重试不会恢复），避免已耗尽额度的账号每次请求都被白试一遍；
  - 5xx 与网络连接失败：内存冷却 10s。
- **池空兜底**：若持久可路由账号全部处于内存冷却中，仍放行这批账号再试（只跳过持久拉黑/停用的账号），绝不因短冷却返回 503 `account_unavailable` 掐死请求。
- **429 原号退避重试**：某账号返回 429 时，先在原账号上退避 800ms 原地重试 1 次（成功率可叠加）；仍 429 才进入内存冷却并切下一个账号。401/402/403 不做原号重试。
- **换号软预算**：单请求换号循环总预算 25s，超时即停止继续换号并返回当前已收集的最佳错误。
- **全失败最佳错误优先**：所有尝试均失败时，按 `429(优先) < 5xx/网络连接失败 < 402 < 401/403` 的优先级选择最终透传给客户端的错误，不再无条件返回最后一个账号的错误——避免 4 个繁忙账号之外偶发碰到一个没额度的 402 账号，就把真实原因「模型繁忙」掩盖成「额度不足」。选中的错误响应体与 `Content-Type` 原样透传，并附上 `x-buddy-attempts` 响应头（纯 ASCII 紧凑摘要：`status/outcome/latencyMs`）；账本 `error` 字段同时附脱敏后的尝试链摘要（如 `Loomy 166:429 → Loomy 186:402`）。前端「请求日志」表格在状态单元格下方显示紧凑尝试链（多次尝试时如 `尝试 2 次：402→200`，悬停显示逐账号明细），账本仍一次请求只记一条，不改变请求数与成功率统计口径。
- **运行时日志**：每次换号/重试/成功/超时在 `~/.buddy-switch/logs/runtime-YYYY-MM-DD.log` 写 `[external-gateway]` 行，包含 `provider / attempt 序号 / account 短 id 与掩码名 / status / kind / latency_ms / action / 脱敏 msg`，绝不输出 token。

## 网关页面与统一入口

独立网关页面与 WorkBuddy / Trae / Qoder 共用 `GatewayShell`，但**只渲染独立网关**一个类型（`showTypes={false}`）：外部平台没有「统一网关」这一层配置；跨平台统一入口在统一网关页配置，目前外部账号池只有 `doubao` 命名空间（Loomy / 小浣熊尚未接入统一网关）。分区为概览、密钥、模型、账号池、请求日志（没有「请求代理」，因为该能力只覆盖 WorkBuddy 网关端口）。概览按 WorkBuddy 的三张卡组织：网关状态（启停 / 地址 / 端口 / 最近错误）、接入地址（endpoint + Key + 账号池/模型/请求记录三条深链）、接入指引（curl 示例，豆包另含图片/视频/音乐示例）。

- **密钥**：外部网关是「一个平台一把本机 Key」的单 Key 模型，页面提供复制与轮换。轮换会立即写新 Key；监听中的网关会用新 Key 自动重启，避免「界面显示新 Key、实际仍认旧 Key」。旧 Key 失效后，客户端需要更新配置。
- **账号池**：只读展示，账号启停 / 验证统一在「账号」页完成，避免两处各写一套治理逻辑。池内可用性与网关选号同源（`gateway_account_routable`）。
- **请求日志**：读 `external_gateway_usage` 账本，与用量页同源。

豆包同时以 `doubao` 命名空间接入**统一网关**：模型名使用 `doubao/<model>`，请求经统一 Key 鉴权、命名空间启用与授权校验后，转发到豆包自己的本机网关（不复制选号 / 签名 / SSE 解析）。统一 Key 的账号白名单会以内部请求头传给豆包网关，在选号阶段硬过滤（不在名单内的账号不会被使用，也不会回退全池）。该命名空间 `default_on = false` —— 外部平台有自己的端口和开关，不能因为升级就悄悄进入所有存量用户的统一入口。统一入口会检查请求数配额；响应里的 `usage`（OpenAI `total_tokens`、Anthropic `input_tokens + output_tokens`、Responses 同名字段）会回写统一 Key 的 token 配额，流式在 SSE 结束时结算，不缓冲转发字节。

## 小浣熊账号调用机制

小浣熊网关支持两种机制，配置保存在本机并在运行中热生效：

- **逐请求轮询（默认）**：沿用原有行为，每次请求从当前可路由账号池的下一个位置开始。
- **会话切换（`session_switch`）**：同一会话复用账号，新会话才推进轮询游标。优先读取显式会话 ID；缺少 ID 时使用转换后 Chat 消息的内容指纹；完全无法识别时退回逐请求轮询。

会话绑定只保存在进程内，最多 1024 条，超限淘汰最久未使用项，网关重启后重新分配。绑定账号被白名单排除、删除、停用、登录失效、待验证或处于限流冷却时，从剩余可用账号继续；请求失败后的换号不推进新会话游标，成功响应会更新绑定。统一网关转发三个会话 ID 请求头，供小浣熊识别会话。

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
与 `Default/Cookies`。macOS 客户端（实测 2.40.x）的 Chromium profile 根目录就是
`~/Library/Application Support/Doubao` 本身（cookie 库直接在其 `Default/` 下，
不再套一层 `User Data`）；探测列表同时保留 `Doubao/User Data` 与
`Doubao Desktop` 新旧路径，按 cookie 库 mtime 选最近写入的一份。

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

### 账号显示名：豆包读真实用户名

豆包账号卡片的标题不再写死「豆包（本机客户端）/（网页登录）」，而是上游当前登录
账号的用户名（如 `Jack`）：

- **来源**：`GET https://www.doubao.com/chat/` 的 SSR 首屏里
  `window._ROUTER_DATA` → `loaderData.chat_layout.chat_layout.accountInfo.data`
  → 优先 `name`，回落 `screen_name`。单独的 user-info 接口（passport / alice /
  samantha）对本应用无权限，不要绕回去用。
- **写入时机**：本机导入（`import_verified`）、网页登录收割（`harvest_and_store`）、
  以及刷新（`refresh_provider`，给存量账号回填）。同步入口 `import()` 仍写占位名，
  由下一次刷新回填。
- **只替换占位名**：自动回填仅当名字恰好是 `豆包（本机客户端）` / `豆包（网页登录）`
  时改名，用户自己改过的名字不会被自动覆盖（重新导入时按上游用户名写入，与旧版
  导入会写回占位名是同一行为）。
- **失败即回落**：读不到用户名（未登录 / 网络 / SSR 结构变化）保持占位名，不阻断
  导入与刷新。
- **前端补一次**：账号页首次加载若看到占位名，会静默触发一次豆包来源刷新（每会话
  最多一次），让老账号无需手动点刷新也换成用户名。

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

### 小浣熊：从本机客户端导入（box-agent `auth.json`）

「从客户端导入」不再误走网页登录链路，而是**只读**本机 `@raccoon/office-desktop`
同步给内置 box-agent 运行时的登录态（实现：`external_raccoon_import`，对齐豆包 #273
的「落库前先验证」纪律）：

- **位置**：`BOX_AGENT_CONFIG_DIR` → `BOX_AGENT_HOME/config` →
  `~/.box-agent/config` → `~/.office-raccoon/agent/config`（Windows 实测；非 Windows
  另探 `office-raccoon`），取第一个存在的 `auth.json`。键名兼容
  `access_token` / `token` / `auth_token`（与客户端 `boxAgentAuthFile.js` 的
  `AUTH_FILE_KEYS` 一致）。
- **校验门与换码同规**：IAM 型令牌（`iss` 以 `/iam` 结尾）校验 `iss/sub/exp`；
  非 IAM 型必须带 `refresh_token`，否则是到期即死的半对凭据，拒收。IAM 型客户端
  实测**不落** refresh_token——续期靠客户端自身，本工具只读当前这一枚。
- **验证后入库**：`probe_raccoon_credential` 真打一次余额端点。被明确判失效 ⇒
  不落库并给出可操作原因；网络抖动 ⇒ 落库但带回 warning。按凭据 upsert，客户端
  换账号后重新导入即得新账号，天然支持多账号池。
- **三条纪律**（同 Loomy 导入）：永不写入客户端文件；错误/日志绝不打印令牌；
  「没装客户端 / 未登录」返回 `imported:false` + 候选路径清单，不是错误。
- **用户资料显示名**：导入验证通过后读取 `GET /api/web/auth/v1/user_info`，优先显示真实昵称；昵称缺失时依次使用脱敏手机号、脱敏邮箱、上游用户 ID，不显示完整联系方式。资料请求失败不阻断导入，暂沿用旧占位名，后续余额刷新重试回填。旧版 `小浣熊（本机客户端）` 和与当前 JWT `sub` 严格对应的 `小浣熊 pu-…` 会自动纠正；重复导入及刷新均不覆盖用户自定义名称。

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
- 导入按**同 provider + 同凭据**去重：命中既有账号就**更新名称**（不新增）；命中**回收站**里的账号则恢复并按「新导入」计数。判据用凭据而**不是** id——文件里的 id 是导出那台机器的本地 id，换机后毫无意义；
  用 id 去重会让「换机导入」凭空多出 N 个副本。

账号经上述入口添加，凭据保存在本机 `~/.buddy-switch/external_credit_accounts.json`，
使用核心配置模块的私有目录与原子写入。读取列表接口不会返回凭据。单账号失败时保留
最后一次成功余额并显示错误，不把失败伪装成 0。

用量页在上游余额刷新成功时记录本机余额快照（保存在浏览器本地存储，按平台和账号隔离）。快照差值只表示两次采样之间的余额变化，不代表上游逐笔消费，也不推算历史消耗。设置页可为每个平台独立配置余额自动刷新间隔与低余额提示阈值，阈值为 0 时关闭提醒。

## 每日签到与账号治理

三个第三方积分来源共用一套签到契约（`external_platform_checkin` 统一分发 `snapshot` / `checkin` / `set_schedule` / `tick`），每平台独立保存排程与签到场次，互不影响。豆包走本机浏览器，Loomy / 小浣熊走官方 HTTP 接口：

**豆包**领取接口要求 `a_bogus` 签名，纯 HTTP 直领会被上游拒绝（参考实现 magpie-doubao-egg 亦已放弃该路径）。本仓因此采用**本机浏览器真实点击**：

- core 的 `external_doubao_checkin` 先校验 Cookie 含非空 `sessionid` / `sessionid_ss`，再用 `/alice/user/launch` 与 `/alice/ug/campaign/*` 查询今日状态；协议已确认签到时直接记 `done`，不做多余点击。
- 未确认时拉起本机 Edge / Chrome（`BUDDY_SWITCH_BROWSER` 可覆盖路径）的无头实例，临时 profile + CDP 注入 Cookie，打开 `https://www.doubao.com/pc/agent-explore`，由页面脚本点击 `[data-reward-code="daily_signin"]` 卡片，让页面 SDK 自己生成签名；回执从页面请求与卡片状态读取。
- 状态机与参考实现对齐：`submitting → claimed → done`；点击成功但回执未确认记 `pending`，3 分钟后自动复查，复查 2 次仍未确认转 `abnormal`；另有 `inactive / ineligible / auth / unavailable / failed / error`。`claim_result` 1/2/3/4 分别映射成功 / 已签到 / 无资格 / 失败；业务码 `710022004` 为需人工验证、`710012001` 为登录失效。

**Loomy / 小浣熊**无需浏览器，由 `external_platform_checkin` 纯 HTTP 领取：

- **小浣熊（两步领取）**：先 `GET https://xiaohuanxiong.com/api/web/office/v3/setting_info` 激活当日 Web 会话并读取 `data.daily_point_claim`（`enabled` / `status` / `claimed`），今日已领或不启用时直接记 `done` / `ineligible`；否则尽力调用 `POST /api/web/auth/v1/devices_current_heartbeat` 延长额度有效期，再 `POST /api/web/desktop/v1/login/points/grant` 领取。`data.granted=true` 记 `claimed`，`false` 或字段缺失但无错误记 `done`（幂等已领）。请求同时携带 `Authorization: Bearer <token>` 与 `Cookie: xhx_token=<token>`，并带 `x-client-platform` / `x-client-version` / 稳定设备 ID 等客户端头（设备 ID 按账号 ID 派生，不落盘）。HTTP 401/403、业务码 `200001` / `200003` 或消息含 `authorization` 判为登录失效：若账号存有 `refresh_credential`，自动调用 `POST /api/web/auth/v1/refresh` 换取新 token，持久化后重试一次；仍失败则记 `auth` 并把账号标为 `needs_login`。
- **Loomy（官方每日积分签到）**：与客户端首页「每日积分签到 · 立即领取」同源，走 `https://loomy.xunfei.cn/api/workspace`（请求头只带 `token: <session>` 与 `Origin: https://loomy.xunfei.cn`，不带 `Authorization`）。**严禁**再用 `loomyad.xunfei.cn/api/v1/points/first-login`——那是首登/基础额度刷新接口，`alreadyProcessed` 只代表基础池刷新，不代表签到成功。
  - **查状态**：`GET /api/workspace/auth/points-summary`，读 `data.dailyCheckIn.status`（`claimed` 已签 / `available` 可领未签）与 `data.permanent`（永久积分）、`data.daily`（今日签到剩余，当日有效）。
  - **领取**：`POST /api/workspace/points/daily-check-in`，body `{"businessDate": <summary 的 businessDate>}`。返回 `dailyCheckIn.status == "claimed"` 才算成功，记 `claimed` 与奖励 `amount`；HTTP 409 / `code` 含 `VERIFICATION` 表示官方要求滑块人机验证，记 `failed`（文案提示去客户端完成滑块）并把账号标 `needs_verification`，绝不伪报已签到；`DAILY_CHECK_IN_DATE_CHANGED` 重查业务日期再试一次；登录失效（HTTP 401/403 或 `020002`/`100002`）记 `auth` 并标 `needs_login`。
  - **定时随机起始 + 6~9 分钟抖动错峰**：定时签到在设定的固定时间 T（`scheduler.time`）首次到点时，从 `jitterMaxMinutes`（`scheduler.jitterMaxMinutes`，前端可设，默认 30、范围 0–240，0 表示到点立即执行）抽取随机偏移 `Δ ∈ [0, jitterMaxMinutes]` 分钟，推迟到 `T + Δ` 才开始签到。**每日触发时间计划只在内存中保存（`daily_trigger`），不落盘**：服务在 T 之后才启动/重启（超过 T+2 分钟）不重抽、不补跑，由用户手动点签到补领。
  - **账号随机排序**：每次定时触发时，对当天启用且开 `autoCheckin` 的账号池做一次 Fisher-Yates 洗牌，按随机顺序依次错峰执行。
  - **6~9 分钟抖动间隔队列**：定时/自动领取进入进程内串行队列（重启即清空），每个号分配的执行间隔为「6 分钟基础间隔 + 0~3 分钟随机抖动」（即 6~9 分钟随机、保底不低于 6 分钟），避免精确的等距节拍被识别为机器。排队中的账号 `status` 复用 `pending`（前端显示「错峰排队中」，`checkedInToday=false`），绝不打「已签到」。已在官方签到的账号直接同步为 `claimed` 立即返回，不进队列。
  - **手动签到立即执行**：手动点击单个「签到」（`source=manual`）或重试（`manualRetry`）不走随机延迟与错峰队列，立即向官方发起领取（若该号已在队列中则先从队列移除），方便用户补签。
  - **定时对账**：`tick("loomy")` 每轮按 60 秒节流调用 `reconcile_loomy_statuses` 核对官方 `points-summary`：官方已签但本地未标 → 同步 `claimed`；官方 `available` 未签但本地误标已签 → 清除 `claimed_today` 纠正假绿（覆盖历史脏数据与用户在客户端手动签/未签的双向同步）。
  - **余额口径**：Loomy 余额刷新（`fetch_loomy` / `refresh_account_balance`）同样使用 `points-summary`：`remaining` = `permanent + daily`（客户端「可用积分」合计），`dailyRemaining` = `daily`（客户端「今日签到剩余」），不再用 `points/records` 的基础池 `dailyBalance`。签到成功后立即调 `refresh_account_balance` 把新余额落库。

排程与记录：

- 排程分别保存在 `{store_dir}/external_doubao_checkin.json`、`{store_dir}/external_raccoon_checkin.json`、`{store_dir}/external_loomy_checkin.json`（默认 `09:30`，北京时间）。两个宿主启动后都调用豆包调度器的 `ensure_scheduler()`，每 25 秒 tick；豆包 tick 会同时驱动小浣熊与 Loomy 的排程，因此没有豆包账号时另外两家的定时签到仍会照常执行。自动签到只对显式开启 `autoCheckin` 的账号生效，每个账号每天最多自动尝试一次。
- 单账号手动签到、批量签到、排程开关与时间保存在桌面端（`get_external_checkin_status` / `run_external_checkin` / `set_external_checkin_schedule` + 兼容旧豆包命令）和 Web 服务端（`GET /api/external-credits/checkin`、`POST .../checkin/run`、`POST .../checkin/schedule`）共用一套通用路由，前端按 `provider` 调用。
- 每平台签到结果最多保留 60 条，按账号的当日 attempt 保留 14 天。豆包浏览器不可用时返回 `unavailable` 并在 UI 提示，不伪装成功；小浣熊 / Loomy 的网络或业务失败记 `failed` / `error` 并保留可读信息，不把失败显示为已签到。

账号治理字段随账号库保存：`enabled / state / upstreamCode / failureAt / lastRequestId / verificationRestored / autoCheckin`。网关选号只使用 `enabled` 且可路由的账号：`needs_login` 直接跳过；`needs_verification` 仅在用户点过「我已验证」后允许单次试跑；`rate_limited` 冷却 5 分钟。上游 HTTP 200 但返回 JSON 错误体（而非 SSE）时同样识别业务码并写回状态，避免客户端收到空回复。账号卡片显示状态徽标，可启停账号；待人工验证的账号提供「试跑验证」，成功后才恢复 `ready`。全部账号不可用时网关返回 503 与可操作提示，而不是继续透传。

账号卡片与 WorkBuddy 账号页同构：头像、状态 chips、指标区、页脚操作（签到、刷新、启停、更多菜单）。指标区按平台能力裁剪；小浣熊额外显示「今日积分消耗」，其他平台保持原有余额 / 今日剩余 / 连签 / 今日奖励。卡片、表格行与批量条共用同一套动作：

- **签到**：单账号按钮按回执状态自动在「签到 / 重试」之间切换；选中多个支持签到的账号可批量串行签到（豆包每次会拉起一个浏览器，不并发抢资源；小浣熊 / Loomy 直接调接口）。
- **刷新**：单账号刷新只重读该平台余额；工具栏保留整页刷新。刷新成功不会清除 `needs_verification` —— 余额能读不代表聊天风控已解除（与参考实现同一区分）。
- **更多菜单**：与 WorkBuddy 共用 `AccountMoreMenu`（签到三态、刷新、自动任务暂停、删除）；外部平台把「刷新 Token」文案覆盖为「刷新余额」。
- **详情**：点卡片空白处或表格行打开 `ExternalAccountDetailDrawer`（右侧 Sheet，与 WorkBuddy 的 `AccountDetailDrawer` 同形态；内容按外部字段裁剪）。详情里只读展示余额、今日剩余、连签、今日奖励、小浣熊今日积分消耗、最近请求 ID、上游业务码、失败时间与最近签到记录，动作按钮与卡片同源。卡片与表格行共用 `shouldOpenAccountDetail` 判据，菜单/开关/按钮不会误开详情；表格的动作列由 `AccountTable` 的 `data-row-actions` 标记隔离。
- **回收站**：删除账号是**软删除**（写 `deleted_at`），账号从列表 / 网关账号池 / 导出中消失，但凭据与余额快照保留 30 天；账号页「回收站」入口可恢复或永久删除，过期条目在下次读取时自动清理。重新添加 / 导入同一凭据会恢复该账号，并按「新导入」计数，避免「添加成功但列表没有」的鬼故事。

## 数据来源

| 服务 | 凭据 | 余额接口 / 字段 |
|:--|:--|:--|
| 豆包 | 网页 Cookie | `POST www.doubao.com/alice/ug/campaign/v3/detail/` 的 `data.progress.total_amount` |
| Loomy | Web session token | `GET loomy.xunfei.cn/api/workspace/auth/points-summary`：`permanent + daily` 为可用积分合计，`daily` 为「每日剩余」（与客户端「永久 / 今日签到剩余」一致） |
| 商汤小浣熊 | `xhx_token`（或包含该 Cookie 的整段 Cookie） | 余额：`GET xiaohuanxiong.com/api/web/points/v1/balance` 的 `available_points`；当日积分消耗：`GET /api/web/points/v2/bills?type=expense&paging.limit=100` |

小浣熊兼容旧版 `raccoon_refresh_token` Cookie：需要时调用同站 `/api/web/auth/v1/refresh`，并保存轮换后的 refresh token。新式 `xhx_token` 作为 Bearer 直接查询；不需要也不应强制用户提供 refresh token。

小浣熊「今日积分消耗」以官方积分流水为准，不使用余额差值或本机网关账本推算：

- 余额刷新成功后，用当前有效凭据读取 `points/v2/bills` 的支出记录；按 `has_more / next_cursor` 游标分页，游标原样回传。
- `points` 为负数才表示扣减；按 `created_at` 的北京时间自然日筛选，只汇总今天且 `points < 0` 的记录。
- 过期清零与退款扣除虽然也是负数，但不属于 AI 任务实际消耗，不计入该指标。
- 官方成功返回但没有今日消费时显示真实 `0`；网络、登录态、字段或分页不完整时显示 `—`，记录独立采集错误，不把未知伪装成 0，也不影响已成功的余额更新。
- 快照按账号和北京时间自然日保存；跨日后不得把昨日值显示为今日消耗。官方说明最新消耗记录可能延迟数分钟，因此该指标表示官方当前已入账的合计，不承诺任务完成即实时出现。

## 安全与失败处理

- 余额和模型上游仅访问代码中固定的 HTTPS 地址。为图片识别下载用户提交的 HTTPS URL 时，不发送账号凭据、不跟随重定向，只连接经校验并固定的公网 DNS 地址，限制图片类型和大小。
- Cookie 与 token 不放入查询响应、错误文本或日志。请求设有 15 秒超时。
- 401/403 和服务端业务错误显示重新登录或上游错误提示；余额字段缺失时不覆盖最近一次成功值。
- 网关按账号治理状态选号；豆包 200 + JSON 错误体、429、`710022004`、`710012001` 都会写回账号状态并返回可读错误，不把错误响应当成 SSE 透传。Loomy / 小浣熊的 401/403 同样写回 `needs_login` 并跳过；其 429 / 402 / 5xx 采用进程内内存冷却（见上节），不污染持久状态机。
- 每次失败把「错误分类 + 上游业务 code + requestId + 脱敏后的上游消息」写入 `/v1/usage` 账本的 `error` 字段（经 `runtime_log::redact` 脱敏）；豆包 `POST /v1/probe/chat` 与桌面 / 服务端管理面的「测试对话连通」按钮打通，失败时直接展示上游 `code` 与 `requestId`，便于区分「本地网关 / Key 正常」与「上游对话链路被风控或登录失效」。
- 查询余额不会调用每日签到；签到只在手动触发或启用排程后运行，且不会代替用户完成人工验证。

## ZCode Start Plan

Issue #219 另提到「如果可以」自动领取 ZCode Start Plan。本应用没有 ZCode 官方登录态或受支持的领取 API。公开客户端流程要求先完成安全验证，再以 OAuth JWT、设备标识和验证参数请求领取；相关 issue 仍报告验证失败。部分开源代理尝试复刻无感验证码流程，但这不是 ZCode 官方支持的无交互接口，本应用不自动求解或伪造验证参数，也不直接复放领取请求。此可选项目前不实现；如果 ZCode 提供官方授权桥接或用户主动发起的受支持集成，再评估接入。

## 参考实现

- [AIcivilization/dsh-checkin-all](https://github.com/AIcivilization/dsh-checkin-all)：豆包凭据与小浣熊 token / 两步签到协议参考（MIT）。余额读取仍只读；签到实现见「每日签到与账号治理」。
- [ksmord/magpie-doubao-egg](https://github.com/ksmord/magpie-doubao-egg)：豆包每日签到的浏览器点击、状态机、账号治理与选号规则参考。本仓按 Rust/Tauri 架构重写，未复制其 Node 实现。
- [Patrick130306/loomy2api](https://github.com/Patrick130306/loomy2api)：Loomy session、积分字段与可用余额计算参考。只参考协议，不复制实现代码。
- [wicm84266964/Buddy2api](https://github.com/wicm84266964/Buddy2api)：消费级客户端登录态、Loomy / 小浣熊通道及网关管理参考。
- [7Crimson7/Agent2API](https://github.com/7Crimson7/Agent2API)：Loomy / 小浣熊的模型请求、模型清单、余额与请求报表参考。其 README 标注接口来自非官方客户端通信观察，可能随上游变化。
- [2951461586/Doubao2API](https://github.com/2951461586/Doubao2API)：豆包积分/历史与兼容网关端点参考（Apache-2.0）。
- [wangchuxiaoji-oss/doubao2api](https://github.com/wangchuxiaoji-oss/doubao2api)：豆包图片上传、附件和图片生成的客户端协议参考（Apache-2.0）；其 README 说明豆包客户端不支持原生工具调用。
- [zai-org/ZCode](https://github.com/zai-org/ZCode)：官方 Start Plan 客户端运行时与授权流程依据。
