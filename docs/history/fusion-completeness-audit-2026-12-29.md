# 双上游“完全移植”方案第二轮完整性专项复核报告（只读存档）

> 状态：只读历史（不再更新）—— 2026-12-29 针对双上游“完全移植 + 真融合”方案 v1（`DUAL-UPSTREAM-FUSION-ARCH.md` 第一轮版）与两份固定基线审计底稿开展的一次性源码级完整性复核存档。全部补漏、修正与补差结论已被现行主方案 [`docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md`](../specs/DUAL-UPSTREAM-FUSION-ARCH.md)（v2.0）吸收；本文作为一次性证据与决策台账封存，后续不再修改。
>
> 锁定上游源码基线（与第一轮完全一致，未追浮动 HEAD）：cc-switch `c4c6674d53fcbe511d9880bd089f2ee062ab169a`（v4.0.65，`SCHEMA_VERSION=32`）；Magpie `1161d7fa77716470b9113980abd2404f0cfa0b2b`（`go 1.26.12`，源码 tag `v0.1.7969`）。复核对照本仓为分支 `next_version`（HEAD `6e7c25c5`）当前工作树。配套基线审计底稿（只读）：[`cc-switch-audit-c4c6674d-2026-12-29.md`](cc-switch-audit-c4c6674d-2026-12-29.md)、[`magpie-audit-1161d7fa-2026-12-29.md`](magpie-audit-1161d7fa-2026-12-29.md)。

---

## 1. 复核问题、方法与总体裁决

用户第二轮指令为 **“继续分析完整性”**。复核要回答的核心问题不是“412 个 CC ID 和 128 个 MG ID 是否还在表里”（这只检查归属层，第一轮已满足），而是五个更深的完整性维度：
1. **功能实现面有没有整模块漏认领**（源码文件存在但在主表“上游位置”列无人认领，或被同名文件误认领）？
2. **标 0 人日的 132 条 CC 条目是否真的零工作**（差集列是否残留“未对齐/可按需补/需核对”尾巴）？
3. **用户存量数据、环境变量、本地文件、原生深链、加密备份互操作是否真正闭环**（换软件迁移不能丢账号、不能双计费用、不能覆盖本机配置）？
4. **网关与管理 HTTP 端面、客户端适配全集、上游权威规格文档是否逐项落到了可执行步骤**（而非“表里有 ID、实施步骤里没写”）？
5. **上游现成的百万行测试与 2,504 行事故库有没有转化为可执行的验收资产**？

**方法学（全部直接跑在固定 SHA 解压源码上，只读不写上游）**：
- Python 源码扫描（处理 Windows `\?\` 长路径、剔除 `_test.go`/`*_tests.rs`/`testdata` 精确口径）；
- 自写 Go 构造函数**参数绑定符号求值器**（解析 `onMachineAll` 嵌套调用、`piLike(at, id, ...)` 参数透传、`const` 字符串常量与 `struct{id:...}` 常量字段），并用 `len(set(ids)) == 109` 断言 109 项互异；
- **用本仓 `node_modules` 的 TypeScript 编译器在受控沙箱实际执行**上游 20 个 `*ProviderPresets.ts` 模块（stub `zod`/`smol-toml`），取运行时真实数组长度而非正则猜数；
- 对 Magpie 路由提取 `mux.HandleFunc`/`mux.Handle` 全部注册模式（解析 Go 1.22 `METHOD /path`、跨包常量 `provider.Remote*Path`、局部 `:=` 变量拼接、方法循环展开），并**逐个读取 handler 上方源码注释**核实真实语义（避免望文生义，例如 `/v1/magpie/join` 实为 LAN 自助取 Key 而非“远端实例纳管”）；
- **严格去重拦截**：每一项拟补人日都必须与上游 MG 条目原文的“子项人日分配”核对，已计子项只补规格与步骤（0 人日）。

**总体裁决**：
- **v1 在“条目归属映射层”是完备的**（412 CC 唯一归属、128 MG 唯一归属、Magpie `internal/` 154 个一级包 3,390 非测试文件 / 1,086,557 行 100% 映射 MD01–MD28、17 条 NX 剔除合理、8 语言集合覆盖上游全部语言）；
- **但 v1 在“源码模块级认领、零人日尾款、存量迁移子系统、跨软件接口与深链精细契约、规格路径与步骤级追踪”五个层面存在实质遗漏与若干处数字/路径事实错误**。这些问题如果不补，实施团队照着卡片干活会出现“模式状态机与请求压缩没人做、老用户从 CC/Magpie 搬过来丢登录态或重复计费、`mode` 与 `AppType` 对不上、大量原生 HTTP 端面与深链参数缺失、注释里引用不存在文档路径”的严重交付落差；
- 经去重后共确认 **32 项补差包（COMP-01～COMP-32）**，合计补差 **+310.7 人日**（FP 内 +274.7，G7 专项 +36.0），v2 终态总基准人日修订为 **3080.4 人日**（v1 为 2769.7，增幅 +11.22%）。

## 2. 经复核证实“无缺口 / 合理”的基线（不应推翻的部分）

| 核验维度 | 复核证据与结论 |
| --- | --- |
| CC 主表条目唯一性与缺口过滤 | 精确 412 条（`L.ALL_MAIN`）五态分布：❌未移植 133、🟡部分移植 116、🔵在途未提交 31、✅已融合可用 106、♻️本仓有等价或更强替代 26；`cc_gap_ids` 恰 280 条，且严格等于全部非 ✅/♻️ 条目集合（脚本断言集合完全相等）。 |
| CC 重叠扣减规则 | 140.6d CC 扣减逐条满足 `d_use <= cc_days`；MG 扣减 36.0d 中 `MG-21-01` 扣 32.0d 留 8.0d（跨域业务 UI 已在各域条目计）与 `MG-20-01` 扣 4.0d stdio 桥重复——扣减口径合理且审计明细齐全。 |
| NX-01～NX-17 剔除 | 逐行读原表核实 17 条全部属于误归因剔除（上游未实现或把本仓自有能力误引到上游：如 `configUrl` 上游 parser 显式报错拒绝、二维码上游无依赖、`fallback_model` 只是记账模型名兜底非换模型重试、跨 Agent 转换器上游无写入器、上游无花费预算告警等）。结论：剔除正确，只是缺集中索引——已在主方案附录 F.5 补全 17 行索引表。 |
| Magpie `internal/` 154 包物理归属 | 审计附录分组行解析得 154/154 唯一 MD 归属；对固定 SHA 逐文件实测非测试 `.go` 精确 3,390 文件 / 1,086,557 行，与附录数字 0 差异（含 `testdata` 内非 `_test.go` 文件检查，0 游离漏算）。`provider`、`gateway`、`agent` 大包内跨域功能文件在物理包层面已全部进入模型池。 |
| i18n 语言集合 | Magpie 上游 6 语言 = 默认英文（以英文原文作 key）+ `zh / zh-TW / ja / de / ko` 5 门译文，全部 ⊂ cc-switch 8 语言 `{zh, zh-TW, en, de, ja, ko, ru, tr}`。语言集合本身无缺口，DP-16 的 8 语言方向正确（有格式与规模问题见 §3.7）。 |
| 关键大项预算已存在的部分（防重复加钱） | `usageScript` 沙箱已在 CC-PRV-16（3d）+ CC-PRV-17（2d）计在 FP-10；MCP Hub 与 `/mcp/run/`、`settingsmcp`、HTTP statusline、CLI 的 Doctor/Data move/Daemon 子树、跨 OS 路径重映射与 `secret_fields` 脱敏、Passkey、What's new 与 3 天 dismiss 均已明确含在原 MG 子项人日内——本轮全部拦截不加钱（见 §5 去重台账）。 |

## 3. 确认的真实完整性缺口清单（分级与证据）

### 3.1 S1-A 重大子系统“漏认领”与“同名误认领”（最核心发现）

| 漏认领子系统 | 源码规模证据 | 漏认领 / 误认领机理 | 补差处置 |
| --- | --- | --- | --- |
| cc-switch `mode` 设备模式与 Stack 叠加状态机 | `src-tauri/src/mode/` 生产代码精确 **7,021 行**（`controller.rs` 2,383、`stack.rs` 2,411、`operation.rs` 1,262、`state.rs` 564、`current.rs` 219、`contract.rs` 173、`mod.rs` 9），另有测试约 8,671 行（其中 `controller/mode_tests.rs` **7,964 行**） | `mode/controller.rs`、`mode/stack.rs`、`mode/contract.rs` 在 412 主表 `r[2]` **0 匹配**；`mode/operation.rs` 仅因文件名含 operation 被“多文件通用事务” CC-CFG-06 关联，`mode/state.rs` 被“窗口状态记忆” CC-SYS-19（0 人日项）因同名 `state.rs` 误关联。上游 `AppSpec` 有 `route_mode`（`live-state.json`）与 `stack` 状态机，主方案 `live-state.json` 全文 False；CC-CLI-01 把 Stack 模型卡标“可按需补”却给 ✅ 0 人日 | COMP-02：FP-02 +18.0 人日（含 `docs/agy-route-stack-design-zh.md` 232 行设计规范锚定） |
| 代理请求体压缩与 Content-Encoding 编解码 | `src-tauri/src/proxy/content_encoding.rs`（**413 行**）与 `src-tauri/src/proxy/forwarder/request_compression.rs`（**232 行**） | 两文件在 412 主表 `r[2]` **0 匹配**；主方案 `request_compression`、`content-encoding` 全文 False（`zstd` 只在深链 payload 压缩出现）。客户端发 zstd/gzip/br 压缩体时的解压→改写→重压缩/剥头与解压炸弹防护完全缺失 | COMP-13：FP-06 +8.0 人日 |

### 3.2 S1-B 132 条“零缺口人日”条目中存在残留差集与“需核对”项

逐行分析 132 条零缺口条目（106 ✅ + 26 ♻️）的主表差集列（`r[5]`）：
- 其中 **41 条差集列写有明确未对齐子项**（写“未做/未对齐/未实现/可按需补”），另有十余条写“需核对”——按“完全移植”口径，不能凭“✅/♻️ 标签”直接按 0 人日闭环；
- 经与已计条目去重后，真正未覆盖的尾款已拆进：**COMP-01**（FP-01 `CC-CFG` 5 项 1.5d）、**COMP-03**（FP-02 `CC-CLI` 13 项 10.7d，含 Qoder BYOK 写 `~/.qoder*/settings.json` 与 Copilot 混合模式）、**COMP-12**（FP-05 `CC-AUTH` 8 项 5.5d，含诊断包零泄密审计与运行中信号矩阵）、**COMP-14**（FP-06 `CC-PRX` 10 项 15.0d，其中 `CC-PRX-10` 外部供应商聚合网关原标 ♻️ 但核心聚合对象未实现，上游有 `docs/guides/aggregation-mode-guide-zh.md` 专文）、**COMP-24**（FP-18 `CC-PRX-40` 2.0d）；
- 其它底层解析能力（如 `toml_edit` 解析底座）已在 FP-01 原预算中实现，明确**去重交叉引用、不重复计引擎人日**，通过新增的“条目级差集闭环子步骤”把剩余 0 人日项全部纳入步骤核验与回归断言。

### 3.3 S1-C 完全没有独立建模的“用户存量数据全量迁移子系统”（C-MIG）与原生备份互导

- **cc-switch 17 张常驻 SQLite 表**（`schema.rs` 非测试精确 17 个 `IF NOT EXISTS`：`providers, provider_endpoints, mcp_servers, prompts, skills, skill_repos, settings, proxy_config, provider_health, proxy_request_logs, model_pricing, stream_check_logs, proxy_live_backup, usage_daily_rollups, session_log_sync, session_usage_dedup, profiles`）：v1 全文未出现的表名有 **5 张**（`skill_repos`、`proxy_config`、`provider_health`、`proxy_live_backup`、`session_usage_dedup`）。尤其 **`session_usage_dedup`（会话用量去重指纹）与 `session_log_sync`（增量游标）不迁移**，会把用户已统计过的历史会话 JSONL 二次扫描造成**重复计费**！另有 `config.json` 回退与 `CCSWITCH ENC v2` 本地加密备份导入。
- **Magpie `~/.config/magpie/` 扁平文件族**：`reference.md` `## Files` 约 65 个 token 中约 29 个本地文件名未在主方案出现。重要遗漏包括 `logins.json`（0600 订阅登录池，v1 未提及）、`plugins.yml`（内置特性插件开关——实测上游 `internal/plugin/builtins.go` 大量使用，**绝非笔误**；区别于外部插件清单 `plugins.json` 和 `bun.lock`）、`redact.key` 与 **`redact-sent`**（脱敏跨重启占位字节一致命中 vendor 缓存）、`affinity.json`、`turn-rules.json`、`vision-cache.jsonl`、`quota-misses.json`、`pluginLeft`（已删插件保留模型绑定）、`kept-calls/`（**会话删除后保留已花用量**）以及 `agent-session-domain.db` 的真实性质澄清（它是**第三方客户端 Orca 的本地会话库**，`internal/agent/orca_titles.go` 只读其对话标题 `conversationName`，不是 Magpie 自有数据库——已在映射中归为 Orca 客户端适配只读源而非 Magpie 配置库）。
- **结论与处置**：新建 **C-MIG 迁移导入子系统**（COMP-11 挂 FP-04，**+60.0 人日**），配套 `kept-calls` 账本诚实性与配额曲线缺口原因（COMP-23 挂 FP-17，+8.5d），并在主方案附录 H 给出 **Magpie 全部本地文件与 CC 17 表真实 DDL 列名逐行映射表**。容器密码学的 AAD 绑定、`Iterations ∈ [100k,10M]` 防降级/DoS 区间校验、同口令 salt/AEAD 派生缓存（防 8 片重复 600k PBKDF2 卡死）与原生物理加密包导入器按去重后口径在 COMP-25（FP-20）补 **+7.5d**。

