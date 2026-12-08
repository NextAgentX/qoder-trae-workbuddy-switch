# Trae 插件对照审计：问题清单与修复路线

> 状态：只读历史（不再更新）—— 2026-12-07 一次性审计。审计完成，修复以后续 issue / 设计文档为准。
>
> 审计对象：`magpie-community/plugins` 的 `packages/trae`（下称“插件”）。
> 被审计项目：`D:\_03_WorkBuddy\workbuddy-switch` 的 Trae 网关，主要代码在
> `crates/buddy-switch-gateway/src/trae/` 与 `crates/buddy-switch-core/src/modules/trae/`。
> 代码基线：`5de75e14`（main）。行号会随代码移动，引用时以函数名为主、行号为辅。
>
> 证据边界：本报告基于**静态代码阅读 + 本机日志 / 抓包 / 客户端 SQLite**，没有运行真实上游复测，
> 没有修改任何源码。插件 README 自身也标注了部分行为“未在真实账号验证”；文中凡属插件声明、
> 本项目未复测的，均按“插件实测/声明”标注，不当作本项目已证实的事实。

| 项 | 值 |
|:--|:--|
| 审计日期 | 2026-12-07 |
| 代码基线 | `5de75e14`（main） |
| 证据类型 | 静态代码 + 本机日志 / 抓包 / 客户端 SQLite |
| 未执行 | 真实上游复测、付费探针、源码修改 |
| 结论边界 | 修完 A01/A02 仍需复测 `prompt_cache_pool_record`；插件自身部分行为未在真实账号验证 |

---

## 0. 执行摘要

**一句话结论：Trae 线路“缓存命中一直为 0”不是缓存开关没开，而是三层叠加：**

1. **请求构造错位**：同一账号在客户端 DB 里有两份模型清单，本项目读到了 SOLO 那份，却仍然向
   `chat_v3` 发请求；模型清单、function、预算三者不是一家人。抓包因此出现
   `function=chat_v3` + `model_name=…__dev` + `prompt_max_tokens=168000` + 无 `max_tokens`
   的混合体，上游返回 `prompt_cache_pool_record:null`、`cache_read_input_tokens:0`。
2. **上游没有给缓存池，或给了但没观测到**：`null + 0/0` 不能直接当成“真实 0% 命中”。插件把
   “0 读 + 0 写”视为 unknown，并用商业结算 `get_session_usage` 的 `extra_info.cache_read_token`
   回填；本项目两者都没有。
3. **统计与协议把 unknown 写成 0**：`to_openai()` 对 `Some(0)` 照发 0，
   `build_responses_usage()` 对未知强制 `unwrap_or(0)`，Codex 侧必然显示 0%；账本又只存
   `cachedTokens`，没有 `cache_creation` / `cache_unknown` / `credit`，页面无法解释“未知”。

**本机对照数据：**

| 线路 | 成功请求 | 输入 token | 缓存命中 | 命中率 |
|:--|--:|--:|--:|--:|
| Trae 请求日志（最近 200 条） | 166 | 40.2M | 0 | 0% |
| Trae 账本（跨日累计） | — | ≈2.1B | 0 | 0%（`cacheObserved=false`） |
| 主网关同机对照 | 182 | 87.5M | 86.67M | ≈99% |
| 主网关 `deepseek-v4.1-flash` | 175 | 86.17M | 85.90M | ≈99.7% |

同一个模型在主网关能到 99.7%，在 Trae 线路是 0，说明“模型本身能缓存”，Trae 这条路由是异常值。

**问题总量：14 项**（P0 3 项、P1 6 项、P2 5 项）。最高优先级是：

- **A01** 模型清单键 / function 错位；
- **A02** `prompt_max_tokens` / `max_tokens` / Max 语义错位；
- **A03** 缓存三态、结算回读、Responses 补零、账本 schema；
- **B03** 工具链兼容（4027 / 11148 的主要来源）；
- **B04** 错误码与冷却（把登录过期、工具历史错、企业 console 不支持都当限流）。

**不要承诺的事：** 即使修完 A01/A02，如果 `ep-…` 这个 Ark 端点本身没有 prompt cache pool，
仍然不会命中；那时应换模型/线路，而不是继续改统计。插件能做的，是把“0% 命中”降级成“未知”，
并用结算区分“真 0”和“未观测”。

---

## 1. 审计范围与方法

### 1.1 外部基线

插件 README 描述了 Trae CN / Trae Global 两个 provider 的完整上游契约，重点包括：

- 按模型逐个 function 尝试，遇到 4001 / 4023 / 1005 换 function 并记住；
- 每个模型用自己的 `max_tokens` / `prompt_max_tokens` / `__dev` / `__max`；
- 缓存读 `cache_read_input_tokens` + `cache_creation_input_tokens`，0/0 视为 unknown；
- 商业结算 `get_session_usage` 回填真实命中；
- 工具、图片、企业版、签到、错误码、模型清单、套餐过滤等大量细节。

参考：`https://github.com/magpie-community/plugins/tree/main/packages/trae`
（raw：`https://raw.githubusercontent.com/magpie-community/plugins/main/packages/trae/README.md`）。

### 1.2 内部证据

- 代码：`crates/buddy-switch-gateway/src/trae/`（`payload.rs`、`sse.rs`、`pool.rs`、`routes.rs`、
  `catalog.rs`、`model_list_upstream.rs`、`effort.rs`、`mod.rs`）；
  `crates/buddy-switch-core/src/modules/trae/`（`model_list.rs`、`checkin.rs`、`credits.rs`、
  `region.rs`、`account.rs`）；`crates/buddy-switch-core/src/modules/gateway_ledger.rs`；
  `crates/buddy-switch-gateway/src/protocol/responses.rs`。
- 运行数据：
  - `C:\Users\Jackey\.buddy-switch\trae\api_gateway_logs.json`（200 条环形日志）；
  - `C:\Users\Jackey\.buddy-switch\trae\gateway_ledger.cn.json`（跨日账本）；
  - `C:\Users\Jackey\.buddy-switch\trae\capture\trae_merged\20261117_105618_480_000_*`
    （请求 / 响应 / entry）；
  - `C:\Users\Jackey\.buddy-switch\gateway_logs.json`（主网关对照）；
  - `C:\Users\Jackey\AppData\Roaming\Trae CN\User\globalStorage\state.vscdb`
    （`ItemTable` 的模型清单键）。
- 配置：`C:\Users\Jackey\.buddy-switch\trae\api_gateway.json`（port 7864、
  `default_model=deepseek-v4.1-flash`、`max_mode=true`、`sticky_ttl_ms=1800000`、
  `max_rotate=3`）。

### 1.3 口径

