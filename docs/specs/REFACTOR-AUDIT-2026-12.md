# 架构与能力缺口复核 · 实施总表（2026-12-18）

> 状态：实施中（2026-12-18）。本文是「GitHub 附录 G01–G16 再挖掘 + 架构重构/优化审计 + 对『明确不做』与 A3『看过即可』的复核」三条线的**唯一汇总与执行台账**；完成后在 §6 回填，不另开同义文档。
> 口径：除特别注明外，体量/提交/CI 数据均为 2026-12-18 本机工作树实测（`next_version` 分支，未提交改动见本会话早期文档修复），不是估计值。

## 0. 结论

1. **附录可再挖的口子很少**：G01–G16 的机制主体已被 A–G / WP-A～WP-I / Q1–Q12 / X1–X10 / H–M 吸收；真正未落点的缺口只有 9 条（§2.2），其中 P1 是**切号后「拉起存活确认 + 登录态生效确认」**——当前 `switch.rs` 在 `launch_workbuddy_for` 返回后即报成功，`process.rs` 的 Windows 分支 `spawn` 后即 `Ok(())`，与「不静默失败」的北极星直接冲突。
2. **架构的真问题是结构性重复与文档漂移，不是行数本身**：四套并行网关栈 + 多命令面（2026-12-27 实测：server 480 条 route / 前端 510 个 call / 527 个 invoke 名；本文旧口径「`server/api.rs` 341 条 route ↔ `src-tauri/commands.rs` 242 个命令」已过期，且两文件已拆为 `api/` 与 `commands/` 目录）、core 平台适配器巨石、40+ 散落 JSON 状态、前端四套账号页；而仍被 `docs/README.md` 索引的 UCP（2026-12-07 待拍板）核心前提（D-U1 Go sidecar、D-U2 单监听、D-U3 Config Arbiter、D-U5 SQLite 七表）均已被代码现实取代，继续按它规划会返工。
3. **执行策略**：先做零/低运行风险的文档止血、安全网与「直击不静默失败」的小切口（Wave 1，文件互不重叠，可多 Agent 并行）；结构性重构（网关骨架、命令面收敛、状态写入基座、前端账号域）按主题单独立项、逐 PR 迁移，不做大爆炸重写。
4. **复核后改判 3 项**（原在「明确不做」）：Windows 定向测试（先 nightly/手动 workflow）、大文件按域拆分（先让门禁支持多文件，再纯移动）、clippy 增量冻结（基线防新增，全量清零仍不做）。**复核 A3 后捞回 3 项**（不独立立项）：在途请求排空/中止、上游重定向限制（企业 CA 随后）、终端一键续会话入口。

## 1. 实测现状（2026-12-18）

| 模块 | 实测（含 tests） | 要点 |
|:--|:--|:--|
| `crates/buddy-switch-core` | 176 文件 / 193,994 行（src 159 / 189,438） | `linked_workbuddy.rs` 10,240、`session.rs` 8,031；内联测试约占 ~36% |
| `crates/buddy-switch-gateway` | 108 文件 / 91,196 行（src 89 / 84,056） | 四栈 State：`state.rs:614`、`trae/mod.rs:499`、`qoder/mod.rs:277`、`unified/state.rs:26`；`pool/mod.rs` 5,995 |
| `crates/buddy-switch-server` | 7 文件 / 12,507 行 | `api.rs` 10,743 行 / **341 条 `.route(`** / 386 async fn |
| `src-tauri` | 13 文件 / 11,758 行 | `commands.rs` 7,172 行 / **242 个 `#[tauri::command]`** |
| 前端 `src/` | 417 文件 / 121,384 行 | 原 `api.ts` 6,129、`types.ts` 3,413、`trae-types.ts` 1,406；2026-12-18 已按域拆为 `src/lib/{api,types,trae-types}/*.ts` + barrel（导出 498/235/66 不变）；四账号页合计 10,541 行；vitest 39 文件 / 254 用例（pages 零测试） |
| CI（`.github/workflows/pr-check.yml`） | 4 job | ubuntu：fmt + clippy（非阻断，约 280+ 历史提示）+ `cargo test --workspace --test-threads=1`；macOS：`check` core+gateway + **仅 core lib 测试**；Windows：**仅 `cargo check --workspace --all-targets`，不跑测试** |
| 平台条件编译 | Windows `cfg` 120 处、macOS 143 处 | crates + `src-tauri/src` |
| 提交热度 | 近 150 次提交中 36 次触及 5 个大文件；近 30 天 334 次提交 | `api.rs` 16、`commands.rs` 14、`api.ts` 12、`types.ts` 11、`relay.rs` 9 |