### 3.4 S1-D Magpie 网关与 Web 管理端面：190 个监听路由清册及多处望文生义陷阱

从 `internal/gateway` 非测试源码 `mux.Handle(Func)` 注册提取 **190 个精确 `(Method, Path)` 模式**（含常量与变量拼接全解析，剔除出站厂商 URL 后缀）。其中 **135 个**的精确 pattern 字符串未在 v1 主方案出现。最关键的新增端面语义（已逐条读 handler 注释，纠正望文生义猜测）如下：
| 端面 / 模块 | 源码注释核实后的真实语义与安全不变量 | 处置与人日 |
| --- | --- | --- |
| `/me` + `/v1/magpie/me`（`KeyPagePath`/`keyPageData`） | **Key 自助门户页**（内嵌 `keypage.html`）：持 Key 用户在浏览器查看自己的配额/用量/可用模型，并一键复制预填了当前地址的 Claude Code/Codex/OpenAI 接入配置 | COMP-18：FP-09 +4.0d（与 `/join`、`/keys` 合计 9.0d） |
| `/join` + `/v1/magpie/join`（`JoinPagePath`/`joinData`） | **不是“加入远端 Magpie 组网”！** 真实注释：`GET says whether joining is open, POST {password, name} makes the key`——LAN 共享开启时给无 Key 机器的**自助领 Key 页面**（密码换发带权限的网关 Key） | COMP-18：FP-09 +3.0d（含密码限流与未开共享不可达） |
| `/v1/magpie/keys`（`KeysPath`） | 带 TTL 签发子 Key（TTL 支持 `"1h"` 时长字符串或秒数）；源码注释铁律：**held / read-only / 受预算模型账号约束的 Key 严禁调用**以防权限放大 | COMP-18：FP-09 +2.0d |
| `/v1/magpie/native/{provider}/{path...}`（`NativePath`） | 上游厂商**原生 API 全方法直通**（GET/POST/PUT/PATCH/DELETE，不转成 OpenAI/Anthropic 统一格式而保留原生协议直达并记账） | COMP-15：FP-06（含于 9.0d） |
| `/v1/live`（`voiceLivePath`）与 `/v1/realtime/sd` | WebRTC 语音实时通话端面（call id 为 `rtc_…` 或 UUID）；源码强调一次性票据必须从地址摘除（`takeVoiceCall`）**防被访问日志/错误日志记录泄露** | COMP-15：FP-06（含于 9.0d） |
| `/v1/codex/models`（`CodexCatalogPath`）与 `/v1/search` + `/v1/search/public` | Codex 专用目录（区分 `codexAsksList` 与 ChatGPT 登录列表；受 `MAX_MODEL_CATALOG_BYTES` 约束——超限 Codex 整表拒载）；搜索 HTTP 端点（`max_results` 1..50 与片段截断，无 Key 走 `/public`） | COMP-15：FP-06（含于 9.0d） |
| `/v1/magpie/agent-config`（`AgentConfigPath`） | **给远程机器生成 Agent 配置文件内容而本机零写盘**（返回相对 agent HOME 的路径与文件内容，注释 `Nothing is written on this computer`） | 归属 FP-02 步骤与附录 I 清册 |
| `/v1/magpie/unrest`、`/told`、`/concurrency` | `/unrest` 解除冷却——旁边窗口点 Try now 必须发给实际路由网关进程（真实用户 400 事故），**仅限本机程序调用**；`/told` 同步多进程冷却缓和状态；`/concurrency` 注释铁律 **查询失败 `ok=false` 未知状态绝不等同 idle**（fail-closed） | COMP-17：FP-08 +6.5d（另含权限 Hook 与进程观测） |
| `/v1/magpie/claude/permission`、`/claude-runs` | `PermissionRequest` hook 模型辅助命令安全审查（独立 UA `magpie-action-check/1`、超时上限；注释明确模型判断不替代人眼确认）与运行中 Claude 进程列表 | COMP-17：FP-08（含于 6.5d） |
| `/v1/magpie/route-events` + `/snapshot` | 路由事件 SSE 流（**512 条环形缓冲游标重连**、心跳；**受限预算/模型/账号 Key 不得读到他人请求详情**） | COMP-16：FP-07 +4.5d |
| `/v1/magpie/skills.tar.gz` 与 `/skills/pull.sh` | Library 技能打包下载与拉取脚本；清单文件含因体积未打入包的技能名，脚本据此**只删除“自己拉过且上游清单已移除”的技能**，绝不误删用户手放目录 | COMP-21：FP-12 +5.0d（另含 `/mcp/{name}` 直通与 OwnMCP） |
| `/v1/magpie/doctor`、`/cpu`、`/heap`、`/goroutines`、`/restart`、`/trace` | `doctor` 仅本机可读带 `X-Magpie-Doctor` 头；CPU/Heap/Goroutine 为 Go pprof 诊断——Rust 重写提供等价采集与统计头，**不伪造 Go runtime 指标**；`restart` 仅回环程序可调并支持网关交接不断流 | COMP-26：FP-21 +6.5d |
| `/v1/magpie/mcp/reconnect`（`MCPReconnectPath`） | 旁边非托管窗口请求真正 `serve` 进程重连 MCP，**仅本机程序可发起**（拒绝网页与反代来源）；底层 `mcp_reconnect.go` 状态机已在 `MG-12-06`（40d）内计费 | 0 新增人日（薄端点并入 FP-12 步骤） |
| `Remote*Path` 常量族（`/v1/magpie/quotas/cards`、`/agent-models`、`/agents/report`、`/library`、`/accounts`、`/plan` 等）与 `gui-shell.md` “Remote magpie’s allowances / Agents on other computers” | 另一台机器上的 Magpie 实例额度与 Agents 纳管：上游无独立 `remote` 包（逻辑分布在 `gui`/`provider`/`netproxy`），128 个 MG 条目中也无专门独立条目，属跨包功能盲区 | 在 FP-21/FP-17 明确“添加远程实例 + 读取远端额度卡与 Agents + 远端操作代理”落点与路由归属（见附录 I 与各卡增补步骤） |
| Web 管理壳非 Passkey 机制（`internal/gui/web.go` 884 行） | `MAGPIE_WEB_KEY`（最小 `webKeyMin=16`、字符集限制）、32-hex 随机 `MAGPIE_WEB_RUNKEY`、`/?k=` 验票种 HttpOnly cookie 后 302 去掉 URL 参数（**改 Key 后旧 cookie 立即失效**）、`MAGPIE_WEB_SIGN_IN=lazycat`、`MAGPIE_WEB_URL`/`MAGPIE_PUBLIC_URL` 反代子路径（`web-subpath-api.test.cjs`） | MG-07-05 只计了 Passkey，故 COMP-20 补 **FP-09 +5.0d** |

> 此外上游还自带 **`/deepseek-chat` 内置聊天测试页**（`ChatPagePath` 及其消息/附件/模型端点）、**Ollama 兼容 `/api/chat`/`/api/generate`/`/api/show`/`/api/tags`/`/api/version`**、**无 `/v1` 前缀裸路径别名**（`/chat/completions`、`/responses`、`/messages` 等）与 `/_magpie/claude-ready` 就绪探针——全部 190 条已逐一分配归属 FP 并写入各卡步骤与附录 I 清册（含于原协议/订阅桥预算的标 0 增量）。

### 3.5 S2-A 客户端覆盖矩阵错误与 Magpie Agent 规模低估

- **cc-switch `AppType` 精确 20 项**（`AppType` 不走 serde，`as_str()` 返回 `spec().id`）：`Claude, ClaudeDesktop, Codex, Gemini, GrokBuild, OpenCode, OpenClaw, Hermes, Pi, Mcode, Kimi, Dsh, Agy, Omp, Copilot, WorkBuddy, Codebuddy, ZCode, Qoder, StepCode`。规范字符串中 `claude-desktop` 用**连字符**；`FromStr` 先 `trim().to_lowercase()`，别名全集已核出。
- **v1 事实错误**：§7.1 那行“其余 14 个 cc-switch 既有 `AppType`（含 `qwen`/`roo`/`kilocode`/`goose`/`crush`/`trae`/`iflow`/`droid`/`amp` 等……）”括号里把 **Magpie 的 Agent ID 当成了 cc-switch 枚举**（`qwen`、`goose`、`crush`、`droid`、`amp` 全不在 cc-switch `AppType` 20 项中）。已整行替换并把精确 **20 项 × 全部别名 × 6 布尔轴真值矩阵**（`AppSpec` 后端 6 布尔轴 `additive, local_proxy, route_mode, stack, desktop_app, restart_to_apply`，区别于前端 14 个 `AppCaps` 视图布尔轴）写入 §7.1.A，另附 `AppType::ordered(saved)` 自定义排序算法。
- **Magpie Agent 规模与动态机制**：`onMachineAll` 切片精确 **109 个构造项**（符号求值解析出 **109 个互不相同 ID**），涵盖大量 v1 未出现的客户端（`snow`、`cindy`、`lody`、`shelley`、`cline`、`cherrystudio`、`aionui`、`t3code`、`raycast`、`obsidian`、`zoo-code`、`mothx`、`penguin`、`pi-desktop`、`workbuddy-ai`、`cc-haha`、`copilot-jetbrains`、`cursor-local`、`open-code-review` 等）——已在 §7.1.A 给出按语义家族分组的 **109 ID 全集（数量加总严格 109）**。
- **动态与插件贡献机制**：注册链 `All() = append(builtins, pluggedAgents...)`、`builtins = append(onMachine, wslAgents()...)`、`onMachine = dropMoved(onMachineAll(...))`。动态来源包括 `omp#<name>`（`omp.go` 实测字符串拼接）、`qwenpaw#<id>`（`qwenpaw.go` 实测）、Hermes 多 profile 与 `claudeDirAgents` 自定义目录 4 类生成器。`pluggedAgents` 证明插件可动态贡献 Agent——`docs/integrating.md` 旧文“A plugin can't add a row to the Agents page”**滞后于当前固定 SHA 源码**（已在主方案记录“源码优先”裁决依据）。`ClientsIn` 只把 `WSL == "" && !a.Nested` 计入 UA 归因（WSL 双生共享本体 UA）。
- **三类非文件 wiring 通道**：配置编辑型（本仓已有）之外，上游还有 **SQLite 数据库配置写入**（如 `pi` 部分配置/适配器 SQLite 存储）、**导入链接唤起型**（`cindy.go`：`Import` 只生成目标 App 深链、不写文件，`Added` 只读探测，`Added=nil` 时 UI 如实询问用户而不谎报导入成功）和**本地运行 API 型**（Alma `localhost:23001` HTTP API、Shelley Unix socket）。主体描述符移植已含于 `MG-10-01`（80d），三通道底层写入框架新增 **COMP-04（FP-02 +10.0d）**。

### 3.6 S2-B 预设数量“1,106+”失真（用 TS 编译器实测更正为 2,235 / 183）

用 Node + TypeScript 编译器（stub `zod`、`smol-toml` 模块解析）直接执行 20 个 `*ProviderPresets.ts` 模块，结果 0 报错：
| 口径 | 实测精确值 | 说明 |
| --- | --- | --- |
| 跨 20 个 App 主预设数组记录合计 | **2,235 条** | 各 App 精确长度：claude 153、claude_desktop 142、codex 151、gemini 56、grokbuild 57、opencode 121、openclaw 134、hermes 133、pi 129、mcode 128、kimi 127、dsh 128、codebuddy 53、copilot 127、omp 128、qoder 126、stepcode 129、universal 2、workbuddy 152、zcode 59 |
| 按 `name` 跨 App 去重独立名称 | **183 个** | 大量不同 App 预设是同一预设家族（`name`）在不同客户端的投影；应按“预设家族模板 + 生成规则”移植再按 20 数组展开，而非手抄 2,235 行 |
| MCP 预设 `mcpPresets` | 5 条 | 独立数组 |
| WorkBuddy Chat 预设 `workbuddyChatPresets` | 73 条 | `chatCompletionsPresets` 152 与 `workbuddyProviderPresets` 152 重叠不可重复相加；`dshOnlyPiPresets`/`mcodeOnlyPiPresets` 为子集数组亦不可重复加 |

已在主方案清除全部 8 处旧 `1,106` 说法，新增 **COMP-08（FP-04 +5.0d）** 构建期 golden JSON 导出 + SHA-256 逐字节对拍测试，并补 **COMP-09（FP-04 +4.5d）** 分 AppType `FieldSpec` 表单 Schema 矩阵（对应 `services/provider/` 22 个专属文件 15,917 行与前端 `ProviderForm.tsx` 3,489 行、`CodexFormFields.tsx` 2,577 行等专属大表单）。

### 3.7 S2-C i18n 语言集无缺口但格式/插值/覆盖源冲突严重

