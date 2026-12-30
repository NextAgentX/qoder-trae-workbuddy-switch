# W6-C 交付说明：`fusion_skills_pull`（COMP-21 远程技能归档 / 拉取脚本防误删同步内核）

## 1. 模块目录与文件清单

独占目录：`crates/buddy-switch-core/src/modules/fusion_skills_pull/`

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 模块根、子模块声明、两个跨层预览纯函数、公开 API 重导出 |
| `archive.rs` | 手写 USTAR 打包/解析 + `flate2` gzip；技能名/路径过滤、总量预算、`.magpie-skills` 全量清单 |
| `template.rs` | 上游 `skills_pull.sh` 模板内嵌、`@BASE@` 渲染、base URL 合法性校验 |
| `sim.rs` | 跨平台纯 Rust 同步语义模拟器（五大保护分支全复刻），干跑计划 |
| `util.rs` | SHA-256 hex、自写 hex 编解码（未引入 `hex` crate） |
| `shell_e2e.rs` | `#[cfg(unix)]` 真 shell 端到端测试（本地临时 HTTP server + 真实 `/bin/sh`） |
| `templates/skills_pull.sh` | **逐字复制**上游固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b` 的 `internal/gateway/skills_pull.sh`（`cmp` 字节一致，LF 换行、尾部换行保留） |

## 2. 上游锚点（已全文 Read 对账）

- `<MG>/internal/gateway/skills_pull.go`（固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`）
- `<MG>/internal/gateway/skills_pull.sh`
- `<MG>/internal/gateway/skills_pull_test.go`（`TestSkillsPullOnlyWithAKeyFromThere` / `TestSkillsArchive` / `TestSkillsPullScript`）
- 常量核对：`SkillsArchivePath="/v1/magpie/skills.tar.gz"`、`SkillsPullPath="/v1/magpie/skills/pull.sh"`、
  `skillsListFile=".magpie-skills"`、`skillsArchiveMax=64<<20`、响应头 `X-Magpie-Skills-Left`。

## 3. 公开 API 签名

### 常量（`archive.rs`）
```rust
pub const SKILLS_ARCHIVE_PATH: &str = "/v1/magpie/skills.tar.gz";
pub const SKILLS_PULL_PATH:    &str = "/v1/magpie/skills/pull.sh";
pub const SKILLS_LIST_FILE:    &str = ".magpie-skills";
pub const SKILLS_ARCHIVE_MAX:  u64   = 64 << 20;
pub const SKILLS_LEFT_HEADER:   &str  = "X-Magpie-Skills-Left";
```

### 归档构建（`archive.rs`）
```rust
pub struct SkillInput { pub name: String, pub files: BTreeMap<String, Vec<u8>>, pub exec: Vec<String>, pub missing: bool }
pub struct BuiltArchive { pub archive_bytes: Vec<u8>, pub skills_list: Vec<String>, pub left_out: Vec<String>, pub list_sha256: String, pub archive_sha256: String }
pub enum ArchiveError { UnreadableSkill(String), PathTooLong(String), InvalidTar(String), InvalidGzip(String) }
pub struct TarEntry { pub name: String, pub typeflag: u8, pub size: u64, pub data: Vec<u8> }

pub fn build_archive(skills: &[SkillInput], max_total_bytes: Option<u64>) -> Result<BuiltArchive, ArchiveError>
pub fn skill_name_allowed(name: &str) -> bool
pub fn tar_file_ok(f: &str) -> bool
pub fn parse_archive(data: &[u8]) -> Result<Vec<TarEntry>, ArchiveError>
pub fn parse_tar(tar: &[u8]) -> Result<Vec<TarEntry>, ArchiveError>
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, ArchiveError>
pub fn group_entries(entries: &[TarEntry]) -> (BTreeMap<String, BTreeMap<String, Vec<u8>>>, Vec<String>)
```

### 脚本模板（`template.rs`）
```rust
pub const PULL_SCRIPT: &str = include_str!("templates/skills_pull.sh");
pub fn skills_base_ok(base: &str) -> bool
pub fn render_pull_script(base: &str) -> Result<String, String>
pub fn render_pull_script_raw(base: &str) -> String
```

### 同步模拟器（`sim.rs`）
```rust
pub struct PullMark { pub from: String, pub sum: String }
pub struct SimSkill { pub files: BTreeMap<String, Vec<u8>>, pub mark: Option<PullMark>, pub symlink: bool }
pub enum Action { Pull, Remove, Keep, Skip }
pub struct PlanAction { pub skill: String, pub action: Action, pub reason: String }

pub fn sim_sum(files: &BTreeMap<String, Vec<u8>>) -> String
pub fn listed_contains<S: AsRef<str>>(list: &[S], name: &str) -> bool
pub fn resolve_dirs(magpie_dirs: Option<&str>, home: &str, claude_config_dir: Option<&str>, claude_dir_exists: bool) -> Vec<String>
pub fn plan_sync<S: AsRef<str>>(before: &BTreeMap<String, SimSkill>, incoming: &BTreeMap<String, SimSkill>, listed: &[S], base: &str) -> Vec<PlanAction>
```

