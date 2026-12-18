# 体检 / 预检 / 健康台账落地稿（A1 · A2 · B1 · B3 · B5 · F2）

> 状态：已落地（2026-12-17；2026-12-16 由 lane `ws-b-health` 先行落地后端，§9 的跨 lane 接线已随发布补齐）
> 上游方向：[`NEXT-DIRECTIONS-PHASE1-2026-12.md`](NEXT-DIRECTIONS-PHASE1-2026-12.md) 方向 A / B / F（总纲见 [`NEXT-DIRECTIONS-2026-12.md`](NEXT-DIRECTIONS-2026-12.md)）。
> 本文只记录本 lane 已落地与跨 lane 接线的口径；既有行为不变。

## 1. 范围

| 条目 | 本稿落点 | 状态 |
|:--|:--|:--|
| A1 `doctor` 体检 | `core::health_check` + Tauri 命令 / `GET /api/doctor` / CLI `doctor` | 后端落地，UI 卡片由 WS-D 接线 |
| A2 漂移侦测 + 显式失败 | `core::precondition` + `ErrorCode::UpstreamChanged`（`err.upstream.changed`） | 切号写前预检落地；refresh/checkin 预检为集成请求 |
| B1 三平台健康台账 | `credential_health` 事件加 `platform` / `scope`，新增 `timeline` 读取 | 后端落地；Trae/Qoder 调用点接线为集成请求 |
| B3 失效四态 | `error_code::FailureState` 四态 + 下一步文案 | 后端分类落地；前端 i18n 词条为集成请求 |
| B5 吊销前预警 | `credential_health::pending_alerts(minutes)` 只读聚合 | 后端落地；概览待办入口由 WS-D 接线 |
| F2 管理面鉴权 | `api_guard` 管理令牌 + 非回环强制 token + 白名单 | 后端落地 |

## 2. A1 · doctor 体检契约（跨版本冻结）

- 结构：
  - `CheckItem { id, scope, title, status, evidence, nextAction }`；
    `status ∈ ok | warn | fail | skip`。
  - `DoctorReport { generatedAt, app, items, summary }`；
    `summary { ok, warn, fail, skip, healthy }`。
- 函数：`health_check::build_doctor_report() -> DoctorReport`、
  `health_check::render_doctor_markdown(&DoctorReport) -> String`。
- 出口（三出口同源）：
  - Tauri 命令 `doctor_report`；
  - server `GET /api/doctor`；
  - CLI `buddy-switch doctor`（`--json` 输出机器可读报告，默认 Markdown）。
- 首批检查项：数据目录、账号库、WB 认证文件可读 / 可解析、WB 进程、
  网关端口区间（57890–57895，体检期不 bind）、近 24h 吊销、外部连通性（skip）。
- 红线：产出的 JSON 与 Markdown 都必须以 `backup::{CREDENTIAL_KEYS,
  contains_credential_key}` 校验 0 命中；命中即 fail-closed，不发出疑似凭据。
  体检为只读，不写任何用户数据。

## 3. A2 · 预检与错误码

- 错误码 wire 值：`err.upstream.changed`（`ErrorCode::UpstreamChanged`）。
- 证据参数：`expected`（期望）、`actual`（实际）、`clientVersion`（客户端版本，
  调用方已知时补）、`pathOrProcess`（路径或进程名）。
- 预检模块 `core::precondition`：
  - `missing_required_fields(account)`：必备字段 `uid` / `access_token` /
    `refresh_token` 缺失即判漂移；
  - `process_name_matches(expected_stems, actual)`：去后缀、大小写不敏感比对；
  - `check_switch_target(account)`：通过返回 `Ok(())`，失败返回带码 wire 字符串。
- 写入纪律：预检在关闭进程 / 写文件之前调用；**预检失败 0 写入**。
- 回归口径：伪造路径迁移 / 进程改名 / 字段缺失场景，预检 fail 且认证文件不落地。

## 4. B1 · 健康台账模型扩展

- `HealthEvent` 追加可选字段 `platform`、`scope`（`serde default`，旧记录缺省
  `None`，向前兼容）。
- 新增只读读取：`credential_health::timeline(product, region, accountId)`，
  返回按时刻升序的事件流（refreshOk / revoked / 归因 / 距刷新间隔），供账号抽屉
  时间线只读展示。
- 既有聚合 `summary` 口径不变；文件锁与损坏不覆盖行为沿用原实现。

## 5. B3 · 失效四态

- 枚举 `FailureState`：`local_expired | revoked | device_unavailable | transient`。
- `FailureState::classify(code, reason)`：判不准时回落 `local_expired`，不臆断吊销。
- 每态给下一步：`next_action_zh` / `next_action_en`。前端账号卡、网关错误信封、
  签到失败后续接同一套口径（词条接线在 WS-D / i18n 域文件）。

## 6. B5 · 吊销后预警

- `credential_health::pending_alerts(minutes)`：返回「刷新成功后 `minutes` 分钟内
  又被吊销」的账号清单（含产品 / 区域 / 归因 / 距刷新间隔 / 原因），只读。
- 阈值口径沿用台账 `RevocationInsight::within_hours`；不做任何治理动作。

## 7. F2 · 管理面鉴权

- 环境变量：`BUDDY_SWITCH_ADMIN_TOKEN`。
- 绑定非回环地址且未配置令牌 ⇒ 拒绝监听并给出明确指引（fail-closed）；
  桌面默认 `127.0.0.1` 行为不变。
- 中间件：配置令牌后，除只读白名单（`GET /api/doctor`、`GET /api/status`）外的
  `/api/*` 请求必须携带 `Authorization: Bearer <token>` 或 `X-Admin-Token: <token>`；
  未命中返回 `401 admin_unauthorized`。
- Host / Origin / Content-Type 校验沿用既有 `api_guard::judge`，未改动。

## 8. 红线与门禁

- 新自动开关默认关；写前备份；预检失败 0 写入。
- 任何产出文本 / 诊断 / 导出不得包含凭据键（`CREDENTIAL_KEYS` 0 命中）。
- 门禁：`cargo fmt --check`、`cargo test -p buddy-switch-core --lib`、
  `cargo check -p buddy-switch-server`、`cargo check -p src-tauri`、`npm run build`。

## 9. 跨 lane 接线清单（2026-12-16 登记，2026-12-17 已收口）

> 复核：A1 诊断卡 / 概览待办（`src/components/settings/doctor-report-card.tsx`、`src/lib/overview-pending.ts`）、B1 账号抽屉时间线（`src/lib/health-timeline.ts`）、B3 四态 i18n 词条、A2 `refresh.rs` / `checkin.rs` 写前预检均已接线并随 `v2026.12.171100` 发布；以下为当时登记的原始条目。

- A1 诊断卡 / 概览待办 UI 与原型断言：WS-D。
- B1 账号抽屉时间线 UI：WS-D；Trae / Qoder 刷新与网关 401 路径补写台账事件：
  刷新 / 网关调用方。
- B3 前端 i18n 词条（四态下一步）接入对应域文件。
- A2 在 `refresh.rs` / `checkin.rs` 写前补同一预检（本 lane 先在切号路径落地）。
