# cc-switch 授权中心 × magpie 供应商完全功能 —— 移植与融合完整方案

> 状态：**实施中**（波次一：P0 授权中心核心 + P3 供应商原地扩展 + 账号页三视图与共享件；**波次二（见 §15.7–§15.9）**：P1 授权中心 10 家登录流 / 真实进程检测 / 额度扩到 9 家 + P4 网关执行核心切片 + `AccountRuntime` 偏差收口 + 前端 P1 联动；**波次三（见 §15.10）**：闭合波次二汇报「六、遗留缺口 / 未确定项」——grokbuild 额度真实接入（grok.com gRPC-web 账单端点）、qoder 4 条路径离线可测（`cfg(test)` 挂载点 + 7 条端到端单测）、agy 钥匙串真机往返测试 + agy 额度解锁非当前账号、workbuddy / codebuddy 白名单 / claude open_terminal / 测试锁核对；**波次四（见 §15.11）**：闭合上轮「仍存在的限制」可离线收口项——qoder Global 区域端到端离线用例（4 条）+ openapi 挂载点铺到 refresh / exchange_pat / checkin / campaign + mock server 优雅关闭 + 锁纪律 + Desktop Global 写回；codex `terminal_entry` 口径纠偏（实为 false，与 cc-switch 一致）+ 回归；grokbuild 真机探针（ignored）；**波次五（见 §15.12）**：闭合上轮「仍存在的限制」可离线收口项——P4 切片 `catalog.aliases` + `catalog.priceOverrides` 接入网关执行层（`ProviderRuntime.catalog` + `resolve_model` 别名 + `effective_price_rate` 倍率覆盖）；qoder Desktop 槽公开入口写回离线闭环（`#[cfg(test)]` `override_desktop_codec` 替身编解码，写/读同源）+ refresh 415 编码退避 / checkin 404·405·410 / `claim_campaign` 状态映射 3 条失败分支用例；**波次六（见 §15.13）**：P4 网关切片 `keys[].models` / `keys[].protocol` 候选过滤 + `keys[].proxy` Key 级代理 + `limits.maxImages` 单请求图片上限；qoder Windows 真实 DPAPI / safeStorage 公开入口往返（`cfg(all(test, windows))` 测试内 `CryptProtectData` 造合法 `Local State`，不装替身）+ campaign `showCampaign=false` 原生身份自愈重试 ×2 + `checkin_claim` / `exchange_pat` / Pro 包 403 失败分支；**波次七（见 §15.14）**：P4 网关切片 2——`keys[].caps.maxConcurrency/maxRpm` 每 Key 限流、`transport.serverCa/clientCert/clientKey` TLS 证书透传、`catalog.effortOverrides` 思考档覆盖、`request.additionalTools` 附加工具、`request.flex` 低优档；授权 OAuth 账号进网关路由（codex Bearer + JWT `chatgpt-account-id` + `/responses` 与 Chat/Messages 双向转换、copilot GitHub token 交换 Copilot token + 缓存 + 无 `/v1` 路径；grokbuild 如实保持通用 Bearer）；P2 / P4 其余余项 未做；P5 / P6 已落地见 §15.16）· 2026-12-26
> ⚠️ 状态行校正（2026-12-27）：上行的「P5 / P6 未做」已过期 —— P5 额度告警（`notify.rs` 的 `EVENT_QUOTA_ALERT`）与 P6 定价 / 传输已在 §15.16 落地；当前剩余为 P2 与 P4 部分余项。
> 范围：把 **cc-switch「授权中心」模块的完整功能** 与 **magpie「供应商（Provider）」域的完整功能** 移植进本仓，并与本仓的 **账号**、**供应商**、**统一网关** 结合。
> 调研基线（只读，未改任何参考仓）：
> - cc-switch：`D:\_refs\cc-switch`（前端 `src/components/settings/AuthCenterPanel.tsx` 等，Rust `src-tauri/src/{commands/auth.rs, services/subscription.rs, services/*_account/, proxy/providers/*_auth.rs, services/provider/official_account_cards.rs}`）
> - magpie：`D:\_02_Hermes\AgentX\reference\magpie-main`（`internal/provider/provider.go` 的 `Provider` 结构、`internal/gui/providers.go`、`docs/subsystems/providers-accounts.md`）
> - 本仓：2026-12-26 工作树（`crates/buddy-switch-core`、`crates/buddy-switch-gateway`、`crates/buddy-switch-server`、`src-tauri`、`src/v4`）
>
> 关联现行文档：[`GATEWAY-ALL-SOURCES.md`](GATEWAY-ALL-SOURCES.md)（**已实施**：4 类供给源 / `SourceDriver` / 候选计划 / 冷却 / 限额 / Key 权限 / 路由策略）、[`PROVIDER-AND-AGENT-BINDING.md`](PROVIDER-AND-AGENT-BINDING.md)（v2：Provider / Agent 绑定 / 平台账号池投影 / 独立端口）、[`AT-REST-ENCRYPTION.md`](AT-REST-ENCRYPTION.md)（上游账本密封）、[`CREDENTIAL-HEALTH.md`](CREDENTIAL-HEALTH.md)、[`CC-SWITCH-CENTER-PORT-2026-12.md`](CC-SWITCH-CENTER-PORT-2026-12.md)（上一轮 cc-switch MCP / Skills / 插件移植，**不重复**）。

---

## 0. 结论速览（拍板用）

> **融合总纲「五同」**：**一目录 · 一账号 · 一管线 · 一套件 · 一条验收链**（详版 §4.5）。授权中心不是「第二个模块」，而是既有 Agent / 账号 / 网关三域上的一组**能力块 + 视图**；magpie 供应商不是「第二张表」，而是既有 `ProviderRecord` 的**原地扩展 + 统一执行**。

1. **一目录（不建第二张注册表）**：沿用既有 **Agent 注册表**（后端 `upstream_providers::registry()` + 前端 `AGENT_PLUGINS`）作为唯一「服务目录」；每个 Agent 只加一个能力块 `auth`（10 家服务有值）与 `gateway` 命名空间描述。**不新建 `auth_center/registry.rs`**，授权中心模块只做执行、从目录读能力。→ **DP-16**
2. **一账号（不建第二本账、不建第二套 API）**：授权账号是同一 `upstream_accounts` 账本里 `credentialKind ∈ {api-key, oauth, snapshot}` 的账号；全部账号（平台池 / 外部 / 上游 / 授权）经**同一个 core 投影 `accounts_overview`** 与同一个 `POST /api/accounts/overview` 暴露，前端只有 `useAgentAccounts()` 一个数据源；授权中心是账号页的**视图模式**（`?view=auth`，L5 视图参数），不是第二个页面；写动作统一挂既有 `/api/upstream/accounts/*` 族，**不新建 `/api/auth-center/*`**。→ **DP-1 / DP-2**
3. **一管线（不造第二个执行器）**：统一网关仍是 4 类 `SourceKind`（**不新增 auth 类**）+ 同一条五段管线 `Resolver → Planner → Gate → Outbound → Accounting`；Provider Key、上游 2API 账号、OAuth 订阅账号都产出同一种候选 `Candidate`，限额 / 冷却 / 路由 / 记账只写一份代码。仅 `copilot` / `codex` / `xai`（本仓 agent id `grokbuild`）三家注入网关（与 cc-switch 的 `managed_account_id_for` 一致）；`codex` 是唯一新增命名空间；`claude / dsh / agy / workbuddy / qoder` 只做本地切换 + 额度（`agy` 仅本地，G14 合规红线）。→ **DP-3 / DP-4**
4. **一套件（不新建第二套组件）**：全站只有一种来源卡 `SourceCard`（`kind = provider | platform | subscription | external | upstream`）、一种账号行 `AccountRow`、一种容量条 `CapacityMeter`、一种登录进行态 `LoginFlowCard`；账号页三视图 / 供应商页 / 网关页 / 额度页全部复用（§5.10）。→ **DP-5**
5. **一条验收链（禁止只存不生效）**：`ProviderRecord` 在既有 26 字段上**原地扩展**（`keys` 原地扩字段；新增 `meta / catalog / failover / limits / quota / pricing / request / transport / accountPool` 可选子对象；**不出现 `routingV2` / `keysV2` 这种补丁命名**），每个字段必须在 `capability manifest` 里登记「表单控件 → 网关执行点 → 测试名」，否则不进表单；新增门禁 `npm run check:capabilities`。→ **DP-7 / DP-8**
6. **工作量**（人日，含自测；不含返工）：
   - 授权中心 **28–43 人日**：P0 核心 + 3 家网关 + 账号域统一投影 / 共享件 13–19；P1 七家本地切换 + 额度 11–16；P2 统一来源卡 / 页面联动收尾 4–8。
   - 供应商完全功能 **33–52 人日**：P3 原地扩展 / manifest / 表单 8–12；P4 网关执行 12–18；P5 额度 / 余额 / 预算 / 签到 / 预热 8–11；P6 导入 / 发现 / 传输 5–11。
   - **合计 61–95 人日**，按 P0 → P6 串行；**最小可用切片** = **P0 + P3 + P4 核心 ≈ 22–32 人日**（授权中心可用 + 供应商扩展 + 网关限额 / 路由全执行）。
7. **待拍板 16 项**（§12）。推荐值已写在每行；回复 `DP-1=A, DP-2=A …` 或只挑不同意的项即可。
8. **可点原型已出（2026-12-26 重设计，第三轮已补全全部导航页）**：[`docs/prototype/auth-center-provider-fusion-2026-12.html`](../prototype/auth-center-provider-fusion-2026-12.html)（单文件、无构建）+ [`verify-auth-center-provider-fusion.cjs`](../prototype/verify-auth-center-provider-fusion.cjs)（JSDOM **54 项全过**；含 WorkBuddy 切换：平台池设为当前 / 5 程序位 / 先退出再切换；12 个导航页全部是可点真页面，不再有占位页）。按「五同」重画了 **账号（三视图）· 供应商（来源卡网格 + 5 段抽屉）· 网关 · 额度（三 tab）**，并把其余 8 页（概览 / 会话 / Agent 绑定 / 路由 / 配置与接入 / 自动化 / 扩展 / 隐私与安全）用同一份夹具与同一套组件类补齐；拍板时可对着点。详见 **§14**（第二轮见 §14.6，第三轮见 §14.7）。

---

## 1. 需求与边界

### 1.1 需求原话与一句话验收

> 「将 ccswitch 授权中心模块的完整功能、magpie 的供应商完全功能全部移植过来，和本项目的账号功能、供应商、网关相结合，请给出完整的方案待我拍板」

一句话验收：**账号页的「授权中心」视图里有完整的授权中心**（10 家服务、登录 / 多账号 / 官方切换 / 额度 / 官方卡 / 删除影响，全部可用）；**供应商页有 magpie Provider 的全部能力**（12 个能力域可在表单里配、在网关里真实生效）；四类账号与各类供应商在 **同一条供给链** 上被统一网关选号、限额、记账、授权；且通过 §4.5「五同」融合自检（同目录、同投影、同管线、同组件、同验收链，看不出是两套东西拼起来）。

### 1.2 三块范围

| 块 | 来源 | 本方案 |
|:--|:--|:--|
| A. cc-switch 授权中心完整功能 | `AuthCenterPanel.tsx` + 10 个 Section + `commands/auth.rs` + `services/*` + `proxy/providers/*_auth.rs` + `services/provider/official_account_cards.rs` + `services/subscription.rs`（额度） | §2 盘点 → §5.2–5.4 设计 → P0/P1/P2 |
| B. magpie 供应商完全功能 | `internal/provider/provider.go` 的 `Provider`（140 字段）+ `internal/gui/providers.go`（Providers 页语义）+ 供应商域解析/探测/导入逻辑 | §3 盘点 → §5.5–5.6 设计 → P3–P6 |
| C. 融合 | 本仓 `upstream_accounts`（16 个上游适配位）、平台账号池 6 作用域、外部平台 3 家、`providers.json`、统一网关 4 类来源（`platform` / `external` / `upstream` / `provider`） | §4 → §5 → §6–§7 |

### 1.3 明确不做 / 另案（写死，避免范围膨胀）

| 不做 | 原因 |
|:--|:--|
| **另起一套「授权中心专属」注册表 / API 族 / 页面 / 组件**（`auth_center/registry.rs`、`/api/auth-center/*`、独立授权中心页、`OfficialCard` / `AuthAccountRow` 等平行件） | 这就是「东拼西凑」的来源：同一件事两套事实源，改一处漏一处。全部并入既有 Agent 目录 / 账号域投影 / 统一来源卡（§4.5） |
| 照抄 magpie 的 140 字段扁平 `Provider` struct、照抄厂商特判分支进 core | 本仓已有 `ProviderRecord` + 网关执行面；按**能力域**映射成子结构，厂商特判隔离在适配器表 |
| 另起一套「magpie 订阅账号栈」 | 订阅账号 = 本仓 `upstream_accounts` 的 `oauth` / `snapshot` 凭据形态，同一账本、同一选号 / 冷却 / 权限链路 |
| 另起 `auth-*` 命名空间族 | `来源 = 命名空间` 是现行冻结模型；授权账号回服务自己的命名空间 |
| remote magpie / 云同步 / 分享 / Docker 子命令 / 意图路由 | 不属「供应商」域；本仓已有加密备份 / 同步另案 |
| 第三方订阅自动发现（sub2api / cswap / codexbar）、`add to magpie` 外链协议实现 | 属导入器增强，P6 只做本机来源（cc-switch / Claude Code / Codex / Alma / 剪贴板） |
| 后台读取本机 CLI 登录态自动扩池（不点就收） | 本仓红线：只读本机 CLI 配置必须 opt-in；授权中心一律「**显式收录**」（对齐 cc-switch 的不自动收录） |
| Antigravity（`agy`）接网关 | 本仓 G14 合规红线：`agy` 上游 `api2_status = planned`；授权中心只做本地登录切换 + 额度，**不进网关** |
| 代登录桌面 App（WorkBuddy / Trae / Qoder） | 沿用现有平台账号池；授权中心只做官方登录态的收录 / 切换 / 额度 |
| 插件 provider 运行时 | 插件平台 v2 另有 spec；本期只留 `source = "plugin"` 扩展点（**DP-10**） |

---

## 2. 盘点 A：cc-switch「授权中心」完整功能

### 2.1 模块构成（代码面）

| 层 | 文件（cc-switch） | 职责 |
|:--|:--|:--|
| 页面骨架 | `src/components/settings/AuthCenterPanel.tsx` | 页头（标题 / 全部刷新 / 排序显隐）、两个全局开关「登录时自动打开浏览器」「登录后自动查询额度」、10 个服务 Section 按 `authSectionOrder` 渲染 |
| 服务 Section | `src/components/providers/forms/{ClaudeOfficialSection,CopilotAuthSection,CodexOAuthSection,XaiOAuthSection,CodebuddyAccountSection,AgyOAuthSection,QoderAuthSection}.tsx`、`KimiAccountLogin.tsx`、`DshAccount.tsx`、`settings/auth/WorkBuddyAccountSection.tsx` | 每家的登录方式、账号行、额度、切换入口 |
| 账号公共件 | `settings/auth/{ManagedAccountsGroup.tsx,AccountQuota.tsx,authSectionOrder.ts}` | 账号行（登录名 / 套餐 / 添加时间 / 默认 / 在用 / 待重登 / 过期）、额度刷新单元、排序与显隐持久化 |
| 命令面 | `src-tauri/src/commands/auth.rs` | 统一 Tauri 命令：列账号 / 开始登录 / 轮询 / 提交回调 / 取消 / 收录当前 / 设默认 / 切换 / 删除 / 刷新额度 / 账户状态 |
| 服务实现 | `services/claude_account/`（17KB）、`services/kimi_oauth/`（70KB+）、`services/agy_account/`（25KB）、`services/workbuddy_account/`（17KB）、`services/codebuddy_account/`（47KB）、`services/subscription.rs`（100KB，全服务额度） | 登录 / 凭据读取 / 切换 / 额度解析 / 平台差异 |
| 网关注入 | `proxy/providers/{copilot_auth.rs,codex_oauth_auth.rs,xai_oauth_auth.rs}`、`proxy/forwarder/managed_auth.rs` | 仅三家：GitHub Copilot / Codex OAuth / xAI OAuth；token 自动续期（到期前 60s）、按 `meta.authBinding`（默认账号或显式账号）选号 |
| 官方卡 | `services/provider/official_account_cards.rs` | 在 Claude Code / Codex / Grok Build / Antigravity / Copilot CLI / WorkBuddy / CodeBuddy 的供应商列表里为**每个账号**生成「官方账号卡」；删除账号前列影响 |
| 额度计算 | `services/subscription.rs` | 每服务窗口 / credits / 套餐名 / 重置额度 / 额外用量 / 缓存 / 手动刷新、强制刷新 |
| 前端 API | `src/lib/api/auth*.ts`、`src/lib/authLoginLink.ts`、hooks `useManagedAuth*` | 双通道命令、登录链接交付、登录态查询缓存 |

### 2.2 十家服务能力矩阵（完整）

| # | 服务（本仓 Agent id） | cc-switch 名称 / 关联客户端 | 登录方式 | 凭据归属 & 续期 | 多账号 | 切换语义 | 额度 | 网关注入 |
|:--|:--|:--|:--|:--|:--|:--|:--|:--|
| 1 | `claude` | Claude / Claude Code | `claude auth login`（在独立 `CLAUDE_CONFIG_DIR` 下跑 CLI）；粘贴 auth code 兜底 | 只存登录**快照**；**不保存、不刷新** token（由 Claude Code 自己负责）；过期时间读 `.claude.json` | ✅ | 快照写回默认槽（先自动收录当前登录；要求重启客户端；WSL / 自定义 `CLAUDE_CONFIG_DIR` 时禁用）；「打开终端」= 用该账号起 Claude Code | 5 小时 / 7 天窗口 + extra usage；解析失败保留上一份 | ❌ |
| 2 | `codex` | Codex（ChatGPT Plus/Pro） | 浏览器 Authorization Code + PKCE；Device Code（服务端返回 verifier）；粘贴回调 URL | access + refresh + id_token；到期前 60s 自动续期；**缺 id_token 即需重登** | ✅ + 默认账号 | 选账号 = 切换 Codex / 官方卡绑定（无原生槽写入） | 5h / 7d 窗口 + credits 余额 + 重置额度 + 套餐名；**FAST 模式**（`service_tier=priority`） | ✅（`codex_oauth`） |
| 3 | `copilot` | GitHub Copilot / Copilot CLI | GitHub OAuth **设备码**（支持 GHE 企业域） | GitHub token → Copilot token；到期前 60s 刷新 | ✅ + 默认账号 | 官方登录绑定 Copilot CLI；供应商卡显式绑定账号 | Copilot 额度/套餐 | ✅（`github_copilot`） |
| 4 | `xai`（本仓 agent id `grokbuild`） | xAI / Grok Build | OAuth 2.0 Device Authorization（OIDC discovery 动态取端点） | access + refresh；60s 前续期 | ✅ + 默认账号 | 绑定 Grok Build 官方登录 / 供应商卡 | SuperGrok 窗口 | ✅（`xai_oauth`） |
| 5 | `kimi` | Kimi Code | 设备码登录（`kimi_oauth`） | 凭据真源在 Kimi 原生文件；Kimi 自己轮换 refresh；cc-switch 仅在**跨进程文件锁**内为查额度刷新 | ✅ | 切换 Kimi CLI 登录（写回原生文件） | Kimi Code 窗口 | ❌（但本仓 `kimi-*` 上游命名空间已有，可入池） |
| 6 | `dsh` | DeepSeek Harness | 官方账号登录（Web / Desktop 共用登录） | 官方登录；余额由平台返回 | ❌（**单一账号**） | 无多账号切换；授权中心与两个 DSH 供应商页共用一份状态 | 钱包余额（DSH Wallet） | ❌ |
| 7 | `agy` | Antigravity（`agy` CLI） | `agy` 终端登录，或 Google OAuth + **ACP 回调链接粘贴** | 凭据在系统 keychain；**cc-switch 不续期**（agy 自己续） | ✅ | 写回 keychain（要求 agy 已关闭）；**不能自动切换**（只当前账号可查额度） | 仅当前账号额度 | ❌；本仓：**合规红线，仅本地** |
| 8 | `workbuddy` | WorkBuddy / WorkBuddy AI（国内版 / 国际版） | **不代登录**：收录桌面端当前登录 → 整组文件快照 | 快照原样存；不续期（客户端自己续） | ✅（双版本各一套） | 切换前**要求关闭 App**，逐文件写回；退出 App = 删本地登录标记（不删快照） | credits：总量 / 已用 / 剩余 / 不限 / 企业 | ❌（本仓 `wb-cn` / `wb-global` 平台池已有） |
| 9 | `codebuddy` | CodeBuddy（国内 / 国际按 realm） | 收录当前登录，或 `codebuddy` CLI 登录 | 原生文件夹 + 明文信封（信封在 cc-switch 内加密存）；**CodeBuddy 自续期**；切前关 App | ✅ | 写回原目录（按 realm 隔离；处理退出标记） | credits | ❌（本仓 `codebuddy-*` 上游命名空间已有） |
| 10 | `qoder` | Qoder / Qoder CLI（国内版 / 国际版） | 浏览器登录（要求「应用」页已安装对应版本 Qoder CLI） | 官方登录；跟随「应用」页所选版本，换版本重新挂载 | ✅ + 默认账号 | 切换 Qoder CLI 的登录；Qoder 里显示为官方卡，「用此账号」即切换 | Qoder 额度 | ❌（本仓 `qoder-cn` / `qoder-global` 平台池已有） |

### 2.3 公共功能清单（F-A01 ～ F-A30，验收可逐条打钩）

**页面与开关**

- **F-A01** 授权中心页：标题 + 说明 + 「全部刷新」+ 「管理显示 / 排序」入口。
- **F-A02** 服务分组按 `authSectionOrder` 排序，可隐藏某服务（持久化本机）；并随「应用可见性（`visibleApps`）」自动过滤 + 可置顶（`pinned`）。
- **F-A03** 全局开关「登录时自动打开浏览器」（关闭后只显示链接，由用户手动打开 / 复制）。
- **F-A04** 全局开关「登录后自动查询额度」（关闭后只读本机登录状态，点 ↻ / 全部刷新才去平台查）。

**登录与收录**

- **F-A05** 每家服务的「添加账号」按其能力提供登录方式（设备码 / 浏览器 OAuth / 回调粘贴 / CLI 登录 / 收录当前）。
- **F-A06** 登录进行态：等待浏览器授权、设备码（用户码 + 复制 + 打开验证页 + 重新打开）、粘贴回调 URL / 授权码、取消、超时、重开。
- **F-A07** 「收录当前登录」：不自动收录；显式按钮把本机 App / CLI 当前登录收进账号列表（Claude / WorkBuddy / CodeBuddy / Qoder / Agy / 等）。
- **F-A08** 未安装 / 未登录 / 读取失败 / 尚未确认 的状态分型（诚实错误，不伪造「未登录」）。
- **F-A09** 登录链接交付：桌面端直接唤浏览器；打不开时给出可复制链接与重试（`authLoginLink` 语义）。
- **F-A10** 登录进行中切页 / 换版本（Qoder 国内 ↔ 国际）时丢弃进行中的 flow，不串号。

**账号行**

- **F-A11** 账号行信息：登录名 / 邮箱、套餐（免费 / Pro / Team / Enterprise 等）、添加时间、**默认**徽标、**在用**徽标（当前 App 登录）、过期时间、待重登、失效、刷新中。
- **F-A12** 「设为默认」（每家至多 1 个默认账号；Codex / Copilot / xAI 的默认账号参与路由注入）。
- **F-A13** 「切换 App 到该账号」：写原生槽；需要关 App 的服务先检查进程并提示；成功后提示重启；WSL / 自定义目录不满足条件时按钮禁用并解释。
- **F-A14** 「重新登录」（同一账号刷新凭据，保留绑定与统计）。
- **F-A15** 「删除账号」前显示**影响清单**：哪些官方卡 / 供应商绑定 / Agent 绑定引用了它、是否正在使用；确认文案明确「只删本机保存的登录，不退出 App、不动其他账号与供应商配置」。
- **F-A16** 「打开终端」（Claude：用该账号的独立配置目录起 Claude Code）。
- **F-A17** 企业服务器 / 域名（Copilot GHE 等）。
- **F-A18** 多账号隔离存储：每账号独立凭据；文件权限 0600；**只在本机**、不云同步、不进日志 / 诊断。
- **F-A19** 旧单账号格式 → 多账号 + 默认账号的兼容读取（cc-switch v1→v3 迁移语义）。

**额度与状态**

- **F-A20** 单账号 ↻ 刷新额度 / 「全部刷新」（强制查平台）；只手动模式下的下一次查询也强制查。
- **F-A21** 额度呈现：周期窗口（5h / 7d 等，带 used/total/百分比/重置时间）、extra usage、credits 余额、套餐名、重置额度（Codex 可存/用）、FAST 模式（Codex）。
- **F-A22** 「仅当前账号可查」的服务（Agy）明确说明，不显示其他账号的陈旧数字。
- **F-A23** 额度缓存：每个账号一份「最后已知」；切走 / 刷新失败保留上一份并标注时间。

**官方账号卡与联动**

- **F-A24** 官方账号卡：每个账号在关联客户端的供应商列表里可见（cc-switch 7 个 App：Claude Code / Codex / Grok Build / Antigravity / Copilot CLI / WorkBuddy / CodeBuddy；Kimi / DSH / Qoder 用原生卡形态）。
- **F-A25** 卡的绑定**不可变**（卡 = 账号）；「用此账号」触发切换；卡上显示额度和登录态。
- **F-A26** 默认账号变化 / 删除账号时，卡的显示与可用性即时联动（删除时先给影响清单）。
- **F-A27** 路由注入（仅 Copilot / ChatGPT / xAI）：供应商在路由模式下可绑定「默认账号」或指定账号；失效账号给出重登 / 换绑提示。

**边界与提示**

- **F-A28** 授权中心「仅本机」定位说明（凭据不上传、不做云账号）。
- **F-A29** 平台版本维度：Qoder 版本跟随「应用」页；WorkBuddy 双版本；CodeBuddy realm 域名隔离。
- **F-A30** 授权中心里的账号与「供应商页官方卡」共享同一份账号数据（改一处两处一致）。

### 2.4 必须原样保留的不变量（实现时写进代码注释）

1. **续期归属按服务写死**：Claude 不刷新（快照）；WorkBuddy / Agy / CodeBuddy 不代续（各自客户端 / CLI 续）；Kimi 只在锁内为查额度续；Copilot / Codex / xAI 在到期前 60s 主动续。
2. **不代登录桌面 App**：WorkBuddy / CodeBuddy / Agy 只收录与写回；不模拟登录接口。
3. **写回前关 App**：WorkBuddy / CodeBuddy / Agy / Qoder 切换前检查进程或要求已关闭。
4. **文件权限 0600**、原子写；日志 / 错误串里不出现 token。
5. **不自动收录**、**不自动刷新 App 登录**；一切显式动作。
6. **Kimi 跨进程锁**：refresh 必须与 Kimi CLI 共用同一把锁文件，避免互相踢下线。
7. **失效 ≠ 未登录**：`needsReauth` / `expired` / `unconfirmed` 分型。
8. **官方卡绑定不可变**；删除账号先列影响。

### 2.5 与本仓现状的冲突点（需要在设计里改判）

| 冲突 | 说明 | 处置（推荐） |
|:--|:--|:--|
| 本仓 `upstream_accounts` 已有 kimi / copilot / codebuddy / grokbuild / workbuddy / qoder / agy 账号 | cc-switch 授权中心也管同名服务 | 合并进**同一账本**（DP-1）；官方登录只是新的 `credentialKind`，不另起表 |
| 本仓平台账号池已有 `wb-cn` / `wb-global` / `qoder-cn` / `qoder-global` | 授权中心的 WorkBuddy / Qoder 官方登录态会与平台账号池重叠 | 平台账号池（2API 调度凭据）不动；授权中心的桌面 / CLI 官方登录是**另一组账号**（`credentialKind=snapshot`），仅用于本地切换 + 额度；账号页按服务聚合展示两组，不混用凭据 |
| 本仓 G14：`agy` 不接网关 | cc-switch 对 agy 也只是本地切换 + 额度 | 一致：`agy` 无网关源 |
| 本仓「不后台读本机 CLI 登录态」 | cc-switch 授权中心用原生快照 | 授权中心只做**显式收录**（点击才读）；开启「自动查额度」不触发自动收录 |
| 本仓 `upstream_accounts` 整文件密封 | 授权账号要存多种凭据（OAuth / 快照文件组 / keychain 引用） | 不把快照细节塞进 `upstream_accounts` 顶层字符串：账本新增 `secretKind` + `secretEnvelope`（密封文件内），外部只见 `id` / `identity` / `quota`；写回原生槽由 core 的 Agent adapter 负责 |
| WebUI / Docker / Linux 无桌面、无 keychain | cc-switch 是桌面应用 | 平台矩阵显式降级（DP-13）：浏览器 OAuth + 粘贴回调可用；原生槽 / keychain 类服务只在桌面端 Windows / macOS 可用，WebUI 标灰并解释 |

---

## 3. 盘点 B：magpie 供应商完全功能

### 3.1 能力域总表（`Provider` 140 字段 → 12 域）

> 依据：`internal/provider/provider.go` 的 `Provider` struct（142 个字段）、`internal/gui/providers.go` 的 Providers 页语义、`docs/subsystems/providers-accounts.md`。

| 域 | 内容（代表字段 / 行为） | 本仓现状 | 目标（本方案） |
|:--|:--|:--|:--|
| **B1 身份与元数据** | `id` / `name` / `was` / `gave` / `icon` / `iconFrom` / `preset` / `website` / `keysUrl` / `iconUrl` / `hidden` | 部分：`id` / `name` / `was` / `presetId` / `logoDataUrl` / `notes` | 加 `website` / `keysUrl` / `iconFrom`（自动抓图标）/ `hidden`（隐藏但不删）/ `gave`（改名去向） |
| **B2 协议与端点** | 4 协议 `chat` / `responses` / `anthropic` / `gemini` 的端点；`decide`（模型决策端点）；`baseAPI`；`modelsURL`；`mediaURL` / `mediaAPI` | 部分：`baseUrl` + `apiFormat` + `slots`（responses / anthropic / gemini） + `modelsUrl`（仅目录） | 补槽位级 endpoint 真参与转发（现在只参与测试 / 拉取）、`decide` / 媒体端点（按需 P5）；把 `modelsUrl` 从「拉取用」扩为「目录真源」 |
| **B3 凭据与多 Key** | `key` / `keyName` / `keys[]`（KeyAccount：name / key / weight / protocol / plan / accessKey / models / proxy / caps / spendCap …）/ `keyProtocol` / `keyWeight` / `keyPlan` / `keyAccessKeys` / 云厂商 AK·SK（volc / tencent / alibaba）/ `vertex` / `credentials` | 部分：`apiKey` + `keys[]`（仅 `apiKey / weight / enabled`） + `routing` + `authHeader` | `ProviderKey` v2：`id / name / protocol / plan / models[] / proxy / caps / weight / enabled / spendCap`；云厂商 AK 与 Vertex 只在对应适配器（P6，按需） |
| **B4 账号池与订阅登录** | `accounts`（订阅账号池）/ 账号顺序 / 权重 / `accountCaps` / `windowCaps` / `amounts`（金额封顶）/ 账号模型限定 / `accountProxies` / `agentAccounts` / `keepLogin` / `keepLoginAs` / `switchOnly` / `restartApp` / `autoSwitch` / 账号导入导出 | 部分：本仓账号域（平台池 / 外部 / 上游账本）+ 授权中心；**没有**账号级封顶 / 账号模型限定 / 账号代理 / 自动切换开关 | 账号级字段落在 `upstream_accounts` + `Provider.accountPool`（引用哪个服务池）；`autoSwitch` / `keepLogin` 等语义映射为本仓「切换 App 账号 / 自动续期」开关（DP-9 拆分） |
| **B5 路由与故障转移** | `fallback`（显式降级链）/ `routing`（策略名）/ `sink` / `useFirst` / `noStandIn` / `affinity`（粘性）/ `patience` / `firstToken`（首字超时） | 部分：全局 `unified` 只有 13 策略 + `group/` + `auto/` + 显式降级链；**供应商级**没有这些字段 | `Provider.routing` v2：`fallback[]` / `sink` / `useFirst` / `noStandIn` / `affinityTtlMs` / `patienceMs` / `firstTokenTimeoutMs`；网关 `pool/pick` + `failover` 读之，缺省用全局值 |
| **B6 并发 / 限速 / 会话** | `maxConcurrency` / `maxAccounts` / `accountConcurrency` / `accountWeights` / `queueLimit` / `queueWait` / `maxRPM` / `maxSessions` / `maxImages` / `quotaRest` / `quotaResetAt` / `restCap` / `limitRestOff` | 部分：全局 `source_max_concurrency` / `source_max_rpm` / `account_max_concurrency` / `account_max_rpm` / `queue_max_wait_ms`；账号权重已有；供应商级无 | `Provider.limits` v2：上述全套；解析顺序 = 供应商 → 网关全局；`quotaRest` / `restCap` / `limitRestOff` 接 `gateway_rests` |
| **B7 额度 / 余额 / 预算 / 签到 / 预热** | `balanceURL` / `balancePath` / `balanceMethod` / `balanceToken` / `keyBalanceAuth` / `keyOwnBalances` / `budgets` / `keySpendCaps` / `topUpRate` / `rateReadHours` / `keyRateFactors` / `endpointPriceRates` / `quotaGroups` / 额度告警 / `checkin` / `warmupDaily` | 部分：外部平台 3 家余额 + 平台池额度 / 签到（现有适配）+ MiniMax 签到；没有通用余额探测、预算、告警、预热 | `Provider.quota` v2：余额探测配置 + 预算 / key 封顶（网关 `key_budget` 已存在可扩展）+ 告警 + 每日预热 + 签到编排（沿用 `upstream_providers.checkin`）；**额度探针按厂商适配器表下放** |
| **B8 模型目录与模型偏好** | `models` / `noModels` / `modelsURL` / `listOff` / `autoInclude` / `unlisted` / `pickedFrom` / `delisted` / `delistedAt` / `refreshEvery` / `freeOnly` / `bestInFamily` / `contexts` / `family` / `catalog` / `hiddenDrawers` / `hiddenVideomakers` / 模型偏好（名字 / 思考档 / 价格覆盖 / 别名） | 部分：`models` / `modelsUrl` / `includeNonChatModels` / `modelFilters`（include / exclude / mappings）/ models.dev 目录 / 模型禁用 / 思考档 | `Provider.catalog` v2：`listOff` / `unlisted` / `pick` / `delisted` / `refreshEvery` / `freeOnly` / `contexts` / `family` / `priceOverrides` / `effortOverrides` / `aliases`；目录接口沿用 models.dev + 外部平台目录 |
| **B9 定价与计费** | `priceRate` / `countFree` / `billing`（plan / payg）/ `rateWindows` / `keyPriceRates` / `keyRateFactors` / `topUpRate` / 模型价格覆盖 | 部分：usage 成本账 / 定价管理 / 订阅台账（v16 额度页）；无供应商级倍率 / 窗口 | `Provider.pricing` v2：`priceRate` / `countFree` / `billing` / `rateWindows[]` / `modelOverrides`；`usage_stats_pricing` 计算时乘入；`topUpRate` / `keyPriceRates` P6 |
| **B10 请求形状与协议开关** | `headers` / `extraBody` / `replyHeaders` / `passHeaders` / `searches` / `codexAsSent` / `imageFilesOff` / `flex` / `promptAsWritten` / `additionalTools` / `additionalToolsOff` / `passErrors` / `streamOff` / `socket`（WS）/ `nativeCompaction` / `magpieUserAgent` / `pinUpstream` / `authHeader` / `unredacted` | 部分：`requestHeaders` / `userAgent` / `authHeader` / `slots.*.params`；`extraBody` 无；错误信封已有统一实现 | `Provider.request` v2：`extraBody` / `replyHeaders` / `passHeaders` / `passErrors` / `streamOff` / `searches` / `codexAsSent` / `flex` / `promptAsWritten` / `additionalTools` / `nativeCompaction` / `pinUpstream` / `imageFilesOff`；网关 `outbound/*` + 协议层执行 |
| **B11 传输与网络** | `proxy` / `accountProxies` / `insecureTLS` / `http1` / `clientCert` / `clientKey` / `serverCA` / `serverPin` / `resolve` / `addresses` | 部分：`proxyUrl`（仅测试 / 拉取用，**转发未执行**）；模型代理（存了未执行）；网关全局 `HTTPS_PROXY` | `Provider.transport` v2：`proxy` 真参与转发；`insecureTLS` / `http1` / 客户端证书 / 自定义 CA / pin；`resolve` / `addresses` 后置 P6 |
| **B12 导入 / 发现 / 互操作** | 75+ 预设；从 cc-switch / Claude Code / Codex / Alma 导入；`add to magpie` 链接；剪贴板导入；本地 CLI 配置发现（`autoList`，opt-in）；图标目录 | 部分：现有预设表（`providers_presets.rs`，MIT 署名）+ 本机 CLI 配置 opt-in 只读导入（codebuddy / grokbuild / omp） | `providers/import/*`：cc-switch / Claude Code / Codex / Alma + 剪贴板 + 链接；预设缺项补齐；本地发现沿用现有 `local_import` 护栏 |
| **B13 路由组 / 插件** | `Group`（路由组 / 虚拟来源）；插件账号 / 插件 provider | 部分：本仓 `group/<id>` 命名空间 + 显式降级链；插件平台 v2 另有 spec | 路由组已有不重做；插件 provider 只留 `source = "plugin"` 扩展点（**DP-10**） |

