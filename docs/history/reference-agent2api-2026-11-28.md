# 外部参考：aimod-cc/Agent2API —— 可借鉴项与迭代需求

> **状态：只读历史（不再更新）** —— 外部同类项目的调研记录 + 由其导出的迭代需求清单。
> 现行文档见 [`docs/README.md`](../README.md)（文档地图）。
> 调研日期：**2026-11-28** ｜ 对象：`https://github.com/aimod-cc/Agent2API`（AGPL-3.0，v3.6.1，克隆于 `_refs/Agent2API`）
> 目的：判断这个项目对 **Buddy Switch** 有什么可借鉴的，并产出一份可排期的迭代需求。
> 结论口径：**「运营面 / 运维面可搬，产品定位不可搬」**——它是集中式多租户网关，我们是本机多账号工作台。
>
> **⚠️ 2026-11-30 逐条复查**：把 §4 的 20 条需求**每条都回到当前代码验证了一遍**。
> 结果：**5 条前提已失效 / 8 条缩水 / 7 条成立**，且其中 **6 条已顺手修完**（§9.4）。
> 完整复查结论见 **§9**，本文其余部分保持 11-28 原样（只读历史），
> **排期请以 §9.2 为准，不要直接照 §4**。

---

## 0. 结论先行（六条）

1. **不是同一个产品，但运营面高度同构。** 它把自己定位成「AI 路由网关 + Agent 客户端接管」，我们定位成「多账号工作台 + 额度网关」。**账号池、路由、网关 Key、用量报表**这一层，两边解决的是同一类问题；区别在部署形态（它是服务端/容器/多租户，我们是本机单用户）。⇒ 运营面的设计可以大规模借鉴，产品形态不能。

2. **它最强的三块，恰好是我们最薄的三块**：① **管理面的身份体系**（管理员 + 密码 + access/refresh 双令牌轮换 + 按 IP 失败锁定 + ALTCHA 工作量证明）；② **持久化存储的版本化**（SQLite `user_version` 逐版本事务迁移，已到 v38）；③ **凭据静态加密**（AES-256-GCM `enc1:` 信封）。我们对应位置分别是「只有 Host 校验」「几十个 JSON 文件无 schema 版本」「明文 token 落盘」。

3. **反过来，我们有四块比它强，别妄自菲薄**：① **Responses 会话身份隔离**（`previous_response_id` → transcript 展开 + `(base_scope, fingerprint, id)` 三元组精确匹配；它遇到有状态字段**直接 400**）；② **风控准入的持久化 + 平台差异化**（`RiskStore`，Qoder 走模型级冷却；它的准入是进程内）；③ **冷却域 × 熔断域显式正交**（`pool/entry.rs:1-10` 有单测钉住；它有 breaker 但没有这条正交纪律）；④ **测试密度**（2868 个 `#[test]` vs 它的 457 个）。

4. **它的注释文化值得整仓学习，但不值得照抄我们的写法。** 它几乎每个模块头都写了「为什么这么设计 / 踩过什么坑 / 改之前先读哪段」，并且**把真实事故写进注释**（如「11 个账号 429 后永久沉底」的自锁 bug）。这是它最有价值的资产之一——但这些属于**写法纪律**，不是功能需求，本次只作为工程建议列出。

5. **本次给出 20 条迭代需求，分三档**：P0（安全/正确性，5 条）、P1（能力补齐，7 条）、P2（体验/工程，8 条）。**其中 3 条我建议直接否决**（见 §5），理由是它们与我们的产品定位冲突或会引入不可控风险。

   > **⚠️ 11-30 复查修正**：这个「20 条」的数字成立的，但**可排期的只有 11 条**。
   > 5 条前提已失效（P0-5 / P1-6 / P2-5 / P2-7 + P2-2 定位冲突），
   > 4 条大幅缩水（P0-4 / P1-1 / P1-6 残留 / P2-3）。
   > 真正成立的是 **6 条**：P0-1、P0-2、P0-3、P1-3、P1-5（+P1-2 低风险）。
   > 详见 **§10**。

6. **第二批补充调研又挖到五块（§3.13 / §3.14 + P0-5、P2-6、P2-7、P2-8）**，其中两条**直接指向我们可能存在的 bug**：
   - **错误治理的四维策略表**（`ErrorKind × ErrorAction × CooldownMode × CooldownScope`）——我们没有这层抽象；
   - **「注定发不出去」应在选路阶段预判**（`readiness.rs`）——它的教训是「构造期失败直接 `return Err`，换号根本没机会跑」，**而我们的 `prepare_body` 恰好在换号循环之外**（P0-5）。
   - 另有**凭证刷新单飞**（它撞过两个真坑：旧结果被当缓存、future 被 drop 导致永久卡死）、**优先级唯一性**（允许并列会让「同级」语义失效）、**模型目录刷新闸门**（三个入口节奏互不知情导致重复拉取）。

---

## 1. 调研证据分级

沿用 [`P13-REFERENCE-PARITY.md`](../specs/P13-REFERENCE-PARITY.md) §1.2 的口径，本文每条结论标注：

| 级别 | 含义 |
|:---:|:---|
| **【代码】** | 在 Agent2API 或本仓源码里**直接读到**（带 `文件:行号`） |
| **【文档】** | 只在它的 README / doc-comment / `docs/` 里声称，代码未取证 |
| **【本仓实测】** | 本仓代码 / 数据目录的当前状态 |

> **本次调研的完整性**：Agent2API 主仓 `server/src` 73,572 行、31 个 provider、56 个 `account_store` 条目、18 个 `tool_services` 模块，**重点模块已读**（网关路由 / 协议 / 插件宿主 / 访问控制 / 报表 / 隐私 / 定价 / 配置 / DB schema / 前端分包）。未逐行读的部分在对应小节标注。

---

## 2. 规模与结构对照（先看量级）

| 维度 | Buddy Switch（本仓） | Agent2API | 说明 |
|:--|--:|--:|:--|
| Rust 代码 | ~248k 行（core 158.9k + gateway 67.7k + server 10.9k + shell 10.2k） | ~85k 行（server 73.5k + shell 12k） | 我们更大 |
| 前端代码 | ~108k 行（React 19 + Vite） | ~36k 行（原生 JS islands + 少量 TSX） | 我们更重 |
| Rust crate 数 | 4 | 2（shell + server） | 我们分层更细 |
| `#[test]` | **2868**（214 个文件） | **457**（111 个文件） | 我们测试密度更高 |
| 平台/provider 数 | 3 平台 × 2 区域 = 6 作用域 | **31 个 provider**（另有 13 个 Agent 客户端） | 它是「广」，我们是「深」 |
| 界面语言 | 中 / 英（2） | 英 / 简中 / 繁中 / 日 / 韩 / 葡（**6**） | 它是国际化项目 |
| 数据存储 | **~50 个 JSON 文件**（无 schema 版本） | **SQLite**（`user_version` v38） | 核心架构差异 |
| 凭据存储 | **明文** JSON | **AES-256-GCM** 加密入库 | 核心安全差异 |
| 部署形态 | 桌面 / webui / Docker（3） | 桌面 / 服务端 / Docker / **移动端（Capacitor）**（4+） | 它多移动端 |

> 【本仓实测】行数与测试数由 `wc -l` / `grep -c "#\[test\]"` 统计；【代码】Agent2API 数据由其目录结构与 `schema.rs` 的 `SCHEMA_VERSION = 38` 得到。

---

## 3. 逐领域对照：它怎么做 vs 我们怎么做

### 3.1 账号凭据与存储（差距最大）

**它**（【代码】`core/account_store/sql.rs:28`、`db/schema.rs:410`）：
- 账号表 `accounts(id, provider, priority, enabled, added_at, data)`，`data` 列存**整条 JSON 原文**（未知字段全保留），另有五列**查询投影**。
- **凭据字段单独加密**：AES-256-GCM，随机 nonce，`enc1:` 信封前缀，同一明文两次加密得不同密文。
- 密钥加载与数据分离（`credential_epoch/` 管理密钥世代）。

**我们**（【本仓实测】`~/.buddy-switch/accounts.json`）：
- 明文 `access_token` / `refresh_token` 直接落盘。
- `buddy-switch-vault` 是**解密 Trae 客户端 SQLCipher 库**的通道，与本工具自身凭据加密无关（`crates/buddy-switch-vault/src/lib.rs:1-22`）。
- 有「备份默认不含 token」的导出纪律，但**磁盘上的常驻状态是明文**。

**差距定性**：这不是「功能缺失」，而是**威胁模型差异**。我们是本机单用户，明文落盘的风险面等于「本机用户权限」。但两个场景会把风险放大：① Docker/webui 部署（README 已支持）意味着容器卷里是明文凭据；② 一旦开启 `BUDDY_SWITCH_ALLOWED_HOSTS` 做远程访问，任何能访问该端口的人都能 `POST /api/accounts/export` 拿到全部 token。**⇒ 这条与 §3.2 的管理面鉴权是同一个问题的两面。**

---

### 3.2 管理面安全（差距第二）

**它**（【代码】`server/access.rs`，1676 行）：

| 能力 | 实现 |
|:--|:--|
| 管理员账号 | `setup_admin(username, password_hash)`，首次访问注册 |
| 密码 | 哈希存储（`hash_password`），支持改密 |
| 会话 | `IssuedSession`：access **2h** + refresh **30d** 双 token；库里只存 sha256；`rotate_session` 轮换，**旧令牌再次出现即判泄露、整链作废**；60 秒宽限容忍多标签并发 |
| 登录防爆破 | `login_locked(source: IpAddr)` —— **按 IP** 锁 5 次 / 5 分钟。注释明确写出为什么不全局锁：**全局锁会把「攻击者锁死管理员」变成一种攻击** |
| 人机验证 | ALTCHA 工作量证明（HMAC 签名 + 服务端签发表 + 10 分钟过期 + **用后即焚防重放**）+ 可选 Turnstile |
| 会话 cookie | **一枚 cookie 装两段** —— 因为 fnOS 类中转会把多条 `Set-Cookie` 拼成一条导致属性降级（它有生产读数：同一僵尸指纹两天 63 次） |
| 401 分级诊断 | 未带凭证 / 可续期 / Key 被拒 / 未带续期 / 续期不匹配 —— **各写一句「影响 + 建议」**，避免把正常过期误报成账号失效（`access/diagnostics.rs:16-90`） |
| headless 边界 | 未注册时 `/api/*` 只放行 `/api/panel/*`；无 Key 时 `/v1/*` 返回 **503**；`ALLOW_NO_KEY=1` 是显式逃生门 |

**我们**（【代码】`crates/buddy-switch-server/src/api_guard.rs`）：
- 只有 **Host / Origin / Sec-Fetch-Site / Content-Type** 校验，专治 **DNS rebinding**。
- 该文件头注释已明确写出它的边界：`POST /api/accounts/export` 直接返回 `access_token` / `refresh_token`，`POST /api/accounts/export-to-path` 可写任意绝对路径。
- 远程访问靠 `BUDDY_SWITCH_ALLOWED_HOSTS` 白名单——**白名单只是「允许谁连」，不是「你是谁」**。

**差距定性**：我们的 `api_guard` 是一道**很扎实的网络层防线**（DNS rebinding 这条抓得准），但它**不是身份认证**。当前默认绑 `127.0.0.1` 时风险可控；一旦用户按 README 的方式放开到局域网/NAS，管理面就是**无鉴权的凭据导出接口**。这是本次调研里我认为**最该修的一条**。

---

### 3.3 模型路由与账号池

**它的三层结构**（【代码】`core/routing.rs` 纯判定 + `core/upstream/route_state.rs` 运行期状态）：

```
策略层    Order（严格主备）/ Rotate（跨家环绕）/ Provider（家间优先级 + 家内轮询）
  ↓
修饰层    沉底 sunk → 休息 resting → 熔断 open（三个独立布尔的稳定排序，与策略正交）
  ↓
粘性层    会话粘性置顶（必须在 base_order 之后，否则被 sort 冲回）
```

- **纯函数与状态分离**：`plan_route` 只吃快照出清单，转发路径与队列面板调**同一个函数**，所以「界面画的顺序」与「实际走的顺序」不可能分叉（`routing.rs:629`）。
- **冷却键用上游真名**而非请求名（`CooldownKeys`，`routing.rs:74`）：别名请求撞限额后，真名请求能命中同一条冷却。
- **三层惩罚互不吞并**（`route_state.rs:25-63`）：

