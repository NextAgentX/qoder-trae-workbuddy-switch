# W6-G 交付 HANDOFF：`fusion_mig_undo`（COMP-11 C-MIG 尾款内核）

> 状态：模块在 vm harness 内纯 Rust 编译通过、测试全绿；以下结论均以本模块 harness
> 真实运行日志为准。内存 Mock 边界见末节「诚实边界」，未把内存模型表述成真实 SQLite
> `.db` 端到端。

## 1. 基本信息

- 模块目录（独占写入）：
  `/home/user/Doubao/chats/38412532716016421/work/wave5-drop/crates/buddy-switch-core/src/modules/fusion_mig_undo/`
- harness（独占写入）：
  `/home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w6-g/`
- 上游只读锚点（未改动）：
  - cc-switch `<CC>` = `/home/user/Doubao/chats/38412532716016421/work/fusion-w5-upstream/cc-switch-c4c6674d53fcbe511d9880bd089f2ee062ab169a`（SHA `c4c6674d53...`）
  - Magpie `<MG>` = `/home/user/Doubao/chats/38412532716016421/work/fusion-w5-upstream/magpie-1161d7fa77716470b9113980abd2404f0cfa0b2b`（SHA `1161d7fa...`）
- 依赖白名单：`serde` / `serde_json` / `sha2` / `hmac` / `base64` / `urlencoding`；
  **未引入** `rusqlite`、`hex`、`regex`、`tempfile`、`tokio`、`chrono`、`uuid`、`rand`。
  （`base64`/`urlencoding` 仅在 harness manifest 声明、当前源码未使用，属规则允许忽略的
  manifest unused-dependency 提示，不是源码 warning。）

## 2. 文件清单

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 模块根；子模块声明与公开 API re-export。 |
| `schema.rs` | 17 张常驻表 `TABLE_SPECS`（主键/列名）、`MIGRATED_TABLE_COUNT`、`app_type` 归一（20 规范 ID + 别名表）。 |
| `hash.rs` | 规范化行序列化、SHA-256 行哈希、主键键构造、自写 hex（不用 `hex` crate）。 |
| `store.rs` | `MigrationStore` trait + 克隆后原子提交的 `InMemoryStore`（含 `fail_at_write_index` 故障注入）。 |
| `stats.rs` | `TableMigrationStat`（scanned/inserted/updated/unchanged/skipped/error）闭合校验、`MigrationReport`、`RedactedError`。 |
| `engine.rs` | 迁移编排：按行 hash 区分 insert/update/unchanged、dry-run 预览、台账条目生成。 |
| `journal.rs` | `MigrationBatchJournal` 磁盘 JSON 持久化、`undo_batch` 逆向恢复（冲突保护、幂等、单事务原子回滚）。 |
| `redact.rs` | MCP `env` 逐项脱敏、`SecretSink` trait、provider 秘密抽离与引用 URI、`MockEncryptedSecretStore`。 |
| `session.rs` | 会话用量台账内存模型（`usage_daily_rollups` / `session_log_sync` / `session_usage_dedup`），游标/去重/聚合。 |
| `plugin_left.rs` | Magpie `pluginLeft` 保留/重装恢复纯内存状态机。 |
| `preview.rs` | 跨层预览接口 `migration_preview_with_stats`、零偏差自检 `session_rescan_zero_drift_selftest`。 |
| `data/cc_tables_ddl.json` | 17 表 golden DDL 对照表（name/primary_key/columns），`schema.rs` 测试用 `include_str!` 逐项比对。 |

## 3. 公开 API（`mod.rs` re-export）

### 迁移编排 / 统计
- `parse_tables_json(input: &str) -> Result<TableRows, String>`
- `run_migration(source: &TableRows, target: &mut InMemoryStore, dry_run: bool, batch_id: &str, source_fingerprint: &str) -> Result<MigrationOutcome, String>`
- `struct MigrationOutcome { report: MigrationReport, journal: MigrationBatchJournal, extracted_secrets: Vec<(String, String)> }`（字段名以源码为准）
- `type TableRows = BTreeMap<String, Vec<BTreeMap<String, Value>>>`（以 `engine.rs` 定义为准）
- `struct MigrationReport` / `struct TableMigrationStat` / `struct RedactedError`