- 实测主 `i18n.js` 各语言键数：`zh` 7,351、`zh-TW` 7,374、`ja` 7,374、`de` 7,374、`ko` 7,381；连同 8 个词典文件（主 + library 1,734 / routing 1,272～1,273 / usage 327 / redact 170 / sessions 131 / skydive 98 / otel 9）后各语言合计约 **11,092～11,123 键/语言**（v1 未给出真实规模）。
- **硬冲突**：上游用**英文原文做 key + `{name}` 单花括号占位 + 内联 HTML 标签 `<b>/<a href>/<code>`**（`docs/translating.md` 规范），Go 侧托盘/告警用 **`%s` / `%d`**；而 v1 只写 i18next 默认 `{{name}}` 双花括号（全文 `{name}` 0 匹配）。直接合并会导致占位符不替换；粗暴转义内联标签会丢格式，不过滤则引 XSS。
- **翻译范围远超 JS 词典**：还包括 `internal/uilang` 系统语言探测、托盘菜单 `traymenu.go`/`traywords.go`、十余个告警文件（`quota_alert.go`/`signin_alert.go`/`mask_alert.go`/`turn_done.go`/`bark_text.go`/`elevated.go`/`installdir.go`/`webview2.go`）、`/me` 页 `keypage.html`、聊天页 `chatpage/magpie.js`、Artifacts `shell.js`/`app.go`、`internal/agent` `Labels` 与 `settings.Langs`，以及韩语助词规则（如 `{name}을/를`）。上游验收测试为 `i18n-keys.test.cjs`、`i18n-en-no-cjk.test.cjs` 与 Chromium/WebKit 多语言套件。
- **处置**：COMP-29（FP-25 +5.0d）建设离线词典编译器（英文 key → 稳定语义 key + 英文 fallback alias）与跨语法插值/白名单标签渲染器及 CI parity 门禁。

### 3.8 S2-D 环境变量全量兼容缺口、便携模式与 `data move`

- **Magpie 侧**：非测试非 testdata Go 源码中 `MAGPIE_` token 共 **100 个**，精确拆分为 **99 个完整环境变量** + **1 个动态拼接前缀 `MAGPIE_OTEL_`**（代表 `MAGPIE_OTEL_*` 子变量族）；另有 `internal/plugin/host.go` 按 key 向 Bun 插件子进程动态透传环境变量。**21 个完整变量连第一轮 `magpie-audit` 底稿都没收进去**：`MAGPIE_ASIDE_STATE`、`MAGPIE_CLIP_PNG`、`MAGPIE_COM`、`MAGPIE_DEV_CONTROL`、`MAGPIE_DEV_ROLE`、`MAGPIE_DEV_UI`、`MAGPIE_DRY_PROVIDERS`、`MAGPIE_ENV`、`MAGPIE_KEPT_UPDATE`、`MAGPIE_MCP_CALLBACK`、`MAGPIE_MCP_TOOLS`、`MAGPIE_NAME`、`MAGPIE_NO_SHORTCUT`、`MAGPIE_OMARCHY_FONT`、`MAGPIE_PATH`、`MAGPIE_REPLACES`、`MAGPIE_SHELL_PROBE`、`MAGPIE_SKILLS_DIRS`、`MAGPIE_STATS_HOST`、`MAGPIE_THEME`、`MAGPIE_TRASH_PATH`。v1 主方案未提及的完整变量更多。
- **cc-switch 侧**：非 `*_tests.rs` Rust `env::var`/`var_os`（含常量间接引用解析）共 **98 个变量名**，本轮精确区分 **72 个运行期功能/路径变量**（含 `CLAUDE_CODE_GIT_BASH_PATH`、`PI_CODING_AGENT_DIR`、`OPENCODE_DB`、`KIMI_DISABLE_OAUTH_LOCK` 等客户端原生识别变量，写入客户端配置时必须保留原名）与 **26 个测试沙箱专用变量**（仅测试使用，生产忽略防污染）。
- **优先级与隐私硬开关**：`BUDDY_SWITCH_*` > 上游兼容变量；`DO_NOT_TRACK=1` / `MAGPIE_NO_STATS=1` 与配置读取失败一律 fail-closed 禁遥测。另补上游遥测/Partners 模块的**去上游化完整实现**（默认上报地址空列表零外联，不内置上游 PostHog key/host——COMP-24）。
- **便携模式与搬迁**：上游 `internal/appdir` 除环境变量外还支持 `.portable` 标记文件、可执行文件旁 `data/` 目录识别与 `data move <folder>` / `data move --home` 安全搬迁（v1 仅写 `BUDDY_SWITCH_HOME`）。
- **处置**：COMP-05（FP-03 +6.0d）与 COMP-06（FP-03 +8.0d），并在主方案附录 G 给出 99 个完整变量 + CC 全部 98 个变量逐行映射表。

### 3.9 S2-E 备份恢复密码学细节、差分更新、深链 16 参数、Relocate 与桌面壳事故契约

| 模块 | 上游源码/规范关键契约（v1 缺失部分） | 补差处置 |
| --- | --- | --- |
| 差分补丁更新完全缺失 | `reference.md ### Patches`：`DELTAS.json` + `zstd -19 --long --patch-from`（实测约 4.5MB 替代 45–115MB 整包，Mac Tree 差分）；纳入 SHA256SUMS 签名清单与 attestation；客户端打完再验目标 SHA-256 / codesign，失败自动回退整包（`DELTAS.json`/`patch-from` 在 v1 均 False） | COMP-31：FP-25 +10.0d |
| CLI `--help` 全局前置拦截（真实事故 #1457） | `helpAsked` 必须在写盘/启动前拦截任意位置 `-h`/`--help` 及 `args[1]=="help"`（上游曾因 `snow --help` 把模型名写成 `--help`、`serve --help` 误启网关）；`main.go` 合并 72 个 case 字符串、`helpFor` 48 case、`usage` 193 非空行（v1“约 115 子命令词/60 命令族”为粗估） | COMP-27：FP-22 +5.0d（常规 CLI 命令不重复计） |
| `magpie://import` 16 参数与 `/plugin` 深链 | 16 参数规范（`anthropic` 根不带 `/v1`、`google-vertex` 禁作 `preset` 参数、原生图标上限 **1 MB** 支持 GIF/ICO/SVG 比 v1 深链 256 KiB 大、`balance_path` 含 `$`/`/`/`;`/`@` 表达式、`balance_method` GET/POST）；`magpie://plugin?name=` **只打开详情弹窗绝不自动安装**；网页 `/import#fragment` 导入；`integrating.md` “无绕过用户静默注册 Agent/安装插件接口”负向红线 | COMP-28：FP-24 +6.0d |
| Claude 会话 Relocate 完整安全契约 | `docs/session-relocation.md`：目标目录必须尚不存在（禁合并）、拒绝最近 1 分钟写入/畸形/符号链接/长哈希名、`--from --to` 预览 JSON + `--confirm <token>`（源变令牌失效）、`CLAUDE_CONFIG_DIR` 与 WSL 同 distro 解释、只改顶层 `cwd` 不改正文历史路径、`magpie-relocations/project-*/original` 存扫描器外与 manifest 恢复 Undo | COMP-22：FP-16 +4.0d |
| Windows/Linux 桌面壳五大血泪事故 | `gui-shell.md`：① `WM_DISPLAYCHANGE` 回调泄漏超 2000 次拖死网关；② 无边框最大化旧工作区副本遮任务栏（`WM_NCCALCSIZE` 实时重算）；③ 退出死锁 `#6705`（`WH_CBT`/`msctf` 退出前必须 `unhookNoActivate`）；④ 电池 Efficiency Mode（`ProcessPowerThrottling` 主进程与运行时宿主节流，AC/前台解除）；⑤ Linux `PRIMARY`→`CLIPBOARD` 顺序与 Wayland 回读失败 501 + 三级复制回退。另有 Omarchy 主题与 `magpie-bun` 二进制命名供代理软件 `PROCESS-NAME` 匹配、`argv[1]` URL 深链前置拦截与历史 `ccswitch` 绑定归还 | COMP-30：FP-25 +9.0d（含 Omarchy 与本仓品牌图标生成脚本） |
| 余额解析器精细度 | `balance.go` 2,725 行 81 函数：12+ 专用厂商解析（DeepSeek/Split、MiniMax、Moonshot、OpenRouter FreeDaily、Vercel、SiliconFlow 失效识别、智谱、StepFun、ModelScope、AiHubMix、CommandCode、小米 MiMo）+ 算术/极值/`@` 时间表达式求值 | COMP-10：FP-04 +5.0d |
| Fault-in-handoff 与状态信封外实用端面 | 已在 §3.4 逐项列明 | COMP-15～26 |

### 3.10 S2-F 上游权威规格路径 0/20 引用与错误路径、GUI 测试金矿未利用

- **路径引用缺失**：Magpie `docs/subsystems/` 下 20 篇详规在 v1 主方案中**精确路径引用为 0/20**（仅 8 篇因文件名是通用词被误匹配）；`docs/reference.md`（6,312 行）、`docs/integrating.md`（218 行）之外，`code-standards.md`（334 行）、`translating.md`（283 行）、`session-relocation.md`（60 行）、`contributors.md`（126 行）在 v1 全文 0 提及。v1 还有 **3 处错误路径 `docs/artifacts.md`**（磁盘真实路径为 `docs/subsystems/artifacts.md`）。cc-switch 侧 `docs/agy-route-stack-design-zh.md`、`docs/guides/aggregation-mode-guide-zh.md` 等设计规范也未在对应步骤中点名。
- **GUI 手写 JS 与 2,672 个浏览器测试金矿**：Magpie 生产 GUI 是手写无框架 vanilla JS（`app.js` 头注释 `No framework.`），`internal/gui/assets` 非 vendor `.js` 精确 **275 文件 / 172,723 行**（全仓非测试 `.ts/.tsx` 仅 1 个 90 行文件）。上游自带 `internal/gui/tests/` 下 **`*.test.cjs` 精确 2,672 文件 / 438,955 行**（另有 fixture 24 文件 / 2,112 行），由 Makefile 驱动 Playwright Chromium + WebKit 跑真实页面。v1 写的是“非 vendor 测试 288 文件 / 187,537 行”（无法复现的混合口径），且完全没有利用这 2,672 个现成测试。
- **非 `internal/` 79 个非测试 Go 文件（23,745 行）游离在外**：`third_party/` 5 个本地 `replace` fork 共 45 文件 / 21,605 行（`yaml.v3` 11,328 行、`jsonschema` 5,632 行、`govalidator` 3,189 行、`go-toast` 1,026 行、`clipboard` 430 行，`go.mod` 有 5 条 `replace` 指向本地目录，具体 fork 差异未逐行审计前不能假设与官方版完全一致）；`build/` 6 个工具共 1,489 行（`assetpack`、`chatpack`、`conpty` 双哈希校验下载 ConPTY、`datapack`、`delta` 差分、`icon/gen.go`）；`plugins/` 15 个业务插件薄壳 + `all`；根 `main.go`（blank imports 与 `THIRD_PARTY_NOTICES` 内嵌）；`site/`（营销静态站不搬，但 `site/worker.js` 的 Stable 晋升账本 KV cron `*/15` 与分享页协议要抽取）。
- **处置**：主方案新增附录 F（20 篇 `subsystems/*.md` + 6 篇顶层文档 + CC 19 篇关键设计文档精确路径映射 + **“上游契约提取门禁”**与 G7 `open=0` 准出）与附录 J（非 internal 资产、Go build tags 到 Rust feature 映射与前端大文件 shadcn 组件映射）；新增 **COMP-07**（5 fork 差异审计 +3.0d）、**COMP-32**（G7 回放基建 G7.7～G7.9 共 **+36.0d**），G7 由 88.0d 增至 **124.0d**。

### 3.11 S2-G 实施卡 `steps` 条目级追踪断链（“表里有 ID ≠ 步骤有任务”）

v1 虽然把每个 CC/MG ID 都写进了各卡 `8.x.5` 归属表并把人日算进 `base_days`，但对 `8.x.3` 实施步骤正文做精确子串扫描发现：

| 统计口径（v1 补丁前实测） | 步骤中出现次数/总数 | 占比 | 典型断链现象 |
| --- | --- | --- | --- |
| 全部 412 条 CC 条目（含 0 人日项） | 3 / 412 | 0.7% | 许多步骤只写“实现 CC-PRX 系列”之类的笼统话 |
| 其中 280 条 CC 缺口条目（🟡/🔵/❌） | 2 / 280 | 0.7% | FP-20、FP-17、FP-05、FP-24 等大量缺口条目在步骤正文里完全没被点名 |
| 128 个 MG 功能条目 | 8 / 128 | 6.2% | FP-01（0/7）、FP-02（0/4）、FP-12（0/7）、FP-16（0/7）、FP-25（0/6）等卡步骤 0 点名 MG ID |

**修复结果**：本轮在不重排原有 `1..k` 步骤编号的前提下，向 28 张卡追加定制化 COMP 子步骤、上游规格契约提取步骤、路由注册对齐步骤与剩余条目差集闭环子步骤。v2 实测：**412/412 条 CC（100.0%）与 128/128 个 MG（100.0%）均以带反引号的精确 ID 出现在所属卡 `8.x.3` 步骤中**，且附录 E 为每一条给出真实存在、且该行正文确实包含该 ID 的步骤编号（写盘前硬断言，0 悬空步骤号）。此补全**不额外增加任何追踪人日**（相应条目的工作人日已全部计入 `base_days`）。

## 4. 第一轮文本与过程自我纠错记录（诚实透明台账）

