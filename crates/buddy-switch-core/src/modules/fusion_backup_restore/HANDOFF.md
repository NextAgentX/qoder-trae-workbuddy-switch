# W6-D 交付说明：`fusion_backup_restore`（COMP-25 备份恢复内核）

> 状态：纯逻辑层完成，harness 全绿。本模块自包含，不引用任何其它 `fusion_*` 模块。

## 1. 目录与文件清单

独占 staging 目录：
`/home/user/Doubao/chats/38412532716016421/work/wave5-drop/crates/buddy-switch-core/src/modules/fusion_backup_restore/`

| 文件 | 职责 | 上游对照 |
|:--|:--|:--|
| `mod.rs` | 模块声明与 re-export | — |
| `bundle.rs` | `Bundle` / `Parts` / `Result` / `Provider` / `Key` / `Server` / `Start` / `SignIns` / `Usage` 等数据模型，serde 字段名/omitempty 对齐上游 JSON tag | `internal/backup/backup.go` 670–746 |
| `names.rs` | 展示名清洗、插件 spec 命名、`NewPlugins` / `pluginsNotInFile` | `backup.go` 163–230；`internal/plugin/store.go`、`gituser.go` |
| `keys.rs` | `keysHere` 网关 Key 保护合并 | `backup.go` 754–785 |
| `carry.rs` | 跨 OS MCP `command/args/env`/home 路径变量转换、`cmdvars` 引用语法、`keepStart/join` 合并 | `internal/library/carry.go`、`carry_parts.go`、`cmdvars.go`、`envref.go`、`mcp_os.go`、`mcp_here.go` |
| `restore.rs` | 纯内存 `LocalState`、`plan_restore` 规划器、`apply_restore_plan`、CLI 参数矩阵、预览入口、Mock 安装器 | `backup.go` 787–1100；`internal/cli/backup_cmd.go` 171–291 |

harness：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w6-d/`
（生成器 `setup_harness_w6.py --tag w6-d`，未加 `--with-codec`；依赖仅 serde/serde_json/sha2/hmac/base64/urlencoding，未使用 hex/regex/tempfile/tokio/reqwest/chrono/uuid）。

## 2. 公开 API 关键签名

### 数据模型（`bundle`）

```rust
pub struct PluginEntry { pub spec: String, pub extra: BTreeMap<String, Value> }
pub struct Key { pub id: String, pub secret: String, pub lan: Option<bool>,
                  pub name: Option<String>, pub off: Option<String>, pub extra: BTreeMap<String, Value> }
pub struct Provider { pub id: String, pub name: Option<String>, pub only_picks: bool,
                       pub secret: Option<String>, pub picks: Vec<String>, pub extra: BTreeMap<String, Value> }
pub struct Start { pub command: String, pub args: Vec<String>, pub env: HashMap<String, String> }
pub struct Server { pub name: String, pub command: String, pub args: Vec<String>,
                    pub env: HashMap<String, String>, pub transport: String,
                    pub local: Option<bool>, pub agents: Vec<String>, pub shared: Option<Box<Server>> }
pub struct Parts { pub providers/settings/profiles/agents/library/sign_ins/memory/usage/agent_files/
                   skills/mcp: bool, pub plugins: Vec<String>, pub keep_keys_here: bool }
pub struct Result { added, replaced, need_key: Vec<String>, sign_in: Option<Vec<String>>,
    plugins: Option<Vec<String>>, plugin_errors: Option<HashMap<String,String>>,
    plugins_skipped, plugins_left: Option<Vec<String>>, settings, profiles, agents: i64,
    skipped: Vec<String>, library, memory: Option<bool>, usage: Option<i64>,
    library_problems, sign_ins: Option<SignInsResult>, sign_ins_locked, agent_files: Option<Value> }