### 行哈希 / 主键
- `row_hash(row: &BTreeMap<String, Value>) -> String`
- `pk_key(primary_key: &[&str], row: &BTreeMap<String, Value>) -> String`

### 存储抽象
- `trait MigrationStore { fn get(&self, table: &str, pk_key: &str) -> Result<Option<BTreeMap<String, Value>>, String>; fn apply_batch(&mut self, writes: &[PlannedWrite]) -> Result<(), String>; }`
- `enum PlannedWrite { Insert { table, pk_key, row }, Update { table, pk_key, row }, Delete { table, pk_key } }`
- `struct InMemoryStore { fail_at_write_index: Option<usize>, .. }`

### 台账 / Undo
- `save_journal(path: &str, journal: &MigrationBatchJournal) -> Result<(), String>`
- `load_journal(path: &str) -> Result<MigrationBatchJournal, String>`
- `undo_batch(store: &mut dyn MigrationStore, journal_path: &str, batch_id: &str, mode: UndoConflictMode) -> Result<UndoReport, String>`
- `enum UndoConflictMode { SkipChanged, FailAll }`
- `struct UndoReport { undone, deleted, restored, conflicts_skipped, already_gone, already_undone, .. }`
- `struct MigrationBatchJournal` / `enum JournalEntry` / `struct ConflictRecord`

### 脱敏 / 秘密落库
- `redact_mcp_env_json(raw_json: &str) -> Value`
- `redact_row_for_report(row: &BTreeMap<String, Value>) -> Value`
- `extract_provider_secrets(row, sink: &mut dyn SecretSink) -> Result<(BTreeMap<String, Value>, Vec<(String, String)>), String>`
- `trait SecretSink { fn put_secret(&mut self, reference_key: &str, secret: &str) -> Result<String, String>; }`
- `struct MockEncryptedSecretStore`（测试替身，实现 `SecretSink`）

### 归一 / 表清单
- `normalize_app_type(raw: &str) -> Result<&'static str, String>`
- `const MIGRATED_TABLE_COUNT: usize`（= 17）
- `const TABLE_SPECS: &[TableSpec]`

### 会话台账
- `struct LedgerModel` / `enum ScanMode { CursorOnly, ForceFull }` / `struct UsageRecord`

### pluginLeft
- `struct PluginLeftStore` / `struct ProviderRec` / `struct LeftRecord` / `struct TakeBackReport`

### 跨层预览接口（spec §3 硬性签名）
- `migration_preview_with_stats(source_tables_json: String, target_tables_json: String, dry_run: bool) -> Result<Value, String>`
- `session_rescan_zero_drift_selftest(seed: u64) -> Value`

## 4. 编译与测试结果

### 测试命令（必须加锁，禁裸 cargo）
```bash
W5=/home/user/Doubao/chats/38412532716016421/work/w5-coord
bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-g" w6-g test -- --test-threads=2
bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-g" w6-g check --lib
```

### 最新一次真实运行
- 测试：`test result: ok. 70 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`，`[cargo-locked] cargo exited with code 0`。
  日志绝对路径：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-g-20261230-120215-59797.log`
- 编译检查：`check --lib`，`[cargo-locked] cargo exited with code 0`，源码 0 warning。
  日志绝对路径：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-g-20261230-120216-59886.log`
- 测试计数：模块内 `#[test]` 共 **70** 个（`engine` 7 / `hash` 5 / `journal` 10 / `plugin_left` 9 / `preview` 3 / `redact` 11 / `schema` 4 / `session` 12 / `stats` 4 / `store` 5），满足 ≥65。

## 5. COMP-11 尾款子项对账

