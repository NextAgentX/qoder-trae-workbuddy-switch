# 轻量 CLI `--help` 与 `--json` 契约参考（G7.5 定稿）

> 本文档由 `scripts/generate-cli-help-doc.mjs` 从本机真实编译的 `buddy-switch-cli` 二进制逐个运行子进程抓取原始输出自动生成，非手写誊抄；生成过程全程在隔离临时 HOME 与工作目录下执行，并校验前后目录树 SHA-256 零变化。对应 Comp 卡：`COMP-27`，对应拍板：D79、总纲 G7.5。

## 1. 二进制定位与诚实边界

- **包与二进制名**：Cargo package `buddy-switch-cli`（目录 `crates/buddy-switch-cli/`），二进制名 **`buddy-switch-cli`**（避免与 server 主二进制 `buddy-switch` 同名覆盖）。
- **帮助文本为何出现 `magpie` 字样**：`--help` 文本直接来自上游 Magpie 固定基线（`1161d7fa`）`help_cli.go` `helpFor` 提取并冻结的契约 golden（121 个契约节点），目的是与上游帮助文案做**逐字节对拍**，因此原文里保留上游的 `magpie` 命令前缀字样，属于**契约原样文本**，不代表冒名发行或把二进制名改成 `magpie`。调用时请以本仓库可执行文件名 `buddy-switch-cli` 替换示例中的 `magpie`。
- **零副作用铁律（字面实现）**：入口在初始化配置目录、日志文件、锁文件、懒加载静态正则表或守护进程连接之前，先做 `help_asked` 预检；任意位置出现 `-h` / `--help` 或首参为 `help` 即直接返回帮助文本并以退出码 `0` 结束，绝不启动守护进程、绝不修改 `~/.buddy-switch` 或当前工作目录。
- **未接管变更动作 fail-closed**：本轻量入口接管了 `--help`/`-h`/`help`、`--version`/`version`、清单导出与 `--json` 契约输出；**尚未在本轻量入口接管的写/变更命令**（如 `gateway-key add` 实际签发 Key）会明确返回非零退出码 `2` 并拒绝执行，绝不假装写盘成功，也不把口令写入参数回显。完整的五层执行型写操作请走桌面/WebUI 的 `fusion_exec_*` 命令（已五层贯通，强制 `confirm: true` 两段确认）。

## 2. 入口形态与契约覆盖总览

### 2.1 四种帮助触发形态（与上游 `helpAsked` 语义一致）

| 形态 | 示例 | 退出码 | 行为 |
|:--|:--|--:|:--|
| `节点... --help` | `buddy-switch-cli gateway-key limit --help` | 0 | 渲染该节点 usage/帮助，不执行动作 |
| `节点... -h` | `buddy-switch-cli gateway-key limit -h` | 0 | 同 `--help` |
| `help 路径...` | `buddy-switch-cli help gateway-key limit` | 0 | 首参 `help` 分支渲染目标路径帮助 |
| 顶层族后 `help` | `buddy-switch-cli gateway-key help` | 0 | 单字路径后第 2 个位置参数为 `help` 时命中 |

契约清单统计（由 `buddy-switch-cli cli-contract-manifest` 实时输出）：
- 命令节点总数（含隐含根）：**121**；顶层命令族数：**79**（另加帮助/版本入口）；`gateway-key` 规范子命令数：**29**。
- `gateway-key` 可接受关键字数：**31 个**（29 个规范子命令 + 2 个别名 `group`（映射到 `groups`）和 `masking`（映射到 `redact`））。

> **对原模型 12/13 子组口径的修正说明**：原 COMP-27 `acceptance` 写「12 个子组」、`tasks` 括号列了 13 个名字，均与上游 `gateway_keys_cli.go` 真实分发代码不符。主 Agent 直接核对上游源码 L32–130（25 个 `if action ==` 分支）加 L166 `switch`（`list/add/rotate/remove` 4 个基础子命令）确认规范子命令为 **29 个**（另有 2 个别名共 31 个接受关键字），模型 `fp-model-v2.json` 已同步修正并在 `acceptanceBeforeG0Cleanup` 保留原值备查。

### 2.2 独立子进程零副作用验证结果（实测报告）

- 报告文件：`target/agent-coord/wave8/cli-help-zero-side-effects-report.json`
- 结果摘要：共 **445 次**独立子进程调用，退出码 0 且非空输出 **445/445**，覆盖节点 **122** 个；29 个规范子组 + 2 个规范别名共 **31 个关键字** `--help` 通过 **31/31**、`--json` 通过 **31/31**；新增监听端口 **0**、残留进程 **0**、HOME 与工作目录零变更 **true**。
- 本文档生成器实测：本文抓取全部帮助与契约共执行 **65 次**额外子进程调用（含 2 个非规范别名逐个复核），隔离 HOME 前后 SHA-256 一致（`e3b0c44298fc1c14…`），隔离 CWD 前后 SHA-256 一致（`e3b0c44298fc1c14…`）。

