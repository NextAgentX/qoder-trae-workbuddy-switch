> 状态：实施中（B4 / F4 本 lane 交付密码学层、加密备份链路与冻结标记；既有账号库逐文件静态加密见「已知缺口」）

# 静态加密与加密备份（B4 / F4）

## 1. 范围与目标

| 项 | 交付内容 |
|:--|:--|
| B4 凭据静态加密 | 密码学原语（PBKDF2-HMAC-SHA256 + AES-256-GCM）、本机主密钥托管、快照 / 自动备份落盘密封 |
| F4 加密备份 | 换机导出 `.buddy-backup` 信封；导入两阶段（只读预览 → 事务导入）；迁移冻结标记；冻结后调度跳过 |
| 不做 | 既有 `~/.buddy-switch/**` 账号库逐文件改写为密文（见 §7 缺口）；系统钥匙串绑定（集成请求） |

红线：

- 任何产出 / 诊断 / 导出产物不得命中 `backup::{CREDENTIAL_KEYS, contains_credential_key}`；
- 解密失败（口令错 / 篡改 / 格式坏）必须显式报错，**不返回明文、不静默降级**；
- 新自动开关默认关；写前备份；预检失败 0 写入；
- 既有明文快照 / 备份必须仍可被恢复路径读入（向后兼容）。

## 2. 信封格式

### 2.1 导出信封（`.buddy-backup`，口令派生）

```text
magic(4) = b"BSWP" | version(1) | salt(16) | nonce(12) | cipher_len(4, LE) | ciphertext(cipher_len) | tag(16)
```

- 密钥派生：PBKDF2-HMAC-SHA256（口令，salt，600,000 轮）→ 32B AES-256-GCM 密钥；
- 加密：AES-256-GCM 认证加密；AAD = 头部前 33 字节（magic / version / salt / nonce），把派生参数与密文绑定；
- 字节传输：前端 / server 以 base64 文本承载二进制信封；`decrypt_backup_artifact` 检测到 `{` 开头按旧明文 JSON 处理；
- 版本不符、长度不符、魔数不符 → `CryptoBackupDecryptFailed`。

### 2.2 本机信封（快照 / 自动备份，主密钥直封）

```text
magic(4) = b"BSWL" | nonce(12) | cipher_len(4, LE) | ciphertext(cipher_len) | tag(16)
```

- 主密钥 32B 随机，存于 `store_dir()/master.key`（POSIX 0600；Windows 靠 `%USERPROFILE%` ACL）；
- 主密钥文件损坏（长度 ≠ 32B）时**拒绝重建**：重建会让既有加密快照全部不可恢复，显式报 `CryptoBackupEncryptFailed`；
- `open_local` 遇到非 `BSWL` 信封按旧明文 JSON 原样返回（兼容期）。

## 3. 迁移冻结标记（F4）

- 标记文件：`store_dir()/migration_frozen.json`

```json
{ "frozenAt": "2026-12-16T08:00:00Z", "reason": "导出加密换机备份" }
```

- 写入时机：加密备份**导出成功后**（导出失败不写标记、不产生半成品文件）；
- 调度跳过：`scheduler::run_scheduled_task` 入口先查 `crypto_at_rest::is_migration_frozen()`，冻结时返回
  `{ task, skipped: true, reason: "migration_frozen", frozenAt }`，不再执行刷新 / 签到；
- 解除：`clear_migration_frozen()` 删除标记；新机迁移完成后或旧机恢复时调用；
- 损坏标记：不被当作冻结状态（`frozen=false`），`frozen_marker()` 带 `invalid=true` 供 UI 提示人工处置。

## 4. 后端接口清单

### 4.1 core（`buddy-switch-core`）

| 函数 | 说明 |
|:--|:--|
| `crypto_at_rest::encrypt_with_password(plaintext, password)` | 口令派生信封加密 |
| `crypto_at_rest::decrypt_with_password(data, password)` | 口令派生信封解密；失败显式报错 |
| `crypto_at_rest::seal_local(plaintext)` / `open_local(data)` | 本机主密钥密封 / 解开（兼容旧明文） |
| `crypto_at_rest::load_or_create_master_key()` | 取主密钥；缺失生成落盘，损坏拒绝重建 |
| `crypto_at_rest::mark_migration_frozen(reason)` / `clear_migration_frozen()` / `frozen_marker()` | 冻结标记读写与状态 |
| `backup::export_encrypted_backup(selection, password)` | 导出 `.buddy-backup`，成功后写冻结标记 |
| `backup::preview_import_encrypted_backup(fileText, password, policy)` | 加密备份只读预览 |
| `backup::import_encrypted_backup(fileText, password, policy, selection, onlyScopes)` | 加密备份事务导入 |
| `backup::decrypt_backup_artifact(fileText, password)` | 解包（信封 / 旧明文兼容） |
| `backup::migration_frozen_status()` / `clear_migration_frozen()` | 冻结状态查询 / 解除 |
| `backup::snapshot_before_import()` / `backup::auto_backup()` | 落盘前改为本机密封；`restore_auto_backup` 解密封后导入 |