> ⚠️ **2026-12-30 G0.3 代码复核勘误（上表 B11 行旧「转发未执行 / 模型代理存了未执行」缺口描述已被当前代码证伪）**：B11 行原写「`proxyUrl`（仅测试 / 拉取用，**转发未执行**）；模型代理（存了未执行）」。该描述为早期 P0 基线快照，当前代码已在转发链路真实执行代理优先级：`crates/buddy-switch-gateway/src/sources/http_client.rs:299-302` 将 `ProxyMode::Url` 装入 reqwest `builder.proxy(...)`；`crates/buddy-switch-gateway/src/provider_policy.rs:198`（执行逻辑 L708 起）实现 `model_proxies` 精确/最长通配命中 → `transport.proxy` → 旧 `proxyUrl` → 系统默认的选择链；`crates/buddy-switch-gateway/src/sources/provider.rs:1833` 在转发客户端构建（`build_client_with_proxy`）中执行该优先级。因此「转发未执行/模型代理存了未执行」不再成立；传输域真实剩余缺口为 `serverPin` 未接入（见 §15.14.1 `transport.serverCa` 段末尾「`serverPin` 仍未接入」）与 mTLS 跨端真实联调限制，而非 B11 行的「转发未执行」。最新融合全局范围仍以 `DUAL-UPSTREAM-FUSION-ARCH.md` 与 `DECISIONS.md` D64–D81 为准。

### 3.2 本仓已落地、**不要重做**（避免「重复移植」）

- 预设表与 MIT 署名、自定义供应商、四协议槽位骨架（`slots`）、多 Key 池 + 权重 + 冷却、Key 池路由策略、`was` 改名史、`dedicatedPort`、`modelsUrl`、`logoDataUrl`、`userAgent` / `requestHeaders`、`includeNonChatModels`、模型 include / exclude / mapping、`proxyUrl`（探测用）。
- 统一网关：4 类供给源（`platform` / `external` / `upstream` / `provider`）、`SourceDriver` 接口、3×4 协议矩阵、候选计划 / Rest 冷却（`gateway_rests`）、来源 / 账号限流排队（全局 5 个参数）、13 个路由策略 + 自定义策略注册表（`routing_registry.rs`）、`group/` / `auto/` / 显式降级、Key 模型化（通配 / 正则 / 别名）与多窗口预算（`key_budget.rs`）、Key 权限账号范围、`was` 旧 id 授权兼容、错误信封归一、模型禁用、模型探测、思考档、隐私遮罩、路由决策台账、observers、外部平台目录。
- 凭据：上游账本整文件密封、Key 脱敏、备份加密信封、`apply` 漂移账本。
- 导入：本机 CLI 配置 opt-in 只读导入（codebuddy / grokbuild / omp）+ 开关后后台增量同步（默认关）。

---

## 4. 盘点 C：本仓现状 · 重叠 · 融合

### 4.1 三域现状（一句话）

- **账号域**：平台账号池 6 作用域（`wb-cn / wb-global / trae-cn / trae-global / qoder-cn / qoder-global`）+ 外部平台 3 家（豆包 / Loomy / 小浣熊）+ 上游账本 16 个适配位（`registry()`：ready 12 / config 3 / planned 1，`agy` planned 合规阻断）+ 账号页（卡片 / 表格、切换、权重、签到、回收站、备份等）。
- **供应商域**：`providers.json`（`ProviderRecord` 26 字段：基础 + `slots` + `keys`（3 字段）+ `routing` + `proxyUrl` + `modelFilters` + `was` + `dedicatedPort` 等）、`providers_presets.rs` 预设表、`src/v4/features/providers/`（表单 5 段：基础 / 模型与端口 / 槽位·代理·过滤 / 高级请求）、平台账号池只读投影（`providers-auth-binding.ts`）、独立端口。
- **网关域**：`gateway_sources.rs`（`SourceKind` 4 类）+ 12 个命名空间族合成 + `sources/{provider,upstream,platform,external}.rs` + `unified/{routes,config}.rs`（201KB+35KB）+ `pool/*`（选号 / 冷却 / 门控）+ `apikey.rs`（Key / 权限 / 模型集）+ `key_budget.rs` + `failover.rs` + `model_fallback.rs`。

### 4.2 同名服务重叠矩阵（融合结论）

| 服务 | 本仓已有 | cc-switch 授权中心提供 | 融合结论（推荐） |
|:--|:--|:--|:--|
| `claude` | 仅 Agent 接入目标（`agent_wiring` 的 claude）；无账号 | 官方多账号 + 快照切换 + 额度 | 账本新增 `upstream_providers` 条目 `claude`；**仅本地切换 + 额度**（不进网关，DP-4） |
| `codex` | Agent 接入目标；无账号 | ChatGPT OAuth 多账号 + 额度 + FAST + 重置额度 | 新增上游条目 `codex` + 命名空间 `codex`；**网关注入**（P0） |
| `copilot` | 上游账本（`api2_status=ready`）+ 设备码登录（已有） | GitHub OAuth（设备码 + GHE 域）+ Copilot token 续期 + 多账号 + 额度 | **升级现有 copilot 登录**（GHE / 多账号 / 续期）；同一账本同一命名空间 |
| `xai` → `grokbuild` | 上游账本（`config`）+ 本地配置发现 | xAI OAuth 设备流 + 续期 + 多账号 + 额度 | 给 `grokbuild` 加 `oauth` 凭据形态 + 网关注入（P0） |
| `kimi` | 上游账本（`ready`） | Kimi Code 设备码 + 原生文件锁定续期 + 额度 | 给 `kimi` 加官方登录登录流（新账号 `credentialKind=oauth-kimi`）；额度；网关沿用 `kimi-*` |
| `dsh` | Agent 接入目标（dsh 三件联动） | 单账号官方登录 + 钱包余额 | 新增上游条目 `dsh`（单账号）——**仅本地 + 额度** |
| `agy` | 上游账本（`planned`，合规阻断）+ Agent 接入目标 | 唯一可切换 keychain 的官方多账号 + 额度 | 只做本地登录切换 + 额度；**不进网关**（G14） |
| `workbuddy` | 平台账号池 `wb-cn` / `wb-global` + 上游账本 | 桌面端登录快照（国内 / 国际）+ credits 额度 | 账号页已管平台池；授权中心另管**桌面官方登录快照**（本地切换 + 额度）；两者在「服务聚合」里分组显示 |
| `qoder` | 平台账号池 `qoder-cn` / `qoder-global` + 上游账本 | Qoder CLI 官方多账号（按版本）+ 额度 | 同 WorkBuddy：授权中心管 Qoder CLI 官方登录；平台池不动 |
| `codebuddy` | 上游账本（`config`）+ 本地配置导入 | CodeBuddy CLI 官方登录（realm）+ 额度 | 给 `codebuddy` 加官方登录流；额度；网关沿用 `codebuddy-*` |

### 4.3 融合主线（五同，详版见 §4.5）

1. **一目录**：`upstream_providers::registry()` × `AGENT_PLUGINS` = 唯一 Agent 目录（20 个 Agent；后端 16 个适配位 + 3 个新适配位 `claude` / `codex` / `dsh`）。授权中心、账号页、供应商页、网关命名空间、额度页都从这一行取能力。
2. **一账号**：`upstream_accounts` 是唯一凭据账本；平台账号池 / 外部平台 / 上游 / 授权 在视图层合成同一个 `AccountView`；授权账号是同一批账号的新凭据形态。
3. **一管线**：`SourceKind` 仍 4 类；授权凭据是 `upstream` driver 的新凭据形态，与 Provider Key 一同产出 `Candidate`，走同一条五段管线。
4. **一套件**：`SourceCard` / `AccountRow` / `CapacityMeter` / `LoginFlowCard` 四个共享件覆盖全部页面（§5.10）。
5. **一条验收链**：capability manifest + `check:capabilities` 门禁 + 融合自检（§11.3）。

### 4.4 数据迁移与兼容

| 文件 / 契约 | 变化 | 兼容策略 |
|:--|:--|:--|
| `upstream_accounts`（密封账本） | 条目新增可选字段：`credentialKind` / `identity` / `secretKind` / `secretEnvelope` / `quota` / `native` / `needsRelogin` / `default` | 全部 `serde(default)`；旧条目读为 `credentialKind = manual`；版本号 `1 → 2` 仅写时升级；密封信封版本兼容迁移（旧明文 → 密封已有） |
| `upstream_providers.rs` `registry()` | 新增 3 条：`claude` / `codex` / `dsh`（`loginable: true`、`api2` 按 DP-4 设 false 或 codex true）；10 家原地加 `auth` 能力块（§5.2） | 旧 `registry()` 使用方按 `id` 查表，新增行不影响；`UpstreamProviderMeta` 新字段全部 `default` |
| `providers.json` | `version 1 → 2`；`ProviderRecord` 新增可选子对象 `meta / catalog / failover / limits / quota / pricing / request / transport / accountPool`、`keys` **原地扩字段**（无 `keysV2`） | 未知字段缺省；旧 `keys` 3 字段读为默认值；保存只写非默认；`providers::list` 仍默认脱敏 |
| `gateway_unified.json` | 无结构变化（仅解析优先级：provider 级 → 全局） | 读侧回退；未配置 = 全局值 |
| `gateway_sources.rs` | 自动多出 `codex` 命名空间（当 `upstream` 注册 `codex` 且 ready）；`claude` / `dsh` 进注册表但不进网关（按 DP-4） | `enabled_namespaces` 未知 id 静默忽略规则不变 |
| API 契约 | 新增命令须同步 5 处：core fn / server route / tauri command+invoke / `src/lib/api/*.ts` / demo 夹具 | `npm run check:api` + `check:exports` + 单测门禁 |
| 备份 / 导出 | 授权账号默认不进 `.buddy-backup`（DP-6） | 备份清单按 `credentialKind` 过滤；导入不覆盖本机授权账号 |

### 4.5 融合总纲「五同」—— 什么算融合、什么算拼凑

> 用户的原话：「需要确保功能能融合，不要显得东拼西凑的感觉」。落到工程上就是五条**唯一的线**：同一份服务目录、同一个账号投影、同一条网关管线、同一套共享组件、同一条验收链。评判标准：用户感知不到这是两套东西拼起来——同一份数据、同一种卡片、同一组按钮、改一处处处一致、删一处不残留。

| 同 | 唯一事实源 / 入口 | 复用的既有载体 | 明确不做（拼凑信号） |
|:--|:--|:--|:--|
| **一目录** | Agent 注册表：后端 `upstream_providers::registry()` 一行 = `id / name / kind / loginKinds / api2 / api2Status / checkin / accountScopes` + 新 `auth: Option<AgentAuthCapability>`（10 家有值，其内含 `gateway: { ns, injector }` 网关注入绑定）；前端 `AGENT_PLUGINS` 镜像同步 | 既有「Agent 插件」注册表（`src/v4/features/plugins/agent-plugins.ts`）+ `src/v4/features/shared/agent-registry.ts`；对齐门禁扩成 `check:capabilities` | ❌ 新建 `auth_center/registry.rs` 平行注册表；❌ 前端再写一套 `AUTH_SERVICES` 常量；❌ 再发明一套 service id（`xai` 落 `grokbuild`）；❌ 在 `auth` 之外再放第二个 `gateway` 字段 |
| **一账号** | core `accounts_overview(agent_id?)` 投影 → `AgentAccountsView { agentId, capacity, sections: { platform?, external?, ledger?, auth? }, accounts: AccountView[] }`；写操作仍走既有域函数 | `upstream_accounts` 账本（新增字段，同 id）、平台账号池、外部平台 API、`AccountRow` | ❌ 第 5 本 `auth_accounts.json`；❌ `/api/auth-center/*` 平行命令族；❌ 前端 `authStore` / 第二套 query key；❌ 授权账号在表格里再复制一份行 |
| **一管线** | `sources/{provider,upstream,platform,external}.rs` + `unified/*` + `pool/*`；四类来源统一产出 `Candidate` | 4 类 `SourceKind`、`Candidate`、`gateway_rests`、`failover`、`key_budget`、`sources/throttle` | ❌ `SourceKind::Auth`；❌ 授权独立限流器 / 独立选号循环 / 独立 token 池；❌ 只给授权账号写专属 `pace` 分支 |
| **一套件** | `src/v4/features/shared/`：`SourceCard`、`AccountRow`、`CapacityMeter`、`LoginFlowCard`、`useAgentAccounts`（§5.10） | 现有 v4 设计系统（`PageHeader` / `Toolbar` / `Card` / `EmptyState` / Accordion）与账号页既有行 | ❌ `AuthAccountRow` / `OfficialCard` / `SubscriptionSourceCard` 等平行组件；❌ 授权中心独立页面壳 / 独立样式表；❌ 供应商页为订阅来源单开一个分区 |
| **一条验收链** | `ProviderCapability` / `AuthCapability` manifest（Rust 常量，随 `POST /api/upstream/providers` 下发）+ `scripts/check-capabilities.cjs` | `check:api` 的「5 处对齐」模式；`check:agent-sources` 的三处对齐思路 | ❌ 表单暴露没有执行点的字段；❌ 文档写「支持」但没有测试名；❌ 后端目录加了能力块、前端镜像没跟 |

**融合自检（写完任一期都应全过；进 §11.3 验收）**

1. 新增一个授权服务 = 改 1 行 Agent 目录 + 1 个 adapter 文件，不改任何 UI 枚举 / 网关枚举 / 路由表。
2. 同一 Agent 的任一账号（平台 / 外部 / 上游 / 授权）只用 `AccountRow` 就能渲染；全仓只有一个账号行组件定义。
3. `useAgentAccounts(agentId)` 是唯一账号数据源；授权中心视图与表格视图拿到的是同一个数组，改一处两处同步（F-A30 从「两处同步」升级为「同一份」）。
4. 任一 Provider 扩展字段：表单控件 → core 校验 → gateway 执行点 → 测试名，四者齐全（manifest 缺一即门禁红）。
5. 授权账号在网关 / 额度 / Agent 绑定 / Key 账号范围里的表现，与 `api-key` 上游账号无差别（只有来源徽标不同）。
6. 「授权中心」字样只允许出现在 i18n 文案、视图枚举 / 查询参数常量（`view=auth`）与本文档；不存在 `auth-center` 专属的 core 模块、API 前缀、页面文件或组件。
7. 术语对齐 `VOCABULARY.md`（已冻结，不新增层级词）：「授权中心」只是账号页的**视图名**；服务键复用既有 Agent id；「平台 / 作用域 / 命名空间 / 来源 / 渠道」含义不动；`?view=` `?agent=` 属 L5 **视图参数**，不进 URL 路径段。

---

## 5. 目标架构

### 5.1 分层图（一目录在顶，三域读同一行；一管线在底，四类来源汇同一条河）

```
                ┌────────────────────────────────────────────────────┐
                │  Agent 目录（唯一事实源，upstream_providers::registry│
                │  ⇄ 前端 AGENT_PLUGINS 镜像；20 个 Agent = 20 个服务键）  │
                │  每行：id/name/kind/login/api2/checkin/accountScopes    │
                │       + auth 能力块（10 家，§5.2）+ gateway 命名空间      │
                └────────┬──────────────────────┬────────────────────┘
                         │ 读能力位              │ 读能力位
        ┌────────────────▼─────────┐   ┌────────▼─────────────────────┐
        │ 账号域（一个投影）           │   │ 供应商域（一个对象）              │
        │ 平台账号池 6 作用域 / 外部 3  │   │ providers.json（原地扩展，§5.5）   │
        │ upstream_accounts 唯一账本  │   │  meta/catalog/failover/limits/... │
        │  ├ api-key（既有）          │   │  keys[]（原地扩字段）             │
        │  ├ oauth（新：订阅登录）     │   │  accountPool → 引用 Agent 账号    │
        │  └ snapshot（本地切换，不入网关）│   └────────┬─────────────────────┘
        │ accounts_overview() 统一投影 │            │
        │  → 账号页三视图共用           │            │
        └────────────┬─────────────┘            │
                     │ Candidate（同一种）          │ Candidate（同一种）
        ┌────────────▼─────────────────────────────▼────────────────────┐
        │ 统一网关（一条五段管线，§5.4）                                       │
        │ Resolver → Planner → Gate → Outbound → Accounting              │
        │ 4 类 SourceKind：platform | external | upstream | provider       │
        │ 选号 / 冷却 / 限流 / 路由 / Key 权限 / 预算 / 用量 / 观测（只写一份）  │
        └───────────────────────────────────────────────────────────────┘
```

### 5.2 Agent 目录扩展（唯一服务目录；**不新建** `auth_center/registry.rs`）

**唯一事实源 = `upstream_providers::registry()` 的 `UpstreamProviderMeta`**：在原地加 `auth: Option<AgentAuthCapability>`（10 家服务有值，其余 `None`；网关命名空间与 injector 绑定就放在它的 `gateway` 字段里，**不再另设第二个 gateway 字段**）。前端 `AGENT_PLUGINS` 沿用现有「后端 registry ↔ 前端镜像」方式镜像同一块（`AgentPlugin` 加 `auth` 一个可选字段）；新增门禁 `check:capabilities` 强制三处对齐（Rust 目录 ↔ TS 镜像 ↔ capability manifest）。

授权中心模块（`modules/auth_center/`）只做**执行**（登录 flow 状态机 / 续期 / 原生槽切换 / 额度采集），服务清单、登录方式、能力位**全部从目录读**，自己**不存第二份服务表**。

```text
AgentAuthCapability {                       // 挂在 UpstreamProviderMeta.auth 上（10 行有值）
  order: 1..10,                             // = cc-switch authSectionOrder
  labelKey, iconRef,
  login: { deviceCode, browserPkce, pasteCallback, cliSignin, snapshotCollect, manual },
  credentialOwner: "self" | "cli" | "app" | "none",   // 续期归属（§2.4 不变量）
  refreshBeforeSec: 60 | 0,
  accounts: { multi: bool, default: bool, nativeSlot: "keychain" | "file-set" | "file-env" | "none" },
  switch: { requiresClosed, reLogin, terminalEntry },
  quota: { kind: "windows" | "credits" | "wallet" | "none", resetCredits?, fastMode? },
  gateway: Option<{ ns: "codex" | "copilot" | "kimi" | "codebuddy" | "grokbuild", injector }>,
  platforms: { win, macos, linux: "full" | "partial" | "none", headless: "browser-only" | "none" },
  quotaAdapter: "codex" | "copilot" | … ,  // 一个名字 = modules/auth_center/adapters/<name>.rs（纯函数 + fixture）
}
```

- **新增 3 行 Agent**：`claude`、`codex`、`dsh`（`kind: "client"`，`auth: Some`，`api2` 按 DP-4）；既有 `copilot / grokbuild / kimi / codebuddy / agy / workbuddy / qoder` 原地补 `auth` 块（`api2_status` 需要时调整）。
- **不出现第二套 service id**：`xai` 在目录 / 账本 / 网关里一律 `grokbuild`（展示名「xAI / Grok Build」）；`auth` 能力位里也不放单独 `service` 字段，账号靠 `agent_id` 归属。
- **`authSectionOrder` 的排序 / 隐藏 / 置顶** = 前端偏好（localStorage，L5 视图参数），默认顺序取 `order`，不需要后端接口。
- **cc-switch 的 `visibleApps`** 映射为本仓既有 `agent_wiring` 关联客户端列表与 Agent 卡片，不另造字段。
- **能力 chip**：`auth` 有值 ⇒ 账号页 / 目录卡显示「官方登录」chip；`api2 == ready` ⇒ 显示「2API」；`gateway` 有值 ⇒ 显示「网关」。全部来自同一行。

### 5.3 账号账本扩展（`upstream_accounts` 条目 v2，JSON 示意）

```jsonc
{
  "id": "acc_...",
  "agentId": "codex",                     // 既有字段：服务键 = Agent 目录 id，不新增 service 字段
  "credentialKind": "oauth",              // api-key | oauth | snapshot | manual（既有条目缺省 manual）
  "identity": { "login": "a@b.com", "plan": "pro", "org": null, "edition": "cn" },
  "secretKind": "codex-oauth",            // adapter 名（决定如何续期/注入）
  "identityValid": true, "needsRelogin": false, "lastError": null,
  "expiresAt": 1790000000,                // 仅展示
  "default": true,                        // 该 Agent 的默认账号（替代独立 default 表）
  "weight": 1, "enabled": true,
  "quota": {                              // 最后已知（缓存）；不含凭据
    "plan": "pro",
    "windows": [ { "id": "5h", "used": 12.5, "limit": 100, "resetAt": 1790000000 } ],
    "credits": { "balance": 120.5, "resetCredits": 2 },
    "fetchedAt": 1790000000, "source": "platform"
  },
  "native": { "slot": "file-set", "lastSwitchedAt": null, "inUse": false }
}
```

- **凭据不出现**在列表 / 任何 API 返回值中（只给 `hasSecret` / `login` / `plan`）；秘密部分在密封账本的 `secretEnvelope` 内按 adapter 自定义编码。
- **默认账号**每 Agent 至多 1 个，由 `default: true` 表达；与 `update_weight` 同款原子写实现。
- **`quota` 与既有 `quotaLimit / quotaUsed / quotaResetAt` 的关系**：后者继续表示「本仓配置的静态配额（次数 / 金额上限）」，授权中心回传的平台窗口 / credits 存进 `quota` 缓存；`CapacityMeter` 读取两者合成的 `CapacityView`，不混写同一字段。

### 5.4 网关集成（一条五段管线，所有新能力只挂现有钩子）

**a) 唯一管线：`Resolver → Planner → Gate → Outbound → Accounting`**

| 段 | 现有落点 | 统一数据形态 | 本次挂上的钩子（授权中心 + Provider 扩展） |
|:--|:--|:--|:--|
| ① **Resolver** | `gateway_namespace.rs`、`sources/*`、`unified/routes.rs` | 模型名 → 命名空间 → `SourceSpec` → 候选集 `Candidate { source, sourceId, agentId?, providerId?, accountId?, keyId?, weight, limits, quota }` | 新命名空间 `codex`；`provider.accountPool` 决定该 provider 吸收哪个 Agent 的授权账号；`failover.fallback` 在 routes 之后展开 |
| ② **Planner** | `pool/pick.rs`、`routing_registry.rs`、`sticky.rs`、`failover.rs`、`model_fallback.rs` | 候选排序 / 过滤（唯一实现） | `routing`（策略名，既有）+ `failover.*`（fallback / sink / useFirst / noStandIn / affinity / patience / firstToken）；`quota.windows` 供 `pace / usage / expiring` 排序；`limits.maxAccounts` 截断 |
| ③ **Gate** | `pool/gate.rs`、`gateway_rests`、`sources/throttle`、`key_budget.rs` | 逐候选准入（唯一实现） | `limits.*` 覆盖全局 5 参数；`quota.*` 回退；账号级 `accountCaps / windowCaps / amounts`；Key / Provider 级 `keySpendCaps / budget` |
| ④ **Outbound** | `sources/{provider,upstream,...}.rs` 发包层、`outbound/*`、`upstream_http.rs` | 发请求（唯一实现） | injector（`oauth` 账号取运行期 token）；`request.*`（extraBody / headers / stream / tools…）；`transport.*`（proxy / TLS / http1 / 证书）；`slots.*` 端点到真转发 |
| ⑤ **Accounting** | usage 账本、`credit_ledger`、路由决策台账、`quota` 缓存 | 记账 / 观测（唯一实现） | `pricing.*`（倍率 / 计费窗口 / 免费）；用量回写 `quota` 与告警；`failover` 统计；授权额度刷新任务 |

> **候选统一**：`Candidate` 只增源头信息字段（`agentId / providerId / accountId / keyId`）。不管候选是 Provider 的多 Key、上游 2API 账号、平台池账号还是 OAuth 授权账号，进入 Planner 之后**只是 `Candidate`**——限额 / 冷却 / 路由 / 记账没有第二套分支。授权中心不新增 `SourceKind`（仍 4 类）、不新增独立限流器。

**b) 候选来源**：`sources/upstream.rs` 选号前增加 `credentialKind` 过滤：

- `needsRelogin = true` / 过期且无 refresh → 跳过（与「凭据失效」同类处理，写 `lastError` 不冷却）。
- `oauth` 类账号：请求前由 **injector** 换取运行期 token（内存缓存；到期前 60s 刷新；刷新失败 → `needsRelogin` + 跳过）。
- `snapshot` 类账号：**不进网关**（除平台池自己的账号）。
- 账号级封顶（P4，`accountCaps` / `windowCaps`）超限跳过并标记 rest 至窗口重置；`amounts` 金额封顶按 usage 账本聚合。

**c) injector（3 家 + 本仓补 kimi；全部注册在 Agent 目录 `auth.gateway.injector` 名下）**：

| injector | 账号 | 取 token | 注入 | 失效处理 |
|:--|:--|:--|:--|:--|
| `copilot` | GitHub OAuth（GHE 域） | GitHub access → Copilot token（缓存，60s 前刷新） | 对应上游 base / `Authorization` / Copilot 头（复用本仓 copilot 适配位） | 401 → 刷新一次 → 仍 401 标 `needsRelogin` |
| `codex_oauth` | ChatGPT access+refresh+id | 刷新前 60s | `chatgpt.com/backend-api/codex` + `chatgpt-account-id` + 协议转换 | 同上；保留 `service_tier=priority`（FAST）与重置额度 |
| `xai_oauth` | xAI OAuth | 60s 前 | xAI API / Grok Build 端点 + OIDC 验证的 token | 同上 |
| `kimi` | Kimi Code（原生文件） | 跨进程锁内刷新（只为请求 / 额度） | `kimi-*` 现有 base + Bearer | 失败标 `needsRelogin` |

**d) 额度感知选号**：`quota.windows` 参与 `pace` / `usage` / `expiring` 策略的排序键（窗口剩余比例最低者靠后 / 耗尽则 rest 至 `resetAt`）；这是现有 `pace` 选号（已有账号额度 / 续期 / 权重感知）的自然延伸，不新增策略、不改 `routing_registry`。

**e) 命名空间**：`codex` 新登记进 `upstream` 合成注册表；`copilot-*` / `kimi-*` / `codebuddy-*` / `grokbuild-*` 不变；命名空间集合仍从 Agent 目录派生（`auth.gateway.ns`），不手写第二张表。Key 的 `scope_accounts` 用同一 `account id`，授权账号天然被现有权限系统覆盖。

**f) 网关错误 / 冷却**：401 走「凭据失效」，429 走 `Retry-After`，额度耗尽走 rest（reason=`quota`）——沿用 `gateway_rests`，只新增 `source = auth` 原因位（若需要）。

### 5.5 供应商 `ProviderRecord` 原地扩展（不叫 v2、不出现补丁式命名）

> 顶层既有 26 字段**一个不删、不搬家**，旧字段语义不变。新能力按**能力域**放进可选子对象（DP-7）；命名全部取自 magpie 域词或本仓既有词，**不出现 `routingV2` / `keysV2` 这种「第二版」痕迹**。JSON 全 camelCase，与前端现有 `GatewayProvider` 契约一致。

**先看旧字段去留（同一件事绝不留两个字段）**

| 既有字段 | 处置 | 唯一读取方 |
|:--|:--|:--|
| `keys: [{apiKey,weight,enabled}]` | **原地扩字段**（`id? / name? / protocol? / plan? / models? / proxy? / caps? / spendCap?`，全部 `serde(default)`） | `pool/pick` + `key_budget` |
| `routing: Option<String>` | 不动 = **Key / 账号池的选号策略名**（`routing_registry` 13 策略 + 自定义） | `routing_registry` |
| `proxyUrl` | 保留；`transport.proxy` 未设时它就是转发代理（顺手修掉「存了不生效」） | `sources/http_client` |
| `models` / `modelsUrl` / `includeNonChatModels` / `modelFilters` / `modelProxies` | 保留；与 `catalog.*` 合并解析为一个 `ResolvedCatalog`，UI 只读解析结果 | `catalog_probe` / `routes/models` |
| `slots.*.params` / `requestHeaders` / `userAgent` / `apiFormat` | 保留；`request.*` 在其上叠加，不另起同名开关 | `outbound/*` |
| `was` / `presetId` / `logoDataUrl` / `dedicatedPort` / `notes` / `lastTest*` | 保留；`meta.gave` 与 `was` 合并解析为改名链 | `providers.rs` / 列表投影 |

**最终结构（新增均为可选子对象；`accountPool` 是唯一的账号关联入口）**

```text
ProviderRecord {
  // —— 既有 26 字段（不动；keys 扩字段后仍是同一个 keys）——
  id, name, baseUrl, apiKey, apiFormat, models, presetId, enabled, notes,
  createdAt, updatedAt, lastTestedAt, lastTestStatus, dedicatedPort, modelsUrl,
  logoDataUrl, userAgent, requestHeaders, includeNonChatModels, slots, proxyUrl,
  modelProxies, modelFilters, keys[], routing, was,

  // —— 新增可选子对象（按能力域；无 *V2）——
  meta?:      { website?, keysUrl?, iconFrom?, hidden?, gave? },
  catalog?:   { listOff?, unlisted[], picked[], delisted[], refreshEverySec?, freeOnly?,
                bestInFamily?, contexts{}, families{}, aliases{}, effortOverrides{},
                priceOverrides{} },
  failover?:  { fallback[], sink?, useFirst?, noStandIn?, affinityTtlMs?,
                patienceMs?, firstTokenTimeoutMs? },          // B5 故障转移与首字门槛
  limits?:    { maxConcurrency?, maxAccounts?, accountConcurrency?, queueLimit?,
                queueWaitMs?, maxRpm?, maxSessions?, maxImages?,
                quotaRestSec?, quotaResetAt?, restCap?, limitRestOff? },
  quota?:     { balanceProbe{ url?, path?, method?, token?, auth?, keyOwnBalances? },
                budget?, keySpendCaps{}, alerts[], warmupDaily?, checkin? },
  pricing?:   { priceRate?, countFree?, billing?, rateWindows[] },
  request?:   { extraBody{}, replyHeaders{}, passHeaders[], passErrors?, streamOff?,
                searches?, codexAsSent?, flex?, promptAsWritten?, additionalTools{},
                nativeCompaction?, pinUpstream?, imageFilesOff?, unredacted? },
  transport?: { proxy?, insecureTls?, http1?, clientCert?, clientKey?, serverCa?, serverPin? },
  accountPool?: { agentId: "codex" | "copilot" | "grokbuild" | …,   // 引用哪个 Agent 的账号池（不复制账号）
                  scopes?: [], accountIds?: [], accountCaps{}, windowCaps{}, amounts{},
                  accountModels{}, accountProxies{}, autoSwitch?, keepLogin? },
}

ProviderKey {                      // 同一个结构原地扩，不另起 keysV2
  apiKey, weight, enabled,         // 既有 3 字段
  id?, name?, protocol?, plan?, models[]?, proxy?, caps?, spendCap?   // 新（全部 default）
}
```

**解析规则（写进 core 单一函数 `ProviderRecord::resolve()`，gateway / UI / 校验共用同一结果）**：

1. **优先级**：`provider.<field>` → `gateway_unified.<全局 field>` → 内置默认。`accountPool` 缺省时按 Agent 目录 `auth.gateway` 推导（有 `gateway` 的 OAuth 账号默认入池；`snapshot` 永不入池）。
2. **单一事实源**：同一语义只有一个存处——Key 级字段只在 `keys[]`，供应商级默认只在 `failover / limits / quota`；旧字段只作为兼容输入，保存时按上表折叠，不再回写两份。
3. **校验**：core 保存时全量校验（范围、枚举、URL、相互依赖）；`[code]` 错误码前缀沿用现约定。
4. **脱敏**：`quota.balanceProbe.token`、`transport.clientKey`、`keys[].apiKey` 统一走 `mask_secret`；回传掩码按 `provider_key_masked` 拒绝。
5. **未知字段**：忽略（serde default），升级不丢用户配置。
6. **生效**：`capability manifest` 里每个字段必须登记「表单控件 → 网关执行点 → 测试名」，缺一不许进表单（门禁 `check:capabilities`；v1 的 `modelProxies` 教训：不开放存了不生效的字段）。

### 5.6 magpie 能力 → 网关执行点（对照表）

| 能力（magpie 字段） | 落点（bundle） | 执行点（本仓） | 阶段 |
|:--|:--|:--|:--|
| `routing` / `fallback` / `sink` / `useFirst` / `noStandIn` | 既有 `routing`（策略名）+ 新 `failover` | 管线 Planner：`unified/routes.rs` 选路、`failover.rs`、`model_fallback.rs`、`pool/pick.rs` | P4 |
| `affinity` / `patience` / `firstToken` | `failover` | 管线 Planner：`sticky.rs`、`state.rs` 请求超时、`failover.rs` | P4 |
| `maxConcurrency` / `maxAccounts` / `accountConcurrency` / `queueLimit` / `queueWait` / `maxRPM` / `maxSessions` / `maxImages` | `limits` | `unified/config.rs` 现有 5 个全局参数 → 加 provider 覆盖；`pool/gate.rs`、`sources/throttle.rs`、`lock.rs`、`sticky.rs` | P4 |
| `quotaRest` / `quotaResetAt` / `restCap` / `limitRestOff` | `limits` | `gateway_rests`、`pool/gate.rs`、`failover.rs` | P4 |
| `models` / `noModels` / `listOff` / `unlisted` / `delisted` / `refreshEvery` / `freeOnly` / `bestInFamily` / `contexts` / `family` | `catalog` | `catalog_probe.rs`、`routes/models.rs`、`model_capability.rs`、`disabled_models.rs` | P3/P4 |
| 模型偏好（别名 / 思考档 / 价格覆盖） | `catalog.aliases/effortOverrides/priceOverrides` | `model_route.rs`、`outbound/effort.rs`、`usage_stats_pricing` | P4 |
| `priceRate` / `countFree` / `billing` / `rateWindows` | `pricing` | `usage_stats_pricing` / `credit_ledger` / 额度页成本 tab | P4 |
| `headers` / `extraBody` / `passHeaders` / `replyHeaders` / `passErrors` / `streamOff` / `searches` / `flex` / `promptAsWritten` / `additionalTools` / `codexAsSent` / `nativeCompaction` / `pinUpstream` / `imageFilesOff` | `request` | `outbound/mod.rs`、`outbound/sanitize.rs`、`outbound/prompt.rs`、`protocol/*`、`error.rs` | P4 |
| `proxy` / `accountProxies` / `insecureTLS` / `http1` / `clientCert` / `clientKey` / `serverCA` / `serverPin` | `transport` | `sources/http_client.rs`、`upstream_http.rs`、`upstream_tls.rs`、`sources/provider.rs` | P4/P6 |
| `balanceURL` / `balancePath` / `balanceMethod` / `balanceToken` / `keyBalanceAuth` / `keyOwnBalances` | `quota.balanceProbe` | `credits_refresh.rs`、`unified/routes.rs` 余额状态 | P5 |
| `budgets` / `keySpendCaps` / `quotaGroups` / 额度告警 | `quota` | `key_budget.rs`、`quota_alert`（新）、额度页 | P5 |
| `checkin` / `warmupDaily` / `topUpRate` / `rateReadHours` / `keyRateFactors` / `endpointPriceRates` | `quota` / `pricing` | `upstream_providers` 签到计划（扩展）、定时任务模块、`usage_stats_pricing` | P5/P6 |
| `accountCaps` / `windowCaps` / `amounts` / 账号模型限定 / `accountProxies` | `accountPool` + 账号行 | `upstream_accounts` 字段 + `pool/gate.rs` + `upstream.rs` | P4 |
| `balance` / 额度 / `rate` 的厂商探针 | 适配器表 | `modules/provider_adapters/*`（每家一个文件，纯函数 + fixture） | P5 |
| 导入（cc-switch / Claude Code / Codex / Alma / 剪贴板） | `importers/` | `modules/providers_import.rs` + CLI 既有 `local_import` 模式 | P6 |
| `icon` / `website` / `keysUrl` / `hidden` / `iconFrom` / `gave` | `meta` | `providers_presets.rs` + 图标库 + 列表过滤 | P3 |

> **不做「厂商特判写进 core」**：余额 / 签到 / 额度探针按 `ProviderAdapter` 表（每家一个模块），core 只调 trait。

### 5.7 账号域融合 —— 一个页面、三种视图、一个投影

```
账号（既有 AccountsPage，一个页面壳）
├─ 顶栏：[视图] 服务视图 ｜ 授权中心 ｜ 表格      （?view=service|auth|table，L5 视图参数）
├─ 数据：同一个 useAgentAccounts() → core accounts_overview()（按 Agent 分组，每组分来源 section）
│
├─ 服务视图（默认）：20 个 Agent 的 SourceCard 网格（沿用现有 Agent 筛选 + 搜索）
│   └─ SourceCard(agent)
│       ├─ 头部：Agent 图标 / 名 / 能力 chips（官方登录 · 2API · 签到 · 网关）
│       ├─ 来源 section（有才显示，顺序固定：平台账号池 → 授权登录 → 上游 2API → 外部额度）
│       │   ├─ AccountRow × N（同一组件：身份 · 套餐 · 来源徽标 · 默认 · 在用 · CapacityMeter · ⋯）
│       │   └─「+ 添加」按钮（= 该 Agent 的主登录动作；有哪些动作由 Agent 目录能力位决定）
│       └─ 空态：说明 + 可执行按钮
│
├─ 授权中心视图（= 服务视图的预设筛选：Agent.auth ≠ None，按 auth.order 排序）
│   ├─ 工具条：全部刷新 ｜「登录时自动打开浏览器」「登录后自动查询额度」｜ 管理显示/排序
│   ├─ 复用 SourceCard(agent)：只渲染授权相关 section；账号行仍是同一个 AccountRow
│   │   额外动作（设为默认 / 切换 App / 重新登录 / 打开终端 / 删除）由能力位开关，不写 10 份专属行组件
│   └─ 底部：本机说明「凭据只存本机，不进备份、不上传」
│
└─ 表格视图（既有扁平表）：加「来源」列（平台池 / 授权 / 上游 / 外部）；授权行点「管理」跳 ?view=auth&agent=x
```