| 事项 | 问题或风险 | 最终处理 |
| --- | --- | --- |
| 1. `comp_quant.py` 初版跨 MG 正则误归属 | 第一版定量脚本用粗暴正则把行内备注里提到的 MG ID 当成该文件归属列，只匹配 29/154 包，得出荒谬 LOC/人日密度——**那组密度比率全部作废**，不作为任何结论或人日依据。 | 正确解析附录 MD 分组小标题与包名行，154/154 唯一归属、3,390 文件 / 1,086,557 行与逐文件实测 0 差异 |
| 2. “文件未按文件名点名率”不等于“功能未算” | 按文件名搜 CC `r[2]` 或 MG 正文点名率很低（3,390 个 Go 文件仅约百余个被写文件名），这是因为 MG 条目按包/子系统命名（颗粒度现象），不能据此推断 95% 文件功能漏算。 | 只对**整子系统/重要单文件在主表 r[2] 与主方案均无归属**的项目（`mode/*`、`content_encoding` 等）判真漏认领 |
| 3. 预设数“1,106 静态 + 8 派生家族”不准 | v1 文本写的预设规模与源码真实模块导出对不上 | 用 TS 编译器真实执行模块实测 2,235 跨 App 记录 / 183 去重名称并更正全文 |
| 4. `AppType` 混入 Magpie 名称 | v1 §7.1 括号里混入 `qwen`/`goose`/`crush` 等非 cc-switch 枚举 | 替换为机械解析 `app_config.rs` 的精确 20 项矩阵 |
| 5. GUI 测试“288 文件 / 187,537 行”口径不可复现 | 该数字最接近 `assets` 下非 vendor `.js+.css`（289 / 186,927），把 CSS 算进了测试 | 更正为 `275 / 172,723` 生产手写 JS 与 `2,672 / 438,955` `.test.cjs` 两个各自严格可复现的口径 |
| 6. 路由端面望文生义的自我纠正 | 未读注释前可能把 `/v1/magpie/join` 猜成“纳管远端实例”、把 `told` 猜成普通已读回执 | 读源码注释后确认 `/join` 是 LAN 密码自助换 Key 页、`told` 是多进程冷却缓和通告，按真实语义写步骤 |
| 7. `pluggedAgents` 与 `plugins.yml` 真伪核实 | 一度因旧 `integrating.md` 文字怀疑插件不能加 Agent，或怀疑 `plugins.yml` 文件名笔误 | 源码实证 `All()` 拼接 `pluggedAgents`、`builtins.go` 读取 `plugins.yml`——以源码为准补全 |
| 8. 补差初稿中去重前估值的自我削减 | 初拟补差曾考虑给跨 OS 路径重映射、`statusline`、MCP Router 等加 15～18d | 逐条查 MG 原文子项人日后拦截重复，FP-20 补差从 15d 降到 7.5d、FP-12 从 17d 降到 5.0d、statusline/Hub 减至 0 增量 |

## 5. 去重拦截与 32 项补差总账（模型精确计算结果）

| 补差维度 | 数值 |
| --- | --- |
| FP 内 COMP 补差（31 个包） | +274.7 人日 |
| G7 专项补差（COMP-32：G7.7 测试分类提取 12d + G7.8 双引擎回放 harness 12d + G7.9 核心域 ≥600 用例闭环 12d） | +36.0 人日（G7 由 88.0 增至 124.0 人日） |
| 28 个 FP 净基准 | 2653.7 → **2928.4** 人日 |
| 终态总基准（含 G0 28.0 + G7 124.0） | 2769.7 → **3080.4** 人日（≈12.32 人年） |
| 三点估算（乐观 0.8 / 基准 / 保守 1.3） | 2464.3 / 3080.4 / 4004.5 人日 |
| 非门原子任务块与关键路径下界 | 393 个（v1 为 357 个），全部 ≤8 人日且 Kahn 断言无环；关键路径理论下界 92.7 工作日（v1 为 92.1） |

### 5.1 去重拦截台账（与主方案附录 D.2 完全一致）

#### D.2 去重拦截台账：哪些“看似没写”其实已在原预算内（0 新增人日）

第二轮核查中，有相当一部分初步扫描命中的“主方案未点名项”在核对 MG 条目原文的**子项人日分配**后，证实已经被计费。若不加区分地把它们全部加人日，会重蹈重复计费覆辙。下表逐项记录拦截理由：

| 初查命中项 | 已计费 MG/CC 条目与位置 | 上游条目原文子项证据 | 本轮处理 |
| --- | --- | --- | --- |
| HTTP statusline 端点 `/v1/magpie/statusline` | `MG-22-03`（FP-22，7 人日） | 原文明确写“实现 HTTP `GET/POST /v1/magpie/statusline`（受 keyModelRoutes 模型面 Key 约束）” | 0 人日，仅把精确路径与 `local(r) \|\| sharedWith(r)` 鉴权写入 FP-22 步骤 |
| MCP Router / MCP Hub、`/mcp/run/`、`mcp_reconnect.go` 自动重连 | `MG-12-06`（FP-12，40 人日） | 原文标题即“MCP 托管路由 Hub（MCP Router）与 stdio 进程复用”，点名 `mcp_hub.go`、`RunPath="/mcp/run/"`、`mcp_reconnect.go` | 0 人日补 MCP Hub 步骤细节（同名条目去重、Codex 代理 502 stdio 桥）与 `/v1/magpie/mcp/reconnect` HTTP 薄壳（复用原状态机） |
| 设置 MCP 服务器 `settingsmcp` 与 `/mcp/magpie/settings` | `MG-03-02`（FP-23，5 人日） | 原文明确写 `settingsmcp` + `SettingsMCPPath` 允许有权限 Key 通过 MCP 读写设置、秘密不返回明文 | 0 人日，在 FP-23 步骤与验收中精确点名 |
| 跨机备份的路径重映射（`/Users/...` ↔ `C:\Users\...`、WSL）与 `--no-keys` 秘密剥离（OTLP headers/Webhook/API Key/OAuth/Passkey） | `MG-17-02`（FP-20，22 人日） | 原文明确写“跨机器恢复时把原机器绝对路径转换为本机 HOME、跨 OS macOS↔Windows 路径风格转换、WSL 路径专门处理、无 Key 备份自动剥离 OTLP headers/secret 字段（secret_fields schema 注解）” | 0 人日；COMP-25 只补未列的 16/32MiB 技能边界、跨 OS MCP command 启动形态不覆盖与非交互插件默认 |
| CLI 的 `Backup/Sync/Profile/Doctor/Data move/Daemon 服务安装/Licenses/Heap/Update` 与 `--json` 契约测试 | `MG-22-01`（FP-22，70 人日）第④子项 | 原文第④子项明确分配 **16 人日**专门覆盖这些命令与 `--json` 契约测试 | 0 人日重复；COMP-27 仅补 `gateway-key` 12 子组细节与 `helpAsked` 全命令无副作用测试生成器 |
| 用量查询 JS 脚本沙箱（`usageScript`、`rquickjs`、`template_type=="custom"`） | CC-PRV-16（❌ 3.0d）+ CC-PRV-17（❌ 2.0d），均在 FP-10 | 审计主表已判 ❌ 计缺口人日 5.0d 并分在 FP-10，只是 FP-10 steps 没写出 `usageScript` 字样 | 0 人日，在 FP-10 步骤补点名与 `base_url` SSRF 校验验收 |
| Web 管理页 Passkey / WebAuthn | `MG-07-05`（FP-09，9 人日） | 覆盖 passkeys.json/webauthn_credentials、按 Key 哈希绑定与 WebAuthn 规范第 6.1.1 节严格验证 | 0 人日；COMP-20 仅补非 Passkey 的 `MAGPIE_WEB_KEY`/Cookie/runKey/反代子路径 |
| What's new since last update、3 天 dismiss 更新胶囊 | `MG-23-03`（FP-25，24 人日）子项 | 原文子项分配明确写“通道与多镜像 feed、What's New、dismiss 6 人日” | 0 人日；COMP-31 只补原预算没有的 `DELTAS.json` + zstd 二进制差分补丁 |
| 上游 GUI 页面与面板全量视图 | `MG-21-01`（40 人日，扣 32d 跨域重复后净计 8d）+ 各业务域 MG 条目 UI 工时 | `MG-21-01` 已枚举 Providers/Usage/Gateway/Routing/Models/Library/Memory/Sessions 等全部页面，且注明各领域 UI 已计入领域条目（扣重 32d） | 0 新增 GUI 页面人日；在 FP-11 / 各域 FP 步骤中把 275 个 `internal/gui/assets` 手写 JS 模块映射到 `src/v4` 对应页面，并在 §10 明确 vanilla JS 无框架源码须重写为 React/shadcn 组件而非照搬 |


### 5.2 32 个补差包逐包汇总（与主方案附录 D.3 一致）

#### D.3 32 个补差包（COMP-01～COMP-32）全量工作分解与人日闭合