| 尾款子项（spec/acceptance 措辞） | 本模块实现位置 | 测试覆盖 |
|:--|:--|:--|
| `table_stats` 按表统计，逐表 scanned/inserted/updated/unchanged/skipped/error，总量闭合 | `stats.rs` `TableMigrationStat::total_processed` / `MigrationReport::is_consistent`；`engine.rs` 按表累加 | `stats.rs` 闭合/不一致断言；`engine.rs` 报告总数对账 |
| update 与 insert 分开计数；hash 相同不重写（unchanged） | `engine.rs` 以 `row_hash` 比对：目标无主键 → Insert；hash 不同 → Update（存 before-image）；hash 相同 → unchanged 不写库 | `engine.rs` 二次重跑全 unchanged、未知表 error 计数；`hash.rs` 哈希确定性/变值/格式 |
| `mig_provider` 附加列保留；`app_type` 归一 | `schema.rs` `normalize_app_type` + 20 规范 ID + 别名表；`engine.rs` 透传 DDL 外附加列 | `schema.rs` 规范值/别名/大小写/非法值；20 ID 集合断言 |
| `mig_mcp_server` env 逐项脱敏（敏感键名 + 高熵长串 → 不可逆短指纹，相同明文摘要一致） | `redact.rs` `redact_mcp_env_json` / `redact_value` / `redact_row_for_report` | `redact.rs` 嵌套对象递归、高熵串、不可解析 JSON、报告行剥敏感键、明文零落 dump |
| 游标 + 去重台账迁移后零偏差核验（游标扫 / 强制从头全量扫两模式） | `session.rs` `LedgerModel::scan(CursorOnly/ForceFull)`、`migrate_session_tracking`、`rollup_drift`；`preview.rs` `session_rescan_zero_drift_selftest` | `session.rs` 聚合明细、游标等值拦截、全量重扫零新增、多数据源隔离、追加增量、JSON 往返；`preview.rs` seed 42 `ok=true`、`drift=0`、`rescannedBlocked=500`、重启后再扫仍 0 新增 |
| OAuth / API Key 零落 JSON；秘密落安全存储（引用 URI） | `redact.rs` `SecretSink` trait + `extract_provider_secrets`；目标行只写 `encrypted://mock-secret/<ref>` 引用 | `redact.rs` 抽取后整库 dump grep 不到原始 key/token；篡改 blob 标签失败打不开；`engine.rs` 目标 dump 无秘密原文 |
| `pluginLeft` 模型绑定重装恢复 | `plugin_left.rs` `set_aside`（仅 OnlyPicks 移出、同 ID 旧记录替换）/ `take_back`（ID 未被占用才恢复）/ `on_plugin_installed` | `plugin_left.rs` 重装 A 恢复 A、B 保留区不动、ID 被用户占用时保留区不动、同 ID 替换、JSON 往返 |

### acceptance 字面句覆盖情况
- 「导入 `cc-switch.db` 后二次导入同一库新增行数为 0」：模块纯逻辑层以「同一源台账第二次 `run_migration` 全量 unchanged、inserted=0、updated=0」验证（`engine.rs` 幂等重跑测试）。**未**在 vm 连真实 `.db` 文件复测。
- 「迁移后再触发会话目录全量扫描，历史用量与 `usage_daily_rollups` 汇总偏差为 0」：`session.rs` 两模式（CursorOnly 游标拦截 / ForceFull dedup 兜底）均断言 rollup 逐主键偏差为空；`session_rescan_zero_drift_selftest(42)` 返回 `ok=true`、`drift=0`、源/目标 rollup 总和相等、重启反序列化后再扫仍 0 新增。
- 「已删插件的 `pluginLeft` 模型绑定在重装对应插件后能恢复」：`plugin_left.rs` 状态机 + 测试镜像上游 `plugin_left_test.go` 断言。
- 「所有 OAuth/API Key 落入 OS 钥匙串或本仓静态加密库而非明文 JSON」：模块层以 `SecretSink` 抽象 + 引用 URI 证明「报告/预览/落库 JSON 不出现明文秘密」；真实 OS keyring / 静态加密库调用属宿主注入（见边界）。

## 6. 与上游/方案措辞的真实差异（以上游固定 SHA 源码为准）

