/**
 * 只读模式横幅（IR-1 · IDP-9）。
 *
 * 挂在顶栏下方；展示只读原因与退出入口。退出按钮只在「本机只读预览」被允许时出现
 * （DEV 或显式注入参数）；外部只读连接下横幅只作说明，不给本地退出。
 */
import { ShieldOff, X } from "lucide-react";

import { readonlyPreviewAllowed, setReadOnly, useReadOnly } from "@/lib/readonly";
import { useT } from "@/lib/i18n";

export function ReadonlyBanner() {
  const { active, reason } = useReadOnly();
  const t = useT();
  if (!active) return null;

  const canExit = readonlyPreviewAllowed();

  return (
    <div
      role="status"
      data-testid="readonly-banner"
      className="flex h-9 shrink-0 items-center gap-2 border-b border-amber-200/60 bg-amber-50 px-3.5 text-[12.5px] text-amber-900 dark:border-amber-900/40 dark:bg-amber-950/30 dark:text-amber-200"
    >
      <ShieldOff className="size-3.5 shrink-0" aria-hidden="true" />
      <span className="grow truncate">{reason ?? t("readonly.banner.reasonDefault")}</span>
      {canExit ? (
        <button
          type="button"
          onClick={() => setReadOnly(false)}
          aria-label={t("readonly.banner.exit")}
          title={t("readonly.banner.exit")}
          className="grid size-6 shrink-0 place-items-center rounded-md opacity-70 transition-opacity hover:opacity-100"
          data-readonly-safe
        >
          <X className="size-3.5" />
        </button>
      ) : null}
    </div>
  );
}
