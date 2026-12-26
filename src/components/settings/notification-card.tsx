import { useCallback, useEffect, useState } from "react";
import { Loader2, Pencil, Plus, RefreshCw, Send, Trash2 } from "lucide-react";
import { toast } from "sonner";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";

const KINDS: api.NotifyKind[] = ["generic", "feishu", "dingtalk", "wecom", "telegram", "ntfy"];

function kindLabelKey(kind: api.NotifyKind): string {
  return `settings.notify.kind.${kind}`;
}

function emptyChannel(): api.NotifyChannel {
  return {
    id: "",
    name: "",
    kind: "generic",
    enabled: true,
    url: "",
    secret: "",
    token: "",
    chatId: "",
  };
}

function eventLabelKey(event: string): string {
  switch (event) {
    case "schedule_result":
      return "settings.notify.event.scheduleResult";
    case "credential_alert":
      return "settings.notify.event.credentialAlert";
    case "quota_alert":
      return "settings.notify.event.quotaAlert";
    case "test":
      return "settings.notify.event.test";
    default:
      return "settings.notify.event.unknown";
  }
}

function timeText(at: number): string {
  try {
    return new Date(at).toLocaleString();
  } catch {
    return String(at);
  }
}

/**
 * 通知中心（设置 → 定时任务分区内）。
 *
 * 把定时任务结果、凭据失效告警与供应商额度告警推送到 Webhook / 飞书 / 钉钉 / 企微 / Telegram / ntfy。
 * 默认关闭；渠道配置与投递历史仅落本机，所有发送逻辑在 core 侧。
 */
