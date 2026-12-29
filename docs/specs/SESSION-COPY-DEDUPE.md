# 会话复制幂等 / 判重 / 折叠 / 重复副本合并（issue #349）

> 状态：现行（2026-12-24）

## 背景与事故归因

issue #349 记录的膨胀事故：同一逻辑对话在单账号内被复制出最多 64 份物理目录，9 个账号各存一整套 4,322 条索引（实测 77.3 GiB / 697 万文件）。归因两条链路：

- **本工具制造重复**：切号确认框 / 会话抽屉**默认全选**；复制内核是「整目录物理副本 + 加法索引」，撞同 id 就换随机新 id 再整目录落一份，**没有内容判重与幂等**。
- **外部并集脚本放大**：用户本机 `board_chat_unify.py` 把这批新 id 副本按 id 并集物理补进其余 8 个账号（不是本仓库代码，不在本仓修复范围）。

即使没有外部脚本，「默认全选 + 加法换 id」的语义也会让会话数随每次切号翻倍（N → 2N → 4N）。本文约束本仓复制 / 列表 / 清理三条链路的现行语义。

## 两条复制内核（都要止血）

| 内核 | 实现 | 入口 |
|:--|:--|:--|
| 旧内核（VS Code 插件 / CodeBuddy IDE 复制命令） | `vscode_session::copy_conversations_in` | Tauri 命令 `copy_vscode_sessions` → `copyExtSessions` |
| linked 内核（切号编排 + IDE 复制共用） | `linked_vscode_session::copy_sessions_in_with` / `copy_one_conversation` | 切号 `switch_*_with_copy`；`codebuddy_ide_session.rs` 以 `linked_vscode_session` 别名复用 |

## P0-1 两个入口默认不勾选

- `src/components/switch-account/extension-session-copy.tsx`：列表加载后 `onChange([])`，**不再默认全选**。
- `src/components/sessions/ext-session-drawer.tsx`：加载后 `setPicked(空集)`，**不再默认全选**。
- 确认框 / 抽屉底部展示**去重汇总**：`将复制 N 条 · 来自 M 个去重对话 · 约 X 体积`。N = 选中逻辑对话的副本数汇总（`replicaCount` 之和），M = 勾选行数，体积 = `sizeBytes` 之和。复制是写操作，必须由用户显式勾选。

## P0-2 复制幂等 + 内容判重

判重决策收敛在共享函数 `vscode_session_link::decide_conversation_dedup`，两条内核各自按决策写盘：

| 决策 | 含义 | 写盘动作 |
|:--|:--|:--|
| `SkipExisting` | 目标已有**内容一致**的副本 | 跳过：不写目录、不加索引条目；报告计入 `skipped` |
| `InPlaceUpdate` | 目标同 id 但内容**落后**（目标摘要是源前缀） | 原地覆盖：保留目标既有 id，tmp → rename 清空既有目录后覆盖；报告计入 `updated` |
| `Diverged` | 两侧谁都不是谁的前缀（**分叉**） | 不自动复制；报告计入 `diverged`，交由同步预览由用户决定 |
| `Fallback` | 任一侧内容不可读 / 粗指纹认不出 | 退回旧的加法复制路径（不臆造） |

判据：

1. **粗筛**：`(workspaceHash, createdAt, title)` 同源指纹（与关联归并 #244 一致）；
2. **内容比对**：`read_session_content` 的归一化 line digest（消息 / 请求 id 已占位符归一，重映射后摘要仍可比）；
3. 前缀判等复用 `session_link::is_strict_ordered_extension`。

复制报告分类字段：`copied`（新增，`added` 计数同其长度）、`skipped`、`updated`、`diverged`、`errors`。

### 取舍与边界（如实记录）

- 落后场景当前采用**整目录原地覆盖**（保留目标 id），未复用 store 绑定的 `fast_forward` 增量追加——后者耦合 LinkGroup / 基线 / PairBase，复制路径上没有现成组上下文。分叉一律不自动复制。
- `KeepUnlessConflict` 撞同 id 的旧行为在「内容一致 / 落后 / 分叉」判出之前才进入；判不出内容时仍按旧加法路径回退，保持向后兼容。

## P0-3 列表按逻辑对话折叠

`vscode_session::list_sessions_in`（linked 内核与 `list_codebuddy_ide_sessions` 都委托到它）返回前按粗指纹 `(workspaceHash, createdAt, title)` 归并：

- 代表副本取 `updatedAt` 最近者；
- 组内副本体积汇总到 `sizeBytes`，副本数记到 `replicaCount`；
- 前端只对折叠后的一行（逻辑对话）勾选；
- 粗指纹认不出（缺 `createdAt`）的条目各自成组，避免把无关会话误并。

既有字段（`id / workspaceHash / title / updatedAt / type / hasHistory`）保持不变，`replicaCount` / `sizeBytes` 为新增可选字段，调用方向后兼容。

## P0-4 合并重复副本（后端入口）

`claim_existing_replicas_in` 只建组登记；`session_groups::merge_duplicate_replicas`（GroupAction `MergeDuplicates { cleanup }`，走既有 `session_groups_action` 通用分发，**无需新 Tauri 命令**）升级为合并：