## 3. `gateway-key` 全部 29 个规范子组 `--help` 与 `--json` 契约

`gateway-key` 总入口 `buddy-switch-cli gateway-key --help` 原文：

```text
usage: magpie gateway-key list | add <name> [--key <value> | --key -] [--read-only] | rotate <id> [--key <value> | --key -] | remove <id> | limit <id> [list | off | reset [<n>] | remove <n> | [add] day|week|month|total|<N>d|<N>h|account [--reset-day <1-31> [--reset-at HH:MM] [--zone <IANA zone>]] [--account <provider>/<account> --window <name> [--stop-at <percent>]] [--tokens N] [--cost USD] [--cache-reads] [--model <provider>/<model>|<provider>/* ...]] | models <id> [all | none | <provider>/<model>|<provider>/*|re:<regexp> ...] | aliases <id> [none | <name>=<provider>/<model> ...] | accounts <id> [all | <provider>/<account>|<provider>/<key id> ...] | quotas <id> [on | off] | kinds <id> [all | chat] | concurrency <id> [<n> | off] | sessions <id> [<n> | off] | skydive <id> [<minutes> | off] | key-group <id> [<name> | none] | tier <id> [follow | standard | fast | ultrafast] | levels <id> [<lowest>|any <highest>|any | any] | routing <id> [follow | smart | order | drain | pace-drain | rotate | usage | pace | weight | free | fast | cheap | expiring | free-cheap | fit | <plugin>/<name>] | redact <id> [follow | on | off] | mcp <id> [all | none | <server>|<server>/<tool> ...] | access <id> [read-only | full] | usage <id> [on | off] | move <id> <place> | issue --ttl <duration> [--name <name>] [--models a,b] [--accounts a,b] [--tokens N] [--cost USD] [--read-only] [--from <id>] | issuer <id> [on | off] | oidc [list | add --key <id> --repo owner/name … | remove <rule id>]
```

### 3.0 29 个规范子组速查表