export function NotificationCard() {
  const t = useT();
  const [config, setConfig] = useState<api.NotifyConfig | null>(null);
  const [logs, setLogs] = useState<api.NotifyLogEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [editorOpen, setEditorOpen] = useState(false);
  const [draft, setDraft] = useState<api.NotifyChannel>(emptyChannel());
  const [testingId, setTestingId] = useState<string | null>(null);

  const loadLogs = useCallback(async () => {
    try {
      const result = await api.listNotifyLogs(8);
      setLogs(result.entries ?? []);
    } catch {
      /* 历史是辅助信息，读取失败不阻断配置编辑 */
    }
  }, []);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const result = await api.getNotifyConfig();
      setConfig(result.config);
      await loadLogs();
    } catch (error) {
      toast.error(t("settings.notify.loadFail"), { description: String(error) });
    } finally {
      setLoading(false);
    }
  }, [loadLogs, t]);

  useEffect(() => {
    void load();
  }, [load]);

  async function persist(next: api.NotifyConfig) {
    setBusy(true);
    try {
      const saved = await api.saveNotifyConfig(next);
      setConfig(saved.config);
    } catch (error) {
      toast.error(t("settings.notify.saveFail"), { description: String(error) });
      await load();
    } finally {
      setBusy(false);
    }
  }

  function openCreate() {
    setDraft(emptyChannel());
    setEditorOpen(true);
  }

  function openEdit(channel: api.NotifyChannel) {
    setDraft({ ...channel });
    setEditorOpen(true);
  }

  async function saveChannel() {
    if (!config) return;
    if (!draft.name.trim()) {
      toast.error(t("settings.notify.error.nameRequired"));
      return;
    }
    const channels = draft.id
      ? config.channels.map((item) => (item.id === draft.id ? draft : item))
      : [...config.channels, draft];
    setBusy(true);
    try {
      const saved = await api.saveNotifyConfig({ ...config, channels });
      setConfig(saved.config);
      setEditorOpen(false);
      toast.success(t("settings.notify.saved"));
    } catch (error) {
      // 保存命令同时校验渠道字段（URL / Telegram token 等），错误直接展示后端文案。
      toast.error(t("settings.notify.saveFail"), { description: String(error) });
    } finally {
      setBusy(false);
    }
  }

  async function removeChannel(id: string) {
    if (!config) return;
    await persist({ ...config, channels: config.channels.filter((item) => item.id !== id) });
  }

  async function testChannel(channel: api.NotifyChannel) {
    setTestingId(channel.id || "__draft__");
    try {
      const outcome = await api.testNotifyChannel(channel);
      const failed = outcome.results.find((item) => !item.ok);
      if (outcome.ok && !failed) {
        toast.success(t("settings.notify.testOk"));
      } else {
        toast.error(t("settings.notify.testFail"), {
          description: failed?.error ?? outcome.reason ?? undefined,
        });
      }
      await loadLogs();
      return outcome.ok;
    } catch (error) {
      toast.error(t("settings.notify.testFail"), { description: String(error) });
      return false;
    } finally {
      setTestingId(null);
    }
  }

  if (loading && !config) {
    return (
      <Card className="px-5 py-4 text-sm text-muted-foreground">
        {t("settings.notify.loading")}
      </Card>
    );
  }

  if (!config) return null;

  return (
    <Card className="gap-0 overflow-hidden py-0">
      <div className="flex flex-wrap items-start justify-between gap-3 border-b border-border/60 px-5 py-3">
        <div>
          <div className="text-sm font-semibold">{t("settings.notify.title")}</div>
          <div className="mt-0.5 text-[11.5px] leading-5 text-muted-foreground">
            {t("settings.notify.hint")}
          </div>
        </div>
        <div className="flex items-center gap-2">
          <Switch
            checked={config.enabled}
            disabled={busy}
            onCheckedChange={(checked) => void persist({ ...config, enabled: checked === true })}
            aria-label={t("settings.notify.enable")}
          />
          <Button variant="outline" size="sm" onClick={openCreate} disabled={busy}>
            <Plus />
            {t("settings.notify.addChannel")}
          </Button>
        </div>
      </div>

      <div className="space-y-4 px-5 py-4">
        <div className="grid gap-2 sm:grid-cols-2">
          <label className="flex items-center justify-between gap-3 rounded-md border border-border/60 px-3 py-2 text-xs">
            <span>{t("settings.notify.event.scheduleResult")}</span>
            <Switch
              checked={config.events.scheduleResult}
              disabled={busy}
              onCheckedChange={(checked) =>
                void persist({
                  ...config,
                  events: { ...config.events, scheduleResult: checked === true },
                })
              }
            />
          </label>
          <label className="flex items-center justify-between gap-3 rounded-md border border-border/60 px-3 py-2 text-xs">
            <span>{t("settings.notify.event.credentialAlert")}</span>
            <Switch
              checked={config.events.credentialAlert}
              disabled={busy}
              onCheckedChange={(checked) =>
                void persist({
                  ...config,
                  events: { ...config.events, credentialAlert: checked === true },
                })
              }
            />
          </label>
          <label className="flex items-center justify-between gap-3 rounded-md border border-border/60 px-3 py-2 text-xs">
            <span>{t("settings.notify.event.quotaAlert")}</span>
            <Switch
              checked={config.events.quotaAlert ?? true}
              disabled={busy}
              onCheckedChange={(checked) =>
                void persist({
                  ...config,
                  events: { ...config.events, quotaAlert: checked === true },
                })
              }
            />
          </label>
        </div>

        {config.channels.length === 0 ? (
          <div className="rounded-md border border-dashed border-border/70 px-3 py-4 text-center text-xs text-muted-foreground">
            {t("settings.notify.empty")}
          </div>
        ) : (
          <div className="space-y-2">
            {config.channels.map((channel) => (
              <div
                key={channel.id}
                className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border/60 px-3 py-2"
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="truncate text-xs font-medium">{channel.name}</span>
                    <Badge variant="secondary" className="text-[10px]">
                      {t(kindLabelKey(channel.kind) as "settings.notify.kind.generic")}
                    </Badge>
                    {!channel.enabled ? (
                      <Badge variant="outline" className="text-[10px]">
                        {t("settings.notify.disabled")}
                      </Badge>
                    ) : null}
                  </div>
                  <div className="mt-0.5 truncate text-[11px] text-muted-foreground">
                    {channel.kind === "telegram"
                      ? `Telegram · chat ${channel.chatId}`
                      : channel.url}
                  </div>
                </div>
                <div className="flex items-center gap-1.5">
                  <Button
                    variant="ghost"
                    size="xs"
                    disabled={testingId !== null || busy}
                    onClick={() => void testChannel(channel)}
                  >
                    {testingId === channel.id ? <Loader2 className="animate-spin" /> : <Send />}
                    {t("settings.notify.test")}
                  </Button>
                  <Button variant="ghost" size="xs" onClick={() => openEdit(channel)} disabled={busy}>
                    <Pencil />
                    {t("settings.notify.edit")}
                  </Button>
                  <Button
                    variant="ghost"
                    size="xs"
                    className="text-destructive hover:text-destructive"
                    onClick={() => void removeChannel(channel.id)}
                    disabled={busy}
                  >
                    <Trash2 />
                  </Button>
                </div>
              </div>
            ))}
          </div>
        )}

        <div className="border-t border-border/60 pt-3">
          <div className="flex items-center justify-between gap-2">
            <div className="text-xs font-medium">{t("settings.notify.logsTitle")}</div>
            <Button variant="ghost" size="xs" onClick={() => void loadLogs()} disabled={busy}>
              <RefreshCw />
              {t("settings.notify.refreshLogs")}
            </Button>
          </div>
          {logs.length === 0 ? (
            <div className="py-2 text-[11.5px] text-muted-foreground">
              {t("settings.notify.logsEmpty")}
            </div>
          ) : (
            <div className="mt-2 space-y-1.5">
              {logs.map((entry) => (
                <div key={entry.id} className="rounded-md bg-muted/40 px-2.5 py-1.5 text-[11px]">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <Badge variant={entry.ok ? "success" : "destructive"} className="text-[10px]">
                      {entry.ok ? t("settings.notify.ok") : t("settings.notify.failed")}
                    </Badge>
                    <span className="font-medium">{entry.title}</span>
                    <span className="text-muted-foreground">
                      · {t(eventLabelKey(entry.event) as "settings.notify.event.test")} ·{" "}
                      {timeText(entry.at)}
                    </span>
                  </div>
                  {entry.results.some((result) => !result.ok) ? (
                    <div className="mt-1 text-destructive">
                      {entry.results
                        .filter((result) => !result.ok)
                        .map((result) => `${result.channelName}: ${result.error ?? ""}`)
                        .join("；")}
                    </div>
                  ) : null}
                </div>
              ))}
            </div>
          )}
        </div>
      </div>

      <Dialog open={editorOpen} onOpenChange={setEditorOpen}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>{t("settings.notify.editorTitle")}</DialogTitle>
            <DialogDescription>{t("settings.notify.editorHint")}</DialogDescription>
          </DialogHeader>
          <div className="space-y-3">
            <div className="grid gap-1.5">
              <Label htmlFor="notify-name">{t("settings.notify.fieldName")}</Label>
              <Input
                id="notify-name"
                value={draft.name}
                onChange={(event) => setDraft({ ...draft, name: event.target.value })}
                placeholder={t("settings.notify.fieldNamePlaceholder")}
              />
            </div>
            <div className="grid gap-1.5">
              <Label>{t("settings.notify.fieldKind")}</Label>
              <Select
                value={draft.kind}
                onValueChange={(value) => setDraft({ ...draft, kind: value as api.NotifyKind })}
              >
                <SelectTrigger>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {KINDS.map((kind) => (
                    <SelectItem key={kind} value={kind}>
                      {t(kindLabelKey(kind) as "settings.notify.kind.generic")}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            {draft.kind === "telegram" ? (
              <>
                <div className="grid gap-1.5">
                  <Label htmlFor="notify-token">{t("settings.notify.fieldToken")}</Label>
                  <Input
                    id="notify-token"
                    value={draft.token}
                    onChange={(event) => setDraft({ ...draft, token: event.target.value })}
                    placeholder="123456:ABC..."
                    spellCheck={false}
                    autoComplete="off"
                  />
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="notify-chat-id">{t("settings.notify.fieldChatId")}</Label>
                  <Input
                    id="notify-chat-id"
                    value={draft.chatId}
                    onChange={(event) => setDraft({ ...draft, chatId: event.target.value })}
                    placeholder="-100123456"
                    spellCheck={false}
                    autoComplete="off"
                  />
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="notify-url">{t("settings.notify.fieldTelegramBase")}</Label>
                  <Input
                    id="notify-url"
                    value={draft.url}
                    onChange={(event) => setDraft({ ...draft, url: event.target.value })}
                    placeholder="https://api.telegram.org"
                    spellCheck={false}
                    autoComplete="off"
                  />
                </div>
              </>
            ) : (
              <>
                <div className="grid gap-1.5">
                  <Label htmlFor="notify-url">{t("settings.notify.fieldUrl")}</Label>
                  <Input
                    id="notify-url"
                    value={draft.url}
                    onChange={(event) => setDraft({ ...draft, url: event.target.value })}
                    placeholder={
                      draft.kind === "ntfy"
                        ? "https://ntfy.sh/my-topic"
                        : "https://example.com/webhook"
                    }
                    spellCheck={false}
                    autoComplete="off"
                  />
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="notify-secret">{t("settings.notify.fieldSecret")}</Label>
                  <Input
                    id="notify-secret"
                    type="password"
                    value={draft.secret}
                    onChange={(event) => setDraft({ ...draft, secret: event.target.value })}
                    placeholder={t("settings.notify.fieldSecretPlaceholder")}
                    spellCheck={false}
                    autoComplete="off"
                  />
                </div>
              </>
            )}
          </div>
          <DialogFooter className="gap-2 sm:justify-between">
            <Button
              variant="outline"
              onClick={() => void testChannel(draft)}
              disabled={testingId !== null || busy}
            >
              {testingId === (draft.id || "__draft__") ? (
                <Loader2 className="animate-spin" />
              ) : (
                <Send />
              )}
              {t("settings.notify.test")}
            </Button>
            <div className="flex items-center gap-2">
              <Button variant="outline" onClick={() => setEditorOpen(false)} disabled={busy}>
                {t("unifiedGateway.cancel")}
              </Button>
              <Button onClick={() => void saveChannel()} disabled={busy}>
                {busy && <Loader2 className="animate-spin" />}
                {t("unifiedGateway.save")}
              </Button>
            </div>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  );
}