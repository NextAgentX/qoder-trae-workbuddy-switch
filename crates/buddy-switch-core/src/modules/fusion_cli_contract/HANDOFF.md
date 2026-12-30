# W5-E · `fusion_cli_contract` 交接说明（COMP-27 / MG-22-01 基础契约内核）

> 状态：现行 / 本层基础实现已完成并测试通过。
> 上游固定锚点（只读，commit `1161d7fa77716470b9113980abd2404f0cfa0b2b`）：
> `/home/user/Doubao/chats/38412532716016421/work/fusion-w5-upstream/magpie-1161d7fa77716470b9113980abd2404f0cfa0b2b`
> 本模块是**纯契约内核**：命令解析、`--help`/`-h`/`help` 判定、flags 校验、gateway-key 契约与零副作用沙箱审计。不执行真实网关动作，不替换宿主 CLI 入口。

## 1. 文件清单（staging 独占目录）

模块根：`/home/user/Doubao/chats/38412532716016421/work/wave5-drop/crates/buddy-switch-core/src/modules/fusion_cli_contract/`

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 模块声明与 pub 重导出；主仓挂载一行 `pub mod fusion_cli_contract;` |
| `contract.rs` | golden 内嵌结构、`Contract` 查询 API、纯 Rust canonical 序列化与 SHA-256 自检 |
| `help.rs` | 移植上游 `helpAsked` / `isFlag` / `passesWords` / `strayFlag` / `helpFor`(render_help) |
| `parser.rs` | `parse_command`：别名归 canonical、`--flag=value`、bool 裸旗、`--` 终止、未知旗标 `UnknownFlag` |
| `gateway_key.rs` | gateway-key 子组契约、`issue` 输入校验与业务 JSON 构造、子组名单查询 |
| `sandbox.rs` | 目录树 SHA-256、副作用计数 hook、全命令节点 help 零副作用遍历器与反例测试 |
| `data/cli_contract_golden.json` | 抽取脚本生成的全量命令树 golden（canonical JSON，内嵌 `manifestSha256`） |
| `scripts/extract_cli_contract.py` | 上游 Go 源码抽取脚本（仅 Python 标准库，无 `re`/`tempfile`，支持 `--check`） |

## 2. 公开 API 签名（从源码原样复制）

### 2.1 `contract.rs`
```rust
pub fn contract() -> &'static Contract;
pub fn verify_golden_self_hash() -> Result<String, String>;

impl Contract {
    pub fn golden(&self) -> &Golden;
    pub fn top_level_nodes(&self) -> &[TopNode];
    pub fn find_top_level(&self, token: &str) -> Option<&TopNode>;
    pub fn gateway_key_sub(&self, token: &str) -> Option<&GkSub>;
    pub fn gateway_key(&self) -> &GatewayKey;
    pub fn root_usage(&self) -> &str;
    pub fn global_flag_names(&self) -> Vec<&str>;
    pub fn passes_words(&self) -> &[String];
}
```

### 2.2 `help.rs`（移植 `internal/cli/help_cli.go`、`internal/cli/flags_cli.go`）
```rust
pub fn help_asked(args: &[String]) -> bool;
pub fn is_flag(s: &str) -> bool;
pub fn passes_words(args: &[String]) -> bool;
pub fn stray_flag(args: &[String]) -> Option<String>;
pub fn render_help(args: &[String]) -> Result<String, CliParseError>;
```

### 2.3 `parser.rs`
```rust
pub enum FlagValue { Bool(bool), Value(String) }
pub struct ParsedFlag { pub name: String, pub value: FlagValue }
pub struct ParsedInvocation { pub path: Vec<String>, pub flags: Vec<ParsedFlag>, pub positional: Vec<String> }
pub enum CliParseError {
    UnknownCommand { token: String, candidates: Vec<String> },
    UnknownFlag    { path: Vec<String>, token: String, candidates: Vec<String> },
    BadBoolValue   { flag: String, value: String },
    InvalidInvocation(String),
}
pub fn parse_command(args: &[String]) -> Result<ParsedInvocation, CliParseError>;
```