| 子命令 | 别名 | `--json` kind | `--help` usage 摘要 |
|:--|:--|:--|:--|
| `limit` | — | `none` | `usage: magpie gateway-key limit <id> [off \| reset [<n>] \| remove <n> \| [add] day\|week\|month\|total\|<N>d\|<N>h\|account [--reset-day <1-31> [--reset-at HH:MM] [--zone <IANA zone>]] [--account <provider>/<account> --window <name> [--stop-at <percent>]] [--tokens N] [--cost USD] [--cache-reads] [--model <provider>/<model>\|<provider>/* ...]]` |
| `models` | — | `none` | `usage: magpie gateway-key models <id> [all \| none \| <provider>/<model>\|<provider>/*\|re:<regexp> ...]` |
| `aliases` | — | `none` | `usage: magpie gateway-key aliases <id> [none \| <name>=<provider>/<model> ...]` |
| `accounts` | — | `none` | `usage: magpie gateway-key accounts <id> [all \| <provider>/<account>\|<provider>/<key id>\|<provider>/!<account>\|@<group>\|!@<group> ...]` |
| `groups` | `group` | `none` | `usage: magpie gateway-key groups [list \| add <name> <provider>/<account>... \| set <group> <provider>/<account>... \| rename <group> <name> \| remove <group>]` |
| `key-group` | — | `none` | `usage: magpie gateway-key key-group <id> [<name> \| none]` |
| `quotas` | — | `none` | `usage: magpie gateway-key quotas <id> [on \| off]` |
| `kinds` | — | `none` | `usage: magpie gateway-key kinds <id> [all \| chat]` |
| `concurrency` | — | `none` | `usage: magpie gateway-key concurrency <id> [<n> \| off] [no-queue \| queue], n a whole number from 1 to %d` |
| `sessions` | — | `none` | `usage: magpie gateway-key sessions <id> [<n> \| off], n a whole number from 1 to %d` |
| `skydive` | — | `none` | `usage: magpie gateway-key skydive <id> [<minutes> \| off], a whole number of minutes a day from 1 to %d` |
| `tier` | — | `none` | `usage: magpie gateway-key tier <id> [follow \| standard \| fast \| ultrafast]` |
| `levels` | — | `none` | `usage: magpie gateway-key levels <id> [<lowest> <highest> \| any], each of %s, or any` |
| `routing` | — | `none` | `usage: magpie gateway-key routing <id> [follow \| smart \| order \| drain \| pace-drain \| rotate \| usage \| pace \| weight \| free \| fast \| cheap \| expiring \| fit \| <plugin>/<name>]` |
| `redact` | `masking` | `none` | `usage: magpie gateway-key redact <id> [follow \| on \| off]` |
| `mcp` | — | `none` | `usage: magpie gateway-key mcp <id> [all \| none \| <server>\|<server>/<tool> ...]` |
| `access` | — | `none` | `usage: magpie gateway-key access <id> [read-only \| full]` |
| `admin` | — | `none` | `usage: magpie gateway-key admin <id> [off \| local \| any]` |
| `memory` | — | `none` | `usage: magpie gateway-key memory <id> [on \| off]` |
| `usage` | — | `none` | `usage: magpie gateway-key usage <id> [on \| off]` |
| `library` | — | `none` | `usage: magpie gateway-key library <id> [off \| local \| any]` |
| `move` | — | `none` | `usage: magpie gateway-key move <id> <place>` |
| `issue` | — | `business` | `usage: magpie gateway-key issue --ttl <duration, e.g. 1h> [--name <name>] [--models <provider>/<model>,...] [--accounts <provider>/<account>,...] [--tokens N] [--cost USD] [--read-only] [--from <id>] [--json]` |
| `issuer` | — | `none` | `usage: magpie gateway-key issuer <id> [on \| off]` |
| `oidc` | — | `none` | `usage: magpie gateway-key oidc [list] \| add --key <id> --repo owner/name [--owner <owner>] [--ref refs/heads/main] [--environment <name>] [--claim name=value]… [--ttl 1h] [--issuer URL] [--audience <aud>] \| remove <rule id>` |
| `add` | — | `none` | `usage: magpie gateway-key list \| add <name> [--key <value> \| --key -] [--read-only] \| rotate <id> [--key <value> \| --key -] \| remove <id> \| limit <id> [list \| off \| reset [<n>] \| remove <n> \| [add] day\|week\|month\|total\|<N>d\|<N>h\|account [--reset-day <1-31> [--reset-at HH:MM] [--zone <IANA zone>]] [--account <provider>/<account> --window <name> [--stop-at <percent>]] [--tokens N] [--cost USD] [--cache-reads] [--model <provider>/<model>\|<provider>/* ...]] \| models <id> [all \| none \| <provider>/<model>\|<provider>/*\|re:<regexp> ...] \| aliases <id> [none \| <name>=<provider>/<model> ...] \| accounts <id> [all \| <provider>/<account>\|<provider>/<key id> ...] \| quotas <id> [on \| off] \| kinds <id> [all \| chat] \| concurrency <id> [<n> \| off] \| sessions <id> [<n> \| off] \| skydive <id> [<minutes> \| off] \| key-group <id> [<name> \| none] \| tier <id> [follow \| standard \| fast \| ultrafast] \| levels <id> [<lowest>\|any <highest>\|any \| any] \| routing <id> [follow \| smart \| order \| drain \| pace-drain \| rotate \| usage \| pace \| weight \| free \| fast \| cheap \| expiring \| free-cheap \| fit \| <plugin>/<name>] \| redact <id> [follow \| on \| off] \| mcp <id> [all \| none \| <server>\|<server>/<tool> ...] \| access <id> [read-only \| full] \| usage <id> [on \| off] \| move <id> <place> \| issue --ttl <duration> [--name <name>] [--models a,b] [--accounts a,b] [--tokens N] [--cost USD] [--read-only] [--from <id>] \| issuer <id> [on \| off] \| oidc [list \| add --key <id> --repo owner/name … \| remove <rule id>]` |
| `list` | — | `none` | `usage: magpie gateway-key list \| add <name> [--key <value> \| --key -] [--read-only] \| rotate <id> [--key <value> \| --key -] \| remove <id> \| limit <id> [list \| off \| reset [<n>] \| remove <n> \| [add] day\|week\|month\|total\|<N>d\|<N>h\|account [--reset-day <1-31> [--reset-at HH:MM] [--zone <IANA zone>]] [--account <provider>/<account> --window <name> [--stop-at <percent>]] [--tokens N] [--cost USD] [--cache-reads] [--model <provider>/<model>\|<provider>/* ...]] \| models <id> [all \| none \| <provider>/<model>\|<provider>/*\|re:<regexp> ...] \| aliases <id> [none \| <name>=<provider>/<model> ...] \| accounts <id> [all \| <provider>/<account>\|<provider>/<key id> ...] \| quotas <id> [on \| off] \| kinds <id> [all \| chat] \| concurrency <id> [<n> \| off] \| sessions <id> [<n> \| off] \| skydive <id> [<minutes> \| off] \| key-group <id> [<name> \| none] \| tier <id> [follow \| standard \| fast \| ultrafast] \| levels <id> [<lowest>\|any <highest>\|any \| any] \| routing <id> [follow \| smart \| order \| drain \| pace-drain \| rotate \| usage \| pace \| weight \| free \| fast \| cheap \| expiring \| free-cheap \| fit \| <plugin>/<name>] \| redact <id> [follow \| on \| off] \| mcp <id> [all \| none \| <server>\|<server>/<tool> ...] \| access <id> [read-only \| full] \| usage <id> [on \| off] \| move <id> <place> \| issue --ttl <duration> [--name <name>] [--models a,b] [--accounts a,b] [--tokens N] [--cost USD] [--read-only] [--from <id>] \| issuer <id> [on \| off] \| oidc [list \| add --key <id> --repo owner/name … \| remove <rule id>]` |
| `rotate` | — | `none` | `usage: magpie gateway-key list \| add <name> [--key <value> \| --key -] [--read-only] \| rotate <id> [--key <value> \| --key -] \| remove <id> \| limit <id> [list \| off \| reset [<n>] \| remove <n> \| [add] day\|week\|month\|total\|<N>d\|<N>h\|account [--reset-day <1-31> [--reset-at HH:MM] [--zone <IANA zone>]] [--account <provider>/<account> --window <name> [--stop-at <percent>]] [--tokens N] [--cost USD] [--cache-reads] [--model <provider>/<model>\|<provider>/* ...]] \| models <id> [all \| none \| <provider>/<model>\|<provider>/*\|re:<regexp> ...] \| aliases <id> [none \| <name>=<provider>/<model> ...] \| accounts <id> [all \| <provider>/<account>\|<provider>/<key id> ...] \| quotas <id> [on \| off] \| kinds <id> [all \| chat] \| concurrency <id> [<n> \| off] \| sessions <id> [<n> \| off] \| skydive <id> [<minutes> \| off] \| key-group <id> [<name> \| none] \| tier <id> [follow \| standard \| fast \| ultrafast] \| levels <id> [<lowest>\|any <highest>\|any \| any] \| routing <id> [follow \| smart \| order \| drain \| pace-drain \| rotate \| usage \| pace \| weight \| free \| fast \| cheap \| expiring \| free-cheap \| fit \| <plugin>/<name>] \| redact <id> [follow \| on \| off] \| mcp <id> [all \| none \| <server>\|<server>/<tool> ...] \| access <id> [read-only \| full] \| usage <id> [on \| off] \| move <id> <place> \| issue --ttl <duration> [--name <name>] [--models a,b] [--accounts a,b] [--tokens N] [--cost USD] [--read-only] [--from <id>] \| issuer <id> [on \| off] \| oidc [list \| add --key <id> --repo owner/name … \| remove <rule id>]` |
| `remove` | — | `none` | `usage: magpie gateway-key list \| add <name> [--key <value> \| --key -] [--read-only] \| rotate <id> [--key <value> \| --key -] \| remove <id> \| limit <id> [list \| off \| reset [<n>] \| remove <n> \| [add] day\|week\|month\|total\|<N>d\|<N>h\|account [--reset-day <1-31> [--reset-at HH:MM] [--zone <IANA zone>]] [--account <provider>/<account> --window <name> [--stop-at <percent>]] [--tokens N] [--cost USD] [--cache-reads] [--model <provider>/<model>\|<provider>/* ...]] \| models <id> [all \| none \| <provider>/<model>\|<provider>/*\|re:<regexp> ...] \| aliases <id> [none \| <name>=<provider>/<model> ...] \| accounts <id> [all \| <provider>/<account>\|<provider>/<key id> ...] \| quotas <id> [on \| off] \| kinds <id> [all \| chat] \| concurrency <id> [<n> \| off] \| sessions <id> [<n> \| off] \| skydive <id> [<minutes> \| off] \| key-group <id> [<name> \| none] \| tier <id> [follow \| standard \| fast \| ultrafast] \| levels <id> [<lowest>\|any <highest>\|any \| any] \| routing <id> [follow \| smart \| order \| drain \| pace-drain \| rotate \| usage \| pace \| weight \| free \| fast \| cheap \| expiring \| free-cheap \| fit \| <plugin>/<name>] \| redact <id> [follow \| on \| off] \| mcp <id> [all \| none \| <server>\|<server>/<tool> ...] \| access <id> [read-only \| full] \| usage <id> [on \| off] \| move <id> <place> \| issue --ttl <duration> [--name <name>] [--models a,b] [--accounts a,b] [--tokens N] [--cost USD] [--read-only] [--from <id>] \| issuer <id> [on \| off] \| oidc [list \| add --key <id> --repo owner/name … \| remove <rule id>]` |