pub struct SignIns { pub logins, plugins, stay, local: Vec<String> }
pub struct Usage { pub calls: i64, pub call_ids: Vec<String> }
pub struct Bundle { providers, settings, profiles, agents, plugins: Option<Vec<PluginEntry>>,
                    sign_ins, memory, usage, agents_here, servers, gateway_keys, library: Option<LibraryBundle> }
```

### 名称与清洗（`names`）

```rust
pub fn shown_spec(spec: &str) -> String
pub fn shown_names(names: &[String]) -> Vec<String>
pub fn one_line(s: &str) -> String
pub fn is_path(spec: &str) -> bool
pub fn without_user(spec: &str) -> String
pub fn name(spec: &str) -> String
pub fn plugins_not_here(entries: &[PluginEntry], here_names: &[String]) -> Vec<PluginEntry>
pub fn new_plugins(entries: &[PluginEntry], here_names: &[String]) -> Vec<PluginEntry>
pub fn plugins_not_in_file(plugins_left: &[String], here_local: &[String]) -> Vec<String>
```

### 网关 Key（`keys`）

```rust
pub struct KeysHereOut { pub merged: Vec<Key>, pub keep_default: bool, pub demoted: Option<String> }
pub fn keys_here(file: &[Key], local: &[Key], settings: Option<&SettingsSummary>,
                 cur: &SettingsSummary) -> KeysHereOut