### 2.4 `gateway_key.rs`
```rust
pub const GATEWAY_KEY_EXPECTED_COUNT: u32 = 29;

pub struct IssueInput {
    pub name: String,
    pub ttl_secs: i64,
    pub models: Vec<String>,
    pub accounts: Vec<String>,
    pub tokens: i64,
    pub cost: f64,
    pub read_only: bool,
    pub issuer: String,
}

pub fn validate_issue_input(input: &IssueInput) -> Result<(), String>;
pub fn build_issue_json(input: &IssueInput, id: &str, secret: &str, expires_ms: i64) -> Result<Value, String>;
pub fn expected_subcommand_names() -> Vec<String>;
pub fn subcommand(token: &str) -> Option<&'static GkSub>;
```

### 2.5 `sandbox.rs`
```rust
pub fn sha256_hex(data: &[u8]) -> String;

pub struct SideEffectHooks {
    pub write_calls: u32,
    pub network_calls: u32,
    pub spawn_calls: u32,
    pub fn on_write(&mut self);
    pub fn on_network(&mut self);
    pub fn on_spawn(&mut self);
}

pub fn dir_tree_sha256(root: &Path) -> Result<String, String>;
pub fn all_command_paths() -> Vec<Vec<String>>;
pub struct SandboxOutcome { pub help_text: String, pub is_help: bool }
pub fn run_cli_in_sandbox(
    args: &[String], home: &Path, work: &Path,
    hooks: &mut SideEffectHooks,
    action: &dyn Fn(&[String], &Path, &Path, &mut SideEffectHooks) -> Result<String, String>,
) -> Result<SandboxOutcome, String>;

pub struct HelpAuditReport {
    pub nodes_visited: u32,
    pub help_shapes_per_node: u32,
    pub home_before: String, pub home_after: String,
    pub work_before: String, work_after: String,
    pub hooks: SideEffectHooks,
}
pub fn verify_help_zero_side_effects(home: &Path, work: &Path) -> Result<HelpAuditReport, String>;
pub fn all_node_names() -> BTreeSet<String>;
```

## 3. 上游忠实移植要点（以源码为准，附依据）

### 3.1 `helpAsked`（`internal/cli/help_cli.go:18`）
- 遍历**全部** args，任一等 `-h` / `--help` 即 `true`。
- `args.len() > 1 && args[1] == "help"` 也算 help；**help 位置参数只认下标 1**。
- 忠实保留上游行为：扫描**不会**在 `--` 处停止（上游源码循环里没有 `--` 分支）。

### 3.2 `strayFlag`（`internal/cli/flags_cli.go:100`）
- `args[0]` 以 `-` 开头、或 `passesWords(args)` 命中 → 放行（返回 `None`）。
- 从 `args[1..]` 扫描，遇 `--` 终止；token 按 `=` 切前半段比对 known flags；未知则返回**完整原始 token**。

### 3.3 `parse_command`
- 顶层命令与 gateway-key 子命令都按 golden 别名表归并到 canonical 名。
- 支持 `--flag=value`；裸旗视为 bool；`--` 之后全部归入位置参数。
- 未知 flag 返回 `CliParseError::UnknownFlag`（带候选名单），**不静默忽略**。
- `passesWords` 命令（`mcp`、`fast-tools`、`claude-mcp-helper`、`statusline`、`tool`、`tools`，以及上游特判的 `library/lib mcp add|here`、`provider models|refresh|fetch`）不做 stray 旗标审计。

### 3.4 `render_help`（移植 `helpFor`，`internal/cli/help_cli.go:34`）
- 命令自身有 usage 文案则输出该文案，否则回退整根 root usage；未知命令回退 root usage；输出 `TrimRight("\n")`。
- 与上游 `help_cli_test.go` 的 help 形态对拍：root help 词（`-h`/`--help`/`help`）、已知顶层命令、gateway-key 组合 usage、二级子命令 usage、未知命令回退、尾部换行裁剪、别名归 canonical 等均有对应测试。

