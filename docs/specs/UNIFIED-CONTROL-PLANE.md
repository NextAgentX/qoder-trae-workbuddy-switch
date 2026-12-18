# 统一控制面（Unified Control Plane）

> **状态：前提已被后续实现部分取代，仅作历史备选（2026-12-18 复核）。** 本文为 2026-12-07 草案 v2，下列 D-U1 / D-U2 / D-U3 / D-U5 的前提与仓内现状已不一致，**仅保留作历史备选与决策溯源，不再作为实施依据**；现行网关架构见 [`UNIFIED-GATEWAY-ARCH.md`](UNIFIED-GATEWAY-ARCH.md)（统一管理面 + 多监听兼容），现行后端收敛见 [`P5-ARCH.md`](P5-ARCH.md)（`ProductSpec` / manifest 已落地，处于影子双读期）。
>
> **2026-12-18 复核 · D-U 现状对照（仅加头注，正文保留原样）：**
> - **D-U1（控制面自己写 Rust、不把 Go 网关重写成 Rust）**：仓内 **0 个 `.go` 文件**（已按 `*.go` 全仓计数，排除 `target/`、`node_modules/`），网关已是 **Rust in-process** 实现（见 `crates/buddy-switch-gateway`），「Go 网关 sidecar」前提不成立。
> - **D-U2（对外只保留一个网关监听，`57891/57894/57895` 降级为别名端口）**：**未合并**；多端口独立监听由 `crates/buddy-switch-gateway/src/lib.rs`（`spawn_listener` / `TcpListener::bind`，默认 `127.0.0.1:57891`；Trae `57894`、Qoder `57895` 为平行独立端口）与测试 `tests::two_products_own_overlapping_paths` 固化，现状为「合并入口、不合并 router、多入口并存」。
> - **D-U3（所有配置写入收归 Config Arbiter）**：**零代码**，全仓 `crates/` 内无 `arbiter` 实现；第三方目录仍按既有方式读写，未引入统一配置仲裁层。
> - **D-U5（状态库从散落 JSON 迁到 SQLite 七张表）**：**七表未做**；SQLite 目前仅用于**只读访问第三方客户端库**（如 `crates/buddy-switch-core/src/modules/session.rs`、`client_limits.rs`、`token_daily.rs` 以 `SQLITE_OPEN_READ_ONLY` 只读打开客户端库 `workbuddy.db`），并非本文 §4 设计的 `identity` / `credential` / `client_binding` / `quota_snapshot` / `health_sample` / `route_decision` / `meter_event` 七表状态库。
>
> 以下为 2026-12-07 原始草案（含旧状态行），正文保留原样：

> 状态：待拍板（2026-12-07）· 草案 v2
>
> 关系：本文**不取代** [`UNIFIED-GATEWAY-ARCH.md`](UNIFIED-GATEWAY-ARCH.md)（单入口 + 命名空间模型）与 [`P5-ARCH.md`](P5-ARCH.md)（`ProductSpec` 收敛），而是在其上回答一个新问题——把**客户端身份**、**账号生命周期**、**请求路由**放进同一个运行时。落地后 `UNIFIED-GATEWAY-ARCH.md` §11 的「新增平台契约」不变，本文只增加「运行时边界」与「写入所有权」两层约束。

---

## 1. 决策摘要

| # | 决策 | 可逆性 |
|:--|:--|:--|
| D-U1 | 控制面自己写（Rust），路由引擎用 sidecar，**不把 Go 网关重写成 Rust** | 高（适配器接口不变即可换实现） |
| D-U2 | 对外**只保留一个网关监听**；`57891/57894/57895` 降级为适配器 + 兼容别名端口 | 中（别名期至少两个大版本） |
| D-U3 | 所有配置写入收归 **Config Arbiter**，第三方目录（`~/.cc-switch`、`~/.config/magpie`）**只读** | 高 |
| D-U4 | **身份面（独占）与额度池（并发）物理分离**；重新登录永远不由路由触发 | 高 |
| D-U5 | 状态库从散落的 JSON 迁到 **SQLite（事务 + 单写者）**，JSON 降级为导入导出格式 | 中（需一次迁移） |
| D-U6 | **健康度是路由的一等输入**，不是 UI 上的一行提示 | 高 |
| D-U7 | 长尾客户端用「任意 OpenAI/Anthropic 兼容端点」覆盖，**不做逐家适配** | 高 |
| D-U8 | v1 不做插件市场、意图路由、多机 remote；只留接口位 | 高 |