1. **阶段一（关联表）**：按 `(组, uid, 档位)` 分桶 Active 成员，保留一个（`last_synced_at` 最新；同为空取 `member_id` 字典序最小），其余标 `MemberState::Duplicate`；
2. **阶段二（物理清理，`cleanup = true`）**：被标重复的副本先整目录备份到 `<store>/backups/duplicate-replicas/<utc>/<uid>/<workspaceHash>/<sessionId>/`，备份落地后删除历史目录，并从工作区 `index.json` 删条目（保留 `current` 有效性），凭备份可手动回滚。

- 愈合式写回 `session_link::heal_store_write`：读取时**跳过**一致性校验（历史膨胀产物本就可能带「同账号多条 Active」的非法态，普通读路径校验会拒收、无法自愈）；合并改动完成后再跑一次校验，只有修好的记录才落盘。
- 前端清理入口本期未挂（后端命令已可调用，配回归测试）；旧关联表状态 `Duplicate` 在组视图展示为 `duplicate`。

## P0-5 备份目录裁剪

`cache::prune_session_backup_dirs` 的根列表补齐 `codebuddy-ide-sessions`（此前只有 `sessions / sessions-unify / vscode-sessions`），IDE 复制备份不再无限堆积；`duplicate-replicas`（P0-4 合并重复副本时的整目录备份根，同 `<utc>` 戳分目录）同样纳入自动保留，避免清理合并后换一种方式无限堆积。

`cache` 的 `session_backups` 分类目标（扫描统计 + 手动清除）与裁剪根列表对齐：补齐 `codebuddy-ide-sessions` 与 `duplicate-replicas`（此前漏在类别清单外，用户手动清「会话复制备份」时清不到）。

## P0-6 WorkBuddy 关联预览 / 复制性能优化（#381）

- **预览会话行批量预加载**：`linked_workbuddy::PreviewRowIndex` 在遍历组前按 `workbuddy.db` 一次性批量 `SELECT ... WHERE id IN (...)` 读取 `title/custom_title/cwd/user_id/status/deleted_at`，去掉每组 5 次 `open_db`（178 组 890 次 → 每库 1 次）。
- **正文摘要进程内缓存**：`session_link::read_content_snapshot_digest_cached` 按 `(path, session_id) + size/mtime` 缓存 `full_digest + normalized`（不保留正文文本，**仅预览/判定可用**）；文件未变时二次预览不再读全文逐行解析；`normalize_jsonl` 改为 `serde::de::IgnoredAny` 做逐行 JSON 校验、无 sessionId 行免分配替换。
- **基线缓存**：`load_baseline` 按路径 + `size/mtime` 缓存解析结果，`save_baseline` 主动失效；预览反复读 500+ 基线文件不再重复解析。
- **预览凭据批量写入**：一次预览开始前统一 `prune_preview_tokens(KEEP - 本批组数)`，循环内走 `save_preview_token_unpruned`，避免每组扫目录裁剪。
- **已关联复制快路径**：`copy_one_session` 先判源正文存在 + 解析目标关联（`resolve_target` 复用整批 `store_cache`、会话行归属 `row_owner_cache`、目标正文摘要缓存），命中有效 `AlreadyLinked` 时不读源正文 / 不逐行解析；只有真正新建副本才清空 store 缓存重新加载并走完整复制事务。

## P1 遗留项（未落地，按需排期）

- **P1-6 关联优先替代物理复制**：复制时优先建关联（组 + 对称基线），只有目标确实要继续该对话（或用户显式要求离线可用）才 materialize 副本；后续更新走 `fast_forward` 追加，不再复制拷贝。`AlwaysNew`（VS Code 插件）接同一套判重 / 幂等策略。
- **P1-7 现有膨胀清理向导 / 诊断**：后端合并命令已具备清理能力，尚缺前端向导与「可释放空间估算」展示；本机 77.3 GiB 现场需经该向导收敛到单份。
- **P1-8 WorkBuddy 侧同款收敛**：复制前按 `originCid`（已有 #147）+ 内容摘要判重；`sessions` 表同 origin 多副本折叠展示 / 一键合并。
  已先行落地（2026-12-29，#375 部分）：`linked_workbuddy::insert_session_copy` 复制时把 `cwd` 统一为 `/` 分隔，并在目标账号下按 cwd 复用/补建 `spaces` + `space_folders`（`session::ensure_target_space`），`space_id` 改写为目标账号的 space，补不出时置 NULL；内容判重、空壳跳过、列表折叠与合并入口仍待做。

## 回归防线

- 两条内核各有幂等单测：重复复制内容一致的会话不新增条目 / 目录，第二次计入 `skipped`。
- 列表折叠单测：同逻辑对话的多副本折叠为一行，附带副本数与汇总体积。
- 合并副本单测：同账号两条 Active 副本 → 一条保留 Active、一条标 `Duplicate`；清理后历史目录已删、备份落地、工作区索引剩一条。
- 旧「加法 / 冲突换新 id」用例在内容判不出时仍保持旧行为，不破坏既有兼容路径。