| 机制 | 触发 | 时长 | 语义 |
|:--|:--|:--|:--|
| 冷却 cooldown | 上游给的恢复时刻 | 通常 10 分钟 | 「额度暂时用完」 |
| 退避 backoff | 单次失败 | 15 分钟起，连续失败翻倍，封顶 1 小时 | 「这次失败先凉一会儿」 |
| 垫底 sink | 429 | **固定 30 分钟不翻倍** | 「疑似共享池被别人抢」 |
| 熔断 breaker | 连续失败到阈值 | 半开 → 连续成功到阈值才关 | 「这个账号整体不对劲」 |

- 它在这里记了一次**真实事故**：垫底原本「从不看过没过期、只能靠成功转发解除」⇒ **11 个账号在一天内被逐个撞完 429 后全部永久沉底**，家内轮询再也轮不到。修法是给垫底加 30 分钟 TTL。

**我们**（【代码】`crates/buddy-switch-gateway/src/pool/pick.rs`、`account_strategy.rs`、`sticky.rs`、`risk_controls.rs`）：
- 策略是 `current / pinned / max_credits / random` + **四因子加权抽签**（快过期积分 / 到期紧迫度 / 闲置补偿 / …）+ 成本分层硬过滤 + Top-N 短名单 + 防惊群 + LRU 兜底（移植自另一参考实现 `internal/pool/pick.go`）。
- **持久化风控准入**：`RiskStore` 落盘，`require_per_account_proxy`、平台级差异化（Qoder 走模型级冷却不跨模型排除），读失败 fail-closed（`risk_controls.rs:5-27`）。
- **冷却域 × 熔断域显式正交**（`pool/entry.rs:1-10`）：`fails` 不持久化（进程内连续失败）、`retry_count` 持久化（退避指数，重启不从 30 分钟重来）；禁用/复活清冷却域但**不动**熔断域。三条单测钉住。
- **粘性只有单档 TTL**（`sticky.rs:52`：`ttl_ms <= 0` 回落 30 分钟）。

**对照结论**：

| 项 | 谁更强 |
|:--|:--|
| 选号的「择优」能力 | **我们**（四因子加权 + 成本分层） |
| 选号的「可解释性」 | **它**（排序清单 + 每条的 blocked 原因句 + 路由回放可存进日志） |
| 风控准入的持久化 | **我们**（它只有进程内） |
| 惩罚机制的层次感 | **我们**（冷却域 × 熔断域**显式正交**，见下） |
| 熔断器 | **持平**（两家都有，我们更强调领域正交） |
| 粘性档位 | **它**（Off/Turn/Session/Auto 四档 + 不同 TTL，我们单档） |

> **⚠️ 更正一处初判**：初读时以为我们没有熔断，实为**误判**。`pool/entry.rs:1-10` 明写「冷却域 × 熔断域互不干预」，且有 `breaker_until_ms` / `fails` / `retry_count` 三件套与单测（`breaker_sequence_is_thirty_minutes_then_doubling_to_cap`、`breaker_requires_threshold_and_does_not_trip_below_it`、`禁用不得动熔断域`）。**我们这块比它更严谨**（它有 breaker，但没有「冷却域 vs 熔断域」的正交纪律）。上文表格已按事实修正。

---

### 3.4 协议适配与流式

**它**（【代码】`core/protocol/`）：
- **统一中间形态 = OpenAI Chat Completions**（不自造 IR）。四个方向两两成对：`anthropic.rs` / `anthropic_outbound.rs` / `responses.rs` / `responses_outbound.rs`。
- **同协议请求绕过转换**（`native.rs`）：原生体直接透传，签名/扩展字段不重建。
- **`_wb_` 前缀内部暂存字段**：Chat 表达力窄的字段（`cache_control`、`tool_result.is_error`、reasoning `encrypted_content`）挂在内部 Chat 体上带 `_wb_` 前缀，出站翻译时消费，透传前按前缀统一剥离——**加字段零成本、严格上游零泄漏**。
- **SSE 手写状态机**而非通用映射表：`AnthropicStream` 维护 `block_open/index/type`（Anthropic 块严格串行），`ResponsesStream` 维护 `sequence_number` + `BTreeMap<i64, ToolAccum>` 按 index 累积后排序重建 `response.output`。
- **`SseLineBuffer` 按字节缓冲**，防止 3 字节汉字被 TCP 分片切坏。

**我们**（【代码】`crates/buddy-switch-gateway/src/protocol/`）：`openai.rs` / `anthropic.rs` / `responses.rs` 三套 + `usage_tap` + **`error_sniffer`（错误嗅探，它没有）**。

**对照结论**：能力覆盖相近，我们多一个错误嗅探。它的两个具体做法值得抄：① `_wb_` 前缀暂存字段（解决跨协议字段保真）；② SSE 按字节缓冲（如果我们的流式实现有同类风险，需要核对）。

---

### 3.5 会话身份与连续性（我们更强）

**它**（【代码】`route_state.rs:152 conversation_key`、`conversation_ids.rs`）：
- 五级显式 id 链：`AH-Thread-Id` → OpenCode 族头 → body `prompt_cache_key` → Claude Code `metadata.user_id` → Codex `Session_id`；都没有才回落「模型 + 首条用户消息」哈希。
- **上游会话 id 按客户端凭证作用域隔离**：scope = sha256(`authorization` + `x-api-key` + `x-client-id` + `user-agent` + body `/user`)。
- **Responses 有状态字段（`previous_response_id` / `conversation` / `prompt` / `background`）直接 400**，`store` 固定 `false`。
- ⚠️ 注意：`continuation.rs` **不是**会话续接，是**输出截断自动续写**（六条判据、默认关，且它自己注明「续写会让同一份对话落到另一个账号」）。

**我们**（【代码】`crates/buddy-switch-gateway/src/protocol/responses.rs:783`、`routes/responses.rs:127`）：
- `prepare_request_with_state`：`previous_response_id` → **transcript 展开** + `(base_scope, fingerprint, id)` **三元组精确匹配** + 身份继承（首轮无会话头时后续轮补绑）+ 唯一候选回退。
- ⇒ **我们能正确处理有状态 Responses，它只能 400。这块我们领先一个身位。**

**可借鉴的只有一点**：它「按客户端凭证作用域派生上游会话 id」的 sha256 拼接法——如果我们将来需要向**上游**透传会话 id（而不是只在本地维护），这是个现成配方。

---

### 3.6 用量、报表与成本
**它**（【代码】`core/upstream/usage.rs`、`request_stats/`、`core/model_pricing/`）：
- **旁路上报**：只读已解析帧，不改下发字节。
- **别名表按「第一个正数」取值**（不是第一个存在）——一手事故：`{"cached_tokens":0, "cache_read_input_tokens":4800}` 按存在取会记成 0，报表缓存命中率归零。
- `credit: Option<f64>`：**「没上报」与「上报 0」是两件事**。
- **尝试明细链**（`usage/attempt.rs`）：`AttemptDetail` 追加式记录每条尝试（provider/account/candidateId/startedAt/status/error/retries[]），条数恒等于 `attempts`；与「最后一次为准」的最终态互补——前者答「试了谁」，后者答「最终是谁」。
- **路由回放**（`rotate.rs:774`）：把完整排序清单（`ordered` / `blocked` 各截 12 条 + 策略 + 粘性命中）存进请求日志。
- **模型计价**：官网基准价 + 自定义覆盖 + 同款模型参考 + 倍率 + **分时窗** + 汇率；`cost_usd` 落库，`unpriced_requests` 单独计数（诚实口径）；补录定价后可**回填重算历史**（`mark_pricing_backfilled`）。
- 报表结构：明细表 `requests` + 日聚合表 `request_daily`（三个维度存 JSON 数组文本以省 join）。

**我们**（【代码】`crates/buddy-switch-gateway/src/logging.rs:62`、`usage_tap`、`token_daily`）：
- 日志字段其实**更细**：TTFB 与总耗时**分离**、`cached_tokens: Option<u64>`（区分「未返回」与「0」）、`credit: f64`（「0.0 = 不知道，不是免费」）、失败摘要（流中途故障不会被记成 200 成功）、`key_id` + `key_scope`（能定位是谁用掉的）。
- **缺的是**：① 尝试明细链（只有单条结果，没有 A→B→C 换号链）；② 路由回放（不知道为什么选了它）；③ 美元成本核算。

**它在报表性能上的四条做法**（15 万行量级不靠分区，靠这四条）：
1. **明细表与日聚合表分离，且聚合寿命独立于明细**——清明细不会挖空历史曲线。
2. **覆盖索引按 SELECT 逐列裁**：24h 逐时趋势的索引列序与查询列**逐列对齐**（`ts, is_test, model, upstream_model, total_tokens, cache_read_tokens, prompt_tokens`），免回表。
3. **多窗口一次扫描**：缓存命中率四档（10m/1h/24h/7d）用一次条件 SUM 出四组，不是扫四遍。
4. **筛选项缓存**：15 秒信任窗 + 5 分钟主动刷新 + 见新枚举即标脏。

**它三条「诚实口径」纪律**（我们已在做类似的事，可直接对照）：
- `safe_rate` **不夹到 1.0**——有的上游 `promptTokens` 不含缓存，命中率合法超过 100%。
- `Retry-After` **只在算得出恢复时刻时才挂，0 秒不发**——「编一个时长比不给更坏」。
- 聚合只由 `fold_into_daily` 一个函数累加，且与明细 INSERT **同一事务** ⇒「各维之和 = 当天总量」不会漂。

---

### 3.7 配置、迁移与数据版本

**它**（【代码】`db/schema.rs`、`config_migration.rs`）：
- SQLite `PRAGMA user_version` 逐版本升级，**每推一个版本是一个独立事务**（DDL 与版本号同事务提交），已到 **v38**。
- 明确拒绝「每个依赖自己的版本表」：多一份状态就多一份不一致。
- 高版本库被低版本程序打开时**显式报错**，而不是把密文当坏数据跳过。
- 目录迁移：拷贝而非 rename（跨卷不可靠 + 便于回退）；先写**带 pid+时间戳的暂存目录**，成功再原子 rename；只清理「名字带本程序前缀且标记文件存在」的残留。
- 配置结构普遍带 `XxxPatch`（`None = 该项不动`）做**部分更新**。

> **⚠️ 一个反直觉的事实**：它的**数据库**有严格的 `user_version` 迁移链（v38），但它的**配置文件没有版本号**——底稿是 `Map<String,Value>`，靠「读侧容忍（缺失/类型错/越界一律回落默认，不报错也不夹紧）+ 写侧严格（越界返回 400，与读侧共用同一份范围常量）+ 未知字段原样保留」覆盖大半场景。它在 `privacy_config.rs` 这类**真正需要并发保护**的地方才用乐观锁（`revision = sha256(存盘 JSON)`，冲突返 409）。
> ⇒ **结论要修正**：不是「它有配置版本化我们没有」，而是**它把「版本化」用在了数据库上，配置则靠容错**。我们的 JSON 配置若能补齐「容忍式读 + 严格式写 + 共用范围常量」这三件套，就已经达到它的水准；真正值得补的是**数据库层的迁移纪律**（如果我们将来引入 SQLite）。

**我们**（【本仓实测】`~/.buddy-switch/` 约 50 个 JSON 文件）：
- 无 schema 版本、无迁移链。字段演进靠 `#[serde(default)]` 兜底（Key 台账就是这么做的，效果不错）。
- 有 `atomic_write` 保证单文件原子写。

**差距定性**：对**单用户本机**场景，JSON + `serde(default)` 其实够用且更易手工修复。但随着作用域 × 平台 × 网关四套台账的增长，**跨文件一致性**会变成真问题（例如账号删除时是否连带清 `gateway_key_usage` / `session_links` / 各 `*_cache.json`）。Agent2API 的「单库 + 事务」在这一点上有结构性优势。**这是 P2 级、需要单独评估的架构决策，不应作为本次迭代的默认动作。**

---

### 3.8 插件体系与扩展性

**它**（【代码】`core/plugin_host/` + `docs/task-plugins.md`）：
- **Provider 插件宿主**：子进程 RPC + 内嵌 WASM 双形态。崩溃按指数退避重启（1s→2s→4s…上限 60s），**连续 5 次进入「坏包」停用**（不做无限重启）。
- **死锁防线**（写进模块头）：读循环只做「分类 → 投递」，**绝不在里面 await 业务**——因为插件会回调网关（`store.get` 等）。
- **定时任务插件**：单 `.js` 文件（上限 256KB）= 顶部 `@agent2api-task-plugin` JSON 声明块 + 脚本正文。
  - 声明块含：元数据、`permissions`（域名白名单 + 通知开关）、`fields`（**8 种控件**，支持 `when` 条件显隐、`secret` 字段 AES-256-GCM 加密）、`actions`（按钮，支持 `attachToField` / `confirm` / `cooldownSeconds`）、`statusFields`（任务卡片上显示的状态摘要）。
  - 沙箱：即使声明 `"*"` 也**始终禁止**内网/环回/链路本地 IP，重定向**每一跳**重新校验。
