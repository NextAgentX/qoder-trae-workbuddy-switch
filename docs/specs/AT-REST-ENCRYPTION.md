> 状态：已落地（2026-12-17；R5：WB / Trae / Qoder 账号库密封漏斗、Windows 凭据管理器 FFI、macOS `security` CLI 与 Linux `secret-tool` CLI 后端已接线；直连 refresh 闸门已接入，见 §3 / §7 第 7 条）
> **v15 增量（2026-12-22）**：上游账本 `upstream_accounts`（10 个接入客户端账号）纳入 at_rest 文件级密封——与 WB / Trae / Qoder 账号库同口径走 `seal_store_file` / `open_file_checked`；旧明文兼容可读、下次保存即密封；损坏 / 错误密钥显式报错，凭据降级 `None`，不 panic、不用空库覆盖写。

# 静态加密与加密备份（B4 / F4）

## 1. 范围与目标

| 项 | 交付内容 |
|:--|:--|
| B4 凭据静态加密 | 密码学原语（PBKDF2-HMAC-SHA256 + AES-256-GCM）、本机主密钥托管；快照 / 自动备份与 WB / Trae / Qoder 账号库（live + 回收站）、上游账本 `upstream_accounts`（10 个接入客户端账号）落盘密封 |
| F4 加密备份 | 换机导出 `.buddy-backup` 信封；导入两阶段（只读预览 → 事务导入）；迁移冻结标记；冻结后调度跳过；备份页加密面板 + 冻结横幅 UI |
| 不做 | 直连 refresh 冻结闸门（ws-b 权属）；Linux 无 `secret-tool` 时的其它 Secret Service 后端（回落文件兜底） |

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

- 主密钥 32B 随机，存于 `store_dir()/master.key`：
  - POSIX：`write_private_file` 落盘后收紧为 0600；
  - Windows：`tighten_windows_dacl(path)` 在新建落盘后与既有文件读取后各收紧一次（升级前偏宽权限一并纠正）。实现走 `icacls` 子进程退路：先取当前用户主体（`USERDOMAIN`/`USERNAME`），断开继承（`/inheritance:r`）并只授予当前用户完全控制（`/grant:r` + `<DOMAIN>\<USERNAME>:(F)`，**选项与权限值必须是两个独立 argv**；合并成单个 `/grant:r:<trustee>:(F)` 会被 icacls 判为非法参数，退出码 87）；主体取不到、`icacls` 非零退出时**保守报错**，不静默忽略。纯 FFI（`OpenProcessToken`/`GetTokenInformation`/`SetEntriesInAclW`/`SetNamedSecurityInfoW`）位未采用，留作后续加固；
- 主密钥文件损坏（长度 ≠ 32B）时**拒绝重建**：重建会让既有加密快照全部不可恢复，显式报 `CryptoBackupEncryptFailed`；
- `open_local` 遇到非 `BSWL` 信封按旧明文 JSON 原样返回（兼容期）。
- AAD = `magic + nonce + 主密钥版本标签`；版本标签由主密钥 SHA-256 首字节确定性派生
  （`master_key_version_tag`），把信封上下文绑定到当前主密钥版本；钥材不符时 AAD 与 GCM
  tag 双重校验失败。

## 3. 迁移冻结标记（F4）

- 标记文件：`store_dir()/migration_frozen.json`

```json
{ "frozenAt": "2026-12-16T08:00:00Z", "reason": "导出加密换机备份" }
```

- 写入时机：加密备份**导出成功后**（导出失败不写标记、不产生半成品文件；冻结标记写入失败时回滚刚落盘的密封备份，不留半成品，见 §4.1）；
- 统一判定入口：`crypto_at_rest::ensure_not_migration_frozen() -> Result<(), String>` —— 未冻结返回 `Ok(())`；冻结返回带 `crypto.migration.frozen` 码的 wire 错误（`AppError::to_wire` 格式，错误串内可检索错误码）。所有后台刷新 / 签到动作执行前统一走这个判定，不要各自读 `is_migration_frozen()`；
- 调度路径（已接线）：`scheduler::run_scheduled_task` 入口先调 `ensure_not_migration_frozen()`，冻结时返回
  `{ task, skipped: true, reason: "migration_frozen", frozenAt, error }`，不再执行刷新 / 签到；