待拍板（§14）：sidecar 选型、是否引入「项目」概念、SQLite 迁移时机。

---

## 2. 不做什么

这四条比功能清单更重要，写死在这里，防止范围再次膨胀：

1. **不追 100+ 客户端**。需要逐家适配的只有「走订阅 / OAuth / 特殊登录」的那批；长尾一律走通用兼容端点。
2. **不做插件沙箱**。中间件能力先以「内置规则」（模型映射、系统提示注入、敏感词）实现，开放插件留到有人真的需要。
3. **不做意图路由**。它要求每次请求多一次模型调用，与「省额度」的核心目标冲突；`expiry` / `health` 已经够拉开差距。
4. **不碰云端账号**。凭据永不出本机；跨机只同步配置与账本，不同步密钥。

---

## 3. 分层与依赖方向

```mermaid
flowchart TB
    subgraph L2["L2 形态层"]
        D["桌面（Tauri）"]
        W["webui / Docker（headless）"]
        C["CLI / 托盘"]
    end
    subgraph L1["L1 引擎层（同进程）"]
        ARB["Config Arbiter<br/>所有权 · 租约 · epoch · 回滚"]
        ID["身份引擎<br/>账号库 · 登录态 · 签到 · 保活"]
        RT["路由引擎<br/>策略 · 熔断 · 粘性 · 计量"]
    end
    subgraph SIDE["sidecar（独立进程）"]
        GW["协议互转 + 上游适配器"]
    end
    subgraph L0["L0 状态层"]
        DB[("SQLite<br/>七张表")]
        KS[("凭据保险箱")]
    end

    L2 --> L1
    RT -->|"HTTP 127.0.0.1，仅 /v1/*"| GW
    ARB --> L0
    ID --> L0
    RT --> L0
```

三条单向依赖规则，违反即视为架构事故：

- L2 **不得**直接读文件、不得直接连上游。所有能力经 L1 的命令面（桌面走 Tauri command，headless 走 axum）。
- sidecar **只能**经 HTTP 进入，**不得**读写 `~/.buddy-switch/`、不得写任何客户端配置文件。它是个「无状态翻译器 + 上游调用器」，状态全在 L0。
- L0 每张表**只有一个写入方模块**（见 §4 末列）。跨模块读可以，写不行。

---

## 4. 数据契约（七张表）

| 表 | 主键 | 唯一写入方 | 关键字段 | 保留 |
|:--|:--|:--|:--|:--|
| `identity` | `scope:account_id` | 身份引擎 | `scope` `platform` `region` `label` `status`（active/expired/cooldown/banned） `device_binding` | 永久 |
| `credential` | `identity_id + kind` | 身份引擎 | `kind`（access/jwt/pat/refresh） `cipher` `expires_at` `refreshable` `last_refresh_at` | 随账号 |
| `client_binding` | `client_id` | 身份引擎 | `scope` `auth_path` `format_fingerprint` `field_mask` `epoch` | 永久 |
| `quota_snapshot` | `identity_id + window_start` | 路由引擎（采集）/ 身份引擎（签到） | `window_end` `remaining` `unit`（token/credit/request） `source`（api/probe/static） | 90 天 |
| `health_sample` | `identity_id + ts` | 路由引擎 | `factors_json` `score` `reasons` | 30 天 |
| `route_decision` | `trace_id` | 路由引擎 | `model` `candidates_json` `picked` `policy` `reason` `latency_ms` | 14 天 |
| `meter_event` | `trace_id` | 路由引擎 | `identity_id` `key_id` `model` `in/out/cache_read/cache_write` `credits` `cost` `status_code` | 永久（可归档） |

不变量：