- 32 个 provider 的实现已全部搬到插件子进程，主进程只留 `ProviderAdapter` trait + `missing_plugin::placeholder`。

**我们**（【代码】`crates/buddy-switch-core/src/modules/product.rs` 的 `ProductSpec`）：声明式 5 字段表，新增平台只需「加一条表项 + 一个模块目录」，命令注册点收敛到 2 处（`P5-ARCH.md` §）。

**对照结论**：**两者解决不同问题，不应替换。** `ProductSpec` 适合「平台 × 区域、差异集中在目录/能力位」；`ProviderAdapter`（约 75 个方法）适合「每家 URL/鉴权/错误码/流格式全不同」。它的教训恰恰是**trait 膨胀**：75 个方法靠插件隔离才没拖死主进程。**我们若将来接「用户自填 baseUrl + apiKey 的自定义 OpenAI 兼容上游」，应做 5–8 方法的轻量 trait，不要学它的 75 方法。**

---

### 3.9 客户端接管（它的招牌功能）

**它**（【代码】`src-tauri/src/bridge.rs:457-470`）：五个动作
- `saveAgentProfiles`（存配置，**不写客户端文件**）
- `previewAgentProfile`（**不落盘**的写入预览，响应带 `changed` 行号）
- `applyAgentProfile`（**单配置整段覆写 / 多配置只改对应段**）
- `restoreAgentClient`（按最近一次备份还原）
- `importAgentClient`（从客户端现有文件读回一套配置）
- 覆盖 **13 个客户端**：Claude Code / Codex / Cursor CLI / Gemini CLI / Kimi Code / OpenCode / Zed / Cline / Crush / dsh / Qoder / WorkBuddy / ZCode。

**我们**（【代码】`crates/buddy-switch-core/src/modules/client_settings.rs` + `docs/COVERAGE-REPORT.md`）：
- **6 槽位声明式规格表 + 格式指纹 + 字节级手术式 patch**（只替换目标值的字节跨度）+ 写前自动备份 + 进程守卫（运行中拒写）+ 恢复逐字节。
- **这套在「写入安全」上比它更严格**（我们有格式指纹和进程守卫，它的 `apply` 描述里没有对应机制）。

**差距**：**覆盖面**（它 13 个客户端，我们 6 槽位）与 **preview 带行号**这个交互。

---

### 3.10 登录体系（它做对的一件事）

**它**（【代码】`core/login.rs:1-25`）：
- **内置登录实现一家都不剩，全部搬到插件**。核心只剩三样：
  1. **任务表**：每次登录一个 `LoginTask`，三态 `pending / done / error`，支持取消，完成后**保留 10 分钟**（清理在「取任务时顺手做过期检查」，不额外起后台定时器）。
  2. **两条通用链**：**回调型**（`submit_login_callback` → `login.callback`）与**轮询型**。
  3. **托管登录**（managed）：先登记 flow 立即返回，由 `managed` 持有动态步骤、期限与回调资源。
- `start_web_login` 的纪律：**先问能力再问地址**——`supports_web_login()` 是恒定能力，不支持就直接拒，不去问一个它给不了的 URL。
- `/start` 最多等 15 秒拿 authUrl，拿不到回 502 但**任务继续在后台跑**。
- 取消**不用 AbortController**，而是置任务上的 `canceled` 标记，轮询循环每拍检查一次（语义等价、实现更简单）。
- 登录方式覆盖：网页 OAuth（回调/轮询）、短信验证码、脚本登录、设备码、PAT、托管。

**我们**：【代码】`crates/buddy-switch-core/src/modules/oauth.rs` 等，每条产品线各自的登录流程（扫码 / 设备码 / 本机导入 / PAT）。

**可借鉴**：**「任务表 + 两条通用链」的收敛方式**。不是「每种登录写一遍」，而是把登录统一成「发起 → 等待 → 完成/失败/取消」的任务生命周期，差异只在「回调型还是轮询型」。这比按平台分叉更容易加新平台。

---

### 3.11 隐私脱敏（思路不同，需谨慎）

**它**（【代码】`core/privacy/`，17 个文件）：
- **双向**：请求**出站前**遮罩密钥/私钥/助记词/PII/自定义词，响应流中**透明还原**。
- 保险库只在内存，绝不落盘；两种模式——稳定模式（`{{KIND_xxxx}}`，同值同占位符，**保护提示词缓存**）与单次随机模式（`{{A2A_<32hex>}}`，防跨请求关联）。
- HMAC 派生占位符、LRU 上限、`MAX_RESTORE_EXPANSION` 防放大攻击。

**我们**（【代码】`crates/buddy-switch-core/.../logging` 的写盘前脱敏）：**单向**，只作用于本工具自己的日志，不碰转发流量。

**评估（重要）**：它的做法在「本机 → 上游大模型」这条链路上**本身就存争议**——把脱敏后的内容发出去，意味着模型看到的是占位符；如果还原不完整，用户会得到错误答案。它自己也在 README 里写「未用真实账号验证」。**⇒ 我建议不抄它的出站脱敏，但可以抄它的「检测器清单」用于日志侧**（见 §4 P2-3）。

---

### 3.12 运维、多形态与工程化

**它**（【代码】/【文档】）：

| 能力 | 它 | 我们 |
|:--|:--|:--|
| 人机验证 | ALTCHA + 验证码池 | 无（面板无登录，无从谈起） |
| 云同步 | WebDAV + S3（独立密钥文件、传输抽象、全局一把锁、下载重装内存态） | 无（有 P7 本地备份恢复） |
| 移动端 | Capacitor（Android APK + iOS IPA + PWA `/m`） | 无 |
| 前端产物入库 | **是**，且有 pre-commit 自动重建 + CI「逐字节复现」闸 | 否（编译期 `rust-embed`，顺序错了静默 404） |
| 前端分包 | `ui-kit`（私有组件库）/ `ui-shared`（业务共享）/ `ui-islands`（构建工程）/ `ui`（**手写 vanilla JS + CSS，唯一交付物**） | 单包 `src/`（React 19 + shadcn/Radix） |
| 桥接口 | `window.workbuddyDesktop` 单一接口，**两份实现**（Tauri IPC / HTTP shim），**无契约测试** | `api.ts` 双通道，形态相近 |
| 前端测试 | **零**（`tsc --noEmit` 是唯一关卡） | **JSDOM 112 条 + CDP 34 条 + vitest**（我们领先） |
| i18n | 6 语言，**中文即键** + scan/build 两段式 + 繁中 opencc 自动生成 | 2 语言，`.zh.ts` ↔ `.en.ts` 手工一一对应 |
| 样式 | Tailwind v4 + 286 个 `--ui-*` 令牌 + **别名层**做渐进迁移；移动端独立 `--fc-*` | shadcn/Radix + Rhea tokens |
| 工具服务 | Web 搜索 + 视觉分析的 **Skill + MCP 双协议**，复用网关 Key，视觉走内部 Key 打自己的网关 | 无 |
| 模型计价 | 官网价 + 覆盖 + 倍率 + 分时窗 + 汇率 + 历史回填 | 无 |
| Docker | 三段构建 + scratch 导出 + 精简运行时；UI 挂 `/app/ui` 可独立升级 | 有 Docker（headless 服务端） |

**其中两条值得单独说**：

1. **「前端产物入库 + CI 判逐字节同源」**（【代码】`.github/workflows/frontend-artifacts.yml`）：它们把构建产物提交进仓（因为 Tauri 打包的就是那个静态目录），然后用 CI 判「从源码重建后必须逐字节相同」。这个闸解决的是真实问题——两个 PR 各自重建产物会撞车，**取任何一边都会静默回退另一边的 UI 改动**。我们是编译期嵌入，不适用原方案，但*「门禁必须能证明产物与源码同源」*这条思路值得借鉴到我们的 `check:scope` / 原型套件。

2. **工具服务的「自举」用法**（【代码】`core/tool_services/mod.rs`）：视觉分析不直连上游，而是**用内部 Key 打本进程网关的 `/v1/chat/completions`**，从而复用协议转换/重试/故障转移/请求日志整条管线。如果我们将来做任何「网关的附加值服务」，这是最省力的接法。

3. **单一桥接口 + 两份实现**（【代码】`src-tauri/src/bridge.rs:152` 与 `server/src/web_shim.rs:1722`）：桌面端与 headless 各实现一份**同名** `window.workbuddyDesktop`，界面代码里**完全不提 Tauri**。`web_shim.rs` 把 `call()` 映射成同源 `fetch /api/*`，用「写成功 → 300ms 防抖重拉 `/api/session`」模拟 Tauri push 事件；壳特有命令给可读文案**明确拒绝而非假成功**。
   - **我们已经有一半**：前端是 `api.ts` 双通道（Tauri command / HTTP）。**缺的是「一份接口契约测试」**——它的两份实现靠注释「方法一一对应」对齐，**无契约测试，漂移只能运行时才发现**。这是我们可以做得比它更好的地方。

4. **中文即键 + scan/build 两段式 i18n**（【代码】`desktop-tauri/i18n/{scan,build}.mjs`）：
   - **中文即键**（`t('账号')`），`scan.mjs` 扫 `t()` 与 `data-i18n-*` 补 JSON 骨架（**只增不删、从不改已有译文**），`build.mjs` 编译成经典脚本。
   - **空串 = 未翻译则跳过输出**，而不是输出空串把界面变白。
   - **繁中不人工翻**：opencc `cn→twp` + `zh-hant-glossary.json` 术语纠偏。
   - `--check` 查孤儿键与占位符不一致。
   - ⇒ **这套工具链能把「扩到 6 语言」的人工成本砍掉大半**，比我们现在「`.zh.ts` ↔ `.en.ts` 手工一一对应」更省力。

---

### 3.13 错误治理：声明式策略表（**本次最重要的新发现**）

**它**（【代码】`config/error_policy_types.rs:19-40`、`core/upstream/error_policy.rs`）：

把「遇到什么错误该做什么」抽成一张**四维正交的策略表**，不是散落的 `match`：

```rust
enum ErrorAction   { SwitchAccount, RetryThenSwitch, RefreshThenSwitch, SwitchProvider, ReturnError }
enum CooldownMode  { Upstream, Fixed, Protection, Deprioritize, None }
enum CooldownScope { Auto, Model, Account, Provider }
struct ErrorRule   { id, name, kind, statuses, action, cooldown, scope, … }
```

每条规则 = 「某类错误（可按状态码收窄）→ 某个动作 + 某种惩罚 + 惩罚多宽」。

- `CooldownMode::Upstream`：**用上游自己给的恢复时刻**（最诚实）。
- `Protection`：指数退避（起点/上限可配）——「不知道多久好，就先按经验躲」。
- `Deprioritize`：只降权不封禁——「可能只是这一下不行」。
- `ErrorAction::RefreshThenSwitch`：先刷新凭证再换号（401 类错误的标准处置）。
- 还有 `error_policy_evidence.rs`（判定依据）与 `error_policy_finish.rs`（收口）分工，避免「判定的地方顺便改了状态」。

**我们**（【代码】`crates/buddy-switch-gateway/src/error.rs`、`protocol/error_sniffer.rs`）：
- `GatewayError` 是枚举，`error_sniffer` 专门识别 WorkBuddy 的「200 信封错误」（做得很好，白名单式保守判定）。
- 但**没有可配的策略表**：哪种错误重试、哪种换号、冷却按什么范围，都写在代码分支里。

**差距定性**：这不是「缺功能」，而是**缺一层抽象**。加一个新平台/新错误码时，我们要改代码分支；它改一行配置。**但它也有代价**：策略表 + 插件 + 规则来源（`RuleSource`）叠起来，理解成本不低。⇒ **建议只抄「四维模型」这个思维，不必抄它的完整实现**（见 P2-8）。

---

### 3.14 本地就绪闸门（预判「注定发不出去」）

**它**（【代码】`providers/readiness.rs:1-30`）—— 这个模块记录了一个**很值得我们对自查的 bug 模式**：