- `cachedTokens = 0` 与 `null` 必须分开：0 是“明确未命中”，null 是“未观测”。
- `prompt_tokens` 包含缓存命中量；命中率 = `cached / prompt`，输出不参与分母。
- `prompt_cache_pool_record` 缺失 ≠ `null`：缺失是老上游没回报，`null` 是本次明确无池。
- 插件 README 的“0 read + 0 written = unknown”只适用于 Trae 按缓存价计费、但没给出可命名
  缓存字段的场景；它不是“所有 0 都是 unknown”的通用规则。

---

## 2. 插件契约基线（对照用）

| 领域 | 插件做法 | 本项目对应 |
|:--|:--|:--|
| function 选择 | 按模型在 `chat_v3 → solo_work_lite → solo_agent → solo_agent_lite → solo_coder → builder_v3 → builder` 中找第一个有 `__dev` 的；4001/4023/1005 换下一个并记住 | `function_for(variant)` 固定一个 function（`TraeMerged → chat_v3`） |
| 模型清单 | 一次 `batch_get_detail_param` 问所有 function；5 分钟缓存；空列表视为失败、保留上一份；按套餐 `identity_list` 过滤；企业 `config_source=2`、`status`、`usage` 过滤 | 读客户端 `state.vscdb` 单键；`catalog` 只问 7 个 function；`model_list_upstream` 只问 `chat_v3` |
| 请求模型名 | `config_name` / `model` + 该 function 条目里的 `__dev`；Max 用 `__max` | `name` / `name__dev`；Max 仍 `__dev` |
| 输出上限 | 每个 chat 都发该条目的 `max_tokens`；企业模型 2000 截断有续写 | 从不发 `max_tokens`；固定 `prompt_max_tokens=168000` |
| Max | `<id>-max` 单独列；`__max` + `max_tokens` + `user_message_context.model_info.prompt_max_tokens = window - max_tokens` | 只写 `is_max_mode=true`；无 `user_message_context`、无 `-max` 条目 |
| 缓存 | 读 `cache_read_input_tokens` / `cache_creation_input_tokens`；0/0 → `magpie_cache_unknown`；结算 `get_session_usage` 的 `extra_info.cache_read_token` 回填；会话累计、按轮取增量 | 只读 `cached`；0/0 有池仍算 0；无结算；Responses 强制 0 |
| 工具 | 原生 `tool_calls` + 同角色合并 + 空结果占位 + 图片结果搬到 user + `tool_choice:none` 历史转文本 + Kimi schema 重写 + 文本标签解析 + 截断 block → 502 + 并行结果连续 + 工具名大小写匹配 | 只做 `content` 数组化、`tool_calls → function_call`、丢无名 call；其余基本没有 |
| 图片 | `multimodal=true` 发 `image_url`；false 用 `[an image, which this model can't see]`；工具结果图片放下一轮 user | `/v1/models` 不下发 `supports_images`；Anthropic 默认丢图；工具结果图片不搬 |
| 错误码 | 401/1001/20101 → 401 + 重新登录；4008/1005/4011 → 429；1005 带 `extra.plan` → 403 + 模型级 6h；4245 → 企业 console 回退；其它 → 502 或 Trae 原状态 | 1005 一律 12h 账号冷却 + 429；AuthRejected/SessionDead/Business 全 429；无 1001/20101/4023/11148/4245 |
| 签到 | 15 位 device；优先用客户端 `storage.json` 的 `iCubeAuthInfo://icube-dc:<id>` 设备；`req_source:1`；claim 后读回 status；9095=今日已签、9074=设备被拒 | 自己的 `device::derive`；`code==0` 即成功；9095/9074 无特殊语义 |
| 企业版 | `config_source=2`、`is_custom_model`、`provider//config_name`、`enterprise_custom_hyper_params`、自定义 OpenAI 兼容端点直连、4245 回退 | `ClientModel` 不解析 `config_source`；无企业链路 |
| Global | `AIRegion` 选 SG/US，不同 host | 只有 `Cn` / `Global`，无 US/SG 选择 |
| 版本 | `x-ide-version 0.1.69 / 20260917` | `0.1.50 / 20260811`；`model_list_upstream` 又用 3.4.4 / 20260924 |

> 插件的部分结论（尤其企业 seat、Global enterprise console）README 自己标注“未在真实账号验证”；
> 本报告引用时按“插件声明”处理，不当作本项目必须复刻的确定行为。

---

## 3. 本机证据

### 3.1 缓存数据

`api_gateway_logs.json`（200 条环形日志）：

- 成功 166 条，成功请求 `promptTokens` 合计 40,182,407，`cachedTokens` 合计 0；
- 148 条 `cachedTokens=0`，18 条 `cachedTokens=null`（主要是 `minimax-m3.1-flash` 和后期
  `deepseek-v4.1-flash`）；
- 11-17 当天 117 条请求，其中 `deepseek-v4.1-flash` 103 条，全部是 0 或 null；
- 16:53 提交 `db4754a6 fix(gateway): 缓存命中统计区分未观测与明确未命中` 之后，
  18:44 的 deepseek 记录已经是 `null`（未知）；旧 0 是历史记录。

`gateway_ledger.cn.json`：

- 跨日累计 input 约 2.1B，cached 0；
- 所有天的 `cacheObserved=false`；
- 11-17 当天 117 请求、failed 1、input 29.4M、cached 0、observed false、watermark 18:44:55。

主网关 `gateway_logs.json`：

- 成功 182 条，prompt 87.5M，cached 86.67M（约 99%）；
- `deepseek-v4.1-flash` 175 条，86.17M / 85.90M（约 99.7%）；
- `minimax-m3.1-flash` 3 条，612k / 205k；`glm-5.3` 2 条，396k / 197k；
  `kimi-k3.1-pro` 2 条，367k / 364k。

### 3.2 抓包

请求 `20261117_105618_480_000_upstream.json` 关键字段：

- `function=chat_v3`
- `config_name=deepseek-v4.1-flash`
- `model=deepseek-v4.1-flash`
- `model_name=deepseek-v4.1-flash__dev`
- `is_max_mode=true`
- `prompt_max_tokens=168000`
- `max_tokens` 缺失
- `device_id` 15 位；`ide_version` 6 字符（代码常量约 0.1.50）；`ide_version_code` 8 字符
  （约 20260811）
- `session_id` 由 `body.prompt_cache_key` 派生
- `messages` 角色：developer > developer > user > developer > user
- `tools` 456 条；`tool_choice=auto`；`parallel_tool_calls=true`；`stream=true`

响应 `…_upstream_resp.ndjson` 关键字段：

- `event:metadata`：`session_id=…`、`prompt_cache_pool_record:null`
- `timing_cost.provider_model_name=ep-…`、`cluster=normal_context`
- `output.response="OK"`
- `token_usage`：`prompt_tokens=182098`、`completion_tokens=2`、`total_tokens=182100`、
  `cache_creation_input_tokens=0`、`cache_read_input_tokens=0`、`reasoning_tokens=0`
- `done.finish_reason="stop"`