### 跨层预览纯函数（`mod.rs`）
```rust
pub fn skills_archive_preview(skills_json: String, max_total_bytes: Option<u64>) -> serde_json::Value
pub fn pull_sync_plan_preview(before_tree_json: String, incoming_archive_b64: String, base: String, dir: String) -> serde_json::Value
```

### 工具（`util.rs`）
```rust
pub fn sha256_hex(data: &[u8]) -> String
pub fn hex_encode(b: &[u8]) -> String
pub fn hex_decode(s: &str) -> Result<Vec<u8>, String>
```

## 4. 测试结果（harness `w6-c`，锁脚本执行，禁裸 cargo）

命令：
```bash
W5=/home/user/Doubao/chats/38412532716016421/work/w5-coord
bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-c" w6-c test -- --test-threads=2
bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-c" w6-c check --lib
```

- 最终测试日志（test，65 passed / 0 failed / 0 ignored，`cargo exited with code 0`）：
  `/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-c-20261230-115901-57199.log`
- `check --lib` 日志（exit 0，自有代码 0 warning）：
  `/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-c-20261230-115900-57176.log`

测试分布：归档/列表 23、模拟器 25、真 shell e2e 7、模板 5、util 2、预览 3，合计 65。

### 真 shell 端到端测试（`#[cfg(unix)]`，在 vm 上真实执行，未被跳过）

7 个用例日志见上述 test 日志，全部 `ok`：

1. `shell_script_syntax_checks`：渲染脚本通过 `sh -n` 语法检查。
2. `no_key_writes_nothing`：无 `MAGPIE_KEY` → 非零退出、目录零写入、提示 `set MAGPIE_KEY`。
3. `special_char_key_arrives_exactly_via_stdin`：key=`key"with\slash`，服务端记录到精确
   `Authorization: Bearer key"with\slash`；key 不出现在 stdout/stderr（Key 经 `curl -K -` stdin 配置传入）。
4. `http_errors_change_nothing`：401 与 500 响应均非零退出、本地目录未改动、输出 `nothing was changed`。
5. `bare_archive_without_list_changes_nothing`：归档缺 `.magpie-skills` → 非零退出、输出 `sent no list`、零改动。
6. `three_step_real_flow`：首拉拉 A、B → 手放 C、本地改 A → 第二次远端只剩 D：断言 **B 被删、C 完好、A 因本地改过保留、D 拉取成功**，
   输出含 `gone from magpie's Library` 与 `changed here`。
7. `oversize_listed_skill_kept_by_real_script`：A 超预算未进 tar 但仍在清单 → 重拉后本地副本不被误删，输出 `too big to pull: A`。

工具探测：`sh`/`curl`/`tar`/`cksum` 缺失时测试 eprintln 后 return（不 panic）；Windows 等非 unix 平台
`shell_e2e` 模块整体 `#[cfg(unix)]` 排除，只跑纯 Rust 测试。

## 5. 上游语义逐项对账

