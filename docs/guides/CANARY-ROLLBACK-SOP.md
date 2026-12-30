# 双上游融合灰度发布与回滚 SOP（G7.6 定稿）

> 版本基准：2026-12-30 · 对应 `next_version` 双上游融合特性集；随版本变更同步更新（G7.6 验收附件）。

## 1. 目的与适用范围

本 SOP 规定双上游融合（CC Switch 配置/授权/会话能力 + Magpie 网关/策略/备份/Library 能力）在上线、灰度扩量与异常回滚时的**量化门禁、回滚触发红线与操作步骤**。
适用范围覆盖：路由与策略选择、四协议转换桥、入站/出站压缩、配置事务写盘、迁移与回滚、技能拉取与审批、加密备份/恢复、深链导入、8 语言前端面板与轻量 CLI。

## 2. 铁律（任何灰度阶段均不得违反）

1. **不抹除他人未提交成果**：任何发布/回滚动作都严禁 `git checkout --`、`git restore`、`git reset --hard`、`git clean -fd`。回滚代码只通过功能开关（feature flag）、反向提交（`git revert`，且只针对归属清晰的我方提交）或独立特性开关部署完成。
2. **配置导入防降级**：远端 `configUrl` 整包覆盖导入**始终拒绝**（D75）。灰度开关绝不放宽 `confirm: true` 两段确认、`WriteRootPolicy` 根包含校验与跨进程排他锁。
3. **凭据安全不回退明文**：回滚到旧版本二进制前，若新版本已写入加密静态信封格式（`crypto_at_rest` / `fusion_backup_sec` 密封），**不得**把密文强制按明文 JSON 回写；回滚只回退非凭据行为开关，凭据继续由支持该格式的版本读取。加密基线备份（`.buddy-backup`）在灰度开始前必须先做一次并成功完成恢复演练（见 G0.4）。
4. **Key 强制脱敏 fail-closed 不可关闭**：灰度期间若熔断脱敏 sidecar，仅暂停非必要外部中间件链保核心转发，绝不在脱敏不可用时降级为「裸发明文」。

## 3. 灰度阶段划分与晋级/保持/回退门槛

| 阶段 | 名称 | 流量/人群范围 | 最小观察窗口 | 晋级硬指标（全部满足才可进入下一阶段） |
|:--|:--|:--|:--|:--|
| S0 | 影子对比（Shadow） | 只读预览与旁路比对（0 真实写切换） | ≥ 24 小时 | 只读预览与旧路径语义差集已解释；13 策略对拍结果已披露；0 panic、0 新增未脱敏日志 |
| S1 | 内部 Canary | 1% 内部测试账号 / 显式 opt-in 组 | ≥ 24 小时 | 网关 5xx 增量 ≤ 0.5pp；SSE 首字节 P95 增幅 ≤ 20%；账本双计偏差严格 = 0；配置写 0 丢失 |
| S2 | 白名单扩量 | 10% 目标用户 | ≥ 24 小时 | 维持 S1 全部指标；Skill 扫描误杀/漏杀经人工抽检达标；跨引擎 UI 无新增破版 |
| S3 | 分片灰度 | 50% 按账号哈希分片 | ≥ 24 小时 | 200 路长流并发 P95 稳定；SQLite 账本写入无长时间 `database is locked`；启动恢复演练通过 |
| S4 | 全量（GA） | 100% 默认启用（保留紧急回退开关） | 持续观测 ≥ 7 天 | 关键指标无回退趋势；灰度开关仍保留一个完整版本周期再清理 |

**任一次晋级前必须逐项签字留档的自动指标**：
- 网关请求成功率增量、5xx 率、4xx 配置错误率、SSE 流中断率与首字节延迟 P50/P95/P99；
- 配置事务 `rolledBack` / `corruptQuarantined` 计数（非零必须逐条查原因）；
- 账本游标扫描与全量 SQL 汇总偏差（必须为 **0**）、导入幂等重复计数（必须为 **0**）；
- 权限与 CSRF/Host 拒绝日志抽样（确认拦截的是攻击流量而不是误杀正常同源用户）。

## 4. 回滚触发红线（满足任意一条立即执行回滚，不等观察窗口结束）