## 2. 决策总表

### 2.1 Wave 1 · 本次多 Agent 并行实施（文件所有权互不重叠）

| 工作流 | 内容 | 文件所有权 | 验收 |
|:--|:--|:--|:--|
| **WS-1 文档止血与台账同步** | UCP 加「前提已被后续实现部分取代」头注与 D-U1/D-U2/D-U3/D-U5 现状对照；`docs/README.md` 索引措辞；`P5-ARCH.md` / `PLAN.md` 过期状态与门禁数字；`UNIFIED-GATEWAY-ARCH.md` 标题；附录 B G05 漏映射备注；PHASE1 B2 补存活确认验收；WP-E 补在途排空 + 重定向上游限制 + 企业 CA 备注；X2 补终端续跑命令入口 | `docs/specs/UNIFIED-CONTROL-PLANE.md`、`P5-ARCH.md`、`PLAN.md`、`UNIFIED-GATEWAY-ARCH.md`、`NEXT-DIRECTIONS-*.md`、`docs/README.md`（保留本表已加的行） | 只改文档不改代码；无失效相对链接/锚点；过期数字有实测依据或改成不写死数字的表述 |
| **WS-2 切号后在位确认（P1）** | `switch_account_cross_with_sync` 在 `restart` 拉起后轮询确认：① 目标进程存活（复用 `process::is_workbuddy_running_for`）；② 回读认证文件 uid 与目标账号一致（目标无 uid 时只查进程）；超时或失败**不得返回 `ok:true`**，返回可读错误（区分未拉起 / 登录态未生效，附重试或切回提示与备份路径）；纯逻辑可单测 | `crates/buddy-switch-core/src/modules/switch.rs`（必要时 `process.rs`） | `cargo test -p buddy-switch-core --lib -- switch` 通过；新增失败路径单测；`cargo fmt --all -- --check` 不引入格式问题 |
| **WS-3 CI/门禁安全网** | 新增 Windows 定向测试 workflow（`schedule` + `workflow_dispatch`，非 PR 阻断：`core --lib` + `gateway --lib`，`--test-threads=1`）；修正 `pr-check.yml`「7 个契约检查」与 `check-scope-registry.cjs`「前端没有单测框架」两处过期注释 | `.github/workflows/pr-check.yml`（仅注释）、新建 `.github/workflows/rust-windows-tests.yml`、`scripts/check-scope-registry.cjs`（仅注释） | YAML 结构有效、权限最小；`node --check scripts/check-scope-registry.cjs` 通过；不改 `package.json` 与现有 job 行为 |
| **WS-4 网关上游重定向限制** | 网关上游 HTTP 客户端（WB 主 upstream、Trae、Qoder）设置自定义重定向策略：仅允许**同主机**跳转且最多 3 跳，跨主机重定向直接拒绝（防凭据/请求体被带到别的 host）；纯谓词 + 客户端接线 + 单测 | `crates/buddy-switch-gateway/src/state.rs`（仅 upstream 客户端 builder）、`trae/mod.rs`、`qoder/mod.rs`、`lib.rs`（mod 声明）、新 helper 文件 | `cargo test -p buddy-switch-gateway --lib -- upstream` 通过；`cargo fmt` 干净；不顺手改 `sync_price_catalog` / `external.rs` |
| **WS-5 api.ts 按域拆分试点** | 先让 `scripts/check-api-contract.cjs` 支持读取 `src/lib/api.ts` + `src/lib/api/*.ts`；再把 `api.ts` 按域纯移动到 `src/lib/api/*.ts`，`api.ts` 保留 barrel，导出符号集合不变 | `src/lib/api.ts`、新建 `src/lib/api/*.ts`、`scripts/check-api-contract.cjs` | 拆分前后 `npm run check:api` 均通过；`npm run build` 通过；无行为/签名变化，其他文件 import 路径不变 |

### 2.2 附录缺口（G01–G16 未落点 9 条）

