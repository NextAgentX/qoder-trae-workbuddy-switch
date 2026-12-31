// 旧壳路由 → v4 的纯映射（P1 单壳）。
//
// 与 `deep-link.ts` 分工：本模块只负责“旧 URL 应该跳到哪个 v4 URL”，
// 不做 React 导航；`App.tsx` 的 `LegacyScopedRedirect` 只调用它并 navigate。
// 这样映射规则可以单测覆盖，不必挂载整个 App。

import { parseScope, scopeParts } from "@/lib/scope";

/** 旧 dest → v4 dest（`usage` 在 v4 叫 `quota`）。 */
const V4_DEST_BY_LEGACY: Record<string, string> = {
  overview: "overview",
  accounts: "accounts",
  usage: "quota",
  sessions: "sessions",
  gateway: "gateway",
  routing: "routing",
  config: "config",
  automation: "automation",
  plugins: "plugins",
  trust: "trust",
  settings: "settings",
};

/**
 * `/s/:scope/:dest` → `/v4/:dest?platform=...`。
 *
 * - scope 非法：不写 platform，dest 非法：回落 overview；
 * - 保留原 query / hash（如账号页 `?view=auth`）；
 * - 旧 `usage` 页是 token 四视图，补 `tab=usage`，落到 v4 额度页的「用量」。
 */
export function legacyV4RedirectTarget(
  rawScope: string | null | undefined,
  rawDest: string | null | undefined,
  search = "",
  hash = "",
): string {
  const scope = parseScope(rawScope);
  const v4Dest = (rawDest && V4_DEST_BY_LEGACY[rawDest]) || "overview";
  const params = new URLSearchParams(search);

  if (scope) {
    const { product } = scopeParts(scope);
    const platform =
      product === "workbuddy" || product === "trae" || product === "qoder" ? product : "external";
    params.set("platform", platform);
  }

  if (rawDest === "usage" && !params.has("tab")) params.set("tab", "usage");

  const qs = params.toString();
  return `/v4/${v4Dest}${qs ? `?${qs}` : ""}${hash}`;
}