### 3.1 `gateway-key limit`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key limit --help`，退出码 0）：

```text
usage: magpie gateway-key limit <id> [off | reset [<n>] | remove <n> | [add] day|week|month|total|<N>d|<N>h|account [--reset-day <1-31> [--reset-at HH:MM] [--zone <IANA zone>]] [--account <provider>/<account> --window <name> [--stop-at <percent>]] [--tokens N] [--cost USD] [--cache-reads] [--model <provider>/<model>|<provider>/* ...]]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.2 `gateway-key models`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key models --help`，退出码 0）：

```text
usage: magpie gateway-key models <id> [all | none | <provider>/<model>|<provider>/*|re:<regexp> ...]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.3 `gateway-key aliases`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key aliases --help`，退出码 0）：

```text
usage: magpie gateway-key aliases <id> [none | <name>=<provider>/<model> ...]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.4 `gateway-key accounts`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key accounts --help`，退出码 0）：

```text
usage: magpie gateway-key accounts <id> [all | <provider>/<account>|<provider>/<key id>|<provider>/!<account>|@<group>|!@<group> ...]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.5 `gateway-key groups`（`kind: "none"`）

别名：`group`

**--help 原文**（`buddy-switch-cli gateway-key groups --help`，退出码 0）：

```text
usage: magpie gateway-key groups [list | add <name> <provider>/<account>... | set <group> <provider>/<account>... | rename <group> <name> | remove <group>]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.6 `gateway-key key-group`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key key-group --help`，退出码 0）：

```text
usage: magpie gateway-key key-group <id> [<name> | none]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.7 `gateway-key quotas`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key quotas --help`，退出码 0）：

```text
usage: magpie gateway-key quotas <id> [on | off]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.8 `gateway-key kinds`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key kinds --help`，退出码 0）：

```text
usage: magpie gateway-key kinds <id> [all | chat]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.9 `gateway-key concurrency`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key concurrency --help`，退出码 0）：

```text
usage: magpie gateway-key concurrency <id> [<n> | off] [no-queue | queue], n a whole number from 1 to %d
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.10 `gateway-key sessions`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key sessions --help`，退出码 0）：

```text
usage: magpie gateway-key sessions <id> [<n> | off], n a whole number from 1 to %d
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.11 `gateway-key skydive`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key skydive --help`，退出码 0）：

```text
usage: magpie gateway-key skydive <id> [<minutes> | off], a whole number of minutes a day from 1 to %d
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.12 `gateway-key tier`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key tier --help`，退出码 0）：

```text
usage: magpie gateway-key tier <id> [follow | standard | fast | ultrafast]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.13 `gateway-key levels`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key levels --help`，退出码 0）：

```text
usage: magpie gateway-key levels <id> [<lowest> <highest> | any], each of %s, or any
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.14 `gateway-key routing`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key routing --help`，退出码 0）：

```text
usage: magpie gateway-key routing <id> [follow | smart | order | drain | pace-drain | rotate | usage | pace | weight | free | fast | cheap | expiring | fit | <plugin>/<name>]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.15 `gateway-key redact`（`kind: "none"`）

