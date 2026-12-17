import { useCallback, useEffect, useMemo, useState } from "react";
import { Eye, Loader2, Pencil, Plus, RefreshCw, RotateCcw, Server, Trash2 } from "lucide-react";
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
import { Textarea } from "@/components/ui/textarea";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";

const TRANSPORTS: api.McpTransport[] = ["stdio", "http", "sse"];

function emptyServer(): api.McpServer {
  return {
    id: "",
    name: "",
    description: "",
    transport: "stdio",
    command: "",
    args: [],
    env: {},
    url: "",
    headers: {},
    enabled: true,
  };
}

function mapToLines(map: Record<string, string>): string {
  return Object.entries(map)
    .map(([key, value]) => `${key}=${value}`)
    .join("\n");
}

function linesToMap(text: string, label: string): Record<string, string> {
  const map: Record<string, string> = {};
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) continue;
    const separator = line.indexOf("=");
    if (separator <= 0) {
      throw new Error(`${label}: ${line}`);
    }
    const key = line.slice(0, separator).trim();
    const value = line.slice(separator + 1).trim();
    if (!key) throw new Error(`${label}: ${line}`);
    map[key] = value;
  }
  return map;
}

function statusBadgeVariant(
  status: string,
): "success" | "warning" | "secondary" | "destructive" {
  switch (status) {
    case "wired":
      return "success";
    case "drifted":
      return "warning";
    case "parse-failed":
      return "destructive";
    default:
      return "secondary";
  }
}

function statusLabelKey(status: string): string {
  switch (status) {
    case "wired":
      return "unifiedGateway.mcp.status.wired";
    case "drifted":
      return "unifiedGateway.mcp.status.drifted";
    case "parse-failed":
      return "unifiedGateway.mcp.status.parseFailed";
    default:
      return "unifiedGateway.mcp.status.notWired";
  }
}

function actionBadgeVariant(action: string): "success" | "warning" | "destructive" | "secondary" {
  switch (action) {
    case "add":
      return "success";
    case "update":
      return "warning";
    case "remove":
      return "destructive";
    default:
      return "secondary";
  }
}

function actionLabelKey(action: string): string {
  switch (action) {
    case "add":
      return "unifiedGateway.mcp.action.add";
    case "update":
      return "unifiedGateway.mcp.action.update";
    case "remove":
      return "unifiedGateway.mcp.action.remove";
    default:
      return "unifiedGateway.mcp.action.unchanged";
  }
}

function timeText(iso?: string): string {
  if (!iso) return "";
  try {
    return new Date(iso).toLocaleString();
  } catch {
    return iso;
  }
}

/**
 * MCP 服务器中心（网关页 · 客户端接入向导之后）。
 *
 * 本地维护 MCP 服务器库，并把勾选启用的服务器对账式同步到
 * Claude Code（~/.claude.json）、Codex（~/.codex/config.toml 托管块）、
 * OpenCode（~/.config/opencode/opencode.jsonc）：支持预检、应用、漂移检测与还原。
 * 只动本工具托管条目，保留外部配置；解析失败 0 写入；写前备份。
 */