- **背景**：ZCode 的活动套餐通道需要每条请求附一枚由**桌面端 WebView 静默铸造**的人机验证令牌。headless / Docker 部署没有 WebView ⇒ 令牌池恒空 ⇒ **每次构造请求都在本地失败**。
- **改造前的形状**：构造期失败直接 `return Err` ⇒ **换号顺延根本没机会跑**。生产上留下的证据是：`attempts=1`、尝试明细里只有这一家、状态 503 ——**而同一份请求在别家是能答的**。用户看到的不是「这家暂时不可用」，是「网关报错了」。
- **修法**：把这类失败识别成 **provider 级事实**（与账号无关、与请求无关、且稳定），在**选路阶段就绕开**，而不是送进去撞墙。判定依据写得很清楚：
  - 与账号无关（令牌池全局一份）⇒ 换账号没用；
  - 与请求无关（判定在消息内容/模型/协议之前）⇒ 换请求没用；
  - 稳定（取决于部署形态，不是抖动）⇒ **可以预判**。

**我们**（【代码】`routes/chat.rs:598`、`routes/relay.rs:2357-2388`）：
- **11-30 复查：同构风险不成立，初判错误。** `prepare_body` 的签名是
  `-> PreparedBody`，**不是 `Result`**，它没有任何失败路径。往下追一层：
  `outbound/mod.rs:90` 的 `prepare_outbound_body_report` 同样返回 `PreparedOutbound`，
  遇到 JSON 解析失败时**原样返回 `PreparedOutbound { body: base, sanitized: false }`**
  （`outbound/mod.rs:104-118`）。⇒ 准备阶段不会失败，它放在循环外**不构成换号阻断**。
- ⇒ **该做的自查变了**：不是"检查 prepare_body"，而是**清点别的、真正可能失败的前置点**
  （本机客户端在线、令牌铸造、证书可读、端口可达）。清单若有，再按那三条判据分类。

**共同的可借鉴点**：**「注定发不出去」应该被预判，而不是撞墙后报错。** 判定标准就是那三条——与账号无关、与请求无关、且稳定。**这三条判据本身仍然值得记住**，只是我们当前不存在需要套用它的实例。

---

## 4. 迭代需求清单（20 条，分三档）

> **排期前提**：以下条目的「优先级」按 **安全/正确性 > 能力 > 体验** 排序，与我们的 `PLAN.md` 分期口径一致。
> 每条给出：**问题 → 建议动作 → 验收判据 → 证据出处**。验收判据一律**不许 grep 源码字符串**（沿用 `UNIFIED-GATEWAY-ARCH.md` §7 P6 的口径）。

### P0 — 安全与正确性（5 条）

#### P0-1 管理面身份认证（**最高优先**）

> **11-30 复查：✅ 完全成立，维持最高优先。**
> `api_guard.rs:1-13` 的模块注释是**我们自己写的自我警告**：「`buddy-switch-server`
> 把**整个管理面**挂在 HTTP 上，而它背后是全部明文凭据：`POST /api/accounts/export`
> 直接返回 `access_token` / `refresh_token`，`POST /api/accounts/export-to-path`
> 可写任意绝对路径」，并记录了「改造前一个中间件都没有」。
>
> 补充事实（比原文准）：`api_guard.rs:24-29` 显示**远程访问默认 403**，
> 必须显式设 `BUDDY_SWITCH_ALLOWED_HOSTS` 才放行 ⇒ 威胁面是「用户**主动**开了远程访问」。
> 且 `export_import.rs:310-324` 的 `validate_export_path` 只校验「绝对路径 + `.json` 后缀」
> ⇒ 可覆盖用户**任意** `.json` 文件。
> ⇒ 需求成立，但威胁模型应写成「显式开放远程访问后，管理面无身份、且导出可写任意 json」。

- **问题**：`api_guard` 只校验 Host，没有「你是谁」。默认绑 `127.0.0.1` 可控，但 README 支持的 Docker / `BUDDY_SWITCH_ALLOWED_HOSTS=192.168.x.x` 场景下，管理面 = **无鉴权的凭据导出接口**。
- **建议**：引入**可选开启**的管理面登录（默认关，保持本机体验零变化）。最小集：单管理员用户名 + 密码（Argon2id 哈希）+ 会话 cookie（HttpOnly/SameSite=Strict）+ 登出。**不做多用户**。
  - 触发条件：仅当监听地址非回环、或 `ALLOWED_HOSTS` 非空时强制要求登录（否则提示「远程访问必须设置管理密码」）。
  - **必须带的三条细节**（都是它踩过坑换来的）：
    1. **按 IP 锁定失败**，不要全局锁——全局锁会把「攻击者锁死管理员」变成一种攻击。
    2. **refresh token 轮换 + 旧令牌再用即判泄露整链作废**，加 60 秒宽限容忍多标签并发。
    3. **401 分级诊断**（未带凭证 / 可续期 / 被拒 / 续期不匹配各一句「影响 + 建议」），避免把正常过期误报成账号失效。
- **验收**：① 回环访问行为与今天逐字一致（默认关闭）；② 远程访问未登录时所有 `/api/*` 返回 401；③ 登录后有会话、可登出、密码可改；④ 密码不落明文；⑤ 连续失败按 IP 锁定但不影响本机回环登录。
- **证据**：【代码】`Agent2API/server/access.rs`、`access/diagnostics.rs:16-90`、`altcha.rs:1-29`；【本仓】`crates/buddy-switch-server/src/api_guard.rs:1-40`。

#### P0-2 凭据静态加密

> **11-30 复查：✅ 成立，但要先澄清一个容易搞混的点。**
> 仓库里有 `crates/buddy-switch-core/src/modules/at_rest.rs`，名字很像「静态加密」——
> **它不是**。它的模块注释（`:1-4`）写得很清楚：它解密的是
> **WorkBuddy 5.6 客户端自己的加密信封**（`{"$wbEncrypted":1,"envelope":"…"}`），
> 目的是让「从本机导入」的账号能被签到/刷新链路使用。
> 它的「为什么敢把明文写回账号库」（`:28-33`）恰好**反证了我们是明文落盘**。
> ⇒ **P0-2 成立**：我们自己的存储没有静态加密。

- **问题**：`accounts.json` 明文存 `access_token` / `refresh_token`，Docker 卷与备份文件同理。
- **建议**：账号凭据字段落盘前 AES-256-GCM 加密（随机 nonce + `enc1:` 信封前缀），密钥由本机密钥文件或 OS 钥匙串派生。**必须做到**：老文件可读（明文 → 首次写入时透明升级为密文，无需用户操作）。
- **验收**：① 新写入的 `accounts.json` 中无明文 `access_token`；② 老文件迁移后功能不变；③ 备份导出行为不变（仍默认不含 token）；④ 密钥丢失时给出可操作错误而非静默清空。
- **注意**：这是**磁盘静态加密**，不是「防同机同用户」——若用户能用调试器读进程内存，密钥同样可得。文档要把这条边界写清楚，不要过度承诺。
- **证据**：【代码】`Agent2API/core/account_store/sql.rs:28`；【本仓实测】`~/.buddy-switch/accounts.json`。

#### P0-3 路由决策可解释化

> **11-30 复查：✅ 完全成立，且是这一批里最干净的一条。**
> `pool/pick.rs:520-526`：`pub fn pick(...) -> Option<String>` —— 只返回一个 uid，
> **没有任何理由、候选排序或排除原因**。失败时落到 `pool_unavailable_error`，
> 用户无法区分「全被禁用 / 全在冷却 / 全在途满 / 零积分 / 模型闸门暂停」。
> 而 `sequential` 分支的 `used_seq`、成本分层、防惊群短名单这些**决策依据都已算好、
> 算完就丢**——加可观测性的成本极低。
> ⇒ 成立。且改动**只在失败路径与日志**，不动选号算法 ⇒ 零回归风险。

- **问题**：日志只有「最终命中谁」，没有「为什么是它 / 为什么不是那个」。用户报「总走同一个号」时只能猜。
- **建议**：给选号路径加**原因句**（每条候选一行理由）+ 把最后 N 条候选的排序与 block 原因写进请求日志（脱敏后）。**不改选号算法**，只加可观测性。
- **验收**：① 日志页能展开看到本次候选顺序与每条的 blocked 原因；② 关闭时不产生额外字段（零回归）；③ 单条日志体积增量有上限（截断到 N 条）。
- **证据**：【代码】`Agent2API/core/routing.rs:629`（`plan_route`）、`core/upstream/rotate.rs:774`（`decision_json`）；【本仓】`crates/buddy-switch-gateway/src/pool/pick.rs` 目前只产出结果。

#### P0-4 尝试明细链（换号链可见）

> **11-30 复查：大幅缩水（约 80% 已实现）。** `error.rs:132-152` 已有
> `UpstreamAttempt { account, uid, status, reason }`；`relay.rs:1046` 有
> `let mut attempts: Vec<UpstreamAttempt>`，`:1096` 每次失败 `attempts.push(...)`；
> 注释（`relay.rs:1044`）写的是「本轮尝试轨迹（换号链路）。**每个失败出口都要带上它**」；
> `error.rs:434-444` 已把它写进 `error.attempts` 对外 JSON。
> **真实缺口只剩两点**：① 成功的请求不记链（`RequestMeta` 无此字段）；② 链不落进请求日志。
> ⇒ 建议并入 P0-3 同一次日志改造，**不要**当成从零新建。

- **问题**：一次请求经历 A→B→C 三次换号后，日志只剩最后一条，中间「试了谁、为什么失败」全丢。
- **建议**：在请求日志里增加**追加式 attempts 数组**（每次尝试：账号、provider、上游模型、开始/首字节/结束时间、状态、错误摘要），与现有「最终态」字段并存。
- **验收**：① `attempts` 条数恒等于实际尝试次数；② 单次请求零换号时数组长度为 1；③ 流式请求的尝试在流结束时补齐（不出现悬空项）。
- **风险提示**（来自它的教训）：它有两个出口各记一次（`note_attempt_started` / `finish_last_attempt`），**漏一处就出现悬空项**。实现时必须保证「开始」与「结束」成对写入，且用单测钉住。
- **证据**：【代码】`Agent2API/core/upstream/usage/attempt.rs:12`。

---

#### P0-5 「注定发不出去」的前置条件自查

> **11-30 复查：前提证伪，建议 drop。** `prepare_body` 返回 `PreparedBody` 而**非 `Result`**
> （`relay.rs:2357-2388`），底层 `prepare_outbound_body_report`（`outbound/mod.rs:90`）
> JSON 解析失败时也**原样返回**（`:104-118`）。准备阶段不存在失败路径，
> ⇒ 「构造期失败导致换号没机会跑」这个 bug 模式**在我们这里不成立**。
> 保留价值：`readiness.rs` 的三条判据（与账号无关 / 与请求无关 / 且稳定）可作为设计语言，
> 但**当前没有需要套用的实例**。真正该查的是「别的前置失败点」，若有再单独立项。

- **问题**：我们的 `prepare_body`（`routes/chat.rs:598`）在换号循环**之外**调用，产物 `prepared_body` 一路传给 `relay()`。**若某个平台在准备阶段失败，换号循环根本没机会跑**——用户看到的是「网关报错」，而同一份请求换到别的账号/平台本来是能答的。
- **它的教训**（【代码】`providers/readiness.rs:1-30`）：它踩过一模一样的坑——某平台需要本机 WebView 铸造的令牌，headless 部署下令牌池恒空，构造期直接 `return Err`，生产上留下的形状是 `attempts=1`、只有一家、状态 503。
- **建议**：**先自查，再决定要不要改**。
  1. 列出所有在选路循环之前会失败的本地前置条件（本机客户端在线、令牌铸造、证书可用、文件可读、端口可达…）。
  2. 逐条按它那三条判据分类：**与账号无关？与请求无关？且稳定？** 三条都成立 ⇒ 可以预判，应在选路阶段绕开（provider 级事实）；否则 ⇒ 应该允许换号。
  3. 对属于「可预判」的，加闸门；对属于「可换号」的，把准备移进循环内。
- **验收**：① 自查清单完整（每个前置条件都有分类结论）；② 可预判的条件不再产生 `attempts=1` 的 503；③ 可换号的条件在准备失败时确实尝试了下一个账号。
- **证据**：【代码】`Agent2API/core/providers/readiness.rs:1-30`；【本仓】`crates/buddy-switch-gateway/src/routes/chat.rs:598`、`routes/relay.rs:527-545`。

---

### P1 — 能力补齐（7 条）
#### P1-1 四阶段超时