| 来源 | 缺口 | 优先级 / 处置 |
|:--|:--|:--|
| G02 | 切号后拉起存活确认 + 登录态生效确认 | **P1 · WS-2** + PHASE1 B2 验收回写（WS-1） |
| G05+G02 | 上游 API Key 资产库（附录 A 点名、附录 B 漏映射） | **P2 · 先拍板**；本次仅在附录 B 回写备注（WS-1），不实现 |
| G02 | 批量切号串行化 + 随机抖动 + 403/429/连续 5xx 熔断 + 逐条结果 | P2 · 排期（B2 增量或 X7 动作白名单） |
| G03 | 网关客户端 Key 有效期 / 到期失效 + 提前提醒 | P2 · 排期（D3/C4 增量，复用 J 通知） |
| G13 | WP-B 敏感类型扩充（护照号 / IBAN / MAC / 公网 IP + 示例域名豁免）与可编辑别名映射 | P2 · 随 WP-B 规则库增量 |
| G02 | 签到「待核实」态（接口成功但未到账的延迟回查） | P2 · 排期（B3 / 签到可观测 + J） |
| G13 | word-guard 响应侧敏感词拦截 | P2 / 看过即可（WP-A 可选中间件，默认关） |
| G01 | Rectifier 式请求修复（签名不兼容剥离、图片自动回落） | P2 / 看过即可（`mw-think-tags` 扩展或 WP-C 规则） |

### 2.3 架构主题与顺序（后续波次）

| # | 主题 | 规模 | 说明 / 前置 |
|:--|:--|:--|:--|
| 1 | 四套并行网关栈公共骨架 + 双命令面收敛（**不合并端口**） | L | 先 trae → qoder → unified 逐栈迁移；命令面收敛为「core handler + 两个薄 transport」；端口与路由表不变 |
| 2 | core 平台适配器按能力拆子模块 + `client_fs` / `client_db` 端口 trait | M | 不是纯拆文件：拆路径/db/oauth/session 并收敛第三方访问；给 `ProductSpec` / manifest 影子双读设退出条件 |
| 3 | 状态写入基座：统一 `Store`（atomic_write + fsync/文件锁/版本）+ 跨文件事务 coordinator | M（迁移 L） | **不迁 SQLite 七表**；2026-12-18 已落最小基座 `core/modules/state_store.rs`，累计迁移 `app_prefs` / `notify` / `credential_health` / `identity` / `activity`（磁盘格式与公共 API 不变）；`cache.rs` 扫描排除 `.lock`，备份/诊断以回归测试固化不泄漏锁文件（二者为结构化分区，非裸扫根目录）；Unix 锁文件 0600 及回归测试已补（2026-12-18 加固：`O_NOFOLLOW` 拒 symlink、打开句柄 fchmod 0600 且失败 fail-closed，文档注明 advisory 边界；macOS 实跑待 CI）；跨文件事务 coordinator 与其余候选（`route_decision`/`update`/`proxy`/`memory` 适配度低或另属语义）待做；明确 vault（Trae SQLCipher 桥）与 `crypto_at_rest` 边界 |
| 4 | 前端 `useAccounts` / 统一账号卡片骨架；`api.ts` / `types.ts` 按域 barrel | M/L | `api.ts`→13 域、`types.ts`→9 域、`trae-types.ts`→4 域 barrel 已完成（2026-12-18）；四个账号页已抽 28 个纯函数 + 78 个 vitest 用例；`useAccounts` 初版已落（`src/lib/use-accounts.ts`）并接入 Qoder 页（2026-12-18），Trae 走 `useCachedResource`、WB 走 zustand、聚合页走聚合 hook，暂不接入；统一卡片骨架待做 |
| 5 | 门禁与测试：契约单源化（先双跑）、`check:scope` 迁 vitest、解除 `--test-threads=1` 的进程级 env 依赖、Windows/macOS lib 测试进 PR、clippy 增量冻结 | M/L | 契约脚本是重构阻力，先消除再大拆 |
| 6 | 能力接线：WP-A 中间件链（`set_chain` 生产零调用，需先补 core 桥接与至少一条内置中间件）；WP-E 在途请求排空/中止；企业 CA 自定义根证书；X2 终端续跑入口 | M | 均在 Wave 1 文档/小切口之后，不单独替代主题；2026-12-18 已落：企业 CA（WS-28）、X2 终端续跑（WS-26，当前因会话索引缺客户端字段按 fail-closed 隐藏入口）；WP-A / WP-E 排空中止仍待后续 |

### 2.4 明确不做 / 维持不做