export function McpManagerCard() {
  const t = useT();
  const [view, setView] = useState<api.McpServersView>({ servers: [], targets: [] });
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [editorOpen, setEditorOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState<api.McpServer>(emptyServer());
  const [argsText, setArgsText] = useState("");
  const [envText, setEnvText] = useState("");
  const [headersText, setHeadersText] = useState("");
  const [activeTarget, setActiveTarget] = useState<string | null>(null);
  const [planOpen, setPlanOpen] = useState(false);
  const [planTarget, setPlanTarget] = useState<string | null>(null);
  const [plan, setPlan] = useState<api.McpSyncPlan | null>(null);
  const [planLoading, setPlanLoading] = useState(false);

  const enabledIds = useMemo(
    () => view.servers.filter((server) => server.enabled).map((server) => server.id),
    [view.servers],
  );

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const data = await api.getMcpServers();
      setView({ servers: data.servers ?? [], targets: data.targets ?? [] });
    } catch (error) {
      toast.error(t("unifiedGateway.mcp.loadFail"), { description: String(error) });
    } finally {
      setLoading(false);
    }
  }, [t]);

  useEffect(() => {
    void load();
  }, [load]);

  function openCreate() {
    setEditing(false);
    setDraft(emptyServer());
    setArgsText("");
    setEnvText("");
    setHeadersText("");
    setEditorOpen(true);
  }

  function openEdit(server: api.McpServer) {
    setEditing(true);
    setDraft({ ...server });
    setArgsText(server.args.join("\n"));
    setEnvText(mapToLines(server.env));
    setHeadersText(mapToLines(server.headers));
    setEditorOpen(true);
  }

  async function saveServer() {
    if (!draft.name.trim()) {
      toast.error(t("unifiedGateway.mcp.error.nameRequired"));
      return;
    }
    let env: Record<string, string>;
    let headers: Record<string, string>;
    try {
      env = linesToMap(envText, t("unifiedGateway.mcp.fieldEnv"));
      headers = linesToMap(headersText, t("unifiedGateway.mcp.fieldHeaders"));
    } catch (error) {
      toast.error(t("unifiedGateway.mcp.error.mapFormat"), { description: String(error) });
      return;
    }
    const args = argsText
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line.length > 0);
    const payload: api.McpServer = {
      ...draft,
      name: draft.name.trim(),
      description: draft.description.trim(),
      command: draft.transport === "stdio" ? draft.command.trim() : "",
      args: draft.transport === "stdio" ? args : [],
      env: draft.transport === "stdio" ? env : {},
      url: draft.transport === "stdio" ? "" : draft.url.trim(),
      headers: draft.transport === "stdio" ? {} : headers,
    };
    setBusy(true);
    try {
      const result = await api.saveMcpServer(payload);
      setView({ servers: result.servers ?? [], targets: result.targets ?? [] });
      setEditorOpen(false);
      toast.success(t("unifiedGateway.mcp.saved"));
    } catch (error) {
      toast.error(t("unifiedGateway.mcp.saveFail"), { description: String(error) });
    } finally {
      setBusy(false);
    }
  }

  async function toggleEnabled(server: api.McpServer, enabled: boolean) {
    setBusy(true);
    try {
      const result = await api.saveMcpServer({ ...server, enabled });
      setView({ servers: result.servers ?? [], targets: result.targets ?? [] });
    } catch (error) {
      toast.error(t("unifiedGateway.mcp.saveFail"), { description: String(error) });
    } finally {
      setBusy(false);
    }
  }

  async function removeServer(id: string) {
    setBusy(true);
    try {
      const result = await api.deleteMcpServer(id);
      setView({ servers: result.servers ?? [], targets: result.targets ?? [] });
      toast.success(t("unifiedGateway.mcp.deleted"));
    } catch (error) {
      toast.error(t("unifiedGateway.mcp.deleteFail"), { description: String(error) });
    } finally {
      setBusy(false);
    }
  }

  async function openPlan(target: string) {
    setPlanTarget(target);
    setPlan(null);
    setPlanOpen(true);
    setPlanLoading(true);
    try {
      const result = await api.planMcpSync(target, enabledIds);
      setPlan(result.plan);
    } catch (error) {
      toast.error(t("unifiedGateway.mcp.planFail"), { description: String(error) });
      setPlanOpen(false);
    } finally {
      setPlanLoading(false);
    }
  }

  async function applyTarget(target: string) {
    setBusy(true);
    setActiveTarget(target);
    try {
      const result = await api.applyMcpSync(target, enabledIds);
      toast.success(
        t("unifiedGateway.mcp.applyOk", {
          target: result.result.target,
          applied: result.result.applied.length,
          removed: result.result.removed.length,
        }),
      );
      setPlanOpen(false);
      await load();
    } catch (error) {
      toast.error(t("unifiedGateway.mcp.applyFail"), { description: String(error) });
    } finally {
      setBusy(false);
      setActiveTarget(null);
    }
  }

  async function restoreTarget(target: string) {
    setBusy(true);
    setActiveTarget(target);
    try {
      const result = await api.restoreMcpSync(target);
      toast.success(
        t("unifiedGateway.mcp.restoreOk", {
          target: result.result.target,
          removed: result.result.removed.length,
        }),
      );
      await load();
    } catch (error) {
      toast.error(t("unifiedGateway.mcp.restoreFail"), { description: String(error) });
    } finally {
      setBusy(false);
      setActiveTarget(null);
    }
  }

  return (
    <Card className="gap-0 overflow-hidden py-0">
      <div className="flex flex-wrap items-start justify-between gap-3 border-b border-border/60 px-5 py-3">
        <div>
          <div className="flex items-center gap-1.5 text-sm font-semibold">
            <Server className="size-4" />
            {t("unifiedGateway.mcp.title")}
          </div>
          <div className="mt-0.5 text-[11.5px] leading-5 text-muted-foreground">
            {t("unifiedGateway.mcp.hint")}
          </div>
        </div>
        <div className="flex items-center gap-2">
          <Button variant="outline" size="sm" onClick={() => void load()} disabled={loading || busy}>
            <RefreshCw className={loading ? "animate-spin" : undefined} />
            {t("unifiedGateway.mcp.refresh")}
          </Button>
          <Button variant="outline" size="sm" onClick={openCreate} disabled={busy}>
            <Plus />
            {t("unifiedGateway.mcp.addServer")}
          </Button>
        </div>
      </div>

      <div className="space-y-4 px-5 py-4">
        {view.servers.length === 0 ? (
          <div className="rounded-md border border-dashed border-border/70 px-3 py-4 text-center text-xs text-muted-foreground">
            {loading ? t("unifiedGateway.mcp.loading") : t("unifiedGateway.mcp.empty")}
          </div>
        ) : (
          <div className="space-y-2">
            {view.servers.map((server) => (
              <div
                key={server.id}
                className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border/60 px-3 py-2"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="truncate text-xs font-medium">{server.name}</span>
                    <Badge variant="secondary" className="text-[10px]">
                      {server.transport}
                    </Badge>
                    <code className="text-[10.5px] text-muted-foreground">{server.id}</code>
                    {!server.enabled ? (
                      <Badge variant="outline" className="text-[10px]">
                        {t("unifiedGateway.mcp.disabled")}
                      </Badge>
                    ) : null}
                  </div>
                  <div className="mt-0.5 truncate text-[11px] text-muted-foreground">
                    {server.transport === "stdio"
                      ? [server.command, ...server.args].join(" ")
                      : server.url}
                  </div>
                  {server.description ? (
                    <div className="mt-0.5 truncate text-[11px] text-muted-foreground">
                      {server.description}
                    </div>
                  ) : null}
                </div>
                <div className="flex items-center gap-1.5">
                  <Switch
                    checked={server.enabled}
                    disabled={busy}
                    onCheckedChange={(checked) => void toggleEnabled(server, checked === true)}
                    aria-label={t("unifiedGateway.mcp.enableServer")}
                  />
                  <Button variant="ghost" size="xs" onClick={() => openEdit(server)} disabled={busy}>
                    <Pencil />
                    {t("unifiedGateway.mcp.edit")}
                  </Button>
                  <Button
                    variant="ghost"
                    size="xs"
                    className="text-destructive hover:text-destructive"
                    onClick={() => void removeServer(server.id)}
                    disabled={busy}
                    aria-label={t("unifiedGateway.mcp.delete")}
                  >
                    <Trash2 />
                  </Button>
                </div>
              </div>
            ))}
          </div>
        )}

        <div className="border-t border-border/60 pt-3">
          <div className="text-xs font-medium">{t("unifiedGateway.mcp.targetsTitle")}</div>
          <div className="mt-0.5 text-[11.5px] text-muted-foreground">
            {t("unifiedGateway.mcp.targetsHint", { count: enabledIds.length })}
          </div>
          <div className="mt-2 space-y-2">
            {view.targets.map((target) => {
              const targetBusy = busy && activeTarget === target.target;
              const canRestore =
                target.status === "wired" ||
                target.status === "drifted" ||
                target.managedIds.length > 0;
              return (
                <div
                  key={target.target}
                  className="rounded-md border border-border/60 px-3 py-2"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-xs font-medium">{target.label}</span>
                        <Badge
                          variant={statusBadgeVariant(target.status)}
                          className="text-[10px]"
                        >
                          {t(statusLabelKey(target.status) as "unifiedGateway.mcp.status.wired")}
                        </Badge>
                        {target.managedIds.length > 0 ? (
                          <span className="text-[10.5px] text-muted-foreground">
                            {t("unifiedGateway.mcp.managedCount", {
                              count: target.managedIds.length,
                            })}
                          </span>
                        ) : null}
                      </div>
                      <div className="mt-0.5 truncate text-[10.5px] text-muted-foreground">
                        {target.path}
                      </div>
                      {target.appliedAt ? (
                        <div className="text-[10.5px] text-muted-foreground">
                          {t("unifiedGateway.mcp.appliedAt", { time: timeText(target.appliedAt) })}
                        </div>
                      ) : null}
                      {target.error ? (
                        <div className="mt-0.5 text-[10.5px] text-destructive">{target.error}</div>
                      ) : null}
                    </div>
                    <div className="flex items-center gap-1.5">
                      <Button
                        variant="outline"
                        size="xs"
                        disabled={busy || target.status === "parse-failed"}
                        onClick={() => void openPlan(target.target)}
                      >
                        <Eye />
                        {t("unifiedGateway.mcp.plan")}
                      </Button>
                      <Button
                        variant="outline"
                        size="xs"
                        disabled={busy || target.status === "parse-failed"}
                        onClick={() => void applyTarget(target.target)}
                      >
                        {targetBusy ? <Loader2 className="animate-spin" /> : <RefreshCw />}
                        {t("unifiedGateway.mcp.apply")}
                      </Button>
                      <Button
                        variant="ghost"
                        size="xs"
                        disabled={busy || !canRestore}
                        onClick={() => void restoreTarget(target.target)}
                      >
                        <RotateCcw />
                        {t("unifiedGateway.mcp.restore")}
                      </Button>
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      </div>

      {/* 预检对话框 */}
      <Dialog open={planOpen} onOpenChange={setPlanOpen}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>{t("unifiedGateway.mcp.planTitle")}</DialogTitle>
            <DialogDescription>
              {planTarget ? `${planTarget} · ${plan?.path ?? "…"}` : ""}
            </DialogDescription>
          </DialogHeader>
          {planLoading ? (
            <div className="flex items-center gap-2 py-4 text-xs text-muted-foreground">
              <Loader2 className="animate-spin" />
              {t("unifiedGateway.mcp.planLoading")}
            </div>
          ) : plan ? (
            <div className="space-y-3">
              {plan.parseError ? (
                <div className="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive">
                  {t("unifiedGateway.mcp.planParseFailed")}：{plan.parseError}
                </div>
              ) : plan.changes.length === 0 ? (
                <div className="text-xs text-muted-foreground">
                  {t("unifiedGateway.mcp.planEmpty")}
                </div>
              ) : (
                <div className="space-y-1.5">
                  {plan.changes.map((change) => (
                    <div
                      key={`${change.serverId}-${change.action}`}
                      className="flex flex-wrap items-center gap-2 rounded-md border border-border/60 px-3 py-1.5 text-xs"
                    >
                      <Badge
                        variant={actionBadgeVariant(change.action)}
                        className="text-[10px]"
                      >
                        {t(
                          actionLabelKey(change.action) as "unifiedGateway.mcp.action.unchanged",
                        )}
                      </Badge>
                      <code className="text-[11px]">{change.serverId}</code>
                      {change.externalConflict ? (
                        <Badge variant="warning" className="text-[10px]">
                          {t("unifiedGateway.mcp.externalConflict")}
                        </Badge>
                      ) : null}
                    </div>
                  ))}
                </div>
              )}
              {plan.warnings.length > 0 ? (
                <div className="space-y-1 rounded-md bg-warning/10 px-3 py-2 text-[11px] text-warning">
                  {plan.warnings.map((warning, index) => (
                    <div key={index}>{warning}</div>
                  ))}
                </div>
              ) : null}
            </div>
          ) : null}
          <DialogFooter>
            <Button variant="outline" onClick={() => setPlanOpen(false)} disabled={busy}>
              {t("unifiedGateway.cancel")}
            </Button>
            <Button
              onClick={() => planTarget && void applyTarget(planTarget)}
              disabled={busy || planLoading || !plan || Boolean(plan.parseError)}
            >
              {busy && <Loader2 className="animate-spin" />}
              {t("unifiedGateway.mcp.apply")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* 新建 / 编辑服务器 */}
      <Dialog open={editorOpen} onOpenChange={setEditorOpen}>
        <DialogContent className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>
              {editing ? t("unifiedGateway.mcp.editorEdit") : t("unifiedGateway.mcp.editorNew")}
            </DialogTitle>
            <DialogDescription>{t("unifiedGateway.mcp.editorHint")}</DialogDescription>
          </DialogHeader>
          <div className="max-h-[65vh] space-y-3 overflow-y-auto pr-1">
            <div className="grid gap-1.5">
              <Label htmlFor="mcp-name">{t("unifiedGateway.mcp.fieldName")}</Label>
              <Input
                id="mcp-name"
                value={draft.name}
                onChange={(event) => setDraft({ ...draft, name: event.target.value })}
                placeholder={t("unifiedGateway.mcp.fieldNamePlaceholder")}
              />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="mcp-id">{t("unifiedGateway.mcp.fieldId")}</Label>
              <Input
                id="mcp-id"
                value={draft.id}
                readOnly={editing}
                onChange={(event) => setDraft({ ...draft, id: event.target.value })}
                placeholder={t("unifiedGateway.mcp.fieldIdPlaceholder")}
                spellCheck={false}
                autoComplete="off"
              />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="mcp-description">{t("unifiedGateway.mcp.fieldDescription")}</Label>
              <Input
                id="mcp-description"
                value={draft.description}
                onChange={(event) => setDraft({ ...draft, description: event.target.value })}
              />
            </div>
            <div className="grid gap-1.5">
              <Label>{t("unifiedGateway.mcp.fieldTransport")}</Label>
              <Select
                value={draft.transport}
                onValueChange={(value) =>
                  setDraft({ ...draft, transport: value as api.McpTransport })
                }
              >
                <SelectTrigger>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {TRANSPORTS.map((transport) => (
                    <SelectItem key={transport} value={transport}>
                      {transport}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            {draft.transport === "stdio" ? (
              <>
                <div className="grid gap-1.5">
                  <Label htmlFor="mcp-command">{t("unifiedGateway.mcp.fieldCommand")}</Label>
                  <Input
                    id="mcp-command"
                    value={draft.command}
                    onChange={(event) => setDraft({ ...draft, command: event.target.value })}
                    placeholder="npx"
                    spellCheck={false}
                    autoComplete="off"
                  />
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="mcp-args">{t("unifiedGateway.mcp.fieldArgs")}</Label>
                  <Textarea
                    id="mcp-args"
                    value={argsText}
                    onChange={(event) => setArgsText(event.target.value)}
                    placeholder={"-y\n@modelcontextprotocol/server-filesystem"}
                    rows={3}
                    className="font-mono text-xs"
                    spellCheck={false}
                  />
                  <div className="text-[10.5px] text-muted-foreground">
                    {t("unifiedGateway.mcp.fieldArgsHint")}
                  </div>
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="mcp-env">{t("unifiedGateway.mcp.fieldEnv")}</Label>
                  <Textarea
                    id="mcp-env"
                    value={envText}
                    onChange={(event) => setEnvText(event.target.value)}
                    placeholder="KEY=VALUE"
                    rows={2}
                    className="font-mono text-xs"
                    spellCheck={false}
                  />
                </div>
              </>
            ) : (
              <>
                <div className="grid gap-1.5">
                  <Label htmlFor="mcp-url">{t("unifiedGateway.mcp.fieldUrl")}</Label>
                  <Input
                    id="mcp-url"
                    value={draft.url}
                    onChange={(event) => setDraft({ ...draft, url: event.target.value })}
                    placeholder="https://mcp.example.com/sse"
                    spellCheck={false}
                    autoComplete="off"
                  />
                </div>
                <div className="grid gap-1.5">
                  <Label htmlFor="mcp-headers">{t("unifiedGateway.mcp.fieldHeaders")}</Label>
                  <Textarea
                    id="mcp-headers"
                    value={headersText}
                    onChange={(event) => setHeadersText(event.target.value)}
                    placeholder="Authorization=Bearer ..."
                    rows={2}
                    className="font-mono text-xs"
                    spellCheck={false}
                  />
                </div>
              </>
            )}
            <label className="flex items-center justify-between gap-3 rounded-md border border-border/60 px-3 py-2 text-xs">
              <span>{t("unifiedGateway.mcp.enableServer")}</span>
              <Switch
                checked={draft.enabled}
                onCheckedChange={(checked) => setDraft({ ...draft, enabled: checked === true })}
              />
            </label>
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setEditorOpen(false)} disabled={busy}>
              {t("unifiedGateway.cancel")}
            </Button>
            <Button onClick={() => void saveServer()} disabled={busy}>
              {busy && <Loader2 className="animate-spin" />}
              {t("unifiedGateway.save")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  );
}