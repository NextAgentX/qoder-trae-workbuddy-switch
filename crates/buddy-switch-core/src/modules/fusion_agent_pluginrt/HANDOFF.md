# W5-D 交接说明 — fusion_agent_pluginrt

> 轨道：双上游移植融合 Wave 5 / W5-D。上游 Magpie 快照 SHA：`1161d7fa77716470b9113980abd2404f0cfa0b2b`。
> 本层只负责：MG-10-01 客户端能力描述符矩阵、`pluginrt` 运行时内核契约、15 个内置插件清单与端到端注册/卸载。

## 1. 目录与交付物

```
fusion_agent_pluginrt/
├── mod.rs                          # 模块出口：agent_matrix / pluginrt / builtin_plugins
├── agent_matrix.rs                 # 客户端描述符 golden 加载、查询、SHA 自检、能力矩阵
├── builtin_plugins.rs              # 15 内置插件 golden 加载、清单、转运行时清单、E2E 注册/卸载
├── data/
│   ├── agent_matrix_golden.json    # 客户端描述符 golden（Python 抽取，Rust include_str 内嵌）
│   └── builtin_plugins_golden.json # 15 插件 golden（顺序/依赖/部件/配置键）
├── pluginrt/
│   ├── mod.rs                      # 子模块出口与再导出
│   ├── runtime.rs                  # 生命周期状态机、服务/部件注册表、panic 隔离、精确撤销
│   ├── schema.rs                   # settings Schema/Property 与字段校验
│   ├── config.rs                   # 配置分层组合（默认/预设/用户/在用）与 merge
│   └── boundary.rs                 # 架构边界纯函数校验（核心↔插件、插件↔插件）
└── scripts/
    ├── extract_agent_matrix.py     # 标准库抽取客户端矩阵，支持 --check
    └── extract_builtin_plugins.py  # 标准库抽取内置插件 golden，支持 --check
```

依赖：仅 `serde`、`serde_json`、`sha2`。Python 侧仅用标准库。未引入 hmac / base64 / urlencoding。

## 2. Rust API 表面

### 2.1 `agent_matrix`
- `all_agents() -> &[AgentDescriptor]`：全量客户端描述符（按 id 确定性排序）。
- `agent_by_id(id) -> Option<&AgentDescriptor>`：大小写不敏感匹配 ID；别名按小写精确匹配（对齐上游 `Starter` 规则）。
- `agents_supporting(cap: &str) -> Vec<&AgentDescriptor>`：能力矩阵查询。能力键：`ua` / `aliases` / `website` / `description` / `plugin` / `lists_models` / `menu_live` / `no_names` / `nested` / `list_only` / `source_expr`。
- `verify_golden_integrity() -> Result<usize, String>`：去掉 `manifest.manifest_sha256` 后紧凑序列化重算 SHA-256 对拍，校验 ID 唯一、id/name 非空、条目数与 manifest 统计一致。
- 辅助：`unique_id_count()`、`alias_total()`、`golden_sha256()`。

### 2.2 `pluginrt`
- `Runtime::new(Vec<Manifest>)` / `reconcile(on, config)` / `stop()` / `active(id)` / `status(id)` / `statuses()` / `services_snapshot()` / `applied_order()`。
- 状态机 `State`：`off / pending / active / failed / disposed`（`as_str()` 对齐上游拼写）。
- `Manifest`：`id / api / name / sub / requires / provides / essential / optional / parts / defaults / schema / apply / in_use`。
- `Ctx`：`provide(name, value)` 提供服务并登记撤销；`service(name)` 读取已提供服务；`on_dispose(f)` 登记清理回调；`contribute(slot, key)` 登记窗口部件。
- `compatible(want)`：宿主 API range 兼容判定（空 range 视为 `^1`；同 major、下界 ≤ 宿主 minor）。
- `Schema` / `Property` / `ValueKind`：类型 / title / description / enum / min / max / default；`Schema::validate` 输出规范化 map，错误携带 key 路径。
- 配置：`compose(ms, file) -> Vec<Composed>`、`merge(under, over)`、`by_default(ms)`；`File / Row / Source`。
- 边界：`check_boundary(&[ImportEdge]) -> Vec<Violation>`、`missing_in_aggregator(plugins, mentioned)`；`CORE = [settings, providers, gateway, window]`，`HOST_API = "1.0"`。

### 2.3 `builtin_plugins`
- `all_plugins()` / `expected_order()` / `expected_ids()` / `by_id(id)`。
- `to_manifests() -> Vec<Manifest>`：把 golden 描述符转成运行时清单，Apply 回调登记各自声明的部件。
- 辅助：`plugin_count()`、`missing_plugins()`、`extra_plugins()`、`golden_sha256()`。

## 3. Golden 真实统计与模型口径差异

### 3.1 客户端矩阵 `agent_matrix_golden.json`
- 条目数（entry_count）：**80**；unique_ids：**80**；别名总数（alias_total）：**88**。
- manifest SHA-256：`eea91d280b6cf50618a4e8ed2c1838e2185a9e1d8ab6d1ae59fffeeb6de60174`。
- 必含客户端已校验：`stepcode`（StepCode）、`mothx`（MothX）、`penguin`（PenguinHarness）、`zoo-code`（Zoo Code）、`vscodium`（VSCodium），另含 `vscode` / `vscode-insiders`。

