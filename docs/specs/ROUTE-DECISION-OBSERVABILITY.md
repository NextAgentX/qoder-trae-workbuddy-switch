# 路由决策台账、观测看板与网关健壮性（方向 C1–C6）

> 状态：已落地 · 2026-12-17（2026-12-16 起由 lane `ws-a-gateway` / 分支 `next/ws-a-gateway` 实施）

## 一句话

把「这次请求为什么走这个号」从不可见变成可复盘：选号语义收口并单测钉住；每次决策落一条
可解释 JSONL；看板由账本复算成功率 / 延迟 / 换号占比；补美元成本与 Key 预算闸；加固
请求体上限、超时拆分、长流心跳与错误信封脱敏；模型别名映射与目录口径对齐。

## 1. 选号语义收口（C1）

判据全部收敛到 `pool::pick` 的同一套谓词：

- **硬约束先于权重 / 粘性**：账号库已无（`present_in_store`）、需重登（`needs_relogin`）、
  模型冷却、在途占满、被排除、不在白名单 —— 任一不过即不可选；偏好 / 粘性不能越过这些约束。
- **粘性是软偏好**：会话粘性只作优化，可被「显著更临期」的候选打破（`SOFT_PREFERENCE_OVERRIDE_MARGIN`）；
  显式「指定账号」才是硬偏好。
- **临期优先按距到期时间**：紧迫度取剩余时间的对数刻度，不按余额比率。
- **模型级冷却按模型隔离**：被 A 模型罚过的号，请求 B 模型不受连坐。
- **跨域分流**：限定 realm 时，其它域账号不参与比较。

护栏：`crates/buddy-switch-gateway/src/pool/pick.rs` 内新增可证伪单测（硬约束逐条、
模型冷却隔离、粘性不绑不可用号、realm 过滤），#286 场景由「偏好指向冷却账号必须回落健康账号」
这条复现。

## 2. 路由决策台账（C2）

模块：`buddy_switch_core::modules::route_decision`。

- 路径：`~/.buddy-switch/<scope>/route_decisions.jsonl`；scope 段做路径穿越校验，非法回落 `default`。
- 环形保留默认 `200` 条（设置键 `route_log_keep`）；超限只留最新 N 条，原子落盘。
- 每行冻结字段：`traceId, ts, model, policy, sticky, chosen, candidates[{uid, weight, excluded, reason}], failover, client, modelFallback`。
  `client` 为可选接入客户端绑定（统一网关 Key 上的 `client`，如 `claude-code` / `dsh`），无绑定为 `null`；旧台账缺字段按 `null` 兼容读入。
  `modelFallback` 为 D3 主备回落记录（`{ from, to, reason }`，`reason` 为 `status_<code>` 或 `transport`）；未回落为 `null`，`#[serde(default)]` 兼容旧台账。
- 排除原因用机器可读码（`not_in_store / needs_relogin / unhealthy / cooling / in_flight_full /
  excluded / allowlist_excluded / no_model / realm_mismatch`），文案由前端按语言渲染。
- 损坏行读取跳过，不影响整份台账；写前不做预检失败 0 写入。

> 集成请求：选号路径（`routes::relay`）在每次 `select_account` 后用池快照构造
> `RouteDecision` 并 `append` 到本台账；当前核心模块与读写口径已就位，接线落点见报告 §3。

## 3. 观测看板聚合（C3）

- 后端：`gateway::observability::aggregate`（纯函数），从请求日志复算样本数、成功率、
  换号（failover）占比、TTFB P50/P95/均值、总耗时 P95、缓存命中率。
- 前端：`src/lib/route-metrics.ts` 同口径纯函数；`RouteObservability` 组件渲染 KPI 格，
  无样本一律显示「—」，不回落 0。
- 诚实口径：0 是「确实为 0」，读不到是「不知道」；二者不混。
- 单测：后端 `observability::tests`；前端 `src/lib/__tests__/route-metrics.test.ts`（vitest）。

## 4. 成本与预算（C4）

模块：`buddy_switch_core::modules::pricing`。

- 内置保守价格表（美元 / 百万 token）；未收录模型**不臆造价格**（成本按 0 计）。
- 双账本并行：`$` 成本与既有积分 / token 账本互不污染。
- 预算闸：日美元预算、月美元预算、并发上限，三条均可单独关闭（默认不限，新开关默认关）。
- 超限错误码：`ErrorCode::KeyBudgetExceeded`，wire 值 `err.key.budget_exceeded`，
  参数 `{reason}`（`daily_budget / monthly_budget / concurrency`）。
- 后端 `pricing::tests` 覆盖成本计算、免费条目、未知模型、日 / 月 / 并发超限、不限策略、
  在途计数不允许降负。

## 5. 网关健壮性（C5）

模块：`gateway::robustness`。

- **请求体上限**：超限判 `payload_too_large`（413 口径）；`limit == 0` 视为不限。
- **超时拆分**：连接 / 响应头 / 非流式正文 / 流式 idle 四段分别归类，原因码互不合并。
- **长流心跳**：SSE keepalive 间隔默认 15s。
- **错误信封脱敏**：出站文案先 `runtime_log::redact` 剥除凭据键值；键名标签可保留，
  原始凭据值必须 0 命中。
- 故障注入护栏：413 判定、四段超时归类与还原、流中断归类、脱敏去凭据、心跳间隔常量，
  均有单测。

## 6. 模型目录与别名（C6）

- 别名解析：`model_route::resolve_alias` / `alias_target`，精确、大小写不敏感、去首尾空白；
  未命中原样透传，不新增 400 路径，也不改「裸模型名一律校验」规则。
- 内置别名表默认空：真实目标模型由目录 / 用户配置给出，代码不臆造上游型号。
- 集成请求：目录来源标注、上下文窗口、筛选、模型禁用与思考档整合，在目录归属 lane 落地。

## 红线与不变量

- 产出文本 / 日志 / 诊断经 `backup::{CREDENTIAL_KEYS, contains_credential_key}` 口径复核，
  不泄漏原始凭据值。
- 不改变「裸模型名一律 400」规则；不改 `auto_failover` 默认值（默认关）。
- 写前备份；预检失败 0 写入；新自动开关默认关。
