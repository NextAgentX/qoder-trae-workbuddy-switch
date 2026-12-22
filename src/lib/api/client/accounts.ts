// 物理拆分（B6）：账号/状态展示归一化与原因常量；仅搬移，不改语义。
import { displayText } from "../../display-text";
import type { AccountMeta, AppStatus, Region } from "../../types";

// ---------------------------------------------------------------------------
// 状态 / 账号
// ---------------------------------------------------------------------------

/** region 作为普通字段放进 args：GET 走 query、POST 走 JSON body（B-8.4）。缺省不传即后端按 cn 处理。 */
export function regionArg(region?: Region): Record<string, unknown> {
  return region ? { region } : {};
}


/**
 * 把 `AccountMeta` 的展示字段收敛成 `string | null`（规则见 `lib/display-text.ts`）。
 *
 * 后端已经归一过一遍（Rust `account::display_str`，含回归护栏），这里是**第二道闸**：
 * `AccountMeta` 会流进十几处字符串拼接与 JSX 子节点（`{name}` / `{remark}` /
 * `email.split("@")` / `remark.trim()`），只要有一处漏了脏值就可能让整棵树崩掉。
 * 在这一层收口，比在十几个消费点各防一次可靠 —— 新增消费点自动被覆盖。
 *
 * ⚠️ **时间戳字段刻意不参与归一**：`types.ts` 声明为 `number | null`，
 * `account-card.tsx` 按 `typeof === "number"` 判定过期，字符串化会让过期提示静默消失。
 */
export function normalizeAccountMeta(account: AccountMeta): AccountMeta {
  // 桌面命令走 `account_meta_for`（camelCase）；webui 侧下发 raw Value（snake_case）。
  // 两侧都归一成同一个展示字段，避免「桌面有提示、webui 没有」（issue #171）。
  const raw = account as AccountMeta & { refresh_transient_error?: unknown };
  return {
    ...account,
    // `id` 在类型上是非空 `string`；脏值退化成空串，后续按 id 的操作会**响亮失败**
    //（后端回「账号不存在」），而不是把 `[object Object]` 撒进 key 与请求参数。
    id: displayText(account.id) ?? "",
    uid: displayText(account.uid),
    nickname: displayText(account.nickname),
    email: displayText(account.email),
    enterpriseName: displayText(account.enterpriseName),
    needsReloginReason: displayText(account.needsReloginReason),
    refreshTransientError: displayText(raw.refreshTransientError ?? raw.refresh_transient_error),
    remark: displayText(account.remark),
    groupName: displayText(account.groupName),
  };
}


/**
 * 后端 `credits::ENCRYPTED_CREDENTIAL_REASON` 的前端镜像。
 *
 * 改值**必须两边同步**（`crates/buddy-switch-core/src/modules/credits.rs`）。
 * 用它的地方只有「要不要把『用 OAuth 扫码添加』这个出口摆出来」这一件事 ——
 * 判据不能退化成解析 `credit.error` 的中文文案。
 */
export const ENCRYPTED_CREDENTIAL_REASON = "encrypted_credential";


/**
 * 后端 `credits::SESSION_REVOKED_REASON` 的前端镜像（issue #246）。
 *
 * 表示**登录会话已被服务端吊销**：本地 `expiresAt` 还早、刷新却必然失败，
 * 只能「从本机导入」或重新登录。与 `encrypted_credential` 同守一条契约 ——
 * 判据用这个字段，**不要**匹配 `credit.error` 的中文文案。
 */
export const SESSION_REVOKED_REASON = "session_revoked";


/** 同 {@link normalizeAccountMeta}，作用于 `status.current`（区域 Tab 与徽标 tooltip 都读它）。 */
export function normalizeAppStatus(status: AppStatus): AppStatus {
  if (!status?.current) return status;
  return {
    ...status,
    current: {
      uid: displayText(status.current.uid),
      nickname: displayText(status.current.nickname),
      email: displayText(status.current.email),
    },
  };
}