> **11-30 复查：部分成立，缺口比原文小。** 流式 idle 超时**已经存在**：
> `relay.rs:301-311` `stream_idle_timeout()`，环境变量
> `BUDDY_SWITCH_STREAM_IDLE_TIMEOUT_SECS`，默认 60 秒，`0` 关闭——这正是 issue #208 的产物。
> 真正缺的是**非流式**的四阶段拆分（connect / headers / body）与 headers 超时。
> ⇒ 建议缩为「补 headers 超时 + 让非流式也能配」，流式部分**不要再做**。

- **问题**：**主网关**出站客户端只有一个 600 秒总超时（`state.rs:442`）。流式场景下「连不上」「等不到响应头」「流卡住」「非流式读不完」四种故障共用一把尺子。
  - 注意：Qoder / Trae 两条产品线**已经做对了**——`qoder/mod.rs:85` 明写「只设 `connect_timeout` 与 `read_timeout`，**不设总超时** —— SSE 对话的合法时长」。
  - ⇒ **这是主网关与两条产品线之间的不一致**，修它同时是「补齐能力」和「消除内部不一致」。
- **建议**：拆成四个可配旋钮：`connect` / `headers` / `stream_idle` / `body`。**注意**：`reqwest` 的 `read_timeout` 是后备上限，取值必须**不小于**「headers」与「stream_idle」中的大者，否则它会在你没意识到的地方成为天花板（它的注释把这条写得很清楚）。
- **验收**：① 四个超时各自可配、各有独立错误文案；② 默认值不改变今天的用户体验；③ `stream_idle` 与现有 WorkBuddy CN 的 issue #208 实现不冲突（或被它吸收）；④ 主网关与 Qoder / Trae 的超时纪律统一到同一套口径。
- **证据**：【代码】`Agent2API/server/config/types.rs:760-800`；【本仓】`crates/buddy-switch-gateway/src/state.rs:442`、`qoder/mod.rs:85`、`failover.rs:141-173`。

#### P1-2 粘性档位化

> **11-30 复查：✅ 成立，低风险。**
> `sticky.rs:52-60` `StickyTable::new(ttl_ms)`：**单档 TTL**，`ttl_ms <= 0` 回落 30 分钟。
> 没有 per-session / per-turn 的区分。与原文描述一致。
> 补充：该表已有摊销式 GC（`INITIAL_GC_THRESHOLD = 64`）与 `len_active` 修正
> （安全审计 P2-10 的产物），加档位不会破坏这些。
> ⇒ 保留，但它是「体验优化」，不该排在 P0-3/P1-3 之前。

- **问题**：粘性只有一档 TTL（默认 30 分钟）。「同一轮工具调用」与「同一长会话」对粘性的期望完全不同。
- **建议**：提供 `off / turn / session / auto` 四档，各带语义化 TTL。默认保持「auto ≈ 今天的 30 分钟」以免行为突变。
- **验收**：① 四档可配；② 默认档与今天行为等价；③ 粘性记录命中可在日志里看到（与 P0-3 合流）。
- **证据**：【代码】`Agent2API/server/config/types.rs:1187-1240`（`StickyMode::ttl_ms`：Auto 5min / Session 6h）。

#### P1-3 跨协议字段保真（`_wb_` 式暂存）

> **11-30 复查：从「待审计」升级为「已确证缺陷」，且优先级应升到 P0。**
>
> 【代码】铁证链：
> 1. `protocol/anthropic.rs:252-340` `to_upstream_request_impl` 的白名单只搬
>    `model / max_tokens / temperature / top_p / stop_sequences / stream / tools / tool_choice / messages / system`。
>    **`cache_control` 不在其中**（全仓 `grep cache_control` 在 `protocol/` 下 **0 命中**）。
> 2. `system` 字段经 `content_to_text`（`:14-33`）处理：**只挑 `type=="text"` 的块取 `text`**，
>    其余全部丢弃 ⇒ Anthropic 标准的 `system: [{type:"text", text, cache_control}]` 数组形式
>    **被压成一个字符串，所有缓存断点抹平**。
> 3. `tool_result.is_error` 同样丢失：`tool_result_to_text`（`:36-43`）只取文本内容。
> 4. **测试盲区**：`request_maps_system_tools_and_tool_choice`（`:1307`）只测
>    `"system": "be nice"` 这个**字符串形式**，从未测过数组形式 ⇒ 缺陷长期无人发现。
>
> **对照组的反证**：`/v1/responses` 做得对——`responses.rs:303-305` 明确
> 「Preserve the client-provided prefix-cache identity through protocol translation」，
> 并保留 `prompt_cache_key`；`:1291-1311` 还完整映射 `cached_tokens`。
> ⇒ **这是两条入口之间的不一致，不是「都没做」。**
>
> **影响面**：`docs/guides/GATEWAY-CLIENT-INTEGRATION.md:156` 写明 Claude Code、
> CodeBuddy、dsh 都走 `/v1/messages`。
>
> **⚠️ 11-30 二修：上面的「提到 P0」结论下得太快，需要收窄。**
> 深查后发现上游缓存是**前缀匹配式**：`outbound/mod.rs:187` 在出站时自动注入
> `prompt_cache_key`（由 uid + conversation_id 派生），上游靠「该键 + 稳定的消息前缀」
> 命中缓存，**不消费 Anthropic 的块级 `cache_control` 标记**。
> 而 `CACHE-HIT-RATE-PLAN.md` 的实测记录把真正的缓存风险指向**换号导致前缀冷启动**
> （「同一 API Key / 模型的请求频繁换上游账号，导致缓存前缀冷启动」），与块级断点无关。
> ⇒ **抹平块级边界对上游命中率的影响有限**；`is_error` 丢失才是实质语义问题（**已修**，见 §9.4）。
> **是否恢复块级断点语义**取决于上游是否消费该字段——**未取证，故不动**，记为待验证项。

- **问题**：Anthropic 的 `cache_control`（块级）、`tool_result.is_error`、reasoning `encrypted_content` 这类字段，经 OpenAI Chat 中转时如果丢掉，会静默降级（例如缓存断点失效）。
- **建议**：**先审计**我们的三条协议通路是否已在丢字段（用真实请求对比）；确认有丢失再引入「内部暂存字段 + 出站按前缀剥离」机制。
- **验收**：① 审计报告列出每条通路的字段保真矩阵；② 若实施，出站请求体不含任何 `_前缀` 残留（严格上游不会 400）；③ 缓存断点在跨协议链路上仍能命中。
- **证据**：【代码】`Agent2API/core/protocol/mod.rs:279-352`。

#### P1-4 客户端接管扩面 + 预览带行号

> **11-30 复查：部分成立，且顺带发现一处注释漂移（值得单独修）。**
>
> 槽位实际数量（比原文准）：`client_settings.rs:183-188` 的 `CLIENT_SLOTS` 有 **4** 个
> （`workbuddy-cn` / `workbuddy-global` / `trae-code-cn` / `trae-code-global`），
> `:233` 的 `HOOK_FILE_SLOTS` 另 **4** 个（`claude` / `codebuddy` / `trae-hooks-cn` / `trae-hooks-global`），
> 合计 **8** 个槽位。
> **但 `list_slots`（注释在 `:432`，函数在 `:436`）写的是「列出 6 个槽位」——与实际返回的 4 个不符。**
> ⇒ **这是一个真 bug（注释说谎），一行即可修，建议立即改。**
>
> 预览：现有 `preview` 全是**导入类**（`/api/import/preview`、`/api/backup/import/preview`、
> `/api/sessions/import/preview` 等），**没有客户端设置写入预览**。
> ⇒ 「预览带行号」是针对一个尚不存在的功能，属于扩面的一部分，不是改进。
> 扩面本身成立，但是**产品决策**（每加一个客户端都要端到端验证）。

- **问题**：我们 6 槽位；它 13 个客户端。且它的 `preview` 会返回 `changed` 行号，用户能在写入前看到「到底改了哪几行」。
- **建议**：① 把 `preview` 的响应从「整段 diff」增强为「带行号的变更清单」；② 按用户需求逐步扩客户端覆盖（**不要一次性铺 13 个**，每加一个都要有真实客户端端到端验证）。
- **验收**：① 预览能定位到行号；② 新增客户端的写入有备份 + 可还原 + 格式指纹保持（沿用现有 `client_settings` 纪律）。
- **证据**：【代码】`Agent2API/src-tauri/src/bridge.rs:457-470`、`desktop-tauri/ui/assets/agents/`。

#### P1-5 请求成本核算（美元）

> **11-30 复查：✅ 成立。**
> `logging.rs:103-110` 的 `credit: f64` 是**上游上报的积分**，注释明确：
> 「`0.0` = 上游没带 credit（不是「免费」，是「不知道」）—— 与 token 写 0 同一诚实口径」。
> 这个口径很好，但它**不是美元**。
> `pool/entry.rs:100` 的 `cost_per_1k` 是 EMA 学到的**积分单价**（用于选号成本分层），
> 也不是外部定价表。全仓无 `cost_usd` / 定价表 / 汇率。
> ⇒ 缺口成立。做的时候沿用现有诚实口径：**未定价必须显示「未定价 N 条」，不能算 0 元**。

- **问题**：用量页只有 token 与积分，没有「这次花了多少钱」。
- **建议**：加模型定价表（可手工维护 + 内置常见模型基准价）+ `cost_usd` 计算 + **`unpriced_requests` 单独计数**（诚实口径：没定价的请求不能算成 0 元）。补录定价后支持**历史回填**。
- **验收**：① 定价表可编辑、可导入；② 未定价的模型在报表里显示为「未定价 N 条」而不是 0；③ 回填后历史成本被重算。
- **证据**：【代码】`Agent2API/core/model_pricing/`（含 `cn_official_prices.json`、`peak.rs` 分时窗、`fx.rs` 汇率）、`db/schema_model_pricing.sql`。

---

#### P1-6 Key 配额的在途租约 + 防自锁不变量

> **11-30 复查：主体前提证伪（问题已修过，且修了两遍），只剩一条小护栏值得补。**
>
> 【代码】`key_usage.rs:200-215` 的文档直接写着：
> 「原先是 `used_for()` 判、`record_request()` 记 —— 两个独立调用之间没有锁，
> 并发请求会**同时读到旧值**、同时通过判定……**这里把「读 → 判 → 写」放在同一把锁内**」。
> 另有 `apikey.rs` `KeyActor::check_quota_and_count` 注明「★ **原子**」；
> `relay.rs:422-430` 记录「安全审计 P2-17：判定与记账必须是同一个原子操作……
> **只有这条主路径是手写的两步版**」——主路径也已修。
> ⇒ **「先查后放」是修之前的旧实现，不是现状。** 在途租约（`Drop` 释放）确实不如它优雅，
> 但原子读改写已经保证「恰好 limit 个请求通过」，**不需要重做**。
>
> **仍然成立的一小块**：`apikey.rs:808-823` 的 `delete` 要求「先吊销再删除」，
> 但**没有拦「删除最后一把启用中的 Key」**。这条成本极低，值得补。

- **问题**：我们的 Key 配额是「先查后放」——高并发下 N 个请求可能同时通过检查、一起超额。
- **建议**：
  1. 配额扣减用**在途租约**（`Drop` 时释放），请求开始占额、结束结算，从结构上消除并发超额。
  2. 补两条**防自锁不变量**（成本极低、价值极高）：
     - **最后一把启用中的 Key 不许删**（否则用户把自己锁在门外）。
     - **受限 Key 不得进入管理面**（避免「用受限 Key 打 /api」导致的权限混淆）。
- **验收**：① 并发 100 个请求打满配额时，实际消耗不超过上限；② 删最后一把 Key 时被拒并给出可操作提示；③ 受限 Key 访问 `/api/*` 被拒。
- **证据**：【代码】`Agent2API/core/key_usage.rs:513-600`（`KeyUsageLease` 的 `Drop`）、`keys_api.rs:196`、`http.rs:1299`；【本仓】`crates/buddy-switch-gateway/src/apikey.rs:335`（`ApiKeyRecord` 已有配额字段，但扣减路径需核对）。

---

#### P1-7 登录流程收敛成「任务表 + 两条通用链」