```

### 跨 OS 搬运（`carry`）

```rust
pub enum TargetOs { Linux, Darwin, Windows }  // 上游 startOS 把 macOS 与 Linux 归为 unix
impl TargetOs { pub fn as_str(self) -> &'static str; pub fn is_unix(self) -> bool }
pub enum RefSyntax { Dollar, OpenCode, Cursor, None }
pub fn to_agent(syntax: RefSyntax, v: &str) -> String
pub fn home_var(name: &str, pct: bool) -> bool
pub fn tilde_rest(v: &str) -> &str
pub fn home_of(home: &str, v: &str) -> String
pub fn expand_cmd<F: Fn(&str) -> Option<String>>(v: &str, home: &str, win: bool, look: F) -> String
pub fn has_home_env(env: &HashMap<String, String>) -> bool
pub fn home_env(env: &HashMap<String, String>, home: &str) -> HashMap<String, String>
pub fn has_cmd_vars(server: &Server) -> bool
pub fn path_os(v: &str) -> Option<TargetOs>
pub fn cmd_os_of(cmd: &str) -> Option<TargetOs>
pub fn start_os(st: &Start) -> Option<TargetOs>
pub fn foreign_start(st: &Start, here: TargetOs) -> bool
pub fn unwrapped(st: &Start) -> Start
pub fn same_start(a: &Start, b: &Start) -> bool
pub fn same_written(a: &Start, b: &Start) -> bool
pub fn home_here(p: &str, home: &str) -> (String, bool)
pub fn start_here(st: &Start, home: &str, target: TargetOs) -> Start
pub fn keep_start(c: &mut Server, here: Option<&Server>, home: &str, target: TargetOs)
pub fn join(here: &[Server], incoming: &[Server], home: &str, target: TargetOs) -> Vec<Server>
pub fn leaves(without: &[String], part: &str) -> bool
pub fn leaving(without: &[String], parts: &[&str]) -> Vec<String>
pub fn with(without: &[String], parts: &[&str]) -> Vec<String>
pub fn joined_mcp(here: &[Server], incoming: &[Server], home: &str, target: TargetOs) -> Vec<Server>
```

### 恢复规划（`restore`）

```rust
pub struct LocalState { providers, gateway_keys: Vec<Key>, servers: Vec<Server>,
    plugins_installed, local_plugin_names, signed_in, agents_installed: Vec<String>,
    usage_call_ids, agents_here: Vec<String>, target_os: TargetOs, lan_key_id: String }
pub trait PluginInstaller { fn install(&self, specs: &[String]) -> HashMap<String, String>; }
pub struct NoopInstaller;
pub struct MockInstaller { pub fail: HashMap<String, String> }
pub struct RestoreArgs { pub parts: Parts, pub install_plugins: bool, pub ask_plugins: bool,
                         pub file: Option<String>, pub error: Option<String> }
pub fn parse_restore_args(args: &[String]) -> RestoreArgs
pub fn parse_restore_args_preview(args: &[String], interactive: bool) -> serde_json::Value
pub fn plan_restore(bundle: &Bundle, local: &LocalState, args: &RestoreArgs,
                    installer: &dyn PluginInstaller, interactive: bool) -> Result
pub fn apply_restore_plan(local: &LocalState, bundle: &Bundle, args: &RestoreArgs) -> LocalState
pub fn restore_plan_preview(bundle_json: &str, local_json: &str, parts_json: &str)
    -> std::result::Result<serde_json::Value, String>
pub fn format_plugins_not_installed_line(skipped: &[String]) -> String
```

## 3. 测试与编译结果

命令（均经共享互斥脚本，禁止裸 cargo）：

```bash
W5=/home/user/Doubao/chats/38412532716016421/work/w5-coord
bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-d" w6-d check --lib
bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-d" w6-d test -- --test-threads=2
```

- `check --lib`：exit 0；自有源码 0 warning（日志中仅 4 条 manifest 级 `unused dependency` 提示，属生成器固定白名单，非代码 warning）。
- `test -- --test-threads=2`：**`test result: ok. 81 passed; 0 failed; 0 ignored`**，`cargo exited with code 0`。
- 测试分布：`carry.rs` 23、`keys.rs` 9、`names.rs` 20、`restore.rs` 29（合计 81，≥65）。
- 无 `todo!()` / `unimplemented!()` / `unreachable!()`。

最新真实日志绝对路径：

- check：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-d-20261230-120020-58770.log`
- test：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-d-20261230-120021-58785.log`

## 4. 上游锚点逐项对账（COMP-25）

| 上游行为 | 上游位置 | 本模块落点 | 测试覆盖 |
|:--|:--|:--|:--|
| `Bundle`/`Parts`/`Result` JSON tag，`Plugins *[]Entry` nil vs 空切片 | `backup.go` 670–746 | `bundle.rs`；`plugins: Option<Vec<PluginEntry>>` | `plugins_nil_vs_empty_serialized_distinctly`、`result_json_uses_pascalcase_keys` |
| `Result` PascalCase 序列化键（`SignIn`/`Plugins`/`PluginErrors`/`PluginsSkipped`/`PluginsLeft`/`Settings`/`Profiles`/`Agents`/`Skipped`/`Library`/`Memory`/`Usage`/`SignIns`/`SignInsLocked`/`AgentFiles`）与 omitempty | `backup.go` Result 段 | `bundle.rs` `#[serde(rename=...)]` + `skip_serializing_if` | `result_json_uses_pascalcase_keys` |
| `keysHere`：seen 同时记 id 与非空 secret；空 secret 跳过；LAN key 降级/保留；备份在前本机独有在后 | `backup.go` 754–785 | `keys.rs::keys_here` | 9 条：同 id 备份赢、同 secret 去重、本机独有保留、空 secret 跳过、本机 LAN 保留默认、备份 LAN 降级 demoted、`LANKeyID` 匹配算 fileDefault、顺序 |
| `shownSpec`（`QuoteToASCII` 精简：`\x1b`/`\n`/`\r`/`\t`/U+202D/202E 转义）、`ShownNames`（非 ASCII 保留）、`oneLine`（IsSpace→空格、!IsPrint 丢弃、Fields 折叠单空格、零宽丢弃） | `backup.go` 177–216 | `names.rs` | 20 条：ANSI 色码、`\n`/`\r`/`\t`、双向控制符 202D/202E、零宽字符 |
| `NewPlugins` 按包名去重、跳过空/路径/已有；`pluginsNotInFile` 文件夹插件点名 | `backup.go` 166–175、218–230 | `names.rs` `new_plugins` / `plugins_not_in_file` / `plugins_not_here` | `plan_plugins_left_missing_local`、命名与去重用例 |
| `Restore` 主流程顺序：providers 先恢复；订阅 SignIn 先处理，已登录/已带 sign-in 不再列入待重登；本机未装 agent 进 `Skipped`；Usage call id 去重 | `backup.go` 787–1054 | `restore.rs::plan_restore` | `NeedKey`、`SignIn` 订阅清单、`Skipped`、`plan_usage_dedup`、部分失败 `PluginErrors`、关闭 part 字段为 None |
| 插件选择：`installPlugins || askPlugins && restorePlugins(specs)`；非终端不询问；未要求安装进 `PluginsSkipped`；文件夹来源进 `PluginsLeft` | `backup_cmd.go` 224–226、278–282；`backup.go` `addPlugins` 1068–1082 | `restore.rs`；`PluginInstaller` trait 注入，Mock 不跑真实 npm/shell | `plan_plugins_left_missing_local`、`plugin_partial_failure_records_errors_only_for_failed`、`no_plugins_flag_still_lists_skipped` |
| `restoreCmd` 参数矩阵：`--plugins`/`--no-plugins` 后出现者胜出；7 个 `--no-*`；未知 flag（前缀 `-`）报错；缺文件/多余位置参数给 usage | `backup_cmd.go` 180–210 | `restore.rs::parse_restore_args` | `parse_defaults_all_parts`、`parse_flags_turn_off_parts`、`parse_plugins_last_wins`、`parse_unknown_flag_error`、`parse_missing_file_usage`、`parse_extra_positional_usage` |
| 未安装插件提示文案（逐字） | `backup_cmd.go:279` | `format_plugins_not_installed_line` | `format_not_installed_line_exact` |
| 预览安全：计划摘要不含 provider secret / 网关 Key secret 原文 | spec §3 | `restore_plan_preview`；Result 仅携带 id/名称/计数 | `preview_restore_redacts_secret`（断言不含 `sk-secret-12345`/`gw-secret-xyz`/`lan-secret-abc`） |
| 跨 OS 服务器搬运：本机同名项保留自己的启动方式，外部启动进 `Shared`；类 Unix 解包 `cmd /c x …`；纯 Windows exe 原样保留 | `mcp_os.go` `startHere`/`keepStart`；`carry.go` | `carry.rs::join`/`keep_start`/`start_here`/`unwrapped` | `TestServersLinuxIntoWindows`、`TestServersWindowsIntoLinux`、`TestServerPathInOtherHome` 镜像 + 解包/路径前缀交换子断言 |

## 5. 跨 OS command 转换 + 本机项保留：上游真实机制说明

上游（`internal/library/mcp_os.go`、`carry.go`）跨 OS 协同由两块组成，本模块按规则 1:1 移植：

1. **启动方式按目标 OS 改写（`startHere` / `unwrapped` / `homeHere`）**
   - `startOS` 从 `command`、`args`、`env` 值的路径/程序名判定写在哪个系统上（Windows 驱动器盘符、`%NAME%`、`cmd`/`powershell`/`*.exe/*.cmd/*.bat` 记 windows；`/home`、`/Users`、`/root` 记 unix）；macOS 与 Linux 同归 unix。
   - 目标机不是 Windows、而进来的启动方式是 Windows 写法时，在 Mac/Linux 上把 `cmd /c x …` 解包成内部命令 `x …`，并把 `x.cmd/.exe/.bat/.ps1` 后缀去掉（`unwrapped`）；解包后若内部命令已不再是 Windows 程序才替换，否则原样保留。
   - `homeHere` 把另一台机器 home 下的路径前缀（`/home/g`、`/Users/g`、`C:\Users\g`）替换成本机 home 前缀；`$HOME`/`%USERPROFILE%`/`~` 等变量由 `cmdvars` 按目标 OS 表示与展开（`home_var`/`home_of`/`expand_cmd`/`RefSyntax` 覆盖 Dollar/OpenCode `{env:NAME}`/Cursor `${env:NAME}`）。

2. **合并策略：本机已有同名服务器时保留本机命令（`keepStart` / `putServers`）**
   - 进来的 stdio 服务器若本机已有同名项，且本机启动方式不是 foreign、而进来的是 foreign 或两者写法不同但 `sameWritten`（解包后等价），则**本机命令/参数/环境变量保留**，进来的启动方式整体记进 `shared` 字段；不会用另一 OS 的命令顶替本机可运行的命令。
   - 新服务器（本机无同名）才走 `startHere` 改写后落库；纯 Windows exe 在本机无从启动时原样保留。
   - 这对应 acceptance 第 4 句「跨 OS 恢复后本机 MCP command 未被另一 OS 命令覆盖」：被覆盖的只是本机缺失的新条目，本机同名条目以本机启动方式为准。

## 6. 已在纯逻辑层达成 / 仍需宿主接线或外部条件

已达成（模块内纯 Rust、可移植）：
- 备份/恢复数据模型与 JSON 序列化对齐；`keysHere` 合并与降级；展示名/控制字符清洗；跨 OS 命令与路径变量转换；CLI 参数解析与文案；插件规划/跳过/失败映射；Usage 去重；SignIn 待重登推导；预览脱敏输出。

仍需宿主层接线或外部条件（本轨道未做，不夸大）：
- **未挂载主网关 / Tauri / HTTP / UI**：`restore_plan_preview` 是纯函数预览入口，尚未接真实文件读取、口令（`passphrase`）、加密解包（本轨道无 codec 依赖）与终端交互。
- **真实插件安装未接线**：`PluginInstaller` 是注入 trait；`NoopInstaller` 不装、`MockInstaller` 只返回指定失败，未执行真实 npm / 包管理器命令。
- **skills 文件夹搬运未实现**：上游 `TestSkillFolderBetweenSystems`、`TestSkillFolderInOtherHome` 属 skills 目录范畴，本轨道只覆盖 MCP 服务器（`servers`）搬运；`LibraryBundle` 为精简占位。
- **`homeHere` 跳过存在性检查**：上游 `homeHere` 会做 `os.Stat` 判断路径在本机是否存在；本模块为纯规则替换，未做文件系统存在性探测。
- **provider slug / 账号分组为精简版**：`AccountGroup`/`KeyAccount`/`LibraryBundle` 仅保留恢复规划需要的字段；provider 元数据校验为精简实现。
- **真实进程与终端**：未起子进程、未读 stdin 提示、未写真实配置文件；`SignInsLocked`、`AgentFiles` 落盘行为由宿主在接线时完成。

## 7. 与方案/台账措辞的真实差异

- 上游 `TargetOs` 内部把 macOS 与 Linux 都归 `"unix"`；模块枚举单列 `Linux` / `Darwin`，`is_unix()` 同时匹配两者，序列化 `as_str()` 均为 `"unix"`，与上游 `startOS` 语义一致。
- 上游 `Parts.KeepKeysHere` 结构体零值为 false，但 `restoreCmd` 入口显式置 `true`；本模块 `RestoreArgs::default()` 同样置 `true`，`Parts` 反序列化默认值为 false，与上游分层一致。
- `--plugins` 与 `--no-plugins` 同时出现时上游**不报错**，后出现者胜出（switch 顺序覆盖）；本模块按此实现，未做冲突报错。
- 上游 `r.PluginsSkipped` 在 `len>0` 时无论是否显式 `--no-plugins` 都打印点名；本模块保持该行为（`--no-plugins` 仍列出跳过清单）。