### 4.2 Tauri commands（`src-tauri/src/commands.rs` → `lib.rs` 注册）

`export_encrypted_backup` · `preview_import_encrypted_backup` · `import_encrypted_backup` ·
`migration_frozen_status` · `clear_migration_frozen`

### 4.3 server routes（`crates/buddy-switch-server/src/api.rs`）

| 方法 | 路径 |
|:--|:--|
| POST | `/api/backup/encrypted/export` |
| POST | `/api/backup/encrypted/import/preview` |
| POST | `/api/backup/encrypted/import` |
| GET | `/api/backup/frozen` |
| POST | `/api/backup/frozen/clear` |

### 4.4 前端 API（`src/lib/api.ts` / `src/lib/types.ts`）

`exportEncryptedBackup` · `previewImportEncryptedBackup` · `importEncryptedBackup` ·
`migrationFrozenStatus` · `clearMigrationFrozen`；类型 `EncryptedBackupArtifact` /
`MigrationFrozenStatus`；`AutoBackupEntry` 追加 `encrypted: boolean`。

## 5. 错误码

| ErrorCode | 线上码 | 触发场景 |
|:--|:--|:--|
| `CryptoBackupDecryptFailed` | `crypto.backup.decrypt_failed` | 口令错 / 密文篡改 / 信封格式损坏 / 版本不符 |
| `CryptoBackupEncryptFailed` | `crypto.backup.encrypt_failed` | 空口令、主密钥损坏、读写 IO 失败 |
| `CryptoMigrationFrozen` | `crypto.migration.frozen` | 冻结状态下后台刷新 / 签到被跳过（调度层透传） |

## 6. 测试矩阵

| 用例 | 位置 | 预期 |
|:--|:--|:--|
| 口令信封往返加解密一致 | `crypto_at_rest::tests::口令信封往返加解密一致` | 明文一致 |
| 错误口令解密失败 | `…::错误口令必须解密失败且不返回明文` | `WrongPassword`，不吐明文 |
| 密文篡改被拦截 | `…::密文篡改必须被拦截` | GCM 校验失败 |
| 空口令拒绝产生信封 | `…::空口令拒绝产生信封` | `EmptyPassword` |
| 损坏长度 / 魔数拦截 | `…::损坏长度与魔数被拦截` | `MalformedEnvelope` |
| 本机密封往返 + 旧明文兼容 | `…::本机密封往返且兼容旧明文` | 密封可解；旧明文原样返回 |
| 主密钥生成后二次读取一致 | `…::主密钥缺失时生成且二次读取一致` | 两次密钥相同 |
| 冻结标记写入 / 判定 / 解除闭环 | `…::冻结标记写入清除与判定闭环` | 状态翻转正确 |
| 损坏标记不被当作冻结 | `…::损坏的冻结标记不被当作冻结状态` | `invalid=true`，未冻结 |
| 加密备份往返 + 冻结 + 解除 | `backup::tests::encrypted_backup_roundtrip_and_freezes` | 导出可导入，冻结可解除 |
| 加密备份错误口令拒绝 | `backup::tests::encrypted_backup_wrong_password_rejected` | 预览失败 |
| 旧明文备份可读 | `backup::tests::legacy_plaintext_backup_still_readable` | 解包成功 |
| 密封快照 + 旧明文快照读取 | `backup::tests::sealed_snapshot_roundtrip_and_legacy_plaintext_read` | 密封可解，明文放行 |

## 7. 已知缺口与风险

1. **既有账号库逐文件静态加密未做**：当前账号库 `~/.buddy-switch/**` 仍按既有格式落盘；
   本 lane 只密封快照 / 自动备份与换机导出信封。账号库迁移（写前备份、密钥轮换、回滚）属后续步骤。
2. **主密钥托管为文件兜底**：系统钥匙串（Windows Credential Manager / macOS Keychain /
   Linux Secret Service）绑定尚未接入；`master.key` 0600 文件是当前降级方案。钥匙串抽象位已留
   （`load_or_create_master_key` 单点），接入时不改动信封格式。
3. **本机环境门禁**：`cargo test -p buddy-switch-core --lib` 依赖 dev-dependency
   `buddy-switch-vault` → `openssl-sys` 源码构建；本机 msys perl 无法完成该 Configure，
   单测在本机未全量跑通。已用 `cargo check --lib` / `--tests`、`cargo fmt --check`、
   `npx tsc --noEmit`、`check:api`、`check:scope`、`check:proto`、`vitest` 验证；
   core 单测由验收侧在去除 vault dev-dep 的临时副本中实际运行。
4. **前端页面未接线**：API 层（TS 函数 / 类型 / i18n / 演示态）已备，但备份页的加密导出面板、
   冻结横幅与解除按钮属 UI 后续工作；本 lane 不新增页面交互。
5. **PBKDF2 轮次**：当前 600,000 轮；后续若改参数必须升信封版本号，旧版本仍可解密。
