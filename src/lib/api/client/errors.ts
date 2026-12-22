// 物理拆分（B6）：统一错误归一化 asError；仅搬移，不改语义。
import { localizeError } from "../../error-code";
import { t } from "../../i18n";

/**
 * 把 Tauri command / HTTP 抛出的错误统一为 Error，并**按当前语言**渲染。
 *
 * 这里是全应用错误文案的唯一裁决点：后端把「文本 + 错误码 + 参数」编进同一个字符串
 * （见 `lib/error-code.ts`），本函数解出码后交给 `localizeError` 选文案。
 * 因此**所有已经用 `asError(e)` 的调用点无需逐个改造**，就同时获得中英两种文案。
 *
 * 中文界面下结果与改造前**逐字节相同**：`localizeError` 对中文直接返回后端原文，
 * 而结构尾已在解码时剥掉。
 */
export function asError(e: unknown): string {
  if (typeof e === "string") return localizeError(e);
  if (e === null || e === undefined) return t("common.unknownError");

  // 任务⑦（A3-15c 配套）：兼容 B2 错误信封 —— 抛出/拒绝的对象带非空 `code` 时，
  // 优先把 code 前缀到消息上（`[CODE] message`），便于前端按码分支与排障。
  // 仅在取到非空 code 且有可读 message 时改变输出；无 code 的 Error / 普通对象走原路径。
  if (typeof e === "object") {
    const envelope = e as { code?: unknown; message?: unknown };
    const code = envelope.code;
    if (code !== undefined && code !== null && code !== "") {
      const rawMessage =
        e instanceof Error ? e.message : typeof envelope.message === "string" ? envelope.message : "";
      if (rawMessage) {
        return localizeError(`[${String(code)}] ${rawMessage}`);
      }
    }
  }

  if (e instanceof Error) return localizeError(e.message);
  // A3-14：循环引用 / BigInt / 特殊对象会让 JSON.stringify 抛错或返回 undefined，
  // 归一化本身绝不能再抛；兜底 String(e)。
  let serialized: string | undefined;
  try {
    serialized = JSON.stringify(e);
  } catch {
    serialized = String(e);
  }
  return localizeError(serialized || t("common.unknownError"));
}