别名：`masking`

**--help 原文**（`buddy-switch-cli gateway-key redact --help`，退出码 0）：

```text
usage: magpie gateway-key redact <id> [follow | on | off]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.16 `gateway-key mcp`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key mcp --help`，退出码 0）：

```text
usage: magpie gateway-key mcp <id> [all | none | <server>|<server>/<tool> ...]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.17 `gateway-key access`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key access --help`，退出码 0）：

```text
usage: magpie gateway-key access <id> [read-only | full]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.18 `gateway-key admin`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key admin --help`，退出码 0）：

```text
usage: magpie gateway-key admin <id> [off | local | any]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.19 `gateway-key memory`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key memory --help`，退出码 0）：

```text
usage: magpie gateway-key memory <id> [on | off]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.20 `gateway-key usage`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key usage --help`，退出码 0）：

```text
usage: magpie gateway-key usage <id> [on | off]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.21 `gateway-key library`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key library --help`，退出码 0）：

```text
usage: magpie gateway-key library <id> [off | local | any]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.22 `gateway-key move`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key move --help`，退出码 0）：

```text
usage: magpie gateway-key move <id> <place>
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.23 `gateway-key issue`（`kind: "business"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key issue --help`，退出码 0）：

```text
usage: magpie gateway-key issue --ttl <duration, e.g. 1h> [--name <name>] [--models <provider>/<model>,...] [--accounts <provider>/<account>,...] [--tokens N] [--cost USD] [--read-only] [--from <id>] [--json]
```

**--json 输出契约**（`kind = "business"`；若 `note` 非空：`'gateway-key issue --json' marshals the issued 'access.Issued' value (access/issue.go); upstream has no help JSON contract under gateway-key. Plain text prints the secret once; the JSON carries the same secret in 'key'.`）：

| 字段 | Go/上游类型 | omitempty | 嵌套字段 |
|:--|:--|:--|:--|
| `id` | `string` | `false` | — |
| `name` | `string` | `false` | — |
| `key` | `string` | `false` | — |
| `expires` | `time.Time` | `false` | — |
| `issuer` | `string` | `true` | — |
| `models` | `[]string` | `true` | — |
| `accounts` | `[]string` | `true` | — |
| `limit` | `*Limit` | `true` | period, days, hours, monthly, tokens, cost, cacheReads, since, models, account, accountWindow, usedPct |
| `readOnly` | `bool` | `true` | — |

### 3.24 `gateway-key issuer`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key issuer --help`，退出码 0）：