### 3.2 内置插件 `builtin_plugins_golden.json`
- 插件数：**15**；聚合顺序（来自 `plugins/all/all.go`）：
  `budget, gateway, groups, library, middleware, otel, redact, rotation, routing, search, sessions, skydive, tools, usage, warmups`。
- manifest SHA-256：`75297a4e3f1bde2ea980bbb089470fb8510d385a241840e544a1cd5f329543a6`。
- 抽取的声明：`api / requires / essential / optional / parts(slot,key) / client / has_apply / has_inuse / has_leave / settings(key,type,title,description,enum,min,max,default)`。

### 3.3 模型与上游源码的口径差异（务必知悉）
1. **静态抽取 vs 运行时注册表**：上游注册表在运行时由各构造函数组装；本 golden 只收录能从非测试 Go 源码字面量静态抽取的描述符。构造函数通过形参/局部变量计算 ID、Name、Dir、Path 的条目（如 `piLike(...)`、`vscodeOf` 系列），其结果无法静态求值。
2. **裸方法调用字面量已丢弃**：形如 `(&Agent{ID: "x", Bin: "x"}).InstalledVersion()` 的占位字面量不是真实描述符，抽取时按“缺少静态 Name”过滤，不计入条目数。
3. **闭包/调用结果字段保留为 sourceExpr，不编造**：`Check / Fields / Sync / Joined / Unwire / Dir / Path` 等非字面量字段以原始 Go 源码字符串放在 `sourceExpr`，不填成虚构字面量。
4. **整数枚举以字符串令牌落盘**：settings 的 `enum` 在 golden 中为字符串数组；Rust schema 校验时按目标类型做数值比对。
5. 上游 `Manifest.Provides` 是元数据；真实服务由 Apply 回调 `provide` 注入，本层沿用该模型（golden 的 `provides` 多为空，服务在运行时登记）。

## 4. 测试证据

- 测试规模：**91 passed / 0 failed / 0 ignored**（`cargo test -- --test-threads=2`），≥85 红线达成。
- 覆盖要点：
  - 客户端矩阵：SHA 自检通过、5 个必含客户端字段核对、大小写/别名查找、能力矩阵、ID 唯一、统计口径一致、sourceExpr 保留。
  - 运行时：API 兼容规则、上线/ pending 等待/失败撤销、**真实 panic 被 `catch_unwind` 隔离且仅影响本插件**、精确撤销（只撤自身服务）、依赖者随提供方下线、逆序 Stop、部件登记、配置透传、重复 reconcile 幂等、**16 线程并发注册**、核心服务可直接被 Require。
  - schema：布尔/整数/数值/字符串类型校验、枚举、上下界（含闭区间）、小数整数拒绝、未知 key 拒绝。
  - config：Essentials/All 预设、用户行覆盖、按 key 记录来源层、在用覆盖开关、map 深合并与非 map整体替换。
  - boundary：核心→插件、插件→插件违规识别，自引用允许，聚合缺失检测。
  - 内置插件：15 个、顺序一致、API 声明、requires 全部落在 CORE 服务集、配置键数量、**15 个模拟注册 → 逆序卸载后注册表/部件零残留**（`stop` 与逐 reconcile 逆序两条路径）。
- 抽取脚本 `--check`：两个脚本均 exit 0（golden 与上游再抽取结果一致）。

### 日志路径（绝对路径）
- 末次绿测日志：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w5-d-20261230-113507-21822.log`（`91 passed; 0 failed`）。
- 历次 check/test 日志：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/`（按时间戳排序）。
- 测试命令：
  - `python3 scripts/extract_agent_matrix.py --check`
  - `python3 scripts/extract_builtin_plugins.py --check`
  - `bash /home/user/Doubao/chats/38412532716016421/work/w5-coord/cargo-locked.sh <harness路径> w5-d test -- --test-threads=2`
  - `bash /home/user/Doubao/chats/38412532716016421/work/w5-coord/cargo-locked.sh <harness路径> w5-d check --lib`

## 5. 明确未实现的边界（不在本层范围）

- **Bun / moejs 外部 JS 沙箱**：本层只实现宿主内的生命周期、服务、部件、配置契约；未实现外部 JS 运行时子进程、脚本加载、消息桥接与沙箱隔离。插件的外部脚本执行由后续集成层负责。
- **plugins.yml 文件持久化**：`File / Row` 为纯数据模型；未实现 YAML 读写、文件锁、`.bak` 备份、settled 时间戳落盘与原子写。
- **宿主 `agent_wiring` 分派**：插件如何挂接到既有客户端/通道路由不在本层。
- **settings 持久化与 UI 表单**：Schema 仅做类型与约束校验，不生成前端表单或回写。
- 边界纪律：本层未改动其它 staging 目录、未触碰 git 仓库、未改动 D: 盘文件。