- **一个数据源**：`useAgentAccounts()` 合并四个子域返回 `AgentAccountsView[]`；授权中心视图与表格视图只是过滤条件不同，**同一数组**，改一处两处同步（F-A30 从「两处同步」变成「同一份」）。
- **同 Agent 多来源不混池**：WorkBuddy 组内「平台账号池（2API 调度）」与「桌面官方登录（授权快照）」是两个来源 section，各有来源徽标；前者进 `wb-*` 命名空间，后者永不进网关。
- **额度页**：容量一律用同一个 `CapacityMeter`；授权账号窗口 / credits 从 `quota` 缓存读，不再单独画一套订阅卡。
- **深链**：`#/v4/accounts?view=auth&agent=codex`（VOCABULARY L5 视图参数，不进 URL 路径段）。

### 5.8 供应商域融合 —— 一个来源网格、一个表单

- **`供应商` 页 = 一张 `SourceCard` 来源卡网格**（唯一组件，按 `kind` 徽标区分，**不另设「订阅来源」分区**）：
  | kind | 卡片 | 来源数据 | 可编辑性 |
  |:--|:--|:--|:--|
  | `provider` | 用户自定义 / 预设供应商（既有） | `providers.json` | 可编辑（表单） |
  | `platform` | 平台账号池投影（既有 `kind="platform"`） | 平台账号池 | 只读 → 跳账号页 |
  | `subscription` | 授权服务官方卡（每服务 1 张，卡内账号行 = `AccountRow`） | `accounts_overview` | 只读 → 动作写授权数据（设为默认 / 切换 App） |
  | `external` | 外部额度平台（豆包 / Loomy / 小浣熊） | 外部平台 | 只读 → 跳外部额度 |
  | `upstream` | 上游 2API 渠道概览（若有） | `upstream_accounts` | 只读 → 跳账号页 |

  顶部筛选 chips：全部 / 可编辑 / 平台 / 授权订阅 / 外部；空态统一指向「添加供应商」或「账号 → 授权中心视图」。
- **表单（`ProviderFormDrawer`）就地重组为 5 段**（旧字段留在原段，只追加新域，不新增抽屉层级）：
  1. **基础与身份**：既有「基础信息」+ `meta.*`
  2. **模型与目录**：既有「模型与端口」+ `catalog.*`
  3. **密钥与代理**：既有「协议槽位 · 代理 · 模型过滤」+ `keys[]` 扩字段 + `transport.*`
  4. **账号池**：`accountPool.*`（引用 Agent 账号池；账号行直接复用 `AccountRow` 只读形态）
  5. **路由 · 限额 · 额度 · 请求 · 定价**（折叠区）：`failover.*` + `limits.*` + `quota.*` + `request.*` + `pricing.*`
  - 每段底部「生效预览」：`ProviderRecord::resolve()` 的最终值（全局 vs 供应商覆盖）。
- **`网关` 页**：命名空间列表多出 `codex`；`copilot-* / kimi-* / codebuddy-* / grokbuild-*` 的账号数与账号池行来自同一 `accounts_overview`（来源徽标「授权」）；Key 权限「账号范围」列表不用改（同一 `accountId`）。
- **`Agent 绑定`**：新命名空间 `codex/*` 出现在可选项；「使用官方登录」= 跳到 `?view=auth&agent=x`。
- **`额度` 页**：同一个 `CapacityMeter`；供应商预算 / 余额卡（P5）与平台池 / 授权账号同列展示。

### 5.9 官方账号卡 → 本仓的映射（同一张 `SourceCard`）

cc-switch 的「官方卡」存在于每个 App 的供应商列表（App 级隔离）。本仓的 `供应商` 页是全局单表，因此映射为：

| cc-switch | 本仓（推荐） |
|:--|:--|
| 每账号一张官方卡（绑定不可变） | **每服务一张 `SourceCard(kind=subscription)`**；卡内账号行 = `AccountRow`（默认 / 在用 / 额度）；卡不可编辑、不可删（由授权中心管理）；点账号上的「使用」写 `default` 或触发切换 |
| 卡删除提示影响清单 | 删除账号前的 impact 清单（被哪些 Key / Agent 绑定 / 供应商引用，`accounts_remove_preview`） |
| 卡与 App provider 列表混排 | 与 `provider` / `platform` / `external` 卡**同一网格混排**（chips 过滤）；网关命名空间概览里也复用同一张卡 |
| Kimi 原生卡 / Qoder 官方卡 / DSH 单卡 | 同样作为该服务的 `SourceCard(kind=subscription)`（DSH 只有 1 行） |

### 5.10 共享件清单（一套件；新页面只能拼这些）

| 共享件 | 位置（新增 / 既有） | 消费方 | 数据来源 |
|:--|:--|:--|:--|
| `SourceCard`（= Agent 来源卡） | `src/v4/features/shared/source-card/`（新，基于既有 `Card`） | 账号页三视图 / 供应商页 / 网关命名空间概览 / 额度页 | `AgentAccountsView` / Provider 列表 |
| `AccountRow` | `src/v4/features/shared/account-row/`（从现有账号行抽出） | 账号页 / 授权中心视图 / 订阅卡内 / 账号池只读列表 | `AccountView`（四域联合） |
| `CapacityMeter` | `src/v4/features/shared/capacity-meter/`（新） | 账号行 / 额度页 / 订阅卡 / Provider 预算 | `quota` 缓存 / `budget` |
| `LoginFlowCard` | `src/v4/features/shared/login-flow/`（新） | 授权中心视图 / 任何需要登录的 Agent | `accounts/login/*` |
| `ProviderField`（manifest 驱动渲染） | `src/v4/features/providers/form/`（改造既有表单） | 供应商表单 5 段 | `capability manifest` |
| `useAgentAccounts(agentId?)` | `src/lib/api/accounts.ts` + query hook（新） | 全部账号 UI | `POST /api/accounts/overview` |
| `useAgentCatalog()` | `src/lib/api/upstream-accounts.ts`（既有接口扩字段） | Agent 目录 / 能力位 / 登录方式 | `POST /api/upstream/providers` |

---

## 6. API 契约（新增 / 变更）

> 所有新命令遵循双通道：core 函数 → `buddy-switch-server/src/api/*.rs`（HTTP）→ `src-tauri/src/commands/*.rs` + invoke 登记 → `src/lib/api/*.ts` `call()` / `ROUTES` → demo 夹具；门禁 `npm run check:api` / `check:exports` / `check:scope`。

### 6.1 账号域统一接口（**不新建** `/api/auth-center/*` 命令族）

> 读：一个总览接口（四域合成投影）；写：统一挂在既有 `/api/upstream/accounts/*` 族下；既有 `/api/upstream/device/{start,poll}`（copilot 设备码）保留为 `accounts/login/{start,poll}` 的兼容别名并逐步收口。全部走 `check:api` 5 处对齐。

**读（1 个总览；替代「auth_center_services + auth_center_list」两个平行接口）**

| 命令 | HTTP | 入参 | 出参 |
|:--|:--|:--|:--|
| `accounts_overview` | `POST /api/accounts/overview` | `{ agentId? }` | `{ agents: AgentAccountsView[] }`；`AgentAccountsView = { agentId, capacity, sections: { platform?, external?, ledger?, auth? }, accounts: AccountView[] }`；`AccountView` 脱敏：`id / agentId / credentialKind / identity{login,plan,org,edition} / default / inUse / nativeSlot / needsRelogin / expiresAt / quota / hasSecret` |

**写（沿用 `/api/upstream/accounts/*`；✚ = 新增动作，其余签名不变）**

| 命令 | HTTP | 入参 → 出参 |
|:--|:--|:--|
| ✚ `accounts_login_start` | `POST /api/upstream/accounts/login/start` | `{ agentId, method, options? }` → `{ flowId, kind: device｜browser｜paste｜cli｜snapshot, url?, userCode?, verifyUrl?, expiresAt? }`；`method` 取 Agent 目录 `auth.login` 能力位 |
| ✚ `accounts_login_poll` | `POST /api/upstream/accounts/login/poll` | `{ flowId }` → `{ status: pending｜done｜error｜expired, accountId?, error? }`（copilot 旧 `/api/upstream/device/poll` 为别名） |
| ✚ `accounts_login_submit` | `POST /api/upstream/accounts/login/submit` | `{ flowId, codeOrUrl }` → 同 poll（粘贴回调 / 授权码） |
| ✚ `accounts_login_cancel` | `POST /api/upstream/accounts/login/cancel` | `{ flowId }` → `{ ok }` |
| ✚ `accounts_collect` | `POST /api/upstream/accounts/collect` | `{ agentId }` → `{ accountId }`（显式收录当前登录，不自动） |
| ✚ `accounts_set_default` | `POST /api/upstream/accounts/set-default` | `{ agentId, accountId }` → `{ ok }`（每 Agent 至多 1 个默认） |
| ✚ `accounts_switch_app` | `POST /api/upstream/accounts/switch-app` | `{ agentId, accountId }` → `{ ok, requiresRestart, appRunning? }`（需关 App：运行中返回 `app_running`） |
| ✚ `accounts_relogin` | `POST /api/upstream/accounts/relogin` | `{ accountId }` → 同 login/start（同一行刷新凭据，保留绑定与统计） |
| ✚ `accounts_remove_preview` | `POST /api/upstream/accounts/remove/preview` | `{ accountId }` → `{ impact: { isDefault, inUse, providerRefs[], agentBindings[], keyScopes[] } }` |
| ✚ `accounts_remove` | `POST /api/upstream/accounts/remove` | `{ accountId }` → `{ ok }`（先 preview 再确认；只删本机保存的登录） |
| ✚ `accounts_quota_refresh` | `POST /api/upstream/accounts/quota/refresh` | `{ accountId?, agentId?, all? }` → `{ refreshed }` |
| ✚ `accounts_open_terminal` | `POST /api/upstream/accounts/terminal` | `{ accountId }` → `{ ok }`（仅 `auth.switch.terminalEntry` 服务，如 Claude） |
| 既有 `add / list / delete / set-disabled / update-weight / update-weights` | `/api/upstream/accounts/*` | 签名不变；`list` / `add` 返回值只新增可选字段；`delete` 与 `accounts_remove` 共用同一 core 函数，不出现两条删除路径 |

- **视图偏好不建接口**：排序 / 隐藏 / 置顶 /「登录时自动打开浏览器」/「登录后自动查询额度」= 前端偏好（localStorage），属 VOCABULARY L5 视图参数；`auth.order` 只是默认顺序。
- **`api/auth_center.rs` 不单独建**：新动作加进既有 `api/upstream_accounts.rs`（或重命名出的 `api/accounts.rs` 统一门面），前端新 API 文件 `src/lib/api/accounts.ts` 只放 `accounts_overview` + `accounts_login_*` 等，与既有 `upstream-accounts.ts` 合并导出一个模块，不出现两份账号 API 客户端。

### 6.2 供应商扩展（扩展现有 `api/providers.rs` + `modules/providers.rs`，无平行命令族）

- 既有 `providers.list/save/delete/test/models` 请求 / 响应保持向后兼容；新子对象随 `GatewayProvider` 一起读写（旧字段一个不改、不删；`keys[]` 只多可选字段）。
- `POST /api/upstream/providers`（Agent 目录）返回值每行新增 `auth` 能力块（含 `gateway: { ns, injector }`，`AgentAuthCapability` 原样下发；前端 `AGENT_PLUGINS` 由 `check:capabilities` 校验镜像一致）；**不新增 services 列目录接口**。
- 新命令（P4–P6）：`providers_balance_probe`（单次余额探测）、`providers_usage_probe`、`providers_budget_status`、`providers_models_refresh`、`providers_checkin`、`providers_warmup_now`、`providers_import_preview/apply`（`source: cc-switch | claude-code | codex | alma | clipboard | link`）。
- `providers.save` 校验升级：新字段范围 / 依赖校验；对 `slots.*` / `keys[]` / 新 secret 字段统一脱敏与掩码拒绝；保存后由 `ProviderRecord::resolve()` 回给前端「生效预览」。

### 6.3 门禁同步清单

`scripts/check-api-contract.cjs` 的 5 处对齐：① core fn；② server route；③ Tauri command + `invoke_handler`；④ `src/lib/api/*.ts` 的 `call()` + `ROUTES`；⑤ `screenshot-demo.ts` / demo 夹具。另：`check:scope`（作用域注册）、`check:exports`（导出契约）、`check:primary`（主按钮，若新增页面）、`check:drawers`（若新增抽屉）、`check:platforms`（若改 platform manifest；本期不改）、**✚ `check:capabilities`（新：Rust Agent 目录 ↔ 前端 `AGENT_PLUGINS` ↔ capability manifest ↔ 测试名 四处对齐；缺一即红）**。

---

## 7. 前端信息架构与交互

### 7.1 账号页

- 视图切换在页头右侧分段控件：**服务视图 / 授权中心 / 表格**，当前视图写 `?view=`（L5 视图参数，不进路径）；默认 `service`；深链 `#/v4/accounts?view=auth&agent=codex` 可用。
- 三视图共用 `useAgentAccounts()` 与共享件（§5.10）；授权中心视图只做「过滤（`auth ≠ None`）+ 工具条（全部刷新 / 两个偏好开关 / 管理显示排序）」，**没有独立页面壳、独立样式、独立状态**。
- 授权中心视图默认顺序取 Agent 目录 `auth.order`（= cc-switch `authSectionOrder`）；「管理显示/排序」= 偏好抽屉（隐藏 / 置顶 / 拖动），存 localStorage。
- 无障碍：所有动作可键盘；状态不只靠颜色（「待重登」文字徽标）；登录进行态 `aria-live`。

### 7.2 交互细节（逐条对 F-A 清单）

- 添加账号：点「+ 添加账号」→ 按服务给出可选登录方式（设备码 / 浏览器 / 粘贴 / CLI / 收录当前）；选择后进入进行态卡片（步骤 + 链接 / 验证码 + 重开 + 取消）。
- 设备码卡片：`userCode` 可点复制；`verifyUrl` 主按钮「打开页面」；自动轮询（退避 3s → 5s）；过期可重开。
- 切换 App：按钮在 `requiresClosed` 且检测到 App 运行中时禁用并给「关闭 App 后重试」；成功后 toast「已切换，重启 <App> 生效」。
- 删除：先展示影响清单（默认账号会移交给谁 / 多少个 Key 或绑定引用），确认文案逐字沿用 cc-switch 的边界表述。
- 额度单元：`used / limit` + 重置倒计时 + 最后更新时间；点 ↻ 单账号刷新；`全部刷新` 强制查平台。

### 7.3 供应商表单

- `ProviderFormDrawer` 就地重组为 §5.8 的 5 段（不新增抽屉层级）；字段由 `capability manifest` 驱动渲染（`ProviderField`），每个控件带「作用域 + 生效预览」。
- 每个新增字段：帮助文案短句（≤ 40 字）+ 生效范围提示（「全局默认 8 → 本供应商 2」）；未登记 manifest 的字段不渲染。
- 复杂编辑（Key 扩字段 / 账号封顶 / 余额探测 / 请求体）用嵌套小抽屉，遵守 `check:drawers` 注册。
- 保存前预检 + 后端权威校验；错误摘要可聚焦（沿用 v15 交互）。

### 7.4 供应商页 / 网关页 / 额度页 / Agent 绑定

- 供应商页：唯一来源卡网格 `SourceCard`（5 种 kind，chips 过滤）；授权订阅卡（`kind=subscription`）与其他卡同一组件、同一网格，**不设独立分区**；空态说明去「账号 → 授权中心视图」登录。
- 网关页：命名空间的来源徽标新增「授权」；账号池行来自同一 `accounts_overview`（登录名 / 套餐 / `CapacityMeter` / 待重登）。
- 额度页：「额度」tab 用同一 `CapacityMeter` 列授权账号层（P0 最小实现：Agent + 账号 + 窗口）。
- Agent 绑定：新命名空间 `codex` 出现在可选项；「使用官方登录」跳 `?view=auth&agent=x`。

---

## 8. 安全 · 合规 · 隐私

| 主题 | 约束 / 做法 |
|:--|:--|
| 凭据加密 | 授权账号全部落在密封的 `upstream_accounts` 内（AES-256-GCM 信封已有）；原生槽写回用原子写 + 0600（Windows DACL）；日志 / 错误串 / 诊断包只出现 `accountId` 与掩码 |
| 续期归属 | 严格按 §2.4 表；**不对 Claude 刷新、不对 WorkBuddy / Agy / CodeBuddy 代续**；Kimi 必须跨进程锁 |
| 不自动扩散 | 不自动收录当前登录、不后台扫描 CLI 登录态（只读 CLI 配置的 opt-in 导入是另一既有能力，不扩到登录态） |
| 桌面依赖 | 原生槽 / keychain 只在 Windows / macOS 桌面可用；WebUI / Docker 明确标灰并解释；`auth_center_services` 返回 `platformAvailability` |
| 合规红线 | `agy` 不接网关（G14）；不代登录 App；不模拟客户端做 2API；授权中心只做「用户自己的官方登录」管理，与 cc-switch 行为对齐 |
| 备份 / 导出 | 授权账号默认不进 `.buddy-backup`（**DP-6**）；导入不覆盖本机授权账号；显式导出另案 |
| 删除语义 | 只删本机保存的登录信息；不动 App 当前登录、不动其他账号、不动供应商配置（与 cc-switch 文案一致） |

---

## 9. 兼容 / 迁移 / 回滚

- **文件版本**：`upstream_accounts` `v1→v2`、`providers.json` `v1→v2`；读旧写新，未知字段忽略。
- **回滚**：v2 写入的新字段对旧版本是未知字段（serde ignore）；旧版本读到 `credentialKind` 缺省视为 `manual`（不会被当 oauth 注入）。只要不删 v1 字段，可回退一个版本。
- **特性开关**（`gateway_unified.json` 或本地设置）：`authCenterEnabled`（默认开，空态不显示坏块）、`providerV2Enabled`（默认开；关掉只隐藏新表单段，网关仍按旧字段工作）。
- **迁移脚本**：不批量改写用户现有 `upstream_accounts`（避免动已签名字段）；只在用户第一次通过授权中心登录 / 收录时写 v2 字段。
- **测试基线**：每次迁移加 fixture（v1 JSON 样本 → 反序列化 → 保存 → 读回）。

---

## 10. 分期实施与估时（人日）

| 期 | 内容 | 交付物 | 估时 | 依赖 |
|:--|:--|:--|:--|:--|
| **P0 授权中心核心 + 3 家网关注入 + 统一账号底座** | 账本扩展（`credentialKind` / `identity` / `quota` / `secretKind`，**不新建账本**）+ Agent 目录 `auth` 能力块（10 家，**不新建注册表**）+ `auth_center` 执行层（会话状态机 / 登录 flow 存储 / 秘密封装 / adapter 接口）+ `accounts_overview` 统一投影 + 共享件首版（`SourceCard` / `AccountRow` / `CapacityMeter` / `LoginFlowCard`）+ 服务：`copilot`（GHE 升级）、`codex`（PKCE + device + refresh + FAST + reset credits + quota）、`xai`（OIDC device + refresh + quota）+ 网关 injector（3 家）+ `codex` 命名空间 + API（§6.1：`accounts_overview` + `accounts_login_*`，**不建 `/api/auth-center/*`**）+ 账号页三视图（授权中心视图 3 家完整 + 其余空态）+ 单测 / 假 OAuth 服务器 e2e | 三家账号可登录、见额度、进网关；三视图同一数据源；其余 7 家有入口（空态） | **13–19** | 无 |
| **P1 七家本地切换 + 额度** | `claude`（CLI 登录 + 快照切换 + 终端 + 额度）、`kimi`（设备码 + 锁内续期 + 额度 + 入 `kimi-*` 池）、`dsh`（单账号 + 钱包）、`agy`（keychain 切换 + 仅当前额度，不接网关）、`workbuddy`（双版本快照 + 关 App 检查 + credits）、`codebuddy`（realm + 登录 + 续期归属 + 额度）、`qoder`（版本跟随 + 浏览器登录 + 额度）；每家的 `switch` / 收录 / 删除影响 | 10 家授权中心视图完整可用；三视图同数据 | **11–16** | P0 |
| **P2 统一来源卡与联动收尾** | 供应商页 `SourceCard` 网格接入 `kind=subscription`（复用同组件）、网关命名空间账号行、额度页授权层、Agent 绑定入口、删除影响清单跨页、全部刷新 / 偏好开关、平台降级文案、demo / 截图 / 合同门禁、融合自检（§11.3） | F-A01–F-A30 全验收；§11.3 全过 | **4–8** | P0/P1 |
| **P3 供应商原地扩展 + manifest + 表单** | `ProviderRecord` 原地扩展（`keys` 扩字段 + `meta / catalog / failover / limits / quota / pricing / request / transport / accountPool`，**无 `*V2`**）+ capability manifest + `check:capabilities` + `ProviderRecord::resolve()`（含优先级）+ `providers.json` v1→v2 + 表单 5 段重组（manifest 驱动）+ 脱敏 / 掩码 + `meta` / `catalog` 生效（`listOff` / `unlisted` / `delisted` / `aliases` / `effortOverrides` 等）+ API / demo / 门禁 | 10 个能力域字段可配可读；目录 / 元数据立即生效 | **8–12** | 无（可与 P0 并行） |
| **P4 网关执行（核心）** | `failover` + `limits` + `request` + `transport` 核心 + `accountPool` 的 `accountCaps` / `windowCaps` / `amounts` / 账号模型限定 + `pricing.priceRate/rateWindows/countFree`（接 usage 成本）+ 生效预览 UI；全部挂 §5.4 五段管线现有钩子 | 每个扩展字段有执行点 + 集成测试；`Candidate` 无授权专属分支 | **12–18** | P3 |
| **P5 额度 / 余额 / 预算 / 签到 / 预热** | `balanceProbe` 通用余额探测 + 现有 6 家 / 授权 5 家探针适配 + `budgets` / `keySpendCaps` / 额度告警 + `warmupDaily` + `checkin`（沿用 `upstream_providers` 计划并扩服务）+ 额度页展示 | 余额 / 预算 / 告警 / 预热可用 | **8–11** | P4 |
| **P6 导入 / 发现 / 传输进阶** | `providers/import/*`（cc-switch / Claude Code / Codex / Alma / 剪贴板 / 链接）+ 预设补齐 + `transport` 进阶（客户端证书 / CA / pin / resolve）+ `endpointPriceRates` / `topUpRate` / `keyPriceRates` / 云厂商 AK / Vertex（按需） | 导入可用；进阶字段有需要再做 | **5–11** | P4 |

**合计：61–95 人日**。若只拍最小切片：**P0 + P3 + P4（核心）= 22–32 人日**。

**建议顺序**：拍板（可对着 §14 可点原型点一遍）→ 按 §14 原型口径落 **P0**（主线）与 **P3**（原地扩展 / 表单）并行 → P1 → P4 → P2 → P5 → P6。（仓库约定「新交互先进 prototype」已满足：原型 + JSDOM 验收 54 项在 `docs/prototype/auth-center-provider-fusion-2026-12.*`。）

---

## 11. 验收与测试

### 11.1 机制

- `cargo test -p buddy-switch-core`（Agent 目录 `auth` 能力块 / capability manifest 覆盖率 / 会话状态机 / 账本迁移 / `ProviderRecord::resolve()` 校验函数）；`cargo test -p buddy-switch-gateway`（injector、候选过滤、限额 / 路由执行）；`npm run test:unit`（共享件与三视图交互、空态）；`npm run check:api` / `check:exports` / `check:scope` / **`check:capabilities`**；`npm run build`。
- 外部服务用 **假 OAuth 服务器**（本地 axum 测试服务：device code、PKCE 回调、refresh、401 / 429）与 fixture JSON（额度响应逐家样本）；不依赖真实账号联网测试。
- 原生槽切换用临时目录沙箱（每服务 `auth_center/switch` 纯函数：给定源快照 + 目标目录 → 断言写入字节 / 权限 / 退出标记 / 锁）。
- 截图走查：授权中心 3 种状态（空 / 有账号 / 登录进行中）× 2 主题；供应商表单新 5 段。
- 原型行为验收：`node docs/prototype/verify-auth-center-provider-fusion.cjs`（JSDOM，54 项；覆盖 §14 所列三视图、登录流、影响清单、来源卡网格、5 段抽屉与生效预览、网关 / 额度三 tab 同源，§14.6 的 WorkBuddy 切换：平台池设为当前三处同步 / 5 程序位抽屉 / 先退出再切换确认抽屉，以及 §14.7 的 8 个导航页：概览 / 会话 / Agent 绑定 / 路由 / 配置与接入 / 自动化 / 扩展 / 隐私与安全 + 跨页同源）。

### 11.2 验收清单（按阶段）

- **P0**：`codex` 浏览器 / 设备码 / 粘贴回调 三路登录成功；`copilot` GHE 域账号可加；`xai` 设备码 + OIDC 发现；三家 token 到期前 60s 自动续期、401 刷新一次后标 `needsRelogin`；`codex/*` 在网关按账号轮换、额度感知 `pace` 生效；Key `scope_accounts` 可选授权账号；所有凭据脱敏断言。
- **P1**：10 家授权中心视图完整；Claude 快照切换（WSL 禁用、首次收录、终端）；Kimi 锁内续期并发测试；WorkBuddy / CodeBuddy 关 App 检查与快照写回；Agy 仅本地 + 仅当前额度；DSH 单账号；Qoder 双版本切换丢 flow；删除影响清单逐家覆盖。
- **P2**：F-A01–F-A30 逐条自动化 / 走查通过；供应商页 `SourceCard(kind=subscription)` 只读且与其他卡同网格；额度页授权层显示；`npm run build` 全绿。
- **P3**：旧 `providers.json` 样本读入无损；原地扩展子对象保存 / 读回 / 脱敏；`capability manifest` 无缺项（`check:capabilities` 绿）；`catalog` 各项在模型列表 / 拉取 / 选择中生效；v1 旧字段仍全部生效。
- **P4**：每个 `limits` / `failover` / `request` / `transport` 字段至少一条行为测试；「供应商覆盖全局」生效；并发 / 队列 / RPM / 首字超时 / 粘性 / 降级 / 账号封顶 / 窗口封顶 / 金额封顶的集成测试；授权 OAuth 候选与 Provider Key 候选共用同一 `pick/gate` 夹具；无回归（现有 gateway 全量测试仍绿）。
- **P5**：至少 1 个通用 `balanceProbe` 假服务测试 + 5 家授权服务额度 fixture；预算封顶阻断；告警触发；预热任务幂等。
- **P6**：5 个导入源 fixture 预览 / 应用 / 冲突跳过；导入绝不写入授权账号。

### 11.3 融合验收（防「东拼西凑」回归；每期合入前逐条勾）

- **一目录**：用一条测试 Agent 空壳行证明「只改 `upstream_providers.rs` 一行 + 一个 adapter 文件」即可新增授权能力，不需要改任何 UI 枚举 / 网关枚举 / 路由表；`check:capabilities` 校验 Rust 目录 ↔ 前端 `AGENT_PLUGINS` ↔ capability manifest ↔ 测试名 四处对齐。
- **一账号**：同一 `accounts_overview` 返回的账号被账号页三视图、供应商订阅卡、网关账号池行同时引用；全仓只有一个 `AccountRow`、一个 `SourceCard` 定义（导出名不重复）。
- **一管线**：授权 OAuth 候选与 Provider Key 候选在测试里走同一个 `Candidate` 与同一个 `pick/gate` 夹具，网关里没有 `if auth` 的专属选号 / 限流分支。
- **一套件**：授权中心视图没有独立页面壳文件；新增组件必须落在 `features/shared/` 或已被两个以上页面复用。
- **一条验收链**：`npm run check:capabilities` 0 缺项；任一扩展字段缺执行点或测试名即门禁红。

---

## 12. 待拍板（DP-1 ～ DP-18）

| 编号 | 问题 | 推荐（A） | 备选（B） | 影响面 |
|:--|:--|:--|:--|:--|
| **DP-1** | 授权账号放哪本账 | **A：并入 `upstream_accounts`**（新增 `credentialKind` / `identity` / `quota` / `secretKind`；同一选号 / 冷却 / 权限链路） | B：新建独立 `auth_accounts.json` 第 5 本账 | 全部账号 / 网关 / 权限 / 迁移 |
| **DP-2** | 授权中心入口 | **A：账号页的视图模式之一（服务视图 ｜ 授权中心 ｜ 表格）**——同一数据源 `accounts_overview`、同一批共享件、`?view=auth` 视图参数 | B：左侧导航新增独立「授权中心」页（第二套页面） | 信息架构、深链、组件复用 |
| **DP-3** | 命名空间 | **A：沿用服务现有命名空间**（`copilot-*` / `kimi-*` / `codebuddy-*` / `grokbuild-*`），只新增 `codex`；不建 `auth-*` | B：所有授权账号统一 `auth-<service>` 新来源族 | 全表 id、Key 授权、日志、文档 |
| **DP-4** | 授权订阅账号哪些进网关 | **A：只 `copilot` / `codex` / `xai`（对齐 cc-switch 的 `managed_account_id_for`）**；`kimi`/`codebuddy` 官方登录入现有上游池为附带；`claude` / `dsh` / `agy` / `workbuddy` / `qoder` 不进 | B：`claude` / `kimi` 等更多服务也新增网关源 | 网关源、合规、测试量 |
| **DP-5** | 官方账号卡形态 | **A：全站统一来源卡 `SourceCard`**（5 种 kind 同网格、chips 过滤；授权订阅卡 = `kind=subscription` 的一类，卡内 `AccountRow` 账号行） | B：照 cc-switch 每账号 1 张官方卡 | 供应商页 UI、账号多时噪音 |
| **DP-6** | 授权账号是否进备份 | **A：默认不进 `.buddy-backup`**（本机设备绑定）；导入不覆盖 | B：加密备份含授权账号（跨机迁移风险） | 备份 / 导入导出 |
| **DP-7** | Provider 扩展字段形态 | **A：原地扩展**——既有 26 字段不动，`keys` 原地扩字段（无 `keysV2`），新增 `meta / catalog / failover / limits / quota / pricing / request / transport / accountPool` 可选子对象（无 `routingV2`） | B：全部顶层扁平字段（镜像 magpie 命名） | `providers.json`、前端契约、校验 |
| **DP-8** | 供应商级限额与全局关系 | **A：供应商覆盖全局**（最具体优先），UI 显示生效值 | B：只能设全局（供应商字段只读） | 网关 5 个全局参数 + 新字段 |
| **DP-9** | 余额 / 额度 / 签到 / 预热适配范围 | **A：先通用 `balanceProbe` + 现有平台 / 授权服务额度；厂商特判 P5 按需** | B：一次照搬 magpie 全部厂商探针 | P5 估时与维护面 |
| **DP-10** | 插件 provider / 账号 | **A：本期只留 `source="plugin"` 扩展点，不做插件运行时**（插件平台 v2 另案） | B：本期就接插件 provider | 范围 / 排期 |
| **DP-11** | 导入来源 | **A：全做**（cc-switch / Claude Code / Codex / Alma / 剪贴板 / 链接；分 P3 / P6） | B：只做 cc-switch 一个 | P6 范围 |
| **DP-12** | 不移植项确认 | **A：确认不做** remote magpie / 云同步 / 分享 / Docker / 意图路由 / 第三方订阅发现 / 代登录 App | B：其中某项要纳入 | 范围边界 |
| **DP-13** | 平台支持矩阵 | **A：Windows 桌面优先；macOS 第二；Linux / WebUI / 无头降级为浏览器 OAuth + 粘贴回调；需原生槽 / keychain 的服务标灰** | B：要求全平台原生槽（成本高、风险大） | 平台能力、文案 |
| **DP-14** | 合规边界 | **A：`agy` 仅本地登录切换 + 额度，不进网关；授权中心不后台读登录态、不自动收录、不代登录 App** | B：放开 `agy` 网关（违反 G14，**不建议**） | 合规、风控 |
| **DP-15** | 估时 / 切片 | **A：全量 P0–P6（61–95 人日）；先做最小切片 P0+P3+P4 核心（22–32 人日）** | B：直接全量推进 | 排期与资源 |
| **DP-16** | 融合底座（五同） | **A：按 §4.5 执行**——Agent 注册表作唯一目录、`accounts_overview` 统一投影、五段管线唯一执行、共享件唯一组件、capability manifest + `check:capabilities` 门禁；**不建** `auth_center` 独立注册表 / `/api/auth-center/*` / 平行组件 | B：授权中心自成一套注册表、API 族、页面与组件（起步快，但割裂、双轨漂移） | 全部融合面与长期维护 |
| **DP-17** | WorkBuddy 平台账号池切换的写入口 | **A：一个动作多处入口、一份数据**——「设为当前」在账号页服务视图 / 供应商页平台卡 / 表格三处同动作；WorkBuddy 另带「切换程序位」抽屉（WB / IDE / CLI / VSC / JB，主账号 + 程序位一次写） | B：只有账号页能切；或「设为当前」和「切换程序位」拆成两个互不相干的入口 | 前端落点、写接口（见 §14.6） |
| **DP-18** | `requiresClosed` 切换的确认方式 | **A：先退出确认抽屉**——点「切换」弹「先完全退出 <App>（含托盘），再切换」，用户确认后落盘；Antigravity / WorkBuddy / CodeBuddy 同款 | B：先探测进程存活、确认按钮在进程退出前禁用（更稳但要多一个进程探测依赖） | 切换体验、平台实现（见 §14.6） |

> 拍板回复示例：`DP-1 A、DP-2 A、DP-4 A`（未提到的按推荐 A 执行）。若反对 DP-16 的 A，请点名要走 B 的那一项（注册表 / API / 视图 / 组件），其余按 A 执行。

---

## 13. 风险与对策

| 风险 | 说明 | 对策 |
|:--|:--|:--|
| **拼凑 / 双轨漂移** | 授权中心另起注册表 / API / 组件后，与账号页、供应商页、网关各走一套：同一份能力改一处漏一处，用户看到「两个产品的拼盘」 | §4.5 五同 + §5.10 共享件清单 + §11.3 融合验收 + `check:capabilities` 门禁；评审直接拒绝任何 `auth-center` 专属 core 模块 / API 前缀 / 组件；DP-16 先拍板 |
| 账号风控 / ToS | 把订阅账号当供应商用（Copilot / Codex / xAI）与官方口径有灰区；批量换号可能触发风控 | 对齐 cc-switch 的保守行为；不做自动循环榨干；默认只做单账号 / 显式切换；保留「仅本机、用户自己的登录」定位；`agy` 不入网关 |
| Token 续期竞争 | Kimi / Copilot / Codex 刷新时与 CLI 同时刷新会互相踢下 | Kimi 用跨进程锁；Copilot / Codex / xAI 刷新前持久化新 refresh；401 只重试一次 |
| 凭据泄漏 | 快照包含多个文件、token、企业域 | 密封账本 + 0600 + 日志脱敏 + 列表接口永不回传 secret + 诊断包白名单 |
| 平台差异 | keychain / 文件路径 / WSL / 应用运行中 / App 升级改布局 | 服务 adapter 隔离 + 能力位 `platforms` + 不可用标灰 + 失败文案可操作 |
| 只存不生效 | 已有 `modelProxies` 教训 | §5.6 表：每个字段必须有网关执行点才允许进表单；`capability manifest` + `check:capabilities` 门禁；「生效预览」UI；未实现字段不进表单 |
| 范围过大 | 61–95 人日，任何一期做一半会「假可用」 | 分期交付，每期都有独立可验收切片；最小切片优先；DP-9 / DP-10 / DP-11 可减负 |
| 回归 | 改 `upstream_accounts` / `providers.json` 影响现有 4 类来源 | v1 字段不动；fixture 迁移测试；现有 `gateway` 全量测试作回归门禁；特性开关可回滚 |
| 命名冲突 | `codex` 若与用户自建 provider 撞 id | `providers.rs` 保存时已有 id 唯一 / 保留名校验；新增 `codex` 进保留表或加冲突提示（与 DP-3 一起定） |
| 官方 API 漂移 | 各家 quota / login 端点变化 | 每家 adapter 一个文件 + fixture + 失败降级为「过期 / 未知」而非崩溃 |
| 数据模型膨胀 | Provider v2 子对象多 | 只保留有执行点的字段；不照抄 140 字段里本仓无概念的（如 `magpieUserAgent` 的 user-agent 镜像即可映射 `userAgent`） |

---

## 14. 重设计 UI 原型（可点 · 2026-12-26）

> 原型：[`prototype/auth-center-provider-fusion-2026-12.html`](../prototype/auth-center-provider-fusion-2026-12.html)（单文件自包含，内联 CSS / JS，无构建、无外链，`file://` 双击即开）
> 验收：[`prototype/verify-auth-center-provider-fusion.cjs`](../prototype/verify-auth-center-provider-fusion.cjs)（JSDOM，**54 项全过**；`node docs/prototype/verify-auth-center-provider-fusion.cjs`）
> 定位：把 §5.7 / §5.8 / §5.10 / §6.1 / §7 的「融合之后长什么样」做成能点的东西。**它不是新方案，也不替代 `gui-prototype-2026-12.html`**（真实前端 1:1）；拍板后按 §10 的 P0 / P2 落进 `src/v4`。

### 14.1 为什么重画，而不是在旧版上叠

`docs/prototype/` 里已有额度页验稿、迭代 v16 / v17、真实前端 1:1 原型 `gui-prototype-2026-12.html`，以及同期的第一批重设计稿（规范 / 概览 / 账号）—— 它们都没有回答本方案的核心问题：**授权中心与供应商 / 账号 / 网关融合之后，页面应该长什么样**。如果直接在旧原型上叠 10 张授权卡 + 5 段表单，立刻会变成「两个产品拼在一个壳里」。本原型专门反着做：