1. **数据正确性红线（一票否决）**：账本/用量出现双计（偏差 > 0）；配置事务把用户已更新的新 token/配置覆盖回旧值；迁移 Undo 未能恢复迁移前快照。
2. **安全红线（一票否决）**：管理面出现跨站 Origin/`Sec-Fetch-Site: cross-site` 写入成功（应 403 而未 403）；非回环 Host 穿透；`x-api-key`/`Authorization` 跨源重定向泄露；skillscan `Block` 级恶意技能被执行；凭据/口令明文出现在响应体或运行日志。
3. **可用性红线**：网关 5xx 率较基线上升 > 2 个百分点并持续 5 分钟；SSE 长流建立成功率 < 98% 持续 10 分钟；配置写入超时/锁等待 > 15s 频发（单分钟 ≥ 5 起）。
4. **资源红线**：网关进程 RSS 较启动基线持续增长 > 30% 且无回落（R-16 预警）；单条请求触发未受限大 JSON / `$ref` 展开 / 像素缓冲 OOM。

## 5. 回滚操作步骤（按顺序执行，每步验证后再下一步）

1. **冻结扩量与开启熔断开关**：在管理面/环境配置把融合新路径切回旧稳定路径（路由旧选择器、关闭未稳的新中间件链、保持核心协议转发可用），停止新的配置写放量（必要时短暂开启只读保护 `remote_readonly`）。
2. **先备份后动盘**：在执行任何文件级回退前，对当前配置目录按 `configBaselineV1` 策略生成新的 `.buddy-backup` 加密信封（PBKDF2-HMAC-SHA256 600k + AES-256-GCM），并验证非空与 `is_backup_envelope` 识别通过。
3. **恢复中断事务残留**：重启宿主前/启动时自动调用 `recover_config_io_on_startup`（Tauri `.setup` 与 server `serve` 均已接入）：回滚未提交事务、清理已提交残留并隔离损坏 manifest。检查返回 `ok == true` 且 `corruptQuarantined == 0`（若 > 0，按隔离区 manifest 人工介入，不强行删目录）。
4. **回退代码/开关**：优先通过配置功能开关回退；需回退二进制时用上一个已验证发布的安装包覆盖升级（保留数据目录），绝不用 `git checkout` 清理工作树。若为仓库分支治理回退，使用独立 `GIT_INDEX_FILE` + `git revert`（仅包含本融合归属提交）并写中文 Conventional Commit。
5. **回滚后冒烟验证**（全部通过才算完成）：
   - `GET /health`、`GET /healthz` 返回 200；
   - 账号读取与切换正常，切换前后 `accounts.json` 合法 JSON 且账号数一致；
   - 4 协议各发 1 次非流式 + 1 次 SSE 流式测试请求成功，费用/用量正确计入账本且不双计；
   - 关键安全负向抽查：`Host: evil.example` 返回 403 `host_not_allowed`、跨站 `Origin` 写接口返回 403 `cross_origin`、非 JSON `Content-Type` 写接口返回 415 `not_json`；
   - 重启一次宿主确认 `recover_config_io_on_startup` 再次执行为空跑（无新增异常回滚）。
6. **复盘与归档**：形成带日期的一次性复盘文档放入 `docs/history/`（首段加 `> 状态：只读历史`）并更新 `docs/README.md` 索引；关联 R-01～R-16 风险项复盘是否需更新 `docs/specs/DECISIONS.md`。

## 6. 已在本机实证的支撑证据（2026-12-30 Wave 8）

- 加密备份与跨进程恢复演练：`scripts/rehearse-config-backup.py`（84 个配置基线文件、600,000 迭代信封、独立新进程恢复 84/84 SHA-256 一致、4 项篡改/错口令负向全拒）；
- 配置事务生产接线与启动恢复：`config::save_switch_config` 走 `write_config_transactional_in_roots`（`.config-io-txn` journal 独立子目录 + `WriteRootPolicy` 根包含），Tauri `.setup` 与 server `serve` 均已接入 `recover_config_io_on_startup`；
- 性能基准脚本：100 万行 SQLite 账本压测 `scripts/g76-perf-bench.py`、FTS5 检索压测 `scripts/g76-fts5-1m-bench.py`、200 路 SSE 长流压测 `scripts/g76-sse-200-concurrency.mjs`（支持 `--target` 对真实运行网关发起压测）；
- 安全红队脚本：`scripts/g71-http-redteam.mjs`（对当前源码编译的 server 二进制实测）、`scripts/g71-iframe-xss-redteam.cjs`（Chromium + WebKit 双引擎 iframe/XSS 实测）。