- **直连 refresh 路径（2026-12-17 已接线）**：`refresh::refresh_account_token_for`、`refresh::ensure_fresh_token_for`、`refresh::run_keepalive_cycle_for` 入口均已调用 `ensure_not_migration_frozen()`（`refresh.rs:260 / 526 / 567`）；冻结时返回 `migration_frozen` 与 `crypto.migration.frozen` 错误，不触上游。服务端 / Tauri handler 走同一漏斗，无需重复加闸。
- 解除：`clear_migration_frozen()` 删除标记；新机迁移完成后或旧机恢复时调用；
- 损坏标记：不被当作冻结状态（`frozen=false`），`frozen_marker()` 带 `invalid=true` 供 UI 提示人工处置。

## 4. 后端接口清单

### 4.1 core（`buddy-switch-core`）

| 函数 | 说明 |
|:--|:--|
| `crypto_at_rest::encrypt_with_password(plaintext, password)` | 口令派生信封加密 |
| `crypto_at_rest::decrypt_with_password(data, password)` | 口令派生信封解密；失败显式报错 |
| `crypto_at_rest::seal_local(plaintext)` / `open_local(data)` | 本机主密钥密封 / 解开（兼容旧明文） |
| `crypto_at_rest::seal_file(path, plaintext)` / `open_file(path)` | 落盘文件原子密封（目录私有 + 0600/DACL）/ 读取解密封；旧明文原样放行 |
| `crypto_at_rest::open_file_checked(path)` | 受控读：`Ok(None)` = 缺失 / 空；`Ok(Some)` = 明文（旧明文或解密封装）；`Err` = 损坏 / 篡改 / 钥材不符，调用方不得在损坏库上覆盖写 |
| `crypto_at_rest::seal_store_file(path, plaintext)` | 密封写库漏斗：先备份待迁移明文（幂等）→ 原子密封写 → 目录私有权限；WB / Trae / Qoder / 上游账本同口径 |
| `upstream_accounts::list_enabled_credentials()` | 供自动调度遍历：返回 `(id, agent_id, access_token)`，仅未停用账号；账本读取失败降级为空列表 |
| `crypto_at_rest::rest_store_status(path)` | 静态加密只读检测：`{ exists, sealed, plaintext, invalid, bytes }` |
| `crypto_at_rest::load_or_create_master_key()` | 取主密钥；缺失生成落盘，损坏拒绝重建 |
| `crypto_at_rest::master_key_status()` | 主密钥来源与降级状态：`{ source, degraded, reason }` |
| CLI 钥匙串后端（`security` / `secret-tool`，内部接缝） | 可注入 `CommandRunner` 抽象；macOS `find-generic-password` / `add-generic-password -U` / `delete-generic-password`（服务名 `buddy-switch`、账号 `master-key`）；Linux `secret-tool lookup` / `store`（secret 走 stdin）/ `clear`；命令非 0 退出按条目缺失处理；5s 超时杀进程；主密钥以十六进制串落库，避免原始非 UTF-8 字节穿 argv / stdin |
| `crypto_at_rest::mark_migration_frozen(reason)` / `clear_migration_frozen()` / `frozen_marker()` | 冻结标记读写与状态 |
| `crypto_at_rest::ensure_not_migration_frozen()` | 冻结闸门判定；未放行 `Ok(())`，冻结返回 `crypto.migration.frozen` 错误串 |
| `backup::export_encrypted_backup(selection, password)` | 导出 `.buddy-backup`，成功后写冻结标记；标记失败回滚删除刚落盘的密封备份 |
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
| `CryptoBackupDecryptFailed` | `crypto.backup.decrypt_failed` | 口令错 / 密文篡改 / 信封格式损坏 / 版本不符；口令错与篡改不细分（见 §7.6） |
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
| 冻结闸门放行 / 拒绝 / 再放行 | `…::冻结闸门按状态放行或拒绝` | 未冻结放行；冻结错误串含 `crypto.migration.frozen`；解除后放行 |
| Windows 主密钥 DACL 仅授予当前用户（`#[cfg(windows)]`） | `…::主密钥文件权限仅授予当前用户` | 文件可读回；`icacls` 输出列出当前用户主体 |
| 主密钥文件兜底与降级状态可观测 | `…::主密钥文件兜底与降级状态可观测` | 强制文件兜底二次读取一致；`source=file`、`degraded=true` |
| 主密钥版本标签确定性且区分钥材 | `…::主密钥版本标签确定性且区分钥材` | 同钥材标签稳定；不同钥材标签不同 |
| WB 账号库密封落盘且磁盘无明文令牌 | `account::tests::账号库密封落盘且磁盘无明文令牌` | 落盘字节无 `access_token`/`refresh_token`/`sk-` 明文；回读令牌还原；旧明文可入 |
| Trae 账号库密封落盘且磁盘无明文令牌 | `trae/account::tests::trae_account_store_sealed_no_plaintext` | 落盘字节无 `jwt`/`refresh_token`/`sk-` 明文；回读还原；损坏受控读报错；旧明文可入 |
| Qoder 账号库密封落盘且磁盘无明文令牌 | `qoder/account::tests::qoder_account_store_sealed_no_plaintext` | 落盘字节无 `access_token`/`refresh_token`/`sk-` 明文；回读还原；损坏受控读报错；旧明文可入 |
| 上游账本密封往返且磁盘无明文 | `upstream_accounts::tests::sealed_store_roundtrip_has_no_plaintext_on_disk` | 密封后磁盘字节不含 token / refresh；回读为脱敏列表，内部可取凭据 |
| 上游账本旧明文可读、重存即密封 | `upstream_accounts::tests::legacy_plaintext_store_is_readable_then_resaved_sealed` | 旧明文直接回显；触发保存后磁盘无明文；已停用账号不返回凭据 |
| 上游账本损坏密封文件报错不 panic | `upstream_accounts::tests::corrupt_sealed_file_is_error_not_panic` | 显式报错；凭据降级 `None`；不 panic、不用空库覆盖写 |
| Windows 凭据管理器条目读写往返（`#[cfg(windows)]`） | `…::钥匙串凭据条目写入读回并清理` | 写入 → 读回一致 → 删除后读为 `None`；测试清理不污染主密钥 |
| CLI 十六进制编解码往返 | `…::cli_hex_encode_decode_roundtrip` | 编解码后钥材一致 |
| CLI 输出解析：空白裁剪 / 空输出 / 坏 hex | `…::cli_output_parsing_trims_whitespace_and_rejects_bad_hex` | 换行空白可解析；空 → `None`；非法 hex / 长度错 → `Err` |
| CLI 后端读取：缺失 → `None`，往返一致 | `…::cli_backend_load_missing_then_roundtrip` | 非 0 退出 → `None`；读回钥材一致；参数符合 `secret-tool lookup` |
| CLI 后端写入：失败上抛，secret 通道区分 | `…::cli_backend_save_failure_and_secret_channel` | 非 0 退出 `Err`；Linux secret 走 stdin 不进 argv，macOS 走 argv |
| CLI 后端写入成功与删除命令构造 | `…::cli_backend_save_success_and_clear_command` | 写入成功；`secret-tool clear` / `security delete-generic-password` 参数正确 |
| 加密备份往返 + 冻结 + 解除 | `backup::tests::encrypted_backup_roundtrip_and_freezes` | 导出可导入，冻结可解除 |
| 加密备份错误口令拒绝 | `backup::tests::encrypted_backup_wrong_password_rejected` | 预览失败 |
| 旧明文备份可读 | `backup::tests::legacy_plaintext_backup_still_readable` | 解包成功 |
| 密封快照 + 旧明文快照读取 | `backup::tests::sealed_snapshot_roundtrip_and_legacy_plaintext_read` | 密封可解，明文放行 |