- **不做 UCP 式大爆炸重写**：不写回 Go sidecar（仓内 0 个 `.go`）；不合并 57891/57894/57895 端口（被 `gateway/src/lib.rs` 与测试固化）；不一次性把自有 JSON 全量迁 SQLite 七表（SQLite 现仅只读第三方客户端库）。
- **不做无收益的纯拆文件**：`linked_workbuddy.rs` / `pool/mod.rs` 只切文件不抽 trait/端口/骨架不做。
- **不做「为拆而拆」的前端重写**：不重写 UI、不换状态库；`api.ts` 只做按域纯移动。
- **不做 clippy 全量清零转阻断 / Windows·macOS 全量测试大爆炸**：先基线防新增 + 定向 lib 测试，避免 CI 长期红被忽略。
- **以下维持看过即可/不做**：nexting 文件范围守护/手机审批/Agent 调度交接（属通用 Agent 编排）；跨站比价（K 已同步 models.dev 官方参考价）；语义缓存（明确不引入）；LLM 生成 session-title（已有零模型本地解析）；每日窗口预热、内置搜索/生成工具池、客户端一键安装/升级、S3/Azure/GitHub 同步；社区插件自动更新/任意脚本/下架撤回；多 URL 延迟加权、每频道独立代理、本地 `count_tokens`、动态 reasoning effort；G07/G08/G09/G10/G12/G16 无新增。

## 3. 复核改判记录（针对原「明确不做」）

| 原结论 | 复核证据 | 改判 |
|:--|:--|:--|
| 不做 Windows 定向测试 | 334 提交/30 天；Windows `cfg` 120 处，而 PR CI 在 Windows 上只 check 不跑测试 | **做**：WS-3 的 nightly/手动 workflow 先跑 core + gateway lib；稳定后再评估进 PR |
| 不做大文件拆分 | 近 150 次提交中 36 次触及 5 个大文件（`api.rs` 16、`commands.rs` 14、`api.ts` 12、`types.ts` 11、`relay.rs` 9） | **条件做**：先让 `check:api` 支持多文件，再纯移动 `api.ts`（WS-5）；`api.rs` / `commands.rs` 待命令面收敛主题一并处理 |
| 不做 clippy 转阻断 | clippy 非阻断、约 280+ 历史提示，全量清零成本高 | **做增量冻结**：记录基线只阻止新增；全量清零仍不做（后续波次） |

## 4. 复核 A3「看过即可」记录

| 原判 | 复核证据 | 改判 |
|:--|:--|:--|
| G04 在途请求中止：看过即可 | `gateway/src/lib.rs` 注释称客户端断开即 drop stream → abort 上游；但禁用 Key / 删或切账号时对在途请求无排空/中止 | **捞回**：写入 WP-E 验收（WS-1），不独立立项 |
| G02 企业 CA / Host 校验 / 重定向限制：看过即可 | gateway 客户端 reqwest 未显式设置 redirect policy（默认最多跟 10 跳）；企业 CA 需新增配置与界面 | **捞回**：本轮先落「重定向限制」（WS-4）；企业 CA 写入 WP-E 验收（WS-1），随后做 |
| G01 终端一键续会话：看过即可 | `SessionsPage.tsx` 只有会话副本台账；X2 已有「续跑/交接」但无复制终端恢复命令入口 | **捞回**：并入 X2 验收（WS-1）：复制 `claude --resume <id>` / `codex resume <id>`，不自动执行 |

其余 A3 项（nexting、比价、语义缓存、LLM 标题、预热/工具池/安装升级/S3、插件自动更新、长尾运维）维持看过即可/不做，理由见 §2.4。

## 5. 风险与验证口径

- 工作树已有本会话早期未提交的文档修复（NEXT-DIRECTIONS 文档集重排等）；**本会话不自动 commit**，并行时不得 `git add -A`、不得 `git checkout -- <file>`，只改各自名下文件。
- WS-2 与 WS-4 共享 `target/`（cargo 锁会串行化）；WS-5 独占 `npm run build`；各工作流以自身验证命令为准，不能运行的步骤须在报告中写明原因。
- 行为变更同步文档：WS-2 落地后由主 Agent 复核并回填 PHASE1 B2 状态；WS-4 落地后若需补 `GATEWAY-UPSTREAM-NETWORK.md` 说明，再单独同步。

## 6. 进度