- 常驻表数量：实测 `<CC>/schema.rs` 基础 `CREATE TABLE IF NOT EXISTS` 共 **17** 张常驻表，与 `MIGRATED_TABLE_COUNT=17` 一致。`backup.rs` 中 `SYNC_SKIP_TABLES` / `SYNC_PRESERVE_TABLES` 是 WebDAV 同步子集，`REQUIRED_TABLES` 仅 7 张导入校验表，**均不计入**迁移表清单。
- `AppType`：上游为 **20 个规范 ID 字符串**（摘自 `app_config.rs` `AppType::ALL` / `spec().id`），非数字枚举变体；归一规则 `trim().to_lowercase()` 后匹配规范 ID 或别名表，别名映射逐字摘自上游 `FromStr`。
- rollup 迁移策略：目标侧按主键**整体替换**源侧汇总行（防止与目标已有行盲目相加翻倍）；上游 `usage_rollup` 运行时是 INSERT OR REPLACE 合并累加，迁移离线阶段不做跨库累加。
- 去重规则：先按 `(data_source, request_id)` 精确命中；未命中再按 `(data_source, semantic_id)` 语义命中——记录带 `entry_id` 时只拦 `has_entry_id=0` 的旧语义行，无 `entry_id` 时拦任意同语义行（镜像 `session_usage_pi.rs::pi_record_seen`）。
- 高熵启发式：仅在长度 ≥32 且同时含小写/大写/数字时判定为疑似 secret；其余敏感项以键名命中为准。

## 7. 诚实边界（未达成 / 需宿主接线）

1. **存储层为内存事务模型，未跑真实 rusqlite `.db`。**
   `MigrationStore` 在 vm 上由 `InMemoryStore` 验证：先在克隆上应用整批写入、全部成功才替换自身，并用 `fail_at_write_index` 注入中途失败验证原子回滚（状态与调用前一致、journal 仍 `committed` 可重试）。
   **未在 vm 连接真实 `cc-switch.db` 文件**。主仓合入后需补一个 `rusqlite` 适配器实现 `MigrationStore`：`get` → `SELECT ... WHERE <主键>`；`apply_batch` → 单事务 `BEGIN ... COMMIT`，中途失败 `ROLLBACK`。`store.rs` 头注释已标注该接线点。
2. **秘密落库为替身，不提供真实密码学强度。**
   `MockEncryptedSecretStore` 用 SHA-256 派生流密码 + HMAC-SHA256 标签做密封/校验，仅用于证明「blob 与 JSON dump 不含明文」。真实 OS keyring（macOS Keychain / Windows Credential Manager / Linux secret-service）或主仓 `crypto_at_rest` 静态加密由宿主注入 `SecretSink` 实现。
3. **会话台账为纯内存模型**：未读取真实会话日志文件；游标/去重/聚合均在内存 `LedgerModel` 内模拟。真实会话目录扫描器接线属宿主层。
4. **未挂载主网关 / Tauri / HTTP / UI**：`migration_preview_with_stats`、`session_rescan_zero_drift_selftest` 为纯函数跨层接口，供后续接线；模块内不做进程外 I/O（journal 持久化除外，使用 `std::env::temp_dir` 下唯一目录，不硬编码绝对路径）。
5. 未在 Windows 正式 crate 上实跑；测试均为纯 Rust，除临时目录外不依赖外部命令或系统路径，合入后应可跨平台通过。

## 8. 备注

- 本模块自包含：仅引用本目录子模块与标准库/白名单 crate，未 `use crate::modules::fusion_*` 引用其它轨道；未触碰 `fusion_release_crypto` 或任何其它 staging 目录；本轮无任何 git 写操作。
- harness 由 `setup_harness_w6.py --tag w6-g --name fusion_mig_undo --src .../fusion_mig_undo/mod.rs` 生成（未加 `--with-codec`）。

## 补充（Wave 7 P2）：真实 rusqlite SqliteMigrationStore 与真实 .db 集成验证

> 状态：在 Wave 6 内存模型基础上，本轮补齐了真实 `rusqlite` 落盘适配器 `SqliteMigrationStore`，
> 并在真实临时 `.db` 文件上跑通迁移落库、dry-run 零写入、事务磁盘级回滚、before-image Undo
> 与用户修改保护、重开 `.db` 后 Undo、游标/rollup SQL 零偏差、秘密引用持久化与全 dump 零明文。
> 下列证据来自 Windows 本机正式 crate 与独立 harness 实跑日志，未用 harness 结果冒充正式 crate。

