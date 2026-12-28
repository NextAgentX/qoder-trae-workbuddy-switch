import { Badge } from "@/components/ui/badge";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { clientName, limitRowKey } from "@/lib/client-limits";
import { formatDate } from "@/lib/format";
import { useT } from "@/lib/i18n";
import type { ClientLimitEntry } from "@/lib/types";

export function AccountLimitBadge({ entries }: { entries?: ClientLimitEntry[] }) {
  const t = useT();
  if (!entries?.length) return null;

  const first = entries[0];
  const label = (entry: ClientLimitEntry) => entry.state === "active"
    ? t("wbAccounts.limits.accountActive")
    : t("wbAccounts.limits.accountPending");
  const detail = (entry: ClientLimitEntry) => [
    clientName(entry),
    label(entry),
    entry.model ?? t("wbAccounts.limits.modelUnknown"),
    entry.resetAt !== null
      ? t("wbAccounts.limits.resetAt", { time: formatDate(entry.resetAt) })
      : t("wbAccounts.limits.resetUnknown"),
  ].join(" · ");

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Badge
          variant={first.state === "active" ? "warning" : "outline"}
          aria-label={entries.map(detail).join(" / ")}
          className="h-auto min-h-5 max-w-full whitespace-normal py-0.5 [&>span]:whitespace-normal"
        >
          {clientName(first)} · {label(first)}
          {entries.length > 1 && ` +${entries.length - 1}`}
          {first.model && <span className="ml-1 break-all">{first.model}</span>}
          {first.resetAt !== null && (
            <span className="ml-1 tabular-nums">
              {t("wbAccounts.limits.resetAt", { time: formatDate(first.resetAt) })}
            </span>
          )}
        </Badge>
      </TooltipTrigger>
      <TooltipContent side="top" className="max-w-sm break-words">
        {entries.map((entry) => <div key={limitRowKey(entry)}>{detail(entry)}</div>)}
      </TooltipContent>
    </Tooltip>
  );
}