> **11-30 复查：部分成立——"重复"属实，但两套形态**本质不同**，强行统一可能得不偿失。**
> 实际只有 **2 套** OAuth，不是"每产品线一套"：
> `modules/oauth.rs`（WorkBuddy 扫码，已内建 `OAUTH_STATES` 统一状态表：`state/expires_at/done/result/error`）
> 与 `modules/qoder/oauth.rs`（Qoder **设备流 PKCE S256**）。
> Qoder 的模块注释（`:3-14`）说明了为什么**不能**用回调：官方回跳是自定义 scheme
> （`qoder-work-cn://`），本仓不注册系统协议、收不到回调 ⇒ 只能走设备流轮询。
> ⇒ 两者的"发起 + 查询"形状**天然不同**（回调 vs 轮询 + PKCE + 两区参数差异）。
> 「任务表 + 两条通用链」的抽象**方向是对的**，但真正的重复量远小于原文暗示；
> 建议 keep_reduced 为「先抽任务表（三态 + 取消 + 保留期）」，**不要**强行统一两条链。

- **问题**：我们现在每条产品线、每种登录方式（扫码 / 设备码 / 本机导入 / PAT）各有一套实现。加新平台时，登录是最容易重复造轮子的地方。
- **建议**：抽出统一的**登录任务**抽象：
  - **任务表**：每次登录一个任务，三态 `pending / done / error` + 取消 + 完成后短时保留（取任务时顺手做过期检查，**不起后台定时器**）。
  - **两条通用链**：回调型（等外部回调）/ 轮询型（按间隔查状态）。差异只在链的类型，不在产品线。
  - `start` 的纪律：**先问能力再问地址**——不支持该登录方式就直接拒，不去问一个给不了的 URL。
- **验收**：① 新增一种登录方式只需实现「发起 + 查询/回调」两个钩子；② 取消在 1 秒内生效；③ 完成的任务在保留期后自动不可查；④ 现在四种登录方式迁移后行为不变。
- **证据**：【代码】`Agent2API/core/login.rs:1-25`（任务表 + 两条链 + 托管）、`start_web_login` 的「先问能力」纪律。

---

### P2 — 体验与工程（8 条）

#### P2-1 界面国际化扩语言

> **11-30 复查：✅ 成立。**
> `src/locales/domains/` 下 `.zh.ts` / `.en.ts` **严格成对**（20+ 对，如
> `aggregate` / `backup` / `cache` / `clientSettings` / `qoderGateway` / `shell` …），
> 顶层 `zh.ts` / `en.ts` 各 import 一遍。`scripts/` 下**没有任何 i18n 缺键检测脚本**
> （对比：`check:api` / `check:scope` / `check:docker` 等门禁都已经有了）。
> ⇒ 缺口成立：「加一门语言 = 全量手工活 + 无缺键门禁」。
> 建议顺序照原文：**先补工具链（scan/build + `--check`），再谈加语言**。

- **问题**：仅中英。它是 6 语言；且我们的 `.zh.ts` ↔ `.en.ts` 是**手工一一对应**，加一门语言就是全量手工活。
- **建议**：分两步，**顺序不能反**：
  1. **先补工具链**：照它的 scan/build 两段式——`scan` 扫源码补 JSON 骨架（**只增不删、绝不改写已有译文**），`build` 生成运行时词典；`--check` 查孤儿键与占位符不一致；**空串 = 未翻译则跳过输出**（而不是把界面变白）；繁中用 opencc `cn→twp` + 术语表自动生成。
  2. **再按实际用户分布加语言**（建议繁中 → 日 → 韩）。
- **验收**：① 缺键门禁生效；② 新增语言不影响中英两版的键结构；③ 繁中是自动生成 + 术语表纠偏，不是人工翻一遍。
- **证据**：【代码】`Agent2API/desktop-tauri/i18n/{scan,build}.mjs`、`zh-hant-glossary.json`；【本仓】`src/locales/`。

#### P2-2 工具服务（搜索 / 视觉）的 MCP 暴露

> **11-30 复查：与产品定位冲突，建议 drop。**
> 网关里 `mcp__` 只出现在 `responses.rs` 的**透传命名空间测试**（客户端带来的工具名，
> 我们原样转发）；`core/connector.rs` 处理的是**客户端 `mcpServers` 配置的跨账号合并**，
> 不是服务端。⇒ 我们**没有任何 MCP 服务端能力**，这是事实。
>
> 但「网关自己提供工具服务」是**产品决策**，不是能力补齐：我们的定位是「原样转发」，
> 自建搜索/视觉会引入「替用户改请求」的语义风险（与 §5 否决出站脱敏同理）。
> ⇒ 若将来要做，也必须先回答「为什么用户不直接用官方 MCP 服务」。

- **问题**：网关只转发模型请求，没有「附加值工具」。
- **建议**：**先做能力评估再动手**。若做，按它的方式：**同一份上游配置，同时暴露为 Skill（打包）与 MCP（Streamable HTTP）**，鉴权复用网关 Key，视觉走内部 Key 打自己的网关以复用管线。
- **验收**：① MCP 端点用网关 Key 鉴权；② 视觉服务的请求出现在网关自己的日志与报表里；③ 关闭时端点不存在。
- **证据**：【代码】`Agent2API/core/tool_services/`、`api/tool_runtime.rs:1-20`。

#### P2-3 日志侧脱敏检测器清单

> **11-30 复查：成立，但原文高估了缺口——写盘前遮罩已经有了。**
> `runtime_log.rs:238-242`：`redact = redact_bearer + redact_secret_params + redact_jwt`
> （三件套）。`logging.rs:50` 写盘前**确实调用了** `redact`。
> ⇒ 「写盘路径强制 mask」这一条**已实现**，不是缺口。
>
> 真实缺口只有一项：**没有 PII 检测器**（Luhn / 身份证校验位 / 银行卡 / IBAN 之类）。
> 建议缩为「补检测器清单与单测样本」，**不要**重做两层结构。

- **问题**：我们日志脱敏是「按已知模式替换」，没有 PII 检测器。
- **建议**：**只借鉴它的检测器清单与两层结构**，用在**写盘前的日志脱敏**上。**不抄它的出站脱敏**（理由见 §3.11）。
  - 它值得抄的两点：① **写盘路径强制 mask，无视 warn/block 策略**——日志与调试报文落盘一律遮罩，这条正是我们「写盘前脱敏」最该有的一道硬约束；② **guards 层**（Luhn / IBAN / 身份证校验位 / 上下文 / 相邻边界）+ 重叠区间合并，比纯正则大幅降误报；③ 用 `markers / fold` **先做廉价预筛再跑正则**，控制热路径成本。
- **验收**：① 新增检测器有单测样本；② 脱敏后日志仍可用于排障（路径、错误码不被抹掉）。
- **证据**：【代码】`Agent2API/core/privacy/detectors/guards.rs`、`rules.rs`。

#### P2-4 「产物同源」门禁思路

> **11-30 复查：✅ 成立，三道具名闸都还没有。**
> `.gitignore:11` 确实忽略 `dist`；`scripts/` 下**没有**任何校验 `dist/index.html`
> 存在性/时序的脚本，也**没有**校验 `docs/README.md` 索引完整性的脚本。
> 现有门禁（`check:api` / `check:scope` / `check:docker` / `check:store-selectors` /
> `check:hooks` / `check:npm-platforms` / `check:agent-sources` / `check:pages-base` /
> `check:proto`）覆盖的是别的东西，**不包含**这三道。
> ⇒ 缺口成立。注意：本仓门禁已经很密，新增闸要**先证明不会被静默跳过**
> （否则就是本仓最忌讳的「假护栏」）。

- **问题**：我们的 `dist/` 是 gitignore 的，Docker / 服务端靠 `rust-embed` 在**编译期**嵌入 `dist/`。**顺序错了会静默 404**（README 已警告「前端产物在编译期被服务端嵌入，所以顺序不能反」）。另外 `docs/README.md` 的表格与文件、原型与实现的一致性，仍靠人工维护。
- **它的做法**（【代码】`.github/workflows/frontend-artifacts.yml` + `.githooks/pre-commit:82-84`）：
  - 前端产物**入库**；pre-commit 检测到暂存区含前端源码就**自动重建产物并 `git add`**；
  - CI 再独立重建一次，判据是**逐字节可复现**（`git status --porcelain` 必须为空）。
  - 它为此还解决了一个真问题：两个 PR 各自重建产物必然撞车，**取任何一边都会静默回退另一边的 UI 改动**（它有一次靠人工核对 token 集合才判出来）。
- **建议**：**不照搬「产物入库」**（我们的 `rust-embed` 模型不同）。改为把同类思路用于我们真正会漂移的地方：
  1. **构建顺序闸**：服务端构建前校验 `dist/index.html` 存在且 mtime 新于 `src/` 最后修改——把 README 那句警告变成机器判定。
  2. **文档索引闸**：`docs/README.md` 表格里引用的路径必须全部存在，且 `docs/**/*.md` 必须都被索引覆盖。
  3. **原型/实现一致性**：`check:scope` 已读原型文件，可再扩展为「原型声明的能力 = 实现里注册的能力」。
- **验收**：① 三道具名闸都能在 CI 跑；② 失败时输出差异清单 + 最可能原因（照它那种「按频率排的原因列表」，比单纯报错有用得多）。
- **证据**：【代码】`Agent2API/.github/workflows/frontend-artifacts.yml:1-40`、`.githooks/pre-commit:82-84`；【本仓】`README.md` 的构建顺序说明、`scripts/check-scope-registry.cjs`。

#### P2-5 双通道桥接的契约测试（**比它做得更好**）

> **11-30 复查：前提证伪，我们早就做了，而且做得比原文描述的完整。**
> `scripts/check-api-contract.cjs`（41 KB，2026-10-23 建立，`package.json:12`
> `check:api`，且 `build` 脚本里**强制执行**）。其头部注释列出的校验项：
> ① `api.ts` 的 `call("<cmd>")` 命令名；② `ROUTES` 表的键名与 `{method, path}`；
> ③ `crates/buddy-switch-server/src/api.rs` 的路由表（**跨语言**）；
> ④ `src-tauri/src/lib.rs` 的 `invoke_handler` 登记名；⑤ `screenshot-demo.ts` 的分支覆盖；
> ⑥ `commands.rs` 里「单 `Value` 参数」命令的**参数名**。
> 它甚至记录了真实踩坑：`trae_switch_account` 平铺传参报 `missing required key options`
> ——「浏览器里好用、桌面端点不动」。
>
> **真实剩余缺口只有一个**：`webui POST body` 形状。而脚本自己**明确说明为何不做**：
> 「后端对二者都接受（`body.get("config").unwrap_or(&body)`），且 body 形状在源码里
> 没有机器可读的声明，无法用稳健的静态规则校验——强行用脆弱正则只会降低整条护栏的可信度」。
> ⇒ **这是一次有意识的取舍，不是遗漏。** 建议 drop，不要重造。

- **问题**：我们前端是 `api.ts` 双通道（Tauri command / HTTP）。**这两条通道的方法集合与参数形状没有任何机器校验**——新增一个命令只改一边，另一条形态就是 404 或静默失败。
- **它的现状**：同样的问题更严重——两份 `window.workbuddyDesktop` 实现靠**注释**说「方法一一对应」，无任何契约测试。
- **建议**：写一个契约测试，从两侧提取命令清单与参数形状并比对：① 名称集合完全一致；② 参数/返回形状可序列化兼容。
- **验收**：① 只在一侧加命令时测试失败；② 改参数名/类型时测试失败；③ 测试本身不依赖真实运行客户端（静态提取即可）。
- **证据**：【代码】`Agent2API/src-tauri/src/bridge.rs:152` vs `server/src/web_shim.rs:1722`（它没做这件事）；【本仓】`src/lib/api.ts`。

#### P2-6 凭证刷新的「单飞」原语

> **11-30 复查：事实成立但价值被原文严重夸大，建议降级。**
> `refresh.rs:59` 确实无并发去重 ✅。**但调用路径决定价值**：
> `grep` 全部调用者是 `credits.rs`（积分查询）、`config.rs:1388`（后台保活）、
> `api.rs:3679`（管理命令）、`src-tauri/commands.rs:2514`（手动刷新）
> —— **网关热路径一次都不调用它**（`gateway/src` 里只有一处注释提及）。
>
> 原文说「同一账号在多个并发请求里同时撞 401 时，会各自发起一次刷新」
> **是错的**：网关 401 走的是**换号**，从不刷新凭证
> （这恰好是 P2-8 里 `RefreshThenSwitch` 缺失的另一面）。
> ⇒ 重复刷新只会发生在「用户连点刷新按钮」或「后台保活与积分查询撞车」这类**低频**场景。
> 单飞仍是对的工程实践，但**优先级远低于原文暗示**。建议 defer 或并入 P2-8。