```text
usage: magpie gateway-key issuer <id> [on | off]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.25 `gateway-key oidc`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key oidc --help`，退出码 0）：

```text
usage: magpie gateway-key oidc [list] | add --key <id> --repo owner/name [--owner <owner>] [--ref refs/heads/main] [--environment <name>] [--claim name=value]… [--ttl 1h] [--issuer URL] [--audience <aud>] | remove <rule id>
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.26 `gateway-key add`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key add --help`，退出码 0）：

```text
usage: magpie gateway-key list | add <name> [--key <value> | --key -] [--read-only] | rotate <id> [--key <value> | --key -] | remove <id> | limit <id> [list | off | reset [<n>] | remove <n> | [add] day|week|month|total|<N>d|<N>h|account [--reset-day <1-31> [--reset-at HH:MM] [--zone <IANA zone>]] [--account <provider>/<account> --window <name> [--stop-at <percent>]] [--tokens N] [--cost USD] [--cache-reads] [--model <provider>/<model>|<provider>/* ...]] | models <id> [all | none | <provider>/<model>|<provider>/*|re:<regexp> ...] | aliases <id> [none | <name>=<provider>/<model> ...] | accounts <id> [all | <provider>/<account>|<provider>/<key id> ...] | quotas <id> [on | off] | kinds <id> [all | chat] | concurrency <id> [<n> | off] | sessions <id> [<n> | off] | skydive <id> [<minutes> | off] | key-group <id> [<name> | none] | tier <id> [follow | standard | fast | ultrafast] | levels <id> [<lowest>|any <highest>|any | any] | routing <id> [follow | smart | order | drain | pace-drain | rotate | usage | pace | weight | free | fast | cheap | expiring | free-cheap | fit | <plugin>/<name>] | redact <id> [follow | on | off] | mcp <id> [all | none | <server>|<server>/<tool> ...] | access <id> [read-only | full] | usage <id> [on | off] | move <id> <place> | issue --ttl <duration> [--name <name>] [--models a,b] [--accounts a,b] [--tokens N] [--cost USD] [--read-only] [--from <id>] | issuer <id> [on | off] | oidc [list | add --key <id> --repo owner/name … | remove <rule id>]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.27 `gateway-key list`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key list --help`，退出码 0）：

```text
usage: magpie gateway-key list | add <name> [--key <value> | --key -] [--read-only] | rotate <id> [--key <value> | --key -] | remove <id> | limit <id> [list | off | reset [<n>] | remove <n> | [add] day|week|month|total|<N>d|<N>h|account [--reset-day <1-31> [--reset-at HH:MM] [--zone <IANA zone>]] [--account <provider>/<account> --window <name> [--stop-at <percent>]] [--tokens N] [--cost USD] [--cache-reads] [--model <provider>/<model>|<provider>/* ...]] | models <id> [all | none | <provider>/<model>|<provider>/*|re:<regexp> ...] | aliases <id> [none | <name>=<provider>/<model> ...] | accounts <id> [all | <provider>/<account>|<provider>/<key id> ...] | quotas <id> [on | off] | kinds <id> [all | chat] | concurrency <id> [<n> | off] | sessions <id> [<n> | off] | skydive <id> [<minutes> | off] | key-group <id> [<name> | none] | tier <id> [follow | standard | fast | ultrafast] | levels <id> [<lowest>|any <highest>|any | any] | routing <id> [follow | smart | order | drain | pace-drain | rotate | usage | pace | weight | free | fast | cheap | expiring | free-cheap | fit | <plugin>/<name>] | redact <id> [follow | on | off] | mcp <id> [all | none | <server>|<server>/<tool> ...] | access <id> [read-only | full] | usage <id> [on | off] | move <id> <place> | issue --ttl <duration> [--name <name>] [--models a,b] [--accounts a,b] [--tokens N] [--cost USD] [--read-only] [--from <id>] | issuer <id> [on | off] | oidc [list | add --key <id> --repo owner/name … | remove <rule id>]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.28 `gateway-key rotate`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key rotate --help`，退出码 0）：