| 工作流 | 状态 | 验证 | 备注 |
|:--|:--|:--|:--|
| WS-1 文档止血与台账同步 | 已完成（2026-12-18） | 9 份改动文档 231 个链接/锚点校验通过 | UCP 头注、README 索引、P5/PLAN/UNIFIED-GATEWAY-ARCH、附录 B G05、B2/WP-E/X2 验收均已回写 |
| WS-2 切号后在位确认 | 已完成（2026-12-18） | `cargo test -p buddy-switch-core --lib -- switch` 68 passed（switch::tests 16，含新增 10 失败/成功路径用例） | `switch.rs` 常量 12s / 300ms；失败返回 Err 附备份路径；不自动回滚认证文件 |
| WS-3 CI/门禁安全网 | 已完成（2026-12-18，已做 Windows 基线与语法验证） | `node --check` 通过；js-yaml 解析新 workflow 通过；本机 Windows 实测：core `2350 passed / 0 failed / 10 ignored`，gateway `1173 passed / 0 failed / 2 ignored` | 新增 `.github/workflows/rust-windows-tests.yml`（schedule + workflow_dispatch，非 PR 阻断）；首次真实 CI 运行需合并后在 Actions 确认冷编译耗时/缓存命中 |
| WS-4 网关上游重定向限制 | 已完成（2026-12-18） | `cargo test -p buddy-switch-gateway --lib -- upstream_http` 8 passed；`cargo check -p buddy-switch-gateway --all-targets` 通过 | 同主机 ≤3 跳；已同步 `GATEWAY-UPSTREAM-NETWORK.md` |
| WS-5 api.ts 按域拆分试点 | 已完成（2026-12-18，Wave 2 收尾） | `check:api` 计数不变（routes=366/call=356…）；`check:scope` 340 passed；`tsc --noEmit` 0 错；`npm run build` 全绿（39 文件 / 261 测试） | `check-scope-registry.cjs` 增加 `MULTI_FILE_SOURCES`/`readAggregatedSource()`；`api.ts`→13 域（498 导出==498）、`types.ts`→9 域（235==235）、`trae-types.ts`→4 域（66==66），均纯移动 + barrel；`loadTs("types.ts")` 实测可执行 `servedCount` |
| WS-7 Windows 测试基线 | 已完成（2026-12-18） | 见 WS-3 行的本机两条 lib 命令实测；修复 `model_probe::tests::ledger_merges_without_erasing_and_keeps_scopes_apart` 时间戳 flaky（+7/−4，仅测试代码） | 既有 ignored 均为显式 `#[ignore]`（core 10 / gateway 2）；unified workflow 未改；`probed_at_ms` 参与相等判定属既定口径（前端同源），已在 `LedgerFile::merge` 补注 |
| WS-8 状态写入基座 | 已完成（2026-12-18） | `cargo test -p buddy-switch-core --lib -- state_store` 11 passed；`-- notify` 7 passed；`-- app_prefs` 7 passed；`cargo check -p buddy-switch-core --all-targets` 0 warning | 新 `state_store.rs`：fail-closed 读取、原子写 + fsync、标准库 `File::lock` 文件锁、`update_json` 并发更新；迁移 `app_prefs` / `notify`（磁盘格式与公共 API 不变）。遗留：锁文件 `<state>.lock` 常驻，`backup`/`diagnostics` 的 `*` 扫描需忽略 `.lock`；跨文件 coordinator 未做 |
| WS-9 账号页纯函数 + vitest | 已完成（2026-12-18） | `npm run test:unit` 44 文件 / 339 测试全过；`npm run build` 全绿（check:scope 340 passed / 0 failed） | 四账号页抽 28 个纯函数（5 个 helper 模块）+ 5 个测试文件 78 用例；Trae 批量签到失败过滤因 `check-scope-registry.cjs` B4 源码正则门禁回退为内联并加注释 |
| WS-10 状态基座第二批 | 已完成（2026-12-18） | `cargo test -p buddy-switch-core --lib -- state_store` 12 passed；七模块合并过滤 224 tests（222 passed / 2 既有 ignored）；`cargo check -p buddy-switch-core --all-targets` 0 warning | 新增 `is_state_lock_file`；`cache.rs` 扫描排除 `.lock`；`backup`/`diagnostics` 加回归测试；迁移 `credential_health` / `identity` / `activity`。遗留：Unix 锁文件 0600、跨文件 coordinator |
| WS-11 账号卡片组件测试 | 已完成（2026-12-18） | 新增 3 文件 / 38 用例通过；`npm run test:unit` 47 文件 / 377 测试全过；`npm run build` 全绿 | 覆盖 Qoder/Trae/WB 三张账号卡的渲染/徽章/勾选/整卡点击守卫/程序位按钮/行内 CTA；零生产代码改动 |
| WS-12 卡片交互与 Popover 测试补全 | 已完成（2026-12-18） | 新增 4 文件 / 32 用例通过（`npx tsc --noEmit` 全仓 0 错误；组件回归 11 文件 / 82 用例全过） | 三卡「更多」Radix 菜单（Portal 断言、菜单项回调、冲突守卫）、WB/Trae 重启提示与 Qoder 临期徽章 Tooltip、三卡 Enter/Space 键盘守卫、`QoderPacksPopover` 11 状态用例；零生产代码改动。jsdom 限制：Qoder 徽章 hover 关闭无法稳定合成、无真实布局/动画/popper 定位 |
| WS-13 四账号页页面级测试 | 已完成（2026-12-18） | 新增 4 文件 / 26 用例通过；`npm run build`（含 test:unit）全绿 | 四页各覆盖加载/空态/列表/批量选择/错误态（Qoder 首屏失败态；Aggregate 用组头「全选本组」）；零生产代码改动。未覆盖：Qoder 列表内二次 reload 错误 Alert（无手动 reload 入口）、Aggregate 搜索/平铺/批量删除与签到弹窗/导出对话框 |
| WS-14 core 锁文件 Unix 权限 | 已完成（2026-12-18） | Windows：`cargo test -p buddy-switch-core --lib -- state_store` 12 passed、`cargo check --all-targets` 0 warning；WSL2 Ubuntu 同过滤测试 14 passed（含 2 个 unix 用例） | `OpenOptionsExt::mode(0o600)` + 已存在锁显式 `set_permissions(0o600)`；新增 unix 单测验证新锁 0600 与旧 0644 收敛 |
| WS-15 Qoder Tooltip 与二次 reload 错误态测试 | 已完成（2026-12-18） | Qoder 组件 4 文件 42 用例、Qoder 页面 7 用例全过；`npx tsc --noEmit` 0 错误 | Tooltip 增补 `data-side="top"` / class / Portal / `aria-describedby` 断言与 pointerdown/Escape 关闭；通过「删除账号成功 → 二次 `getQoderAccounts` 失败」触发列表内 destructive Alert 并验证「重新检测」恢复。仍不可在 jsdom 稳定覆盖：真实 hover 移出关闭（Radix grace-area 依赖布局）、popper 定位像素与动画 |
| WS-16 Aggregate 剩余交互测试 | 已完成（2026-12-18） | 新增 `aggregate-accounts-interactions.test.tsx` 11 用例；与既有 6 用例合计 17 passed；`tsc --noEmit` 0 错误 | 覆盖搜索/筛选与无结果态、分组/平铺切换与 localStorage 持久化、批量删除确认取消/确认（实际无批量签到确认 Dialog，按真实直接执行路径固化）、导出对话框单/多作用域与单账号入口。未覆盖：桌面 Tauri 保存框/reveal、`AggregateFilterPanel`、撤销 toast action、布局动画 |
| WS-17 core 锁文件风险硬化 | 已完成（2026-12-18） | Windows：state_store 12 passed、`cargo check --all-targets` 0 warning；WSL2：15 passed（3 个 unix 用例） | core 仅在 unix 目标加 `libc` 直接依赖（无新包版本）；锁打开加 `O_NOFOLLOW`，ELOOP 返回中文错误拒绝 symlink；改用已打开 File 句柄 fchmod 0600 且失败 fail-closed；文档注明 advisory flock 边界 |
| WS-18 Qoder hover 关闭 + 真实浏览器 E2E | 已完成（2026-12-18） | Qoder 菜单测试 10 用例通过；`npm run e2e:tooltip-hover` 真实 Chromium 10/10 PASS；`tsc --noEmit` 0 错误 | jsdom 通过 rect 打桩 + 原生 pointerleave + document pointermove 触发 Radix grace-area 关闭（并固化裸 pointerleave 不关闭语义）；新增 `scripts/e2e-tooltip-hover.mjs`（Vite 内存 harness + 自动探测本机 Playwright/Chromium/Edge，缺失时 exit 2 给中文指引），验证打开、移出关闭、上方定位与进入动画。CI 无 Playwright 时不跑该脚本；耦合 Radix grace-area 实现细节 |
| WS-19 Aggregate 剩余覆盖 | 已完成（2026-12-18） | 新增 3 文件 / 15 用例（桌面导出 5、筛选面板 8、撤销 toast 2）；Aggregate 五文件合计 32 passed；`tsc --noEmit` 0 错误 | 覆盖桌面 `save`/`exportAccountsToPath`/`revealItemInDir`/取消/多作用域/Trae 分派与 web 分支对照、筛选面板展开/勾选/应用/取消/搜索/空作用域、批量删除 toast 撤销成功与失败路径。仍仅 mock Tauri 契约未在真实 WebView 实跑；发现生产 `AggregateFilterPanel` 外层 button 内嵌 Radix Checkbox 导致 React 嵌套 button 警告 |
| WS-20 CI Unix 与权限错误映射 | 已完成（2026-12-18） | Windows state_store 12 passed、cargo check 0 warning；WSL2 16 passed（4 个 unix 用例）；YAML 解析校验通过 | 新增 `.github/workflows/rust-unix-tests.yml`（ubuntu-latest + macos-15，schedule + workflow_dispatch，对齐 Windows workflow；PR 的 Unix 覆盖由 pr-check 承担）；`lock_permission_error` 抽出并加 EPERM 映射单测，fail-closed 语义不变；文档补特殊 FS 取舍。macOS 本机未实跑，依赖 CI |
| WS-21 测试工具与文档收敛 | 已完成（2026-12-18） | 迁移两份菜单测试后 2 文件 / 14 用例通过；`tsc --noEmit` 0 错误 | 新增 `src/test/radix.ts`（`openRadixMenu`/`getRadixMenuItem`/`clickRadixMenuItem`/`waitForRadixMenuClosed`），WB/Trae 菜单测试迁移复用；`DEVELOPMENT.md` 增「前端测试约定」 |
| WS-22 筛选面板嵌套 button 修复与 Aggregate 补测 | 已完成（2026-12-18） | Aggregate 7 文件 53 用例全过（filter-panel 11、undo 3、newcomer 3、interactions 11、page 6、export-desktop 5、helpers 15）；`npx tsc --noEmit` 0 错误；`npm run check:scope` 340 passed / 0 failed | `aggregate-filter-panel.tsx` 外层 button 改 div 容器 + 真实 Checkbox 与独立 label button 兄弟节点，消除 React 嵌套 button 警告并加测试固化；补面板搜索作用域名命中/整组隐藏、新账号提示（加入筛选/忽略）、单账号删除撤销 UI 路径。同时修复页面层「忽略」集合被当前子集替换的 bug（改为并集）并补多次忽略用例 |
| WS-23 测试迁移共享 Radix helper | 已完成（2026-12-18） | 4 文件 31 用例全过（Qoder 菜单 10、Qoder 页面 7、WB 页面 7、Trae 页面 7）；`tsc --noEmit` 0 错误 | Qoder 菜单与 Qoder 页面测试本地 pointer 序列迁移到 `src/test/radix.ts`（未扩展 API）；WB/Trae 页面无菜单序列未改；键盘路径与 Tooltip grace-area 逻辑按约定保留 |
| WS-24 Tooltip E2E 进 CI 与桌面边界收口 | 已完成（2026-12-18） | 本地 E2E 10/10 PASS；YAML 解析校验通过；`DEVELOPMENT.md` 补手工验收清单 | 新增 `.github/workflows/web-tooltip-e2e.yml`（pull_request paths 8 条 + workflow_dispatch，node 22 + `npm ci` + 临时装 playwright/chromium，不挂 pr-summary）；`e2e-tooltip-hover.mjs` 补 Linux/macOS 浏览器探测（Windows 行为不变）。真实 Tauri 保存框/资源管理器定位仍只能桌面手工验收，清单已写入 `DEVELOPMENT.md`，不伪造 E2E 通过 |
| WS-25 `useAccounts` 统一取数初版 | 已完成（2026-12-18） | hook 8 用例、Qoder/Trae 页面 14 用例全过（3 文件 22）；全量 `vitest run` 61 文件 480 用例全过；`check:scope` 340/0；`npm run build` 全绿 | 新增 `src/lib/use-accounts.ts`（`data/error/loading/reload`，seq 竞态与卸载保护、`deps` 显式重取、`fallbackData` 首屏失败兜底），Qoder 页接入且零行为变化（骨架判据 `accounts===null` → `accountsLoading`）。Trae 因 `useCachedResource` 缓存/slow/patch 语义未接入，WB（zustand）与聚合页（聚合 hook）数据源不同不接入 |
| WS-26 X2 终端一键续会话（fail-closed） | 已完成并提交（2026-12-18） | `session-resume.test.ts` 48 用例；前端 `test:unit` 63 文件 / 538 用例全过；`npx tsc --noEmit` 0 错；`npm run build` 全绿 | 新增 `src/lib/session-resume.ts`（纯函数：client → `claude --resume <id>` / `codex resume <id>`，未知客户端返回空）、`src/components/sessions/session-resume-menu.tsx`，接入 `session-group-actions.tsx` / `session-replica-view.tsx`，zh/en 各补 7 词条；`src/pages/__tests__/sessions-resume.test.tsx`。**未点亮现网入口**：`SessionGroupClient` 仅 `workbuddy｜codebuddyIde｜vscodeExt`，无 Claude/Codex 字段；线索在 `crates/buddy-switch-gateway/src/session_headers.rs`（`x-claude-code-session-id` / Codex session id），需把网关观测的会话 + 客户端种类并入只读会话索引后才会显示 |
| WS-27 clippy 增量冻结 + Windows lib 进 PR | 已完成并提交（2026-12-18） | 脚本 WSL 实测基线 275=275，删 1 条后 exit 1 并打印超支明细；`--write-baseline` 可重写；`pr-check.yml` 10 个 job 经 YAML 解析校验；`npm run check:scope` 340/0 | 新增 `scripts/check-clippy-budget.cjs`、`scripts/clippy-baseline.json`（275 条 / 5 组），`package.json` 注册 `check:clippy-budget`；`pr-check.yml` 新增 `clippy-budget`（`RUSTFLAGS: ""` 覆盖 `-D warnings`，仅 crates/Cargo/脚本变更时跑）与 `rust-windows-lib`（Windows 跑 core lib，原 `rust-windows` 语义不动）；新 workflow 首次真实 CI 运行待 PR |
| WS-28 企业 CA 自定义上游根证书 | 已完成并提交（2026-12-18） | `upstream_tls` 7 个单测；`cargo test -p buddy-switch-gateway --lib` 1181 passed / 0 failed / 2 ignored；`cargo check -p buddy-switch-gateway --all-targets` 仅 1 条既有 dead_code warning；全仓无 `danger_accept_invalid_certs`；`check:scope` 340/0 | 新增 `crates/buddy-switch-gateway/src/upstream_tls.rs`（空/未配置零影响；缺文件/空文件/坏 PEM 带路径报错；单/多证书可解析）；`GatewayConfig` 新增 `upstream_ca_path`（serde snake_case + `upstreamCaPath` 别名，Default None）；接线 `state.rs` / `trae/mod.rs` / `qoder/mod.rs`（坏 CA 时同一 builder 去掉 CA 重试，保留 WS-4 重定向限制）；unified 回环明文无 TLS 不接线；`GATEWAY-UPSTREAM-NETWORK.md` 补企业 CA 一节。**遗留**：三个 `new()` 仍 infallible，CA 坏配置走 `last_error` + `eprintln` 不阻断启动，若要启动失败需改 `Result` |
| WS-29 文档过期数字清理 | 已完成并提交（2026-12-18） | 4 份文档 89+/81−；168 个相对链接 0 失效；`npm run build` 全绿 | 清理 `docs/README.md` / `P5-ARCH.md` / `PLAN.md` / `UNIFIED-GATEWAY-ARCH.md` 中旧计数（`routes 182`、`派生层 4+扩展层 4`、`112 条断言` 等）；`variant_for_program` 行号修正为 `client_settings.rs:292`。**保留 2 条口径未定**：`PLAN L1819` 备份覆盖率「4/4→5/5」与当前 9 个 `SCOPES` 差异（需定向 cargo 备份测试）；`PLAN L14` 注记仍写以 `npm run build` 输出为准，实际计数门禁是 `check:api` |
| WS-30 交互重设计原型 v3 重新设计 | 已完成并提交（2026-12-18） | `node docs/prototype/verify-interaction-redesign.cjs` 31 passed / 0 failed；`npm run check:proto -- redesign`；`npm run check:scope` 340/0；`npm run build` 全绿 | 重新设计 `docs/prototype/interaction-redesign-2026-12.html` 视觉壳层（控制室风格、三轴色标、分组导航线、磨砂顶栏、侧栏网关状态卡、focus ring、深浅主题与 28 类抽屉统一），并补齐 Wave 10 能力：X2 终端续跑菜单与 fail-closed、WS-28 企业 CA / 上游 TLS 配置抽屉与错误态、WS-4 重定向限制、WS-2 切号存活确认、顶栏「说明」抽屉；验收脚本 27→31 项；同步 `INTERACTION-REDESIGN-2026-12.md` / `docs/README.md` |