## 4. `gateway-key` 子组真实数量与名单（重点：与模型 ACC 文字差异）

### 4.1 源码核实结果
- 上游分发表位于 `internal/cli/gateway_keys_cli.go`：`if action == "..."` 条件块 + 尾部 `switch action`。
- **canonical 子命令真实数量 = 29**（`gatewayKeySubcommandCount = 29`）。
- 另接受 **2 个别名**：`group → groups`、`masking → redact`；`acceptedKeywordCount = 31`（29 canonical + 2 别名）。

### 4.2 与模型 ACC 的差异（如实记录）
- 模型 ACC 文字写「gateway-key 共 **12** 个子组」。**该数字与上游源码不符**：源码分发的 canonical 子命令为 **29** 个。本层以源码为准，未按 12 凑数。

### 4.3 29 个 canonical 名称（golden 顺序）
`limit, models, aliases, accounts, groups, key-group, quotas, kinds, concurrency, sessions, skydive, tier, levels, routing, redact, mcp, access, admin, memory, usage, library, move, issue, issuer, oidc, add, list, rotate, remove`

别名：
- `groups` ← 别名 `group`
- `redact` ← 别名 `masking`

### 4.4 子组 flags 与 `--json` schema 来源
- 每个子组的 flags（名称、类型 `valueType`、默认值 `default`）从 handler 源码 `case "--flag":` 与被直接调用的 `parse*` 辅助函数（如 `parseKeyLimit`）提取；类型/默认值映射表来自 `internal/cli/gateway_keys_cli.go` 的 issue / oidc / limit 解析器，**未编造**。
- 上游 gateway-key 下**不存在** help JSON 契约。

## 5. `--json` 契约判定（先读源码再实现）

- **`gateway-key issue --json` 是业务输出 JSON**，不是 help JSON：处理器 marshal 的是 `access.Issued`（`internal/access/issue.go`）。其字段 schema 从 `Issued` struct JSON tag 构造，`limit` 内嵌 `Limit` struct（`internal/access/limit.go`），omitempty 规则照 struct tag。
  - `Issued` 字段：`id`(string)、`name`(string)、`key`(string)、`expires`(time.Time)、`issuer`(string, omitempty)、`models`([]string, omitempty)、`accounts`([]string, omitempty)、`limit`(*Limit, omitempty, nested)、`readOnly`(bool, omitempty)。
  - 明文一次打印密钥；JSON 在 `key` 字段携带同一密钥。
- **其余 28 个子组 `json.kind == "none"`**，无 `--json` 字段 schema。
- `build_issue_json` 的 `id` / `secret` / `expires_ms` 由调用方注入；内核**不访问存储、不生成密钥**。

## 6. 命令节点总数与 ≥60 对照

golden `summary`（`data/cli_contract_golden.json`）：

| 指标 | 数值 | 说明 |
|:--|:--|:--|
| `commandNodeCount` | **121** | 隐含 root(1) + 顶层家族(79) + gateway-key 子组(29) + gateway-key 嵌套动作子命令(12) |
| `topLevelFamilyCount` | **79** | 顶层分发家族 |
| `gatewayKeySubcommandCount` | **29** | 见 §4 |
| 沙箱遍历路径数 `all_command_paths()` | **120** | 121 减去隐含 root；覆盖全部顶层家族、gateway-key 子组及其嵌套动作子命令 |

- 任务阈值「遍历全部命令节点 ≥60 个」：实测遍历 **120** 个路径，达标（≥60）。
- 嵌套动作子命令来自 `limit`(`list, reset, off, remove, add`)、`groups`(`list, add, set, rename, remove`)、`oidc`(`remove, add`)。

## 7. 零副作用沙箱审计

- `dir_tree_sha256`：按相对路径（`/` 分隔，排序）+ 文件字节递归哈希；逃逸根目录的 symlink 被拒绝。
- `verify_help_zero_side_effects`：对每个命令节点跑 `--help`、`-h`（顶层家族另跑 `help`），断言：
  - home / work 目录树 SHA-256 前后逐字节一致；
  - `write_calls` / `network_calls` / `spawn_calls` 三者均为 0。
