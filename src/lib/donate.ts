/**
 * 爱发电主页（**账号级**，覆盖作者 GitHub 下的所有项目，不限于 Buddy Switch）。
 *
 * 两处消费：完整打赏弹窗（`donate-dialog.tsx`）与升级弹窗的支持卡
 * （`support-strip.tsx`）。它不参与更新检查、不被其它模块读取，
 * 所以不放进 `lib/update.ts`。
 */
export const IFDIAN_URL = "https://ifdian.net/a/NextAgentX";