这轮是“首请求”，`null` 本身可能是正常的；但同一台机器上 103 次 deepseek 请求全 0/0，
账本 2.1B/0，说明不是首轮冷启动能解释的。

### 3.3 客户端模型清单与读取 bug

DB：`C:\Users\Jackey\AppData\Roaming\Trae CN\User\globalStorage\state.vscdb`，表 `ItemTable`。

同一账号存在两份键：

| 键 | 分组 | 说明 |
|:--|:--|:--|
| `uid:AI.agent.model.model_list_map`（冒号） | `solo_agent=23`、`solo_agent_lite=21`、`solo_work_lite=20`、`solo_work_remote=20`、`solo_coder=12`、`solo_design_lite=2`、`solo_design_remote=2`、`agent=7` | SOLO 分组，去重后 35 个唯一模型 |
| `uid_AI.agent.model.model_list_map`（下划线） | `builder=8`、`builder_v3=10`、`chat_v3=20`、`code_reviewer=2`、`code_review_summary=2`、`refactor=4`、`solo_agent=20` | IDE 分组 |

`read_key_from_db`（`model_list.rs` 约 416–454 行）的 SQL 没有 `ORDER BY`，
`prefer_uid` 用 `.find` 取第一条匹配键；`key_belongs_to_uid`（约 470–473 行）只认 `:` 或 `_`，
不区分产品 / function。本机 rowid 顺序先命中 `uid:` 那份 SOLO 清单。

`model_list.rs` 的 `ClientModel` 有 `multimodal`、`context_window`、`context_window_max`、
`prompt_max_tokens`、`efforts`，但**没有** `max_tokens`，也**没有** `config_source`。
`parse_model` 逐字段容错，但 `max_tokens` 被丢弃。

`function_for`（`crates/buddy-switch-gateway/src/trae/mod.rs:138–146`）：

- `TraeWork | Global → solo_work_lite`
- `Trae | GlobalTraeCode | TraeMerged | GlobalTraeMerged → chat_v3`

用户日志 `variant=trae_merged`，所以发 `chat_v3`。

`servable_entries`（`payload.rs:321–349`）：找不到 `function_for(variant)` 对应分组时，
直接 `dedupe_entries(list)` 返回全分组并集。因为冒号键没有 `chat_v3`，`/v1/models`
列出 35 条并集，而不是 `chat_v3` 的 20 条。

- **并集-only（18 条，可能不在 chat_v3 清单、是否可调未逐一实测）**：
  `Kuka-T, glm-5.4, minimax-m4, kimi-k3.1-pro-highspeed, kimi-k3.1-pro, minimax-m3.1-flash,
  qwen4-max, Doubao-Seed-2.0-Code, glm-5.1, glm-5v-turbo, glm-5, DeepSeek-V4-Flash,
  DeepSeek-V4-Pro, kimi-k2.6, kimi-k2.5, minimax-m2.7, qwen-3.6-plus, qwen-3.5`。
- **chat_v3-only（3 条，当前 `/v1/models` 会漏掉）**：
  `glm-5.2, DeepSeek-V4-Flash-Official, kimi-k2.8-preview`。
  `glm-5.2` 和 `DeepSeek-V4-Flash-Official` 在静态兜底 `MODEL_NAMES` 里有，但因为
  `groups` 非空，静态兜底不生效。

### 3.4 模型条目差异（`deepseek-v4.1-flash`）

| 字段 | 冒号 `solo_work_lite` | 下划线 `chat_v3` |
|:--|:--|:--|
| `max_mode` | `false` | `true` |
| `max_tokens` | `32000` | `64000` |
| `prompt_max_tokens` | `168000` | `936000` |
| `context_window_tokens` | 空 | `dev=116000`、`max=1000000` |
| `multimodal` | `true` | `true` |
| `model_type` | — | `reasoning_model` |
| `efforts` | `[]` | `light, high, extra_high`，默认 `high` |
| `config_source` | `1` | `1` |
| `custom_config.native_function_call` | — | `true` |
| `features.context_windows` | — | `dev_context=116000`、`max_context=1000000` |
| `consumption_rate` | — | `0.12` |

抓包里的 `168000` 对应 SOLO 条目，不是 `chat_v3` 的 `936000`；抓包没有 `max_tokens`，
而 `chat_v3` 条目是 `64000`；抓包的 `__dev` 与 `is_max_mode=true` 是混合体。

### 3.5 根因链

```text
读客户端 DB 第一条 uid 键
  → 拿到 SOLO 清单（无 chat_v3 分组）
  → function_for(TraeMerged)=chat_v3
  → servable_entries 找不到 chat_v3，回落 35 条并集
  → 请求仍发 chat_v3
  → 预算用 SOLO 的 168k，不是 chat_v3 的 936k
  → max_tokens 64k 没发，model_name 仍 __dev
  → 上游把请求当成非标准 lite / 混合体
  → prompt_cache_pool_record:null、cache_read_input_tokens:0
  → 网关把 0 当命中、把 unknown 写成 0
  → 页面 / Codex 永远是 0%
```

这条链是**目前最像“缓存池不给”的根因**，但不是唯一可能：`ep-…` 端点本身没有缓存池、
Trae 对该模型/账号不启用缓存、`__max` 是 Max 必需，这三项仍未验证。

---

## 4. 问题总表

| ID | 优先级 | 问题 | 核心证据 | 影响 |
|:--|:--:|:--|:--|:--|
| A01 | P0 | 模型清单键 / function 错位 | `model_list.rs:416`、`mod.rs:138`、`payload.rs:326` | 清单、function、预算三错位；缓存池不挂 |
| A02 | P0 | 预算与 Max 语义错位 | `model_list.rs:92`、`payload.rs:673` | 输出截断、Max 失效、`length` 不可判 |
| A03 | P0 | 缓存三态 / 结算 / 账本 | `sse.rs:128`、`responses.rs:1187`、`gateway_ledger.rs:518` | 0 与 unknown 不分；Codex 永远 0% |
| B01 | P1 | 模型条目字段缺失 / 套餐过滤 | `model_list.rs:543`、`payload.rs:171` | 列出不可用模型、图片能力不宣传、1005 |
| B02 | P1 | 清单来源覆盖不足 / 命名不一致 | `catalog.rs:211`、`model_list_upstream.rs:86` | 漏模型、上下文错、版本闸门 |
| B03 | P1 | 工具链兼容缺口 | `payload.rs:702`、`sse.rs:262` | 4027 / 11148 / 工具调用变文本 |
| B04 | P1 | 错误码与冷却 | `pool.rs:224`、`credits.rs:1236` | 登录过期/工具错/企业 console 都当限流 |
| B05 | P1 | SSE 收尾与 usage | `sse.rs:262`、`sse.rs:284`、`sse.rs:67` | 空回复、重复思考、早停、用量盲 |
| B06 | P1 | 签到设备与状态 | `checkin.rs:218`、`checkin.rs:164` | 假成功、反复 claim、9074 |
| C01 | P2 | Global 无 US/SG 选择 | `region.rs` 只有 Cn/Global | US 账号打错 host |
| C02 | P2 | 思考档位默认关闭 | `effort.rs:53` 默认 false | 配了不生效 |
| C03 | P2 | 版本号三处不一致 | `mod.rs:89`、`model_list_upstream.rs:81` | 新模型被版本闸门挡住 |
| C04 | P2 | 企业版链路缺失 | `model_list.rs` 无 `config_source` | 企业 seat 不可用 |
| C05 | P2 | 上下文口径跨 function 合并 | `catalog.rs:122` | 客户端按错窗口压缩 |