| COMP 编号 | 目标 FP / 阶段 | 补差人日 | 上游源码与证据锚点 | 为何原模型未覆盖 | 与既有预算的不重叠边界 |
| --- | --- | --- | --- | --- | --- |
| COMP-01 | FP-01 | 1.5 | cc-switch src-tauri/src/config.rs、services/config.rs 及 MG-01 edit 语义差集列 | 审计主表 CC-CFG-05/13/14/16/17 五条标 ✅ 计 0 人日，但差集列写明 5 个尚未对齐子项 | toml_edit/jsonc 词法底座已在 FP-01 原 47.0d 计，此处只计 5 个边角子项适配与回归测试 |
| COMP-02 | FP-02 | 18.0 | src-tauri/src/mode/{controller.rs(2383行),stack.rs(2411行),operation.rs(1262行),contract.rs(173行),state.rs,live-state.json} 及 docs/agy-route-stack-design-zh.md(232行) | mode/controller.rs、stack.rs、contract.rs 在 412 主表 r[2] 上游位置 0 主认领；operation.rs 仅被通用事务 CC-CFG-06 顺名关联、state.rs 被窗口状态记忆 CC-SYS-19 同名误认领；CC-CLI-01 把 Stack 模型卡当“可按需补”标 0 人日 | 与 CC-CFG-06 通用文件事务不同：此处实现 mode 领域状态机（live-state.json 持久化、直连↔路由模式转换、Stack 多模型叠加解析与 7,964 行上游 mode_tests golden 对拍） |
| COMP-03 | FP-02 | 10.7 | cc-switch app_config.rs spec 6 布尔轴 + 各 CLI 编辑器模块 + docs/{qoder-cli-integration-zh.md,step-code-integration-zh.md,copilot-vscode-sync-zh.md,kimi-code-integration-zh.md} | 13 条 CC-CLI 标 ✅ 0 人日但差集列留有“未对齐/需核对”项；CC-CLI-19 Qoder BYOK 写 ~/.qoder*/settings.json wiring 与 CC-CLI-15 Copilot 官方卡启动式行为尤其明确 | 不计底层 config_io 写入引擎（FP-01 已计），只计各客户端专属字段映射、目标文件位置与还原规则 |
| COMP-04 | FP-02 | 10.0 | internal/agent/agents.go onMachineAll 109 构造项 + 4 类动态生成器（omp#<id>, qwenpaw#<id>, hermes profile, claudeDirAgents）+ pluggedAgents + dropMoved(migrations.json)；Alma localhost HTTP API、Shelley Unix socket、cindy Import 链接唤起 | MG-10-01 的 80d 文本以配置文件描述符为主，本仓 wiring 目前只有文件写入通道；SQLite 存储型 Agent、只发深链不写文件的导入链接型（Added=nil 如实询问用户）、本地运行 API 型三种通道在本仓 wiring 层尚无原语 | 109 描述符字段与检测规则的逐文件移植主体已计 MG-10-01（80d），此处只计新增 3 类底层写入通道框架与统一 restore 语义 |
| COMP-05 | FP-03 | 6.0 | 非测试源码实测 99 个完整 MAGPIE_* 变量（21 个连底稿都未提及，如 MAGPIE_SKILLS_DIRS/MAGPIE_REPLACES/MAGPIE_STATS_HOST 等）+ MAGPIE_OTEL_* 前缀族 + CC Rust 98 个 env 字面量（72 个运行期 + 26 个测试沙箱专用） | 主方案此前全文未出现其中 89 个 MAGPIE_* 变量，且未定义本仓 BUDDY_SWITCH_* 与上游变量的优先级冲突规则 | 本仓已有 env 冲突检测 UI，补的是统一解析层与上游双变量名兼容规则（可放在 FP-03 env 模块，不在 UI 重复做） |
| COMP-06 | FP-03 | 8.0 | internal/appdir（MarkerName=".portable"、DataName="data"）+ internal/cli data move <folder> / data move --home 语义 | 主方案“便携模式”仅当环境变量 BUDDY_SWITCH_HOME 被提及，源码实际支持零环境变量靠 .portable 标记文件/可执行文件旁 data 目录识别与命令式搬迁 | 与云同步/备份不同，这是本机数据目录位置切换与搬迁引擎 |
| COMP-07 | FP-03 | 3.0 | Magpie go.mod 5 条 replace 指向 third_party/{yaml.v3(11,328行), jsonschema(5,632行), govalidator(3,189行), go-toast(1,026行), clipboard(430行)}，LESSONS 记载 d76f5646dc 将 Wails/go-toast 拷出 module cache 修改 | 这 5 个 fork 共 21,605 行在 internal/ 154 包之外，v1 人日与包映射完全未包含；若按官方原版 crate 默认假设替代，可能丢失 fork 定制补丁语义 | 只计 fork delta 行为审计与 Rust 等价 crate（yaml/saphyr、jsonschema、validator、tauri/WinRT toast、arboard）的差异对拍，不逐行翻译 Go 库 |
| COMP-08 | FP-04 | 5.0 | TypeScript 编译器实际执行 20 个 *ProviderPresets.ts 实测：主数组跨 App 合计 2,235 条记录、按 name 去重 183 个；mcpPresets=5、workbuddyChatPresets=73（dshOnly/mcodeOnlyPiPresets 为子集不重复加） | v1 方案写成“1106 静态 + 8 派生家族 / 1106+”（无逗号记法指旧粗估值），经用 TS 编译器真实求值上游模块证明数字不准且跨 App 存在大量同家族投影 | MG-04 供应商与预设目录已有基础人日，此处专门补预设家族生成规则移植与 20 个数组构建期 golden SHA-256 自动对拍器（替代手抄） |
| COMP-09 | FP-04 | 4.5 | cc-switch services/provider/ 22 个专属编辑器/direct 文件共 15,917 行 + 前端 ProviderForm.tsx(3489行)、CodexFormFields.tsx(2577)、PiProviderForm.tsx(2455)、ClaudeDesktopProviderForm.tsx(1758) 等按 AppType 专属字段 | v1 只有统一 ProviderForm/FieldSpec 概念，未将 15 个前端专属大表单与 22 个后端专属编辑器文件逐字段映射成 FieldSpec 字段规格矩阵 | 前端组件渲染复用本仓 shadcn 表单（FP-11/MG-21-01 预算内），这里只计后端 FieldSpec JSON Schema 生成、校验规则与分页 API 拉取 |
| COMP-10 | FP-04 | 5.0 | internal/provider/balance.go 2,725 行 81 个函数（DeepSeek/Split、MiniMax、Moonshot、OpenRouter FreeDaily、Vercel Credits/Pass、SiliconFlow 失效识别、智谱、StepFun、ModelScope、AiHubMix、CommandCode、小米 MiMo 等）及 magpie://import balance_path 参数 | MG-04-04 覆盖余额概念，但 v1 steps 未细化 12+ 专用解析器及 `;` 分段、`$` 取值、`/` 聚合、`@` 时间戳的表达式 DSL 求值器；也与深链导入 balance_path 参数直接耦合 | 在 MG-04-04 原预算基础上补余额解析专用连接器与 DSL 求值器的明确增量（余额 UI 卡片在 MG-21-01 已计） |
| COMP-11 | FP-04 | 60.0 | cc-switch 17 张常驻 SQLite 表（实测 CREATE TABLE DDL）+ ~/.cc-switch/config.json 回退 + CCSWITCH ENC v2 本地备份；Magpie ~/.config/magpie 扁平文件族 48+ 文件（providers.json 含 pluginLeft、logins.json、caller-keys.json、library.json、plugins.yml、plugins.json、bun.lock、stash.json、applied.json、affinity.json、turn-rules.json、kept-calls/、trash/ 等） | v1 虽有 G7.3 迁移演练与零散导入描述，但没有承担“从双上游完整迁移全部存量用户数据”的独立工程子系统人日与逐表逐文件映射器；尤其 session_log_sync/session_usage_dedup 不迁移会导致重扫会话双计费 | 只处理上游“本地现役目录/数据库”只读快照迁移；Magpie 加密备份文件 .magpie-backup 与云同步容器加解密归 FP-20（COMP-25 已严格去重），本项复用其解密接口 |
| COMP-12 | FP-05 | 5.5 | CC-AUTH-01/02/03/04/10/11（6 条标 ✅ 但写“需核对”）、CC-AUTH-37（诊断包日志零泄密）、CC-AUTH-38（各客户端运行中判定信号矩阵） | “需核对”在完全移植口径下不能按 0 人日挂账；37/38 两条具体差集未排步骤 | 复用 FP-05 授权中心与日志脱敏底座，只补这 8 个具体子项 |
| COMP-13 | FP-06 | 8.0 | cc-switch src-tauri/src/proxy/content_encoding.rs(413行) 与 src-tauri/src/proxy/forwarder/request_compression.rs(232行) 在 412 主表 r[2] 0 匹配，主方案 request_compression/content-encoding 全文 0 提及 | 完全未建模：客户端发送 zstd/gzip/br/deflate 压缩请求体时，协议转换与 mutator 需要解压→改写→按上游编码重压缩或剥头透传，并防解压炸弹 | 独立出站编解码层，与 SSE 响应流转换状态机（MG-05-09 已计）分层，不重复计 SSE 帧状态机 |
| COMP-14 | FP-06 | 15.0 | CC-PRX-10(外部供应商聚合网关未实现，4.0)、04(hermes/openclaw/agydesktop 接管，2.5)、05(TOML/JSONC/YAML/Env 方言映射，2.0)、29(SSRF 自身端口/回环防护，1.5)、31(per-app token 与回环无 Key，1.0)、43(失败请求计费与 request_id 幂等，1.0)、06(多 profile restore，1.0)、01(Tauri/serve 双宿主统一编排，1.0)、14(策略参数映射，0.5)、33(端点 body 上限，0.5) | 10 条标 ✅/♻️ 0 人日但差集明确“未实现”或列具体未对齐点（CC-PRX-10 聚合网关核心对象未实现，上游有 docs/guides/aggregation-mode-guide-zh.md 222 行专文） | 在 FP-06 原代理骨架之上补具体未覆盖的差集，基础五段管线不重算 |
| COMP-15 | FP-06 | 9.0 | internal/gateway 源码常量与注释：NativePath="/v1/magpie/native/"（GET/POST/PUT/PATCH/DELETE 原生厂商 API 直通）、voiceLivePath="/v1/live"（rtc_…/UUID call id，takeVoiceCall 从地址剥离票据防日志泄露）与 /v1/realtime/sd、/v1/search 与 /v1/search/public（1..50 max_results、snippet_max_length）、CodexCatalogPath="/v1/codex/models"（codexAsksList 与 MAX_MODEL_CATALOG_BYTES 上限） | v1 虽写了 WebRTC/多模态泛词，但未点名 /v1/magpie/native/ 原生直通、/v1/codex/models 专用目录及 Codex MAX_MODEL_CATALOG_BYTES 拒载上限、/v1/search 双端点契约与 /v1/live 票据防日志泄露机制 | 在 MG-05/MG-06 协议网关基础上补上述 4 组具体端点与限制契约，不重复计通用协议转换器 |
| COMP-16 | FP-07 | 4.5 | internal/gateway RemoteRoutePath="/v1/magpie/route"、RemotePlanPath="/v1/magpie/plan"、routeEventsPath="/v1/magpie/route-events"、routeSnapshotPath="/v1/magpie/route-events/snapshot"、routeEventsKeep=512 | v1 已有 route_decisions.jsonl 落盘审计，但缺少 HTTP 实时订阅流、断线游标补拉（512 条环形缓冲）与受限 Key 可见域隔离契约 | 决策日志落盘已在 FP-07/FP-17 内，此处只计流式订阅端面与缓冲/权限过滤 |
| COMP-17 | FP-08 | 6.5 | internal/gateway UnrestPath="/v1/magpie/unrest"（真实事故：旁边窗口点 Try now 打在非路由进程报 400）、ToldPath="/v1/magpie/told"（app 与 serve 并存冷却缓和同步）、ServedBusy "/v1/magpie/concurrency"（注释明确 unknown ok=false 绝不等同 idle）、ClaudeCheckPath="/v1/magpie/claude/permission"（PermissionRequest hook，UA magpie-action-check/1，模型判断不替代人工）与 ClaudeRunsPath="/v1/magpie/claude-runs" | v1 失败转移与冷却策略未覆盖多进程（Tauri 窗口进程与独立 serve 进程并存）之间的冷却状态互通，也缺 /concurrency 未知≠空闲铁律与权限审查 Hook 端点 | rest_policy 基础存储已在账本/网关内，补的是跨进程端点与 4 个契约规则 |
| COMP-18 | FP-09 | 9.0 | internal/gateway KeyPagePath="/me" 与 keyPageData="/v1/magpie/me"（keypage.html 内嵌，展示配额/用量/模型与预填当前地址的接入配置）、JoinPagePath="/join" 与 joinData="/v1/magpie/join"（lanGuard 开启共享时无 Key 机输密码+名字领 Key，POST {password, name}）、KeysPath="/v1/magpie/keys"（issuedKeyBody TTL 支持 "1h" 字符串或秒数，注释严禁受限 Key 调用） | v1 Key 权限矩阵（MG-07-05 Passkey 等）完整，但完全没有 /me 个人 Key 自助门户页、/join LAN 密码领 Key 页与 TTL 子 Key 签发 HTTP 端点及其权限放大防护 | 复用 FP-09 Key 权限模型签发底层，只计 3 个 HTTP 端面、页面模板与防越权规则 |
| COMP-19 | FP-09 | 7.0 | docs/integrating.md §1：GET /api/hello 返回 {name,version}、默认端口 127.0.0.1:3425（settings.json port）；Key 命名归因 Bearer magpie-<app-id>（或 x-api-key），Usage/请求日志/按 agent 路由规则归到 <app-id> 名下；internal/agent ClientsIn 只把 WSL=="" && !a.Nested 计入 UA 归因 | v1 完全没有 /api/hello 发现端点与 magpie-<id> 隐式归因规则，第三方生态工具按上游规范探测不到网关 | 复用本仓鉴权中间件与 usage 归因字段，只加握手端点、隐式归因映射器与兼容开关 |
| COMP-20 | FP-09 | 5.0 | internal/gui/web.go(884行)：MAGPIE_WEB_KEY（webKeyMin=16，字符集 [A-Za-z0-9-._~]）、未设时 32 位小写 hex run key 经 MAGPIE_WEB_RUNKEY 传子进程、/?k= 验票后种 HttpOnly cookie 并跳转去 URL 参数（cookie token 绑当前 key，改 key 旧 cookie 立即失效）、MAGPIE_WEB_SIGN_IN=lazycat、MAGPIE_WEB_URL/MAGPIE_PUBLIC_URL 反代子路径（测试 web-subpath-api.test.cjs） | MG-07-05（9 人日）明确只覆盖 Passkey/WebAuthn，普通 Web Key 登录 cookie 壳、run key、子路径反代均未计 | 与 MG-07-05 Passkey 零重叠（Passkey 仍用原 9d 与 webauthn_credentials 表）；同时兼容上游 web.go 路径约定（/_magpie/sign-in 等） |
| COMP-21 | FP-12 | 5.0 | internal/gateway SkillsArchivePath="/v1/magpie/skills.tar.gz"、SkillsPullPath="/v1/magpie/skills/pull.sh"（skillsListFile 含因体积未打进包的技能名，pull.sh 据此只删除“自己拉过且清单已不含”的技能，绝不误删用户手放技能）+ mux.HandleFunc("/mcp/{name}", s.mcpProxy) 与 OwnMCPPath="/v1/magpie/mcp" | MCP Hub（MG-12-06，40d）已覆盖 /mcp/magpie/hub 与 /mcp/run/（不重复计费）；但按名字直连 Library 某 MCP 的 /mcp/{name} 直通、网关自托管 MCP 清单 OwnMCP 端点与 Library 远程技能 tar.gz/pull.sh 分发未建模 | 明确不重复给 MG-12-06 的 Hub/run 与 MG-03-02（FP-23）的 /mcp/magpie/settings 加钱；仅给上述 3 组未建模端面 |
| COMP-22 | FP-16 | 4.0 | docs/session-relocation.md(60行) 逐字契约：目标项目存储目录必须尚不存在（禁合并项目）、拒绝最近 1 分钟内写入/畸形 JSONL/符号链接/编码歧义/长哈希名；CLI relocate-claude --from --to 预览 JSON + --confirm <token>（令牌绑定 from/to 与源状态，源变失效）；CLAUDE_CONFIG_DIR 与 WSL 同 distro 路径解释；只改顶层 transcript cwd（不改消息正文/工具参数/外部 worktree 路径）、更新 sessions-index.json；original 按字节存于 <Claude config>/magpie-relocations/project-*/original（扫描器之外）+ manifest.json 崩溃恢复与撤销安全规则 | v1 会话章节虽提 Relocate 概念，但未完整写入两段式确认令牌、目标不存在约束、content 不改写原则与撤销时先移走已继续对话目录的规则 | 会话扫描器与 FTS 已计，此处专补 Relocate 事务执行器与恢复回滚器 |
| COMP-23 | FP-17 | 8.5 | reference.md ## Files：kept-calls/（会话删除/源文件丢失后保留已发生数字用量，Usage 不抹掉已花 token）、quota-history.json/balance-history.json/quota-misses.json（无新读数区间与原因，区分真失败与沿用缓存保图表诚实）、usage-alerts.json/checkin-alerts.json（重启不重弹已展示告警）+ /v1/magpie/usage 与 /v1/magpie/usage/requests（usage/requests 支持 POST） | v1 账本按 session 聚合存储，未显式设计“会话文件删除后保留历史已发生用量与扫描分离”及配额曲线缓存/失败区间元数据 | ledger.db 基础表在 FP-17 原预算内，此处补 detached 事实表、配额历史表结构、去重状态与只读查询 API |
| COMP-24 | FP-18 | 7.0 | CC-PRX-40（熵兜底、IPv4 排除、4 遍注入与工具结果开关差集 2.0d）；Magpie redact.key（0600 占位密钥）与 redact-sent（带密钥哈希记录哪些文本被替换成何占位符，重启后同一文本替换字节一致以命中 vendor cache）；internal/stats（PostHog 公钥+MAGIC_DSN/远程统计白名单）与 partner-counts.json | 跨重启占位字节一致性（缓存命中关键）在 v1 隐私章节未写；上游 stats 与 Partners 模块若完全不做则违反全量移植，若照搬则违反零遥测/去上游化——须按“完整实现本地能力 + 默认零外联 + 上报端点完全可配置不硬编码上游”实现 | 脱敏引擎与插件接口已在 MG-18 原预算内，补的是持久化密钥/脱敏索引与本地统计聚合模块 |
| COMP-25 | FP-20 | 7.5 | internal/backup/backup.go 常量与 AAD：PBKDF2-SHA256 iterations=600,000、envelope{Format,Version,KDF,Iterations,Salt(16B),Nonce(12B),Data}、AAD=fmt.Sprintf("%s/%d/%s/%d/%x", Format, Version, KDF, Iterations, Salt)、Iterations∈[100,000,10,000,000]、Nonce==12、Salt>=16、saltFor/AEAD 派生缓存（sha256(pass iter salt) 索引）防多片重跑卡死；reference.md 16 MiB 单技能/32 MiB 总量上限、跨 OS 恢复另一 OS 写的 MCP 启动 command 不覆盖本机、非交互未给 --plugins 默认不安装并点名、订阅不入换机包生成重登清单；CC-BAK-05 回滚入口 | MG-17-01（含容器 8d）与 MG-17-02（22d，已含路径重映射与 secret_fields 脱敏）未写明 KDF 区间校验/AAD 头绑定/派生缓存、16/32MB 边界、跨 OS command 保护与原生物理加密包互导读取器；严格去重后仅补未计部分 | 已明确扣除 MG-17-01/02 已计的路径重映射与常规 secret 脱敏工作；容器容器密码学主体复用原 8d，只计强化与互导 |
| COMP-26 | FP-21 | 6.5 | internal/gateway DoctorPath="/v1/magpie/doctor"（仅本机读取+X-Magpie-Doctor 头标识自身应答防代理冒充）、CPUPath="/v1/magpie/cpu"（X-Magpie-CPU-Stats，采样秒数限制如 5..120 默认 30）、HeapPath="/v1/magpie/heap"（X-Magpie-Heap-Stats）、GoroutinesPath="/v1/magpie/goroutines"（X-Magpie-Goroutine-Stats）、RestartPath="/v1/magpie/restart"（回环程序限定，restarting/waiting/current，Mac/Linux 网关 handoff 不断流）、trace="/v1/magpie/trace" | v1 管理 API（MG-07-06）只覆盖 /v1/magpie/admin/ 前缀与 OTLP，未覆盖这组 /v1/magpie/ 下非 admin 的运维与诊断端面，也未定义 Go pprof 到 Rust 的等价映射原则 | 管理 API 鉴权中间件（Key 面/Host/Origin 校验）已在 FP-21 原预算内，此处只计各诊断采集与端点实现 |
| COMP-27 | FP-22 | 5.0 | internal/cli/main.go 主 switch（61 字符串分支）+ 前置 case 合并 72 字符串（含别名）、helpFor switch 48 case（含 doctor/statusline/mtls/https/lan/heap/cpu/goroutines/log/search/tools/visible 等经 helper 分发的命令）与 usage 反引号 193 行（175 条用法行）；LESSONS #1457 真实事故（magpie snow --help 曾把模型设成 "--help"；magpie serve --help 误启动网关） | MG-22-01（70d，其中第④项 16d 已含 Doctor/Data move/Daemon/Licenses/Heap 等 CLI）已覆盖主体命令——因此不再为普通命令重复加 15d，只对 gateway-key 12 子组细粒度树、漏别名归一与 helpAsked 全命令无副作用测试生成器计真实增量 | 扣除已在 MG-22-01 ①–④ 块（16+16+16+核心 22d）计过的 Backup/Sync/Profile/Doctor/Data move/Daemon 等常规命令，仅计 helpAsked/helpFor 契约工程与 gateway-key 细分子树 |
| COMP-28 | FP-24 | 6.0 | reference.md ### Import links：magpie://import 16 参数 preset(禁 google-vertex)/region/name/id/key/chat/responses/anthropic(不带/v1)/gemini(/v1beta)/models/catalog/website/keys/icon(https 图含 GIF/ICO/SVG ≤1MB，确认后才下载)/balance(host 须匹配某 base host 含 {key} 占位)/balance_path($ / ; @)/balance_method(GET/POST)，Base URL 强制 https（回环/局域网例外）+ magpie://plugin?name=<npm或github:owner/repo> 只打开详情弹窗绝不自动安装 + 网页 import#<params> fragment 导入与 CLI magpie import [-y] <link>；integrating.md 明确“没有让外部应用绕过用户静默注册为 Agent 或静默安装插件的 API/链接” | v1 深链以 ccswitch:// 16 动作与 D76 scheme 共存为主，仅泛泛提“兼容 magpie:// 提示导入”，没有实现 magpie://import 这 16 个精细参数与 /plugin 深链规范 | 复用 FP-24 已有深链确认 Dialog 与 SSRF 校验框架（v1 原预算内），只计 Magpie 参数协议解析与负向测试 |
| COMP-29 | FP-25 | 5.0 | docs/translating.md(283行) + internal/gui/assets/i18n.js 与 7 个插件词典：非英语译文语言集 zh/zh-TW/ja/de/ko + 英文源 key = 6 语言（全 ⊂ 本方案 8 语言）；主 i18n.js 各语言键 zh=7351/zh-TW=7374/ja=7374/de=7374/ko=7381，8 个词典合计约 11,092–11,123 键/语言（英文原文做 key、{name} 占位 + 内联 <b>/<a href>/<code> HTML；Go 侧托盘 traymenu.go/traywords.go/告警 quota_alert.go/signin_alert.go/mask_alert.go/turn_done.go/bark_text.go/elevated.go 等用 %s/%d，另含 keypage.html/chatpage/artifact shell.js/agent Labels 与 uilang 系统语言检测、settings.Langs） | 语言集本身无缺口（DP-16 的 8 语言正确），但 v1 只写 i18next 双花括号 {{name}}，未处理 Magpie 英文原文做 key、{name} 单花括号、%s/%d Go 位置格式与内联 HTML 标签的直接冲突——直接拼接会导致英文原文 key 与参数双双不替换；且词典体量约 1.11 万/语言远超预期 | MG-21-02（FP-25 内 i18n 预算）承担常规 ru/tr 翻译与词典对齐，本项专补跨引擎词典编译管线与内联标签渲染器 |
| COMP-30 | FP-25 | 9.0 | docs/subsystems/gui-shell.md 实测事故契约：Win32 WM_DISPLAYCHANGE 回调泄漏（超约 2000 次拖死网关，Discord 1111_13879）→ 静态单回调主线程读屏；无边框最大化工作区过期遮任务栏（WM_NCCALCSIZE + 实时 MonitorFromRect）；退出死锁 #6705（WH_CBT HCBT_ACTIVATE 钩子退出前必须 unhook）；电池 Efficiency Mode（SetProcessInformation ProcessPowerThrottling 对主进程与运行时宿主降速，AC 或前台解除）；Linux X11 PRIMARY→CLIPBOARD 顺序与 Wayland 回读失败 /api/copy 返 501 + 三级复制回退（copy-fallback.test.cjs）；Omarchy internal/omarchy（MAGPIE_OMARCHY* 主题色联动）与 build/icon/gen.go | v1 桌面壳与托盘只写了功能清单，未纳入上游血泪教训中 5 个会导致进程崩溃/死锁/任务栏遮挡/高电耗的具体平台机制，也未覆盖 Omarchy 主题集成与品牌图标生成工具 | MG-23 托盘与轻量模式基础预算（含 MG-23-04 8d）承担常规托盘/窗口显隐，本项专补平台原生修复机制与 Omarchy/图标生成器 |
| COMP-31 | FP-25 | 10.0 | reference.md ### Patches + internal/update/delta + build/delta：Release 附带上一版本到本版本的 zstd -19 --long --patch-from 差分帧（补丁约 4.5MB 替代 45–115MB 整包，Mac zip 走 Tree 首尾拼接树差分）；DELTAS.json 列 {file, from_version, 源 SHA-256, 目标 SHA-256}；补丁与清单在 SHA256SUMS 前生成并一起进签名清单和 SLSA attestation；客户端先验签名/attestation 再打补丁、打完再验目标 SHA-256 与 codesign/Team，任何拉不到/打不上/哈希不符记日志自动回退整包；CI 发布 job 自解码回放校验 | v1 只有全量安装包更新 + Sigstore attestation（MG-23-03 24d 文本只写了整包哈希/attestation/提权，未含差分帧补丁应用器与 CI 差分生成器） | Sigstore/Fulcio/Rekor 验签器与更新 UI 复用 MG-23-03 已计预算（此处零重复）；本项纯计差分帧生成、应用与回退安全链路 |
| COMP-32 | G7（Phase P7） | 36.0 | internal/gui/tests 下实测 *.test.cjs 精确 2,672 文件 / 438,955 行（Playwright Chromium + WebKit 真浏览器回归库；v1 写成“非 vendor 测试 288 文件 / 187537 行”混合口径有误）+ Magpie Go 测试 8,268 文件 / 1,448,022 行 + cc-switch 生产 495 文件 281,742 行外的约 15.3 万行内联测试 | v1 完全没有把上游 2,672 个现成高价值浏览器行为测试库和百万行测试夹具转化为本仓终验资产（G7 只有 6 个手工专项 88d） | 不承诺逐行翻译百万行测试（既不现实也无必要）；36d 只建三层等价保障基建并打通首批高价值域，后续 FP 在日常开发中按同机制持续扩库 |