| 拼凑做法（原型里刻意避免） | 本原型的做法（对应「五同」） |
|:--|:--|
| 左侧导航新增「授权中心」页 | 账号页内三视图 `服务视图 ｜ 授权中心 ｜ 表格`；深链 `#/v4/accounts?view=auth[&agent=…]`（一账号 · DP-2） |
| 供应商页新增「授权订阅」分区 | 一张 `SourceCard` 网格 22 张卡（3 可编辑 + 4 平台 + 10 授权订阅 + 3 外部 + 2 上游），chips 过滤（一套件 · DP-5） |
| 授权账号另画一套「订阅卡 / 额度卡」 | 复用 `AccountRow` / `CapacityMeter`：授权订阅卡里的账号行、额度页、账号页是同一套组件、同一份名字与额度数据 |
| 网关另加一个 `auth` 来源 | 网关页仍是 4 类来源 + 一条五段管线（顶部只画一遍）；`codex/*` 命名空间带「新」，账号池 tab 用来源徽标区分「授权 / 上游 2API」 |
| 各页各自解释规则 | 规则收进页头副标题与抽屉底部「生效预览」；账号卡只展示状态与动作，不复述方案 |

### 14.2 原型里可点的东西（按页面）

**账号页 —— 同一份 `accounts_overview` 投影，三视图**