- **`credential.cipher` 只在进程内存解密**，落盘为 AES-GCM，密钥来自系统钥匙串（macOS Keychain / Windows Credential Manager / Linux Secret Service），三平台同一抽象。日志层强制脱敏（现有 `logging.rs` 的规则直接复用）。
- **令牌续期是唯一的多写收敛点**：`refresh_lock` 保证同一 `identity` 同时只有一个刷新者；刷新成功后按「写 credential → 若该号正被客户端使用则更新 `client_binding` 指向的登录态 → 发事件」顺序执行，任一步失败不回退前一步（宁可客户端登录态旧，也不丢新令牌）。
- 时间统一 UTC 存储、本地时区展示；`scope` 取值必须来自作用域注册表（`check:scope` 门禁已有，迁移后继续生效）。

---

## 5. Config Arbiter（最硬的一层）

### 5.1 声明式所有权

每个「我方管理的文件」在启动时注册一份 claim，字段级、可 glob：

```json
{
  "client_id": "workbuddy-desktop",
  "path": "~/.workbuddy/models.json",
  "format": "json",
  "fields": ["models[*].id", "models[*].baseUrl", "models[*].apiKey", "availableModels[*]"],
  "preserve": ["models[?(@.local==true)]", ".*"],
  "external_writers": ["workbuddy-self", "magpie"]
}
```

- `fields` 之外的一切字节**原样保留**（这条已经在做，别退化成整文件重写）。
- 两份 claim 的 `fields` 交集非空 → **启动即失败**，不做运行时仲裁。宁可起不来，也不要静默互相覆盖。
- `external_writers` 只用于变更检测与提示，不用于协商。

### 5.2 事务

`read → plan → diff → apply(最小补丁) → verify(回读校验) → commit`，任一步失败走 `rollback`（备份已在 `read` 前生成）。写前必需：

1. 文件 `hash` 与上次 commit 记录一致；不一致则检查是否是**我们自己的**写入（epoch 匹配），否则 `abort` 并报「外部改动」。
2. 目标客户端进程未运行（现有「客户端运行中直接拒写」规则保留，扩展到全部客户端）。
3. 拿到该 `client_id` 的租约（内存 + 文件锁双保险，防同机多实例）。

### 5.3 第三方目录

`~/.cc-switch/cc-switch.db`、`~/.config/magpie/settings.json` 一律**只读**：可读来导入供应商、可检测变化后提示重启，**绝不写**。理由：这两处的写入语义由各自作者定义，任何「帮它改一下」都会在它们升级后变成 bug。

### 5.4 崩溃恢复

`journal/` 记录未完成事务；启动时扫描：有 `rollback` 记录就跑恢复，无记录但存在 `.tmp` 文件就清理。备份目录轮转保留最近 10 份（与 cc-switch 的实践一致，够用且不会撑爆磁盘）。

---

## 6. 双面语义：独占 vs 并发

```mermaid
flowchart LR
    subgraph CONC["并发面（路由）"]
        REQ["请求"] --> POOL["按 scope 取号<br/>健康度 · 额度 · 冷却"] --> UP["用该号凭据直连上游"]
    end
    subgraph EXCL["独占面（客户端身份）"]
        UI["用户点『切到这个号』"] --> BK["备份登录态"] --> WR["关闭客户端 → 写入 → 校验 → 重启"]
    end
    POOL -. "只读同一份 identity/credential" .-> ST[("L0")]
    WR --> ST
```

规则三条：

1. **路由永远不触发登录**。某请求需要「客户端登录态」才能成立时（极少），直接返回 `409 client_login_required`，由 UI 引导，不在请求线程里切号。
2. **独占操作清单**：切号、登出、设备绑定、导入本机登录态。这些操作在 UI 上必须可见、可取消、有进度，且互斥（同一 `client_id` 同时只允许一个）。
3. **续期结果双向可见**：路由侧刷新了 JWT，UI 上该账号的「令牌剩余时间」立即变；反之亦然。靠 L0 事件总线，不靠轮询。

---

## 7. 健康度模型（可算，不是形容词）

七个因子，分「硬闸」与「软分」两类：

| 因子 | 类型 | 判定 |
|:--|:--|:--|
| 凭据未过期且可刷新 | 硬闸 | 过期且不可刷新 → 直接出池 |
| 设备绑定有效 | 硬闸 | 绑定异常 → 出池（避免连坐） |
| 风控冷却未生效 | 硬闸 | `cooldown_until > now` → 出池 |
| 今日已签到 | 软分 | 影响积分增长，不影响可用性 |
| 积分 / 额度剩余 | 软分 | 见下式 |
| 距过期时长 | 软分 | 越近越优先（防浪费） |
| 近期错误率 | 软分 | 401/429/5xx 加权滑动窗口 |

