import { useEffect, useState } from "react";
import { Checkbox } from "@/components/ui/checkbox";
import { Skeleton } from "@/components/ui/skeleton";
import { asError, listAccountSessions, listExtSessions } from "@/lib/api";
import { displayText } from "@/lib/display-text";
import { useT } from "@/lib/i18n";
import type { ExtClientId, ExtCopyItem, ExtSession } from "@/lib/types";

interface ExtensionSessionCopyProps {
  client: ExtClientId;
  sourceUid: string;
  codebuddyCnAccountId?: string;
  selected: ExtCopyItem[];
  onChange: (items: ExtCopyItem[]) => void;
}

function sessionKey(workspaceHash: string, id: string) {
  return `${workspaceHash}/${id}`;
}

/** 字节数 → 人类可读体积（issue #349 去重汇总用）。 */
function formatSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0";
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024 / 1024).toFixed(1)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

export function ExtensionSessionCopy({ client, sourceUid, codebuddyCnAccountId, selected, onChange }: ExtensionSessionCopyProps) {
  const t = useT();
  const [sessions, setSessions] = useState<ExtSession[]>([]);
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState<string>();
  useEffect(() => {
    let active = true;
    setBusy(true);
    setError(undefined);
    onChange([]);
    const loadSessions = codebuddyCnAccountId
      ? listAccountSessions(codebuddyCnAccountId, "codebuddyIde", "cn").then((result) => ({ sessions: result.sessions.map((session) => ({
          id: session.id,
          workspaceHash: session.workspaceHash ?? "",
          title: session.title,
          updatedAt: session.updatedAt,
          type: "conversation",
          hasHistory: session.hasHistory,
        })) }))
      : listExtSessions(client, sourceUid);
    void loadSessions.then((result) => {
      if (!active) return;
      setSessions(result.sessions);
      // ★ issue #349：默认一条都不勾选。复制是写操作，用户必须显式勾选要带过去的会话；
      // 旧的默认全选配合重复复制，是「同一对话被复制出 64 份」的直接诱因之一。
      onChange([]);
    }).catch((reason) => {
      if (active) setError(asError(reason));
    }).finally(() => {
      if (active) setBusy(false);
    });
    return () => { active = false; };
  }, [client, sourceUid, codebuddyCnAccountId, onChange]);

  if (busy) return <Skeleton className="h-12 w-full" />;
  if (error) return <p role="alert" className="text-sm text-destructive">{error}</p>;
  if (sessions.length === 0) return null;
  const checked = new Set(selected.map((item) => sessionKey(item.workspaceHash, item.conversationId)));
  /* ★ issue #349：去重汇总 —— 折叠后的一行是一个逻辑对话，N 条底层副本、M 个对话、总体积。 */
  const checkedSessions = sessions.filter((session) => checked.has(sessionKey(session.workspaceHash, session.id)));
  const checkedReplicas = checkedSessions.reduce((total, session) => total + (session.replicaCount ?? 1), 0);
  const checkedBytes = checkedSessions.reduce((total, session) => total + (session.sizeBytes ?? 0), 0);

  return (
    <section className="space-y-2 rounded-lg border p-3">
      <h3 className="text-sm font-medium">{t("sessions.switchLinks.copy")}</h3>
      <label className="flex items-center gap-2 text-xs text-muted-foreground">
        <Checkbox checked={checked.size === sessions.length} onCheckedChange={(value) => {
          onChange(value === true ? sessions.map((session) => ({ workspaceHash: session.workspaceHash, conversationId: session.id })) : []);
        }} />
        {t("sessions.switchLinks.selectCopy")}
      </label>
      <div className="max-h-36 divide-y overflow-y-auto rounded-md border">
        {sessions.map((session) => {
          const key = sessionKey(session.workspaceHash, session.id);
          return (
            <label key={key} className="flex items-center gap-2 p-2 text-sm">
              <Checkbox checked={checked.has(key)} onCheckedChange={(value) => {
                onChange(value === true
                  ? [...selected, { workspaceHash: session.workspaceHash, conversationId: session.id }]
                  : selected.filter((item) => sessionKey(item.workspaceHash, item.conversationId) !== key));
              }} />
              <span className="flex min-w-0 flex-1 items-center gap-1.5 truncate">
                <span className="truncate">{displayText(session.title) ?? session.id}</span>
                {session.replicaCount && session.replicaCount > 1 ? (
                  <span className="shrink-0 text-[11px] text-muted-foreground">
                    {t("sessions.ext.replicas", { count: session.replicaCount })}
                  </span>
                ) : null}
              </span>
            </label>
          );
        })}
      </div>
      {checkedSessions.length > 0 && !codebuddyCnAccountId ? (
        <p className="text-[11.5px] text-muted-foreground" data-ext-dedup-summary>
          {t("sessions.ext.dedupSummary", {
            replicas: checkedReplicas,
            groups: checkedSessions.length,
            size: formatSize(checkedBytes),
          })}
        </p>
      ) : null}
    </section>
  );
}