## 7. 已知缺口与风险

1. **Trae / Qoder 账号库已密封**：两套库（live + 回收站）与 WB 同口径走 `seal_store_file` /
   `open_file_checked` 漏斗；读侧透明解密旧明文，写前备份幂等，损坏受控读报错不回落空库。
   分组 / 冷却 / 信用等元数据文件不含令牌，保持明文落盘。
2. **主密钥托管（三平台后端）**：Windows 走凭据管理器（`advapi32` 直接 FFI：`CredWriteW`/`CredReadW`/`CredDeleteW`，
   `#[cfg(windows)]`，通用凭据条目 `buddy-switch/master-key`，本机持久化）；macOS 走系统 `security`
   命令行（`find-generic-password` / `add-generic-password -U` / `delete-generic-password`，服务名
   `buddy-switch`、账号 `master-key`）；Linux 优先 `secret-tool`（libsecret），可执行缺失或失败时回落
   `master.key` 0600/DACL 文件兜底并在 `master_key_status()` 明示 `degraded=true`。接缝：`KeySource`
   枚举、`keyring_backend_load/save` 两端点、可注入 `CommandRunner`；后端不改动信封格式。主密钥以
   十六进制串传给 CLI，避免原始非 UTF-8 字节穿 argv / stdin；每次命令 5s 超时杀进程，避免挂死。
   环境变量 `BUDDY_SWITCH_KEY_STORE=file` 可强制文件兜底（headless / Docker / 排障）。**测试构建
   （`#[cfg(test)]`）默认恒走文件兜底**，并行 core 测试不写真实系统钥匙串；Windows 钥匙串往返用例
   直接调 `wincred::*` 并用 RAII 守卫保证 panic 路径也清理；CLI 后端用内存 fake runner 单测，不依赖
   真实 `security` / `secret-tool`。