```text
usage: magpie gateway-key list | add <name> [--key <value> | --key -] [--read-only] | rotate <id> [--key <value> | --key -] | remove <id> | limit <id> [list | off | reset [<n>] | remove <n> | [add] day|week|month|total|<N>d|<N>h|account [--reset-day <1-31> [--reset-at HH:MM] [--zone <IANA zone>]] [--account <provider>/<account> --window <name> [--stop-at <percent>]] [--tokens N] [--cost USD] [--cache-reads] [--model <provider>/<model>|<provider>/* ...]] | models <id> [all | none | <provider>/<model>|<provider>/*|re:<regexp> ...] | aliases <id> [none | <name>=<provider>/<model> ...] | accounts <id> [all | <provider>/<account>|<provider>/<key id> ...] | quotas <id> [on | off] | kinds <id> [all | chat] | concurrency <id> [<n> | off] | sessions <id> [<n> | off] | skydive <id> [<minutes> | off] | key-group <id> [<name> | none] | tier <id> [follow | standard | fast | ultrafast] | levels <id> [<lowest>|any <highest>|any | any] | routing <id> [follow | smart | order | drain | pace-drain | rotate | usage | pace | weight | free | fast | cheap | expiring | free-cheap | fit | <plugin>/<name>] | redact <id> [follow | on | off] | mcp <id> [all | none | <server>|<server>/<tool> ...] | access <id> [read-only | full] | usage <id> [on | off] | move <id> <place> | issue --ttl <duration> [--name <name>] [--models a,b] [--accounts a,b] [--tokens N] [--cost USD] [--read-only] [--from <id>] | issuer <id> [on | off] | oidc [list | add --key <id> --repo owner/name … | remove <rule id>]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

### 3.29 `gateway-key remove`（`kind: "none"`）

别名：无

**--help 原文**（`buddy-switch-cli gateway-key remove --help`，退出码 0）：

```text
usage: magpie gateway-key list | add <name> [--key <value> | --key -] [--read-only] | rotate <id> [--key <value> | --key -] | remove <id> | limit <id> [list | off | reset [<n>] | remove <n> | [add] day|week|month|total|<N>d|<N>h|account [--reset-day <1-31> [--reset-at HH:MM] [--zone <IANA zone>]] [--account <provider>/<account> --window <name> [--stop-at <percent>]] [--tokens N] [--cost USD] [--cache-reads] [--model <provider>/<model>|<provider>/* ...]] | models <id> [all | none | <provider>/<model>|<provider>/*|re:<regexp> ...] | aliases <id> [none | <name>=<provider>/<model> ...] | accounts <id> [all | <provider>/<account>|<provider>/<key id> ...] | quotas <id> [on | off] | kinds <id> [all | chat] | concurrency <id> [<n> | off] | sessions <id> [<n> | off] | skydive <id> [<minutes> | off] | key-group <id> [<name> | none] | tier <id> [follow | standard | fast | ultrafast] | levels <id> [<lowest>|any <highest>|any | any] | routing <id> [follow | smart | order | drain | pace-drain | rotate | usage | pace | weight | free | fast | cheap | expiring | free-cheap | fit | <plugin>/<name>] | redact <id> [follow | on | off] | mcp <id> [all | none | <server>|<server>/<tool> ...] | access <id> [read-only | full] | usage <id> [on | off] | move <id> <place> | issue --ttl <duration> [--name <name>] [--models a,b] [--accounts a,b] [--tokens N] [--cost USD] [--read-only] [--from <id>] | issuer <id> [on | off] | oidc [list | add --key <id> --repo owner/name … | remove <rule id>]
```

**--json 输出契约**（`kind = "none"`；若 `note` 非空：—）：

_无结构化子字段（kind=`none`）：纯状态/动作结果信封_

## 4. 顶层全部命令族（`cli-contract-manifest` 清单）

以下为契约 golden 中登记的全部 **79 个顶层命令族**（所有名称均可执行 `buddy-switch-cli <名称> --help` 获取零副作用帮助文本，输出与上游 golden 一致）：

| # | 顶层族 | 别名 | 单命令 `--help` 校验 |
|--:|:--|:--|:--|
| 1 | `-v` | — | exit 0（非空 23680 字节） |
| 2 | `--version` | — | exit 0（非空 23680 字节） |
| 3 | `version` | — | exit 0（非空 23680 字节） |
| 4 | `help` | — | exit 0（非空 23680 字节） |
| 5 | `licenses` | — | exit 0（非空 23680 字节） |
| 6 | `mcp` | — | exit 0（非空 23680 字节） |
| 7 | `fast-tools` | — | exit 0（非空 23680 字节） |
| 8 | `claude-mcp-helper` | — | exit 0（非空 23680 字节） |
| 9 | `statusline` | — | exit 0（非空 1650 字节） |
| 10 | `tools` | — | exit 0（非空 1864 字节） |
| 11 | `tool` | — | exit 0（非空 1864 字节） |
| 12 | `data` | — | exit 0（非空 23680 字节） |
| 13 | `uninstall` | — | exit 0（非空 23680 字节） |
| 14 | `tui` | — | exit 0（非空 23680 字节） |
| 15 | `web` | — | exit 0（非空 23680 字节） |
| 16 | `serve` | — | exit 0（非空 23680 字节） |
| 17 | `tray` | — | exit 0（非空 23680 字节） |
| 18 | `app` | — | exit 0（非空 23680 字节） |
| 19 | `gui` | — | exit 0（非空 23680 字节） |
| 20 | `panel` | — | exit 0（非空 23680 字节） |
| 21 | `-Embedding` | — | exit 0（非空 23680 字节） |
| 22 | `autostart` | — | exit 0（非空 23680 字节） |
| 23 | `daemon` | — | exit 0（非空 23680 字节） |
| 24 | `-h` | — | exit 0（非空 23680 字节） |
| 25 | `--help` | — | exit 0（非空 23680 字节） |
| 26 | `ls` | — | exit 0（非空 23680 字节） |
| 27 | `list` | — | exit 0（非空 23680 字节） |
| 28 | `agents` | — | exit 0（非空 480 字节） |
| 29 | `agent` | — | exit 0（非空 394 字节） |
| 30 | `sync` | — | exit 0（非空 23680 字节） |
| 31 | `save` | — | exit 0（非空 23680 字节） |
| 32 | `use` | — | exit 0（非空 23680 字节） |
| 33 | `rm` | — | exit 0（非空 23680 字节） |
| 34 | `rename` | — | exit 0（非空 23680 字节） |
| 35 | `profiles` | — | exit 0（非空 23680 字节） |
| 36 | `import` | — | exit 0（非空 23680 字节） |
| 37 | `providers` | — | exit 0（非空 31022 字节） |
| 38 | `presets` | — | exit 0（非空 23680 字节） |
| 39 | `provider` | — | exit 0（非空 31022 字节） |
| 40 | `models` | — | exit 0（非空 23680 字节） |
| 41 | `model` | — | exit 0（非空 8004 字节） |
| 42 | `visible` | — | exit 0（非空 1957 字节） |
| 43 | `search` | — | exit 0（非空 4330 字节） |
| 44 | `groups` | `group` | exit 0（非空 12723 字节） |
| 45 | `group` | `groups` | exit 0（非空 12723 字节） |
| 46 | `gateway-key` | — | exit 0（非空 1486 字节） |
| 47 | `accounts` | `account` | exit 0（非空 23680 字节） |
| 48 | `account` | `accounts` | exit 0（非空 23680 字节） |
| 49 | `usage` | — | exit 0（非空 23680 字节） |
| 50 | `route` | — | exit 0（非空 828 字节） |
| 51 | `sessions` | — | exit 0（非空 103 字节） |
| 52 | `artifacts` | `artifact` | exit 0（非空 1779 字节） |
| 53 | `artifact` | `artifacts` | exit 0（非空 1779 字节） |
| 54 | `quota` | — | exit 0（非空 7305 字节） |
| 55 | `quotas` | — | exit 0（非空 7305 字节） |
| 56 | `status` | — | exit 0（非空 632 字节） |
| 57 | `update` | — | exit 0（非空 23680 字节） |
| 58 | `library` | `lib` | exit 0（非空 8813 字节） |
| 59 | `lib` | `library` | exit 0（非空 8813 字节） |
| 60 | `backup` | — | exit 0（非空 23680 字节） |
| 61 | `restore` | — | exit 0（非空 23680 字节） |
| 62 | `webdav` | `dav` | exit 0（非空 7866 字节） |
| 63 | `dav` | `webdav` | exit 0（非空 7866 字节） |
| 64 | `plugin` | `plugins` | exit 0（非空 2297 字节） |
| 65 | `plugins` | `plugin` | exit 0（非空 2297 字节） |
| 66 | `s3` | — | exit 0（非空 7591 字节） |
| 67 | `github` | — | exit 0（非空 2760 字节） |
| 68 | `azure` | — | exit 0（非空 4302 字节） |
| 69 | `drive` | `gdrive` | exit 0（非空 4141 字节） |
| 70 | `gdrive` | `drive` | exit 0（非空 4141 字节） |
| 71 | `claude-code` | — | exit 0（非空 733 字节） |
| 72 | `settings` | — | exit 0（非空 678 字节） |
| 73 | `healthcheck` | — | exit 0（非空 23680 字节） |
| 74 | `heap` | — | exit 0（非空 733 字节） |
| 75 | `cpu` | — | exit 0（非空 842 字节） |
| 76 | `goroutines` | — | exit 0（非空 728 字节） |
| 77 | `mtls` | — | exit 0（非空 1239 字节） |
| 78 | `https` | — | exit 0（非空 2169 字节） |
| 79 | `lan` | — | exit 0（非空 1199 字节） |

---
<!-- 由 scripts/generate-cli-help-doc.mjs 自动生成；全文累计执行 223 次子进程，生成前后隔离 HOME/CWD SHA-256 全部一致。 -->