---

## 5. P0 问题详情

### A01 模型清单键选错，function / 清单 / 预算错位

**现象**

- 同一账号在 `state.vscdb` 有两份清单；本项目读第一条，拿到 SOLO 那份。
- `TraeMerged` 固定发 `chat_v3`；SOLO 清单没有 `chat_v3`，`servable_entries` 回落并集。
- 结果是 `/v1/models` 35 条，其中 18 条不在 chat_v3；chat_v3 的 3 条反而没列。
- 请求仍然发 `chat_v3`，预算却用 SOLO 的 168k；`model_name` 是 `__dev`，没有 `max_tokens`。

**插件做法**

- 按模型逐个 function 试：`chat_v3` → `solo_work_lite` → `solo_agent` → `solo_agent_lite`
  → `solo_coder` → `builder_v3` → `builder`；遇到 4001/4023/1005 换下一个并记住。
- 模型名、`max_tokens`、`prompt_max_tokens` 都取“该 function 的 `__dev` 条目”。

**影响**

- 客户端看到不可调的模型，选中就 4001/1005；
- 真正能调的 3 条不出现；
- 请求预算与条目不一致，上游可能不挂缓存池；
- 这是缓存 0 的第一层根因，也是“看得见、调不动”的直接来源。

**修复方向**

1. 读键时优先选“包含 `function_for(variant)` 分组”的那份；两份都不含时，再选覆盖模型最多的
   一份，并在日志里写明。
2. 建立 `model → function` 映射，不再一个产品线绑死一个 function。
3. `servable_entries` 找不到分组时**不要回落到全分组并集**；应返回空并告警，或只返回静态兜底，
   绝不把不可调的模型列出去。
4. 请求侧用同一份映射决定 function、`config_name`、`model_name` 和预算。

**验收**

- `/v1/models` 对 `TraeMerged` 返回 chat_v3 的 20 条 + 补齐 3 条 chat_v3-only；
- 18 条 union-only 不再出现；
- 抓包 `function=chat_v3` 时，`prompt_max_tokens` 是 936000、`max_tokens` 是 64000、
  `model_name` 是 `__dev` 或 `__max`（按 Max 状态），三者与 chat_v3 条目一致。

---

### A02 预算与 Max 语义错位：`prompt_max_tokens` 不是输出上限

**现象**

- `model_list.rs:92` 把 `prompt_max_tokens` 注释成“单次回复上限”，`parse_model` 也只读这个字段；
  `ClientModel` 没有 `max_tokens`。
- `payload.rs:673–686` 固定写 `prompt_max_tokens=168000`；即使 Max Mode 也一样；从不写 `max_tokens`。
- `is_max_mode` 只在配置 `max_mode=true` 且 `catalog` 的 `max > dev` 时注入；`model_name` 仍是 `__dev`。

**插件做法**

- `max_tokens` 才是输出上限，每次 chat 都发；`prompt_max_tokens` 是提示预算。
- Max 用 `__max` 模型；发 `max_tokens` + `user_message_context.model_info.prompt_max_tokens
  = window - max_tokens`；把 Max 作为 `<id>-max` 单独列，用 `__max` 的 `max_tokens`。
- `finish_reason` 的 `max_tokens` 映射为 `length`；按发送的 `max_tokens` / reasoning 数判断
  “实际被截但上游说 stop”。

**影响**

- 输出上限完全不受控；长回复被截，agent 以为完成；
- `finish_reason=length` 不可判，工具调用可能截断；
- Max 模式只发了 `is_max_mode`，没有 `__max` 和 `user_message_context`，上游可能不按 Max 计费/路由；
- 缓存池的挂载条件可能依赖正确的模型/预算组合，当前是混合体。

**修复方向**

1. `ClientModel` 增加 `max_tokens`；`prompt_max_tokens` 保留为提示预算，改注释。
2. 请求按条目发 `max_tokens` / `prompt_max_tokens`，不再全局 168k。
3. Max 模式切 `__max`，补 `user_message_context.model_info.prompt_max_tokens`；
   `/v1/models` 增加 `<id>-max` 条目。
4. `finish_reason` 增加 `length` 推断；截断的 tool call 不发送。

**验收**

- 抓包普通请求：`max_tokens=64000`、`prompt_max_tokens=936000`（以 chat_v3 条目为准）。
- 抓包 Max 请求：`model_name=…__max`、`max_tokens=…`、`user_message_context.model_info.prompt_max_tokens
  = window - max_tokens`。
- 构造 `max_tokens=16` 的回复，`finish_reason` 必须是 `length`，不是 `stop`。

---

### A03 缓存三态、结算回读、Responses 补零、账本 schema

**现象**

- `TokenUsage` 只有 `cached: Option<u64>`，没有 `cache_creation_input_tokens`。
- `cached_tokens_of` 读 `prompt_cache_hit_tokens`、`prompt_tokens_details.cached_tokens`、
  `cache_read_input_tokens`、`cached_tokens`；不读 `cache_creation_input_tokens`。
- `resolve_cache_observation`：`(Some(0), Some(true)) → Some(0)`，即“有池 + 0/0”仍算真实 0。
- `to_openai()` 对 `Some(0)` 照发 `cached_tokens: 0`；`build_responses_usage()` 对未知
  `unwrap_or(0)`，Codex 永远 0%。
- 全仓没有 `get_session_usage`；Trae 目录没有 `cache_creation_input_tokens`；
  没有 `magpie_cache_unknown`。
- `gateway_ledger.rs:518` 只读 `cachedTokens`；没有 `cache_creation` / `cache_unknown` / `credit`。

**插件做法**

- `cache_read_input_tokens` / `cache_creation_input_tokens` 有值就按该名字上报；
- 没有缓存字段 → `magpie_cache_unknown:true`；
- 0 read + 0 written 也算 unknown，因为 Trae 按缓存价计费；
- 商业结算 `/api/v1/commercial/get_session_usage` 的 `extra_info.cache_read_token` 在
  `token_usage` 未命名 cache read 时填 `cached_tokens`；
- 结算按会话累计，一轮报的是相对上次读取的增量；首轮无基线时，只有在记录仅含本轮
  prompt/reply 时才可直接当本轮值；