- **问题**：我们的 `refresh_account_token`（`crates/buddy-switch-core/src/modules/refresh.rs:59`）**没有并发去重**。同一账号在多个并发请求里同时撞 401 时，会各自发起一次刷新。
- **它的做法**（【代码】`providers/refresh_flight.rs:1-35`）——它为此踩过两个**必须一起关掉**的坑：
  1. **旧结果不能留在表里当缓存**：旧实现把刚落地的结果写回进程级表并长期保留 ⇒ `force = true`（401 后的强制刷新）会命中旧记录，拿回**同一个被拒的坏 token**，「刷新后重试」退化成「用同一个坏 token 再打一次」。它的修法是**没有 Done 槽**——结果只经 `Arc<Flight>` 交给已加入本轮 flight 的等待者，表项在轮次结束时移除。
  2. **取消必须释放占位并唤醒等待者**：leader 的 future 被 drop（客户端断开 / 超时）时，旧实现的占位**永久留在表里** ⇒ 后续请求全部走进等待循环，直到超时拿到 409，且**再也刷不了**。修法是 leader 持 RAII 守卫，`Drop` 时移除表项并唤醒等待者（等待者拿到「已取消」可重试）。
  - 另外三条锁纪律：**不在 await 点持有 `std::sync::MutexGuard`**（否则 future 不是 `Send`，且会真死锁）；**订阅先于返回**（避免丢唤醒窗口）；**先移除表项、再写结果/发信号**。
- **建议**：实现一个等价的单飞原语（去重 + RAII 释放 + 无 Done 槽）。**我们已经有 `RiskStore` 的并发上限（`max_in_flight_*`），但那是限流不是去重**——两者解决不同问题。
- **验收**：① 10 个并发请求同时撞 401 时，只发 1 次刷新请求；② 刷新失败不会被缓存成后续请求的结论；③ leader 被取消时，等待者能在 1 秒内拿到「可重试」而不是等满超时。
- **证据**：【代码】`Agent2API/core/providers/refresh_flight.rs:1-35`；【本仓】`crates/buddy-switch-core/src/modules/refresh.rs:59`。

#### P2-7 账号优先级的唯一性纪律

> **11-30 复查：前提证伪——我们没有「优先级」这个概念。**
> 全仓 `grep -rn "priority"` 在 Rust 源码里**只命中 5 个测试函数名**，没有任何
> `priority` 字段存在于账号模型或池条目中。
>
> 真实的选择顺序机制是 `PickMode` 四档（`pool/pick.rs:85-115`）：
> `Weighted`（默认，六因子加权 → 成本分层 → Top-N 短名单 → 加权抽签）、
> `MaxCredits`、`Random`、`Sequential`。
> 其中 `Sequential`（issue #102）的注释详细论证了「为什么不是 round-robin」——
> 因为轮流会让上游前缀缓存命中率归零，所以设计成「粘住最近使用的那个号」。
>
> ⇒ **「同级优先级并列会让语义失效」这个风险在我们这里不存在**（没有人工序号）。
> 它的 `renumber_consecutively` 迁移、409 冲突拒绝都不适用。
> **建议 drop。** 若要留一句价值：`Sequential` 依赖 `used_seq`（选号序号，非墙钟）
> 这一点设计得很好，已实现。

- **问题**：如果我们的优先级允许并列，「同级」语义会失效——退化成**永远只取加入最早的那个**，其余账号形同虚设。
- **它的做法**（【代码】`account_store/priority.rs:1-20`）：
  - **严格主备序号，必须唯一**。写入侧遇到冲突一律 **409 拒绝**，由用户显式选一个空闲值。
  - **校验范围含已禁用账号**——否则禁用期间让出号段，重新启用就会撞车。
  - 启动时对既有数据做一次性**去重迁移**（`renumber_consecutively`），保住原有选路顺序。
- **建议**：核对我们是否允许并列；若允许，补写入侧冲突拒绝 + 禁用账号也占号段。
- **验收**：① 设重复优先级被拒；② 禁用账号的号段不被他人占用；③ 去重迁移不改变原有选路顺序。
- **证据**：【代码】`Agent2API/core/account_store/priority.rs:1-20`。

#### P2-8 错误策略的「四维模型」（只抄思维，不抄实现）

> **11-30 复查：成立，且其中一条**从「建议」升级为「确证缺口」**。**
> 已确认：`grep` 全部 `gateway/src` **没有任何一处调用 `refresh_account_token`**
> （只有 `pool/mod.rs:1495` 一句注释提及）。⇒ **网关遇到 401/`SessionDead` 只会换号，
> 从不尝试刷新凭证**（`error.rs:256`、`failover.rs:76`、`model_fallback.rs:419`
> 都把 `SessionDead` 直接归类为"不降级、换号"）。
>
> 这意味着 `ErrorAction::RefreshThenSwitch` 的缺失是**真实的**：
> 一个只是 access_token 过期的账号会被判死、白白消耗一个换号名额，
> 而它其实刷新一次就能继续用。**这是本条唯一值得马上做的部分。**
> 其余部分（整张可配策略表）仍然建议**只作为设计语言**，不必实现。

- **问题**：我们的错误处置写在代码分支里（`error.rs` + 各路由的 `match`）。加新平台/新错误码时改代码；策略不可配、不可见。
- **它的做法**（【代码】`config/error_policy_types.rs:19-40`）：四维正交表。
  ```
  ErrorKind（哪类错误）× ErrorAction（做什么）× CooldownMode（怎么罚）× CooldownScope（罚多宽）
  ```
  5 种动作：换号 / 重试后换号 / **刷新凭证后换号** / 换家 / 直接返回错误。
  5 种惩罚：用上游给的时刻 / 固定时长 / **指数退避** / 只降权不封禁 / 不罚。
  4 种作用域：自动 / 模型级 / 账号级 / 家级。
- **建议**：**不必抄它的完整实现**（策略表 + 规则来源 + 插件三层叠起来理解成本不低）。只把「四维」作为设计语言：
  1. 先把现有硬编码的处置**列成一张表**（哪类错误 → 现在实际做什么），写进 `DECISIONS.md` 或新规格文档；
  2. 若这张表里出现「同一类错误在不同平台处置不同」，那才是抽成可配的时机；
  3. **至少要借鉴 `RefreshThenSwitch` 这个动作**——401 类错误「先刷新凭证再换号」比「直接换号」多保住一个账号。
- **验收**：① 现有处置被完整列出（无遗漏）；② 新增平台时能对照这张表复用而非重新发明；③ 若实施可配，默认值必须与今天行为逐字一致。
- **证据**：【代码】`Agent2API/config/error_policy_types.rs:19-40`、`core/upstream/error_policy.rs:1-50`；【本仓】`crates/buddy-switch-gateway/src/error.rs`、`protocol/error_sniffer.rs`。

---

## 5. 明确不建议借鉴的 3 条（否决）

| 项 | 为什么否决 |
|:--|:--|
| **出站隐私脱敏（双向还原）** | 把占位符发给上游模型，还原不完整会让用户得到错误答案；这项能力**改变的是语义而不是体验**，且它自己都未用真实账号验证。我们的定位是「原样转发」，不该替用户改写请求内容。只取其检测器清单用于日志（见 P2-3）。 |
| **截断自动续写（`continuation.rs`）** | 会把同一份对话重新选号发到另一个账号，与我们「多 Agent 会话身份隔离」直接冲突；我们 `failover.rs` 已选「显式可重试错误 + 客户端整步重跑」，这个判断更正确。 |
| **75 方法的 `ProviderAdapter` trait** | 它自己被迫用「子进程插件 + WASM」才没被拖死，且 32 个实现最终全部搬出主进程。我们的 `ProductSpec`（5 字段声明表）在「平台 × 区域」这个域上更合适。若要接自定义 OpenAI 兼容上游，应做 5–8 方法轻量 trait。 |

另有两项**暂缓**（不是否决，是需要独立评估）：

- **SQLite 化**（§3.7）：单用户本机场景收益有限，迁移成本高。若做，建议先只迁「用量/报表」这类高频聚合数据，账号与配置维持 JSON。
- **云同步**（WebDAV / S3）：它做得很完整（传输抽象 + 全局锁 + 独立密钥文件），但我们的 P7 已有本地备份恢复；云同步会引入「凭据上传到第三方存储」的新风险面，需要先明确威胁模型。

> **另外，它有一块明确落后于我们：前端零测试。** 它的前端没有任何 vitest / jsdom / playwright，`tsc --noEmit` 是唯一关卡；而我们有 JSDOM 行为校验（112 条断言）+ CDP 联动校验（34 条）+ vitest。**这块不要羡慕它。** 它的 `ui/sw.js` 甚至构建出来却**从未注册**（注释指向的文件不存在），是典型的「设计先于实现留下的死代码」——这正是我们原型套件能拦住的问题。

---

## 6. 排期建议

> **⚠️ 11-30 复查后本节已过时，请直接看 §9.2。** 下表保留 11-28 原判断作为历史。
> 主要变化：P0-5 应删、P1-3 应提前到第 1 位、P2-5/P2-7 应删、P1-6 只剩一小条。

| 档位 | 条目 | 建议期次 |
|:--|:--|:--|
| **P0** | P0-1 管理面认证、P0-2 凭据加密 | 下一个 P 期（安全专项，二者可同批） |
| **P0** | P0-3 路由可解释、P0-4 尝试链 | 网关专项（可并行） |
| **P0** | ~~P0-5 前置条件自查~~ | ~~网关专项~~ ⇒ **复查后删除** |
| **P1** | P1-1 四阶段超时、P1-2 粘性档位、P1-6 Key 配额租约、P1-7 登录任务表 | 网关专项续 |
| **P1** | P1-3 协议保真审计、P1-4 客户端扩面、P1-5 成本核算 | 按需 |
| **P2** | P2-1 国际化、P2-2 工具服务、P2-3 日志检测器、P2-4 产物门禁、P2-5 桥接契约 | 待拍板 |
| **P2** | P2-6 刷新单飞、P2-7 优先级唯一性、P2-8 错误策略四维模型 | 随手可做 / 待拍板 |

**建议的落地顺序**（考虑依赖；**11-30 复查后见 §9.2**）：

```
P1-3（cache_control 丢失 —— 已确证缺陷，提到最前）
   ↓
P0-1 / P0-2（安全，可同批）
   ↓
P0-3 / P0-4（网关可观测性，可同批）
   ↓
P1-1（只补 headers）/ P1-2（超时与粘性，依赖 P0-3 的日志口径）
   ↓
P1-5（成本）/ P2-4（产物门禁）/ P2-3（PII 检测器）
   ↓
P2-8 摘取（401 先刷新）/ P1-6 残留（最后一把 Key）
```

**立即可做、零风险的三条**：
- **P0-3、P0-4**——只加观测、不改算法。**（11-30 复查：仍成立，且是最该先做的。）**
- ~~P0-5~~——**复查后取消**：`prepare_body` 不会失败，无同构 bug。

**成本最低、收益最直接的两条**：
- ~~P2-7（优先级唯一性）~~——**复查后取消**：我们没有 `priority` 字段。
- ~~P2-6（刷新单飞）~~——**复查后降级**：网关 401 不刷新，只在低频路径上。
- **⇒ 复查后真正的「最低成本」是**：`list_slots` 注释修正（一行）、
  「最后一把 Key 不许删」（一个校验分支）、401 先刷新再换号（一个分支）。

---

## 7. 与 `P13-REFERENCE-PARITY.md` 的关系

本文与 P13 **不冲突、不重复**：

- **P13** 对齐的是 `changexbc/workbuddy-switch`（**同产品的兄弟实现**），口径是「它有什么我们缺什么」，以移植功能为主。
- **本文** 对齐的是 `aimod-cc/Agent2API`（**不同产品、同类运营面**），口径是「它的运营设计有哪些能搬、哪些不能搬」，以借鉴设计与工程纪律为主。

若 P13 的某些条目与本文重合（例如客户端接管扩面），**以 P13 的既有编号为准**，本文只补充 Agent2API 的额外证据。

---

## 8. 附：本次未取证 / 待补的部分