软分：

\[
S = 100 \times \left(0.45 \cdot \frac{r}{r + r_{0}} + 0.35 \cdot e^{-\lambda t} + 0.20 \cdot (1 - \varepsilon)\right)
\]

其中 \(r\) 为剩余额度，\(r_0\) 为该平台「一天够用」的基准量，\(t\) 为距过期小时数，\(\lambda\) 按平台覆写，\(\varepsilon\) 为近 1 小时错误率。权重进配置，不写死。

对外只暴露 `score` 与 `reasons[]`（如 `["credits_expire_in_6h", "checkin_pending"]`），**永不暴露凭据**——这条同时是安全边界和 UI 文案来源。

---

## 8. 路由 v1

### 8.1 策略

| 策略 | 选号规则 | 说明 |
|:--|:--|:--|
| `order` | 按用户排序，第一个能用的上 | 默认；可预期 |
| `rotate` | 按请求轮转 | 平均消耗 |
| `expiry` | 最快过期且仍有剩余的优先 | 你现有的「防积分过期」逻辑搬家 |
| `health` | \(S\) 最高者优先，同分看 `expiry` | 综合策略，推荐默认 |

组合方式：策略只决定**候选排序**，硬闸在排序前过滤。不做「策略套策略」（那是 magpie 的组嵌套，v1 不引入，避免解释成本）。

### 8.2 熔断与粘性

- 单号连续失败 \(n=3\)（可配）→ 进入冷却，指数退避，上限 30 分钟；恢复探针成功一次即复活。
- **会话粘性**：同一会话（`session_headers` 已有的身份头）保持在原号，直到该号不可用或缓存价值耗尽——目的是保住上游 prompt cache，别为了「平均」把缓存打散。

### 8.3 重试矩阵

| 情形 | 动作 | 计数 |
|:--|:--|:--|
| `401 / 403` | 换号重试一次；仍失败 → 标记 `expired`，回 401 `no_credential` | 是 |
| `429` | 读 `Retry-After`，无则指数退避；换号 | 是 |
| `5xx` | 同号重试一次（带抖动），再失败换号 | 是 |
| 连接超时 | 换号 | 是 |
| **流式已输出后中断** | **不重试**，回半截 + 明确错误码；由客户端决定是否重发 | 是 |
| `400 / 422` | 不重试、不换号（是请求本身的问题） | 否 |

最后一行是最容易做错的：把参数错误当上游故障去换号，会把所有号跑一遍，用户看到的是「卡了 30 秒然后报 400」。

### 8.4 错误信封与命名空间

- 对内统一 8 类：`auth` `quota` `rate` `upstream` `protocol` `timeout` `client_login_required` `internal`。对外**按客户端协议**渲染（OpenAI / Anthropic 各自的形状），**不透传上游原文**（会泄漏上游账号信息）。
- 模型名统一 `scope/model`；与外部生态的 `provider/model` 之间做**显式桥接表**，不做字符串猜测。裸名一律 400 并列出可用前缀（现有规则保留）。

---

## 9. 验收方式

| 层 | 手段 | 通过标准 |
|:--|:--|:--|
| Config Arbiter | 性质测试：N 个写入者对同一文件随机 `plan/apply` | 跑 10 万次，未声明字段零丢失、无交叉覆盖 |
| 协议互转 | golden transcripts：工具调用、流式、推理字段、缓存字段、长上下文、中途断流 | 语义等价（结构 + 字段含义），不要求字节等价 |
| 路由 | 故障注入：401 / 429 / 5xx / 超时 / 流中断 / sidecar kill | 每类命中 §8.3 对应行；无静默换号；无重复计费 |
| 身份 | 写入失败注入（磁盘只读、文件被占用、进程在跑） | 全部回滚到写入前，客户端仍可正常启动 |
| 端到端 | 真客户端 + 真上游 + 一次签到 + 一次续期 | 切换、恢复、续期三件事在 UI 上自洽 |