**逐包子任务拆解（每包子任务人日加总严格等于该 COMP 补差人日，全部通过脚本断言）**：

- **COMP-01（FP-01 · 1.5 人日）** CC 配置层零人日尾款五项闭环（env 引号解析/瞬时错误重试白名单/symlink 落点校验/形状预检/块外字节回读）
  1. dotenv 引号与 export 前缀解析等价补全 —— **0.3 人日**
  2. 瞬时 IO/锁占用错误重试白名单与退避核对 —— **0.3 人日**
  3. 符号链接解析落点 rename 不破坏软链复核 —— **0.3 人日**
  4. TOML/YAML/env 整文件形状预检补齐 —— **0.3 人日**
  5. 托管块外字节逐字节回读一致性断言与测试 —— **0.3 人日**
- **COMP-02（FP-02 · 18.0 人日）** cc-switch mode 设备模式状态机与 Stack 叠加引擎子系统补漏
  1. 设备级模式状态机（direct/local_proxy/route_mode/stack）与 live-state.json 读写迁移映射 —— **5.0 人日**
  2. Stack 叠加模式多供应商叠加/优先级与 fallback 栈构建器 —— **6.0 人日**
  3. 模式切换 operation 编排、失败回滚与运行中冲突保护 —— **4.0 人日**
  4. 上游 mode/controller/mode_tests.rs 7,964 行用例 golden 语义提取对拍 —— **3.0 人日**
- **COMP-03（FP-02 · 10.7 人日）** CC-CLI 13 条客户端接入方言零人日尾款补齐（Qoder BYOK、Copilot 混合模式、结构化 YAML 等）
  1. CC-CLI-01 官方快照联动与 profile 覆盖检测 —— **0.8 人日**
  2. CC-CLI-03 Codex catalog 镜像/reasoning 档位元数据 —— **1.2 人日**
  3. CC-CLI-04 Gemini 官方 OAuth 导入路径与检测 —— **0.5 人日**
  4. CC-CLI-09 Pi usageScript 关联与 thinking profile 元数据 —— **0.8 人日**
  5. CC-CLI-10 Mcode 结构化 YAML 合并与 env 目录覆盖 —— **1.0 人日**
  6. CC-CLI-11 Kimi credentials 快照保护 —— **0.5 人日**
  7. CC-CLI-12 DSH multica profile/legacy 清理 —— **0.8 人日**
  8. CC-CLI-13 AGY 只读边界与目录探测 —— **0.6 人日**
  9. CC-CLI-14 OMP 多文件 extraFiles 写入 —— **0.5 人日**
  10. CC-CLI-15 Copilot 启动式官方卡+VSCode 同步+按混合模式不写盘 —— **1.5 人日**
  11. CC-CLI-17 CodeBuddy 登录隔离与目录 override —— **0.5 人日**
  12. CC-CLI-18 ZCode extraFiles 写入 —— **0.5 人日**
  13. CC-CLI-19 Qoder BYOK 写 ~/.qoder*/settings.json 目标位置 —— **1.5 人日**
- **COMP-04（FP-02 · 10.0 人日）** Magpie 非文件型 Agent 三类接入通道（SQLite 配置、导入深链唤起、本地 HTTP/Unix Socket API）与 109 适配器收口
  1. SQLite 配置存储后端（只读快照加锁+参数化写+事务回滚+WAL 保护）适配 AgentBackend trait —— **3.0 人日**
  2. 导入链接唤起通道（Import 生成目标 App 深链+Added 三态探测+Added=nil UI 如实询问、绝不谎报已导入） —— **3.5 人日**
  3. 本地运行 API 通道（Alma localhost:23001 动态 provider 增删+Shelley Unix socket 探测与 restore） —— **3.5 人日**
- **COMP-05（FP-03 · 6.0 人日）** env_compat 全量环境变量兼容与优先级层（99 个完整 MAGPIE_* + 1 个 OTEL 前缀族 + CC 运行期变量）
  1. 全量 99 个 MAGPIE_* + MAGPIE_OTEL_* 前缀族 → BUDDY_SWITCH_* 规范变量映射表与优先级解析器（BUDDY_SWITCH_* > MAGPIE_* > 默认） —— **3.0 人日**
  2. CC 72 个运行期环境变量兼容映射（26 个 *_TEST_*/S3_TEST_* 仅测试沙箱使用不进入生产优先级）与 DO_NOT_TRACK/MAGPIE_NO_STATS 硬禁遥测不变量 —— **3.0 人日**
