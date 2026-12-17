# 插件与平台清单贡献指南

> 配套 spec：`docs/specs/PLATFORM-PLUGIN-MANIFEST.md`。本指南面向「按声明式清单接入一个新平台 / 新插件」的贡献者。

## 1. 接入尺子（方向稿 G 及格线）

一个新平台 / 新插件应当只新增：

1. `plugins/<id>/manifest.json`（或 `platforms/<id>/manifest.json`）；
2. 一个适配器文件（登录 / 签到 / 额度 / 切号至少两项；证据不足时按「明确不可用原因」落地最小形态，见 §5）。

**不改** `registry.ts` 主体、不改动既有页面组件、不新增后端命令路由。PR diff 文件数 ≤ 2 是 E1 的验收尺子。

## 2. 清单字段速查

| 字段 | 必填 | 说明 |
|:--|:--:|:--|
| `id` | ✅ | 小写字母 / 数字 / 连字符，目录名与之一致 |
| `name` / `displayName` | ✅ | 展示名 |
| `kind` | ✅ | `export`（出口）/ `entry`（入口）/ `platform`（平台）/ `script`（脚本，仅闸门、执行面未开放，见 §5） |
| `level` | ✅ | `official` / `community` / `experimental` |
| `enabled` | ✅ | 出厂必须 `false`；启用是用户在设置里的显式决策 |
| `permissions` | ✅ | `readConfig` / `writeConfig` / `switchAccount` / `checkin`，逐项布尔 |
| `trust` | ✅ | 出厂 `trusted: false`；`sha256` 钉扎可空 |
| `endpoints` | — | 允许访问的端点白名单；空 = 不允许外联 |
| `compat` | ✅ | `versions` / `fingerprints` / `refreshWindow` |

## 3. 分级与准入门槛

- **experimental（实验）**：默认隐藏、不加载；用于先验证真实需求（如 `plugins/minimax-code` 占位）。
- **community（社区）**：通过准入门槛后由评审收录；仍需显式信任。
- **official（官方）**：随仓发布，经过完整回归。

准入门槛（方向稿 G）：① 有真实账号治理需求（签到 / 额度 / 切号 / 网关至少占二）；
② 上游接口可稳定观察；③ 合规风险可控（见 `docs/specs/RISK-CONTROLS-DESIGN.md` + 免责声明）。

## 4. 红线（提交前自查）

- 清单与适配器文本**不得**出现凭据键名 / 明文凭据；门禁 `check:platforms` 对凭据键集 0 命中。
- 新自动开关默认关；写操作先备份、预检失败 0 写入。
- 插件不得读写其他作用域的账号库；跨号池严格隔离。
- 未信任插件不执行；哈希钉扎不符拒绝；写权限未声明拒绝；每次裁决留审计记录。

## 5. 当前未开放的能力

- 脚本插件（subprocess / daemon）**实际执行面**：解释器约定、文件 / 网络隔离、限流待威胁模型拍板后开放，且仅出口方向。R5 已落地前置闸门（启用 / 信任 / 钉扎 / 种类 / 不联网五道拒绝路径 + 固定超时与输出截断上界 + `script_exec` 审计留痕），但没有调用方真正拉起进程（spec §5.3）。
- 官方插件目录市场、远程清单下载与签名分发：本阶段不做早期市场，插件只来自随仓内置与本机外部目录。

已落地（R2）：运行期插件启停 / 排序状态持久化（`~/.buddy-switch/plugin_state.json`）、
端点白名单运行期校验、审计台账持久化（`plugin_audit.jsonl`）、哈希钉扎不符拒绝。

已落地（R4 / R5）：设置页「插件管理」分区，WorkBuddy / Trae / Qoder 三平台同一视图。视图经
`list_plugins` 拉取内置 + 外部目录，逐条展示来源、分级、信任态、钉扎哈希（缩写展示）、
已声明权限与外联端点；启停走 `set_plugin_enabled`，排序走 `set_plugin_order`（上移 / 下移）。
`loadError`（状态文件损坏）与 `scanErrors`（外部清单解析失败）在分区顶部显式告警；未信任、
钉扎不符、权限未声明、端点未放行的条目按裁决语气标红提示，不会渲染成正常可加载插件。

证据不足时的最小形态：若上游接口 / 认证格式尚未在仓库内观察到，适配器可先声明四类动作
「不可用 + 原因」，出厂 `enabled=false`、默认隐藏；待证据齐备再按准入门槛补齐动作与端点。

## 6. 自检命令

```powershell
node scripts/check-platforms.cjs   # manifest / 插件清单自洽性
npm run build                      # 全量门禁 + 单测 + 构建
```