### 新增 / 修改文件（均在本目录独占范围内）
- 新增 `sqlite_store.rs`：`SqliteMigrationStore` 适配器 + DDL 生成 `build_ddl_for_specs` / `create_schema` / 便捷 `seed_rows` / 魔数 `SQLITE_MAGIC`。
- 新增 `sqlite_tests.rs`：35 个真实 SQLite `.db` 集成测试（适配器另在 `sqlite_store.rs` 内有 2 个 `store_tests` 单测）。
- `mod.rs`：仅追加 `pub mod sqlite_store;` 与 `#[cfg(test)] mod sqlite_tests;`，既有行未改动。

### 适配器实现要点
- `get`：真实 `SELECT * FROM "<table>" WHERE <主键列> = ?`；表名/列名走 `^[A-Za-z_][A-Za-z0-9_]*$` 白名单校验后双引号包裹；主键值按列亲和类型绑定（INTEGER 列可解析 i64 绑整数，否则绑文本）。
- `apply_batch`：空批直接 `Ok(())`；否则 `BEGIN IMMEDIATE` 单事务逐条参数化写入，全部成功才 `COMMIT`，任一 SQL 失败显式 `ROLLBACK` 后返回 Err；Insert 纯插入（冲突不静默覆盖），Update 走 `ON CONFLICT(主键) DO UPDATE SET` upsert，Delete 按主键删除；所有值一律参数绑定，不拼进 SQL。
- 类型规范化：`Value::Null/Bool/Number/Text` ↔ `rusqlite` Integer/Real/Text；对象/数组序列化为紧凑 JSON 文本；Blob 往返为 `__blob__:<hex>` 文本策略（内核不消费二进制）。
- 主键列解析优先级：`with_primary_key` 显式覆盖 > `PRAGMA table_info` 主键序号 > 上游 spec > 回退 `id`；`Connection` 非 `Sync`，按单所有者同步调用使用，跨线程需由宿主包在专用线程/`spawn_blocking` 内持有。

### 真实运行证据（Windows，经 `cargo-locked.ps1` 加锁）
- 正式 crate：`test --offline -p buddy-switch-core --lib fusion_mig_undo -- --test-threads=2`
  `test result: ok. 107 passed; 0 failed; 0 ignored; 0 measured; 5362 filtered out`，`[cargo-locked] cargo exited with code 0`。
  其中基线 Wave 6 测试 70 个全 ok，本轮新增 37 个（`sqlite_store::store_tests` 2 + `sqlite_tests` 35）全 ok。
- 编译检查：`check --offline -p buddy-switch-core --lib`，`cargo-locked exit = 0`；本模块自有源码 0 warning
  （仓库内另存的 2 个 `unused-function` 位于他人文件 `usage_stats_pricing.rs` / `usage_stats_peak.rs`，非本轮引入）。
- 独立 harness（`target/agent-coord/wave7-harness/p2/`，非 test lib 链接）：`test result: ok. 5 passed; 0 failed`。

### 本轮仍未完成的边界（接续上节诚实边界）
1. `run_migration` 签名仍以 `&mut InMemoryStore` 为具体目标类型，尚未泛型化到 `MigrationStore` trait；
   本轮是先由 `run_migration` 得到 `outcome.writes`，再经适配器 `apply_batch` 落到 SQLite，未把适配器直接传给 engine。
2. 未替换主仓 C 轨 `cc_mig` 正式迁移流程的内部存储；适配器目前只在本模块自测与 harness 内接线。
3. 秘密落库仍用 `MockEncryptedSecretStore` 替身，未接真实 OS keyring / 静态加密 `SecretSink`。
4. 会话扫描器仍未读真实会话日志文件；零偏差验证基于内存 `LedgerModel` 判定 + 真实 SQLite 中 `session_usage_dedup` / `usage_daily_rollups` 表读写与 SQL 聚合。
5. 适配器 `get` 返回 `SELECT *` 全 DDL 列（未写入列读为 `Value::Null`），与 `InMemoryStore` 的稀疏行（仅存写入键）在键集合上存在差异；当前 Undo 冲突判定所覆盖的表（`settings`）DDL 列与写入键一致，未触发误判。