- 概览条：Agent 目录 20 · 全部账号 21 · 已登录授权服务 10 · 待重登 1；右侧深链 `#/v4/accounts?view=…[&agent=…]` 随视图 / 筛选实时变化。
- **服务视图**：20 张 `SourceCard`（一个 Agent 一张，不按来源拆）；卡内按来源分节（平台账号池 / 授权登录 / 上游 2API / 外部额度）：WorkBuddy 卡同时出现「平台账号池 3 个 + 授权登录 1 个」，Kimi 卡同时出现「授权登录 + 上游 2API」；能力 chips（全部 / 平台账号池 / 可官方登录 / 2API / 进网关 / 签到）叠加；搜索只刷新列表容器、输入框不失焦。
- **平台账号池「设为当前」（WorkBuddy 优先，Qoder / Trae 同款）**：平台池每个区域（`wb-cn` 国内版 / `wb-global` 国际版 / `qoder-cn` / `trae-cn`）只有一个「当前」账号（`current`），其余账号行右侧是「切换」。三处同一动作、同一份数据：服务视图 WorkBuddy 卡、供应商页平台卡（`当前 · 账号名` chip 同步）、表格视图平台行（「设为当前」）。只影响同 Agent / 同一区域：切国内版不动国际版；toast 写「已切换 国内版 当前账号：qa-bot@corp.cn · 仅影响 WorkBuddy / 国内版」（对齐 v4 `AccountsPage` 的 `switchWbMainAccount` 文案口径）。
- **WorkBuddy 程序位（WB / IDE / CLI / VSC / JB）**：WorkBuddy 卡底部一行 5 个程序位 chip（WB / IDE / VSC 亮 = 写入，CLI / JB 暗 = 不可写）+「切换程序位…」→ 抽屉：① 目标账号下拉（仅 `wb-cn` 平台账号，标注「当前」）② 5 个槽位勾选（**CLI 禁用**：已走本机网关：选号由网关按模型决定，切号不生效；**JB 禁用**：未检测到插件）③ 确认后「主账号 + 已勾程序位」一起切换，toast 提示「已切换 国内版 当前账号：… · 写入程序位 WB / VSC（IDE / VS Code 扩展需重启）」。口径来自 `src/v4/features/accounts/wb-program-switch.tsx`（`WB_PROGRAM_META` / `WB_CLI_GATEWAY_TEXT` / 需重启的 IDE · VS Code 扩展 · JetBrains 插件）。
- **授权中心视图**：10 张卡，顺序 = Agent 目录 `auth.order`（claude → codex → copilot → grokbuild → kimi → dsh → agy → workbuddy → codebuddy → qoder）；只露「授权登录」一节，不把平台池 / 上游混进来；每张卡带序号与登录方式脚注（如「浏览器 OAuth · PKCE · 注入 codex/*」「入现有上游池（附带）」「官方账号登录（单账号）」「切换前须退出 WorkBuddy」）；卡片操作：添加账号 / 设为默认 / 切换 App / 删除；工具条左侧新增搜索框（只刷新列表容器、不失焦；切视图自动清空）。
- **登录进行态 `LoginFlowCard`**：4 种模式各走各的文案 —— 设备码（copilot / grokbuild / kimi：设备码 + 复制 + 打开验证页 + 粘贴回调）、浏览器 PKCE（codex / qoder / dsh）、CLI（claude / codebuddy / agy）、快照（workbuddy：关 App + 显式收录）。偏好开关「登录时自动打开浏览器」关闭后，设备码 / 浏览器流提示改为「手动打开」；「登录后自动查询额度」决定完成登录后是否带额度。完成后新增账号行、登录流关闭、toast 提示。
- **切换前先退出 App（`requiresClosed`：Antigravity / WorkBuddy / CodeBuddy）**：不再是一点就报错的死路 —— 点「切换」先弹细抽屉「先完全退出 <App>，再切换」：why-box 说明运行中的客户端会持续回写登录文件、不退出就会被覆盖回原账号；三步操作（完全退出含托盘 / 菜单栏 → 点「我已退出，继续切换」→ 重新打开即生效）；「本次会做什么」（只切登录指针，不动其他账号 / 供应商 / 网关）；取消不生效；确认后该账号为「默认 + 在用」并 toast「已切换 <App> 到「…」· 重新打开 <App> 生效」。对齐 cc-switch `workbuddy_account::ensure_quiet` 的 `workbuddy.account.running`（「请先完全退出 {app_name}（含菜单栏/托盘），再切换账号」）。
- 约束可视化：DSH 已有账号时「添加账号」禁用（单账号）；`codex` 第二条账号带「待重登」（点切换被拦「该账号需要重新登录后才能切换」）。
- 删除影响清单 modal：默认账号 / 当前在用 / 被引用的供应商（账号池引用）/ Key 账号范围；取消不删；确认后账号消失，若删的是默认账号则移交给同 Agent 下一个账号。
- **表格视图**：同一份投影列成表（账号 / 来源 / Agent / 套餐 · 说明 / 状态 / 额度 / 权重）；来源筛选；授权行「在授权中心查看 →」深链回授权中心视图并带 `agent` 筛选 pill；平台行非当前账号带「设为当前」（当前行无按钮），状态列平台账号看「当前」。
- 「管理显示 / 排序」抽屉：勾选隐藏只影响授权中心视图（隐藏 DSH → 9 张卡）；上 / 下移改顺序；默认取 Agent 目录 `auth.order`。
- 「全部刷新」→ toast「已刷新 10 个授权服务的额度（强制查询平台）」。

**供应商页 —— 一张来源卡网格 + 5 段表单**

- 22 张来源卡同网格：`可编辑` 3（Anthropic 官方 / DeepSeek 平台 / 本地 vLLM）× `平台` 4（wb-cn / wb-global / qoder-cn / trae-cn）× `授权订阅` 10（与授权中心同序、同账号数据）× `外部` 3 × `上游` 2（Kimi / CodeBuddy 2API）；来源 chips 带计数（全部 22 / 可编辑 3 / 平台 4 / 授权订阅 10 / 外部 3 / 上游 2）。
- 授权订阅卡不可编辑：只读 `AccountRow` +「管理 ›」跳账号页授权中心并带 `agent` 筛选 pill +「用默认账号」；卡片副标题写明该服务注入网关命名空间（`codex/*` / `copilot/*` / `grokbuild/*`）、入现有上游池（Kimi）还是仅本地切换 / 额度。
- 平台卡（4 张，国内版 / 国际版各一张）：只读投影但**当前账号可切换** —— 非当前账号行带「切换」，chips 带 `当前 · <账号名>`，与账号页同数据（服务视图 / 表格切完这里同步）；外部 / 上游卡是纯只读投影（「去账号页管理 ›」「查看额度 ›」）。
- 可编辑供应商卡 → **5 段配置抽屉**：① 基础与身份 ② 模型与目录 ③ 密钥与代理（密钥行：名称 / 脱敏值 / 权重 / 启用 / 删除，可添加）④ 账号池（`引用的 Agent` 下拉；选中后**原地**显示该 Agent 的授权账号预览，不复制数据；窗口封顶 / 金额封顶 / 自动切换）⑤ 路由 · 限额 · 额度 · 请求 · 定价（故障转移 / 限额 / 额度与预算 / 请求与定价四组）。
- 抽屉底部常驻**生效预览**：`最大并发：继承全局 8` ↔ 改成本供应商 4 后立刻变 `全局 8 → 本供应商 4（覆盖）`；首字超时与账号池引用同步；保存后卡片上的「最大并发 / 账号池」chips 同步更新。

**网关页**

- 顶部只画一遍五段管线 `Resolver → Planner → Gate → Outbound → Accounting`。
- 「命名空间」tab：9 行（4 平台 + 5 上游）；`codex/*` 带「新」徽标，说明「新增 · 来自授权登录 codex_oauth」；`kimi/*` 说明「授权登录 + 2API 同池」；无其它新增命名空间。
- 「账号池」tab：7 行（5 授权 + 2 上游 2API）；来源徽标区分「授权」/「上游 2API」；容量列复用 `CapacityMeter`。

**额度页**：10 张授权服务卡；窗口（5h / 7d）/ 积分 / 钱包统一用 `CapacityMeter`（wide 变体）。三个 tab 全是真页面（§14.7 补全）：**额度**（授权服务卡）、**用量**（9 行命名空间用量表：今日请求 / 输入·输出 tokens / 占比复用 `CapacityMeter` / 成功率 + 顶部 4 个 KPI + 深链 `#/v4/quota?tab=usage`）、**成本**（3 行按量供应商：计费模式 / 今日 / 本月 / 月预算 / 预算使用 `CapacityMeter`；合计 ¥3.84 / 本月 ¥108.80；深链 `#/v4/quota?tab=cost`）。

**其余 8 个导航页**（概览 / 会话 / Agent 绑定 / 路由 / 配置与接入 / 自动化 / 扩展 / 隐私与安全）：已不再是占位页，全部是可点可交互的真页面，且与账号 / 供应商 / 网关 / 额度读同一份夹具、用同一套组件类 —— 逐页清单见 **§14.7**。

**壳层**：侧栏三组（工作台 / 连接 / 配置与安全）+ 网关状态脚；顶栏面包屑 +「统一网关 · 一条管线」状态 pill + 明暗主题切换；深色默认，`data-theme="light"` 为同语义令牌的浅色。

### 14.3 融合口径 → 原型证据 → 验收用例

| 五同 | 方案条款 | 原型里的可点证据 | 验收用例 |
|:--|:--|:--|:--|
| 一目录 | §5.2 / §4.5 | 授权中心 10 卡顺序与 `auth.order` 一致；主导航无「授权中心」项 | A6 · A7 · B2 |
| 一账号 | §5.3 / §5.7 / §6.1 | 三视图同投影同账号名；深链 `#/v4/accounts?view=…`；默认 / 切换 / 删除 / 登录后三处同见 | A1 · A8–A16 · C6 |
| 一账号 · 切换 | §5.7 / §14.2 | 平台池「设为当前」三处同数据（服务视图 / 供应商页 / 表格）；WorkBuddy 5 程序位抽屉；需关 App 的先退出确认抽屉（不再死路） | A12 · A12b · D1–D6 |
| 一管线 | §5.4 / §5.5 | 网关顶部单条五段管线；命名空间 / 账号池两 tab；抽屉 `accountPool` 引用同一账号 | B6 · C1–C3 |
| 一套件 | §5.10 | 供应商 22 卡同网格同 `.scard`；授权订阅卡账号行与账号页 / 额度页同组件 | B1 · B2 · C4 · C6 |
| 一套件 · 跨页 | §5.10 / §14.7 | 8 个新页面不另起一套：概览的待处理 / 流量条直接读 `ACCOUNTS` / `WIRING` / `PROVIDERS` / `NAMESPACES`；会话用 `AGENTS` 的 tile/色；绑定下拉 = 网关 9 个命名空间；配置页全局默认值实时驱动供应商抽屉第 5 段与生效预览；插件清单取真实 `FunctionPluginsTab` | E1 · E5 · E9 |
| 一条验收链 | §6.3 / §11.3 | 每个扩展字段在原型里都有落点：生效预览 / 卡片 chips / 账号池预览；8 个新页面全部有 `data-role` 钩子并进 JSDOM 验收 | B5 · B6 · B7 · E0–E10 |

### 14.4 原型取舍（明确没做的）

- 数据是夹具（21 条账号 / 3 个可编辑供应商 / 9 个命名空间 / 14 个 wiring 目标 / 6 条会话 / 10 条功能插件），不发真实请求、不落盘；登录「完成添加」、自动化「立即运行」、诊断包生成、清除凭据都是模拟动作（toast 写清楚「演示」）。
- 12 个导航页已全部重画为可点页面（第三轮补全 8 页 + 额度页 usage / cost 两 tab，见 §14.7）；各页是「原型级」交互，按钮落到真实后端属于 §10 的 P0–P6 实施，不在原型里假装已实现。
- 深色为默认主题，浅色为同语义令牌切换；无图片 / 图标库依赖（内联 26 个 SVG symbol）。
- 未做：真实拖拽排序（用上 / 下移表达同一数据模型）、多选批量操作、窄屏响应式（≤1100px 会回退为单列网格）、供应商导入 / 发现 / 传输进阶（P6 子页面）、自动化规则 cron 编辑器（新建只给默认值）、会话内容全文搜索（只搜标题 / 摘要 / Agent 名）。
- 拍板后如需改视觉 / 交互，仍按仓库约定「新交互先进 prototype」：改本原型 → 重跑验收 → 再落 `src/v4`。

### 14.5 复跑

```bash
node docs/prototype/verify-auth-center-provider-fusion.cjs
# 66/66 通过（A0–A18 + A12b 账号 / 授权中心 · B0–B7 供应商 · C0–C6 网关 / 额度三 tab / 12 页真页面 / 同源 · D0–D7 WorkBuddy 切换 · E0–E10 其余 8 个导航页 + 跨页同源 + Esc / 徽标 · F0–F11 交互层对齐现行 GUI，见 §14.8）
```

### 14.6 第二轮（2026-12-26）：WorkBuddy 切换 + 打磨

**为什么是这三件事**：用户指出「workbuddy 需要支持切换这些（供应商页上的账号）」。对照仓库真实 v4 与 cc-switch，WorkBuddy 的「切换」本来就是三件事，缺一件都会让另外两件看起来像半成品：

| 切换对象 | 原型落点 | 对齐的真实实现 |
|:--|:--|:--|
| **平台账号池的「当前」账号**（国内版 / 国际版 / Qoder / Trae） | 服务视图 / 供应商页平台卡 / 表格三处同一动作 `set-current`：同 Agent 同区域只留一个 `current`，toast「已切换 <区域> 当前账号：… · 仅影响 <Agent> / <区域>」 | `src/v4/pages/AccountsPage.tsx` 的 `switchWbMainAccount` / `traeSwitchAccount` / `qoderSwitchAccount`（「已切换 … 当前账号 · 仅影响该 Agent / 区域」） |
| **WorkBuddy 5 个程序位**（WB / IDE / CLI / VSC / JB） | WorkBuddy 卡「程序位」行 + 抽屉：目标账号（仅 wb-cn）+ 槽位勾选；CLI 禁用（「已走本机网关：选号由网关按模型决定，切号不生效」）、JB 禁用（未检测到插件）；确认后主账号 + 程序位一起切换 | `src/v4/features/accounts/wb-program-switch.tsx` 的 `WB_PROGRAM_META` / `WB_CLI_GATEWAY_TEXT` / `WbProgramSwitcher`（需重启确认） |
| **授权中心的 WorkBuddy 快照账号**（`requiresClosed`） | 「切换」→ 细抽屉「先完全退出 WorkBuddy，再切换」（含托盘 / 菜单栏、三步、本次会做什么）；取消不生效，确认后「默认 + 在用」；Antigravity / CodeBuddy 同款 | cc-switch `workbuddy_account::ensure_quiet` → `workbuddy.account.running`（「请先完全退出 {app_name}（含菜单栏/托盘）」） |

**顺带打磨**（同一轮）：

- 授权中心工具条加搜索框（只刷新列表容器不失焦，切视图清空）；服务视图能力 chips 加「平台账号池」。
- 授权卡页脚对需关 App 的服务提前写明「切换前须退出 WorkBuddy / Antigravity / CodeBuddy」。
- 表格「额度」列多枚 `CapacityMeter` 之间加 10px 间距（原来贴在一起）；全站补 `:focus-visible` 焦点环；供应商卡 meta 行间距对齐。
- 平台账号活跃态统一叫「当前」（`current`），授权 / 上游账号仍叫「在用」（`inUse`），不再共用 `inUse`。

**仍未拍板（本轮新增）**：

- DP-17 WorkBuddy 平台账号池「设为当前」是否与供应商页共用同一套写入口（本原型按「同一动作三处入口、一份数据」画）；落 v4 时「设为当前」与「切换程序位」是否合并成一个抽屉，待拍板。
- DP-18 授权中心 `requiresClosed` 切换的确认抽屉文案（本原型按 cc-switch 的「完全退出（含托盘）」口径写），真实实现是否需要检测进程存活后再放行确认按钮，待拍板。

### 14.7 第三轮（2026-12-26）：全部导航页补全 + 打磨

**为什么**：用户要求「将这个原型所有功能模块都完成让我完整体验，并不断优化」。前两轮只把融合会改动的 4 页画成真页面，其余 8 页是「沿用现行 GUI」占位页、额度页 usage / cost 两 tab 是占位 —— 点一遍会明显感到「半成品」。本轮把 12 个导航页全部做成可点真页面，且**不新建第二套数据**：每页都从同一份夹具（`AGENTS` 20 / `ACCOUNTS` 21 / `PROVIDERS` 3 / `NAMESPACES` 9）与同一套组件类（`.panel` / `.scard` / `.arow` / `.meter` / `.sw` / `.tbl` / `.drawer` / `.modal`）拼出来；页面定位文案对齐真实 v4 各页面副标题，不另编口号。

| 页面 | 原型落点（都在 `#/v4/<page>` 深链语义下） | 对齐的真实实现 | 验收 |
|:--|:--|:--|:--|
| **概览** | 5 个统计（今日请求 318 实时求和 / 成功率 / 今日成本 / 已登录授权 / 待处理）+ 深链 `#/v4/overview`；命名空间流量条 9 行（读 `NAMESPACES` 排序）；「需要处理」= 待重登账号 + wiring 漂移 + 停用供应商（读 `ACCOUNTS.needsRelogin` / `WIRING.drift` / `PROVIDERS.enabled`，按钮直达授权中心 / Agent 绑定 / 供应商抽屉）；「最近活动」= 操作流水（任意 toast 非 `bad` 时 `logActivity` 进头部，最多 8 条，可清空）；快捷操作 5 个 | `src/v4/pages/OverviewPage.tsx` | E1 · E9 |
| **会话** | 6 条夹具（codex / workbuddy / claude / dsh / copilot）；搜索框只刷列表不失焦；Agent 筛选 chips；进阅读器（气泡 `.msg`、返回 / 复制续跑命令 `codex resume 1` 形态 / 删除 → 弹窗确认 → 回到列表少一条）；只读、不改会话文件 | `src/v4/pages/SessionsPage.tsx`（「查看本机各 Agent 的会话记录，搜索、阅读与续跑」） | E2 |
| **Agent 绑定** | 14 行 = `src/lib/agent-wiring.ts` 的 `WIRING_TARGETS`（id / format / managedBlock / pathRel 原样）；chip「已绑定 6 / 14 · 漂移 1」实时计数；每行命名空间下拉（选项 = 同一份 9 个命名空间，去掉即解绑）；未绑定目标「写入」禁用；`mcode` fail-closed 下拉与写入都禁用；预览抽屉按格式（toml / yaml / json / jsonc / env / `__root__`）生成托管块；写入消除漂移、绑定后计数 +1 | `src/lib/agent-wiring.ts`（`WIRING_TARGETS` 14 个） | E3 · E9 |
| **路由** | 4 tab：**策略规则**（5 条：首条命中；启停开关 / 新增 / 删除）；**中间件管线**（`on_request` 4 / `on_event` 1 / `on_response` 2；↑↓ 调序 + 恢复默认，流式只允许 O(1) 轻操作）；**路由组**（`fast/*` `cheap/*` `best/*` 虚模型，成员是命名空间 + 权重）；**What-if 仿真**（开关驱动三块结果：预计样本成本 $10.14 vs $12.40 省 18% / 缓存击穿低 / 受影响 20.1%；未开时应用按钮禁用；应用 = 原子快照热更新 toast） | `src/v4/pages/RoutingPage.tsx`（「策略规则 / 中间件管线 / 路由组 / What-if 仿真」） | E4 |
| **配置与接入** | 网关接入端点 `http://127.0.0.1:57892/v1` + 本机 Key（可复制 Base URL / Key / 命名空间端点）；**全局默认值表单**（最大并发 8 / 每分钟 120 / 首字超时 30000 / 粘性 TTL 60000 / 自动切默认账号）→ 保存后**供应商抽屉第 5 段的「继承全局 N」、placeholder 与底部生效预览同步变化**（`segBody` / `resolveText` / `providerCardHtml` 全部改为读 `state.globalCfg`，不再写死）；恢复默认；导出 `buddy-switch-config.json`（不含凭据） | `src/v4/pages/ConfigPage.tsx`（网关接入 / 全局设置 / 导出） | E5 |
| **自动化** | 3 tab：**自动化规则**（4 条：WorkBuddy 每日签到 / 刷新全部授权额度 / Codex 额度低于 20% 告警 / 每周加密备份；开关 / 立即运行 / 新建）；**通知渠道**（系统通知 / Webhook + URL / 邮件；测试通知会校验：没有渠道或 Webhook 不是 http(s):// 直接 `bad` toast）；**运行历史**（「立即运行」在头部插一条「刚刚 · 成功」，最多 8 条） | `src/v4/pages/AutomationPage.tsx`（「自动化规则 / 通知渠道 / 运行历史」） | E6 |
| **扩展** | 2 tab：**Agent 插件 20 / 20**（20 张卡 = `AGENTS`，开关即置灰 + tab 计数 + 摘要「已打开 n / 20 · x 个提供 2API · y 个支持签到」同步）；**功能插件 10**（清单照抄 `FunctionPluginsTab.tsx`：platform-workbuddy / entry-claude-code / protocol-openai / protocol-anthropic / proto-gemini(规划中·禁用) / export-markdown / routing-rule-engine(仅控制面) / middleware-privacy-mask(仅控制面) / wiring-agent / feishu-bridge(外部)；可开关） | `src/v4/pages/PluginsPage.tsx` + `src/v4/features/plugins/FunctionPluginsTab.tsx` | E7 |
| **隐私与安全** | 4 块：**隐私遮罩**（总开关 + 4 条规则；总开关关 → 规则全部禁用 + `bad` toast；占位 `{{EMAIL_••••}}` 语义）；**审计**（6 条 + 类型筛选 chips：全部 / 账号切换 / 额度 / 遮罩命中 / 策略拒绝 / 诊断包）；**诊断包**（生成 → `diagnostics-2026-12-26.zip · 1.2 MB` 提示条，写明不含凭据 / 登录快照）；**危险操作**（清除本机凭据 → 二次确认弹窗 → 确认只给「演示未真正清除」提示） | `src/v4/pages/TrustPage.tsx`（隐私遮罩 / 审计 / 诊断包 / 出站监视 / 同步与远程 / 危险操作 的 4 个核心块） | E8 · E10 |
| **额度 · 用量 tab** | 9 行命名空间用量表（今日请求 / 输入·输出 tokens / 占比复用 `CapacityMeter` / 成功率）+ 4 KPI（318 / 1.14M / 286.2k / 34%）+ 深链 `#/v4/quota?tab=usage` | `src/v4/pages/QuotaPage.tsx` 3 tab | C4 |
| **额度 · 成本 tab** | 3 行按量供应商（Anthropic 官方 / DeepSeek 平台 / 本地 vLLM）：计费模式 / 今日 / 本月 / 月预算 / 预算使用 `CapacityMeter`（只有设了预算的才有）；合计今日 ¥3.84 / 本月 ¥108.80 / 预算使用 72% | 同上 | C4 |

**同轮打磨（让「拼」的感觉消失）**：

- **跨页同源**：概览「待处理」随绑定漂移清零从 3 项降到 2 项；导航「待重登」徽标改为 `render()` 里按 `ACCOUNTS.needsRelogin` 实时计算（0 则隐藏），不再是写死的装饰。
- **配置 → 供应商联动**：全局默认值不再是文案，供应商第 5 段「全局 N」、placeholder、生效预览、供应商卡「最大并发」chip 全部读 `state.globalCfg`（旧 B7 仍通过，默认值 8 / 120 / 30000 / 60000 不变）。
- 全站 **Esc** 关闭最上层抽屉 / 弹窗（与点遮罩等价）；`[data-role="session-delete-modal"]` / `[data-role="danger-modal"]` / `[data-role="wiring-drawer"]` 都走同一套 overlay。
- 文案 / 视觉微调：路由组卡脚注缩短避免截断；自动化「通知渠道」副标题由「默认关闭」改为「本地存储」（系统通知默认是开）；用量 KPI 与逐行 token 合计对齐（1.14M = 9 行相加）。

**本轮未新增待拍板项**（DP-1 ～ DP-18 不变）。原型里这些页面的角色是「让你把 12 个页面点一遍、确认口径与信息架构」——真实后端能力仍按 §10 的 P0–P6 分期落，不在原型里假装已实现。

### 14.8 第四轮（2026-12-26）：交互深度对齐现行 GUI（`src/v4`）

**为什么**：用户反馈「原型有很多地方没有当前 gui 的交互好」。逐文件读了 `src/v4/ui.tsx`（`ModalStack` / 焦点陷阱 / 滚动锁 / 脏确认 / `Toggle` / `SegTabs` / `PageHead` 帮助 / `EmptyState`）、`src/v4/V4App.tsx`（skip link / 侧栏折叠 ⌘B / `aria-current` / 徽标）、`src/v4/V4CommandPalette.tsx`（⌘K）、`src/v4/page-help.ts`（12 页说明原文）后做差距审计：**不是缺页面，是缺一层「手感」**——没有 ⌘K、弹窗不锁焦点、关抽屉不确认丢弃、表单报错只有 toast、开关重绘丢焦点、空态是死胡同、侧栏不能收。本轮只补这层，不新增页面、不新增数据源、不改用例语义。

| 现行 GUI 的交互 | 原型落点（同一份 `state` / 同一套 `.panel` `.drawer` `.modal`） | 验收 |
|:--|:--|:--|
| **skip link + 壳层语义**（`V4App.tsx`） | `<a class="skip-link" href="#main-content">` 首焦可见；`<main id="view" tabindex="-1">`；导航 `aria-current="page"`；4 个导航徽标（待重登 / 下架 / 漂移 / 停用）由 `render()` 按夹具实时算（`setNavBadge`，0 则隐藏）；切页后滚动回顶并聚焦 `#view` | F1 |
| **侧栏折叠**（⌘B / Ctrl+B + 按钮 `aria-expanded`） | 图标轨道 62px，`nav-label` / 进度条隐藏，`title` 仍可悬停；顶部折叠按钮 + 全局快捷键；重绘后状态保持 | F1 |
| **⌘K 命令面板**（`V4CommandPalette.tsx`） | 44 条：12 页 + 8 动作（全部刷新授权额度 / 新增路由规则 / 新建自动化规则 / 生成脱敏诊断包 / 复制网关 Base URL / 切换 WorkBuddy 程序位 / 折叠·展开侧栏 / 切换明暗主题）+ 21 个账号（跳到账号页：授权账号定位到对应服务视图，平台 / 上游账号带到对应来源筛选与搜索词）+ 3 个可编辑供应商（直达编辑抽屉）；输入过滤**只刷列表不重建输入框**；↑↓ 移动 `aria-activedescendant`、Enter 运行、Esc 两级（有输入先清空，空则关）；面板已开时再按 ⌘K 不叠加；关闭还焦 opener | F2 |
| **模态栈：焦点陷阱 / 滚动锁 / 还焦**（`ui.tsx` `ModalStack`） | 统一 `renderOverlay()`：新层打开 → 焦点移到层内第一个可交互（抽屉关闭按钮 / 弹窗第一个输入框 / 确认层「继续编辑」）；Tab / Shift+Tab 在 `visibleFocusables` 内循环；`#view` 加 `ov-locked`（`overflow:hidden`，底层不可滚动）；同层重绘（开关 / 下拉 / 输入）按 DOM 路径还原焦点；层关闭还焦到打开它的那个按钮；Esc 按栈顶顺序：discard → palette → auto → rule → danger → session-delete → impact → drawer | F3 · F8 · F9 |
| **脏检查 + 放弃确认**（`ui.tsx` 统一 dirty confirm） | 供应商抽屉改为**草稿模型**：`openProviderDrawer` 克隆 `{cfg,keys,models}` 为 `draft` + `baseline`；任何输入 / 开关 / 增删密钥只改 draft 并亮起底部「未保存的修改」chip；Esc / 点遮罩 / 关闭按钮 → 「放弃未保存的修改？」（继续编辑获焦 / 放弃修改还原 baseline）；**保存**才写回夹具并更新卡名 / 卡面；「关闭后再开」回到原值。WorkBuddy 5 程序位抽屉同款草稿 + 确认 | F4 · B6 · B7 |
| **本页说明「?」**（`page-help.ts` 12 页 what / how / edge） | 12 页 h1 旁一个 `?` 按钮（`aria-expanded`），右侧 thin 抽屉：一句话定位 + 「怎么用」+「边界」；「知道了」/ Esc 关闭并还焦 | F5 |
| **tabs 语义 + 方向键**（`SegTabs`） | 网关 / 额度 / 路由 / 自动化 / 扩展 5 组 tab 全部 `role="tab"` + `aria-selected`；←/→ 切换；切换后显式聚焦新选中 tab | F6 |
| **表单校验：错误摘要 + 字段错 + 首错聚焦**（`ui.tsx` 表单模式） | 配置页「全局默认值」**不再即时写状态**：输入亮「未保存的修改」chip；保存时校验（并发 1–1000 整数 / 首字超时 1000–600000ms 整数），非法 → 顶部 `role="alert"` 摘要「请修正以下 2 项…」+ 字段下 `.field-err` + `aria-invalid` + 焦点落首错 + `bad` toast「未保存 · …」，**不写坏 globalCfg、保留输入值**；改合法保存才生效并联动供应商抽屉；「恢复默认」；通知渠道 Webhook 非法 URL 同款 | F7 · E5 |
| **新增规则 / 自动化用弹窗而不是行内塞表单** | 路由「新增规则」→ `[data-role="rule-modal"]`（匹配条件 / 动作 / 启用）；自动化「新建规则」→ `[data-role="auto-modal"]`（名称 / 触发 / Agent / 启用）；空提交 → 摘要 + 字段错 + 焦点首错；Esc 关闭还焦到「新增规则」按钮；重开是空表单 | F8 · E4 · E6 |
| **开关 / 下拉重绘后焦点不丢**（React 重渲染天然保持） | 开关沿用原生 `label.sw > input[type=checkbox]`（Space 可切、自带语义）；`render()` 开头 `captureFocusPath()`、结尾 `focusByPath()`：点开关后焦点仍留在该 checkbox 上（键盘可连续按 Space 切换）；下拉同理 | F9 |
| **Toast 栈** | 最多 3 条、最新在前、每条带 `×` 可关；`bad` 红 / `ok` 绿 / `info` 蓝 | F10 |
| **空态可恢复**（`EmptyState`） | 账号 / 授权中心 / 供应商 / 会话 4 处筛选无结果空态都带「清空搜索与筛选 / 重置筛选」按钮，点击恢复全量并聚焦搜索框 | F11 |
| **动效与可访问性** | 页面入场 160ms 淡入上移；按钮 `:active` 位移 1px；`prefers-reduced-motion: reduce` 全部关掉；所有 `role="dialog"` 带 `aria-modal="true"`；`role="switch"` 带 `aria-checked` | F3 · F9 |

**本轮顺带修正**：配置页字段错误原先被插到 `.frow` 兄弟位导致两列错位，改为挂在 `label.fld` 内、输入框正下方，双列基线对齐（截图走查发现）。

**本轮刻意没搬的**（属于 Electron 壳层能力，网页原型照搬只会变成假动作）：原生菜单 / 托盘、系统文件对话框（导出走假文件）、窗口控制、多选批量、虚拟滚动列表、拖拽排序（仍用上 / 下移表达同一数据模型）、i18n 英文文案。

**验收**：`node docs/prototype/verify-auth-center-provider-fusion.cjs` → **66/66 通过**（原 54 项 + F 段 12 项；B6 / B7 按草稿模型改写「保存后才出现账号池 chip」，E4 / E6 按弹窗模型改写）。**本轮未新增待拍板项**（DP-1 ～ DP-18 不变）。

---

## 15. 实施日志（波次一 · 2026-12-26）

> 按用户拍板「开始移植，开启多 agent 并行处理」；DP 未逐项回复，按 §12 推荐值 A 执行。波次一 = **P0（授权中心核心 + API 通道）+ P3（供应商原地扩展 + manifest + 表单 5 段）+ 前端账号页三视图 / 共享件**；P1（另 7 家本地切换）/ P4（网关执行）/ P5 / P6 未动。

### 15.1 后端 · P0 授权中心核心（`crates/buddy-switch-core/src/modules/auth_center/`，由 OrganizerAgent 实现）

- 模块：`mod.rs`（13 个命令入口）+ `overview.rs`（统一投影 `accounts_overview`）+ `flow.rs`（登录流状态机）+ `ledger.rs`（并入 `upstream_accounts` 账本）+ `adapters/{codex,copilot,xai}.rs` + `http.rs`（`HttpTransport`）等。
- **一账号**：授权账号并入同一 `upstream_accounts` 账本（`credentialKind ∈ {api-key, oauth, snapshot}`），**不建第二本账**；`accounts_overview({ agentId? })` → `{ agents: AgentAccountsView[] }`，含 `capacity`（total / enabled / needsRelogin / defaultAccountId）、`sections`（platform / external / ledger / auth）、`accounts: AccountView[]`（`identity{login,plan,org,edition}` / `default` / `inUse` / `nativeSlot` / `needsRelogin` / `expiresAt` / `quota` / `hasSecret`）。
- 13 个命令：`accounts_overview` · `accounts_login_start` · `accounts_login_poll` · `accounts_login_submit` · `accounts_login_cancel` · `accounts_collect` · `accounts_set_default` · `accounts_switch_app`（运行中返回 `app_running`）· `accounts_relogin` · `accounts_remove_preview` · `accounts_remove` · `accounts_quota_refresh`（codex `wham/usage` / copilot `copilot_internal/user` / xai 跳过）· `accounts_open_terminal`。全部挂既有 `/api/upstream/accounts/*`（`/login/start|poll|submit|cancel`、`/collect`、`/set-default`、`/switch-app`、`/relogin`、`/remove/preview`、`/remove`、`/quota/refresh`、`/terminal`）+ `POST /api/accounts/overview`；**无 `/api/auth-center/*`**。
- Tauri 命令注册（`src-tauri/src/lib.rs` + `commands/upstream_accounts.rs`）与 server 路由（`crates/buddy-switch-server/src/api/mod.rs` + `upstream_accounts.rs`）已接。
- 前端契约：`src/lib/api/upstream-accounts.ts` 新导出 `accountsOverview` 等 13 个函数与 `AgentAccountsOverview` / `AgentAccountsView` / `AccountView` / `AccountQuota` 等类型；`src/lib/demo/accounts-auth.ts` 提供 demo 夹具（3 家可登录服务 + 10 家授权目录）。
- 授信边界：设备码 / 浏览器 PKCE / 粘贴 / CLI / 快照 5 种登录流；`grokbuild` 走 `xai` adapter；HTTP 适配器可注入 `HttpTransport` 以便离线 fixture 测试。

### 15.2 后端 · P3 供应商原地扩展（`crates/buddy-switch-core/src/modules/provider_capabilities.rs` + `providers.rs`）

- `ProviderRecord` 原地加 9 个可选子对象（均 `camelCase` + `#[serde(default)]`，旧 `providers.json` 兼容）：`meta` / `catalog` / `failover` / `limits` / `quota` / `pricing` / `request` / `transport` / `accountPool`；`keys[]` 原地扩字段（`id` / `name` / `protocol` / `plan` / `models` / `proxy` / `spendCap` / `caps`）；新增 `was`；**无 `*V2`**。
- `ProviderRecord` 改 `pub struct`（全 `pub` 字段）并新增 `impl ProviderRecord::resolve(&self, &GlobalDefaults) -> ResolvedProvider`：生效值 = 本供应商覆盖 → 全局默认（`gateway_unified.json` 的 `source_max_concurrency / source_max_rpm / account_max_concurrency / account_max_rpm / queue_max_wait_ms / sticky_ttl_ms`）→ 内置默认（8 / 0 / 4 / 0 / 30000 / 1800000）；`overridden` 列出被覆盖字段；`list()` / `save()` 经 `attach_resolved` 回传 `resolved`（含 `catalog` 解析结果 / `renameChain` / `proxy` / `accountPoolAgentId`）。
- 目录解析：`resolve_catalog`（`picked` 非空 = 白名单，否则旧 `modelFilters`；再减 `delisted` / `unlisted` 通配；含别名 / 上下文 / 族 / 推理力度 / 价格覆盖）；`models()` 对带 `catalog` 的记录调 `apply_catalog_to_models`（拉取结果 ∩ 上游可用）。
- 校验：`validate_provider_extensions`（范围 / 枚举 / URL / 掩码占位，统一 `[provider_<域>_<字段>_invalid]` 错误码）；掩码：`quota.balanceProbe.token` 与 `transport.clientKey` 回传脱敏；`upsert_record` 对 9 域内的空串或脱敏值回填旧值；`keys[]` 带 `id` 匹配旧池的条目空串 / 脱敏都继承旧明文，无 `id` 的脱敏值直接 `provider_key_masked` 拒绝（不静默继承），无 `id` 的空串按原位置继承；前端 `cleanProviderKeyRecord` 把列表回传的脱敏 `apiKey` 归一为空串再提交。
- **capability manifest**（单一事实源）：`provider_capabilities::manifest()` 登记 **93 字段 / 10 个能力域**，每条带 `key / group / domain / label / control / scope / gateway_hook / phase / test_name`；阶段分布 P3=17 / P4=65 / P5=11（P4/P5 字段表单可配、网关执行留后续波次——`gateway_hook` 已登记落点）。
- 门禁：`scripts/check-capabilities.cjs`（`npm run check:capabilities`）双向校验 manifest ↔ `providers.rs` / `provider_capabilities.rs` 字段、枚举、测试名，`--emit-ts` 生成前端镜像 `src/v4/features/providers/capabilities.generated.ts`；当前 **93 字段 / 10 域 / 0 缺项**。

### 15.3 前端 · 供应商表单 5 段 + manifest 驱动 + 生效预览

- 新增 `provider-capabilities.ts`（点路径读写 / 草稿 ↔ 载荷 / 轻校验同口径 / Key 池清洗 / 生效预览行）与 `ProviderCapabilityFields.tsx`（`ProviderCapabilityFields` · `ResolvedPreview` · `ProviderKeysEditor`）。
- `ProviderFormDrawer.tsx` 重排为 5 段（分区标题 ①–⑤，原有字段全部保留、测试断言的分区 `data-role` 不变）：① 基础与身份（+ `meta.*` + 身份改名链预览）② 模型与目录（+ `catalog.*` + 目录预览）③ 密钥与代理（协议槽位/代理/模型过滤 + `ProviderKeysEditor` 多 Key 池 + `transport.*` + 传输预览）④ 账号池（+ `accountPool.*`）⑤ 路由 · 限额 · 额度 · 请求 · 定价（原「高级请求」+ `failover/limits/quota/pricing/request.*` + 路由限额预览）；末尾「其他」段保留。
- `providers-form.ts`：`ProviderFormValues` 增 `extensions` / `keys`；`formFromProvider` 回填；`validateProviderForm` 追扩展轻校验；`buildSavePayload` 提交 9 域（空域传 `null` 显式清除）+ `keys`（空 → `null`）。`ProvidersTab.tsx` 传 `editingProvider` 以读取后端 `resolved`。错误摘要并入扩展字段错误（可聚焦到 `[data-capability-key="…"]`）。

### 15.4 前端 · 账号页三视图 + 授权中心视图 + 共享件

- 共享件（`src/v4/features/shared/`）：`SourceCard`（服务视图 / 授权中心 / 订阅卡共用）、`AccountRow`（账号行：状态点 + 徽标 + 额度插槽 + 动作）、`CapacityMeter`（统一额度条，空值 ≠ 0 显示「—」+ 原因）、`LoginFlowCard`（device / browser / paste / cli / snapshot 五态登录进行时，`aria-live` 状态区、设备码复制、过期重开）。
- 模型与数据：`accounts-auth-model.ts`（10 家目录 · 默认顺序 = cc-switch `authSectionOrder` · 每家登录方式 · 偏好 `localStorage` · 排序/隐藏纯函数 · `quotaViewOf` / `accountBadgesOf` / `overviewStats` 等展示模型）；`useAgentAccounts.ts`（唯一数据源 `accountsOverview`）。
- `AuthCenterView.tsx`：页头「授权中心」hero（已登录授权服务 N · 待重登 M）+ 全部刷新 + 管理显示/排序；工具条搜索 + 两个偏好开关（登录时自动打开浏览器 / 登录后自动查询额度）+ 深链筛选胶囊 + 最近刷新时间；10 家授权服务卡（`SourceCard kind="auth-card"`，默认顺序 + 角标 01–10，`ready` 的 codex / copilot / grokbuild 可添加账号，其余诚实标「P1 接入」）；卡内 `AccountRow` + `CapacityMeter` + 动作（设为默认 / 切换 / 重登 / 刷新额度 / 删除）；添加账号 → 登录方式菜单 → `accountsLoginStart` → `LoginFlowCard`（3s 轮询 + 提交 + 取消 + 过期重开）→ 成功后 `reload` 并按偏好自动 `accountsQuotaRefresh`；删除先 `accountsRemovePreview` 在抽屉展示影响清单，确认才 `accountsRemove`；`switch_app` 返回 `appRunning` 给警示 toast。
- 三视图入口：`AccountsPage.tsx` 页头分段控件 `服务视图 ｜ 授权中心 ｜ 表格`（`?view=service|auth|table`，深链 `?view=auth&agent=codex` 带筛选）；授权中心视图隐藏旧筛选条 / 卡片 / 表格；旧视图与既有测试不变。

### 15.5 波次一验收

- `cargo test -p buddy-switch-core --lib auth_center` → **26 passed**；`cargo test -p buddy-switch-core --lib provider_` → **28 passed**；`cargo test -p buddy-switch-core --lib providers::tests::` → **61 passed**（含 `providers::tests` + `upstream_providers::tests`）；`cargo test -p buddy-switch-core --lib` 全量 → **2963 passed / 0 failed / 10 ignored**（修复 `list_and_save_mask_secrets_and_reject_masked_writeback` 与 P3 掩码继承的口径冲突：`keys[]` 无 `id` 的脱敏值一律 `provider_key_masked` 拒绝，有 `id` 命中旧池才继承）。
- `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server -p buddy-switch-rust --tests` → 通过（0 error / 0 warning）；`cargo test -p buddy-switch-gateway --lib` → **1364 passed / 0 failed / 2 ignored**。
- `npm run check:capabilities` → 93 字段 / 10 域 / 0 缺项；`check:api` / `check:exports` 37 passed；`check:primary` 0 ERROR / 0 WARN；`check:scope` / `check:hooks` / `check:store-selectors` 通过。`check:drawers` 报 1 个 orphan（`impact`，来自共享工作树中其他会话的 `V4Drawers.tsx` / `store.ts` 未提交改动，非本轮改动）。
- `npx tsc --noEmit` → 0 error；`npx vitest run src/v4/features/providers` → **17 files / 216 passed**（原有 194 + 新增 22：`provider-capabilities.test.ts` 17 + `ProviderFormDrawer.p3.test.tsx` 5）；`npx vitest run src/v4/features/accounts src/v4/pages` → **23 files / 213 passed**（既有 184 + 新增 29：`accounts-auth-model.test.ts` 10 / `AuthCenterView.test.tsx` 15 / `AccountsPage.three-views.test.tsx` 4）；三目录合计 **40 files / 429 passed**。

### 15.6 待办（波次一结束时 · 后续波次）

> 以下为**波次一结束时的待办快照**（历史记录）；P1 与 P4 核心切片已在波次二闭合，当前仍未闭合项见 §15.9。

- **P1**：另 7 家授权服务（claude / kimi / dsh / agy / workbuddy / codebuddy / qoder）的登录流与本地切换 / 额度；当前 `AUTH_SERVICES[].ready = false`，UI 显示「P1 接入」。
- **P4**：网关执行 65 个 P4 字段（`gateway_hook` 已登记）；**P5**：额度 / 预算 / 余额 / 告警 / 签到 / 预热（11 字段）；**P6**：导入 / 发现 / 传输。
- 前端：服务视图 / 表格视图改读 `useAgentAccounts` 统一投影（当前仍读旧 `useV4Accounts`）；额度页三 tab 接 `CapacityMeter`；WorkBuddy 5 程序位抽屉。

### 15.7 波次二（2026-12-26 下午）· P1 授权中心七家 + P4 网关执行核心 + `AccountRuntime` 偏差收口

> 用户指令：「未闭合项与偏差 需要继续并行 agent 处理」。两条并行工作流：**OrganizerAgent**（复用 P0 线程 `o_0000XFYMQUD`）负责 P1 授权中心七家 + 额度 / 重登 / 进程检测扩展；**MainAgent** 直接负责 P4 网关执行核心、`AccountRuntime` 偏差收口与前端 P1 联动（本轮 `create_agent` 被拒「每请求仅 1 个 organizer」，故 P4 由 Main 做）。

#### 15.7.1 P1 · 授权中心七家服务（`crates/buddy-switch-core/src/modules/auth_center/`，OrganizerAgent）

- **新增 adapter**：`adapters/native.rs`（共享原生槽辅助：`NativeAccount` / `TerminalLaunch` / `app_running` 进程探测 / `closed_guard_images` / 终端启动器）+ 7 家 `adapters/{claude,kimi,dsh,agy,workbuddy,codebuddy,qoder}.rs`（波次一已有 `codex.rs` / `copilot.rs` / `xai.rs`）；每家含离线单测（`HomeOverrideGuard` 隔离 home + `FakeTransport` + fixture）。
- **`login_start` 10 家全接**：前端别名 `device|browser|paste|cli|snapshot` → `deviceCode|browserPkce|pasteCallback|cliSignin|snapshotCollect`（`normalize_method`），并按能力块 `login.*` 校验（`method_allowed`，越权方式明确报错）。各家支持：
  - `codex`：device / browser(PKCE) / paste；`copilot`：device（`options.gheDomain` 支持 GHE）；`grokbuild`：xai device；
  - `kimi`：device；`dsh`：browser（`auth_init` → 回调粘贴换 grant，单账号即写本机默认槽）；`qoder`：browser（`options.region = cn|global`，轮询 `poll_qoder_browser`）；
  - `claude`：cli / paste / snapshot；`agy`：cli / paste / browser（CLI 口径，流程内不联网）；`codebuddy`：cli；`workbuddy`：snapshot；任意支持 `snapshotCollect` 的服务走通用快照收录流。
- **`login_poll`**：codex / copilot / grokbuild(xai) / kimi / qoder 各自设备码或浏览器轮询（`poll_*`），其余流程 `pending` 等用户确认；`login_cancel` 不变。
- **`login_submit`**：`codex`（粘贴回调/授权码换令牌，state 校验）、`dsh`（粘贴回调/`code` + state 校验换 grant，写回本机 DSH 凭据文档）、`qoder`（推进 `poll_qoder_browser`）、`claude/kimi/agy/workbuddy/codebuddy`（CLI 确认 / 快照收录：读本机原生登录态入库）；设备码流拒绝 submit（须 poll）。
- **`collect`**：`collect_native_for_agent` 接 7 家（`upstream_providers::AgentAuthCapability.login.snapshot_collect` 把关）；`upsert_collected` 单账号服务（`!accounts.multi`，如 dsh）原地刷新既有行不新建第二行。
- **`switch_app`（真实进程检测）**：`switch_app_probe(payload, probe)`，生产注入 `adapters::process_running`、单测注入假 probe：
  - `native_slot == none`（codex / copilot / grokbuild）＝「选账号 = 在用标记」（仅 `set_in_use`）；
  - `requires_closed` 的服务（agy / workbuddy / codebuddy）先做进程探测（**fail-closed**：探测失败视为运行中），运行中返回 `{ ok:false, appRunning:true, message }` 不写盘不改在用；`closed_guard_images` 给出镜像名清单；
  - `claude` 在 WSL / 自定义 `CLAUDE_CONFIG_DIR` 下按 `claude::blocked_reason()` 阻断（`claude_switch_unsupported`）；单账号服务（`!multi` 或 dsh）拒绝切换（`switch_unsupported`）；
  - 写回前先把本机当前登录尽力收录入账（失败不阻断）；`switch_native` 覆盖 claude / kimi / agy / workbuddy / codebuddy / qoder / dsh 七家；成功后 `set_in_use`，`requiresRestart` 按各自 adapter 结果。
- **`relogin` 10 家全接**：codex→pasteCallback；copilot / grokbuild / kimi→deviceCode；claude / codebuddy / agy→cliSignin；dsh / qoder→browserPkce；workbuddy→收录本机快照并**原地刷新**该行（直接返回 done 流程）。
- **`quota_refresh` 扩到 9 家真实端点**：codex / copilot（波次一）+ claude / kimi / dsh（wallet）/ codebuddy / workbuddy / qoder + agy（仅当前账号，与钥匙串当前登录同一账号才查）；`grokbuild`（xai 无公开额度端点）按跳过规则（不计失败、不动旧缓存）；失败保留旧缓存仅写 `lastError`（截断 300 字）。返回口径 `{ refreshed, skipped }`。
- **`open_terminal`**：仅 `claude`（能力块 `switch.terminal_entry` + 账号须有 Claude 凭据快照，否则 `claude_terminal_unavailable`）——用该账号快照生成独立 `CLAUDE_CONFIG_DIR` 目录并启动 `claude`（`TerminalLaunch{program, args, env, display}`）；其余服务明确报「不支持 / 尚未接入」。
- **`upstream_providers.rs`**：`dsh` 能力位更新为 `(device=false, browser=true, paste=true, cli=true, snapshot=true, manual=true)`，与 `login_start` 的 dsh browser 分支对齐；其余 9 家能力块不变。
- **测试**：`cargo test -p buddy-switch-core --lib auth_center` → **93 passed**（含 7 家 adapter 单测、`switch_app_requires_closed_gates_on_process_probe`、`claude_cli_flow_collects_native_switch_and_terminal`、`kimi_device_flow_relogin_switch_and_quota`、`dsh_browser_flow_writes_grant_collect_and_wallet_quota`、`workbuddy_collect_requires_closed_switch_and_quota`、`codebuddy_collect_requires_closed_switch_and_quota`、`relogin_wires_offline_services_with_expected_flows`、`quota_refresh_claude_uses_usage_endpoint_and_keeps_old_cache_on_failure` 等）；`cargo test -p buddy-switch-core --lib auth_center::adapters` → **71 passed**。
- **前端契约**：`src/lib/api/upstream-accounts.ts` 13 个函数签名不变（`GET` 无新端点、无 `/api/auth-center/*`）；`src/lib/demo/accounts-auth.ts` 夹具扩到 10 Agent 内存态（含 7 家 seed 账号与 13 命令模拟）。
- **demo 夹具**：`src/lib/demo/accounts-auth.ts` 内 `accounts_overview` 的 10 个 Agent 含 7 家 seed 账号（claude ×2 / kimi / dsh / agy / workbuddy ×2 / codebuddy / qoder）。

#### 15.7.2 P4 · 网关执行核心切片（MainAgent 直接实现）

- **`crates/buddy-switch-core/src/modules/providers.rs`**：`ProviderRuntime` 加 `#[derive(Default)]` + 6 个可选子对象字段 `limits / failover / pricing / request / transport / account_pool`（对应台账 `ProviderRecord` 的 `limits / failover / pricing / request / transport / accountPool`），`runtime()` 从台账 clone 带入。
- **新建 `crates/buddy-switch-gateway/src/provider_policy.rs`**（`lib.rs` 注册 `pub mod provider_policy;`；**8 单测**）——纯函数执行策略层：
  - `EffectiveLimits` + `GlobalLimits::from_config(&UnifiedGatewayConfig)` + `effective_limits(Option<&ProviderLimits>, &GlobalLimits)`：`maxConcurrency` / `accountConcurrency` / `queueWaitMs` 仅 `>0` 生效，`maxRpm` 允许显式 `0` 取消全局限速，`quotaRestSec → rest_ms` 上限 86400s，`limitRestOff` 关冷却；`DEFAULT_REST_MS = 60_000`（与旧 `DEFAULT_KEY_COOLDOWN_MS` 一致）。
  - `effective_proxy_choice(transport.proxy, legacy.proxyUrl, legacy.modelProxies, model) -> ModelProxyChoice`：model_proxies 命中优先 → transport.proxy → proxyUrl → legacy 特殊值（`direct` / `global` / `system`）→ 默认 `Global`。
  - `transport_flags(&ProviderTransport) -> (insecure_tls, http1)`；`effective_stream(requested, Option<&ProviderRequest>)`；`apply_extra_body(&mut Value, Option<&BTreeMap>)`（`null` 删除键；保护 `model` / `stream` 不可被覆盖）。
  - `pass_header_allowed(name)`：黑名单 `authorization / proxy-authorization / x-api-key / x-goog-api-key / cookie / set-cookie / host / content-length / content-type / connection / keep-alive / transfer-encoding / upgrade / te / trailer / accept-encoding / accept / anthropic-version` + 合法 header 名校验；`reply_header_value_ok`（禁 CR/LF）。
  - `parse_hhmm` + `rate_window_at`（本地时间 `HH:MM` 左闭右开，跨零点环绕）+ `price_multiplier(Option<&ProviderPricing>, now_ms)`（`priceRate` 缺省 1.0 × 命中窗口 `rate`；非有限 / 负值 → 1.0）。
- **`sources/http_client.rs`**：新增 `ClientOptions { insecure_tls, http1 }` + `client_with_options(...)`（缓存 key 区分 tls / h1；`danger_accept_invalid_certs(true)` / `http1_only()`），旧 `client()` 委托默认 options；+1 单测。
- **`sources/mod.rs`**：新增 `bill_after_response_with_rate(actor, state, model, usage, now_ms, account, price_multiplier)`（基础成本 × 倍率，非法倍率按 1.0）；`bill_after_response_with_account` 委托 rate = 1.0。
- **`sources/provider.rs`（`relay_runtime` 真实接线）**：`request.extraBody` 写进 planned upstream body；`request.streamOff` 强制 `stream=false`；限额改用 `effective_limits`（throttle 两处 key 与参数）；`quotaRestSec / limitRestOff → rest_ms / rest_off`（3 处 `note_failure` 改 `note_key_failure` 闭包）；`request.passHeaders` 白名单透传入站头（鉴权头不可被覆盖）；`request.replyHeaders` 在成功响应回写（值校验）；`transport.proxy` 走 `effective_proxy_choice`；`transport.insecureTLS / http1` 走 `client_with_options`；`pricing.priceRate / rateWindows` 的 `price_multiplier` 在非流式与流式记账（`tap_rate`）生效；+2 单测（passHeaders 转发白名单并拦截鉴权头；extraBody + streamOff 到达上游请求体）。
- **字面量补齐（`ProviderRuntime` 新字段）**：`crates/buddy-switch-gateway/src/sources/upstream.rs`（L546 / 测试 helper L2122 两处 `..AccountRuntime::default()`）、`crates/buddy-switch-server/src/dedicated_port.rs` 与 `src-tauri/src/dedicated_port.rs`（`provider_runtime_from_state` 补 `..Default::default()`）。

#### 15.7.3 偏差收口 · `AccountRuntime` 补齐授权字段 + 授权账号候选池过滤（MainAgent）

> 波次一偏差：`AccountRuntime` 未加字段（当时因 gateway crate 的 `upstream.rs` 有两处全字段字面量，怕破坏 server 编译，另建了 `AccountRecord`）。本轮按偏差处理，**账本运行时结构直接补齐**，`AccountRecord` 保留为兼容类型。

- **`crates/buddy-switch-core/src/modules/upstream_accounts.rs`**：`AccountRuntime` 加 `#[derive(Default)]` + 11 字段：`note / secret_envelope / credential_kind / secret_kind / identity: Option<AccountIdentity> / quota: Option<AccountQuotaCache> / is_default / in_use / native_slot / needs_relogin / last_switched_at`；新增 `credential_kind_or_default()`（缺省 `manual`）与 `gateway_pool_eligible()`（`credential_kind != "snapshot" && !needs_relogin`）；`From<&StoredAccount>` 同步；`AccountRecord` 文档注释更新（说明 `AccountRuntime` 已补齐）。
- **`crates/buddy-switch-gateway/src/sources/upstream.rs`**：两处 `AccountRuntime` 字面量（`relay_fixed` L546、测试 helper `account()` L2122）补 `..AccountRuntime::default()`。
- **`crates/buddy-switch-core/src/modules/gateway_sources.rs`**：`upstream_accounts(agent_id)` 构建候选池时 `if !account.gateway_pool_eligible() { continue; }`（快照型 / 待重登账号不进网关候选池）；`ready_state` 的 Upstream 分支：账本有启用且 `needs_relogin` 账号 → `NeedsReauth`（读 `upstream_accounts::runtime_accounts()`）；+1 单测 `gateway_pool_eligibility_excludes_snapshot_and_needs_relogin`。

#### 15.7.4 前端 P1 联动（MainAgent）

- `src/v4/features/accounts/accounts-auth-model.ts`：`AUTH_SERVICES` **10 家 `ready: true`**（P0 三家 + P1 七家）；`AUTH_LOGIN_METHODS` 与后端能力块 `login.*` 对齐：新增 `dsh` 三种方式（browser / cli / snapshot）、`qoder` 加 snapshot、其余保持（claude: cli + snapshot；codex: browser/device/paste；copilot/grokbuild/kimi: device；agy: cli；workbuddy: snapshot；codebuddy: cli + snapshot）。
- `src/v4/features/shared/LoginFlowCard.tsx`：`LoginFlowModel` 加可选 `accountId?: string | null`（relogin 时归属的既有账号）；`LoginFlowCardProps.onOpenTerminal?` → cli 模式且 pending 时渲染 `data-act="login-open-terminal"`「打开本机终端」按钮（未传回调不渲染）。
- `src/v4/features/accounts/AuthCenterView.tsx`：
  - 新增 `runOpenTerminal(accountId, label?)` → `accountsOpenTerminal(accountId)`（成功 toast / 失败 toast）；
  - **Claude 账号行**新增「终端」动作（`data-act="open-terminal|<id>"`，icon `terminal`）——对应后端 `open_terminal` 仅接 claude；其他服务不渲染，避免假按钮；
  - `startRelogin` 把 `account.id` 带进 `LoginFlowModel.accountId`，当 `agentId === "claude"` 且存在 `accountId` 时给 `LoginFlowCard` 传 `onOpenTerminal`（重登时可用该账号快照直接开终端）；
  - 空态回退文案改为能力回退占位（不再是「P1 接入（P0 已打通…）」）；全部就绪后 `+ 添加账号` 按钮不再禁用、页脚不再出现「P1 接入」。
- 测试：`AuthCenterView.test.tsx` **17**（+2：`P1：Claude 账号行有「终端」动作 → accountsOpenTerminal(accountId)`；`P1：claude CLI 登录 → cli 卡（我已完成登录）→ 提交空串 → 关闭并刷新`；原「claude 添加按钮禁用 + P1 文案」断言改为可用 + 无 P1 占位）；`accounts-auth-model.test.ts` 就绪断言改为 10 家 + 新增 `AUTH_LOGIN_METHODS` 对齐断言。

### 15.8 波次二验收

| 命令 | 结果 |
|:--|:--|
| `cargo test -p buddy-switch-core --lib auth_center` | **93 passed / 0 failed** |
| `cargo test -p buddy-switch-core --lib auth_center::adapters` | **71 passed / 0 failed** |
| `cargo test -p buddy-switch-core --lib gateway_sources` | **13 passed / 0 failed**（含新增 `gateway_pool_eligibility_excludes_snapshot_and_needs_relogin`） |
| `cargo test -p buddy-switch-core --lib`（全量） | **3031 passed / 0 failed / 10 ignored**（波次一基线 2963；+68） |
| `cargo test -p buddy-switch-gateway --lib` | **1374 passed / 1 failed / 2 ignored**（波次一基线 1364；+10 新测试）。唯一失败 `observability::tests::poll_config_change_detects_external_rewrite_and_rebuilds_pool` 为 Windows 并行跑时文件被占用（`os error 32 另一个程序正在使用此文件`），**单独重跑 1 passed**，属与本次改动无关的并行 flaky |
| `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server -p buddy-switch-rust --tests` | 通过（0 error；含 tauri 壳 `src-tauri/src/dedicated_port.rs` 字面量修复后） |
| `npm run check:api` | 通过（`routes=501，call=501，server=471，invoke=520，demoRead=171，demoSimulatedWrite=46，demoBypass=1，demoCase=218`；`export-contract.test.ts` 37 passed） |
| `npx tsc --noEmit` | 0 error |
| `npx vitest run src/v4/features/accounts` | **20 files / 185 passed**（含 `AuthCenterView.test.tsx` 17、`accounts-auth-model.test.ts`） |

### 15.9 仍未闭合（波次二结束时的诚实清单）

> 以下为**波次二结束时快照**；其中「P1 域内的边界」4 条已在波次三处理（见 §15.10：grokbuild 额度接入 / agy 额度解锁非当前账号 / qoder 离线可测；`open_terminal` 仅 claude 仍未变），其余未闭合项（P4 余项 / 授权 OAuth 进网关路由 / P2 / P5 / P6 / 未决问题）状态不变。

- **P4 尚未执行（只有切片）**：`failover.*`（fallback / sink / useFirst / noStandIn / affinityTtlMs / patienceMs / firstTokenTimeoutMs）、`accountPool.*`、`limits` 的 `maxAccounts / maxSessions / maxImages / quotaResetAt / restCap` 与 `keys[].caps` / `keySpendCaps`、`pricing.countFree / billing`、`request.headers`（请求头覆盖）/ `searches` 等（`replyHeaders` / `passHeaders` / `extraBody` / `streamOff` / `priceRate` / `rateWindows` / 并发·RPM·queueWait·quotaRest·limitRestOff / `transport.proxy`·`insecureTLS`·`http1` 已生效）、`transport.clientCert / clientKey / serverCa / serverPin`、`catalog.aliases / effortOverrides / priceOverrides`。
- **授权 OAuth 账号尚未真正进入网关路由**：本轮收口的是「`AccountRuntime` 带授权字段 + 候选池过滤 snapshot / needs_relogin + `ready_state` 识别 NeedsReauth」这一层；codex 适配位 `api2_status` 仍为 `planned`，ChatGPT backend `/responses` 与本地 provider 同协议里把 OAuth 凭据注入上游的转发接线属 P4 后续；copilot / grokbuild 的 gateway 命名空间与注入同属后续。
- **P1 域内的边界**：`open_terminal` 仅 `claude`（10 家能力位里只有 `claude` 的 `terminal_entry=true`；`codex` 与 cc-switch 一致为 `false`——cc-switch 只有 provider 级 `codex_terminal` 启动，不按账号开终端。~~`codex` 的 `terminal_entry` 能力位为 true 但终端入口未接~~ 为波次三文档笔误，波次四更正并加回归）；`quota_refresh` 对 `grokbuild` 跳过（无公开额度端点）；`agy` 额度仅在当前钥匙串账号 == 该账号时查询；`switch_app` 对 dsh（单账号）拒绝切换、对 codex / copilot / grokbuild 仅设「在用」标记（无原生槽）。以上均在后端返回明确错误码 / 跳过口径，不是静默失败。
- **P2 / P5 / P6 未动**：前端服务视图 / 表格视图仍读旧 `useV4Accounts`（未切到 `useAgentAccounts` 统一投影）；额度页三 tab 未接 `CapacityMeter`；WorkBuddy 5 程序位抽屉未做；P5 余额 / 预算 / 告警 / 签到 / 预热（11 字段）与 P6 导入 / 发现 / 传输未做。
- 未决问题不变：DP-1～DP-18 用户未逐项回复（按推荐 A 执行）；「WorkBuddy 客户端是否绑定到 3 个可编辑供应商」未回复。

### 15.10 波次三（2026-12-26 下午）· 闭合「六、遗留缺口 / 未确定项」7 条 + `ready` 复核

> 用户引用波次二 Organizer 最终汇报「五」末尾（7 家 P1 服务 `ready:false` 需翻 `true`）与「六、遗留缺口 / 未确定项（如实）」7 条，并要求「未闭合项与偏差 需要继续并行 agent 处理 / 继续完成」。两条并行工作流：**OrganizerAgent**（复用 `o_0000XFYMQUD`）→ 缺口 2（qoder 4 条路径离线可测）；**MainAgent** → 缺口 1（grokbuild 额度端点）、3（agy 钥匙串真机往返）、4（agy 额度非当前账号）、5–7（核对收口）+ 文档。
>
> `ready` 翻转（`accounts-auth-model.ts` 10 家 `ready: true`）在波次二末尾已由 Main 完成，本轮复核磁盘仍为 10 家 `true`。

#### 15.10.1 缺口 1 · grokbuild 额度端点 —— 从「跳过」改为真实接入（Main）

- **依据**：`cc-switch/src-tauri/src/services/subscription_grok.rs`（其移植自 CodexBar `GrokWebBillingFetcher.swift`）。Grok CLI 的 OAuth 凭据（与 `grokbuild` 登录同一 client）可直接调 grok.com 的 gRPC-web 账单端点：
  - **额度**：`POST https://grok.com/grok_api_v2.GrokBuildBilling/GetGrokCreditsConfig`，`Content-Type: application/grpc-web+proto`，空 gRPC-web 帧体 `[0u8; 5]`，头 `Authorization: Bearer <access_token>` / `x-grpc-web: 1` / `x-user-agent: connect-es/2.1.1` / `Origin: https://grok.com` / `Referer: https://grok.com/?_s=usage`。
  - **解析（响应无公开 .proto，启发式 protobuf 扫描，与参考逐条同口径）**：先拆 gRPC-web data 帧（flags 高位 `0x80` 的 trailer 帧只取 `grpc-status` / `grpc-message`），无帧头但首字节像 protobuf tag 时按裸 protobuf 兜底；递归扫描（深度 ≤4，坏字节 +1 重同步）收集 varint / fixed32：percent = wire-type 5 且路径末段 1、值域 `[0,100]` 的字段里路径最浅、出现最早的；reset = varint 落 `1_700_000_000..=2_100_000_000` 且晚于当前时刻（优先精确路径 `[1,5,1]`，否则取最近未来时间）；proto3 省略 0 值特判：无 float 字段但有 reset 且存在用量周期标记（路径 `[1,6,*]` 或 `[1,8,1] ∈ {1,2}`）⇒ `0%`；否则解析失败（不退化成 0）。
  - **错误映射**：HTTP 401/403 ⇒「Grok 凭据被拒绝（HTTP …），请重新登录 grok」；非 2xx ⇒「Grok 额度查询失败：HTTP …」；响应头（trailers-only）或响应体 trailer 的 `grpc-status != 0` ⇒ `16` 或 `7` + 认证类文案 ⇒ 凭据被拒；`9` + `no personal team` ⇒「Grok 团队额度的账单接口暂未开放」；其余原样「Grok 账单 RPC 失败（grpc-status …）」。
  - **套餐名（加分项，失败不影响额度）**：`GET https://cli-chat-proxy.grok.com/v1/settings`，`settings.subscription_tier_display` 优先；否则 `subscription_tier` 去非字母转小写规整（`supergrokheavy`/`heavy` → `SuperGrok Heavy`，`supergrok` → `SuperGrok`）。
  - **窗口**：按 reset 倒数天数 `round((reset-now)/86400)`：4–12 天 → `weekly_limit`；20–45 天 → `monthly`；其余 → `credits`。`AccountQuotaWindow { id: tier, used: Some(used_percent), limit: Some(100.0), reset_at: Some(secs*1000), label: Some("Grok 订阅额度") }`；`source: "grokbuild"`、`fetched_at` 当前毫秒。
- **`crates/buddy-switch-core/src/modules/auth_center/http.rs`**：`HttpRequest` 加 `raw_body: Option<Vec<u8>>` + `HttpRequest::post_raw(url, content_type, body)`；`HttpResponse` 加 `headers: Vec<(String, String)>`（名小写）+ `raw_bytes: Option<Vec<u8>>`、`#[derive(Default)]` + `ok_bytes()` / `header()`；`ReqwestTransport` 改读响应头 + `bytes()`（JSON 解析失败仍回退 `{"raw": text}`）。既有 `HttpResponse { .. }` 字面量（agy / claude / codebuddy / dsh / kimi / workbuddy / mod.rs 测试）补 `..Default::default()`。
- **`adapters/xai.rs`**：`GROK_BILLING_URL` / `GROK_SETTINGS_URL`、`quota_request` / `plan_request`、gRPC-web 帧 + protobuf 扫描与 `parse_billing_payload`、`parse_grok_plan`、`tier_name_for_reset`、`parse_quota_response(status, headers, raw, now_secs)`、`quota_refresh(transport, access_token)`；删除原「xAI 无公开端点」的 `empty_quota()` 占位。**+5 单测**：`billing_payload_parses_percent_and_reset_from_framed_and_bare_bodies`、`trailer_frames_are_excluded_and_expose_grpc_status`、`parse_quota_response_maps_status_headers_and_tier_names`、`quota_refresh_sends_billing_request_and_best_effort_plan`、`grok_plan_parses_display_and_raw_tier`。
- **`auth_center/mod.rs` `quota_refresh_with`**：`grokbuild` 分支不再 `Ok(None)`——`record.credential` 非空 ⇒ `xai::quota_refresh(transport, &record.credential).map(Some)`；空凭据（手动账号）仍 `skipped`。**+1 单测** `quota_refresh_grokbuild_parses_grpc_web_billing_and_keeps_old_cache`（成功：plan=SuperGrok / window monthly / used 33 / reset_at 毫秒；请求 2 条：POST 账单（`raw_body = 5 字节`）+ GET settings；失败 401：refreshed=0、旧窗口保留、`lastError` 含「Grok」）。
- **诚实边界**：响应无公开 .proto，结构靠启发式扫描（与 cc-switch 同源；xAI 改结构会解析失败并落 `lastError`）；本轮**未在线打真 grok 账号**；`upstream_providers.rs` 能力位不变（`quota_adapter = Some("xai")`）。

#### 15.10.2 缺口 2 · qoder 4 条路径离线可测（OrganizerAgent）

- **qoder 模块测试挂载点（仅 `#[cfg(test)]`，生产语义一字未改）**：
  - **新增 `qoder/test_support.rs`**：`override_openapi_base(&str) -> OpenapiBaseGuard`（RAII：串行锁 + 覆盖槽；drop 清空；读取侧 `openapi_base_for(region)` 只短持槽锁 clone，调用期间不长持锁）；`override_program_running(bool) -> ProgramProbeGuard`（覆盖 `switch::program_running` 探测结果，`None` ⇒ 真实探测）。
  - **`qoder/mod.rs`**：`#[cfg(test)] pub(crate) mod test_support;` + `pub(crate) fn openapi_base(region)`（test 走挂载点；非 test 恒为 `realm_spec(region).openapi_base`）。
  - **`qoder/oauth.rs`**：`login_poll_for` 的 openapi 基址改 `super::openapi_base(region)`（含 `fetch_userinfo`）；新增 `#[cfg(test)] pub(crate) fn force_session_expired_for_test(login_id) -> bool`（只把 `expires_at` 拨到过去，返回此前是否存在）。
  - **`qoder/api.rs`**：`quota_usage` / `user_plan` 的 openapi 基址改 `super::openapi_base(region)`。
  - **`qoder/switch.rs`**：`program_running` / `switch_account_for` 开头 `#[cfg(test)]` 读 `test_support::program_running_override()`，命中即走既有 `program_running_with` / `switch_account_for_with(…, |_| running)`。
- **`auth_center/adapters/qoder.rs` 新增 7 条离线端到端测试**（本地 `axum` mock 绑 `127.0.0.1:0` 于独立 OS 线程 + `IsolatedEnv`：`adapters::env_test_lock()` + `HomeOverrideGuard` + `APPDATA` 隔离（`qoder::paths::roaming_dir` 读它）+ 清理；**不联网**）：
  1. `adapter_login_start_cn_returns_device_flow_url_without_network` —— 授权页 URL 含 `challenge_method=S256` / `client_id` / `machine_id` / `redirect_uri=qoder-work-cn://`；machine_id 落盘隔离 home 并复用；每次独立 `login_id`。
  2. `adapter_login_poll_pending_then_done_maps_native_account` —— mock `/api/v1/deviceToken/poll` 首轮 202 → `QoderPoll::Pending`；次轮 200 发 token / refresh_token / expires_in + `/api/v1/userinfo` 返回 `{id, name}` → `QoderPoll::Done{account}`：断言 name / login / org / edition=cn / credential / refresh_credential / native_slot=file-set / credential_kind=snapshot / secret_kind=qoder-snapshot / in_use=false（隔离环境）/ 信封 `{kind,region,uid}` 不含令牌明文 / 到期时间在未来；轮询成功已 upsert 隔离账号库（token / refresh / domain=qoder.com.cn / source=oauth / nickname）。
  3. `adapter_login_poll_reports_expired_after_session_timeout` —— 过期会话 → `Expired` 终态（再 poll 仍 `Expired`）。
  4. `adapter_login_poll_denies_unknown_login_id` —— 未知 login_id → `Denied`（含「登录请求不存在」）。
  5. `adapter_quota_refresh_reads_usage_and_plan_from_openapi` —— mock `/api/v2/quota/usage`（userQuota + addOnQuota 合并）+ `/api/v2/user/plan`（`planName: Pro`）→ 断言 `AccountQuotaCache`：plan=Pro、source=qoder、window `quota`（used 25 / limit 115 / label「Qoder 额度」/ reset_at None）、credits（balance 90 / used 25 / remaining 90 / unlimited=false）、balance=90；Bearer 来自账号库（`Bearer dt-x`）。
  6. `adapter_switch_native_writes_cli_slot_for_plaintext_auth_file` —— 进程守卫覆盖 false；预置明文 `~/.qoder-cn/.auth/user`；`switch_native` → 写回 `token=dt-x` / `refreshToken=drt-x` / `user.id=uid-x` / `user.name=昵称`；`requires_restart=false`；读路径 `profile::current_uid_for(CN, CLI) == uid-x`。
  7. `adapter_switch_native_reports_app_running_prefix_when_guard_trips` —— 守卫覆盖 true ⇒ `Err("app_running: …")` 且 CLI 凭据保持原样。
- **`auth_center/mod.rs` `relogin_wires_offline_services_with_expected_flows`**：补 qoder（`browser` 流，授权页 URL 含 `selectAccounts` + `challenge_method=S256`；`login_start_for` 只本地生成 PKCE / machine_id）——relogin 离线覆盖 **10/10 家**。
- 验证：`cargo test -p buddy-switch-core --lib auth_center::adapters::qoder` → **13 passed**（原 6 + 新 7）；`cargo test -p buddy-switch-core --lib modules::qoder::` → **218 passed / 0 failed / 6 ignored**（6 个 ignored 为既有在线探针 `QODER_LIVE_UID` 门控）。

#### 15.10.3 缺口 3 · agy 钥匙串真机往返测试（Main）

- **`auth_center/native.rs`**：
  - `wincred_read` 细化：`CredReadW` 失败时读 `last_os_error()` —— `ERROR_NOT_FOUND(1168)` ⇒ `Ok(None)`（条目不存在），其余（拒绝访问等）如实 `Err`（此前一律 `Ok(None)` 吞错）；
  - 新增 `wincred_delete(target)`（`extern "system"` 加 `CredDeleteW(target_name, credential_type, flags)`；幂等：`ERROR_NOT_FOUND` 也算成功；非 Windows 返回既有的「系统钥匙串读写仅在 Windows 桌面可用」）；
  - 新增 `#[cfg(windows)]` 真机单测 `wincred_roundtrip_with_unique_target`：唯一 target `buddy-switch:test:<uuid>`（**不碰任何真实服务槽位**）读空 → 写 → 读（字节一致）→ 覆盖写（中文）→ 读 → 删 → 读空 → 重复删幂等；RAII cleanup guard 兜底删除。
- **`adapters/agy.rs`**：新增 `#[cfg(windows)]` 真机单测 `real_windows_keychain_roundtrip_redirected_to_unique_target` —— 用注入点 `switch_native_with`（写入闭包）/ `collect_native_with`（读取闭包）把读写改道到唯一测试 target（**不碰真实 `gemini:antigravity` 槽位**）：整条 agy 凭据 JSON 经真实 Windows 凭据管理器写回 → 收录，断言 name / credential / refresh_credential / envelope.credential 无损 / credential_kind=oauth；结束时删除并读空。

#### 15.10.4 缺口 4 · agy 额度解锁非当前账号（Main）

- **`auth_center/mod.rs` `quota_refresh_with`**：`agy` 分支去掉「仅钥匙串当前登录账号才查」门禁——直接 `agy::quota_refresh(transport, envelope)`（信封保存收录当时的整条凭据 JSON，含 `refresh_token`；令牌过期或临期时按下述配置请求 `oauth2.googleapis.com/token`，新令牌仅用于本次查询，不回写信封）；无信封的手动账号仍按既有规则 `skipped`。**不再**为了判断「是否当前账号」去读系统钥匙串。
- **+1 单测** `quota_refresh_agy_uses_envelope_for_non_current_account`（隔离 home、全程不读钥匙串）：`add_authorized` 带完整凭据信封 → `FakeTransport` 2 响应（`loadCodeAssist` 返回 project + tier `Pro`；`retrieveUserQuota` 返回 `gemini-2.5-pro` remainingFraction 0.4）→ `{refreshed:1, skipped:0}`、plan=Pro、source=agy、window `pro`、used 60、共 2 请求。
- `agy` 额度查询：访问令牌剩余有效期超过 60 秒时直接查询，不读取客户端配置。过期、剩余不超过 60 秒或过期时间未知时，需要信封中的 `refresh_token`，以及运行时环境变量 `BUDDY_SWITCH_AGY_OAUTH_CLIENT_ID` 和 `BUDDY_SWITCH_AGY_OAUTH_CLIENT_SECRET`。配置须与原授权的 OAuth 客户端匹配，不随应用分发，也不要提交到仓库。
- 任一配置缺失或为空白时，刷新在发出请求前停止。没有匹配配置时，请在官方客户端重新登录后重新收录。测试仅使用虚构配置和 `FakeTransport`，未在线验证。

#### 15.10.5 缺口 5–7 · 核对收口（Main，只核对 + 写实）

- **workbuddy / codebuddy 额度**：workbuddy 走区域 `billing_base`（`/billing/meter/get-user-resource-summary`、`/v2/billing/meter/get-enterprise-user-usage`，不受账号域名控制）；codebuddy `base_url(domain)` 先校验字符集，再过白名单 `ALLOWED_DOMAIN_SUFFIXES = [codebuddy.cn, codebuddy.ai, workbuddy.cn, copilot.tencent.com, copilot-staging.tencent.com, copilot.qq.com, copilot-staging.qq.com]`（`host == suffix` 或 `.suffix` 后缀），不在白名单返回「CodeBuddy 站点不在额度白名单: <host>」——既有 `quota_rejects_unwhitelisted_domain` + `codebuddy_collect_requires_closed_switch_and_quota` + `workbuddy_collect_requires_closed_switch_and_quota` 测试钉住。**核对通过，不改代码。**
- **claude open_terminal**：`adapters/claude.rs::terminal_launch`（账号目录 `store_dir/auth_center/claude/<sanitized-account-id>`，只放 `.credentials.json` + `.claude.json`，env 只注入 `CLAUDE_CONFIG_DIR`，display `CLAUDE_CONFIG_DIR=… claude`）已有 `terminal_launch_writes_account_dir_and_env` 单测 + `auth_center/mod.rs::claude_cli_flow_collects_native_switch_and_terminal`（注入假 launcher 验证 `open_terminal_with_launcher` 全链路）。**核对通过**；波次四复核：`codex` 的能力位 `terminal_entry=false`（与 cc-switch 一致，codex 没有账号级终端入口），原文「codex terminal_entry=true」是笔误，已加回归钉住（见 §15.11）。
- **测试锁**：`auth_center/**` 所有改 home / env 的单测均经 `adapters::env_test_lock()`（跨 adapter / mod.rs 串行）；mod.rs 全部 `HomeOverrideGuard::set` 前均 `home_lock()`（= `env_test_lock()`）；claude / dsh / kimi / workbuddy / qoder 的 env 写测试均取该锁（qoder 另隔离 `APPDATA`）；旧「7 家 P1 占位错误」测试已在波次二删除并替换为真实路径测试。**核对通过。**
- **`ready` 复核**：`src/v4/features/accounts/accounts-auth-model.ts` `AUTH_SERVICES` 10 家 `ready: true`（磁盘复核，波次二已翻）。

#### 15.10.6 波次三验收

| 命令 | 结果 |
|:--|:--|
| `cargo test -p buddy-switch-core --lib auth_center::` | **109 passed / 0 failed**（波次二 93；+16 = xai +5 / agy adapter +1 / native +1 / mod.rs +2 / qoder adapter +7） |
| `cargo test -p buddy-switch-core --lib auth_center::adapters::qoder` | **13 passed / 0 failed**（原 6 + 新 7） |
| `cargo test -p buddy-switch-core --lib modules::qoder::` | **218 passed / 0 failed / 6 ignored** |
| `cargo test -p buddy-switch-core --lib`（全量） | **3047 passed / 0 failed / 10 ignored**（波次二基线 3031；+16） |
| `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server -p buddy-switch-rust --tests` | 通过（0 error） |
| `npx tsc --noEmit` | 0 error（本轮未改 TS，复核） |
| `npx vitest run src/v4/features/accounts` | **20 files passed**（本轮未改 TS，复核） |
| `npm run check:api` | 通过（`export-contract.test.ts` 37 passed） |
| `npm run check:capabilities` | 通过（93 字段 / 10 域 / 缺项 0；本轮未改 manifest） |

#### 15.10.7 波次三结束时仍未闭合（诚实清单）

- **§15.9 其余项状态不变**：P4 余项（`failover.*` / `accountPool.*` / `limits.maxAccounts` 等 / `keys[].caps` / `pricing.countFree` / `request.headers` / `transport` 证书类 / `catalog` 别名等）、授权 OAuth 账号真正进网关路由（codex / copilot / grokbuild）、P2（服务视图 / 表格视图切 `useAgentAccounts`、额度页三 tab 接 `CapacityMeter`、WorkBuddy 5 程序位抽屉）、P5（11 字段）、P6、DP-1～DP-18 未逐项回复、「WorkBuddy 客户端是否绑定 3 个可编辑供应商」未回复。
- **`open_terminal` 仍仅 `claude`**：波次四已核对——能力位里只有 `claude` 的 `terminal_entry=true`，`codex` 为 `false`（与 cc-switch 一致：codex 没有按账号的终端入口，原「`codex` 的 `terminal_entry=true` 但终端入口未接」系笔误）；`open_terminal` 对 codex 明确返回「codex 不支持终端登录入口」，并已加回归测试（§15.11）。
- **qoder 在线端到端未打真网**：离线由 `cfg(test)` 挂载点 + 本地 mock 覆盖 4 条路径；真实 Qoder 线上端点行为仍需一次真机在线验证（离线测试不依赖、也不证明线上契约）。
- **grokbuild 账单为启发式解析**：gRPC-web 响应无公开 .proto，字段定位与 cc-switch / CodexBar 同源；未在线打真 grok 账号；xAI 若改结构会解析失败（落 `lastError` 保留旧缓存）。
- **agy 钥匙串回归测试不碰真实槽位**：真机往返只针对唯一测试 target（保护用户本机 `gemini:antigravity` 真实登录）；真实槽位的读写仍走同一 `wincred_*` 实现。
- **agy 非当前账号额度依赖信封 refresh_token**：收录后凭据未过期则直接可用；过期需 Google OAuth 刷新成功（与参考一致），未在线验证。

### 15.11 波次四（2026-12-26 傍晚）· 闭合「仍存在的限制」可离线收口项（qoder Global / 挂载点 / mock 关闭 / 锁 / Desktop 槽 + codex 终端口径纠偏 + grokbuild 真机探针）

> 触发：用户「继续并行解决限制问题」。两条并行工作流：**OrganizerAgent**（复用 `o_0000XFYMQUD`）→ 上轮「五、仍存在的限制」#1/#3/#4/#5/#6；**MainAgent** → 复核 §15.10.7 的 codex `open_terminal` 口径 + 给 grokbuild 补在线探针 + 文档 / 回归 / 全量验收。

#### 15.11.1 qoder 限制 1 · Global 区域端到端覆盖（OrganizerAgent）

`crates/buddy-switch-core/src/modules/auth_center/adapters/qoder.rs` 沿用同一套 `IsolatedEnv`（`BUDDY_SWITCH_HOME` + `APPDATA` 双隔离、持 `env_test_lock`）+ `MockServer`，新增 4 条 Global 用例（原有 7 条 CN 用例保留）：

1. `adapter_login_start_global_uses_global_realm_and_machine_id_file` —— `login_start("global")`：授权页 `https://qoder.com/device/selectAccounts?`（非 `qoder.com.cn`）、global `client_id=e883ade2-e6e3-4d6d-adf7-f92ceff5fdcb`、`challenge` / `challenge_method=S256` / `nonce` / `machine_id` 齐全、无 `redirect_uri`；`machine_id` 落 `~/.buddy-switch/qoder/oauth_machine_id.global.txt`，不创建 CN 的 `oauth_machine_id.cn.txt`。
2. `adapter_login_poll_global_pending_then_done_maps_global_account` —— mock `/api/v1/deviceToken/poll` 首轮 202 → 次轮 200（`token=dt-g` / `refresh_token=drt-g`）+ `/api/v1/userinfo`（`id=uid-g` / `name=环球`）：首轮 `Pending`、次轮 `Done`；`identity.login=环球` / `org=uid-g` / `edition=global`；信封 `{"kind":"qoder-snapshot","region":"global","uid":"uid-g"}` 且不含令牌；写 Global 账号库（`domain=qoder.com`），不污染 CN 库。
3. `adapter_quota_refresh_global_reads_usage_and_plan_from_openapi` —— seed Global 账号 + mock `/api/v2/quota/usage`（`userQuota{remaining:42,used:8,total:50}`）+ `/api/v2/user/plan`（`planName=Pro Global`）：`plan=Pro Global`、`source=qoder`、窗口 `used=8/limit=50/label=Qoder 额度`、`credits{balance:42,used:8,remaining:42}`、`balance=42`；请求头 `Authorization: Bearer dt-g`（用 Global 库令牌）。
4. `adapter_switch_native_global_writes_global_cli_slot` —— Global CLI 槽 `~/.qoder/.auth/user`（CN 是 `~/.qoder-cn`）；`switch_native` 写回 `token=dt-g` / `refreshToken=drt-g` / `user.id=uid-g` / `user.name=环球`，`requires_restart=false`；读路径 `profile::current_uid_for(Global, KIND_CLI)==Some("uid-g")`、CN 为 `None`，且不创建 `~/.qoder-cn`。

#### 15.11.2 qoder 限制 3 · openapi 基址挂载点铺到其余端点（OrganizerAgent）

- `crates/buddy-switch-core/src/modules/qoder/mod.rs` 的 `openapi_base(region)` 成为**唯一 openapi 基址入口**（生产 = `realm_spec(region).openapi_base`，`cfg(test)` 可覆盖）。
- `qoder/api.rs`：`post_refresh`（令牌刷新）、`exchange_pat`、`checkin_status`、`checkin_claim`、`quota_usage`、`user_plan` 全部改走 `super::openapi_base(region)`（原 `spec.openapi_base`）；`qoder/campaign.rs`：`pro_pack_status` / `claim_pro_pack` / `fetch_campaigns` / `claim_campaign` 改走 `super::openapi_base(region)`（`&base` 传参适配）。`web_usage.rs` 用 website 基址（不是 openapi），保持不动（既有单测 `urls_use_website_base_not_openapi` 钉住）。
- 新增 1 条离线测试 `qoder_openapi_override_reaches_unmounted_refresh_endpoint`：覆盖基址 → `api::refresh_token(Cn, RefreshKind::Device, "drt-old")` 打本地 mock（`POST /api/v1/deviceToken/refresh`），返回 `dt-renewed` / `drt-renewed`，命中 1 次且请求体含 `drt-old`。

#### 15.11.3 qoder 限制 4/5/6 · Desktop 槽、锁纪律、mock server 关闭（OrganizerAgent）

- **Desktop 槽（限制 4）**：`qoder/switch.rs` +1 测试 `desktop_global_writeback_uses_global_app_dir_and_preserves_unknown_fields` —— 用注入编解码替身跑 `switch_desktop(Global, …)`：路径来自 global 常量表（`…/com.qoder.app.stable/auth.v1.dat`），写回 `token` / `refreshToken` / `user.id` / `user.name`，保留 `unknownField` / `anotherUnknown`，不触碰 CN 桌面凭据。adapter 的 `switch_native` 仍固定 CLI 槽（与参考一致）；Desktop 真实编码器走 Electron safeStorage（Windows 上 DPAPI，造不出合法 `Local State`），故公开入口的 Desktop 写回无法离线成功（已有 `desktop_encrypt_entry_reports_missing_local_state` 钉住报错口径）。
- **锁纪律（限制 5）**：`qoder/test_support.rs` 模块文档明确：两个覆盖槽（`OPENAPI_SLOT` / `PROBE_SLOT`）是**进程级全局状态、仅 `cfg(test)`**，凡调用 `override_openapi_base` / `override_program_running` 的测试必须先持 `auth_center::adapters::env_test_lock()`（`IsolatedEnv` 构造顺序：最先取锁、最后释放），覆盖窗口尽量短；读取侧 `openapi_base_for` / `program_running_override` 只短持槽锁克隆，不在 await / 网络期间持锁。`std::sync::Mutex` 无法自检重入，故不提供运行时断言（靠纪律 + 构造顺序）。
- **mock server 优雅关闭（限制 6）**：`adapters/qoder.rs` 的 `spawn_mock_server` 改为返回 `MockServer`（RAII 句柄：`shutdown: Option<oneshot::Sender<()>>` + `join: Option<std::thread::JoinHandle<()>>`），server 线程里 `axum::serve(listener, app).with_graceful_shutdown(rx)`；`Drop` 发信号并 `join`，不再留 detached 线程。所有适配器离线用例改用它。
- **辅助**：`qoder/oauth.rs` 新增 `#[cfg(test)] force_session_expired_for_test(login_id)`（把会话 `expires_at` 拨到过去，用于超时分支离线测试）。

#### 15.11.4 §15.10.7 口径纠偏 · codex `open_terminal`（MainAgent）

- **核对结论**：`upstream_providers::registry()` 里 `codex.switch.terminal_entry == false`（与 cc-switch 一致：cc-switch 只有 provider 级 `codex_terminal` 启动，不按账号开终端；10 家能力位里只有 `claude` 为 `true`）。§15.9 / §15.10.5 / §15.10.7 里「`codex` 的 `terminal_entry=true` 但终端入口未接」是波次三文档笔误，已更正；`open_terminal` 对 codex 实际返回「codex 不支持终端登录入口」，前端 `AuthCenterView` 也只给 claude 渲染「终端」按钮。
- **回归钉住**：
  - `crates/buddy-switch-core/src/modules/upstream_providers.rs` `auth_capability_covers_ten_services`：断言只有 `claude` 的 `terminal_entry=true`、`codex` 为 `false`；
  - `crates/buddy-switch-core/src/modules/auth_center/mod.rs` `claude_cli_flow_collects_native_switch_and_terminal`：补 codex 账号 `open_terminal` ⇒ `Err` 含「codex 不支持终端登录入口」；
  - `src/v4/features/accounts/__tests__/AuthCenterView.test.tsx`：断言 codex 行没有 `open-terminal|` 按钮（不只 claude 有）。

#### 15.11.5 §15.10.7 余项 · grokbuild 真机探针（MainAgent）

- `crates/buddy-switch-core/src/modules/auth_center/adapters/xai.rs` 新增 `#[ignore = "真机探针：需 GROK_LIVE_ACCESS_TOKEN（本机无 Grok 账号）"] fn live_grok_quota_probe()`：读 `GROK_LIVE_ACCESS_TOKEN`，用 `ReqwestTransport` 调 `quota_refresh`，打印 `AccountQuotaCache` 并断言 `source=grokbuild`、单窗口、`used ∈ [0,100]`。离线测试仍不等于线上已验证；有 Grok 账号的人可一条命令在线核：
  `GROK_LIVE_ACCESS_TOKEN=… cargo test -p buddy-switch-core --lib live_grok_quota_probe -- --ignored --nocapture`

#### 15.11.6 波次四验收

| 命令 | 结果 |
|:--|:--|
| `cargo test -p buddy-switch-core --lib auth_center::` | **114 passed / 0 failed / 1 ignored**（波次三 109；+5 qoder Global / 挂载点用例；+1 ignored = grokbuild 真机探针） |
| `cargo test -p buddy-switch-core --lib auth_center::adapters::qoder` | **18 passed / 0 failed**（波次三 13：+5 = Global×4 + unmounted refresh×1） |
| `cargo test -p buddy-switch-core --lib modules::qoder::` | **219 passed / 0 failed / 6 ignored**（波次三 218；+1 = Desktop Global 写回） |
| `cargo test -p buddy-switch-core --lib`（全量） | **3053 passed / 0 failed / 11 ignored**（波次三 3047 / 10 ignored；+6 passed、+1 ignored） |
| `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server -p buddy-switch-rust --tests` | 通过（0 error） |
| `npx tsc --noEmit` | 0 error |
| `npx vitest run src/v4/features/accounts` | **20 files / 185 passed**（+1 断言：codex 行无终端按钮） |
| `npm run check:api` | 通过（`export-contract.test.ts` 37 passed） |
| `npm run check:capabilities` | 通过（93 字段 / 10 域 / 缺项 0） |

#### 15.11.7 波次四结束时仍未闭合（诚实清单）

- **qoder 真机在线未打**：Global / CN 离线用例与「挂载点」都只用本地 mock（响应形状按 `qoder` 模块现有解析与真机取证注释构造）；真实线上契约仍需用 `QODER_LIVE_UID` / `QODER_LIVE_ACCESS_TOKEN` 跑 qoder 模块既有的 `#[ignore]` 真机探针。挂载点覆盖 `api.rs` 全部 openapi 调用 + `campaign.rs` 4 处；`web_usage` 属 website 基址不在 openapi 挂载范围。
- **qoder Desktop 槽**：经公开入口 + 真实编码器（Electron safeStorage / DPAPI）离线不可测；离线只覆盖 `switch_desktop` 注入编解码替身（含 Global 新用例）与真实编码器缺 `Local State` 的报错测试；adapter 的 `switch_native` 仍只走 CLI 槽。
- **grokbuild 账单为启发式解析**：同 §15.10.7；已补 `live_grok_quota_probe`（ignored），仍需 Grok 账号执行；xAI 改结构会解析失败并落 `lastError` 保留旧缓存。
- **agy 钥匙串真机往返只针对唯一测试 target**（保护本机 `gemini:antigravity` 真实登录）；`agy` 非当前账号额度依赖信封 `refresh_token`，Google OAuth 刷新未在线验证（同 §15.10.7）。
- **§15.10.7 其余未闭合项状态不变**：P4 余项、授权 OAuth 账号真正进网关路由（codex / copilot / grokbuild）、P2、P5、P6、DP-1～DP-18（按推荐 A 执行）、「WorkBuddy 客户端是否绑定 3 个可编辑供应商」未回复。

---

### 15.12 波次五（2026-12-26 晚）· P4 `catalog.aliases` / `catalog.priceOverrides` 接入网关执行层 + qoder Desktop 公开入口写回与失败 / 退避分支离线闭环

> 触发：用户「限制继续解决」。两条并行工作流：**MainAgent** → §15.11.7「P4 余项」里可离线闭环的 `catalog.aliases` + `catalog.priceOverrides` 接进网关执行层；**OrganizerAgent**（复用 `o_0000XFYMQUD`）→ §15.11.7 qoder 限制「Desktop 槽经公开入口离线不可测」与「失败 / 退避分支未覆盖」。

#### 15.12.1 P4 切片 · `catalog.aliases` + `catalog.priceOverrides` 接入网关执行层（MainAgent）

- **core 带上目录**：`crates/buddy-switch-core/src/modules/providers.rs` 的 `ProviderRuntime`（`providers.rs:1736`）新增 `pub catalog: Option<ProviderCatalog>`，`runtime()`（`providers.rs:1894`）带 `record.catalog.clone()`；其余构造点（gateway 测试 runtime、server / `src-tauri` 的 `dedicated_port.rs`）都用了 `..Default::default()`，自动补 `None`，无需改。此前 `ProviderCatalog` 只被 core 的 `resolve_catalog` 用，网关执行层看不到。
- **模型别名进解析链**：`crates/buddy-switch-gateway/src/sources/provider.rs::resolve_model` 先按 `catalog.aliases` 查请求模型名（`requested_model_label` 去空白；目标 trim 后为空则忽略、视为未命中），命中即换成真实模型 id；再走原有 `model_filters.mappings` 反查 —— 两段可叠加（`fast → gpt-5-real → gpt-5-upstream`），未命中 / 空目标原样回落旧链（与 core `ResolvedCatalog::resolve_alias` 同义）。
- **模型级价格倍率覆盖**：新增 `sources/provider.rs::effective_price_rate(rt, model_label, upstream_model, now_ms)` = `price_multiplier(rt.pricing, now_ms)`（`priceRate × rateWindows[now]`，原样保留）× `catalog.priceOverrides` 命中值（先按请求侧模型名，再按解析后的上游模型名；非有限 / 负数覆盖忽略按 1.0；`0` 是合法倍率 = 免费模型；总结果非有限 / 负回落 1.0）。`relay_runtime` 的 `price_rate` 由 `price_multiplier` 改调它（该请求的倍率 / 成本记账随请求生效）。
- **capability manifest 同步**：`provider_capabilities.rs` 里 `catalog.aliases` / `catalog.priceOverrides` 的 `gatewayHook` 从「仅 `provider_capabilities::resolve_catalog`」补成同时标出 `sources/provider.rs::resolve_model` / `sources/provider.rs::effective_price_rate`；`node scripts/check-capabilities.cjs --emit-ts` 重新生成 `src/v4/features/providers/capabilities.generated.ts`（93 字段 / 10 域 / 缺项 0 不变）。
- **新增 2 条网关单测**（`sources/provider.rs` 文件末尾 `mod tests`）：
  - `resolve_model_maps_catalog_alias_to_real_model`：别名命中（URL 侧 bare 名与 body `model` 两路）、未命中 / 空目标原样、与旧 `modelFilters.mappings` 叠加（`fast → gpt-5-real → gpt-5-upstream`）。
  - `catalog_price_override_multiplies_price_rate`：命中 `2.0 × 1.5 = 3.0`、别名场景按上游模型名命中、未命中只乘 `priceRate`、负数覆盖忽略、`0` 保留、无 pricing / 无 catalog 回落 `1.0`。
- 未动：`catalog.effortOverrides` 仍未接网关（同 §15.11.7）。

#### 15.12.2 qoder 限制 1 · Desktop 槽公开入口成功写回离线闭环（OrganizerAgent）

- `crates/buddy-switch-core/src/modules/qoder/test_support.rs` 新增**第三个** `#[cfg(test)]` 覆盖槽 `override_desktop_codec(encode, decode) -> DesktopCodecGuard`（进程级 Mutex 存函数指针，独立串行锁 + Drop 还原；`desktop_codec_override()` 读取侧短持槽锁克隆函数指针）；模块文档的锁纪律同步补上该槽（调用方须持 `auth_center::adapters::env_test_lock()`）。
- **接入点（仅 `#[cfg(test)]` 分支，生产语义不变）**：`qoder/switch.rs` 的桌面槽写回入口 `switch_desktop_via_entry`（`switch_account_for_with → switch_desktop` 真实 Electron safeStorage 加解密调用点，覆盖生效时改走替身）、`qoder/profile.rs::read_desktop_credential` 的解密（覆盖生效时走替身解码）——写路径与读路径同源。
- **新增 2 条 `switch.rs` 单测**（`modules::qoder::switch::tests`，持 `env_test_lock()` + `TestEnv`）：
  - `desktop_writeback_succeeds_through_entry_with_overridden_codec`：走**公开入口** `switch_account_for_with(Global, Desktop, "u-g", |_| false)` 成功写回 `…/com.qoder.app.stable/auth.v1.dat`（`written.form=electron-safe-storage`、`written.path` 一致、`written.tokenMasked` 不泄漏明文、`backupPath` 存在）；写回后 `token` / `refreshToken` / `user.id` / `user.name` 更新，`unknownField` / `anotherUnknown` / `user.email` 保留；`profile::current_uid_for(Global, KIND_DESKTOP) == Some("u-g")` 读回同源；不创建 CN 桌面凭据。
  - `desktop_entry_guard_still_refuses_while_codec_override_is_active`：覆盖生效时守卫 `|_| true` 仍拒绝（「请先退出」），文件逐字未动。
- **可证伪性**：删掉覆盖分支后，Windows 上会因缺合法 `Local State` 在真实 DPAPI 入口报错，第一条用例立刻变红。
- 仍未闭合（诚实）：真实 DPAPI / Electron safeStorage 编码器参与的公开入口成功路径**仍然离线不可测**（替身绕开了真实编码器；真机验证需装有 Qoder Desktop 并走真实写回）；adapter 的 `switch_native` 仍固定写 CLI 槽。

#### 15.12.3 qoder 限制 3 · 失败 / 退避分支离线覆盖（OrganizerAgent）

- `qoder/api.rs` 新增 `#[cfg(test)] RefreshEncodingResetGuard`（`acquire()` 把进程级 `REFRESH_ENCODING` 抹回 `None` 并记原值，Drop 还原；只包测试不改生产逻辑、不改公共签名）。
- **新增 3 条 `auth_center/adapters/qoder.rs` 离线 mock 用例**（`IsolatedEnv` + `MockServer` + `override_openapi_base`）：
  1. `qoder_refresh_415_backoff_switches_to_form_and_remembers_encoding`：首发 JSON 被 415 拒 ⇒ 自动改发 `application/x-www-form-urlencoded`（表单体含 `refresh_token`）重试成功；进程内记住 Form，下一发直接 form 首发（3 发：JSON → form → form）；guard drop 后恢复 JSON 首发（第 4 发 JSON 直接成功）。
  2. `qoder_checkin_status_maps_404_405_410_and_ok_body`：404 / 405 / 410 ⇒ `CHECKIN_REASON_NOT_FOUND (HTTP xxx)`；500 ⇒ 通用失败文案带状态码与 body、且不得归因为接口不存在；200 + 合法体 ⇒ 解析 `CheckinStatus`（`CLAIMED`、active、today_checked_in、浮点天数归一 3、数值字段）。
  3. `qoder_claim_campaign_maps_status_codes_and_error_codes`：`claim_campaign` 公开入口 409 ⇒ 幂等重放成功；400 + `errorCode=ALREADY_CLAIMED` ⇒ 幂等重放并保留 `failure_code`；500 ⇒ 失败文案含状态码与截断 body；200 + `CLAIMED` ⇒ 正常归类（金额 / 兑换码 / 非确认中）；命中 4 次 —— **领取路径本身没有重试**（现有实现如此，不新增 retry）。
- 备注：transient 404 的重试只在 **campaigns 聚合拉取**（`fetch_campaigns`）路径上，已有既有 mock 用例钉住（`one_transient_404_does_not_conclude_the_region_has_no_campaign` / `transient_404_is_retried_before_concluding_the_region_is_unavailable`）。

#### 15.12.4 波次五验收

| 命令 | 结果 |
|:--|:--|
| `cargo test -p buddy-switch-core --lib auth_center::adapters::qoder` | **21 passed / 0 failed**（波次四 18；+3 = refresh 415 退避 / checkin 状态归因 / claim_campaign 状态映射） |
| `cargo test -p buddy-switch-core --lib modules::qoder::` | **222 passed / 0 failed / 6 ignored**（波次四 219；+3，其中 `switch.rs` +2 = Desktop 公开入口成功写回 / 守卫仍拒绝） |
| `cargo test -p buddy-switch-core --lib auth_center::` | **117 passed / 0 failed / 1 ignored**（波次四 114；+3） |
| `cargo test -p buddy-switch-core --lib`（全量） | **3059 passed / 0 failed / 11 ignored**（波次四 3053；+6 passed） |
| `cargo test -p buddy-switch-gateway --lib sources::provider::tests` | **20 passed / 0 failed**（含新 2 条：catalog 别名 / priceOverrides） |
| `cargo test -p buddy-switch-gateway --lib`（全量） | **1377 passed / 0 failed / 2 ignored**（首跑 1 条无关偶发：`observability::tests::poll_config_change_detects_external_rewrite_and_rebuilds_pool` 并发共享 `happy_command()` 的固定临时脚本路径 `bs-observer-ok-<pid>/obs.cmd` 写文件失败；单跑通过、全量复跑全绿；本波次未改 `observability.rs`） |
| `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server -p buddy-switch-rust` | 通过（生产 `cfg`，0 error） |
| `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server -p buddy-switch-rust --tests` | 通过（测试 `cfg`，0 error） |
| `npx tsc --noEmit` | 0 error |
| `npx vitest run src/v4/features/accounts` | **20 files / 185 passed**（无前端改动，回归不变） |
| `npm run check:api` | 通过（`export-contract.test.ts` 37 passed） |
| `npm run check:capabilities` | 通过（93 字段 / 10 域 / 缺项 0；`capabilities.generated.ts` 已重新生成同步） |

#### 15.12.5 波次五结束时仍未闭合（诚实清单）

- **qoder 真机在线未打**：Global / CN 离线用例、415 退避、checkin / campaign 状态映射都打本地 mock（形状按现有解析与真机取证注释构造）；真实线上契约仍需用 `QODER_LIVE_UID` / `QODER_LIVE_ACCESS_TOKEN` 跑 qoder 模块既有 `#[ignore]` 探针。
- **qoder Desktop 真实编码器公开入口成功路径离线不可测**：本波次闭环的是「公开入口 → 写回 → 读回同源 → 守卫仍拒绝」的调用链（`override_desktop_codec` 替身编解码）；真实 DPAPI / Keychain / Electron safeStorage 编码器需装有 Qoder Desktop 真机验证；adapter 的 `switch_native` 仍只写 CLI 槽。`claim_campaign` 本身无重试（只在 campaigns 聚合拉取有 transient 404 重试）。
- **grokbuild 账单为启发式解析**：`live_grok_quota_probe` 仍 `#[ignore]`，需 `GROK_LIVE_ACCESS_TOKEN` 真机执行；xAI 改结构会解析失败并落 `lastError` 保留旧缓存。
- **agy 钥匙串真机往返只针对唯一测试 target**（保护本机 `gemini:antigravity` 真实登录）；`agy` 非当前账号额度依赖信封 `refresh_token`，Google OAuth 刷新未在线验证。
- **P4 其余余项（仍未接网关）**：`failover.*`、`accountPool.*`（含接线）、`limits.maxAccounts / maxSessions / maxImages / quotaResetAt / restCap`、`keys[].caps / spendCaps`、`pricing.countFree / billing`、`catalog.effortOverrides`、`request.headers`（口径未定 —— 旧 `requestHeaders` 已在 `provider.rs::apply_headers` 生效）、`request.searches` 等、`transport.clientCert / clientKey / serverCa / serverPin`。
- **授权 OAuth 账号真正进网关路由**（codex / copilot / grokbuild）：仍需 per-agent 端点 / 头注入（如 codex ChatGPT backend `/backend-api/codex/responses` + `chatgpt-account-id`）与 token 刷新，gateway `sources/upstream.rs` 目前只通用 `apply_credential` Bearer。
- **P2 / P5 / P6 与未决问题状态不变**：P2（服务视图 / 表格视图切 `useAgentAccounts`、额度页三 tab 接 `CapacityMeter`、WorkBuddy 5 程序位抽屉进统一投影）、P5（11 字段）、P6（导入）；DP-1～DP-18（按推荐 A 执行）、「WorkBuddy 客户端是否绑定 3 个可编辑供应商」未回复。

---

### 15.13 波次六（2026-12-26 晚）· P4 网关切片 `keys[].models` / `keys[].protocol` / `keys[].proxy` + `limits.maxImages` + qoder Windows 真实 DPAPI 往返与剩余离线分支

> 触发：用户「继续解决所有限制问题」。本波次受编排约束只有 1 个 Organizer（`o_0000XFYMQUD`，复用 → §15.13.2），MainAgent 直接做 §15.13.1 的网关切片；其余如实见 §15.13.4。

#### 15.13.1 P4 网关切片 · Key 级路由约束（models / protocol / proxy）+ 图片上限（MainAgent）

- **`keys[].models`（候选过滤）**：`crates/buddy-switch-gateway/src/sources/key_pool.rs` 新增 `candidates_for_request(provider_id, keys, primary_key, routing, now_ms, model_label, upstream_model, request_protocol)`：
  - `ProviderKey.models` 非空（trim 后过滤空串）时，请求侧 `model_label` 或解析后的 `upstream_model` 任一命中即合格；`*` 通配（任意长度，含空；`gpt-*`、`*sonnet*`、无 `*` 即精确），大小写敏感；`models` 空/全空白 = 不限。
  - 过滤后无池内可用 Key 时返回**空 Vec**，调用方报 400 `invalid_request_error` / `provider_no_eligible_key`（消息含供应商 id、模型、协议槽位），**不**静默回落不合格 Key；旧 `candidates_with_strategy` 行为不变（委托同一内部函数、`filter=None`）。
  - 主 `api_key` 兜底规则收窄：无可用池内 Key（未配池 / 全禁用 / 权重 0）仍按旧逻辑回落主 key；有池内 Key 且主 key 本身对应被过滤掉的池内 Key 时不再追加主 key 兜底（防绕过限制）；主 key 不属于池内 Key 时仍追加。
  - 槽位自带独立 `api_key`（`slot_has_own_key`）不走池过滤。
- **`keys[].protocol`（协议槽位过滤）**：`keys[].protocol` 空/空白 = 不限；否则归一化匹配当前请求的上游协议槽位（来自 `plan.upstream`，`sources/provider.rs::protocol_slot_token`）：`chat`（别名 `openai` / `openai-chat`）、`responses`（`openai-responses`）、`anthropic`（`anthropic-messages` / `messages` / `claude`）、`gemini`（`google-gemini` / `google`），大小写不敏感；无法识别的 protocol 值 fail-closed（该 Key 不合格）。
- **`keys[].proxy`（Key 级代理覆盖）**：`key_pool::key_proxy(keys, api_key)` 取 `enabled` 且 api_key 匹配的池内 Key 的 trim 非空 `proxy`；`sources/provider.rs::build_client_with_proxy(rt, model, key_proxy)`：Key 级代理 > `modelProxies` > `transport.proxy` > `proxyUrl` > 全局；发送循环里按候选 Key 构建/复用对应客户端（`http_client::client_with_options` 缓存），**无效代理地址**记 Key 失败并尝试下一候选，全部失败返回既有 502 `provider_upstream_error`；未配 Key 级代理的 Key 复用默认 `client.clone()`。`build_client(rt, model)` 保留为 `build_client_with_proxy(..., None)` 的薄包装。
- **`limits.maxImages`（单请求图片数上限）**：`crates/buddy-switch-gateway/src/provider_policy.rs::count_request_images(&Value) -> u32` 递归统计：OpenAI Chat / Responses 的 `type = image_url` / `input_image`、Anthropic 的 `type = image`（含 tool_result 嵌套 content）、Gemini `inlineData` / `fileData`（含 snake_case）且 mime 以 `image/` 开头；`sources/provider.rs::relay_runtime` 在解析模型后检查：`Some(n)` 且 `images > n` ⇒ 400 `invalid_request_error` / `provider_image_limit_exceeded`（消息含上限与实测张数，`record_failure` 计入）；`Some(0)` = 不允许任何图片；`None` = 不统计不限制。
- **capability manifest**：`provider_capabilities.rs` 四条 `gatewayHook` 从占位路径改为真实执行点（`limits.maxImages → provider_policy::count_request_images + sources/provider.rs::relay_runtime`；`keys.protocol` / `keys.models → sources/key_pool.rs::candidates_for_request + sources/provider.rs::select_key_candidates`；`keys.proxy → sources/key_pool.rs::key_proxy + sources/provider.rs::build_client_with_proxy`）；重新生成 `capabilities.generated.ts`（93 字段 / 10 域 / 缺项 0 不变）。
- **新增 7 条网关单测**：
  - `key_pool.rs`（+3）：`models_filter_limits_keys_and_blocks_primary_when_it_is_restricted`（通配 / 别名上游模型命中 / 全过滤返空 / 无池回落主 key / 主 key 兜底边界）；`protocol_filter_matches_slot_with_aliases_and_fails_closed_on_unknown`（四槽位 + 别名 + 空白不限 + 未知值剔除）；`key_proxy_reads_trimmed_override_only_for_enabled_matching_key`。
  - `provider_policy.rs`（+1）：`count_request_images_covers_chat_responses_anthropic_and_gemini_shapes`（Chat 2 张 / Responses 1 张 / Anthropic 含嵌套 2 张 / Gemini inlineData 图片 vs PDF 与 fileData 2 张 / 纯文本与空体 0）。
  - `sources/provider.rs`（+3）：`protocol_slot_tokens_cover_all_wires`；`select_key_candidates_enforces_model_and_protocol_restrictions`（400 `provider_no_eligible_key` + 槽位 key 不受过滤 + 无池旧兜底）；`build_client_with_proxy_honors_key_proxy_and_reports_invalid_url`（合法代理可建、非法代理 502）。

#### 15.13.2 qoder 剩余离线分支（OrganizerAgent · `o_0000XFYMQUD`）

- **Windows 真实 DPAPI / Electron safeStorage 公开入口往返**：
  - `vscode_cn_inject.rs` 新增 `#[cfg(all(test, windows))] dpapi_encrypt_for_test(&[u8]) -> Result<Vec<u8>, String>`（`CryptProtectData` + `LocalFree`，与既有 `dpapi_decrypt` 对称；生产构建不编译，生产仍不写回 DPAPI 密钥）。
  - `qoder/switch.rs` 新增 `#[cfg(all(test, windows))] desktop_writeback_roundtrips_with_real_windows_dpapi_local_state`：持 `env_test_lock()` + `TestEnv`（只隔离 `BUDDY_SWITCH_HOME` 与 `APPDATA`，不碰真实 `%APPDATA%`）；用 `CryptProtectData` 保护随机 32B 主密钥 → 写合法 `com.qoder.app.stable/Local State`（`os_crypt.encrypted_key = base64("DPAPI" + 密文)`）→ 用真实 `encrypt_electron_safe_storage` 生成 `v10` 布局的 `auth.v1.dat`（自洽验证真实解密回旧明文）→ **不装 `override_desktop_codec` / `override_program_running`**，直接调公开入口 `switch_account_for_with(Global, Desktop, "u-g", |_| false)`；断言 `ok=true`、`program=desktop-app`、`region=global`、`uid=u-g`、`written.form=electron-safe-storage`、路径一致、`tokenMasked` 不含明文、`backupPath` 存在、写回文件仍以 `v10` 开头、真实解密后 `token/refreshToken/user.id/user.name` 更新且 `schemaVersion/unknownField/anotherUnknown/user.email/refreshTokenExpiresAt` 保留、`profile::current_uid_for(Global, KIND_DESKTOP)` 读回同源、备份可解回旧明文、不创建 CN 桌面凭据。**本机 Windows 真跑通过**。
- **campaign `showCampaign=false` 原生身份自愈重试（离线 mock）**：
  - `qoder/test_support.rs` 新增第四个覆盖槽 `override_native_identity(initial, refresh) -> NativeIdentityGuard`（RAII、独立槽锁、Drop 还原；`native_identity_override()` 供读取侧短持锁取 `Option<(Option<NativeIdentity>, Option<NativeIdentity>)>`）；`qoder/native.rs::cached_identity` 增加 `#[cfg(test)]` 分支：有覆盖时 `force ? refresh : initial`（非 test 不编译），生产 runtime-info 路径不变。
  - `auth_center/adapters/qoder.rs` 新增 2 条 mock（走公开入口 `campaign::fetch_campaigns` + `override_openapi_base`）：
    - `qoder_campaign_self_heal_retries_with_fresh_native_identity`：首发带身份 A 的 `cosy-machinetoken: tok-a`、返回 `showCampaign=false` ⇒ `cached_identity(force=true)` 得 B ⇒ 第二发带 `tok-b` 且 `showCampaign=true` ⇒ 快照 `ok/available/show_campaign` 为真、`identity=native`、1 条活动、无 error、`hits==2`。
    - `qoder_campaign_self_heal_skips_retry_when_refresh_identity_is_none`：强刷返回 `None` ⇒ 只发 1 发（仅 `tok-a`），保留首发 `showCampaign=false` 快照（`ok=true`、0 条、无 error）。
- **`api::checkin_claim` 离线 mock**（`qoder_checkin_claim_maps_success_payload_and_non_2xx_errors`）：200 正常领取 / 200 幂等（`ALREADY_CLAIMED`）⇒ 原始 JSON 载荷透传（字段不重写）；404 / 405 / 410 / 500 ⇒ 统一 `签到领取失败: HTTP xxx <截断 body>`、**不**归因为接口不存在（现状即如此，未改生产）；200 非 JSON ⇒ `签到响应不是 JSON`；7 次调用恰 7 发（**无重试**）。
- **`api::exchange_pat` 离线 mock**（`qoder_exchange_pat_maps_success_and_error_statuses`）：200 ⇒ 按 `parse_refresh_response(Job)` 解析（`token→access_token`、`expires_in`(ms) 换算到期秒、无 `refresh_token` 且 previous 为空 ⇒ `None`）；401 / 400 ⇒ `PAT 交换失败: HTTP xxx <截断body>` 且不重试；200 非 JSON ⇒ `交换响应不是 JSON`。
- **Pro 包 403 分支**（`campaign::tests::pro_pack_403_means_unavailable_without_retry`）：`pro_pack_status_at` 403 ⇒ `available=false, eligible=false, error=null`（同 404/410，查询成功不可领，命中 1 次不重试）；`claim_pro_pack_at` 403 ⇒ `ok=false, already=false, available=false, message="Pro 升级包活动已下线或本区域不可用"`（命中 1 次不重试）。

#### 15.13.3 波次六验收

| 命令 | 结果 |
|:--|:--|
| `cargo test -p buddy-switch-core --lib auth_center::adapters::qoder` | **25 passed / 0 failed**（波次五 21；+4 = 自愈重试 ×2 / checkin_claim / exchange_pat） |
| `cargo test -p buddy-switch-core --lib modules::qoder::` | **224 passed / 0 failed / 6 ignored**（波次五 222；+2 = Windows 真实 DPAPI 往返 / Pro 包 403） |
| `cargo test -p buddy-switch-core --lib auth_center::` | **121 passed / 0 failed / 1 ignored**（波次五 117；+4） |
| `cargo test -p buddy-switch-core --lib`（全量） | **3065 passed / 0 failed / 11 ignored**（波次五 3059；+6） |
| `cargo test -p buddy-switch-gateway --lib sources::key_pool::tests` | **8 passed / 0 failed**（+3） |
| `cargo test -p buddy-switch-gateway --lib provider_policy::tests` | **9 passed / 0 failed**（+1） |
| `cargo test -p buddy-switch-gateway --lib sources::provider::tests` | **23 passed / 0 failed**（+3） |
| `cargo test -p buddy-switch-gateway --lib`（全量） | **1384 passed / 0 failed / 2 ignored**（波次五 1377；+7） |
| `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server -p buddy-switch-rust` | 通过（生产 `cfg`，0 error） |
| `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server -p buddy-switch-rust --tests` | 通过（测试 `cfg`，0 error） |
| `npx tsc --noEmit` | 0 error |
| `npx vitest run src/v4/features/accounts` | **20 files / 185 passed**（无前端改动，回归不变） |
| `npm run check:api` | 通过（37 passed） |
| `npm run check:capabilities` | 通过（93 字段 / 10 域 / 缺项 0；`capabilities.generated.ts` 已重新生成同步） |

#### 15.13.4 波次六结束时仍未闭合（诚实清单）

- **真实线上契约仍未打**：qoder 线上字段形态 / 状态码（Global / CN 真机 `#[ignore]` 探针需 `QODER_LIVE_UID` / `QODER_LIVE_ACCESS_TOKEN`）；grokbuild 账单启发式解析需 `GROK_LIVE_ACCESS_TOKEN` 跑 `live_grok_quota_probe`；agy 非当前账号额度依赖信封 `refresh_token`，Google OAuth 刷新未在线验证；agy 钥密串只验证唯一测试 target。
- **qoder 真实密钥链路的平台边界**：本波次在 Windows 上验证了**真实 DPAPI + Electron safeStorage** 公开入口往返；macOS Keychain / Linux `secret-tool` 的真实 `Local State` 往返仍未离线验证（同一测试 `cfg(all(test, windows))`）；真实线上字段形状未在线验证；`cached_identity(force=true)` 的真实 runtime-info 组件路径未走（自愈重试用 `override_native_identity` 替身）；`checkin_claim` 404/405/410 现状**不**单独归因（统一通用失败），属既有行为未改。
- **P4 其余余项（仍未接网关）**：`failover.*`（`sink` / `useFirst` / `noStandIn` / `affinityTtlMs` / `patienceMs` / `firstTokenTimeoutMs`）、`limits.maxAccounts / maxSessions / queueLimit / quotaResetAt / restCap`、`pricing.countFree / billing`、`request.passErrors / searches / codexAsSent / flex / promptAsWritten / additionalTools / nativeCompaction / pinUpstream / imageFilesOff / unredacted`、`transport.clientCert / clientKey / serverCa / serverPin`、`accountPool.*`（含接线）、`keys.caps.*` / `keys.spendCap` / `keys.plan` / `keys.id` 归因（`keys.name` 仅展示）、`catalog.effortOverrides`、`request.headers`（口径未定 —— 旧 `requestHeaders` 已在 `provider.rs::apply_headers` 生效）。
- **授权 OAuth 账号真正进网关路由**（codex / copilot / grokbuild）：仍需 per-agent 端点 / 头注入（如 codex ChatGPT backend `/backend-api/codex/responses` + `chatgpt-account-id`）与 token 刷新，gateway `sources/upstream.rs` 目前只通用 `apply_credential` Bearer。
- **P2 / P5 / P6 与未决问题状态不变**：P2（服务视图 / 表格视图切 `useAgentAccounts`、额度页三 tab 接 `CapacityMeter`、WorkBuddy 5 程序位抽屉进统一投影）、P5（11 字段）、P6（导入）；DP-1～DP-18（按推荐 A 执行）、「WorkBuddy 客户端是否绑定 3 个可编辑供应商」未回复。

### 15.14 波次七（2026-12-26 晚）· P4 网关切片 2（Key 级限流 / TLS 证书 / effortOverrides / additionalTools / flex）+ 授权 OAuth 账号进网关路由（codex / copilot；grokbuild 如实无专属注入）

> 触发：用户「未闭合问题需要继续完成，直至没有问题」。本波次两条并行工作流：MainAgent 做 §15.14.1（`provider.rs` / `provider_policy.rs` / `key_pool.rs` / `http_client.rs`）；OrganizerAgent `o_000097V08sR` 做 §15.14.2（仅 `sources/upstream.rs`，文件不重叠）。其余仍未闭合项如实见 §15.14.4。

#### 15.14.1 P4 网关切片 2 · per-key 限流 + TLS 证书 + 思考档覆盖 + 附加工具 + Flex 档（MainAgent）

- **`keys[].caps.maxConcurrency` / `keys[].caps.maxRpm`（每 Key 独立限流）**：
  - `sources/key_pool.rs` 新增 `key_caps(keys, api_key) -> (u32, u32)`（读 `ProviderKeyCaps.max_concurrency / max_rpm`，`None → 0` 不限）与 `key_scope(provider_id, api_key) -> String`（`{provider_id}:{FNV-1a 64 位哈希}`，不含明文 Key；与 `key_pool::key_scope` 单测断言明文不出现）。
  - `sources/provider.rs::relay_runtime` 在候选 Key 取得 `key_client` 后、`record_use` / 发送前：任一上限 > 0 时以 `prov|key|{scope}|c{conc}|r{rpm}` 走既有 `sources/throttle.rs::acquire(conc, rpm, wait)`（并发闸 + 60s 滑动窗口 RPM）；许可 `_key_permit` 持有至该次循环迭代结束（请求完成前不释放并发占位）。
  - 限流排队超时：还有下一候选 Key ⇒ `forget_drain` + `note_key_failure` + `continue` 换 Key；已是最后一把 ⇒ `record_failure` 并返回 429 `rate_limit_error` / `source_rate_limited`，消息「供应商 `{id}` 的 API Key 限流排队超时（{reason}），请稍后再试。」。
- **`transport.serverCa` / `transport.clientCert` / `transport.clientKey`（出站 TLS 证书）**：
  - `sources/http_client.rs`：`ClientOptions` 由 `Copy` 改为 `Clone + Default + PartialEq + Eq`，新增 `server_ca / client_cert / client_key: Option<String>`；`cache_tag()` 追加三字段 FNV 标签 `ca{..}cc{..}ck{..}`（非空 PEM 与默认客户端不共用连接池）；空白 PEM 视同未配置（`non_blank`）。
  - `client_with_options`：`serverCa` 先显式校验 `-----BEGIN CERTIFICATE-----` / `-----END CERTIFICATE-----` 块形态（reqwest `Certificate::from_pem` 会把任意字节当 DER 兜底，先拦明显非法输入）再 `from_pem` + `add_root_certificate`（追加信任根，不替换系统根）；`clientCert` / `clientKey` 必须成对（只给其一 ⇒ `clientCert 与 clientKey 必须成对配置`），分别校验 PEM 证书块 / `-----BEGIN … PRIVATE KEY-----` 块后拼成链交 `reqwest::Identity::from_pem`（`clientCert/clientKey 解析失败：…`）。
  - `sources/provider.rs::build_client_with_proxy` 从 `rt.transport` 透传三字段；`serverPin` 仍未接入。
- **`catalog.effortOverrides`（模型思考档覆盖）**：`provider_policy.rs::apply_effort_override(body, effort)` 仅在请求体**已有**字符串思考档字段时改写（OpenAI Chat 顶层 `reasoning_effort`、OpenAI Responses `reasoning.effort`、Anthropic `output_config.effort`），不凭空新增字段；`effort` 空白不改；`provider.rs::apply_catalog_and_tool_overrides` 先按请求侧 `model_label`、再按上游 `upstream_model` 查覆盖。
- **`request.additionalTools`（附加工具声明）**：`provider_policy.rs::apply_additional_tools(body, tools)`：空列表不改；`tools` 缺省 / `null` 新建数组；已有数组追加且同值不重复；`tools` 非数组不改（不覆盖上游协议形状）。
- **`request.flex`（Flex 低优档）**：`provider_policy.rs::apply_flex_tier(body, flex)`：`flex=true` 且请求体 `service_tier` 缺省或为 `null` ⇒ 写 `"service_tier":"flex"`；请求已自带非空 `service_tier`（如 `priority`）保持原值。
- **`request.replyHeaders`（核对为已生效，仅改 manifest 占位）**：`provider.rs::relay_runtime` 早在回包处按 `reply_header_value_ok` 过滤后写入 `response.headers_mut()`；本波把 manifest `gatewayHook` 从占位 `outbound/mod.rs` 改为真实执行点。
- **capability manifest**：更新 9 条 `gatewayHook`（`catalog.effortOverrides`、`request.additionalTools`、`request.replyHeaders`、`request.flex`、`transport.serverCa / clientCert / clientKey`、`keys.caps.maxConcurrency / maxRpm`）；`node scripts/check-capabilities.cjs --emit-ts` 重生成 `capabilities.generated.ts`（93 字段 / 10 域 / 缺项 0 不变）。
- **新增 7 条网关单测**：
  - `key_pool.rs`（+1）：`key_caps_reads_per_key_concurrency_and_rpm_without_leaking_key`（读 per-key caps、None→0、`key_scope` 不含明文）。
  - `provider_policy.rs`（+3）：`effort_override_only_rewrites_existing_effort_fields`（三种协议形状 + 不新增 + 非字符串不改 + 空白不改）；`additional_tools_merge_into_tools_array_without_duplicates`（缺省新建 / 同值不重复 / 追加保留旧值 / 非数组不改 / 空配置不改）；`flex_tier_writes_service_tier_only_when_absent`（缺省写 flex / 已有 priority 保留 / null 视同缺省 / 关不写）。
  - `http_client.rs`（+1）：`tls_extra_options_validate_pem_pairs_and_cache_tags`（非法 serverCa / 缺配对 / 非法证书 / 空白视同未配置 / 非空进缓存键）。
  - `sources/provider.rs`（+2）：`catalog_effort_override_and_additional_tools_reach_upstream_body`（别名优先于上游 id / 上游 id 兜底 / tools 追加不重复 / 无配置原样 / flex 写入与 priority 保留）；`build_client_surfaces_invalid_transport_tls_options`（非法 serverCa 与缺 clientKey 的报错透出）。

#### 15.14.2 授权 OAuth 账号进网关路由（OrganizerAgent · `o_000097V08sR`；仅改 `sources/upstream.rs`）

- **codex（ChatGPT Codex 后端 Responses 路由）**：
  - 判定：`is_codex_account(account)`（账本 `agent_id == "codex"`）；`plan_codex_responses`：缺 `base_url` ⇒ 500 `api_error` / `upstream_base_missing`；`codex_responses_url(base)` 拼 `{base}/responses`（base 已以 `/responses` 结尾时不重复）。
  - 入站转换：Responses 入站仅替换 `model`；Chat 入站经 `responses_bridge::chat_to_responses_request` 生成 Responses 请求体；Messages 入站先 `anth_protocol::to_upstream_request` 转 OpenAI chat 再转 Responses。回包走既有 `responses_reply_shape`：Responses 入站原样透传、Chat 入站转 `chat.completion`、Messages 入站先归 OpenAI chat 再转 Anthropic `message`；流式 Responses SSE → chat chunk SSE + `data: [DONE]` 收尾。
  - 鉴权：`apply_codex_credential` ⇒ `Authorization: Bearer <access_token>` + 从 access token JWT payload 解析 `chatgpt_account_id`（优先嵌套 claim `https://api.openai.com/auth.chatgpt_account_id`，其次顶层 `chatgpt_account_id`；空串 / 非 JWT / 解析失败 ⇒ **省略** `chatgpt-account-id` 头，不伪造）。
- **copilot（GitHub OAuth token → Copilot token 交换 + 缓存）**：
  - 判定：`is_copilot_account(account)`（`agent_id == "copilot"`）；OpenAI 兼容槽位路径改为 `copilot_chat_url(base)`（去掉末尾 `/v1` 再拼 `/chat/completions`，即 `https://api.githubcopilot.com/chat/completions`）。
  - 交换：`exchange_copilot_token` 以 `GET <token_url>`、`Authorization: token <github_token>`、`Accept: application/json` 请求；`parse_copilot_token` 读 `token`（缺失/空白 ⇒ `Unauthorized`，消息「Copilot token 交换响应缺少 token」）与 `expires_at`（Unix 秒 → 毫秒；缺失按 5 分钟保守 TTL）；非 2xx 走既有 `classify_failure` / `parse_retry_after` 归类为 `AttemptFailure`（消息前缀「Copilot token 交换失败：」）。
  - 缓存：进程内 `COPILOT_TOKENS`，键 `{token_url}|{FNV-1a(github_token)}`（不含明文 token）；距 `expires_at` 不足 60s 视为过期重新交换；槽锁仅读写缓存短持、不跨 `await`。
  - token 端点选择：`#[cfg(test)]` 覆盖槽 > 环境变量 `BUDDY_SWITCH_COPILOT_TOKEN_URL` > 账号 `secret_envelope.domain`（`github.com` / 缺省 ⇒ `https://api.github.com/copilot_internal/v2/token`；GHES 域 ⇒ `https://{domain}/api/v3/copilot_internal/v2/token`）> 默认。出站用交换得到的 Copilot token 作 Bearer，**不**把 GitHub OAuth token 发到上游。
- **grokbuild（如实说明：无专属注入）**：授权中心的 grokbuild / xAI 账号在 `upstream_providers::provider("grokbuild")` 中无固定 `upstream_base`（用户自有配置）；未配 base 时 `plan_upstream` 报 `upstream_base_missing`；配置了 base + key 时走既有通用 adapter（`apply_credential` Bearer + OpenAI chat 路径），无 xAI 专属端点/头、无 token 刷新。单测固定该现状（防止误以为已接 xAI OAuth 注入）。
- **新增 9 条 `sources::upstream::tests`（15 → 24）**：
  - `codex_account_id_parses_jwt_claim_and_omits_when_missing`（嵌套 claim / 顶层 claim / 空白 / 缺 claim / 非 JWT ⇒ 无头；头注入有 claim 带 `chatgpt-account-id`、无 claim 省略）；
  - `codex_plan_targets_responses_path_and_converts_chat_and_messages`（URL 拼接去重、Chat / Messages 转 Responses 体、`model` 替换）；
  - `responses_json_from_text_reads_json_and_sse_completed_event`（非流式 JSON 与 SSE `response.completed` 提取）；
  - `codex_try_account_injects_headers_converts_chat_and_messages_replies`（端到端 mock：Chat → `/responses` → `chat.completion`；Messages → Responses → Anthropic `message`；两次请求均 `POST /responses` + Bearer + `chatgpt-account-id: acct-e2e` + 请求体为 `input[]` 无 `messages`）；
  - `codex_try_account_streams_responses_sse_back_as_chat_chunks`（SSE → chat chunk SSE + `[DONE]`；无 claim 时请求头不含 `chatgpt-account-id`）；
  - `copilot_token_parse_url_and_chat_path`（解析 / 缺失 `expires_at` 保守 TTL / 空白 token 拒 / 端点推导 github.com 与 GHES / `copilot_chat_url` 去 `/v1`）；
  - `copilot_try_account_exchanges_token_injects_bearer_and_caches`（端到端 mock：首请求 `GET /copilot_internal/v2/token` 带 `Authorization: token gho-e2e`，随后两次 `POST /chat/completions` 带 `Bearer copilot-tok-1` 且不出现 GitHub token，命中缓存共 3 连接）；
  - `copilot_exchange_failure_is_classified_and_missing_token_is_unauthorized`（401 ⇒ Unauthorized；200 缺 token ⇒ Unauthorized + 文案）；
  - `grokbuild_without_base_stays_config_only_and_with_override_uses_generic_bearer`。

#### 15.14.3 波次七验收

| 命令 | 结果 |
|:--|:--|
| `cargo test -p buddy-switch-core --lib`（全量） | **3065 passed / 0 failed / 11 ignored**（与波次六持平；本波只改 manifest hook 字符串） |
| `cargo test -p buddy-switch-gateway --lib sources::key_pool::tests` | **9 passed / 0 failed**（波次六 8；+1） |
| `cargo test -p buddy-switch-gateway --lib provider_policy::tests` | **12 passed / 0 failed**（波次六 9；+3） |
| `cargo test -p buddy-switch-gateway --lib sources::http_client::tests` | **4 passed / 0 failed**（波次六 3；+1） |
| `cargo test -p buddy-switch-gateway --lib sources::provider::tests` | **25 passed / 0 failed**（波次六 23；+2） |
| `cargo test -p buddy-switch-gateway --lib sources::upstream::tests` | **24 passed / 0 failed**（波次六 15；+9） |
| `cargo test -p buddy-switch-gateway --lib`（全量） | **1400 passed / 0 failed / 2 ignored**（波次六 1384；+16 = Main +7 + Organizer +9） |
| `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server -p buddy-switch-rust` | 通过（生产 `cfg`，exit 0） |
| `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server -p buddy-switch-rust --tests` | 通过（测试 `cfg`，exit 0） |
| `npx tsc --noEmit` | 0 error |
| `npx vitest run src/v4/features/accounts` | **20 files / 185 passed**（无前端改动，回归不变） |
| `npm run check:api` | 通过（37 passed） |
| `npm run check:capabilities` | 通过（93 字段 / 10 域 / 缺项 0；`capabilities.generated.ts` 已重新生成同步） |

#### 15.14.4 波次七结束时仍未闭合（诚实清单）

- **P4 其余字段仍未接网关**（manifest `gatewayHook` 仍为占位路径）：`failover.*`（`fallback / sink / useFirst / noStandIn / affinityTtlMs / patienceMs / firstTokenTimeoutMs`）、`limits.maxAccounts / maxSessions / queueLimit / quotaResetAt / restCap`、`pricing.countFree / billing`、`request.passErrors / searches / codexAsSent / promptAsWritten / nativeCompaction / pinUpstream / imageFilesOff / unredacted`、`transport.serverPin`、`accountPool.*`（10 字段，含接线）、`keys.caps.dailyAmount / monthlyAmount`、`keys.spendCap`、`keys.plan`、`keys.id` 归因（`keys.name` 仅展示）；`request.headers`（口径未定；旧 `requestHeaders` 与 `request.passHeaders` 已生效）。
- **本波已接字段的边界**：`catalog.effortOverrides` 只改写请求体已有的三种协议思考档字段（不新增字段）；`transport.serverCa / clientCert / clientKey` 已做 PEM 形态校验 / 缓存键隔离 / 透传的离线单测，但**未**做真实 TLS 双向握手在线联调，且不支持 PKCS#12；`request.flex` 只写 OpenAI 系 `service_tier: "flex"`，不会为 Ark 之外的无此档位供应商做可用性判定（对齐参考「仅 Ark 系列提供」的校验未做，按配置开关直接生效）。
- **授权 OAuth 进网关的边界**：
  - 仅 **codex / copilot** 有专属注入；**grokbuild** 无专属端点/头/刷新，配置 base 时走通用 Bearer（如实未做）。
  - gateway **不做** OAuth token 刷新 / 续期（复用授权中心账本的 access_token；过期由授权中心刷新），Copilot token 缓存为进程内（重启后首次请求重新交换）。
  - copilot 的 `BUDDY_SWITCH_COPILOT_TOKEN_URL` 环境变量覆盖在生产构建中存在（测试/调试用，未设不影响默认端点）；copilot 仅处理 OpenAI 兼容 chat 槽位，Anthropic / Responses 槽位走原通用路径。
  - codex 仅从 JWT 解析 `chatgpt_account_id`（嵌套 / 顶层），解析不到省略该头；未在线验证 ChatGPT Codex 后端对非官方客户端头（如 `originator` / `OpenAI-Beta` / `version` / UA）的实际要求。
- **在线 / 平台项同 §15.13.4 不变**：qoder 线上字段形态 / 状态码（`QODER_LIVE_UID` / `QODER_LIVE_ACCESS_TOKEN` 探针）；grokbuild 账单启发式解析（`GROK_LIVE_ACCESS_TOKEN` 跑 `live_grok_quota_probe`）；agy 非当前账号 refresh_token 在线刷新；macOS Keychain / Linux `secret-tool` 真实密钥链路（qoder DPAPI 仅 Windows 真机验证）；真实线上字段形态。
- **P2 / P5 / P6 与未决问题状态不变**：P2（服务视图 / 表格视图切 `useAgentAccounts`、额度页三 tab 接 `CapacityMeter`、WorkBuddy 5 程序位抽屉进统一投影）、P5（11 字段）、P6（导入）；DP-1～DP-18（按推荐 A 执行）、「WorkBuddy 客户端是否绑定 3 个可编辑供应商」未回复。

---

### 15.15 波次八（2026-12-26 晚）· 剩余 P4 字段 + P5 额度预算签到预热 + P6 导入预设 + P2 前端整合（三流并行 + Main 收口）

**并行分工**：P4 网关剩余字段（organizer `o_000dwmMjjAS` + 4 子代理，仅改 `crates/buddy-switch-gateway/**` 与 gateway `Cargo.toml`）；P5 额度域（`o_0000XFYMQUD`）；P6 导入/预设（`o_000097V08sR`）；P2 前端整合与跨层收口由 Main 直接完成。

#### 15.15.1 P4 剩余字段（网关执行，全部离线单测 + 端到端 mock）

- **`failover.*`**：`fallback`（`unified/routes.rs::primary_failover + expand_source_pattern` 替换全局降级链）、`sink`（`append_chain_fallbacks` 尾追）、`useFirst`（`sort_use_first` 稳定前置）、`noStandIn`（`candidate_stand_in_allowed` 候选过滤）、`affinityTtlMs`（`provider_policy::effective_affinity_ttl_ms` + `sources/provider.rs` per-binding 粘性）、`patienceMs`（`patience_deadline_ms`：候选耗尽且仍在耐心期每 100ms 重来，上限 8 轮）、`firstTokenTimeoutMs`（`effective_first_token_timeout_ms`：发请求→响应头超时记失败换下一候选）。
- **`limits.*`**：`maxAccounts`（`candidates_for_request_limited` 截断候选）、`maxSessions`（`sticky.rs::bind_with_limit` per-key 会话上限）、`queueLimit`（`sources/throttle.rs::acquire_bounded` 排队上限即拒 429）、`quotaResetAt` / `restCap` / `quotaRestSec` / `limitRestOff`（`provider_policy::{failure_rest_until_ms,rest_cap_reached}` + `RestPolicy`）。
- **`request.*`**：`passErrors`（`error.rs::provider_passthrough_response` 原样透传 status/body/content-type/retry-after，不换 Key、路由不降级）、`searches`（`provider_request::apply_searches_tools` 合并内置 `web_search*` 工具）、`codexAsSent`（`codex_as_sent_body` Responses→Responses 原样仅换 model）、`promptAsWritten`（仅 `Some(false)` 才脱敏）、`nativeCompaction`（Responses wire 补回 compaction 项）、`pinUpstream`（候选截断为首个、不轮换）、`imageFilesOff`（带内联 data URL 的图片块剥 `file_id`）、`unredacted`（`model_provider_unredacted` + `privacy_mask` 两入口按 `providerId/model` 前缀跳过脱敏）。
- **`transport.serverPin`**：`upstream_tls::{parse_server_pin,check_response_server_pin}` 构建期解析（sha256 前缀 / 裸 / 冒号形式）+ 2xx 响应协商证书 leaf DER 指纹校验 + client cache tag 隔离。
- **`accountPool.*`（10 字段）**：`agentId` 委派（`sources/upstream.rs::relay_provider_pool`）、`scopes`/`accountIds`/`accountModels`（`account_strategy::pool_account_eligible` + `model_pattern_matches`）、`accountCaps`（`pool_account_concurrency`）、`windowCaps`/`amounts`（`key_budget::{account_pool_within_caps,record_account_pool_usage}`）、`accountProxies`（`pool_account_proxy` + `pool_client_for`）、`autoSwitch`（`pool_auto_switch_off`）、`keepLogin`（`pool_needs_refresh`，仅 codex / xai 有刷新 adapter，其它 agent 返回 Unsupported 不伪造）。
- **`pricing.countFree` / `pricing.billing` / `keys.*` 归因**：`effective_price_rate`（`countFree` ⇒ 成本倍率 0，token 仍记账）；`billing:{provider}:{mode}` 归集；`keys.id` 归因、`keys.plan` 套餐作用域 `provplan:{provider}:{keyRef}@{plan}`；`keys.caps.dailyAmount/monthlyAmount/spendCap` 发送前过滤（全滤 ⇒ 429 `provider_key_budget_exhausted`）与响应后记账（`spentTotalUsd` 累计落盘跨重启保留）。
- **Main 收口修正（跨层账本对齐）**：P4 初版写 `prov:{id}:id:<keyId>` 且无供应商级汇总，与 P5 读取的 `provider:{id}` / `provider:{id}:{keyId}` 不一致，会让预算状态恒 `ledgerFound=false`。Main 已在 `key_budget.rs` 对齐：`key_attribution_id` 输出与 P5 同口径（`keys[].id` → `keys[].name` → `key-{index+1}` → `hash:<fnv>`，不落明文）；`record_provider_key_usage` 同时写 Key 级 `provider:{id}:{keyRef}` 与供应商级汇总 `provider:{id}`；新增 `provider_spent()`；`provider_key_within_caps` / `provider_key_spent` 读 Key 级新作用域。P4/P5 测试同步更新。
- **P4 边界（诚实）**：`pinUpstream` 等价为固定首个候选 Key（本仓无 Cline `providerOptions` 载体）；`firstTokenTimeoutMs` 仅响应头超时不含流内首帧；`patienceMs` 每 100ms 重来上限 8 轮；`serverPin` 做响应级 leaf DER 校验（reqwest 0.12 无握手期 verifier 注入口）且 `accountPool` 委派客户端未传 serverPin；`keepLogin` xai 刷新仅纯函数覆盖未 mock 实际刷新 HTTP；`countFree` 按 0 倍率（与 manifest「免费计入用量」口径一致）；`affinityTtlMs` 未设回落全局 `sticky_ttl_ms`；`queueLimit` 仅统计并发信号量等待者；`unredacted` 仅认 `providerId/model` 前缀；`imageFilesOff` 为防御性规范化、`nativeCompaction` 仅 Responses wire；`accountPool` 约束经 `upstream.rs` 私有 `relay_inner` 透传。

#### 15.15.2 P5 额度 / 余额 / 预算 / 告警 / 签到 / 预热（11 字段 + 6 命令 + 面板）

- **新增**：`crates/buddy-switch-core/src/modules/providers_quota.rs`（17 单测）、`crates/buddy-switch-server/src/api/providers_quota.rs`、`src-tauri/src/commands/providers_quota.rs`、`src/lib/api/providers-quota.ts`、`src/lib/demo/quota.ts`、`src/v4/features/providers/ProviderQuotaPanel.tsx`（11 vitest）及其测试；`ProviderFormDrawer.tsx` 在 `editingId` 存在时挂载面板。
- **6 命令**（Tauri invoke + server POST，均登记 `check:api`）：`providers_balance_probe`（`/api/providers/quota/balance-probe`，`probeProviderBalance(id)`）、`providers_usage_probe`（`/usage-probe`，`probeProviderUsage`）、`providers_budget_status`（`/budget-status`，`getProviderBudgetStatus`）、`providers_models_refresh`（`/models-refresh`，`refreshProviderModels`，写回经 `providers::set_models`）、`providers_checkin`（`/checkin`，`checkinProvider(id, accessToken?)`）、`providers_warmup_now`（`/warmup-now`，`warmupProviderNow(id, model?)`）。状态落 `store_dir()/providers_quota_state.json`。
- **字段执行点**：`quota.balanceProbe.{url,path,method,token,auth,keyOwnBalances}` → `balance_probe_with`（`build_probe_url` / `balance_targets` / `apply_probe_auth` / `probe_balance_one`，通用 GET/POST + header 鉴权 + 常见余额字段解析，结果写回 state）；`quota.budget` / `quota.keySpendCaps` / `keys[].spendCap` → `budget_status_with` 报表与告警基数；`quota.alerts` → `evaluate_alerts`（只评估触发并返回/展示，不发通知）；`quota.warmupDaily` → `warmup_now_with`（1-token 流式 chat 或回落 GET 模型清单）；`quota.checkin` → `checkin_with`（mcode 两步 GET status → POST claim，复用 `upstream_providers::{parse_minimax_status,parse_minimax_claim}`）。
- **Main 收口修正（补齐跨层缺口）**：
  1. **网关运行态拦截**：`ProviderRuntime` 新增 `quota: Option<ProviderQuota>`（core `providers.rs` 从台账带入）；`sources/provider.rs::relay_runtime` 发送前检查 `quota.budget`（读 `state.budget.provider_spent(id)` 本月花费，`预算>0 && 已用>=预算` ⇒ 429 `provider_budget_exhausted`）与 `quota.keySpendCaps`（按 `key_attribution_id` 匹配，大小写不敏感，`cap>0 && 月用>=cap` 过滤该 Key，全滤 ⇒ 429 `provider_key_budget_exhausted`），新增测试 `p5_quota_budget_and_key_spend_caps_block_before_sending`（预算拦截 / Key 封顶拦截 / 放行到不可达上游得 502 三态）。
  2. **每日自动执行**：两宿主 `GatewayUsageRecord`（WorkBuddy）2 分钟周期循环在 `tokio::task::spawn_blocking` 中调用 `providers_quota::run_daily_due(now_ms)`（`src-tauri/src/lib.rs` + `crates/buddy-switch-server/src/main.rs`），按本地日幂等；开启 `quota.warmupDaily` / `quota.checkin` 后无需手动点也会每日执行一次（签到/预热状态文件记当日成功则跳过）。
  3. 更新 `providers_quota.rs` 文档与 `LEDGER_NOTE` 口径：网关已写 `provider:{id}` 汇总，只有尚未经网关产生计费用量的供应商才 `ledgerFound=false`。
- **P5 边界（诚实）**：`quota.alerts` 只评估/展示不推送（无通知渠道）；签到仅 `mcode` 两步协议可执行，其余平台（trae / qoder 等）返回 `checkin_protocol_unsupported`，请走各自授权中心专属签到入口；余额探测仅通用 GET/POST + 常见字段解析（无厂商专用适配器表，按规格 DP-9 按需后续）；`quota.keySpendCaps` 匹配键为 Key 归因名（缺 id/name 时为 `key-N` 或 `hash:`，后者无法与配置名匹配）。

#### 15.15.3 P6 导入 / 发现 / 预设（2 命令 + 6 来源）

- **新增**：`crates/buddy-switch-core/src/modules/providers_import.rs`（11 自有测试 + 复用预设 4 测试）、`crates/buddy-switch-server/src/api/providers_import.rs`、`src-tauri/src/commands/providers_import.rs`、`src/lib/api/providers-import.ts`、`src/lib/demo/providers-import.ts`、`LocalCliImportPanel.tsx` 新增子区（`data-role="providers-import"`：来源选择 / 粘贴框 / 预览脱敏 / 勾选应用 / 跳过原因）及 20 vitest；`providers_presets.rs` 新增 `presets_match_magpie_reference_id_set`，对照 magpie 75 条预设完全一致，无需补项。
- **2 命令**：`providers_import_preview`（POST `/api/providers/import/preview`，`previewProvidersImport(source, text?)`）与 `providers_import_apply`（POST `/api/providers/import/apply`，`applyProvidersImport(source, candidateIds?, text?)`）；apply 只写 `providers::save`，id 冲突跳过不覆盖、不写授权账号、不改源文件。
- **6 来源**：`cc-switch`（只读 `~/.cc-switch/cc-switch.db` 优先，其次 `config.json` JSONC）、`claude-code`（`CLAUDE_CONFIG_DIR` / `~/.claude/settings.json` env）、`codex`（`CODEX_HOME` / `~/.codex/config.toml`，**绝不读 auth.json**，有测试断言）、`alma`（只读 `<config_dir>/alma/chat_threads.db`）、`link`（粘贴 `buddy-switch://import?...`，兼容 `magpie://import`）、`clipboard`（粘贴文本识别 link / curl / env / JSON，不自动读系统剪贴板）。
- **P6 边界（诚实）**：`transport.resolve / addresses`、`pricing.topUpRate / keyRateFactors / endpointPriceRates`、`quota.keyRateFactors / keyPriceRates` 在当前 `ProviderTransport / ProviderPricing / ProviderQuota` 结构中不存在（serde 不拒未知字段会静默丢弃），规格标为按需/有需要再做，未假接；link 不做系统协议注册 / add-to-magpie；clipboard 不直接读系统剪贴板。

#### 15.15.4 P2 前端整合（Main 直接完成，五处同源投影）

- **统一投影**：新增 `src/v4/features/accounts/unified-v4-accounts.ts`（`authScopeForAgent` / `unifiedBadgesOf` / `mergeUnifiedAccounts` / `friendlyAccountError` 剥离 URL/本机端口）与 `AuthAccountQuotaLayer.tsx`；`useAccountsData.ts` 将 `useAgentAccounts()` 合并进 `V4Account`（`unified*` 字段），账号页 / 概览等自动消费统一投影。
- **账号页**：`AccountsPage.tsx` 纳入统一授权账号，支持「设为默认 / 默认 chip / 授权中心 / 额度 Meter（`data-role="account-unified-quota"`）」；`agent-filter.ts` 兼容 `upstreamAgentId / unifiedAgentId`。
- **额度页**：`QuotaPage.tsx` quota tab 顶部渲染 `<AuthAccountQuotaLayer agentFilter={quotaAgent} />`。
- **网关页**：`GatewayAuthPoolCard.tsx`（授权账号池卡）+ `GatewayNamespacesSection.tsx` `data-role="ns-auth-badge"`「授权」chip + `gateway-source-model.ts` 兼容 `codex/codex-cn/wb-cn` 等授权命名空间。
- **供应商页唯一来源网格**：`ProvidersTab.tsx` 重写为来源卡网格（`sourceKind`），新增 `SourceGridCards.tsx`（10 张 `SubscriptionSourceCard` + 3 张 `ExternalSourceCard`：豆包 / Loomy / 小浣熊）；筛选 chips `all / provider / platform / subscription / external` 带计数；保留空态 / 搜索空态 / `LocalCliImportPanel`；移除旧「Agent 账号池 · 只读」独立分区。`SourceCard.tsx` 新增 `data-source-kind`。
- **Agent 绑定**：`agent-binding-auth.ts`（`authAgentForBindingTarget` / `officialLoginPath`）+ `AgentBindingRow/Tab` 新增「使用官方登录」（`data-role="ag-official-login"` / `ag-target-official-login`），绑定目标缺失授权账号时直达授权中心。
- **P2 测试**：`p2-unified-projection.test.tsx` 6 passed；`ProvidersTab.render.test.tsx` 新增源网格断言（provider=3 / subscription=10 / external=3、点「授权订阅」chips 仅剩 10 张订阅卡）；相关前端目录 83 个测试文件全绿。

#### 15.15.5 整合验收

| 命令 | 结果 |
|:--|:--|
| `cargo test -p buddy-switch-gateway --lib` | **1465 passed / 0 failed / 2 ignored**（波次七 1400；+65 = P4 +64 + Main 预算前检 1；修复 `observability::tests::happy_command` 共用 temp 文件在 Windows 并行写冲突的偶发失败） |
| `cargo test -p buddy-switch-core --lib` | **3097 passed / 0 failed / 11 ignored**（波次七 3065；+32 = P5 17 + P6 11 + 预设复用 4） |
| `cargo test -p buddy-switch-core --lib providers_quota` | 17 passed / 0 failed |
| `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server -p buddy-switch-rust [--tests]` | 生产与测试 cfg 均 exit 0 / 0 warning |
| `npx tsc --noEmit` | 0 error |
| `npx vitest run`（accounts / shared / providers / gateway / agent-binding / usage / pages 测试目录） | **83 files passed**（含 P2 6、P5 11、P6 20、ProvidersTab 网格断言） |
| `npm run check:api` | 通过（契约测试 37 passed；routes / call / server / invoke 对账全过） |
| `npm run check:capabilities` | 通过（93 字段 / 10 域 / 缺项 0；P4 65 + P5 11 的 `gatewayHook` 已全部改为真实文件::执行点并重新生成 `capabilities.generated.ts`） |
| 文档 | `providers_quota.rs` 模块头与 `LEDGER_NOTE` 同步为「网关写 `provider:{id}` 汇总 + 两宿主周期自动执行」 |

#### 15.15.6 波次八结束时仍未闭合（诚实清单）

- **在线 / 平台项同 §15.14.4 不变**：qoder 线上字段 / 状态码探针（`QODER_LIVE_*`）；grokbuild live quota 探针；agy 非当前账号 refresh_token 在线刷新；macOS Keychain / Linux `secret-tool` 真机链路；WorkBuddy 客户端是否绑定 3 个可编辑供应商、DP-1～DP-18 未逐项回复。
- **授权 OAuth 进网关前序边界不变**：codex 命名空间元数据仍 `api2_status = planned`，统一网关来源注册（`gateway_sources::upstream_ready` 与 `upstream_providers.rs` 需同改）未做，当前经 dedicated_port 固定账号端口命中注入层；网关不做 access token 刷新回写（过期按 401 分类）；copilot dedicated_port 的 `AccountRuntime` 无 `secret_envelope`，GHES 域回落 github.com（可用 `BUDDY_SWITCH_COPILOT_TOKEN_URL` 覆盖）；grokbuild 无固定 base 仅配置态；未伪造 Codex CLI / Copilot 客户端专有头。
- **P4 / P5 / P6 边界**：见 §15.15.1 / §15.15.2 / §15.15.3 各条「边界（诚实）」（均已有结构化拒绝或只读/报表降级，不静默假成功）。
- **exe**：本轮已重新打包并随交付：`deliverables/BuddySwitch_2026.12.261948_x64-setup.exe`（NSIS 安装包，19,275,135 B）与 `deliverables/BuddySwitch_2026.12.261948_x64-portable.exe`（单文件便携版，82,635,264 B，取自 `target/release/buddy-switch-rust.exe`，文件版本 2026.12.261948）；打包前 `npm run notes:json` 已将内置更新说明对齐到 v2026.12.261948（`src/data/release-notes.json`），未启用 updater 签名（本机无 `buddy-switch-updater.key`，本地包可用、不用于自动更新）。

### 15.16 波次九（2026-12-26 夜）· 诚实缺口收口：授权 OAuth 统一网关 / P5 告警通知与 trae·qoder 签到 / P6 进阶定价与传输 / Key 动态命名空间授权

**并行分工**：P4 / 授权网关（organizer `o_000dwmMjjAS`）、P5 额度域（`o_0000XFYMQUD`）、P6 供应商进阶（`o_000097V08sR`）；跨层收口（Key 动态命名空间授权、manifest hook 更新、范围口径对齐、能力镜像重生、文档与打包）由 Main 完成。

#### 15.16.1 P4 / 授权 OAuth 统一网关与续期

- **codex 成为统一网关真实来源**：`crates/buddy-switch-core/src/modules/upstream_providers.rs` 的 codex `api2_status = "ready"`，`account_scopes = ["codex-cn", "codex"]`（保持 `codex-cn` 首位，既有账本/默认作用域零迁移）；新增 codex adapter（默认 base `https://chatgpt.com/backend-api/codex`，支持 `BUDDY_SWITCH_UPSTREAM_CODEX_BASE_URL` / `upstream_adapters.json` 覆盖）。`gateway_sources.rs` 对多 scope 各注册来源（`codex` 与 `codex-cn` 均指向 `SourceRef::Upstream { agent_id: "codex" }`，保留 `codex-cn` 别名）；`unified/routes.rs::codex_namespace_unified_entry_routes_to_oauth_account_via_responses` 端到端 mock：`codex/<model>` 与 `codex-cn/<model>` 均选到 codex OAuth 账号，校验 Bearer、JWT `chatgpt-account-id`、`/responses` 注入与 Chat 双向转换。
- **普通 OAuth 路由转发前自动续期并写回**：`sources/upstream.rs::should_refresh_before_forward` 在 `agent ∈ {codex, xai}`、`refresh_credential` 非空、`pool.and_then(keep_login) != Some(false)` 且 `account_strategy::pool_needs_refresh`（120s 阈值）时先刷新；`Refreshed` 使用新 token，`Unsupported` 沿用旧凭据不触网，`Err` 记 `Unauthorized` 尝试下一账号（全失败 502 `upstream_account_unauthorized`）。`persist_refreshed` 原地写回台账并失效运行时缓存；刷新响应未轮换 `refresh_token` 时保留旧值。codex 刷新端点支持 `BUDDY_SWITCH_CODEX_REFRESH_URL` 覆盖；新增 3 个 codex mock E2E（续期成功/失败回落下一账号/全失败 401）+ 矩阵单测。
- **accountPool 委派透传 serverPin**：`pool_client_for(config, proxy, timeout, server_pin)` 将 `transport.serverPin` 传入 `ClientOptions`（代理 Some/None 两分支均生效）；`relay_provider_pool` 取 `ProviderRuntime.transport.serverPin` 传入 `relay_inner`。坏 pin 在发请求前拒绝（`upstream_client_failed`）。
- **copilot dedicated_port GHES 域**：`crates/buddy-switch-server/src/dedicated_port.rs` 与 `src-tauri/src/dedicated_port.rs` 的 `UpstreamState` 新增 `secret_envelope`，`desired_upstream()` 从 `runtime_accounts()` 按 account_id 带入信封，`relay_fixed` 新增 `secret_envelope` 形参并构造 `AccountRuntime.secret_envelope`；`{"domain":"https://ghe.example.com"}` 推导 GHES token 端点 `https://ghe.example.com/api/v3/copilot_internal/v2/token`（server 18 / tauri 25 个 dedicated_port 测试全过）。
- **Main 收口：Key 显式授权动态来源命名空间**：原 `unified/apikey.rs::validate_authorization` 只认 `gateway_namespace::parse(id)`，导致真实 Key 授权 `codex` / `codex-cn` / 供应商来源只能写 `*`。现改为 `gateway_namespace::parse(id).is_some() || gateway_sources::resolve(id).is_some()`：上游已就绪作用域、供应商来源及其改名史别名（`was`）均可显式授权；未知 id 仍拒绝；业务转发 `biz_namespace` 仍只认 WorkBuddy 命名空间。新增测试 `authorization_validation_accepts_upstream_and_provider_source_namespaces`，codex E2E 改用 `vec!["codex","codex-cn"]` 显式授权通过。

#### 15.16.2 P5 额度域：告警通知中心 + trae / qoder 签到委托

- **`quota.alerts` 接入通知中心**：`notify.rs` 新增 `EVENT_QUOTA_ALERT = "quota_alert"`、`NotifyEvents.quota_alert`（默认 true，旧 `notify.json` 无该键亦按 true）、`select_channels_for_target`（按 `id` / `name` / `kind` 精确匹配启用渠道；空 / `inapp` / `*` / `all` / 未命中则走全部启用渠道）、`dispatch_event_targeted` / `spawn_async_event_targeted`（闸门跳过原因 `disabled` / `event_disabled` / `no_channels` / `no_runtime`，跳过 0 出站且不记已通知）。
- **触发、去重与状态**：`providers_quota.rs::plan_alert_notifications` 只选 `triggered && 未通知` 的告警，去重键 `{providerId}:{阈值}:{本地日}`；`balance_probe_with_notifier` / `usage_probe_with_notifier` / `budget_status_with_notifier` 在评估点派发，响应与 state 增加 `alertNotifications` 摘要（`triggered/pending/dispatched/skipped/deduped/day/results`）；已通知状态写 `providers_quota_state.json` 的 `providers.<id>.alertNotified`（仅记当日、最多 64 条，只有真正派发后记账）。
- **`trae` / `qoder` 供应商签到委托**：`checkin_with` 保留 `quota.checkin == true` + `checkin_plan` 前置关卡；`trae` 解析 `variant`（缺省 `trae_merged`）后检查账号库，无账号返回 `ok:false, reason:"no_accounts"`，有账号委托 `trae::checkin::run_checkin(CheckinOptions{variant, Scope::All, ...})` 并汇总 `report_json`；`qoder` 按 `payload.region` / `baseUrl` 域名推断 region（默认 `cn`），无账号返回 `no_accounts`，有账号委托 `qoder::checkin::run_cycle_for(region)` 并汇总 cycle 结果；两者都记录 state 当日结果，其它非 mcode 仍 `checkin_protocol_unsupported`。
- **前端同步**：`src/lib/api/gateway.ts` 的 `NotifyEvents` 加 `quotaAlert`；`RealPlatformSections.tsx`、`notification-card.tsx` 加「额度告警通知」开关，`shell.zh.ts` / `shell.en.ts` 补文案；`providers-quota.ts` 与 `ProviderQuotaPanel.tsx` 展示 `alertNotifications` / 签到 platform、variant、region、earned 等字段。
- **Main 收口**：能力清单 `quota.alerts` hook 更新为 `providers_quota.rs::plan_alert_notifications → notify.rs::EVENT_QUOTA_ALERT（派发；同 provider+阈值+本地日去重）`；`quota.checkin` hook 更新为 `run_daily_due + checkin_with（mcode 两步协议 / trae::checkin::run_checkin / qoder::checkin::run_cycle_for）`，并重新生成 `capabilities.generated.ts`。

#### 15.16.3 P6 供应商进阶：运输 `resolve / addresses` 与定价扩展 + 校验 + 导入收口

- **Schema（原地扩展，无 `*V2`）**：`ProviderTransport` 加 `resolve: BTreeMap<String, Vec<String>>`（host → `IP[:port]` / `dns:<name>`）与 `addresses: Vec<String>`（备用根 URL）；`ProviderPricing` 加 `topUpRate`、`keyPriceRates`、`keyRateFactors`、`endpointPriceRates`（均 camelCase + serde default，旧数据兼容；未在 `ProviderQuota` 重复；未加 `rateReadHours` 避免无执行点字段）。
- **值级校验（对齐 magpie 参考）**：`provider_capabilities.rs::validate_provider_extensions` 增加：`transport.proxy` 仅 `direct` / `global` 或 `http/https/socks5/socks5h` URL 且 host 非空；`clientCert` / `clientKey` 成对且含 CERTIFICATE / PRIVATE KEY PEM 块（RSA/EC/PRIVATE KEY 均可）；`serverCa` 含 CERTIFICATE；`serverPin` 支持 `sha256:<64hex>` / 裸 hex / 冒号 hex；`resolve` 校验 host 与条目格式；`addresses` 校验 http(s) URL；`pricing.priceRate` 0..=1000 且 ≤3 位小数（magpie `PriceRateOK`）；`topUpRate` 0..=1000 且 ≤4 位小数（`TopUpRateOK`）；`keyPriceRates` >0 ≤1000 且 ≤3 位小数（`KeyPriceRateOK`）；`keyRateFactors` (0,1000] 且 ≤4 位小数（`KeyRateFactorOK`）；`endpointPriceRates` 的 key 限 `chat|responses|anthropic|gemini`、值 >0 ≤1000 且 ≤3 位小数；`billing` 仅 `plan|payg`；`rateWindows` 最多 24 个、HH:MM 合法且起止不同、rate 0..=100（本仓扩展口径）。
- **网关执行**：
  - 定价：`provider_policy::base_price_rate` / `price_multiplier_with` 与 `sources/provider.rs::effective_price_rate` 按最终成功 Key 的 `key_ref` 与请求 API（`plan.upstream → upstream_wire_api`: chat/responses/anthropic/gemini）计算：`keyPriceRates[key]`（>0）→ `endpointPriceRates[api]`（>0）→ `topUpRate × keyRateFactors[key]`（`topUpRate>0` 且 key_ref 非空）→ `priceRate`；`rateWindows` 继续相乘、`catalog.priceOverrides` 最后乘、`countFree` 仍 0；新增单测覆盖优先级 / 窗口 / override / free。
  - `transport.resolve`：`ClientOptions` 新增 `resolve` 并计入 `cache_tag`；`StaticResolver` 实现 `reqwest::dns::Resolve`（IP[:port] 直接返回；`dns:<name>` / 未命中走 `tokio::net::lookup_host` 系统解析；非法项构建期报错）；仅 `ProxyMode::Default` / `Direct` 挂载，`ProxyMode::Url` 下按 curl `--resolve` 语义不生效；`build_client_with_proxy` 透传。
  - `transport.addresses`：`sources/provider.rs::relay_runtime` 在 `send` 返回连接层错误时按 `addresses` 顺序替换原 base 前缀重试备用根 URL（HTTP 非 2xx 不切换）；`replace_base_prefix` 处理 `/v1` 去重；单测覆盖主地址不可达 + 备用 mock 成功、HTTP 500 不切换。
- **能力清单与前端**：`provider_capabilities.rs` 新增 6 条 P6 manifest（`transport.resolve`、`transport.addresses`、`pricing.topUpRate`、`pricing.keyPriceRates`、`pricing.keyRateFactors`、`pricing.endpointPriceRates`）；`scripts/check-capabilities.cjs` 的允许 phase 与生成类型扩为 `P3|P4|P5|P6`；`capabilities.generated.ts` 重生成（99 字段：P3 17 / P4 65 / P5 11 / P6 6）；`src/lib/api/providers.ts` 类型补齐；`provider-capabilities.ts` 补 P6 文案、`stringListMap` 映射（`host=ip1,ip2`）与数字映射、范围轻校验（priceRate / topUpRate 0..=1000）；`ProviderCapabilityFields.tsx` manifest 驱动自动渲染 6 字段，表单测试覆盖编辑回传。
- **导入收口**：`providers_presets` 改为 `modules` 正常模块（`pub(crate) mod`），`providers.rs` 与 `providers_import.rs` 直接引用，去掉 `#[path]` 重复编译的 4 个预设测试；`load_cc_switch` 在 SQLite 损坏 / 空库 / 0 字节读取失败时回退 `config.json`，两者皆失败才 `parse_error`（含两边原因）；新增 4 情形测试 `cc_switch_corrupt_or_empty_sqlite_falls_back_to_config_json`。

#### 15.16.4 整合验收

| 命令 | 结果 |
|:--|:--|
| `cargo test -p buddy-switch-core --lib` | **3105 passed / 0 failed / 11 ignored**（波次八 3097；+8 = P6 roundtrip/校验/回退等新增测试） |
| `cargo test -p buddy-switch-gateway --lib` | **1482 passed / 0 failed / 2 ignored**（波次八 1465；+17 = P4 codex/续期/serverPin/signing + P6 pricing/resolve/addresses + Main Key 动态命名空间授权） |
| `cargo test -p buddy-switch-server dedicated_port` | 18 passed / 0 failed（新增 GHES 信封测试） |
| `cargo test -p buddy-switch-rust --lib dedicated_port` | 25 passed / 0 failed（新增 GHES 信封测试） |
| `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server --tests` / `cargo check --manifest-path src-tauri/Cargo.toml --tests` | 均 exit 0 / 0 warning |
| `npx tsc --noEmit` | 0 error |
| `npx vitest run`（accounts / shared / providers / gateway / agent-binding / usage / pages + 2 个 v4 回归文件） | **85 files / 945 passed**（含 P6 239、P5 235 等） |
| `npm run check:api` | 通过（契约测试 37 passed） |
| `npm run check:capabilities` | 通过（**99 字段 / 10 域 / P3 17·P4 65·P5 11·P6 6 / 缺项 0**） |
| 文档 | 本 §15.16 + `docs/README.md` 状态列同步 |

#### 15.16.5 波次九结束时仍未闭合（诚实清单）

- **在线 / 平台项（同 §15.14.4，需真实凭证 / 真机，离线不可验证）**：qoder 线上字段 / 状态码探针（`QODER_LIVE_UID` / `QODER_LIVE_ACCESS_TOKEN`）；grokbuild 账单 live 探针（`GROK_LIVE_ACCESS_TOKEN` / `live_grok_quota_probe`）；agy 非当前账号 `refresh_token` 在线刷新；macOS Keychain / Linux `secret-tool` 真机密钥链路；真实 Tauri 窗口点击端到端自动化（当前为单测 + demo 夹具验证）；WorkBuddy 客户端是否绑定 3 个可编辑供应商（产品问题）与 DP-1～DP-18（已按推荐 A 全量落地，不再逐项等待回复）。
- **P4 / 授权网关边界（波次九补丁后剩余）**：Copilot 账本存的是 GitHub OAuth token（GitHub OAuth App 无 `refresh_token`，失效/撤销需重新登录），短时 Copilot token 由 `copilot_token_for` 按缓存过期自动重新交换；grokbuild 无公开固定 base，保持配置态（参考实现亦无固定 base；配置 base/key 后走统一 provider 路径）。原清单中的 Key 显式授权动态命名空间、`relay_fixed` 固定账号续期、serverPin 真实 TLS 握手用例、xai discovery+refresh 离线 mock、refresh_token 不轮换保留旧值用例、Codex/Copilot 官方客户端头均已在 §15.16.7 关闭。
- **P5 边界**：告警派发依赖已配置且启用的通知渠道与 tokio 运行时（同步上下文返回 `no_runtime` 且不记已通知）；trae / qoder 签到委托平台账号库 + 真实网络，测试覆盖参数解析与无账号 `no_accounts`，未触网实签；余额探测仍为通用 GET/POST + 常见字段解析（无厂商专用适配器表，DP-9 按需）；`quota.keySpendCaps` 对 `hash:` 归因 Key 仍无法与配置名匹配；`ProviderQuotaPanel` 仅在编辑已保存供应商时展示（新建保存后可操作）；`src/lib/demo/quota.ts` 未补可选 `alertNotifications` 字段。
- **P6 边界**：未加 `rateReadHours`（无 relay group-rate 读取协议），`topUpRate × keyRateFactors` 直接按配置计算、不拉取 relay 分组费率；`transport.resolve` 自定义解析器仅在直连/默认代理模式挂载（显式代理 URL 下按 `--resolve` 语义不生效；reqwest URL 显式端口优先）；`transport.addresses` 仅在连接层错误（含首字超时）切换，HTTP 非 2xx 不切换且只覆盖供应商转发请求；link 系统协议注册 / add-to-magpie 外链按 §1.3 明确不做；clipboard 不直接读系统剪贴板；manifest `testName` 仅扫描 core 测试（网关侧 P6 用例存在并已跑但未写入 manifest）。
- **打包签名**：本机无 `~/.buddy-switch/buddy-switch-updater.key`，未生成 updater `.sig`，本地安装包/便携版可用，不用于自动更新。

#### 15.16.6 波次九打包

- 版本戳统一为 **2026.12.262051**（16 个载体），`npm run notes:json` 已重生成 `src/data/release-notes.json`；`scripts/package-windows.ps1 -SkipStamp` 耗时 10.5 分钟完成（Tauri release 编译 3m36s + NSIS），产物均已核对 Windows 文件版本 = `2026.12.262051`：
  - `deliverables/BuddySwitch_2026.12.262051_x64-setup.exe` —— **19,495,697 字节（18.59 MB）**，NSIS x64 安装包，SHA256 `4E6344A6129AEEB7FB51535062CCDEACE89F111451CA294CCEB3F59D08D1BDC6`。
  - `deliverables/BuddySwitch_2026.12.262051_x64-portable.exe` —— **84,196,352 字节（80.30 MB）**，便携版（由 `target/release/buddy-switch-rust.exe` 复制），SHA256 `1943A729384A3F3CE5E545A8AD08816F756F1203B94610D1966DDFFE989E88E5`。
- 未启用 updater 签名（无 `~/.buddy-switch/buddy-switch-updater.key`），无 `.sig`；本地安装包/便携版可用，不用于自动更新。

#### 15.16.7 波次九补丁 · P4「未闭合边界」清零

针对 P4 报告 §四 逐项处理（诚实边界只保留非代码项：Copilot GitHub OAuth token 本身无 refresh_token、grokbuild 无公开固定 base；工作树并行未提交改动属仓库现场状态）：

1. **Key 显式授权动态命名空间（原第 1 项）**：`unified/apikey.rs::validate_authorization` 已改为 `gateway_namespace::parse(id).is_some() || gateway_sources::resolve(id).is_some()`，接受上游作用域 / 供应商来源 / `was` 别名；codex E2E 使用显式 `["codex","codex-cn"]` 授权；新增 `authorization_validation_accepts_upstream_and_provider_source_namespaces`。
2. **core 全量单测失败（原第 2 项）**：P6 已把旧 fixture `transport.clientKey` 更新为成对合法 PEM；core 全量 3105 passed / 0 failed。
3. **Copilot（原第 3 项）**：GitHub OAuth App 机制无 `refresh_token`（对齐 cc-switch `copilot_auth.rs`），不伪造 OAuth 刷新；短时 Copilot token 由 `copilot_token_for` 缓存过期后自动重新交换，新增 `copilot_token_for_re_exchanges_when_cached_token_is_expiring`（过期缓存重新交换一次、新 token 命中缓存）；token 交换与 chat 出站补齐官方客户端头（`User-Agent` / `Editor-Version` / `Editor-Plugin-Version` / `Copilot-Integration-Id` / `X-GitHub-Api-Version` / `OpenAI-Intent` / `X-Initiator` / `X-Interaction-Type` / `X-Vscode-User-Agent-Library-Version` / `X-Request-Id` / `X-Agent-Task-Id`），对齐 cc-switch `build_copilot_request_headers`。
4. **xAI 刷新（原第 4 项）**：
   - 修正真实账号识别：xAI OAuth 账号在账本落在 `grokbuild`（`secret_kind="xai-oauth"`），`refresh_adapter_for` 同时识别 `agent_id="xai"` 与 `secret_kind="xai-oauth"`，避免真实 grokbuild 账号漏续期；`relay_fixed` / 普通路由共用该判定。
   - 新增 `BUDDY_SWITCH_XAI_DISCOVERY_URL` / `BUDDY_SWITCH_XAI_REFRESH_URL` 覆盖（仅测试/私有反代；discovery 文档仍走 xAI 域名白名单校验），新增 `xai_refresh_uses_discovery_then_token_endpoint_and_persists`（先 discovery → 再 token 端点 → 断言 refresh form 的 `grant_type` / `refresh_token` / `client_id` → 账本写回新 access/refresh/expires_at）。
   - Codex OAuth 出站补齐官方 `originator: codex_cli_rs` + `version: 0.177.3`（对齐 cc-switch `codex_oauth_auth.rs` 常量），并在 codex 刷新 E2E 与固定账号 E2E 中断言。
5. **serverPin 真实 TLS 握手（原第 5 项）**：`upstream_tls.rs` 新增 4 个离线真实 TLS 握手测试（`tokio-rustls` 仅 dev-dependency，静态内嵌自签证书）；覆盖正确 pin 握手成功 + `check_response_server_pin` Ok、错误 pin 返回「不一致」、DNS SAN `localhost` 通过 `resolve` 匹配成功、SAN 外主机名握手阶段即拒绝；`upstream_tls` 14 passed / 0 failed。生产代码零改动。
6. **refresh_token 不轮换保留旧值（原第 6 项）**：新增 `codex_refresh_without_rotated_refresh_token_keeps_existing_refresh_credential`（刷新响应不含 refresh_token 时，返回的 AccountRuntime 与写回台账均保留旧 `refresh_credential`，access token / expires_at 正常更新）。
7. **固定账号 `relay_fixed`（原第 7 项）**：转发前按同 id 账本运行时账号补齐最新凭据 / `refresh_credential` / `expires_at` / `secret_envelope`；临期且可刷新时执行 codex / xAI 续期并写回台账；续期失败返回 502 `upstream_account_unauthorized`、不改写账本、不写冷却/`last_error`、不轮换。新增 `relay_fixed_refreshes_expiring_ledger_account_before_forward` 与 `relay_fixed_refresh_failure_returns_unauthorized_without_rewriting_ledger`；server / tauri `dedicated_port` 调用面不变。
8. **并行脏工作树（原第 8 项）**：非代码缺陷；本补丁仍不做任何 git add/commit。

**补丁验收**（2026.12.262129）：
- `cargo test -p buddy-switch-gateway --lib`：**1491 passed / 0 failed / 2 ignored**（波次九 1482 + 上游 5 + TLS 4 = +9）
- `cargo test -p buddy-switch-gateway --lib sources::upstream`：43 passed / 0 failed；`upstream_tls`：14 passed / 0 failed
- `cargo check -p buddy-switch-core -p buddy-switch-gateway -p buddy-switch-server --tests` 与 `cargo check --manifest-path src-tauri/Cargo.toml --tests`：均 exit 0
- `npx tsc --noEmit`：exit 0
- 版本戳统一为 **2026.12.262129**（16 个载体），`src/data/release-notes.json` 已重生成；打包产物与实测大小见下方打包记录。

**补丁打包记录（2026.12.262129）**：`scripts/package-windows.ps1 -SkipStamp` 耗时 12.8 分钟完成（内含 verify 门禁、vitest、vite build、Tauri release 3m38s + NSIS）；产物 Windows 文件版本均为 `2026.12.262129`：
- `deliverables/BuddySwitch_2026.12.262129_x64-setup.exe` —— **19,475,026 字节（18.57 MB）**，NSIS x64 安装包，SHA256 `C78293F1B6E1C126F7276EE4AC4787C8C3302897A3D3608978E9C897F3B636DF`。
- `deliverables/BuddySwitch_2026.12.262129_x64-portable.exe` —— **83,947,520 字节（80.06 MB）**，便携版（由 `target/release/buddy-switch-rust.exe` 复制），SHA256 `B019F124233A8231E20DFD8A664279174DA019115CA6B151A1F39941B1FDA682`。
- 未启用 updater 签名（无 `~/.buddy-switch/buddy-switch-updater.key`），无 `.sig`；本地安装包/便携版可用，不用于自动更新。

---

## 附录 A：证据索引（只读调研）

**cc-switch**

- `src/components/settings/AuthCenterPanel.tsx` —— 页头 / 开关（自动开浏览器、自动查额度、全部刷新）/ 排序显隐 / 10 个 Section。
- `src/components/settings/auth/authSectionOrder.ts` —— 服务顺序与默认隐藏规则。
- `src/components/settings/auth/{ManagedAccountsGroup.tsx,AccountQuota.tsx}` —— 账号行状态、额度单元。
- `src-tauri/src/commands/auth.rs` —— 授权命令面。
- `src-tauri/src/services/claude_account/`、`kimi_oauth/`、`agy_account/`、`workbuddy_account/`、`codebuddy_account/` —— 各家登录 / 切换 / 额度。
- `src-tauri/src/services/subscription.rs` —— 全服务额度与缓存。
- `src-tauri/src/services/provider/official_account_cards.rs` —— 官方账号卡与影响清单。
- `src-tauri/src/proxy/providers/{copilot_auth.rs,codex_oauth_auth.rs,xai_oauth_auth.rs}`、`proxy/forwarder/managed_auth.rs` —— 仅三家网关注入与 token 续期。
- `src/i18n/locales/zh.json`（`authCenter` / `codexOauth` / `xaiOauth` / `managedAuth` / `qoder` 子树）—— 完整文案与行为边界。

**magpie**

- `internal/provider/provider.go` —— `Provider` 结构（约 140 字段）与分组子结构。
- `internal/gui/providers.go` —— Providers 页（预设 / 自定义 / keys / 账号 / 组 / 预算 / 余额 / 探测 / 导入）的语义。
- `docs/subsystems/providers-accounts.md` —— 供应商 / 账号子系统说明。

**本仓**

- `crates/buddy-switch-core/src/modules/upstream_accounts.rs` —— 上游账本（`add/list_view/credentials/runtime_accounts/update_quota/update_weight/set_enabled…`）。
- `crates/buddy-switch-core/src/modules/upstream_providers.rs` —— 16 个适配位 `registry()`（`login_kinds` / `api2_status` / `checkin`）。
- `crates/buddy-switch-core/src/modules/providers.rs` —— `ProviderRecord` 26 字段 + `ProviderKey` + `ModelFilterConfig` + `slots`。
- `crates/buddy-switch-core/src/modules/providers_presets.rs` —— 预设表。
- `crates/buddy-switch-core/src/modules/gateway_sources.rs`、`gateway_namespace.rs`、`routing_registry.rs` —— 来源 / 命名空间 / 13 策略。
- `crates/buddy-switch-gateway/src/{sources/*,unified/*,pool/*,key_budget.rs,failover.rs,*_refresh.rs}` —— 执行面。
- `crates/buddy-switch-server/src/api/upstream_accounts.rs`（仅 Copilot 设备码）、`providers.rs`、`accounts.rs` —— API 契约。
- `src/v4/pages/AccountsPage.tsx`、`src/v4/features/{accounts,providers,gateway}/` —— 前端。
- `src/v4/features/plugins/agent-plugins.ts`、`src/v4/features/shared/agent-registry.ts` —— 前端 Agent 注册表（20 个 Agent、能力位、登录方式；§5.2 的镜像目标）。
- `docs/specs/VOCABULARY.md` —— 冻结词表（平台 / 作用域 / 命名空间 / 视图参数；§4.5 术语对齐依据）。
- `docs/specs/GATEWAY-ALL-SOURCES.md` §5–§7、`PROVIDER-AND-AGENT-BINDING.md` §13/§15 —— 已落地基线。

## 附录 B：magpie `Provider` 字段 → 能力域速查（审计用）

> 不逐字抄 140 个 json tag，按域列代表字段；P3 开工时由实现方在 `providers_v2.rs` 的 `#[serde(rename_all="camelCase")]` 结构上逐项对回 magpie `provider.go`，每个字段必须标注「落点测试名」。

- **B1**：`id`、`name`、`was`、`gave`、`icon`、`iconFrom`、`preset`、`website`、`keysUrl`、`iconUrl`、`hidden`
- **B2**：`chat`、`responses`、`anthropic`、`gemini`、`decide`、`baseAPI`、`modelsURL`、`mediaURL`、`mediaAPI`
- **B3**：`key`、`keyName`、`keys[]`（name / protocol / plan / accessKey / models / proxy / caps / weight）、`keyProtocol`、`keyWeight`、`keyPlan`、`keyAccessKeys`、`volcAccessKey`、`tencentAccessKey`、`alibabaAccessKey`、`vertex`、`credentials`
- **B4**：`accounts`、账号顺序 / 权重 / `accountCaps` / `windowCaps` / `amounts` / 账号模型 / `accountProxies`、`agentAccounts`、`keepLogin`、`keepLoginAs`、`switchOnly`、`restartApp`、`autoSwitch`
- **B5**：`fallback`、`routing`、`sink`、`useFirst`、`noStandIn`、`affinity`、`patience`、`firstToken`
- **B6**：`maxConcurrency`、`maxAccounts`、`accountConcurrency`、`accountWeights`、`queueLimit`、`queueWait`、`maxRPM`、`maxSessions`、`maxImages`、`quotaRest`、`quotaResetAt`、`restCap`、`limitRestOff`
- **B7**：`balanceURL`、`balancePath`、`balanceMethod`、`balanceToken`、`keyBalanceAuth`、`keyOwnBalances`、`budgets`、`keySpendCaps`、`topUpRate`、`rateReadHours`、`keyRateFactors`、`endpointPriceRates`、`quotaGroups`、`checkin`、`warmupDaily`、额度告警
- **B8**：`models`、`noModels`、`listOff`、`autoInclude`、`unlisted`、`pickedFrom`、`delisted`、`delistedAt`、`refreshEvery`、`freeOnly`、`bestInFamily`、`contexts`、`family`、`catalog`、`hiddenDrawers`、`hiddenVideomakers`、模型偏好
- **B9**：`priceRate`、`countFree`、`billing`、`rateWindows`、`keyPriceRates`、模型价格覆盖
- **B10**：`headers`、`extraBody`、`replyHeaders`、`passHeaders`、`searches`、`codexAsSent`、`imageFilesOff`、`flex`、`promptAsWritten`、`additionalTools`、`additionalToolsOff`、`passErrors`、`streamOff`、`socket`、`nativeCompaction`、`magpieUserAgent`、`pinUpstream`、`authHeader`、`unredacted`
- **B11**：`proxy`、`accountProxies`、`insecureTLS`、`http1`、`clientCert`、`clientKey`、`serverCA`、`serverPin`、`resolve`、`addresses`
- **B12**：预设、cc-switch / Claude Code / Codex / Alma 导入、`add to magpie` 链接、剪贴板、本地发现、图标目录
- **B13**：路由组（本仓 `group/` 已有）、插件账号 / 插件 provider（只留扩展点）