- **COMP-06（FP-03 · 8.0 人日）** 便携模式自动识别（.portable / data 目录）与 data move 跨盘安全搬迁事务
  1. 便携标记解析（.portable 文件 → exe 同级 data 目录 → BUDDY_SWITCH_HOME → 默认 ~/.buddy-switch）与跨平台 XDG 尊重 —— **2.0 人日**
  2. data move <folder> 搬迁事务（句柄释放/跨盘复制校验/原子指针切换/失败回滚/Junction 兼容与旧目录归档保留） —— **6.0 人日**
- **COMP-07（FP-03 · 3.0 人日）** third_party 5 个本地 Go fork 库（21,605 行）差异审计与 Rust 等价库行为对拍
  1. 5 个 fork 与官方 tag 源码 diff 提取（audit-third-party-forks 脚本输出定制补丁清单） —— **1.5 人日**
  2. 针对定制补丁语义编写 Rust 等价 crate 行为对拍（YAML 合并键/注释锚点、JSON Schema draft 方言与循环 $ref 防护、toast 按钮与激活回调） —— **1.5 人日**
- **COMP-08（FP-04 · 5.0 人日）** 预设生成器真值更正与 20 个 App 主数组 2,235 条 golden 逐字节对拍（替换错误的 1106+ 粗估口径）
  1. 构建期 Node/TS 脚本导出上游 20 个数组 + 2 个派生家族生成规则为 golden JSON 并记录 SHA-256 —— **2.0 人日**
  2. 本仓 Rust 侧 preset_family 模板展开器与 20 个目标数组逐字段 golden 对拍测试（允许按设计重映射的字段走显式转换器并比对转换后 SHA） —— **3.0 人日**
- **COMP-09（FP-04 · 4.5 人日）** 按 AppType 分治的专属 FieldSpec 表单 Schema 后端与 CC-PRV-11 分页拉取补全
  1. 按 AppType × 预设类型生成 FieldSpec JSON Schema 矩阵（覆盖 Codex/Pi/ClaudeDesktop/Omo/OpenCode/Mcode 等专属字段与条件显隐规则） —— **4.0 人日**
  2. CC-PRV-11 模型列表分页拉取（page/next_page_token）完整循环与去重 —— **0.5 人日**
- **COMP-10（FP-04 · 5.0 人日）** 全量余额解析器（12+ 厂商专用 + new-api/sub2api 通用 + balance_path 算术/极值/@重置时间表达式引擎）
  1. 12+ 内置厂商专用余额读取器与响应方言/失效识别（siliconFlowGone 等）Rust 适配器 —— **2.5 人日**
  2. balance_path 表达式 DSL 安全求值器（路径取值、算术四则、min/max 极值、; 多段聚合、@ 重置时间秒/毫秒/日期识别）与模糊测试 —— **2.5 人日**
- **COMP-11（FP-04 · 60.0 人日）** C-MIG 双上游存量本地数据全量迁移导入子系统（只读源快照 + 自动快照 + 事务 Undo + 幂等台账）
  1. 通用迁移引擎：源目录只读发现（含自定义 CC_SWITCH_HOME / XDG_CONFIG_HOME）+ 跨进程只读快照锁 + Dry-Run 差异预览 + D14 强制加密快照 + 幂等批次台账 import_batches + 事务回滚 Undo —— **10.0 人日**
  2. cc-switch 迁移器：17 张表逐表字段映射（providers/endpoints/mcp/prompts/skills/skill_repos/model_pricing 自定义价/usage_daily_rollups 幂等 upsert/session_log_sync+session_usage_dedup 游标去重键/proxy_config/proxy_live_backup/profiles）+ config.json 回退 + CCSWITCH ENC v2 导入 —— **18.0 人日**
  3. Magpie 迁移器：48+ 本地文件族映射（settings/providers(pluginLeft)/profiles/library/plugins.yml/plugins.json+bun.lock/caller-keys 权限映射/logins 进统一账号与钥匙串/mcp-signins/stash+applied 所有权/labels LWW/trash 回收站/kept-calls 用量进 ledger） —— **22.0 人日**
  4. 双上游多 profile 真实 golden 夹具库迁移对拍（字段无损、二次重跑 0 新增、会话重扫费用双计为 0、凭据零明文落盘） —— **10.0 人日**
- **COMP-12（FP-05 · 5.5 人日）** CC-AUTH 零人日尾款与诊断包零泄密、运行中判定信号矩阵
  1. 6 条“需核对”登录入口逐条构造端到端核对样本并闭环残差（6×0.5） —— **3.0 人日**
  2. CC-AUTH-37 诊断导出包/日志敏感字段深度扫描与零泄密断言（Authorization/Cookie/refresh_token/私钥零明文） —— **1.0 人日**
  3. CC-AUTH-38 各 AI 客户端运行中判定信号矩阵（进程名正则/锁文件/监听端口/UA 多信号交叉） —— **1.5 人日**
- **COMP-13（FP-06 · 8.0 人日）** 代理请求体压缩与 Content-Encoding 处理子系统补漏
  1. 请求体解码器（zstd/gzip/deflate/br，解码头按 Content-Encoding 多级逆序剥离）与解压炸弹防护（解压上限 32 MiB + 膨胀比上限） —— **3.5 人日**
  2. 改写后出站编码协商（按目标上游支持重压缩或明文发送并正确更新/移除 Content-Encoding 与 Content-Length 头） —— **2.5 人日**
  3. 编码错误/截断流的安全错误信封与压缩语料模糊测试 —— **2.0 人日**
- **COMP-14（FP-06 · 15.0 人日）** CC-PRX 10 条零人日尾款（聚合网关主体、接管方言补齐、SSRF 回环防护、幂等计费等）
  1. CC-PRX-10 外部 AI 供应商聚合网关（前缀命名空间编码、多上游模型目录聚合去重、聚合开关与直连回落） —— **4.0 人日**
  2. CC-PRX-04 hermes/openclaw/agydesktop 接管配置生成与还原 —— **2.5 人日**
  3. CC-PRX-05 JSONC 注释保留/TOML/YAML/Env 代理配置方言映射补齐 —— **2.0 人日**
  4. CC-PRX-29 出站代理 SSRF 自身监听端口黑名单/回环目标校验与 scheme 显式校验（防代理转发打本机管理 API） —— **1.5 人日**
  5. CC-PRX-31 per-app token 与本地无 Key 回环放行边界 —— **1.0 人日**
  6. CC-PRX-43 失败请求计费口径与 request_id 幂等去重键统一 —— **1.0 人日**
  7. CC-PRX-06 多 profile 联动 restore 与回滚兜底 —— **1.0 人日**
  8. CC-PRX-01 Tauri 内嵌与独立 serve 生命周期 start/stop/reload 统一状态机 —— **1.0 人日**
  9. CC-PRX-14 策略命名参数映射（0.5）+ CC-PRX-33 各端点 body 上限默认值对齐（0.5） —— **1.0 人日**
- **COMP-15（FP-06 · 9.0 人日）** Magpie 网关协议端面补全（/v1/magpie/native/ 原生直通、/v1/live WebRTC 实时通话、/v1/search 双端点、/v1/codex/models）
  1. /v1/magpie/native/{provider}/{path...} 全方法原生直通（锁定 provider 白名单 host 防 SSRF + Key surface 权限 + 记账） —— **3.0 人日**
  2. /v1/live 与 /v1/realtime/sd WebRTC 语音会话信令/ID 校验/票据剥离脱敏（rtc_/UUID 格式、失败路径清理） —— **3.0 人日**
  3. /v1/search 与 /v1/search/public 搜索 HTTP 端点（1..50 条钳制、snippet 截断、鉴权区分）+ /v1/codex/models 目录与 MAX_MODEL_CATALOG_BYTES 截断保护 —— **3.0 人日**
- **COMP-16（FP-07 · 4.5 人日）** 路由决策解释与实时路由事件流端面（/v1/magpie/route、/v1/magpie/plan、route-events SSE + 512 游标缓冲）
  1. /v1/magpie/route 与 /v1/magpie/plan 路由匹配/计划预览查询端点（对接 Planner 解释器） —— **1.5 人日**
  2. /v1/magpie/route-events 与 /route-events/snapshot SSE 流（512 事件环形缓冲、cursor 断线重连、心跳节拍；只读 Key 可读但受预算/模型/账号限制的 Key 绝不返回他人请求） —— **3.0 人日**
- **COMP-17（FP-08 · 6.5 人日）** 故障转移与订阅桥运维端面（/unrest、told 多进程冷却同步、concurrency fail-closed、claude/permission 与 claude-runs）
  1. /v1/magpie/unrest 手动解除冷却（严格仅本机程序来源，拒绝网页 Origin/反代转发；路由到真正服务网关进程）与 /told 冷却缓和状态多进程同步 —— **2.5 人日**
  2. /v1/magpie/concurrency 在途并发查询接入重启/handoff 判定（查询失败返回 unknown，fail-closed 视为忙碌不重启） —— **1.0 人日**
  3. /v1/magpie/claude/permission PermissionRequest 模型辅助安全审查（独立 UA、超时上限、失败回退人工确认）与 /v1/magpie/claude-runs 进程池观测端点 —— **3.0 人日**
- **COMP-18（FP-09 · 9.0 人日）** Key 自助门户 /me 与 LAN 自助入网 /join、TTL 子 Key 签发防提权（/v1/magpie/keys）
  1. /me Key 自助门户页与 /v1/magpie/me JSON（凭当前访问 Key 查自己的配额/用量/模型，一键复制 Claude Code/Codex/OpenAI 配置，多语言支持） —— **4.0 人日**
  2. /join 自助取 Key 页与 /v1/magpie/join（仅 LAN 共享开启时开放，密码校验+速率限制+失败锁定） —— **3.0 人日**
  3. /v1/magpie/keys 带 TTL 子 Key 签发（TTL 时长字符串与秒数解析；严禁 held/read-only/受预算模型账号约束 Key 派生子 Key，记录父子 Key 审计链） —— **2.0 人日**
- **COMP-19（FP-09 · 7.0 人日）** 第三方应用发现握手 /api/hello 与 Key/UA 前缀归因兼容层（诚实标识默认 + Magpie 兼容开关）
  1. GET /api/hello 发现端点（默认诚实返回 name:"buddy-switch" 及真实版本；提供“Magpie 生态兼容模式”开关供第三方硬编码识别兼容；支持 LAN 共享规则） —— **2.0 人日**
  2. Key/UA 前缀隐式归因（显式开启后 Bearer magpie-<app-id> 按 <app-id> 归入 Usage/Requests 与 Agent 路由规则，无需预建 Key；WSL 子进程共享宿主 UA 不重复计数） —— **5.0 人日**
- **COMP-20（FP-09 · 5.0 人日）** Web 管理页登录壳非 Passkey 机制（MAGPIE_WEB_KEY/runKey、?k= HttpOnly Cookie 去 URL、lazycat、反代子路径）
  1. Web 登录壳（MAGPIE_WEB_KEY 长度与字符集校验、runKey 生成、/?k= → HttpOnly SameSite cookie + 302 去 key、key 轮换使全部旧 cookie 失效、/_magpie/sign-in 登录页） —— **3.0 人日**
  2. MAGPIE_WEB_SIGN_IN=lazycat 可选适配（默认关闭，校验可信代理/环境前提）与 MAGPIE_WEB_URL/MAGPIE_PUBLIC_URL 反代子路径下页面、静态资源、API 路径自适应与 web-subpath-api 等价测试 —— **2.0 人日**
- **COMP-21（FP-12 · 5.0 人日）** Library 远程技能分发与 MCP 直通端面（skills.tar.gz/pull.sh 防误删同步 + /mcp/{name} 按名直通与 OwnMCP 清单）
  1. Library 远程技能打包分发：/v1/magpie/skills.tar.gz 与 skillsListFile 清单 + /v1/magpie/skills/pull.sh 脚本（鉴权、脚本可预览、严格“清单内移除才卸载”防误删用户本地目录规则） —— **3.0 人日**
  2. /mcp/{name} Library MCP 按名直通代理（Key MCP ACL 鉴权）与 GET /v1/magpie/mcp 自托管 MCP 列表（只返回 name/title/path 不含秘密） —— **2.0 人日**
- **COMP-22（FP-16 · 4.0 人日）** Claude 项目 Relocate 两段式确认令牌与跨平台完整安全契约补全
  1. Relocate 预检与两段式预览/确认令牌生成器（绑定源文件指纹，源变令牌失效；WSL distro 内路径解释） —— **1.5 人日**
  2. 安全执行器（只改顶层 cwd、保留 Session ID、搬迁 subagents/tool results/记忆并更新 sessions-index.json；字节级备份存扫描器外 + manifest.json） —— **1.5 人日**
  3. 中断自动恢复原位置与安全手动 Undo（目标若已产生新对话先移出 projects 再还原，绝不双份 Session ID 并存）测试 —— **1.0 人日**
- **COMP-23（FP-17 · 8.5 人日）** 账本诚实性强化（kept-calls 删除会话保留用量、配额/余额历史曲线缺口原因、告警去重持久化、usage/requests 外部查询 API）
  1. detached_usage_facts 表与 kept-calls 导入/删除会话保留机制（删除会话文件/回收站清空时保留已发生 token 与成本，重扫不双计） —— **3.0 人日**
  2. quota_history / balance_history / quota_misses 时序表与“无新读数原因”区间记录（实测点 vs 缓存插值点在 API 与前端曲线中明确区分） —— **2.5 人日**
  3. usage_alerts / checkin_alerts 已展示通知持久去重表（重启不重复弹窗） —— **1.5 人日**
  4. GET/POST /v1/magpie/usage 与 /v1/magpie/usage/requests 外部只读查询 API（分页、时间过滤、受限 Key 只看自身） —— **1.5 人日**