| 项 | 状态 |
|:--|:--|
| Agent2API 的账号级代理池轮换算法（`core/proxy_pool/`、`proxy_rotate.rs`） | **未读**，只确认存在。若 P0 之后要做「按账号固定出口」，需要补读 |
| Agent2API 的 `captcha_pool`（验证码池）具体机制 | **未读**。与 P0-1 的人机验证相关，但优先级低 |
| Agent2API 的 6 语言文案组织细节 | **部分读**（目录结构 + 构建脚本），未逐语言核对 |
| Agent2API 的 13 个 Agent 客户端各自的配置文件格式 | **未逐个读**。P1-4 若要扩面，需按客户端单独取证 |
| 本仓 `protocol/responses.rs` 是否已在跨协议链路丢字段 | **✅ 11-30 已实测**：`responses.rs:303-305` 保留 `prompt_cache_key`，**:1291-1311 完整映射 `cached_tokens`** ⇒ 这条通路没丢。**丢字段的是 `/v1/messages`**（见 P1-3 复查） |
| 本仓在选路循环之前会失败的全部本地前置条件 | **✅ 11-30 已核**：`prepare_body` **返回 `PreparedBody` 而非 `Result`**，无失败路径 ⇒ P0-5 前提不成立 |
| 本仓账号优先级是否允许并列 | **✅ 11-30 已核**：**没有 `priority` 字段**；选号靠 `PickMode` 四档 ⇒ P2-7 前提不成立 |
| Agent2API 的 `core/upstream/continuation.rs` 的相似度算法细节 | **未读**（该模块已判定不借鉴，无需再读） |

> **第二批补充调研（2026-11-28 下午）新增取证**：`error_policy_types.rs` 四维模型、`readiness.rs` 本地就绪闸门、`refresh_flight.rs` 单飞原语、`priority.rs` 优先级唯一性、`catalog_refresh.rs` / `catalog_cache.rs` 目录刷新与持久化缓存。这五块均已读到源码并带行号，不再是「未取证」。

---

## 9. ⚠️ 2026-11-30 逐条复查：20 条需求还剩几条该做

> **为什么要复查**：§4 那 20 条是**从外部项目导出的**，写的时候只对照了我们的架构描述，
> 没有逐条回代码验前提。今天把每条最核心的可证伪断言都拉出来，回当前代码核了一遍。
> **结果有一半以上需要修正**——这不是原文写错了方向，而是「外部项目有 X ⇒ 我们也该有 X」
> 这种推演，**必须接地到本仓现状**才会变成可执行需求。

### 9.1 总表

| 编号 | 需求 | 复查结论 | 真实缺口 / 处理 |
|:--|:--|:--|:--|
| **P0-1** | 管理面身份认证 | ✅ **完全成立** | 维持最高优先；补充威胁模型（默认 403，风险在显式开远程） |
| **P0-2** | 凭据静态加密 | ✅ **完全成立** | 注意 `at_rest.rs` 是**解上游信封**，别误认为已在保护自己 |
| **P0-3** | 路由决策可解释化 | ✅ **完全成立** | `pick() -> Option<String>`，决策依据算完就丢；零回归 |
| **P0-4** | 尝试明细链 | 🟡 **缩水 ~80%** | `UpstreamAttempt` + `attempts` 链已存在；只缺「成功也记 + 进日志」 |
| **P0-5** | 前置条件自查 | ❌ **前提证伪** | `prepare_body` 无失败路径；同构 bug 不存在 ⇒ **drop** |
| **P1-1** | 四阶段超时 | 🟡 **部分成立** | 流式 idle 已有（issue #208）；只缺 headers + 非流式拆分 |
| **P1-2** | 粘性档位化 | ✅ **成立（低风险）** | 单档 TTL 属实；可延后 |
| **P1-3** | 跨协议字段保真 | 🟡 **部分成立（`is_error` 已修）** | `tool_result.is_error` 丢失**已修**（§9.4）；`cache_control` 因上游是前缀匹配式缓存，影响有限、待取证 |
| **P1-4** | 客户端接管扩面 | 🟡 **部分成立 + 发现 bug** | 实为 8 槽位（非 6）；`list_slots` 注释写「6 个」**是错的** |
| **P1-5** | 美元成本核算 | ✅ **完全成立** | 只有积分（`credit`）与 EMA 积分单价，无定价表 |
| **P1-6** | Key 配额租约 | ❌ **前提证伪** | 原子读改写**已实现并修过两遍**（P2-17）；只剩「最后一把 Key 不许删」 |
| **P1-7** | 登录任务表 | 🟡 **部分成立** | 只有 2 套 OAuth 且形态本质不同；建议只抽任务表 |
| **P2-1** | 国际化扩语言 | ✅ **成立** | 20+ 对 `.zh/.en` 手工对应，无缺键门禁 |
| **P2-2** | 工具服务 MCP | ❌ **定位冲突** | 无 MCP 服务端属实，但「网关自建工具」与「原样转发」定位冲突 ⇒ **drop** |
| **P2-3** | 日志脱敏检测器 | 🟡 **缩水** | 写盘前遮罩**已有**（`logging.rs:50`）；只缺 PII 检测器 |
| **P2-4** | 产物同源门禁 | ✅ **成立** | `dist` gitignore、无构建顺序闸、无文档索引闸 |
| **P2-5** | 双通道契约测试 | ❌ **前提证伪** | `check-api-contract.cjs`（41KB）**已存在且很强** ⇒ **drop** |
| **P2-6** | 刷新单飞 | 🟡 **价值被夸大** | 无去重属实，但**网关热路径不调它**；低频场景，defer |
| **P2-7** | 优先级唯一性 | ❌ **前提证伪** | **没有 `priority` 字段**，选号靠 `PickMode` ⇒ **drop** |
| **P2-8** | 错误策略四维模型 | 🟡 **部分成立，一条升级** | 整张策略表不必抄；但 **`RefreshThenSwitch` 确证缺失**（网关 401 从不刷新） |

**统计**：✅ 完全成立 **7** 条（P0-1/2/3、P1-2/5、P2-1/4）· 🟡 缩水或部分 **8** 条 · ❌ 建议 drop **5** 条（P0-5、P1-6 主体、P2-2、P2-5、P2-7）
（P1-3 从「🔴 升级」调整为 🟡：复查二修后确认 `cache_control` 对上游前缀缓存影响有限，
其中 `is_error` 已修；**已施行 3 条**见 §9.4。）

### 9.2 复查后真正该排期的清单（按「收益 ÷ 成本」重排）

| 序 | 事项 | 原编号 | 为什么排这里 | 成本 |
|:--:|:--|:--|:--|:--|
| ~~1~~ | ~~`/v1/messages` 保住 `cache_control` + `is_error`~~ | P1-3 | **`is_error` 已修**（§9.4）；`cache_control` 经查对上游前缀缓存影响有限，待取证 | 中 |
| 2 | **凭据静态加密** | P0-2 | 安全底线；明文 token 落盘 + Docker 卷 + 备份三处暴露 | 中 |
| 3 | **管理面身份认证** | P0-1 | 安全底线；威胁面已精确（显式开远程时） | 大 |
| 4 | ~~路由决策可解释 + 尝试链进日志~~ | P0-3 + P0-4 | **已完成**（§9.4：`attempts` + `selectionReason` 进日志，三条入口 + 前端类型同步） | 小-中 |
| ~~5~~ | ~~401 先刷新再换号~~ | P2-8 摘取 | **已完成**（§9.4：拿到新 token 才重试，每 uid 一次机会） | 小 |
| ~~6~~ | ~~`list_slots` 注释漂移修正~~ | P1-4 附带 | **已完成**（§9.4） | 极小 |
| ~~7~~ | ~~补 headers 超时~~ | P1-1 缩水 | **已完成**（§9.4：改 connect+read 分档，去掉总超时） | 小 |
| ~~8~~ | ~~最后一把 Key 不许删~~ | P1-6 残留 | **已完成**（§9.4，含双通道） | 极小 |
| 9 | 美元成本核算 | P1-5 | 有价值但非紧迫 | 中 |
| 10 | 粘性档位 | P1-2 | 体验优化 | 小 |
| 11 | 产物同源三闸 | P2-4 | 工程护栏 | 小-中 |
| 12 | PII 检测器 | P2-3 | 补缺 | 小 |

**明确不做**：P0-5、P2-2、P2-5、P2-7（前提证伪或定位冲突）。
**推迟**：P1-4 扩面、P1-7 登录收敛、P2-1 国际化、P2-6 单飞。

### 9.3 这次复查本身暴露的三个教训
1. **「它有什么」≠「我们缺什么」。** P2-5 最典型：原文断言"没有任何机器校验"，而
   `check-api-contract.cjs` 已经存在一年、41KB、还在 build 链里。**外部调研不能替代理代码核查。**
2. **「曾经的问题」会被当成「现在的问题」。** P1-6 描述的"先查后放"是我们**修之前**的实现，
   代码注释里就写着改名与理由。**读注释的「改造前」段落，是在读历史，不是读现状。**
3. **注释本身也会漂移。** P1-4 顺带查出的「6 个槽位 vs 实际 4 个」说明：
   **本仓最强的资产（注释详尽）也有失效方式**，且失效时比没有注释更危险。

### 9.4 已施行（2026-11-30）

复查当天做完**六项**，均带单测：

| 事项 | 改动 | 验证 |
|:--|:--|:--|
| **`tool_result.is_error` 留痕** | `protocol/anthropic.rs`：`is_error == true` 时给 content 加 `[tool_error]` 前缀；`false`/缺省**逐字不变** | 新增 2 条测试（阳性 + 阴性对照），`protocol::anthropic` 32 条全绿 |
| **`list_slots` 注释漂移** | `client_settings.rs`：改为自解释（指向 `CLIENT_SLOTS` / `HOOK_FILE_SLOTS`），**不再写死数字**以免再漂移 | `client_settings` 22 条全绿 |
| **吊销最后一把 Key 的防自锁** | 四个 KeyStore 各加 `would_lock_out()`；**刻意不放进 `revoke()`**（库层原语须无条件可用），改在管理面命令层拦：`server/api.rs` 四个 revoke handler + `src-tauri` 四个 Tauri 命令 | 新增 1 条测试；`apikey` 69 条全绿；`npm run check:api` 通过 |
| **401 先刷新凭证再换号** | `routes/relay.rs`：`SessionDead` 时先 `refresh_account_token_for`；**拿到不同 token 才重试同一账号**，每个 uid 只给一次机会（`refreshed_uids`）。刷新失败照旧走冷却/三振 | 新增 5 条测试（`refresh_outcome` 的换新/未变/需重登/暂时性/缺 token） |
| **换号链进请求日志** | `RequestMeta` 新增 `attempts` + `selectionReason`；`RelayOutcome::Ok` 带出；chat/messages/responses 三条入口写入；前端 `GatewayLogEntry` 同步 | 新增 2 条测试；`logging` 11 条全绿；`tsc --noEmit` 通过 |
| **分阶段超时** | `state.rs`：去掉 600s 总超时，改 `connect_timeout(10s)` + `read_timeout(300s)` + `pool_max_idle_per_host(20)`，与 Qoder/Trae 同口径 | 全仓 `cargo check` 通过 |

> **401 刷新为什么值得做**：`SessionDead` 走 `note_session_dead`（`pool/entry.rs:785`），
> 累计到阈值就 `disable()` —— 账号**永久禁用**，只能人工恢复（`pool/mod.rs:1480-1500`
> 记录了 issue #26「界面找不到出口」）。不刷新直接换号，等于把「一个过期的 token」
> 升级成「一个被禁用的账号」。
>
> 全仓 `cargo check --workspace --all-targets` 通过；`buddy-switch-gateway` **920 条测试全绿**。
> **`cache_control` 未修**：上游（WorkBuddy/Trae）是**前缀匹配式**缓存，靠 `prompt_cache_key`
> 与「出站消息前缀稳定」命中，而 `outbound/mod.rs:187` 已注入该键 ⇒ 抹平块级边界对上游
> 命中率影响有限。真正的缓存风险在**换号导致前缀冷启动**（`CACHE-HIT-RATE-PLAN.md` 有实测记录），
> 与 `cache_control` 无关。是否保留块级断点语义，需先确认上游是否消费该字段——**未取证，故不动**。

---

## 10. 一句话交接

> **该抄的是它的「运营面」——管理面认证、凭据加密、可解释的路由、尝试链、四阶段超时、成本核算，
> 以及它对「注定失败要预判、失败要能换号、并发要单飞」这三条纪律的具体做法。
> 不该抄的是它的「产品假设」——集中式多租户、改写用户请求内容、无限扩 provider、75 方法 trait。
> 我们自己已经比想象中强的四块（Responses 会话隔离、持久化风控、冷却/熔断正交、测试密度）要在文档里说清楚，不要因为一次外部调研就自我否定。**
