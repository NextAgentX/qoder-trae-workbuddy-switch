# 外部参考：四个 dsh-connect 插件仓库的对照与可优化点

> **状态：只读历史（不再更新）** —— 外部项目的一次性调研 + 由其导出的可优化点清单。
> 现行文档看 [`docs/README.md`](../../README.md)（文档地图）。
> 调研日期：**2026-11-30** ｜ 对象（均 MIT）：
> [`eghrhegpe/dsh-connect-sensenova-token-plan`](https://github.com/eghrhegpe/dsh-connect-sensenova-token-plan)、
> [`dingminhua/dsh-connect-trae`](https://github.com/dingminhua/dsh-connect-trae)、
> [`diudiu62/dsh-connect-loomy`](https://github.com/diudiu62/dsh-connect-loomy)、
> [`Wahwayhale/dsh-connect-doubao`](https://github.com/Wahwayhale/dsh-connect-doubao)。
> 克隆位置：`D:\_03_WorkBuddy\_refs\`（仓库外，不污染本仓）。
> 目的：判断这四个项目对本仓 **Buddy Switch** 有什么可借鉴的，并按功能域列出可优化点。
> 结论口径：**「账号治理与上游风控应对可搬，产品定位与协议层不可搬」**——它们是 DSH 的单上游插件，
> 我们是本机多平台工作台 + 六条通道的额度网关；账号池、风控、错误处置同构，产品形态不同。

---

## 0. 结论先行

**一分钟速览**：

| 你关心什么 | 看这里 |
|:--|:--|
| 最该先做什么 | §7 建议总表「第 1 批」五条，**全部「极小」成本** |
| 有哪些确凿 bug | §3.G2（轮换 token 不落盘）、§3.H2（目录把栏目名当模型 id）、§3.H5（截断报成 `tool_calls`）、§3.D2′（TraeWork 直连目录列出调不通的模型） |
| 哪里违反了我们自己的规范 | §3.A 开头（`RISK-CONTROLS-DESIGN.md` 三条被 `retryable_status` 违反）、§3.H1（429 判据差 3 个数量级） |
| 什么不要抄 | §4（10 条否决，每条带理由） |
| 我们哪里更强 | §5（11 条，带行号） |
| 哪些「缺口」是误判 | §5.1（26 条被推翻或降级） |
| 还没核实什么 | §6 |

1. **四个仓库是同一生态（DSH 插件）的兄弟实现**，共享同一套骨架。真正值得看的不是它们的功能面，
   而是它们各自记录的**上游风控实证**与**账号治理纪律**——那部分恰好是本仓六条通道里
   **最薄的一段**：`external.rs`（豆包 / Loomy / 小浣熊）只有 round-robin + 状态码重试，
   没有冷却、健康度、风控识别、并发闸。

2. **本次最强的三个信号，都是「本仓已有资产没有贯彻到新通道」**：
   - `protocol/error_sniffer.rs` 已写好「200 响应体里的信封错误」探测器（含「旧实现对这类响应
     当成功处理 ⇒ 看起来正常、其实一直失败」的原始事故记录），但调用点只在
     `protocol/anthropic.rs` 与 `protocol/responses.rs`；**`external.rs` 一次都没接**。
     而豆包的风控失败正是 **HTTP 200 + SSE `event:error` 帧里的 `error_code: 710022004`**。
   - `apikey.rs:866` 已有 `constant_time_eq`（产品线网关与 Qoder 都在用），
     **唯独 `external.rs:1992` 的 `authorized()` 用 `==` 比较 key**。
   - **最严重的一条**：`trae/variant.rs:96-103` 早已有完整的区域化 host 矩阵
     （国际版 `core-normal.trae.ai`，还有单测钉住），但 `TraeGatewayState::default()`
     仍用写死的 `TRAE_AGENT_HOST`（CN 主机）⇒ **国际版变体的 chat 请求打到 CN**（§3.H6）。

3. **本仓在产品线网关上的治理能力显著强于这四个仓库**，不要因为一次外部调研自我否定：
   4 策略 × 6 因子 × 成本分层 × 三级退避（`pick.rs` / `entry.rs` / `gate.rs`），
   冷却域 × 熔断域显式正交，`PoolEntryLike` 让 Trae/Qoder 共用同一选号内核；
   3202 个 `#[test]` vs 四仓合计约 1500。**差距在「覆盖到哪条通道」，不在「能力深度」。**

4. **可优化点集中在五处**：外部三通道的**账号治理**（§3.A）、**请求身份一致性**（§3.B）、
   **跨版本状态文件的写侧护栏**（§3.C）、**两条带取证的缺陷**（§3.G：小浣熊余额裸域、
   凭据轮换不落盘），以及**六条本仓内部不一致**（§3.H：`429+额度措辞` 判据差 3 个数量级、
   小浣熊目录把栏目名当模型 id、401 刷新只在 WB 落地、探测规模/短路、Trae 截断报成
   `tool_calls`、**Trae 国际版打到 CN 主机**）。其余多为「本仓已更好」的确认项
   （§5.1 列了 **26 条**被推翻或降级的误判）。

5. **今天就能做完的五条**（成本「极小」、影响面明确）：G2（轮换 token 落盘，一行）、
   A11（不再对 401/403/402/429 换号接力——**与本仓自己的风控规范矛盾**）、
   A7（`authorized()` 换 `constant_time_eq`）、A1′（`finish_reason` 不再默认 `stop`）、
   A12（豆包参数白名单放宽）。

---

## 1. 证据分级

沿用 [`P13-REFERENCE-PARITY.md`](../specs/P13-REFERENCE-PARITY.md) §1.2 的口径：

| 级别 | 含义 |
|:---:|:---|
| **【代码】** | 在外部项目或本仓源码里**直接读到**（带 `文件:行号`） |
| **【文档】** | 只在它的 README / docs / 注释里声称，代码未取证 |
| **【未取证】** | 文件存在但没读 |
| **【本仓实测】** | 在当前本仓代码里 grep / 读到的现状 |

> 四个仓库的 `docs/` 里有大量作者自写的实测记录（`PITFALLS.md` 47 条、`ADR.md` 21 条、
> `RISK-CONTROL.md`、`CN_MODEL_DIRECTORY_EVIDENCE.md` 等）。这些是**高信号材料**，
> 本文引用它们时标【文档】；只有当我在**本仓**代码里核实了对应位置，才标【本仓实测】。

**本次用的方法**（沿用 `reference-agent2api-2026-11-28.md` §9 的教训）：

1. 四个仓库各自做「读源码 + 对照本仓」的独立调研，**每条「我们缺 X」都要回本仓 grep 确认**；
2. 任何**可证伪的断言**（尤其是「本仓没有 / 本仓更弱」），都要我亲手复验一次才写进报告；
3. 复核中被推翻的结论**单独留痕**（§5.1 八条），避免下一轮重复怀疑。

> 结果：本轮**至少 4 条**「外部项目有、我们也缺」的断言在复验后被推翻或降级
> （`BUDDY_SWITCH_HOME`、Trae DeviceProof、api_guard 403 自解释、冷却窗口算法）。
> 这说明**外部调研不能替代回代码核查**——与 11-28 那次 5/20 证伪是同一类错误。

---

## 2. 规模与定位对照

| 维度 | Buddy Switch（本仓） | sensenova | trae | loomy | doubao |
|:--|--:|--:|--:|--:|--:|
| 源文件行数（ts/tsx） | —（Rust 259,621 + 前端 107,834） | 26,684 | 32,334 | 21,356 | 14,241 |
| `#[test]` / 测试用例 | **3202** | 见 `test/`（1607 行 docs 记录套件） | vitest + 独立 verify | 122 用例 | 269 用例 |
| 许可 | PolyForm Noncommercial | MIT | MIT | MIT | MIT |
| 定位 | 本机多平台工作台 + 六通道额度网关 | 商汤全过程单点入口（面板 + provider + 出图 + search） | Trae 模型接入 | Loomy + 小浣熊双 vendor | 豆包接入（含 Seedream 生图） |
| 平台数 | 3 产品线 × 2 区域 + 3 外部平台 = **9 作用域** | 2 上游 | 4 edition | 2 vendor | 1 上游 |

> 【本仓实测】行数与测试数由 `wc -l` / `grep -c` 现场统计；四个仓库由 `find src -name '*.ts' | xargs wc -l` 得到。

---

## 3. 逐域对照与可优化点

### A. 外部三通道的账号治理（本次最大缺口）

**先说最强的那条**：这不是「外部项目有、我们没有」，而是
**本仓自己的风控规范没有贯彻到这条通道**。

【本仓实测】`docs/specs/RISK-CONTROLS-DESIGN.md` 的「故障处置」一节明确写着：

- 「上游明确返回**认证拒绝**：停止该账号自动化并标记需要重新登录/人工复核；**不换号、不后台自动重试**。」
- 「上游返回**限流**：按上游提供的重置时刻持久化冷却；**冷却期间不换号接力**。」
- 「**额度不足**：停止该账号当前请求并记录状态；**不使用其它账号接力消耗**。」

而 `external.rs:1141-1147` 的 `retryable_status()` 把 **401 / 403 / 402 / 429 / 5xx 全部视为可重试**，
并在 `:960-1013` 按账号池顺序逐个换号重试。⇒ **三条规范同时被违反**。
（该规范原文写的是覆盖三平台，但同一套「账号级错误不该靠换号掩盖」的原则对消费账号同样成立——
而且消费账号的风控代价由用户承担。）

**本仓现状**【本仓实测】：

| 位置 | 现状 |
|:--|:--|
| `external.rs:920-922` | `state.cursor.fetch_add(1) % accounts.len()` —— **全局轮转游标**，唯一选号依据 |
| `external.rs:1141-1147` | `retryable_status()` 只认 HTTP 状态码（401/403/402/429/5xx） |
| `external.rs`（全文） | `grep -i 'cooldown\|circuit\|semaphore\|in_flight\|concurren'` **0 命中** |
| `external.rs:1290-1315` | 请求账本只有 `provider/protocol/model/status/tokens/completedAt`：**无 account、无 attempt 链、无错因** |

**四个仓库的做法**（都踩着同一条生产事故）：

- **loomy**【代码】`[loomy] src/core/gate.ts:1-20` 的模块头记了一次事故：**2026-11-23，八个账号在 90 秒内
  全部被上游风控标记 `429 code 200108「异常调用」`**；原因是「共享指纹是一半，**调用速率是扳机**」。
  上游真值：官方小浣熊桌面端的本地中继自限 **2 路并发**（`dist/electron/main.cjs`
  `upstreams.size >= 2 → 429`）。
  ⇒ 它做了**每账号 FIFO 信号量**（`gate.ts:36-160`），并用 vendor 契约声明并发上限
  （`[loomy] src/vendor-sdk/contracts.ts:446-454`）：「上游风控对『一个账号同时几路』的容忍度是**协议事实**」。
- **loomy**【代码】`[loomy] src/core/pool.ts:31-110` 的三级冷却，每条都有理由：
  - 普通失败 10 min；**额度耗尽 30 min 且平坦不翻倍**（「额度不会自己好；永久禁用又让『刚充钱』无路可走」）；
  - **限流阶梯 `[1,2,4,8,16]` × base、封顶 6 h，连续计数持久化**（`unavailableStreak`）；
  - `isPermanentFailure`：401 / token 过期等 **等多久都好不了的，不轮转**；
  - 全 benched 时报 `none-healthy` 让调用方决定，**不偷偷花掉用户被告知不可用的账号**。
- **doubao**【代码】`[doubao] src/doubao-upstream.ts:1671-1694` 的 `runNodeCall` 是本次**最完整、可直接移植的单点**：
  `enforceRiskCircuit()` 双检 → 最小间隔（默认 2 s）→ **串行队列**（`nodeQueue` promise 链）→
  成功 `clearRiskCircuit()` / 失败 `openRiskCircuit()`。一个函数把三件事全包了。
- **doubao**【代码】`[doubao] src/doubao-upstream.ts:1596-1650` 的风控熔断是**持久化文件**
  （`~/.dsh/doubao-risk-circuit.json`，默认 60 min），跨重启跨进程生效；
  错误对象带 `local: true` 区分「本轮根本没发出去」与「上游拒绝」（`:290-318`）。
- **loomy**【代码】`[loomy] src/core/credits.ts:20-49` 的两条余额边界（都是踩过的坑）：
  「**读不到 ≠ 没钱**」（余额接口被限流时给出 `partial: 'balance_unavailable'` 的视图，
  把读不到当没钱会把健康账号踢出轮换）；「**余额回来就解除暂停**」（被暂停的账号永远不会被挑中，
  所以解除必须在这里做）。
- **loomy**【代码】`[loomy] src/core/credits.ts:56-83` 的**失败负缓存**：余额接口被限流时继续重试
  「就是在把限流确认一遍」（实测连打十几次稳定复现 403）；命中缓存的窗口里**重放同一个失败**，
  界面继续诚实显示「读不到」，只是不再打上游。

**建议**（按收益 ÷ 成本排序）：

| # | 动作 | 为什么 | 验收判据 | 成本 |
|:--:|:--|:--|:--|:--|
| A1 | **外部通道接入 `error_sniffer`**，识别 200 信封错误（豆包 710022004、小浣熊 200108） | 本仓已有探测器，豆包风控正是这个形态；当前当成功透传 ⇒ 客户端收到空回复 | 命中 710022004 时：账本记失败 + 客户端收到显式错误帧 + 该账号进冷却 | 小 |
| A2 | **外部账号加持久化冷却状态**（复用 `pool/entry.rs` 的 `PoolEntry` 语义或 `trae/pool.rs` 的派生式） | 现在一个号被风控后每轮都被选中、每次白烧一次调用 | 被冷却的账号在窗口内不被选中；窗口到点可恢复 | 中 |
| A3 | **区分「凭据失效 / 额度耗尽 / 限流」三类退出**，各自的冷却策略不同 | 现全部是 `last_error: String` 丢进界面；401 天天重试、额度耗尽等 10 分钟没意义 | 三类在 UI 与账本上可分；额度耗尽不按限流窗口重试 | 小-中 |
| A4 | **按账号并发闸 + 最小间隔**（豆包尤其需要） | 两家的实证都说「并发/速率是扳机」；本仓 dokio 媒体生成还可能并发叠加 | 同一账号并发 ≤ N（默认 2，可配）；豆包两次请求 ≥ 2 s | 中 |
| A5 | **账本补 account / attempt 链 / 错因** | 产品线网关已有 `attempts`（`logging.rs:128-132`），外部通道没有 ⇒ 排障只能靠猜 | `attempts` 条数 = 实际尝试次数；含每个账号的失败原因 | 小-中 |
| A6 | **余额刷新失败负缓存 + 读不到 ≠ 没钱** | 本仓 `refresh_provider` 每次都实打实打上游，失败只记 `last_error`（下次立即重试） | 失败后 60 s 内不再打；`remaining` 不被 0 覆盖（本仓已满足后半） | 小 |
| A7 | **`authorized()` 改用 `constant_time_eq`** | 同仓 `apikey.rs:866` 已有常量时间比较，产品线四个网关都在用；唯 `external.rs:1992` 用 `==` | 复用同一函数；Bearer 与 `x-api-key` 两条路径一致 | **极小** |
| A8 | **`/v1/models` 只列真正能聊的 id + 请求入口做目录白名单** | 本仓豆包目录含 `doubao-image`/`doubao-music`/`doubao-video`，而 `doubao_model_config` 对这三个返回 `None` ⇒ 聊天必 400；**Loomy / 小浣熊** 聊天入口只判 `model` 非空、不校验是否在目录内（豆包反而做对了，见下） | 目录外模型本地 4xx、上游请求数 0；目录里不存在「聊天会 400」的 id | 小-中 |
| A9 | **补 `external.rs` / `external_credits.rs` 的单测** | 这两个模块合计 **4 个单测**，`external_credits.rs` **零测试**；而 `EXTERNAL-CREDITS.md` 声称了三家能力与安全处理 | 表驱动覆盖：选号/冷却、余额解析（缺桶不伪造 0）、信封错误分类、协议适配 | 中 |
| **A1′** | **`finish_reason` 不再 `unwrap_or("stop")`** | `external.rs:1379`：信封错误聚合后为空，仍被补成 `finish_reason:"stop"` ⇒ 客户端把失败读成「成功的空回答」 | 空聚合 + 无 finish_reason 时返回可重试错误或被标记为截断 | **极小** |
| A10 | **外部通道加「分项体检」**（不是「从零加可观测」） | **复核修正**：已有 start/stop（`api.rs:3504-3560`）、`status` 返回 running/baseUrl/port、刷新模型可按项触发。真实缺口是「**分项独立结论 + 可选 chat 冒烟**」，不是完全没有体检 | 每项单独 pass/fail/原因；可选 chat 冒烟明确标注耗额度 | 小 |
| **A11** | **`retryable_status` 去掉 401/403/402，429 改为冷却而非换号**（对齐 `RISK-CONTROLS-DESIGN.md`） | **复核修正论证**：产品线网关的 `should_rotate` **恒 `false`**（`relay.rs:1801-1806`，理由「非幂等 POST 重放会重复执行」）⇒ 它们本来就不换号；**外部通道能换号这件事本身**才是与产品线不一致的地方。规范三条（认证拒绝/限流/额度不足不换号接力）在外部通道全被违反 | 401/403/402/429 不换号；账号级错误立即返回并标记该账号 | **极小** |
| A12 | **豆包参数白名单放宽为「只拒绝改语义的参数」** | `:1505-1521` 只允许 8 个顶层参数，`reasoning_effort`/`max_completion_tokens`/`user`/`response_format` 一律 501 ⇒ 客户端多带一个可选字段即整轮失败 | 未知参数忽略或映射；`tools` 这类仍明确拒绝 | 极小 |
| A13 | **豆包流：未见结束标记时不要补 `[DONE]`** | **修正**：见到 `SSE_REPLY_END` 时**是对的**（`:1593-1598` 发 `finish_reason:"stop"` + `[DONE]` 并 return）；缺的是① **没见到 `SSE_REPLY_END` 就 EOF/读错误时仍补 `[DONE]`**（`:1601`）⇒ 截断被当成功；② **非流式路径从不检查 `SSE_REPLY_END`**，永远 `finish_reason:"stop"`（`:1613-1639`）；③ 只有 180s 总超时（`:32`），无字节 idle 闸门 | 未见结束标记 ⇒ 以错误帧收尾、不补成功 `[DONE]`；复用 `relay.rs:302-320` 的 idle 闸门 | 小 |
| **A14** | **外部 listener 补 Host 回环校验（纵深，非高危）** | **修正**：风险此前被夸大——所有写端点都是 `application/json` POST，浏览器必发 CORS 预检，而 external router **没有任何 CORS 响应头** ⇒ 跨站既发不出 JSON 也读不到响应；Bearer 还是进程内随机 `sk-ext-`。**真实剩余面只有 GET `/v1/models`、`/v1/usage`**（仍需 Bearer）。所以这是**廉价的一致性对齐**，不是安全修复 | 非回环 Host 被拒（403 + 可读原因）；复用 `api_guard::judge` 判据与文案 | 极小 |
| ~~A15~~ | ~~外部平台设置从 localStorage 迁到 core 配置~~ | **drop**：`app_prefs.rs:1-30` 明令「**别把纯前端偏好搬进来**」，这两个设置只被渲染层消费（`ExternalProviderPage.tsx:217-220`）⇒ 按本仓既定边界**就该放 localStorage**。对方自建设置文件是因为它宿主 `settings.mutate` 恒失败（绕行），不是更优架构 | — | — |
| A16 | **豆包 Cookie 轮换吸收 + 请求体字节预算** | 全仓 `set-cookie`/`x-ms-token` **0 命中**（Cookie 是静态串）；豆包拼 prompt 无字节上限，超 256KiB 时上游 `710020202` 只会变成通用错误并可能触发换号 | 吸收轮换并原子写回；拼 prompt 前按字节裁剪，`710020202 + 超限` 重标为 `context_overflow` 且不换号 | 中 |

> A14 的两份独立佐证：loomy 的 `src/core/http.ts` 有 loopback Host/Origin 守卫（防 DNS rebinding）；
> doubao 的 `docs/RISK-CONTROL.md` 同款。本仓 `api_guard.rs:1-35` 把这条讲得最透
> （「rebinding 下 Origin 与 Host 同源，唯一有效的是要求 Host 可信」），只是**没挂到 external**。
>
> **A20 的理由本仓已经写过**：`error_code.rs:54-58` 的 `PermissionDenied` 注释写着
> 「**必须走码而不是匹配中文** —— 界面语言可切换，按中文关键词判定会让引导在英文界面下静默失效」。
> 而外部通道的失败全是 `Result<_, String>` 裸中文串 ⇒ 前端只能整句显示、不能按码分支。
> 这条与 A1/A1′ 同源：**本仓的正确做法已经有了，只是没覆盖到 external**。

> A6 的后半（保留上次成功值）本仓**已经做对**（`list_accounts_for` 的 `remaining` 与 `error` 并存，
> 与 `EXTERNAL-CREDITS.md` 的承诺一致）⇒ 只补负缓存与「读不到 ≠ 没钱」的分类。
>
> ⚠️ **与 `DECISIONS.md` D36 的边界**：D36 已拍板「**不**因账号冷却/禁用/零积分而禁用『指定』按钮」
> （`DECISIONS.md:452-470`，理由是「指定是**偏好而非约束**，后端会回落」）。
> A2/A3 的冷却只应影响**自动轮转的候选集**，**不得**把用户显式指定的账号挡在门外——
> 实施时要把这条写进验收判据，否则会推翻一条已拍板的决策。
>
> ✅ **实施成本比预想低**：`Account`（`external_credits.rs:25-41`）**每个字段都是
> `#[serde(default)]`、且无 `deny_unknown_fields`** ⇒ 直接加 `cool_until_ms` / `streak` /
> `device_id` 等字段，**旧文件无需迁移即可读**。
>
> A8 的根因在 `external.rs:1890-1906`：`doubao_model_config` 的 `match` 只覆盖 13 个 id，
> 而 `models` 端点列出 16 个（`external.rs:236-252`）——两者**不同源**，是结构问题不是笔误。
> 已逐项比对：`/v1/models` 的 16 项里，`doubao-image` / `doubao-music` / `doubao-video`
> 三个**列了却调不通**（它们走独立的媒体端点，本不该出现在聊天目录里；
> 媒体端点自身**有**模型白名单，`external.rs:284-286`，问题只在聊天目录混入了它们）。
>
> **三条通道行为不一致**（这是结构信号）：豆包在 `:1414-1415` 有本地白名单（未映射即 400），
> 但 **Loomy / 小浣熊没有**——`:892-902` 只判 `model.is_empty()`。
> loomy 实测记录说它的上游对未知 model **静默回落 `spark-x2.6` 并照常扣分**
> ⇒ 客户端拿一个下架的 id 会得到别的模型的结果、并按那个模型计费。

---

### B. 请求身份一致性（豆包风控的根因，本仓正踩）

**对照**【文档】`dsh-connect-doubao/docs/RISK-CONTROL.md` §2 把「为什么会命中 710022004」按可能性排序，
第 1 条是「**身份两半不一致（主因）**」：cookie 来自网页扫码（web 身份），而请求头与 query 是桌面客户端。
第 2 条是「**设备指纹是全插件共享的常量**」——风控按 `device_id` 聚合时看到「同一台设备、大量账号」。

**本仓现状**【本仓实测】：

| 事实 | 位置 |
|:--|:--|
| 豆包 query 同时写死 `"device_platform":"web"` 与 `"doubao_device_platform":"desktop"` | `external.rs:1786-1800` |
| **同一产品的 `pc_version` 有三套值**：网关 `2.36.15` / 余额路径 `2.32.6` + `doubao_pc_version=5.72.66` / UA 里 `DoubaoDesktop/2.32.6` | `external.rs:1796-1797`、`external_credits.rs:368-369,386` |
| UA 是网页 Chrome，但 `sec-ch-ua` **一个都不发** | `external.rs:1834`；`grep -c 'sec-ch-ua'` = 0 |
| Raccoon 固定 `office-raccoon/1.0.0` / `desktop-windows` / `v1.0.0` / `zh` | `external.rs:987-990` |
| `GatewayAccount` 只有 5 个字段，**无 per-account 设备标识** | `external_credits.rs:55-79` |
| `Account` 结构体同样没有 `device_id` 一类字段 | `external_credits.rs:25-40` |

**建议**：

| # | 动作 | 验收判据 | 成本 |
|:--:|:--|:--|:--|
| B1 | 豆包的 `device_platform` 与 `doubao_device_platform` **二选一并保持一致**（不要一个 web 一个 desktop） | 两处取值一致；抓包可证 | 极小 |
| B2 | 补 `sec-ch-ua` / `sec-ch-ua-platform` 等浏览器实际会发的头 | 与 UA 声明的 Chrome 主版本匹配 | 极小 |
| B3 | **per-account 设备标识**（`device_id` / `fp` / `web_id` 落进 `Account`，首次添加时生成） | 两个账号发出的 `device_id` 不同 | 中 |

> **注意前提**：B1/B2 的方向取决于「本仓豆包 cookie 从哪来」。若 user 手工粘贴的是**网页** cookie，
> 则应把全部身份参数对齐到**网页**（删掉 desktop 那几个）；若来自桌面客户端，则反之。
> 这一点**未取证**（没读 user 的实际 cookie 来源），实施前需先确认。

**另一处版本号写死**（同属「自白不是官方客户端」）：`LOOMY_VERSION = "0.9.38"`（`external.rs:30`）、
小浣熊 `x-client-version: v1.0.0`（`:988`）。loomy 仓库的实测记录里本机客户端是 **0.9.39**
（`[loomy] src/vendors/raccoon/app-version.ts` 的思路是**运行时从 app.asar 读**，读不到才回落常量）。
建议 B4：版本号运行时读取 + 常量兜底。

---

### C. 状态文件的写侧版本护栏（跨版本回滚会静默毁数据）

**外部做法**【代码】`dsh-connect-sensenova-token-plan/docs/ADR.md` ADR-006 +
`[sensenova] src/host/state-store.ts`：每个带 `version` 的状态文件在**写之前**先读磁盘上的 `version`，
**本构建不认识就拒绝写入**（不是覆盖、不是静默跳过）。
理由写得很清楚：这类文件是**运营态**而非用户配置，升级/回滚时新旧构建会在同一路径交替写；
「先写后读」的老实做法在回滚场景里会把新版本写的清单静默降级成旧版本认识的形态，
**用户看不出任何异常，而这类损坏不可逆**。

**本仓现状**【本仓实测】：`grep -rln 'store_dir()'` 命中 **25 个** Rust 模块（各自落一份或几份 JSON）；
其中 15 个文件里出现过 `"version"` 字样，但**多为业务字段而非状态文件版本号**
（`activity.rs:130` 是少数例外：`{"version":1,"entries":...}`）。
网关的 `state.json`（`pool/mod.rs:862-867` 的 `PersistedState`）**只有 `saved_at_ms` + `accounts`，
没有任何版本字段**，且 `load()` 解析失败即静默 `return`（`:2448-2450`）——这正是
「旧构建读不懂就写回旧格式」的完整条件。

**建议**：

| # | 动作 | 验收判据 | 成本 |
|:--:|:--|:--|:--|
| C1 | 给**运营态**（非用户配置）的 store 加写侧版本护栏：本构建不认识的版本拒绝写入 | 旧版本程序打开新版本文件时**拒绝写**且给出可诊断提示，而不是覆盖 | 中 |
| C2 | 至少给「账号池治理状态」这类会跨版本累积的文件先加（`gateway_state.json` 一类） | 同上，范围收窄 | 小 |

> **不建议照搬的**：SQLite 化的整库迁移（成本远大于收益，与本仓 JSON 设计冲突）、
> 逐版本事务链——本仓是单用户本机工具，JSON + 容忍式读已经够用。

### C2. 403 要自解释（**本仓已具备**，只需复用时保持）

**外部做法**【代码】sensenova ADR-018（`docs/ADR.md:163-172`）：Host 栅栏**保留**（它挡的是 DNS rebinding），
但把拒绝做成**能读懂的**——403 body 带 `code` + 被拒的 `host` + 一句含配置项名的 `fix`；
客户端读这个 body 并映射成**配置指引**，而不是显示「HTTP 403」。
它的理由：**客户端原本对非 2xx 一律丢 body**，于是「配置问题」被伪装成「登录问题」。

**本仓现状**【本仓实测】**已经做到了**：`Deny` 枚举四类，且每条都有「给**用户**看的解释」
（`api_guard.rs:157-182`，注释明确写着「远程访问被拒时必须说清『怎么放开』，
否则用户只会看到 403 然后以为软件坏了」）。

⇒ **不需要新做**。唯一要做的是：A14 把 `api_guard` 的判据复用到 external 时，
**把这些自解释文案一起带过去**，不要只搬判定不搬理由。

---

### D. 协议层：本仓更强，无需动作

以下几条**逐条核实后确认本仓不弱**，列出来是为了避免下一轮重复怀疑：

| 项 | 本仓证据 | 外部对照 |
|:--|:--|:--|
| Trae 刷新必须带 ECDSA DeviceProof | **已实现，且是四步变体链**（`core/.../trae/account.rs:1255-1295` 的变体表；注释「编一个出来只会让 20405」） | trae【代码】`[trae] src/refresh.ts:12-40` 两条契约 —— 本仓更完整 |
| 401 先刷新再换号 | `relay.rs:1565-1604`（`refreshed_uids` 每 uid 一次，拿到不同 token 才重试） | sensenova PITFALLS §4 |
| 刷新并发去重 | **缺**（`refresh.rs` 无账号级锁，全文件 `Mutex` 只在测试里） | trae【代码】`[trae] src/auth.ts:1011-1040` 每账号单飞 + 失败冷却 —— **这一条本仓弱** |
| 快过期积分优先 | `pick.rs:22-35` 不但有，还论证了为什么不能用比值（会被归一化抹平） | trae【代码】`[trae] src/account-pool.ts` 同规则、无此论证 |
| 模型「上游声明」驱动默认思考档 | `trae/effort.rs:245-246` 把 `reasoning_effort_config.default` 写进请求 | trae【代码】`[trae] src/default-effort.ts` 同做法 |
| 模型目录不硬编码 | 产品线 `catalog.rs` Live→Cached→Builtin | **但豆包是硬编码 16 项**（`external.rs:236-252`）⇒ 见 E |

> **D 的唯一可搬项**：**刷新单飞**（trae 的 `inflightByAccount` + `REFRESH_RETRY_MS` 失败冷却 +
> 「失败仍返回旧凭据以便报真实错误」）。本仓 `refresh.rs` 无去重，并发 401 会各自刷新同一账号。

### D2. Trae 目录的 function 归属（**两种策略，待取证**）

本仓【本仓实测】`trae/payload.rs:308-315`：`servable_entries` **只取本变体 `function` 对应的那一个分组**，
理由是「上游按 `function` 做白名单」；**分组缺失时回落全分组并集**（`:305-307`），
并有单测钉住「`solo_coder` 里的模型**不得**出现在 TraeWork 清单里」（`:1646-1660`）。

trae 仓库【代码】`[trae] src/solo.ts:30-37` 的策略相反：**目录取各 function 的并集**，
**每个模型记住「哪个 function 列出了它」，调用时回放那个 function**。
实测记录：`glm-5.3` 在全部四个 function 下都 `4001`，但 `gpt-5.4` 发到 `solo_agent`
不能聊天、换正确 function 就行。

⇒ **两者不一定冲突**：本仓 `function_for` 已按程序位分家（`trae/mod.rs:138-146`），
说明作者已处理「写死一个会让另一条产品线失效」。
真正待回答的是：**本仓读到的客户端清单里，是否存在「只在别的 function 分组出现、
却能被本变体 function 调通」的模型**。若有 ⇒ 现在是「调得动但看不见」；若无 ⇒ 现策略正确且更简单。

**取证方法**：取一份真实客户端清单，比较「各分组并集」与「`function_for(variant)` 分组」的差集，
对差集里的模型各发一次最小请求。**未取证**，故不列为需求。

> **它的原话值得记住**（`[trae] src/solo-remote.ts:10-67`）：
> 「remote `/models` 是**按 function 分组**返回，且分组**不重叠**」；
> 它一度只问 7 个 function，结果「**三个 ai-region 模型在任何其他分组都不出现**」——
> 「**一个没读的分组 = 一个静默缺失的模型**」，后来把清单扩到 22 个（IDE 自己问的那批）。
> ⇒ 本仓只读 `function_for(variant)` **一个**分组，若它的清单结构与 trae 观测一致，
> 缺失面就是「别的分组独有的模型」。**这是本案最需要实测的一点。**

#### D2′. 而在「上游直连」这条来源上，本仓**已经出现了这个不一致**（可判定的缺陷）

【本仓实测】两条目录来源对 `function` 的处理**不同源**：

| 来源 | 产出的分组名 | 位置 |
|:--|:--|:--|
| 客户端缓存 | 来自真实 `function_configs`（可有多个分组） | `trae/catalog.rs` |
| **上游直连** | **硬编码 `function: "chat_v3"`**，只请求 `FUNCTIONS = ["chat_v3"]` | `model_list_upstream.rs:84`、`model_list.rs:177-201` |

而 `servable_entries`（`payload.rs:312-315`）按 `function_for(variant)` 找分组：

- **TraeCode** → `chat_v3` ⇒ 找到，正确；
- **TraeWork** → `solo_work_lite` ⇒ **在「上游直连」来源下找不到** ⇒ 走 `:313-315` 的
  **回落全并集**分支，把上游那 59 条**全部**列出来。

⇒ **TraeWork + 上游直连时，目录会列出 `solo_work_lite` 调不通的模型**。
这与本仓自己的注释直接矛盾——`payload.rs:320-321` 剔除 openrouter 条目的理由正是
「列出来就是又一个『看得见、调不动』」。

**建议（成本小）**：`FUNCTIONS` 改为**按变体**取该变体真正调用的 function
（TraeWork → `solo_work_lite` / `solo_work_remote`，TraeCode → `chat_v3`），
`from_upstream` 记录**真实 function** 而不是写死 `chat_v3`。
验收：TraeWork + 上游直连下，目录里的模型都能被 `solo_work_lite` 调通。

---

### E. 豆包模型清单与档位

**本仓现状**【本仓实测】：

| 项 | 本仓 | 问题 |
|:--|:--|:--|
| 模型清单 | `external.rs:236-252` **硬编码 16 个 id** | 客户端上新/改名就看不到；注释自己承认「credit-only 凭据不含客户端缓存」 |
| 模型 → `model_item_key` | `external.rs:1890-1907` 硬编码映射表 | 同上 |
| `reasoning_effort` | `external.rs:1553` **写死 `"4"`** | 不读客户端声明的档位；用户无法选低/高 |

**doubao 的做法**【代码】`[doubao] src/doubao-discovery.ts:1-30,443`：四级降级
**live HTTP → `Default/Preferences` 的 `frontend-request-cache` → IndexedDB → static**，
注释写明「Preferences 是 stays current 的源，IndexedDB 只在它没写时兜底」；
档位来自客户端重序列化的 config diff（`reasoning_effort` 3/4/5，且 `need_deep_think = 10000 + level`）。

**建议**：

| # | 动作 | 验收判据 | 成本 |
|:--:|:--|:--|:--|
| E1 | 豆包模型清单至少从**上游或本机客户端**发现，静态表只做 fallback | 客户端上新模型后无需改代码即可见 | 中 |
| E2 | `reasoning_effort` 从写死改为**按请求可配**（默认沿用当前值 4） | 低/中/高可分别发出 3/4/5 | 小 |

> E1 有前提：本仓用户可能**没装豆包桌面端**（只粘 cookie）。那么正确的做法是走
> 「live HTTP + 静态 fallback」，而不是抄它的客户端 Preferences 路径。
> 这一步**需先确认用户的豆包凭据来源**。

---

### F. 凭据获取：从「手抄 token」到「复用本机登录态」

**外部做法**（三个仓库都做了，且写死了验收条件）：

- **loomy**【代码】`[loomy] src/vendors/raccoon/auth.ts:1-23` 的三条验收条件：
  ① **永不写入**（刷新会让 refresh token 恰好轮换一次：不回写=把用户登出，回写=改别人凭据库）；
  ② **永不打印令牌**（只暴露 `exp` 与长度）；③ 文件缺失/损坏时**降级成未登录**。
- **sensenova**【代码】ADR-019：凭据可有两个供源、一个槽；`desktop-file` 是**只读视图**
  （不刷新、不回写、不删除、不复制进凭据服务），优先级每次读现场决定。
- **trae**【代码】`[trae] src/transfer.ts:1-25`：账号可导出/导入，且与兄弟插件**同一份文件契约**互通。

> **⚠️ 对抗复核推翻（F1 原判 we_lack）**：本仓**已经有**「只读复用本机客户端登录态」的通道——
> `auth_file.rs:369-400` 的 `import_from_auth_file_for()` 读客户端 auth 文件，并经
> `at_rest::unlock_account_for` 解锁 WorkBuddy 5.6 信封（「导入是解锁信封凭据的唯一收口」）。
> ⇒ 缺的不是**机制**，而是**小浣熊 / 豆包这两条平台的文件位置与解析**。
> 原判断「没有任何只读复用通道」**不成立**。

**本仓现状**【本仓实测】：`external_credits::add_account`
（`external_credits.rs:152-210`）只接受**用户手动粘贴的** credential / refresh_credential；
从整段 Cookie 里解析 `xhx_token` / `raccoon_refresh_token` 的逻辑写得不错
（`:170-190`，注释还纠正了「只取第一个命中会丢 refresh」），**但没有从本机客户端发现的路径**。

**建议**：

| # | 动作 | 验收判据 | 成本 |
|:--:|:--|:--|:--|
| F1′ | **只补「小浣熊」这一条**只读导入通道 | 本仓**已有**通用能力（见下框）；缺的只是小浣熊 / 豆包各自的文件位置与解析 | 小 |

> **否决项**：绝不做「代刷 + 回写」——loomy 的 ADR-019 用一次真实事故证明了代价
> （刷新令牌轮换 ⇒ 用户被登出）。这条与本仓 `EXTERNAL-CREDITS.md` 的「余额查询不执行签到、
> 不改变账户状态」是同一类纪律。

---

### G. 带取证的缺陷（本仓）

#### G1. 小浣熊余额可能整条失效（**待实测确认**）

**本仓**【本仓实测】：`RACCOON_BALANCE = "https://xiaohuanxiong.com/api/web/points/v1/balance"`
（`external_credits.rs:20`）—— **裸域**。

**外部实测**【文档】`dsh-connect-loomy/docs/raccoon-upstream.md` §7.1（2026-11-25 订正）：
同一 token、同一时刻，裸域返回 **403 + 空 body + `X-TT-System-Error: 3`**，
而 `www.xiaohuanxiong.com` 同路径 **200 六桶齐全**；**不带 token 也是 403**
⇒ 这是**路由级封锁**，与凭据/频率无关。它的对策是「www 优先、裸域兜底」。

⇒ 若该实测在用户环境成立，本仓表现是「小浣熊余额永远读不到」。
**需先实测确认**（一条只读探针即可），再决定改域名。成本极小、影响面大。

> 注意：`RACCOON_REFRESH`（`:21`）同用裸域；loomy 的实测只覆盖 balance 路径，
> `chat` 走裸域在它那边是 200 ⇒ 不要一次性把三条路径都改掉。

#### G2. 凭据轮换的持久化（**确凿 bug**）

**本仓现状**【本仓实测】：

- `fetch_raccoon`（`external_credits.rs:442-509`）在收到 401 时会**调刷新**，并把
  `account.credential = access`（`:483`）、`account.refresh_credential = next`（`:486`）写回内存中的账号。
- 但 `refresh_provider` 的写盘合并（`:288-311`）**只复制 `remaining` / `daily_remaining` /
  `updated_at` / `last_error` 四个字段**，**没有复制 `credential` / `refresh_credential`**。
- `save_store` 全仓只有三个调用点（`add_account:209` / `remove_account:230` / `refresh_provider:315`），
  前两个不涉及轮换 ⇒ 轮换后的新 token **100% 不会落盘**。

**后果**：若旧 refresh token 在轮换后失效，下次余额查询的刷新会失败，用户必须**重新粘贴整段 Cookie**。

**对照**【文档】sensenova PITFALLS §5「`refresh_token` 会被轮换，忽略新值下次就死」。

**建议**：写盘合并时**同时**复制 `credential` 与 `refresh_credential`（一行改动）；
补一条单测：刷新成功后重新 `load_store()`，断言新 token 已落盘。

**验收判据**：模拟「余额查询触发刷新 → 进程重启 → 再查余额」，第二次不应再触发刷新。

> 影响面限**小浣熊**（豆包 / Loomy 无 refresh 路径，见 `grep -n 'RACCOON_REFRESH'`）。

---

### H. 本仓内部不一致（不属于「外部有什么」，但这四个仓库的实证把它们暴露出来）

#### H1. 「429 + 额度措辞」在两条产品线上得出相反结论

【本仓实测】：

| 产品线 | 判据顺序 | 结果 |
|:--|:--|:--|
| WorkBuddy | `pool/mod.rs:754-765`：先判 `HARD_CREDIT_MARKERS`（含 `"quota exceeded"` / `"quota exhaust"`），**再**判 `429` | 带额度措辞的 429 → **HardCredit**，`cooldown_until_tomorrow_4am`（约 17 小时） |
| Trae | `trae/credits.rs:1221-1240`：先判业务码/作废标记，**429 一律 `SoftRate`**（60 秒） | 同一措辞 → **软限流 60 秒** |

⇒ 同一个上游形态，两条产品线的冷却相差 **3 个数量级**。

**这正是 sensenova 踩过的坑**【代码】`docs/IMPROVEMENTS.md` §3.1：它的上游把 `quota_exceeded_error`
拼进 429 的 message，导致「限频被误判为 QUOTA，于是**不重试**且模型被静默下线」。
它的修法是**先判速率词、再判真余额词**（`llm-error-fix.ts` 的 `reclassifyReason`）。

**建议**：把「限频 vs 余额」收成**一份带平台方言参数的纯函数**，三处 classify 都读它
（`pool/mod.rs`、`trae/credits.rs`、`qoder`）；若某处差异是**平台事实**，必须写成参数
并在注释/测试里给出依据。验收：同一份（429, `"quota exceeded"`）输入在两平台产出一致结论，
或产出「有据可查的差异」。

#### H2. 外部平台的目录解析会把栏目名当模型 id

【本仓实测】`external.rs:824-847` 的 `collect_raccoon_models` **递归**所有对象，
把**任意层级**的 `name` / `model_name` / `id` 都收作模型 id，且 `name` 优先级最高。

⇒ 若目录带 `category` 级 `name`（栏目名），会把栏目名当模型名上报。
这是**现存缺陷**，不是优化项。

**建议**：限定 `category` / `type` 层级；跳过 `visible:false`；
id 优先级改为 `model_name → id → name`；补三条用例（`name` 与 `model_name` 并存、
category 自带 `name`、`visible:false`）。

#### H3. 「401 先刷新再换号」只在 WorkBuddy 落地，Trae 没有

【本仓实测】：

| 产品线 | 401/凭据失效时的处置 | 位置 |
|:--|:--|:--|
| WorkBuddy | **先刷新凭证再换号**，每 uid 一次机会，拿到不同 token 才重试同号 | `routes/relay.rs:1565-1604`（`refreshed_uids`） |
| Trae | 只 `pause_account`（风控暂停）+ 换号，**全文件 `refresh` 0 命中** | `trae/routes.rs:1564-1572` |

⇒ 一个只是 access token 过期的 Trae 账号会被**换号跳过**，而它刷新一次就能继续用。

> **⚠️ 对抗复核修正（夸大）**：原写「会被**判死并暂停**」不准确——
> `pause_account` 在风控 `enabled=false`（**默认**）时直接 `return Ok(())`
> （`risk_controls.rs:92`），所以默认配置下的真实处置是 `apply_error` 写 **60 秒浅冷却 + 换号**，
> **不是永久禁用**。缺口仍然成立（没刷新就浪费一个换号名额），但严重度低得多。

**对照**【代码】`[trae] src/refresh.ts` 的整套续期契约（含 DeviceProof 与 `20405/20403` 错误语义）。

**建议（Trae 侧，成本中）**：在 `attempt_once` 的失败分支，若 `kind ∈ {AuthRejected}` 且账号有
`refresh_token`，先调一次刷新；成功则重试同一账号并清掉这次失败，失败才走暂停/冷却——
**与 WorkBuddy 的既有规则同构**（H3 就是「同一规则没有跨产品线复用」）。

#### H4. 探测的输入规模与短路（trae 的两条具体经验）

- **输入规模**：本仓 `model_probe` 恒定 `PROBE_TEXT="ping"` + `max_tokens:1`（`model_probe.rs:107`），
  没有输入规模维度 ⇒ 会出现「一词探测通过、大请求失败」。
  trae 的建议是加**可选** `inputTokens`（0 / 8k / 32k），默认 0 保持现行为。〔成本小〕
- **短路**：本仓逐格 `for` 循环，`AuthDead` 只记一格，**同账号后续所有模型照发**
  （`model_probe.rs:1178-1218`）。trae 的做法是「本账号已判 `AuthDead` ⇒ 跳过剩余格并记 skipped」。
  〔成本小，收益明确：省掉 N-1 次必然失败的请求〕

#### H5. Trae 工具调用截断时会被报成 `tool_calls`（**可能执行残缺调用**）

【本仓实测】`trae/sse.rs:534-540` 的 `promote_tool_finish`：

```rust
if has_calls && (finish.is_empty() || finish == "stop") {
    return "tool_calls".to_string();
}
```

⇒ **只要流里出现过任意 `tool_calls`，就一律改写成 `tool_calls`**，不检查参数是否闭合、名字是否齐全。
若上游流在中途被掐断（工具参数只传了一半），客户端会收到 `finish_reason: "tool_calls"`
并去执行一个**残缺的调用**。

**对照**【代码】`[trae] src/sse.ts` 的实测：上游 `done` 事件固定报 `stop`，它同样要改写，
但它的改写前提是「调用**完整**」。

**建议（成本小）**：对 `ToolCallAccumulator` 的累加结果做一次**结构扫描**（不 `JSON.parse`）：
任一调用无名字或参数未闭合 ⇒ 收尾报 `finish_reason=length`，非流式同时丢弃该残缺调用。
**保留**「有调用且完整才升级」的现有正确行为。

#### H6. Trae 出站主机与设备头：**已有区域化表，但网关没用它**

【本仓实测】`core/.../trae/variant.rs` **已经有完整的区域化 host 矩阵**（`:96-103`）：

| 能力 | 国内版 | 国际版 |
|:--|:--|:--|
| `agent`（chat 主机） | `https://trae-api-cn.mchost.guru` | **`https://core-normal.trae.ai`** |

每个变体的 `agent_host` 都配好了（`:591/627/643/724`），**还有单测断言**（`:1305`、`:1403`）。
但 **`TraeGatewayState::default()` 无条件用常量 `TRAE_AGENT_HOST`**（`gateway/trae/mod.rs:441`，
该常量写死 `https://trae-api-cn.mchost.guru`）。

⇒ **国际版变体的 chat 请求会打到 CN 的 agent 主机**。这是本轮发现的**最严重一条**——
它不是「缺能力」，是**已有能力没接到出站路径**（与 A1 的 `error_sniffer`、A7 的 `constant_time_eq` 同族）。

**建议（成本小）**：`state.upstream` 改为从 `variant.agent_host` 派生，而不是常量。
验收：`Global` / `GlobalTraeCode` 变体的出站 host 是 `core-normal.trae.ai`。

**设备头是次一级问题**（三套互相矛盾的值，见下表）：

| 位置 | `x-device-brand` | `x-os-version` |
|:--|:--|:--|
| `trae/routes.rs:1677-1721`（网关） | `CREFG-XX` | `"Windows 11 Home China"` |
| `core/.../model_list_upstream.rs:403,413`（目录） | **`MacBookPro18,3`** | **`macOS 27.0.1`** |

外加 `x-ide-version` 是常量 `0.1.50`（`trae/mod.rs:89-91`）。**修法必须统一到一个来源**。

这与 B 节（豆包身份两半不一致）**是同一类问题**：上游风控比对「会话属于谁」与「请求自称是谁」。
建议：从头改成从 `platform::detect_install_for(variant)` 与真实平台派生，
**至少让 `x-ide-version` 等于安装包 `appVersion`**；取不到保持现状（**不猜**）。〔成本小〕

---

## 4. 不建议借鉴（否决）

| 项 | 为什么否决 |
|:--|:--|
| **自动过滑块 / 打码 / 轨迹模拟** | doubao `docs/RISK-CONTROL.md` §3 自己写「会让风控更严」；本仓定位不碰人机验证 |
| **CDP 官方页面中继 + 命中风控自动改走官方页面** | 依赖隐藏 Chromium + 调试端口、Windows 专属；本仓跨平台，引入等于新增浏览器自动化攻击面。风控的正确处置是**识别、冷却、告知**，不是替用户换通道 |
| **把浏览器扫码登录做成外部平台唯一入口** | 对方这么做是因为桌面客户端对 cookie 库持独占锁；本仓从不读客户端 cookie 库，这个约束不存在 |
| **代刷 + 回写本机客户端凭据** | 见 F；会让用户被官方客户端登出 |
| **用客户端 Preferences / IndexedDB 当唯一目录源** | 需要桌面端安装 + 解析私有二进制格式（对方自己踩过「长度是字节数」的坑）；要动态目录应优先用 HTTP，不碰本地缓存 |
| **用确定性估算填 usage/账本** | 会破坏本仓最硬的数据诚实纪律：账本口径是「上游没报就留空」，估值会让「未报告」与「确认为 0」不可区分 |
| **对单个平台做 Windows-only 的 DPAPI 密封** | 本仓跨三平台、账号库是明文 0600 的既定设计；单点密封只会制造不一致。要做应作为**全仓凭据加密**的独立议题（见 `reference-agent2api-2026-11-28.md` P0-2） |
| **prompt 级工具模拟 / 完整 `tool_local` 桥接** | 本仓客户端是外部程序、没有宿主执行层；模拟出的 `tool_calls` 没有可信执行者。只值得借鉴「`710010702` → 普通 chat 降级一次」的兜底 |
| **每模型倍率 / 活动标签 UI** | 倍率来自客户端菜单文本，本仓无法核对实际扣费；展示不可验证的倍率只会制造「价格承诺」误解 |
| **为 Loomy 生成 per-account deviceId / 自定义设备头** | loomy 复核：参考只文档化了 Raccoon 的 `X-Client-Device-ID`，且它自述 `loomy-version` 服务端**不校验** ⇒ 对 Loomy 加设备头是无效动作 |
| **把参考的 10/20/40/80/160 分钟冷却阶梯直接抄成数值** | 与本仓账号级 429 的 **15 分钟封顶**冲突（`pool/mod.rs:1717-1721`）；要抄的是**阶梯形状**，具体数值须先做产品决策 |
| **用客户端 Preferences 当唯一目录源** | 本仓用户可能没装桌面端（只粘 cookie）；应以 live HTTP 为主、静态兜底 |
| **SQLite 化 / 逐版本事务迁移链** | 单用户本机工具，JSON + 容忍式读足够；迁移成本远大于收益 |
| **把「厂商归属」当作无限吸收新平台的依据** | sensenova ADR-007 的教训：**厂商归属是必要条件而非充分条件**；没共享凭据/共享池就应分裂，别吸成一个什么都装的插件（对 `external.rs` 继续长大的风险有直接参考价值） |

---

## 5. 本仓更强的地方（别自我否定）

逐条带证据：

1. **选号治理深度**：4 `PickMode` × 6 因子 × 成本分层 × 三级退避（软冷却 / 熔断 / 模型闸门），
   且 `PoolEntryLike` 让 Trae/Qoder 共用同一内核（`pool/pick.rs`、`pool/entry.rs`、`trae/pool.rs`）。
   四个仓库合计**只有 loomy 有完整池**（信号量 + 冷却阶梯），其余更简单。
2. **冷却域 × 熔断域显式正交**：`pool/entry.rs:1-10` 的三条单测钉住；四仓都没有这条纪律。
3. **协议保真**：三协议 + `error_sniffer` + `usage_tap` + Trae 四步变体链（见 D）。
4. **账本不倒退**：append-only `gateway_usage/<day>.jsonl` + `token_daily` 水位线增量
   （`logging.rs:272`、`token_daily.rs:15`）。
5. **文件层安全纪律**：0600/0700 + 原子写 + 导出剥离凭据单源常量；`diagnostics.rs`
   另有「剥离后再扫一遍」的双层校验。
   > **⚠️ 复核修正**：**备份导出没有**那第二层（`export_backup` 只 `strip`，
   > `backup.rs:249-256`）⇒ 不能说「本仓凭据卫生全面强于参考」，只能说诊断包比它强。
6. **客户端写入**：字节级扫描 + 格式指纹 + 进程守卫（`client_settings.rs:945`、`process.rs:369`）。
7. **测试密度**：3202 用例 vs 四仓合计约 1500。
8. **外部通道的三协议 + 媒体能力**：同一豆包上游同时服务 OpenAI / Anthropic / Responses
   三入口（`external.rs:873-953`），并支持图片 / 视频 / 音乐生成；四个仓库里 doubao 只做
   OpenAI 一入口 + 生图。
9. **图片输入的 SSRF 加固**：只收 https、**禁重定向**、DNS 解析后固定到已校验公网地址、
   拒私网/环回/链路本地/组播、8 MiB 上限、魔数复核（`external.rs:1642-1779`）——
   四仓都**没有**做图片输入。
10. **账本诚实**：上游没报 token 就写 `null`，不拿 0 或估算值冒充（`external.rs:1305-1354`）。
11. **探测结论分档远细于 trae**：本仓 `ProbeState` 有 **9 档**（`ModelUnavailable` /
    `UpstreamError` / `UpstreamQueued` / `TransportError` / `Skipped` / `RateLimitedModel` /
    `RateLimitedAccount` / `ModelBlocked` / `NoCredits` / `AuthDead`），
    `UpstreamQueued` 还**独立成档**并论证「既不是限流、也不是凭据失效、也不是上游异常」
    （`model_probe.rs:143-171`），且 `probe_outcome_of` 把「探测结论」与「池采纳语义」分开。
    对照 `[trae] src/model-probe.ts` 只有三档（available / gated / unknown）。

### 5.1 本次调研中被「误判为缺口」、回代码核实后推翻的项

> 沿用 `reference-agent2api-2026-11-28.md` §9 的纪律：**外部项目有 X ≠ 我们缺 X**。
> 下面是本次对照中提出、但在本仓核实后**不成立**的，留痕以免下一轮重复怀疑。

| 提议 | 核实结果 | 证据 |
|:--|:--|:--|
| 「`BUDDY_SWITCH_HOME` 不合法时回落真实 home，与 loomy 的 F2 事故形状一样」 | **已修好，且更强**：`refuse_when_home_override_is_invalid` 在 `main()` 里、`match cmd` **之前**调用（`main.rs:487`），不合法即 `exit(2)` **拒绝启动**（fail-closed），注释直指 2026-09-30 那次真实事故 | `crates/buddy-switch-server/src/main.rs:455-489` |
| 「Trae 未实现 ECDSA DeviceProof」 | 已实现，且是**四步变体链**，比 trae 仓库的两条契约更完整 | `crates/buddy-switch-core/src/modules/trae/account.rs:1255-1295` |
| 「缺刷新单飞」 | **部分成立**：产品线网关已有「401 先刷新再换号 + 每 uid 一次」（`relay.rs:1565-1604`）；但 `modules/refresh.rs` 本身**无并发去重** ⇒ 仅此一点可搬 trae 的 `inflightByAccount` | `refresh.rs` 全文件 `Mutex` 只在测试里 |
| 「冷却窗口按『失败了多久』现推」 | 否，本仓存绝对 `until_ms` 并原样恢复 | `pool/entry.rs:646-652`、`pool/mod.rs:1137-1152` |
| 「冷却到期即放全量」 | 否，本仓有模型级三态闸门 + 半开探针 + 租约 | `pool/gate.rs:16-33,205-318` |
| 「重复注册路由会连带丢掉后续路由」 | 否，本仓独立 listener + axum Router，`.route()` 重复在启动期即 panic | `external.rs:121-146` |
| 「凭据落盘/日志脱敏不够」 | 否，**更强**：创建即 0600 + 历史文件收紧 + 临时文件清理；诊断包「**命中即拒绝发出**」（fail-closed） | `config.rs:1041-1120`、`diagnostics.rs:37-59` |
| 「`per_key_rate_limit` 是假开关」 | 属实（全仓 11 处命中全是定义/序列化/test），但**不在本次四个仓库的对照范围**，属既有问题 | `state.rs:62,148,736` |
| 「外部平台设置应迁到 core 配置」（A15） | **drop**：`app_prefs.rs:1-30` 明令「纯前端偏好留 localStorage」，这两个设置只被渲染层消费 ⇒ 迁进 core 反而违反本仓边界 | `app_prefs.rs:1-30`、`ExternalPlatformPage.tsx:217-220` |
| 「外部端口无 Host 校验 = 高危」（A14） | **降级为纵深**：写端点全是 JSON POST + 无 CORS 头 ⇒ 浏览器必发预检且跨站读不到响应；只剩 GET 端点的暴露面 | `external.rs:1992-2002`、`api.rs:101` |
| 「豆包流不区分正常结束与掐断」（A13） | **修正**：见到 `SSE_REPLY_END` 时是对的（`:1593-1598`）；缺的只是「没见到就 EOF」那一条路径 + 非流式从不检查 | `external.rs:1593-1601,1613-1639` |
| 「豆包三协议入口比对方强」 | **过度自信**：豆包带 `tools` 的 messages/responses 会被 501（`:931-938`），Anthropic 解码器也不处理 `reasoning_content` ⇒ 对 Claude/Codex 是「缺工具、丢思考」的降级形态 | `external.rs:931-938`、`protocol/anthropic.rs` |
| 「Trae 401 会被**判死并暂停**」（H3） | **夸大**：`pause_account` 在风控 `enabled=false`（默认）时直接 `return Ok`（`risk_controls.rs:92`）⇒ 默认处置是 60 秒浅冷却 + 换号，不是永久禁用。缺口成立但严重度低 | `risk_controls.rs:92`、`trae/routes.rs:1564-1572` |
| 「Trae 设备头**两处**不同源」（H6） | **低估**：是**三套**——网关说 Windows（`CREFG-XX`/`Windows 11 Home China`/`Intel`），目录说 Mac（`MacBookPro18,3`/`macOS 27.0.1`） | `trae/routes.rs:1677-1721`、`model_list_upstream.rs:403,413` |
| 「逐模型上下文预算缺失」（trae 对照） | **降级**：catalog 缓存已经是逐模型 `(dev, max)`，`/v1/models` 按模型声明；真实缺口只剩**中间档**与逐模型覆盖开关 | `trae/catalog.rs`、`payload.rs:372-410` |
| 「探测输入规模是遗漏」 | **降级**：`MODEL-LIMIT-PROBE-PLAN.md` 明文规定最小请求体与固定 `PROBE_TEXT`，是**刻意设计**；应作为需求变更而非缺陷 | `docs/specs/MODEL-LIMIT-PROBE-PLAN.md` |
| 「find_icube_dc_entry 的 id 与私钥可能来自不同条目」 | **推翻**：refresh 路径走 `device_secret_by_device_id` 并断言 `device_id` 一致；Map 顺序确定（serde_json 无 preserve_order ⇒ BTreeMap） | `trae/icube.rs:759-772,881-955` |
| 「另一条线的 refresh 变体必失败，应删除」 | **推翻**：本仓账号库**按区域分家**，refresh_token 可能属于另一条产品线 ⇒ 它是**结构补偿**，不是照抄对方失败模式 | `trae/account.rs:1289-1400` |
| 「本仓没有任何只读复用客户端登录态的通道」（F1） | **推翻**：`auth_file.rs:369-400` 的 `import_from_auth_file_for()` 就在做这件事（含 `at_rest` 解锁）。缺的只是小浣熊/豆包两条平台的文件位置 | `auth_file.rs:369-400` |
| 「没有任何只读 CLI」 | **推翻**：`buddy-switch-server status` 已存在（`main.rs:436-453,488-492`）；真实缺口只是「没有覆盖外部平台/网关运行态的 doctor」 | `main.rs:436-453` |
| 「网关失败全是裸中文字符串」 | **推翻**：数据面错误体已带 `type`/`code`（`error.rs:298-320,430-437`）；裸串只在 core 管理面 | `error.rs:298-320,430-437` |
| 「429 判据三处没有一处文档说明差异」 | **推翻**：`MODEL-LIMIT-PROBE-PLAN.md:41-45` 正是三平台判据矩阵；真问题是**文档与代码已漂移**（402 换号的说法与 `qoder/routes.rs:1051-1081` 不符） | `MODEL-LIMIT-PROBE-PLAN.md:41-45` |
| 「本仓凭据卫生全面强于参考」 | **推翻**：`export_backup` 只做 strip 无「产出后再验」闸门（那层只在 `diagnostics`） | `backup.rs:249-256` |
| 「豆包两处 `pc_version` 不一致」 | **低估**：是**三套值**（网关 2.36.15 / 余额路径 2.32.6 + `doubao_pc_version=5.72.66` / UA `DoubaoDesktop/2.32.6`） | `external.rs:1796-1797`、`external_credits.rs:368-369,386` |
| 「WB/Trae/Qoder 都有在途闸门」 | **推翻**：Trae **无**闸门、Qoder 默认关闭 ⇒ 不能拿它当对照前提 | `trae/pool.rs`、`qoder/pool.rs` |
| 「签到失败三态（transient 优先于 failed）」 | **推翻**：那说的是保活刷新（`refresh.rs:104-120`）；签到实际是 success/already/error/轮空跳过四态 | `checkin.rs` |

---

## 6. 未取证清单

| 项 | 状态 |
|:--|:--|
| 本仓用户的**豆包凭据来源**（网页 cookie / 桌面客户端） | **未取证** —— 决定 B1/B2/E1 的方向 |
| 本仓用户是否装有豆包 / 小浣熊**桌面客户端** | **未取证** —— 决定 F1 与 E1 的价值 |
| `external.rs` 之外是否还有别处对 710022004 做了识别 | 已 grep 全 `crates/`，**0 命中**（除本文引用的 doubao 仓库） |
| 四个仓库的 `tests/` 逐条比对 | **未逐条读**，只看了各仓 `docs/` 的套件说明 |
| trae 仓库的 `solo-remote.ts` / `status-paths.ts`（合计 2266 行） | **未读** —— 与本仓 Trae 目录/状态实现重合，但不是本次缺口所在 |
| loomy 仓库 `src/vendors/loomy/` 的登录/会话细节（auth/login/xfyun 合计约 1700 行） | **未通读** —— 短信登录解密、会话失效判定未逐行核对 |
| **所有上游行为结论都来自参考的实测文档，本机未复现** | 包括 G1 的「小浣熊 balance 裸域 403」、loomy「未知 model 回落并扣分」、`200108` 解禁时长；本仓也未对上游实际发过请求 |
| 本仓 CI 门禁（`.github/workflows/`） | **未读** —— 「我们有没有类似 audit-architecture 的架构门禁」未取证 |
| trae 仓库 `docs/` 的 40+ 份文档（含逐版本 `DSH_0.2.x_RC*_SYNC.md`） | **未逐篇读** —— 只读了 `ANALYSIS_CONCLUSION` / `ARCHITECTURE_DECISION` / `CN_MODEL_DIRECTORY_EVIDENCE` / `IMPLEMENTATION_PLAN` |
| 四仓的 `package.json` peer 依赖与构建链 | **未读** —— 与本次功能缺口无关 |

### 6.1 一条**会阻塞实施**的前提：外部网关目前没有测试缝

对抗复核指出（我核实成立）：`external.rs` 的上游 URL **全是写死的**——

- 豆包：`doubao_url()` 拼死 `https://www.doubao.com`（`external.rs:1782-1805`）；
- Loomy / 小浣熊：常量字符串（`:29-31`）。

全仓**没有** base-url 覆盖、**没有** `httpmock`/`wiremock` 依赖、`external.rs` 也**没有注入点**。
⇒ 本报告里所有「mock 710022004 / mock 401 / mock brief_list」类验收判据**当前无法执行**。

**所以第 1 批之前应先做一件小事**（成本「小」）：给 `Provider` 加一个**仅测试可用**的上游 base URL
注入（`cfg(test)` 构造器或 env），并建一个 external 网关的 E2E 骨架（本地 mock 上游 +
`BUDDY_SWITCH_HOME` 隔离）。**没有这一步，后面所有带 mock 的验收都是空话。**

> 这也解释了为什么外部两个模块只有 4 个单测：**它们从一开始就没有可测的缝**。

---

## 7. 建议总表（按「收益 ÷ 成本」排，供排期）

| 批次 | 编号 | 事项 | 成本 | 为什么排这里 |
|:--:|:--|:--|:--:|:--|
| **第 0 批（前置）** | **A0** | 给外部网关加**测试缝**（可注入 base URL + mock 上游 E2E 骨架） | 小 | **没有它，下面所有带 mock 的验收都无法执行**（见 §6.1） |
| **第 1 批（今天）** | G2 | 轮换 token 落盘（一行） | 极小 | 确凿 bug，影响用户能否免于重贴 Cookie |
| | A11 | `retryable_status` 去掉 401/403/402、429 改冷却 | 极小 | 与本仓 `RISK-CONTROLS-DESIGN.md` 直接矛盾 |
| | A7 | `authorized()` 用 `constant_time_eq` | 极小 | 同仓既有标准未贯彻 |
| | A1′ | `finish_reason` 不再默认 `stop` | 极小 | 「成功但空回答」是用户可见的错 |
| | A12 | 豆包参数白名单放宽 | 极小 | 客户端多带一个字段就整轮失败 |
| **第 2 批（下周）** | A1 | 接上 `error_sniffer`（710022004 / 100002 / 200108） | 小 | 本仓已有探测器，只是没接 |
| | G1 | 实测小浣熊 balance 裸域，必要时改 www | 极小 | 一条只读探针即可判定 |
| | A13 | 豆包流收尾区分「正常结束 / 被掐断」 | 小 | 半截回答被当完整答案是已知事故 |
| | A14 + C2 | external 补 Host 回环校验（**纵深**，非高危） | 极小 | 复用 `api_guard::judge` 判据与文案 |
| | A10 | 外部通道可观测入口 | 小 | 现在答不出「为什么不能用」 |
| | **H6a** | **Trae 出站主机改用 `variant.agent_host`**（国际版现打到 CN 主机） | 小 | 本轮最严重：已有表没接上 |
| | **H1** | 「429 + 额度措辞」判据统一（WB 约 17h vs Trae 60s） | 小 | 同一形态两条产品线差 3 个数量级 |
| | **H2** | 小浣熊目录解析不把栏目名当模型 id | 小 | 现存缺陷 |
| | **H3** | Trae 网关 401 先刷新再换号（对齐 WorkBuddy） | 中 | 同一条规则没跨产品线复用 |
| | **H4** | 探测的输入规模档 + AuthDead 短路 | 小 | 省掉 N-1 次必然失败的请求 |
| | **H5** | Trae 工具调用截断不报 `tool_calls` | 小 | 会让客户端执行**残缺调用** |
| | **H6b** | Trae 设备/版本头统一到单一来源（现三套矛盾值） | 小 | 与 B 节同类 |
| | **D2′** | 上游直连目录按变体取 function（现写死 `chat_v3`） | 小 | TraeWork + 直连会列出调不通的模型 |
| **第 3 批** | A2 / A3 | 外部账号冷却（限流阶梯 + 额度平窗） | 中 | 需要新状态字段（`serde(default)` 兼容） |
| | A5 | 账本补 account / attempt 链 / 错因 | 小-中 | 产品线网关已有，外部缺 |
| | A6 | 余额失败负缓存 | 小 | 防止「重试把限流续命」 |
| | A4 | 按账号并发闸 + 最小间隔 | 中 | 两家实证都说并发是扳机 |
| | B1/B2/B4 | 豆包身份参数自洽 + `sec-ch-ua` + 版本号运行时读 | 极小-小 | 取决于凭据来源（未取证） |
| | **A17** | 冷路径读盘缓存 + `refresh_provider` 单飞 | 小 | 每个网关请求都读盘解析 JSON |
| | **A18** | 凭据型失败后短路（`needs_relogin` 不再反复刷新） | 小 | 作废 refresh 会「永动机」式重试 |
| | **A19** | 外部 `/v1/models` 复用产品线元数据形状 | 中 | 小浣熊目录本就带 params/tags |
| **第 4 批** | A8 | 目录与聊天入口同一份白名单 | 小-中 | 结构性（两处不同源） |
| | A9 | 补 `external*` 单测（现共 4 个） | 中 | 文档声称与测试覆盖的落差 |
| | A16 | 豆包 Cookie 轮换吸收 + 请求体字节预算 | 中 | 轮换不吸收会等 Cookie 彻底失效 |
| | **A20** | 外部通道机器可读错误码 | 小 | 现在全是裸中文字符串 |
| | **A21** | 前端轮询复用「可见性 + 失败退避」 | 小 | 本仓 `use-credit-auto-refresh.ts` 已有 |
| | B3 | per-account 设备标识 | 中 | 风控画像 |
| | **F1′** | 只补**小浣熊**这一条只读导入（通用能力 `auth_file.rs:369-400` 已有） | 小 | 原判「完全没有」被复核推翻 |
| | C1 | 写侧版本护栏 | 中 | 跨版本回滚保护 |
| **待取证后再定** | D2 | Trae 目录 function 归属 | — | 需真实清单 + 最小请求验证 |
| | E1 | 豆包目录动态发现 | 中 | 取决于用户是否装桌面端 |
| | **F2** | 小浣熊浏览器授权 + loopback 登录 | 大 | 省掉从 DevTools 抠 token；上游链路非官方 |

**明确不做**：见 §4（10 条否决）。

---

## 7.1 本轮暴露的两条元教训（下一轮调研照做）

1. **「同一个仓里两条产品线不一致」比「整体缺失」更值得找。**
   本轮最有价值的四条（**H6a 国际版打到 CN 主机**、A11 违反自己的风控规范、
   H1 的 429 判据差 3 个数量级、H2 的目录解析）都不是「外部有我们没有」，
   而是**本仓已经做对的地方没覆盖到新通道 / 没接到出站路径**。
   ⇒ 下一轮外部调研的第一问应该是「**它印证了我们哪条既有规范没贯彻**」，
   而不是「它有什么新奇功能」。

2. **「它踩过的坑」里，最有用的不是坑本身，而是它为了让坑不再复发而加的**机器判据**。**
   loomy 的 `conformance.ts`（声明了能力就必须有实现）、sensenova 的
   `audit-architecture.mjs`（core 里不许出现 vendor 字面量）、doubao 的
   「用真实录制流做 fixture」——这三条都是**用门禁代替记性**。
   本仓的门禁已经很密（14 个 `check-*`），缺的是**针对 external 这一块的那一道**（见 A9）。

---

## 7.2 第 1 批五条的落点清单（实施时直接照这个改）

> 只写**改哪里、改成什么、怎么验**。不动选号算法、不动协议层、不引入新依赖。

| 编号 | 文件 | 具体改动 | 验证 |
|:--|:--|:--|:--|
| **G2** | `crates/buddy-switch-core/src/modules/external_credits.rs:298-312` | 合并块里补两行：`account.credential = refreshed.credential.clone(); account.refresh_credential = refreshed.refresh_credential.clone();` | 新增单测：模拟刷新成功 → 重新 `load_store()` → 断言新 token 已在文件里 |
| **A11** | `crates/buddy-switch-gateway/src/external.rs:1141-1147` | `retryable_status` 删掉 `UNAUTHORIZED` / `FORBIDDEN` / `PAYMENT_REQUIRED`；`TOO_MANY_REQUESTS` 保留「换一次号」但**记一次冷却**（先只做不换号 + 立即返回，最小改动） | 单测：401/403/402/429 输入 → 断言 `retryable_status` 为 false；端到端：一个 401 账号不再被整池逐个试一遍 |
| **A7** | `crates/buddy-switch-gateway/src/external.rs:1992-2003` | 两处 `key.as_bytes() == state.api_key.as_bytes()` 换成 `crate::apikey::constant_time_eq(key.as_bytes(), state.api_key.as_bytes())` | 复用 `apikey::constant_time_eq` 已有单测；新增：Bearer 与 `x-api-key` 两条路径行为一致 |
| **A1′** | `crates/buddy-switch-gateway/src/external.rs:1379` | `acc.finish_reason.as_deref().unwrap_or("stop")` → 聚合为空（无 `choices` / 无 content）时返回错误而非合成 `stop` | 单测：喂一个 `{"code":"100002"}` 的 200 响应 → 断言得到错误，而不是 `finish_reason:"stop"` 的空补全 |
| **A12** | `crates/buddy-switch-gateway/src/external.rs:1505-1521` | 白名单改为**黑名单语义**：只拒绝 `tools` / `tool_choice` / `functions` 这类改语义的字段，其余未知字段忽略（不报 501） | 单测：带 `reasoning_effort` / `max_completion_tokens` / `user` 的请求不再 501；带 `tools` 仍 501 |

> **共同前提**：这五条都不改对外 wire（除 A11 让 401 不再静默换号——那是**修 bug**，
> 但要确认没有客户端依赖旧行为）。实施后跑 `cargo test -p buddy-switch-gateway` +
> `cargo test -p buddy-switch-core` + `npm run check:api`。

---

## 8. 一句话交接

> **该抄的是它们的「账号治理」：冷却阶梯、并发闸、风控码识别、持久化熔断、余额负缓存，
> 以及三条写死的凭据只读纪律。最该先做的六条：G2（轮换 token 落盘）、
> A11（不再对 401/403/402/429 换号接力）、A7（常量时间比较）、A1′（`finish_reason` 不默认 stop）、
> A12（豆包参数白名单）——以上「极小」成本；外加 **H6a（Trae 出站主机改用 `variant.agent_host`，
> 国际版现在打到 CN）**，它是本次发现的最严重一条。
> 本仓在产品线网关与协议层上已经比它们强（三协议、SSRF 加固、媒体生成、账本诚实、3202 个测试），
> 差距只在「覆盖到哪条通道」，不在「能力深度」。**