- **COMP-24（FP-18 · 7.0 人日）** 隐私与遥测治理补全（CC-PRX-40 尾款 + redact.key/redact-sent 跨重启稳定占位 + 去上游化统计/Partners 本地模块）
  1. CC-PRX-40 熵兜底正则阈值、IPv4 排除白名单与工具结果独立脱敏开关补齐 —— **2.0 人日**
  2. redact 密钥生命周期与 redact-sent 脱敏哈希索引（HMAC 占位符跨进程/跨重启字节一致，重启预热 LRU；密钥本体存钥匙串/本机密钥文件不进同步备份） —— **2.5 人日**
  3. 本地统计聚合与 Partners 本地账本完整模块（完全去除上游 PostHog key/上报域名硬编码；默认上报地址列表为空 = 零外联；DO_NOT_TRACK/MAGPIE_NO_STATS/配置读取失败一律 fail-closed 禁发送） —— **2.5 人日**
- **COMP-25（FP-20 · 7.5 人日）** 加密备份容器密码学硬约束强化、上游原生备份兼容导入与 16/32MB/跨 OS 边界（去重后净增量）
  1. 加密信封头部 AAD 绑定、Iterations [100k,10M]/Nonce=12/Salt>=16 强校验与口令级 salt/AEAD 派生缓存（多文件备份 PBKDF2 只跑一次） —— **2.0 人日**
  2. 上游 .magpie-backup 与云同步加密 data 容器只读解密导入适配器（含 version 门与格式识别，不改动源文件） —— **1.0 人日**
  3. 技能单文件 >16 MiB / 累计 >32 MiB 排除与目标已有副本保留规则测试（1.5d）+ 跨 OS MCP command 不覆盖本机启动形态与非交互默认不装插件安全默认（1.5d）+ 订阅待重登清单（0.5d） —— **3.5 人日**
  4. CC-BAK-05 恢复/回滚失败兜底入口补齐 —— **1.0 人日**
- **COMP-26（FP-21 · 6.5 人日）** 本机诊断与 Rust 等价性能剖析端面（doctor、CPU/Heap/Goroutine 等价采集与统计头、restart 交接、trace 查询）
  1. /v1/magpie/doctor 本机自检端点（仅本机回环可达，返回每个供应商/账号不可用的具体原因；带 X-Buddy-Switch-Doctor 及 X-Magpie-Doctor 兼容标记头） —— **1.5 人日**
  2. Rust 等价性能诊断端点：/v1/magpie/cpu（采样分析/flamegraph pprof 格式输出，时长参数夹取 + JSON 统计头）、/v1/magpie/heap（jemalloc/mimalloc 分配统计与 RSS 归因，不伪造 Go runtime 字段而提供真实内存指标）、/v1/magpie/goroutines（tokio 任务与 OS 线程栈快照，配 X-*-Stats JSON 头） —— **3.5 人日**
  3. /v1/magpie/restart（仅本机程序调用拒绝网页，返回 restarting/waiting/current 并联动 concurrency fail-closed 与优雅交接）与 /v1/magpie/trace 链路追踪查询端点 —— **1.5 人日**
- **COMP-27（FP-22 · 5.0 人日）** CLI 命令树边界补齐与 helpAsked/helpFor 全命令 --help 零副作用遍历测试生成器
  1. 命令分发表与 helpFor 专属 usage 矩阵补全（含 model spec、group rule、library project/plugin、agent config/uninstall、gateway-key limit/models/accounts/groups/quotas/kinds/levels/concurrency/sessions/skydive/mcp/key-group/access 子组） —— **2.0 人日**
  2. helpAsked 最前置拦截器（任何位置 -h/--help 或 args[1]=="help" 在任何业务写盘/启动网关前直接输出并退出 0，内部 stdio bridge 命令豁免） —— **1.5 人日**
  3. 自动生成“全命令 --help 零副作用”测试：遍历全部顶层与子命令在临时 HOME 下执行并断言磁盘零写入、无监听端口、退出码 0（固化 LESSONS #1457 回归防线） —— **1.5 人日**
- **COMP-28（FP-24 · 6.0 人日）** 上游原生深链与导入链接全参数兼容（magpie://import 16 参数、/plugin 详情页、网页 fragment 导入与 integrating.md 负向安全契约）
  1. magpie://import 16 参数解析器与 ImportPreview 映射（注意 anthropic 根 URL 不带 /v1、google-vertex 不作 preset 参数、bike host 校验与 https 限制；原生链接 icon 上限按上游 1 MiB 兼容并在弹窗显示大小） —— **3.0 人日**
  2. magpie://plugin?name= 详情弹窗跳转与 magpie.openPlugin 等效动作（绝不自动安装）、网页 /import#fragment 参数解析（fragment 不上送服务器）与 CLI import [-y] 非交互二次确认规则（1.5d）+ integrating.md 负向渗透测试（证明无静默注册 Agent/安装插件接口） —— **3.0 人日**
- **COMP-29（FP-25 · 5.0 人日）** Magpie i18n 词典规模与格式转换管线（英文源 key 映射、{name}/%s/%d 插值兼容、内联标签白名单与全源文案抽取）
  1. 离线词典编译器：将英文原文 key 的 8 个 JS 词典 + Go 侧文案抽取为语义 key（保留英文原文 fallback alias 映射表），输出 5 门译文并合并进本仓 8 语言（zh, zh-TW, en, ja, de, ko, ru, tr）目录 —— **2.5 人日**
  2. 跨语法插值与内联标签安全渲染层（兼容 {name} → {{name}} 转换、Go %s/%d 位置参数转命名占位、<b>/<a href>/<code> 白名单标签用 i18next Trans/受控组件渲染而其余 HTML 转义防 XSS）+ i18n-keys / i18n-en-no-cjk 等价 CI 门禁与 Chromium/WebKit 多语言测试 —— **2.5 人日**
- **COMP-30（FP-25 · 9.0 人日）** Windows/Linux 桌面壳五大上游事故修复契约 + Omarchy 桌面主题集成 + 本仓品牌图标生成器
  1. Windows 壳四大事故防御：静态 display 回调与 WM_DISPLAYCHANGE/WM_SETTINGCHANGE 单回调读屏、WM_NCCALCSIZE 实时工作区重算、退出序列显式注销 WH_CBT 等钩子、电池/节能模式 Efficiency Mode（接入 AC 或窗口回前台自动恢复，不动子进程优先级） —— **4.0 人日**
  2. Linux 剪贴板 PRIMARY→CLIPBOARD 顺序、回读校验失败诚实返回 501 与前端三级复制回退（clipboard API → 系统命令 → 手动复制框）+ 上游等价测试 —— **2.0 人日**
  3. Omarchy Linux 主题色/字体读取联动（非 Omarchy 环境自动休眠）与本仓品牌托盘/多尺寸状态帧图标生成脚本（替代 build/icon/gen.go 的喜鹊图形，绝不使用上游吉祥物） —— **3.0 人日**
- **COMP-31（FP-25 · 10.0 人日）** 二进制差分更新（DELTAS.json + zstd patch-from 客户端校验回退与 CI 补丁生成回放签名）
  1. Rust 差分补丁客户端（纯官方更新源拉取、禁走镜像；先验签名与来源证明再 patch；应用后校验目标 SHA-256 / macOS Tree 哈希与 codesign；任一失败安全回退下载整包，半补丁绝不执行） —— **6.0 人日**
  2. CI Release 差分生成流水线（对比上一 Stable 版本生成 zstd --patch-from 与 DELTAS.json，纳入 SHA256SUMS 与 provenance；发布前自解码回环验证所有产物哈希；差分更新得来的 macOS 实例不向外接力分发原 zip） —— **4.0 人日**
- **COMP-32（G7 · 36.0 人日）** 上游 2,672 个 Playwright 行为测试等价回放与 Golden 向量提取基建（L-A 黑盒回放 / L-B 黄金向量 / L-C 事故矩阵）
  1. G7.7 测试资产自动分诊与 Golden 向量提取器（将上游测试分为 A 纯 DOM 交互/B HTTP+JSON API 黑盒可回放/C 强绑定 vanilla JS 内部结构；从 Go/Rust 单测与 testdata 提取语言无关请求/响应/SSE/配置 golden vectors，12d） —— **12.0 人日**
  2. G7.8 上游 .test.cjs 黑盒回放 Harness（在隔离临时 HOME 与上游兼容 API 路由桥后启动本仓服务与前端，Playwright Chromium + WebKit 双引擎执行 + DOM selector/基址路径适配桥 + 失败截图与 trace 归档，12d） —— **12.0 人日**
  3. G7.9 首批核心域高价值用例接入与分诊闭环（网关协议/供应商/Key 权限/路由/Library/设置/会话六大域首批 ≥600 条等价用例跑通，B 类黑盒与 C 类语义重写映射归档进 CI 门禁，12d） —— **12.0 人日**


## 6. 排期仿真与 Release Train 修订（v1 → v2 对照）

| v2 调度模式 | 并行人数 | 理想日历工作日 | 含 20% 协调损耗工作日 | 折算月数 |
| --- | --- | --- | --- | --- |
| 契约先行流水线（推荐） | 6 人 | 525.1 工作日 | 630.1 工作日 | 29.1 个月 |
| 契约先行流水线（推荐） | 8 人 | 398.1 工作日 | 477.7 工作日 | 22.1 个月 |
| 契约先行流水线（推荐） | 10 人 | 323.1 工作日 | 387.7 工作日 | 17.9 个月 |
| 严格阶段硬门禁 | 6 人 | 597.0 工作日 | 716.4 工作日 | 33.1 个月 |
| 严格阶段硬门禁 | 8 人 | 484.5 工作日 | 581.3 工作日 | 26.8 个月 |
| 严格阶段硬门禁 | 10 人 | 422.3 工作日 | 506.8 工作日 | 23.4 个月 |

| 软阶段优先里程碑 | 6 人团队（v2 月数 / v1 括号内） | 8 人团队 | 10 人团队 |
| --- | --- | --- | --- |
| M0（累计至 P0） | 2.2 月（v1：2.2） | 2.1 月（v1：2.2） | 2.1 月（v1：1.7） |
| M1（累计至 P1） | 5.4 月（v1：4.2） | 4.2 月（v1：3.7） | 3.7 月（v1：3.0） |
| M2（累计至 P2） | 11.1 月（v1：9.5） | 8.6 月（v1：7.6） | 7.3 月（v1：6.5） |
| M3（累计至 P3） | 16.7 月（v1：14.6） | 12.9 月（v1：11.5） | 10.7 月（v1：9.4） |
| M4（累计至 P4） | 22.1 月（v1：19.7） | 16.7 月（v1：15.4） | 13.7 月（v1：12.4） |
| M5（累计至 P5） | 24.9 月（v1：22.6） | 19.1 月（v1：17.4） | 15.7 月（v1：14.1） |
| M6（累计至 P6） | 28.4 月（v1：25.6） | 22.1 月（v1：20.2） | 17.7 月（v1：16.5） |
| M7（累计至 P7） | 29.1 月（v1：26.3） | 22.1 月（v1：20.2） | 18.0 月（v1：16.5） |

> 关键洞察：总人日增加 +11.22%，但**关键路径理论下界仅从 92.1 个工作日微增到 92.7 个工作日**。这说明补差工作（C-MIG 迁移器、预设/余额解析器、桌面壳事故防御、上游测试回放 harness 等）大多是可并行推进的独立分支，不会线性拉长关键链；真正拉长 M1～M3 日历时间的是这些分支内部的总工作量增加（例如 P1 因 C-MIG 60d 增加后，6 人 M1 从 4.2 个月延至 5.4 个月）。管理建议是**在 P1 阶段给 C-MIG 迁移组额外固定 1～2 名专职工程师并行攻坚**（而非拉长串行里程碑），该人力安排可在 G0 拍板时按团队实际编制调整。

## 7. 交付物清单与门禁核验结果

- **主方案（已原位升级为 v2.0）**：[`docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md`](../specs/DUAL-UPSTREAM-FUSION-ARCH.md)——新增附录 D（补差台账）、E（412 CC + 128 MG 逐条步骤追踪矩阵）、F（20+6+CC 规格路径映射、契约提取门禁、NX 索引）、G（环境变量全量映射）、H（Magpie 文件族与 CC 17 表 DDL 迁移映射）、I（190 网关路由清册）、J（非 internal 资产、build tags、前端大组件与测试语料处置），并同步刷新 §7.1.A、§1.5、§8 全部 28 张卡（步骤/人日闭合表/验收锚点）、§13.1～13.5 与 §0/§1.3/§14/§15 DP-18 相关口径。
- **本复核报告（一次性只读存档）**：`docs/history/fusion-completeness-audit-2026-12-29.md`。
- **文档索引**：`docs/README.md` 已同步插入本报告索引并更新主方案索引说明（纯插入/仅更新本任务自身行，不触碰并行会话未提交改动，不执行 `git add`/`git commit`）。
- **内置硬断言结果**：GFM 表格列数错位 0、代码围栏成对、20/20 `docs/subsystems/*.md` 路径存在、所有引用上游规格路径在固定 SHA checkout 磁盘存在性断言通过、412 CC + 128 MG 在所属卡步骤反引号覆盖 100%、附录 E 步骤号存在且行内含对应 ID、各 FP `CC缺口 + MG − CC扣减 − MG扣减 + (原Adj+COMP) == base_days` 闭合、总账 `2928.4 + 28.0 + 124.0 = 3080.4` 闭合。

（本报告生成后对仓库门禁 `node scripts/check-docs.cjs` 与 `node scripts/check-api-contract.cjs` 的实际运行退出码记录在主代理交付回复中。）