- 结算读有 2s 超时；流式结束最多等 400ms，非流式 2.5s。

**本机证据**

- 抓包：`prompt_cache_pool_record:null`、`cache_creation_input_tokens:0`、
  `cache_read_input_tokens:0`、`prompt_tokens=182098`。
- 11-17 当天 103 次 deepseek 全 0/0；18:44 之后日志写 null，是“未知”而不是“0”。
- 98 条 0 与账本 `cacheObserved=false` 并存，说明日志/账本的聚合时机可能不是同一份快照；
  具体机制未完全确认，修复时应以一次完整重算为准，不要据此断定“0 一定被算作观测”。
- 主网关同模型 86.17M / 85.90M，说明模型能缓存，Trae 线路异常。

**影响**

- 真实命中被写成 0；未知也被写成 0；
- 账本无法区分“明确未命中 / 未观测 / 有结算但流里没报”；
- Codex 侧 0% 无法解释，用户以为缓存坏了。

**修复方向**

1. `TokenUsage` 增加 `cache_creation: Option<u64>`；`0 read + 0 written` → `None`；
   有池但只有 0/0 也不要说“真实 miss”。
2. 增加 `magpie_cache_unknown` 或内部 `cache_observation: Unknown|Miss|Hit`；
   管理面/账本保留三态。
3. 接入 `get_session_usage`，按 `session_id` 维护上次结算基线，取增量；
   结算失败保持 unknown，不要补 0。
4. `Responses` 协议若必须输出 0，至少在管理面带 `cache_unknown` 标记；
   不要把 0 当成“已命中 0”。
5. `gateway_ledger` 增加 `cache_creation`、`cache_observed`、`cache_unknown`、`credit`；
   前端命中率分母只用已观测请求。

**验收**

- 重复同一前缀的请求，抓包 `prompt_cache_pool_record` 非 null 且 `cache_read_input_tokens>0`
  时，日志/账本显示真实命中。
- 只有 0/0 且无结算时，日志 `cachedTokens=null`、账本 `cacheObserved=false`，
  页面显示“未知”而不是 0%。
- 结算可用时，`cached_tokens` 与 `extra_info.cache_read_token` 的增量一致（允许一轮延迟）。

**边界**

- 如果修完 A01/A02，`prompt_cache_pool_record` 仍是 null，说明这个 `ep-…` 端点本身没有缓存池；
  换模型/线路比继续改统计更有效。
- 插件 README 也承认 Trae Global 的商业结算 host 未知；Global 可能永远没有结算回读。

---

## 6. P1 问题详情

### B01 模型条目字段缺失与套餐过滤

**现象**

- `parse_model` 只读 `context_window_size.default/max`，不读 `context_window_tokens.dev/max`；
  chat_v3 条目用的是后者（116k/1M），所以 `ClientModel.context_window` 是 `None`。
- `multimodal` 在 `model_list.rs:543` 已解析；但 `payload.rs:171` 的注释说“客户端清单没有
  任何多模态字段”，`model_entry` 调 `model_capability::apply(..., None)`，`/v1/models`
  不下发 `supports_images`。
- `ClientModel` 没有 `display_contact_config`（套餐 `identity_list`）、`status`、`config_source`、
  `usage`、`is_custom_model`。
- `/v1/models` 没有 `capabilities`（reasoning/toolcall/temperature/attachment/modalities）、
  没有 `variants` / `reasoning_effort` 选项、没有 `-max` 条目。

**插件做法**

- 按 `display_contact_config.access.data.identity_list` 与 `ide_user_ent_usage` 的套餐过滤；
  Free 0 / Pro 1 / Pro+ 2 / Ultra 3 / Trial 4 / Lite 5 / Express 100。
- 排除 `status:false`、`usage != chat_completion`、`config_source=3` 的个人自定义槽；
  列出 `config_source=2` 的企业内置模型。
- `multimodal=true` 发 `image_url`；false 用 `[an image, which this model can't see]`。
- 每个模型声明 `capabilities.reasoning/toolcall/temperature/attachment` 和输入/输出模态；
  思考档位作为 `variants`。

**影响**

- 列出套餐外模型 → 1005 → 账号 12h 冷却；
- 多模态模型不宣传图片，客户端不显示上传入口；非多模态模型收到图片时没有占位，可能 4027；
- 客户端不知道模型是否支持工具/思考，Codex/Claude Code 的 UI 退化。

**修复方向**

1. `ClientModel` 增加 `context_window_tokens`、`max_tokens`、`status`、`config_source`、
   `display_contact_config`、`usage`、`is_custom_model`、`provider`。
2. 读套餐并过滤；读不到套餐时不误杀（插件：读不到就不过滤）。
3. `model_entry` 用 `multimodal` + `effort` 生成 `supports_images` / `capabilities` /
   `variants`；不要传 `None`。
4. 非多模态模型的图片替换成占位文本；工具结果图片按插件规则搬到下一轮 user。

**验收**

- `/v1/models` 的模型数量与套餐一致；选中任意一条都不会 1005。
- 多模态模型条目有 `supports_images:true`；非多模态模型收到图片时 prompt 里出现占位文本。
- 思考档位在 `/v1/models` 中出现，且选择后请求里真的带 `model_info.reasoning_effort_level`。

---

### B02 清单来源覆盖不足与命名不一致

**现象**

- `catalog.rs:211` 只问 `builder / builder_v3 / chat_v3 / code_reviewer / code_review_summary /
  refactor / solo_agent`，缺 `solo_work_lite`、`solo_coder`、`solo_agent_lite`、`solo_design*`。
- `model_list_upstream.rs:86` 只请求 `chat_v3`，6 小时缓存，IDE 3.4.4 / 20260924。
- 插件一次 `batch_get_detail_param` 问所有 function，5 分钟缓存，0.1.69 / 20260917；
  空列表视为失败、保留上一份。
- `model_config` 的别名表是手写的，未覆盖官方改名（DeepSeek-V4-Flash / Official / V4.1）；
  插件取“多数清单一致的名字”。

**影响**

- 只在 `solo_coder` / `solo_agent` 里的模型没有上下文，`TraeWork` 的 `solo_work_lite`
  目录不准；
- headless 部署的 `/v1/models` 缺 solo/builder 模型；
- 版本闸门可能挡住新模型；
- 官方改名后 `config_name` / `model_name` 可能发错。

**修复方向**

1. `catalog` 增加所有 function；`model_list_upstream` 改为 batch / 多 function。
2. 缓存 TTL 与插件对齐（5 分钟）或至少可配置；空列表保留上一份，不要打空。
3. 版本常量统一到一处；`model_list_upstream` 与 chat 使用同一版本。
4. 模型名取“多数清单一致”的名字；别名表只做兜底。

**验收**

- `/v1/models` 覆盖 `solo_work_lite` / `solo_coder` / `solo_agent` / `chat_v3` / `builder_v3`。
- 上游返回空列表时，界面保留上一份并提示“本次未读到”，而不是清空。
- 官方改名条目仍能发对 `config_name`。