协议互转的 golden 样本要从**真实上游**录，不要手写——手写的样本只能证明「我们认为它对」。

---

## 10. 观测

- 每个请求一个 `trace_id`，贯穿 Arbiter（若涉及配置）→ 路由决策 → sidecar → 上游，日志与 `route_decision` 共享同一个 id。
- `buddy-switch doctor`：一次输出「端口占用 / 凭据可解密 / 各客户端文件 hash 是否被外部改动 / 各号健康度 / 最近 10 次失败原因」。这是替代用户贴日志的主要手段。
- 路由决策必须可解释：UI 上点开一次请求，要能回答「为什么是这个号」——直接读 `route_decision.reason`。

---

## 11. 迁移与兼容

| 项 | 计划 |
|:--|:--|
| 端口 | 新版本仍起 `57891/57894/57895`，行为改为「301 到统一入口」；两个大版本后移除 |
| Key | `sk-wb-` / `sk-trae-` / `sk-qoder-` 全部继续有效，仅在路由侧按前缀决定默认 scope |
| 模型名 | 旧冒号格式继续兼容（已有规则），新写入一律斜杠 |
| 数据 | `~/.buddy-switch/*.json` 一次性迁移进 SQLite，原文件改名 `.migrated` 保留一个版本 |
| 客户端配置 | 首次升级时由 Arbiter 扫描并接管「已经是我们的形状」的条目，其余不动 |

---

## 12. 风险登记

| 风险 | 触发信号 | 预案 |
|:--|:--|:--|
| sidecar 自带遥测 / 自动更新 | 升级后网络出现未知上报 | 启动参数与配置双关；无开关则不采用该版本 |
| sidecar 也写客户端配置，与 Arbiter 抢 | 文件 hash 频繁「外部改动」 | 只用它的 gateway 入口；关掉 agent 接管；必要时只跑 `serve` |
| 双跳延迟 | P95 明显高于直连 | 单跳是硬要求（D-U2），sidecar 只允许在路由后、上游前存在 |
| Windows 文件锁 / 杀软误报 | 写入失败率、安装被拦 | 单文件 sidecar + 签名；写前重试 + 明确报错 |
| 上游协议变更 | 某平台批量 `401/protocol` | 适配器版本化，平台能力位降级而非整体报错 |
| 合并导致维护成本翻倍 | issue 里出现两类问题混在一起 | 严格按 §3 分层；sidecar 崩溃不影响身份功能 |

---

## 13. 里程碑

| 阶段 | 内容 | 完成判据 |
|:--|:--|:--|
| **P0** | Arbiter + 身份单写者 + SQLite 迁移 | §9 前三行全绿；现有功能零回归 |
| **P1** | 单监听 + 适配器化 + provider 描述文件 | 旧端口别名可用；一份描述可被外部工具导入 |
| **P2** | 并入「项目」概念 + MCP/Skills/Prompts 组合态 + 熔断 | 一套配置一键切换，且与 Arbiter 无冲突 |
| **P3** | sidecar 接管协议互转 | golden 样本全过；sidecar 崩溃可降级 |
| **P4** | `expiry` / `health` 上线 + 决策可视化 | 随机 1000 次请求的路由决策可解释率 100% |

P0 是唯一的硬门槛：它不产出任何可见功能，但没有它，后面每一步都在流沙上盖楼。

---

## 14. 待拍板

1. **sidecar 选型**：接入 magpie（能力全、要跟它版本、要验它能否只跑网关）还是自研轻路由（可控、协议互转要自己写）。**推荐**：先用 magpie 以验证需求，接口抽象成 `ProtocolEngine`，随时可替换。
2. **是否引入「项目」**：把「某套模型 + MCP + Skills + 提示词」存成一个可一键切换的组合。**推荐**：引入，但只存引用不存副本，避免与客户端自身配置打架。
3. **SQLite 迁移时机**：与 P0 合并做，还是等 Arbiter 稳定后单独做。**推荐**：合并做——两次迁移意味着两次数据风险。
4. **headless 形态的边界**：Docker 里没有客户端，「切号」必然不可用；是否允许它只跑「额度池 + 路由」。**推荐**：允许，并在 UI 上把不可用能力显式灰掉（现有做法）。
