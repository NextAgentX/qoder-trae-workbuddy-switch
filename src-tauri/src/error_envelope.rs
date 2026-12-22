//! Tauri 命令侧的带码错误字符串（A4-06）。
//!
//! ## 兼容策略
//!
//! 大量 `#[tauri::command]` 仍返回 `Result<_, String>`，前端按字符串展示错误。
//! 本模块在**不改变返回类型**的前提下，把稳定码编码进字符串前缀：
//!
//! ```text
//! [export.path_outside_roots] 导出目录不在允许的根目录内…
//! ```
//!
//! - 旧前端直接把整串当用户可读消息展示：`[code] ` 前缀不破坏可读性（方括号码对用户无害）；
//! - 新前端可用 [`split_code`] 拆出 `code` 做差异化提示 / 重试 / 引导；
//! - 成功路径与 `Ok` 语义完全不变。
//!
//! 与 server 侧 `buddy-switch-server/src/error_envelope.rs` 的 JSON `code` 字段对应
//! （同一套稳定码词表），但 Tauri 通道保持 `String` 签名，不引入结构化错误枚举的大改。
//!
//! 稳定 code 词表（新增码请在本文件注释登记）：
//!
//! | code | 含义 |
//! |---|---|
//! | `export.path_outside_roots` | 导出目标目录越出允许根（server 通道；桌面通道走系统对话框不受限） |
//! | `export.bad_target` | 导出路径形态非法 |
//! | `backup.crypto_failed` | 加密备份加解密失败 |
//! | `provider.not_found` | 指定供应商不存在 |
//! | `provider.test_failed` | 供应商连通性测试失败 |
//! | `policy.get_failed` / `policy.save_failed` | v4 策略读取 / 保存失败 |
//! | `backup.export_failed` / `backup.preview_failed` / `backup.import_failed` | 备份导出 / 预览 / 导入失败 |
//! | `risk.get_failed` / `risk.save_failed` | 风控配置读取 / 保存失败 |
//! | `account.command_error` / `codebuddy.command_error` / `gateway.command_error` / `internal.command_error` / `policy.command_error` / `provider.command_error` / `session.command_error` / `trae.command_error` | 三.2 批量迁移的**域级兜底码**：由原裸 `Err("…")`/`Err(format!(…))` 机械包装而来，message 文本不变；精确领域码（如 `provider.test_failed`）后续按写失败路径增量细化 |
//!
//! 批量迁移脚本：`.tmp-review/migrate-tauri-errors.cjs`（平衡括号解析，可复跑）。
//! `Err(error)` 变量透传（多为 core/gateway 错误，部分已 `map_err(legacy_err)`）**不做机械批量包装**：
//! 命令层返回给前端的字符串错误统一走 [`ensure_coded`]（已带 `[code]` 前缀原样返回，
//! 否则补 `<域>.command_error`）；日志分支、SSE 流项、结构化 `error:{code,message}` 对象、
//! 聚合中间串不经过它。对已是 `[code] msg` 的串二次包装会产生 `[a][a]` 双重前缀，
//! 故 [`ensure_coded`] 先判前缀。第五轮逐点迁移清单见 `.tmp-review/fix5-B2.md`。
//!
//! 第六轮§6「刻意不包装点」清单（改这里前先读）：
//! - `commands/accounts.rs:874/877`：core 冻结 / 存储错误线格式为 `文本␟码␟params`
//!   （`buddy_switch_core::modules::error_code::AppError::to_wire`，`decode_wire` 从尾部解析），
//!   已带 `crypto.migration.frozen` 等码，**不是** `[code]` 前缀；再包 `ensure_coded` 会污染文案，禁止。
//! - `commands/mod.rs` 两处 `errors.push(format!())`：聚合中间串，最终由
//!   `format_hook_install_failure` → `legacy_err("internal.command_error", …)` 统一编码一次，
//!   push 时不逐段编码（防 `[x] [internal.command_error]` 双前缀）。
//! - 日志臂 / SSE 流项 / axum 已编码响应 / 结构化 `error:{code,message}` 对象 / 软空态 `Value`：
//!   非 `Result<_,String>` 裸返回，不经 `ensure_coded`。
//! - 第六轮已迁移 7 处 webview 字面量：`auth_webview.rs:152,264`（域 `auth`）、
//!   `external_login_webview.rs:214,268,278,286`（域 `external`）、`qoder_web.rs:96`（域 `qoder`）。

/// 生成带稳定码前缀的错误字符串：`format!("[{code}] {message}")`。
///
/// 用于 `Result<_, String>` 命令的 `Err(...)` 分支；旧前端无需改动即可继续展示。
pub fn legacy_err(code: &'static str, message: impl Into<String>) -> String {
    format!("[{code}] {}", message.into())
}

/// 与 [`legacy_err`] 同义的语义化别名，供新命令 / 新代码使用。
#[allow(dead_code)] // 语义化别名，供后续命令 / 前端约定使用；当前批量迁移统一走 legacy_err
pub fn coded(code: &'static str, message: impl Into<String>) -> String {
    legacy_err(code, message)
}