- **反例测试**（`counterexample_nonhelp_action_fires_write_hook`）：非 help 动作真实调用 `on_write()` 并向 work 写 `side-effect.txt`，断言 `write_calls == 1`、work 树哈希前后**不同**，证明计数 hook 与哈希检测不是摆设。

## 8. 测试与编译证据

### 8.1 抽取脚本 `--check`（纯 Python 标准库，无 `re`/`tempfile`）
- 命令：`python3 scripts/extract_cli_contract.py --check`
- 实跑输出：
  ```
  OK: /home/user/Doubao/chats/38412532716016421/work/wave5-drop/crates/buddy-switch-core/src/modules/fusion_cli_contract/data/cli_contract_golden.json
    commandNodeCount=121 topLevelFamilyCount=79 gatewayKeySubcommandCount=29
    sha256=f3d417d189a2378a3a99ed36e33e629c33ee617224df9bf11aeb66eb84a08db6
  ```
- **exit code = 0**。
- golden SHA-256 自检在 Rust 侧用纯 Rust（`sha2` + 自写 canonical 序列化）重算，不强依赖系统 Python，Windows 主仓可跑。

### 8.2 cargo 测试（加锁脚本，未裸跑 cargo）
- 测试命令：`bash /home/user/Doubao/chats/38412532716016421/work/w5-coord/cargo-locked.sh /home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w5-e w5-e test -- --test-threads=2`
- 测试日志（绝对路径）：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w5-e-20261230-113855-25227.log`
- 原文结果行：
  ```
  test result: ok. 96 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
  [cargo-locked] cargo exited with code 0 in 2s
  ```
- 真实测试数：**96 passed / 0 failed**（≥85 达标线）。
- 自有 staging `.rs` 文件：**0 warning**。日志中 3 条 `unused dependency`（`base64`/`hmac`/`urlencoding`）来自 harness manifest 默认依赖声明（`Cargo.toml`），不属于本模块 staging 源码 warning。

### 8.3 `check --lib`
- 命令：`bash /home/user/Doubao/chats/38412532716016421/work/w5-coord/cargo-locked.sh /home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w5-e w5-e check --lib`
- 日志：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w5-e-20261230-113909-25589.log`
- `[cargo-locked] cargo exited with code 0`，无 staging 源码 warning/error。

### 8.4 依赖白名单
- Rust 仅用 `serde` / `serde_json` / `sha2`（外加自写 hex）；未引入 `hex`/`tempfile`/`regex`/`tokio`/`reqwest`/`chrono`/`uuid` 等禁项。测试临时目录用 `std::env::temp_dir()` 自写清理，未用 `tempfile` crate。

## 9. 未完成边界（诚实声明，不夸大）

- **本层只做**：命令行解析、help/usage 判定、flags 与 gateway-key 契约校验、golden 一致性自检、零副作用遍历器与反例验证。
- **未做 / 未接**：
  - 未替换宿主 `src-tauri` CLI 入口二进制的真实分派；
  - 未接真实网关中继、账号/密钥存储、网络调用或 UI；
  - 不执行真实 gateway 动作（issue/rotate/remove 等）；issue 业务 JSON 的 `id`/`secret`/`expires` 由调用方注入，内核不生成密钥、不访问落盘；
  - 上游 agent 的表单/字段 help（`helpFor` 中 agent 分支）仅回退到对应 usage，未复刻 agent 字段渲染。
- 主仓挂载方式：在 `buddy-switch-core` 模块聚合处加一行 `pub mod fusion_cli_contract;` 即可；golden JSON 经 `include_str!` 内嵌，无外部文件依赖。

## 10. 覆盖编号

- 已完成并测试：**COMP-27**、**MG-22-01**（基础契约内核：命令树 golden、help/解析契约、gateway-key 子组契约、零副作用审计）。
- 尚未接主网关中继 / UI / 落盘副作用：见 §9。