| 上游规则（skills_pull.go / skills_pull.sh） | 本模块实现 |
|:--|:--|
| 技能名过滤：空、含 `/` `\`、`.`、`..`、`.` 开头跳过 | `skill_name_allowed`（archive.rs），测试 `skill_name_filter` |
| 文件路径过滤：非空、非绝对、`Clean` 不变、非 `..`、不以 `../` 开头、无反斜杠、基底非 `.magpie-pulled` | `tar_file_ok`（archive.rs），测试 `tar_file_filter` / `filtered_files_absent_from_tar` |
| 总量预算超限：不进 tar、记入 `left_out`、仍进 `.magpie-skills` 清单 | `build_archive`，测试 `list_contains_all_skills_including_oversize` / `zero_budget_...` |
| 清单 `join("\n")`，非空追加尾部 `\n` | 测试 `list_text_exact_trailing_newline` |
| 清单在册但读不到 → 错误，不静默剔除 | `ArchiveError::UnreadableSkill`，测试 `unreadable_skill_is_error` |
| 目录条目 0o755、文件 0o644、exec 0o755 | 打包时按 `exec` 列表置位（解析器不回读 mode，见边界） |
| 保护分支 1：symlink → `a link, not magpie's` | `sim.rs` 拉取阶段 + shell 用例覆盖 |
| 保护分支 2：无 `.magpie-pulled` → `yours, not pulled from magpie` | 同上；手放 C 全程保留 |
| 保护分支 3：`from` 不等于 base → `pulled from <other>` | `sim.rs` 测试 `mark_from_other_base_reason_names_source` |
| 保护分支 4：本地 `sum` 与记录 `sum` 不符 → `changed here since it was pulled`；清理阶段 `gone from magpie's Library, but changed here` | `sim.rs` + shell 三步流 |
| 保护分支 5：清理阶段 `grep -qxF` 整行精确固定字符串匹配，命中则不删 | `listed_contains` + shell 超限用例 |
| 目录选择：`MAGPIE_SKILLS_DIRS` 冒号分隔（空条目跳过）；否则 `$HOME/.agents/skills`，`CLAUDE_CONFIG_DIR`（默认 `$HOME/.claude`）存在则追加 `$claude/skills` | `resolve_dirs`，测试 `resolve_dirs_*` |
| Key 安全：空 key 退出 1 零写入；header 经 `sed 's/[\\"]/\\&/g; ...' | curl -K -` stdin，不进 argv | 模板逐字保留；shell 用例验证转义后 key 原样到达且不泄露到输出 |
| 非 200 / 缺清单 → `nothing was changed` / `sent no list`，零写入 | shell 用例 4、5 |
| 写入方式：`$t.magpie-new` → 写 `.magpie-pulled`（`from=%s\nsum=%s\n`）→ `mv` 到 `$t` | 模拟器分支对齐；真实脚本由上游模板执行 |

## 6. 与上游/方案的差异（诚实标注）

1. **tar 格式与 mtime**：上游 Go 用 `archive/tar` PAX 格式、`ModTime=now().Truncate(second)`；本模块按规格书要求用手写 USTAR、**mtime 固定 0**，gzip `GzBuilder::mtime(0)`，保证同一输入两次构建字节/SHA-256 完全确定（测试 `deterministic_same_input_same_sha`）。
2. **摘要算法**：上游 `sum()` 用 POSIX `cksum`（`find ... | sort | cksum`）；模拟器用 SHA-256 摘要做确定性等价（仅纯逻辑状态验证，源码注释已注明）。真实 `cksum` 一致性由 vm 上真 shell 端到端测试验证。
3. **鉴权与网关守卫未在本内核实现**：上游 `remoteSkillsFor`/`lanGuard`/Origin/Host/Proxy/key 持有限定、401/403/503 响应等属于宿主网关接线层，本模块只提供归档、脚本渲染、同步计划纯内核，不包含 HTTP 鉴权判定。
4. **归档 mode 字段**：打包保留 0o644/0o755；只读解析器当前不回读 mode 字段（不影响同步与计划语义）。

## 7. COMP-21 覆盖与未完成边界

### 已在模块纯逻辑层 / 真 shell 层达成
- 先拉 A、B → 手放 C → Library 移除 B → 重拉：**只删 B，C 完好，A 保持**（模拟器 + 真 shell 三步流）。
- 本地改过的技能：远端更新不覆盖、远端删除时保留（模拟器 + 真 shell）。
- 超限未进包但仍在清单的技能：重拉不被误删（模拟器 + 真 shell）。
- 无 key / 401 / 500 / 缺清单：非零退出、零写入（真 shell）。
- 含双引号与反斜杠的 key：经 stdin 配置原样到达，不泄露到进程输出（真 shell）。
- 归档确定性、路径穿越拒绝、清单完整性、base URL 校验、脚本渲染无残留 `@BASE@`。

### 未完成 / 需宿主接线（不在本轨道范围）
- **未挂载主网关 HTTP 路由**：`/v1/magpie/skills.tar.gz`、`/v1/magpie/skills/pull.sh` 的 handler 未接入，未接 Tauri/UI。
- **未做 key 鉴权 / LAN 守卫 / Origin 校验 / 持有限定**（上游 `remoteSkillsFor` 等），需宿主网关层实现。
- 未做真机/外部活体、未对接真实 Library 读取（`RemoteSkill`/`RemoteSkillFiles` 由宿主适配）。
- 跨平台：模拟器/归档/模板为纯 Rust，Windows 正式 core 可直接编译；真 shell 用例在非 unix 平台自动跳过。

## 8. 依赖与纪律

- 仅用白名单：`serde_json`、`sha2`、`base64`、`flate2`（gzip 编解码）；未使用 `tar`/`hex`/`tempfile`/`regex`/`reqwest`/`chrono`/`uuid`/`rand`/`rusqlite`。
- 未执行任何 git 写操作；未修改上游目录与其它模块目录。
- harness `Cargo.toml` 中 `brotli`/`ruzstd`/`hmac`/`serde`/`urlencoding` 为生成器预留、源码未引用，其 `unused dependency` manifest warning 按规则忽略。