---

### B03 工具链兼容缺口

`normalize_messages`（`payload.rs:702–743`）、`normalize_tool_choice`（746–790）、
`normalize_tools`（793–826）只做了最基础的三件事：`content` 数组化、
`tool_calls → function_call`、丢无名 call。插件已验证的以下点都缺：

| 点 | 插件行为 | 本项目 | 后果 |
|:--|:--|:--|:--|
| 文本工具标签 | 解析 GLM `<tool_call>name<arg_key>…`、Kimi/Qwen `<function=…>`、Anthropic `<function_calls>`、转义引号、`<tool_call name="bash">`、无 `</tool_call>` 的整段 JSON | 只处理原生 `tool_calls` | 工具调用变正文，agent 不执行 |
| 截断 block | 截断 → 502，让网关重试 | 半截当正文/调用 | agent 收到坏调用 |
| 空 tool result | 补 `(no output)` | 不补 | 4027 |
| 图片 tool result | 改 `(the result's image follows)`，图片放下一轮 user | 不搬 | 4027 / 图片丢 |
| 孤儿 tool result | 丢了 call 就连 result 一起丢 | 只丢 call，result 留下 | 11148 |
| `tool_choice:none` | 历史 call/result 转文本 | 只删 `tools` | summary 请求 4027 |
| 同角色连续 | 合并 | 不合并 | 部分模型拒绝 |
| 并行结果连续 | 保证连续 | 保持客户端顺序 | 11148 |
| Kimi schema | 重写 `$ref`/`enum`/`anyOf` | 只把 `parameters` 转字符串 | 4027 |
| 工具名大小写 | `Read` → `read` | 原样 | agent 找不到工具 |
| 截断 tool call | 不发送，`finish_reason=length` | 照发 | agent 停在坏调用 |

**影响**

- Codex/Claude Code 的空工具结果、图片结果、summary 请求会 4027/11148；
- GLM/Kimi 的文本工具调用完全跑不动；
- Kimi 的 schema 直接被拒；
- 截断调用会让 agent 停在一个不完整的工具调用上。

**修复方向**

1. 先补“空 result / 孤儿 result / 图片 result / `tool_choice:none`”四个最高频。
2. 加文本标签解析器（GLM、Kimi/Qwen、Anthropic 三种格式）；截断 block 返回 502。
3. 补 Kimi schema 重写、同角色合并、并行结果连续、工具名匹配。
4. 截断 tool call 在 `finish_reason=length` 时丢弃。

**验收**

- 空 result、图片 result、summary 请求各跑一条真实工具链，不出现 4027/11148。
- GLM/Kimi 各跑一条文本工具调用，能还原成原生 `tool_calls`。
- 故意截断 `max_tokens`，客户端收到 `length` 且没有坏调用。

---

### B04 错误码与冷却

**现象**

- `classify_solo`（`pool.rs:214–258`）只识别 1005/4001/4027/4008/401/403/429/404/5xx/0；
  没有 1001、20101、4023、11148、4245。
- `client_error_of_kind`（`pool.rs:113–135`）把 `PlanLimit` / `SoftRate` / `SessionDead` /
  `AuthRejected` / `Business` 全部映射 `SoftRate`（对外 429）。
- `credits.rs:1236–1238`：HTTP 200 + code 1005 直接 `("PlanLimit", 43_200)`（12 小时）。
- 没有解析 `extra.plan`；`SoloEvent` 只有 `error_code` / `error_message`。

**插件映射**

| Trae 回答 | 插件给客户端 |
|:--|:--|
| 401 / 1001 / 20101 | 401 + 标记重新登录 |
| 4008 / 1005 / 4011 | 429 |
| 1005 带 `extra.plan` | 403“模型不在套餐”，模型从该账号清单移除 6 小时，不冷却账号 |
| 4023 | 换 function 再试 |
| 11148 | 并行 tool 结果没连上（工具历史错误） |
| 4245 | 企业 console 不能聊，回退 consumer |
| 其它 | 502 或 Trae 原状态 |

**影响**

- 登录过期被当限流，客户端不会提示重新登录；
- 工具历史错误被当限流，重试同一个坏请求；
- 一个 Ultra 模型被 Free 账号选中，整个账号被停 12 小时；
- 企业 console 不支持聊天时无限重试。

**修复方向**

1. 增加 1001/20101/4023/11148/4245 的识别；401 类返回 401，并标记账号重新登录。
2. 1005 解析 `extra.plan`：plan → 403 + 模型级 6h 排除；quota → 429 + 账号冷却。
3. `11148` 返回 400/502（工具历史错误），不要 429；让客户端修历史或网关重写。
4. `4245` 企业 seat 回退 consumer gateway。

**验收**

- 1001/20101 的流内错误 → HTTP 401，账号卡片出现“需重新登录”。
- 1005 + `extra.plan` → 403，账号仍可用，只有该模型 6h 不可选。
- 11148 → 400/502，不触发账号冷却。

---

### B05 SSE 收尾与 usage

**现象**

- `parse_event`（`sse.rs:262–270`）只在 `output`/`thought` 里读 `response` / `thought`；
  不读 `content`、`message`、`delta`、无事件名文本。
- `reasoning_content` 只读字段；不提取正文里的 `{"reasoning_content": …}`；不去重。
- `done.finish_reason` 原样透传；不把 `max_tokens` 映射 `length`；不按 `max_tokens` 检测截断。
- `to_openai()` 不输出 `completion_tokens_details.reasoning_tokens`，不输出 `usage.credit` /
  `credits`。
- `gateway_ledger` 不存 `cache_creation` / `cache_unknown` / `credit`。

**插件行为**

- `output` 的 `response`/`content`、`message`、`delta`、无事件名文本都算答案；
- `{"reasoning_content": …}` 对象算 reasoning；重复 reasoning 只发一次；
- `finish_reason` 的 `max_tokens` → `length`；按 `max_tokens` / reasoning 数判断实际截断；
- `reasoning_tokens` → `completion_tokens_details.reasoning_tokens`；
- `credits_by_source` → `usage.credit` / `usage.credits`。

**影响**

- 某些模型/端点返回空回复；
- reasoning 重复，客户端看到双倍思考；
- agent 把截断当完成，提前结束；
- 客户端看不到 reasoning token 和单请求积分。

**修复方向**

1. 扩展 `parse_event` 的字段/事件名。
2. 提取正文 reasoning 对象；按内容/序号去重。
3. `finish_reason` 映射 + 截断检测。
4. `to_openai` 补 reasoning/credit；账本补字段。

**验收**

- 构造 `content`/`delta`/无名事件三种响应，正文不丢。
- 重复 reasoning 帧只输出一次。
- `max_tokens=16` 的回复收到 `length`；usage 里有 reasoning_tokens 和 credit。

---

### B06 签到设备与状态

