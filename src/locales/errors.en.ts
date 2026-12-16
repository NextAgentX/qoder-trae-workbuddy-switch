/**
 * 错误码 → 英文文案。
 *
 * ## 为什么这里**只有英文**
 *
 * 后端（Rust）是这些错误的**生产者**，它下发的文本本身就是中文，并且对中文用户是
 * 权威措辞（`crates/buddy-switch-core/src/modules/net.rs` 的 `transport_error_label`）。
 * 如果这里再维护一份中文，两处措辞会各自演化 —— 迟早出现「同一种故障两种说法」。
 * 因此中文路径**直接用后端原文**，本表只负责英文。
 *
 * ## 占位符
 *
 * `{chain}` 等占位符由后端随码一起下发（见 `lib/error-code.ts` 的 `params`）。
 * 后端漏传某个参数时占位符会原样留在文案里 —— 这是刻意的：漏配一眼可见，
 * 比静默产出半句话好排障。
 *
 * ## 新增一个码
 *
 * 后端 `ErrorCode` 加变体 → 这里的联合类型加字面量 → 补一条英文。
 * **键名（码）一旦发布不得改名**，它是跨版本的协议。
 */
export type ErrorCodeId =
  | "net.transport.timeout"
  | "net.transport.connect"
  | "net.transport.body"
  | "net.transport.other"
  | "permission.denied"
  | "client.settings.process_running"
  | "client.settings.parse_failed"
  | "client.settings.write_failed"
  | "err.upstream.changed"
  | "agent.wiring.target_unknown"
  | "agent.wiring.parse_failed"
  | "agent.wiring.write_failed"
  | "agent.wiring.not_wired"
  | "agent.wiring.client_running"
  | "crypto.backup.decrypt_failed"
  | "crypto.backup.encrypt_failed"
  | "crypto.migration.frozen"
  | "err.key.budget_exceeded";

export const EN_ERROR_TEMPLATES: Partial<Record<ErrorCodeId, string>> = {
  "net.transport.timeout": "Connection timed out: {chain}",
  "net.transport.connect":
    "Cannot connect (DNS failure / network unreachable / TLS handshake failure): {chain}",
  "net.transport.body": "Failed to read the response body: {chain}",
  "net.transport.other": "Request failed: {chain}",
  "permission.denied":
    "No permission to write the credential file. Open System Settings → Privacy & Security → App Management and allow this app to control WorkBuddy's data (or grant it Full Disk Access), then retry.",
  "client.settings.process_running":
    "The client is running, so writing its settings.json was refused — the change would be overwritten by its in-memory state. Quit the client and retry.",
  "client.settings.parse_failed":
    "Failed to parse the client's settings.json ({path}). The file may be corrupted; nothing was written.",
  "client.settings.write_failed": "Failed to write the client's settings.json ({path}).",
  "err.upstream.changed":
    "The upstream client layout has changed (expected: {expected}; actual: {actual}). The operation was aborted before anything was written.",
  "agent.wiring.target_unknown": "Unknown wiring target: {target}.",
  "agent.wiring.parse_failed":
    "Failed to parse the target config ({path}); the file may be corrupted, so nothing was written.",
  "agent.wiring.write_failed": "Failed to write the wiring config ({path}); the original file was rolled back.",
  "agent.wiring.not_wired": "This target has not been wired by this tool yet ({target}).",
  "agent.wiring.client_running":
    "The client is still running ({process}); quit it before wiring, otherwise the change would be overwritten.",
  "crypto.backup.decrypt_failed":
    "Failed to decrypt the backup: the passphrase is incorrect, or the file is corrupted / tampered with.",
  "crypto.backup.encrypt_failed":
    "Failed to encrypt the backup. Check the local master key / storage and retry.",
  "crypto.migration.frozen":
    "Migration frozen: background refresh and check-ins are paused on this device until you unfreeze.",
  "err.key.budget_exceeded":
    "This API key is over its budget or concurrency limit ({reason}). Reduce usage or raise the limit, then retry.",
};

/** 运行期校验：把后端下发的任意字符串收紧为本版本认识的码。 */
export function asErrorCodeId(value: string): ErrorCodeId | null {
  return Object.prototype.hasOwnProperty.call(EN_ERROR_TEMPLATES, value)
    ? (value as ErrorCodeId)
    : null;
}