3. **本机环境门禁**：`cargo test -p buddy-switch-core --lib` 依赖 dev-dependency
   `buddy-switch-vault` → `openssl-sys` 源码构建；本机 msys perl 无法完成该 Configure，
   单测在本机未全量跑通。已用 `cargo check -p buddy-switch-server -p buddy-switch-rust`、
   `npx tsc --noEmit`、`check:api`、`check:scope`、`check:proto`、`vitest` 验证；
   core 单测由验收侧在去除 vault dev-dep 的临时副本中实际运行（R5 复跑 2246 passed / 0 failed / 10 ignored，带/不带 `BUDDY_SWITCH_KEY_STORE=file` 两轮均绿）。
4. **备份页加密面板已接线**：`EncryptedBackupPanel` 含口令强度评估、导出二次确认、加密导入
   只读差异预览（复用 `BackupImportPreview`）、冻结横幅与二次确认解除；纯函数强度评估有
   vitest 覆盖（`backup-password-strength.test.ts`）。组件级渲染测试未引入（仓内无
   `@testing-library/react`，按既有 lib 纯函数测试风格补测）。
5. **PBKDF2 轮次**：当前 600,000 轮；后续若改参数必须升信封版本号，旧版本仍可解密。
6. **口令错 / 篡改不细分（F-3 评估结论）**：AES-256-GCM 认证失败时，攻击者不知道派生密钥，
   口令错与密文篡改在密码学上表现为同一次 tag 校验失败，密文本身不泄露是哪一种；强行区分
   需要额外通道（如口令强度试探、单独的篡改校验层），代价大于收益。当前策略：GCM 校验失败
   统一归类 `WrongPassword`；解析层已单独拦截格式损坏（`MalformedEnvelope`）与版本不符，
   错误码线上不变，仅细分 reason 的空间留待后续。
7. **直连 refresh 闸门已接线（2026-12-17）**：`ensure_not_migration_frozen()` 已接入 scheduler 与
   refresh 的三个入口（`refresh_account_token_for` / `ensure_fresh_token_for` /
   `run_keepalive_cycle_for`）；回归测试覆盖冻结态手动刷新被拒、解除后可刷新（`refresh.rs` 测试
   `frozen_blocks_refresh_with_crypto_migration_frozen_code`）。
8. **临时密钥缓冲清零（R3-4）**：本模块内临时派生密钥 / 主密钥副本在构造 AES cipher 后、
   `wincred` blob 堆 Vec、`master.key` 读入堆 Vec 均经 `zeroize`（volatile 写 0 + 栅栏）清零；
   移出函数的返回数组、cipher 内部密钥、`CredFree` 释放的 blob、salt/nonce/AAD/头部非秘密
   缓冲不在本层清零（原因见 `crypto_at_rest.rs` `zeroize` 文档注释）。
9. **上游账本文件级密封（v15）**：`upstream_accounts` 落盘从明文 JSON 原子写改为复用
   `seal_store_file` 密封、`open_file_checked` 读取；读到明文直接回显，下次保存即密封，磁盘上不留明文凭据。
   列表仍只回脱敏视图（`id / agentId / scope / name / note / enabled / createdAt / updatedAt / lastError`），
   凭据不下发、不进 Profile / 备份 / 诊断包。损坏 / 错误密钥：`load_store` 显式报错，`credentials()` 降级 `None`，
   不 panic、不用空库覆盖写。当前为**文件级**密封，未走字段级 `seal_local/open_local` 信封；若后续要求单字段可独立轮换，
   可在 `StoredAccount.credential / refresh_credential` 上叠加，列表脱敏口径不变。