**现象**

- `claim`（`checkin.rs:198`）`ok = code == Some(0)`；没有读回 status。
- `probe_status`（`checkin.rs:143`）只做预检；claim 后不验证 `checked_in`。
- 9095 / 9074 没有特殊语义；`code != 0` 即失败。
- 使用 `device::derive` 自己的设备，不读客户端 `storage.json` 的
  `iCubeAuthInfo://icube-dc:<id>`。
- body 没有 `req_source:1`；没有 `extra_credits`。

**插件行为**

- 15 位 device；优先用客户端同一账号的 `storage.json` 设备；`req_source:1`；
- claim 后读回 status；`code 0` 但 status 没变 → `ineligible`，不是 `claimed`；
- 9095 = 今日已签（`done` / `ineligible`），9074 = 设备被拒（换客户端设备 / 15 位 id）；
- `extra_credits` 优先于 `credits`。

**影响**

- 假成功：实际没签到，界面显示成功；
- 9095 被记成失败，反复 claim；
- 9074 反复重试，增加风控；
- 用错设备，客户端能签、网关不能签。

**修复方向**

1. claim 后读 status；只有 `checked_in=true` 才算 `claimed`。
2. 9095 → `done`；9074 → `ineligible`，当日不再 claim。
3. 读客户端 `storage.json` 的设备，匹配同一账号；读不到再用自己的。
4. body 加 `req_source:1`；解析 `extra_credits`。

**验收**

- 已签到账号：返回 `done`，不再 claim。
- 9074：返回 `ineligible`，当日不重试；换客户端设备后成功。
- claim code 0 但 status 未变：返回 `ineligible`，不显示成功。

---

## 7. P2 问题详情

### C01 Global 无 US/SG 选择

`region.rs` 只有 `Cn` / `Global`，没有 `AIRegion`、`api-us-east`、`coreva-normal`。
插件按登录返回的 `AIRegion` 选 SG/US：US 用 `coreva-normal.trae.ai`，SG 用
`coresg-normal.trae.ai`。项目里 US 账号会打到 SG host，模型请求和 usage 都可能失败。

**修复**：登录结果保存 `AIRegion` / auth host；请求按区域选 host；usage 也按区域。

### C02 思考档位默认关闭

`effort.rs:53–69` 的 `BUDDY_SWITCH_TRAE_REASONING_EFFORT` 默认 false；但 `/v1/models`
仍然给模型补 `reasoning_effort` options。用户选了档位，请求里不会注入
`model_info.reasoning_effort_level`，等于“看得见、配了不生效”。插件默认就映射
`low/high/xhigh` → `light/high/extra_high`，`max` 也处理。

**修复**：默认开启，或至少在 `/v1/models` 不宣传档位；`medium` 的映射要按条目声明，
不要一律降到 `light`。

### C03 版本号三处不一致

`TRAE_IDE_VERSION=0.1.50 / 20260811`；插件是 `0.1.69 / 20260917`；
`model_list_upstream` 又用 `3.4.4 / 20260924`。Trae 按客户端版本决定给不给新模型；
客户端 DB 已有 `glm-5.4`、`kimi-k3.1`，项目可能拿不到。

**修复**：版本常量集中到一处；chat / 模型清单 / 签到使用同一套；跟随客户端升级。

### C04 企业版链路缺失

`ClientModel` 不解析 `config_source`；没有 `is_custom_model`、`provider`、`model_detail_list`；
没有 `enterprise_custom_hyper_params`；没有自定义 OpenAI 兼容端点直连；没有 4245 回退。
插件支持 `config_source=2`、`provider//config_name`、企业 hyper params、直连 `base_url`、
401/403 后回退 `llm_utils_chat`。

**影响**：企业 seat 的内置模型/自定义模型不可用；企业 console 不能聊时无限重试。

**修复**：按插件契约补；注意插件 README 自己标注“未在真实企业 seat 验证”，先做灰度。

### C05 上下文口径跨 function 合并

`catalog.context_for` 按模型名跨 function 合并 `dev/max`；`max_mode_window` 对所有
`max > dev` 都注入 Max。插件只对 `WIDENED`（实测能服务超过 dev 的模型）用 `max`，
其它用 `dev`；`chat_v3` 的 deepseek 是 116k，`catalog` 给 200k。

**影响**：客户端按 200k 压缩，实际 116k 就 400；或者 Max 注入到不该 Max 的模型。

**修复**：按 function 存上下文；只在有实测证据时用 `max`；`client_safe_window` 继续保守。

---

## 8. 修复路线图

| 阶段 | 范围 | 退出标准 |
|:--|:--|:--|
| 0. 取证与护栏 | 固化抓包字段（`function` / `prompt_max_tokens` / `max_tokens` / `model_name` / `prompt_cache_pool_record` / `cache_creation` / `cache_read` / `finish_reason`）；给 A01/A02/A03 加回归测试 | 每次请求能在日志里看到上述字段；测试能复现当前 0 |
| 1. 请求正确性 | A01 + A02 | `/v1/models` 与 chat_v3 20 条一致；抓包预算/模型名/Max 与条目一致 |
| 2. 缓存可解释 | A03 + B05 的账本部分 | 0/unknown/miss/hit 四态可分；结算可用时能回填 |
| 3. 兼容与稳定 | B01 / B02 / B03 / B04 / B06 | 1005 预过滤；工具链 4027/11148 清零；1001/4023/11148 不再 429；签到不再假成功 |
| 4. 平台补齐 | C01–C05 | Global US、effort、版本、企业、上下文各有验收 |

**建议的第一轮（最小闭环）**：

1. 修 A01：按 function 选键；`/v1/models` 只列 chat_v3。
2. 修 A02：按条目发 `max_tokens` / `prompt_max_tokens`；Max 切 `__max` + `user_message_context`。
3. 重抓一轮，检查 `prompt_cache_pool_record`。
4. 如果 pool 出现且 `cache_read>0`：再修 A03 的统计；如果 pool 仍 null：换模型/线路复测，
   不要继续改统计。

---

## 9. 验收与复测

### 9.1 请求 / 模型清单

- [ ] `TraeMerged` 的 `/v1/models` 返回 chat_v3 的 20 条，补齐 3 条 chat_v3-only；
- [ ] 18 条 union-only 不再出现；
- [ ] 抓包 `function=chat_v3`、`prompt_max_tokens=936000`、`max_tokens=64000`、
      `model_name=__dev`（普通）或 `__max`（Max）；
- [ ] Max 请求有 `user_message_context.model_info.prompt_max_tokens`；
- [ ] `model_info.reasoning_effort_level` 与用户选择一致。

### 9.2 缓存

- [ ] 同一前缀连续两次请求，第二次 `cache_read_input_tokens>0`；
- [ ] `prompt_cache_pool_record` 非 null；
- [ ] 日志 `cachedTokens` 是真实数字，不是 0/unknown；
- [ ] 账本 `cacheObserved=true`，`cache_creation` / `cache_read` / `credit` 有值；
- [ ] Codex 侧仍显示 0 时，管理面能标 `cache_unknown`，不误报“0% 命中”。