/// 从错误字符串中拆出可选的稳定码前缀。
///
/// 仅识别形如 `[code] message` 的前缀（`code` 为非空、不含 `]` 的 ASCII 标识）；
/// 无前缀时返回 `(None, 原串)`。`message` 去掉前缀与一个分隔空格。
#[allow(dead_code)] // 供新前端 / 后续命令做差异化错误处理；当前由单元测试覆盖
pub fn split_code(msg: &str) -> (Option<&str>, &str) {
    let trimmed = msg.trim_start();
    let Some(rest) = trimmed.strip_prefix('[') else {
        return (None, msg);
    };
    let Some(end) = rest.find(']') else {
        return (None, msg);
    };
    let code = &rest[..end];
    if code.is_empty() || code.contains(char::is_whitespace) {
        return (None, msg);
    }
    let message = rest[end + 1..].trim_start();
    (Some(code), message)
}

/// 给命令层透传的错误字符串补稳定域码（第五轮任务④）。
///
/// - 已带 `[code]` 前缀（[`split_code`] 命中）→ **原样返回**，避免 `[a][a]` 双重前缀；
/// - 否则包装为 `[<domain>.command_error] <message>`，与 [`legacy_err`] 输出同形。
///
/// `domain` 由调用方按命令所属域传入（accounts/gateway/policy/session/trae/qoder/
/// codebuddy/external/internal/misc 等）；本函数不做域推断，未知域也按调用方给定值落码。
/// 仅用于**命令返回给前端的字符串错误**；日志分支、SSE 流项、结构化 `error:{code,message}`
/// 对象、聚合中间串不要走这里。
pub fn ensure_coded(domain: &str, message: impl Into<String>) -> String {
    let message = message.into();
    if split_code(&message).0.is_some() {
        return message;
    }
    format!("[{domain}.command_error] {message}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_err_has_prefix_and_message() {
        let s = legacy_err("provider.not_found", "供应商不存在");
        assert_eq!(s, "[provider.not_found] 供应商不存在");
        assert_eq!(coded("provider.not_found", "供应商不存在"), s);
    }

    #[test]
    fn split_code_roundtrips() {
        let (code, message) = split_code("[backup.crypto_failed] 解密失败");
        assert_eq!(code, Some("backup.crypto_failed"));
        assert_eq!(message, "解密失败");
    }

    #[test]
    fn split_code_without_prefix_returns_none_and_original() {
        let (code, message) = split_code("普通错误");
        assert_eq!(code, None);
        assert_eq!(message, "普通错误");
    }

    #[test]
    fn split_code_rejects_malformed_prefix() {
        // 未闭合的方括号不是码前缀。
        assert_eq!(split_code("[broken"), (None, "[broken"));
        // 空码不是合法前缀。
        assert_eq!(split_code("[] 空码"), (None, "[] 空码"));
    }

    #[test]
    fn ensure_coded_adds_domain_prefix_once() {
        assert_eq!(
            ensure_coded("gateway", "创建 Key 失败"),
            "[gateway.command_error] 创建 Key 失败"
        );
        // 幂等：对已加码串再包一次不会产生双前缀。
        let once = ensure_coded("trae", "读取失败");
        assert_eq!(once, "[trae.command_error] 读取失败");
        assert_eq!(ensure_coded("trae", once.clone()), once);
    }

    #[test]
    fn ensure_coded_keeps_existing_code_prefix() {
        // 已是稳定码前缀（含其它域）→ 原样保留，不覆盖、不叠加。
        let existing = "[policy.remote_readonly] 远程只读已启用";
        assert_eq!(ensure_coded("policy", existing), existing);
        assert_eq!(
            ensure_coded("gateway", "[backup.crypto_failed] 解密失败"),
            "[backup.crypto_failed] 解密失败"
        );
    }

    #[test]
    fn ensure_coded_unknown_domain_uses_caller_domain() {
        // 不做域白名单校验：调用方给什么域就落什么域（便于后续新增域）。
        assert_eq!(ensure_coded("misc", "探针失败"), "[misc.command_error] 探针失败");
    }

    #[test]
    fn core_wire_frozen_error_decodes_code_and_message() {
        // 第六轮§6：accounts.rs:874/877 透传的 core 线格式为 `文本␟码␟params`（非 `[code]` 前缀），
        // 故不能用 ensure_coded 再包一层；这里用真实构造函数锁定 decode_wire 能解出冻结码与文案。
        use buddy_switch_core::modules::error_code::{decode_wire, AppError, ErrorCode};
        let wire = AppError::new(ErrorCode::CryptoMigrationFrozen, "迁移冻结期间暂停刷新").to_wire();
        let decoded = decode_wire(&wire);
        assert_eq!(decoded.code, Some(ErrorCode::CryptoMigrationFrozen));
        assert!(decoded.text.contains("迁移冻结期间暂停刷新"));
        assert!(wire.contains("crypto.migration.frozen"));
        assert!(
            !wire.trim_start().starts_with('['),
            "core 线格式不是 [code] 前缀形态"
        );
    }
}