### 9.3 工具

- [ ] 空 tool result → 不 4027；
- [ ] 图片 tool result → 下一轮 user 能看到图；
- [ ] `tool_choice:none` 的 summary → 不 4027；
- [ ] GLM / Kimi 文本工具调用 → 原生 `tool_calls`；
- [ ] 截断 tool call → `finish_reason=length` 且不发送坏调用；
- [ ] 并行 tool 结果连续 → 不 11148。

### 9.4 错误 / 签到

- [ ] 1001/20101 → 401 + 重新登录；
- [ ] 1005 + `extra.plan` → 403 + 模型级 6h，账号不冷却；
- [ ] 4023 → 换 function 成功；
- [ ] 11148 → 400/502，不 429；
- [ ] 9095 → `done`；9074 → `ineligible`；claim code 0 + status 未变 → `ineligible`。

### 9.5 如果 pool 仍是 null

按以下顺序判断，不要直接改统计：

1. 确认请求已经是正确的 `chat_v3` 条目（A01/A02 修完）；
2. 换一个在主网关已证明能缓存的模型（`deepseek-v4.1-flash`）复测；
3. 换一个账号/区域复测；
4. 仍 null → 该 `ep-…` 端点没有 prompt cache pool；记录为“线路不支持”，
   不要承诺“修完一定命中”。

---

## 10. 待验证项

以下项目本报告没有跑真实上游，必须保留为“未确认”：

1. 把模型清单键改成 `chat_v3` 后，`prompt_cache_pool_record` 是否出现；
2. `__max` 是否是 Max 请求必需；
3. `ep-…` 这个 Ark 端点本身是否支持 prompt cache；
4. 18 条 union-only 模型在 `chat_v3` 下是否 4001；
5. `prompt_max_tokens=936000` / `max_tokens=64000` 是否能让 Trae 给缓存池；
6. 企业 `config_source=2` / 自定义端点 / 4245 在真实企业 seat 上的行为；
7. Global US 的 `AIRegion` / host 在真实账号上的行为。

---

## 11. 附录

### A. 关键代码位置

| 文件 | 关注点 |
|:--|:--|
| `crates/buddy-switch-core/src/modules/trae/model_list.rs` | `read_key_from_db`、`parse_model`、`ClientModel`、`prompt_max_tokens` / `context_window_size` |
| `crates/buddy-switch-gateway/src/trae/mod.rs` | `function_for`、`TRAE_IDE_VERSION` |
| `crates/buddy-switch-gateway/src/trae/payload.rs` | `servable_entries`、`model_config`、`prepare_llm_chat_body`、`normalize_messages` / `normalize_tool_choice` / `normalize_tools`、`model_entry` |
| `crates/buddy-switch-gateway/src/trae/sse.rs` | `TokenUsage`、`cached_tokens_of`、`resolve_cache_observation`、`parse_event`、`to_openai`、`finish_reason` |
| `crates/buddy-switch-gateway/src/protocol/responses.rs` | `build_responses_usage` |
| `crates/buddy-switch-gateway/src/trae/pool.rs` | `classify_solo`、`client_error_of_kind`、`outward_status` |
| `crates/buddy-switch-core/src/modules/trae/credits.rs` | 1005 → 12h |
| `crates/buddy-switch-core/src/modules/gateway_ledger.rs` | `Row.cached`、`bucket_rows`、`cache_observed` |
| `crates/buddy-switch-gateway/src/trae/catalog.rs` | `CATALOG_ENDPOINT`、functions 列表、`context_for` |
| `crates/buddy-switch-core/src/modules/trae/model_list_upstream.rs` | `FUNCTIONS`、TTL、IDE 版本 |
| `crates/buddy-switch-core/src/modules/trae/checkin.rs` | `probe_status`、`claim`、`claim_with_retry` |
| `crates/buddy-switch-gateway/src/trae/effort.rs` | `ENV_INJECT`、`map_effort`、`inject_effort_level` |
| `crates/buddy-switch-core/src/modules/trae/region.rs` | `TraeRegion` 只有 Cn/Global |
| `crates/buddy-switch-gateway/src/session_headers.rs` | 会话头族（Trae 主要用 `set_session_id`） |

### B. 本机数据文件

| 文件 | 用途 |
|:--|:--|
| `C:\Users\Jackey\.buddy-switch\trae\api_gateway_logs.json` | Trae 请求日志（200 条环形） |
| `C:\Users\Jackey\.buddy-switch\trae\gateway_ledger.cn.json` | Trae 跨日账本 |
| `C:\Users\Jackey\.buddy-switch\trae\capture\trae_merged\20261117_105618_480_000_upstream.json` | 请求抓包 |
| `…_upstream_resp.ndjson` | 响应抓包 |
| `…_entry.json` | 抓包元信息 |
| `C:\Users\Jackey\.buddy-switch\gateway_logs.json` | 主网关对照 |
| `C:\Users\Jackey\AppData\Roaming\Trae CN\User\globalStorage\state.vscdb` | 客户端模型清单（`ItemTable`） |
| `C:\Users\Jackey\.buddy-switch\trae\model_catalog.cn.json` | 官方目录缓存 |

### C. 术语

| 术语 | 含义 |
|:--|:--|
| `__dev` | Trae 的开发/默认通道模型名后缀；`function` 的清单里通常带这个 |
| `__max` | Max 模式通道模型名后缀；窗口/输出上限更高 |
| `prompt_max_tokens` | 提示预算（不是输出上限） |
| `max_tokens` | 单次输出上限 |
| `prompt_cache_pool_record` | 上游 metadata 里的缓存池记录；null = 本次无池 |
| `cache_read_input_tokens` | 本次从缓存读到的输入 token |
| `cache_creation_input_tokens` | 本次写入缓存的 token |
| settlement | `/api/v1/commercial/get_session_usage` 的商业结算记录 |
| `cacheObserved` | 账本窗口内是否至少有一笔可信缓存样本 |
| `magpie_cache_unknown` | 插件用来标记“缓存未知”的字段 |

### D. 参考

- 插件目录：`https://github.com/magpie-community/plugins/tree/main/packages/trae`
- 插件 README：`https://raw.githubusercontent.com/magpie-community/plugins/main/packages/trae/README.md`
- 本仓既有相关文档：
  - `docs/specs/trae-parity-matrix.md`（Trae 对齐 WorkBuddy 的差距矩阵）
  - `docs/specs/trae-parity-design.md`
  - `docs/history/deepseek-codex-cache-research-2026-11-17.md`（缓存 0% 的官方语义与统计口径）
  - `docs/specs/CACHE-HIT-RATE-PLAN.md`（缓存命中率的口径与 UI）
