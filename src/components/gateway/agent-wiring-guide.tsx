import { useCallback, useEffect, useState } from "react";
import { Loader2, RefreshCw, ShieldCheck, Undo2, Zap } from "lucide-react";
import { toast } from "sonner";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  applyAgentWiring,
  getAgentWiringStatus,
  listUnifiedApiKeys,
  planAgentWiring,
  restoreAgentWiring,
  revokeUnifiedApiKey,
  testAgentWiring,
  type ProbeOutcome,
  type UnifiedApiKeyView,
  type WiringPlanReport,
  type WiringTargetStatus,
} from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { TranslationKey } from "@/locales/zh";
import {
  WIRING_TARGETS,
  modelPlanLabelKey,
  probeClassLabelKey,
  rootUrlOf,
  wiringStatusLabelKey,
} from "@/lib/agent-wiring";
import { cn } from "@/lib/utils";

/**
 * 方向 D · 客户端接入向导（接入面板）。
 *
 * ## 职责边界
 *
 * 只把本网关的端点 / Key / 模型写进首批 4 个 Agent 客户端的**官方配置入口**
 * （Claude Code / Codex / opencode / DSH），并提供预检、一键接入、还原、测通。
 * 写操作的备份 / 回读校验 / 失败回滚 / 漂移判定都在 core 侧；本组件只取数、
 * 渲染状态、把用户动作转给命令面，**不在前端拼配置文件**。
 *
 * ## 期望值由父级注入
 *
 * 端点 / Key / 模型从网关页上下文传入（`baseUrl` / `key` / `model`）。Key 明文台账
 * 属 D3 后续迭代；拿不到明文时接入 / 测通按钮置灰并提示，不编造 Key。
 *
 * ## 状态口径
 *
 * 状态串来自后端 `verify`：`wired` / `drifted` / `not-wired` / `parse-failed`；
 * 测通结论来自后端极小补全探测：`ok` / `auth_failed` / `quota_exceeded` /
 * `model_not_found` / `unreachable`。映射键见 `lib/agent-wiring`。
 */

/** 状态 → 徽章变体。 */
function badgeVariant(status: WiringTargetStatus["status"]): "success" | "warning" | "destructive" | "secondary" {
  switch (status) {
    case "wired":
      return "success";
    case "drifted":
      return "warning";
    case "parse-failed":
      return "destructive";
    case "not-wired":
    default:
      return "secondary";
  }
}

type BusyAction = "plan" | "apply" | "restore" | "test" | "revoke" | null;

export function AgentWiringGuide({
  baseUrl,
  key,
  model,
  className,
}: {
  baseUrl: string;
  key: string;
  model: string;
  className?: string;
}) {
  const t = useT();
  /* 状态 / 测通分类的词条键由纯函数按枚举返回 string；这里收窄回 TranslationKey。 */
  const tk = (key: string) => t(key as TranslationKey);
  const [statuses, setStatuses] = useState<WiringTargetStatus[]>([]);
  const [plans, setPlans] = useState<Record<string, WiringPlanReport>>({});
  const [probes, setProbes] = useState<Record<string, ProbeOutcome>>({});
  const [boundKeys, setBoundKeys] = useState<Record<string, UnifiedApiKeyView[]>>({});
  const [busy, setBusy] = useState<Record<string, BusyAction>>({});

  const desired = {
    baseUrl: baseUrl.trim(),
    rootUrl: rootUrlOf(baseUrl),
    key: key.trim(),
    model: model.trim(),
  };
  const canWrite = desired.key.length > 0 && desired.baseUrl.length > 0;

  const refresh = useCallback(async () => {
    try {
      const [result, keys] = await Promise.all([getAgentWiringStatus(), listUnifiedApiKeys()]);
      setStatuses(result.targets);
      const grouped: Record<string, UnifiedApiKeyView[]> = {};
      for (const key of keys.keys) {
        const client = key.client ?? null;
        if (client) {
          grouped[client] = [...(grouped[client] ?? []), key];
        }
      }
      setBoundKeys(grouped);
    } catch (error) {
      toast.error(error instanceof Error ? error.message : String(error));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const statusOf = (targetId: string): WiringTargetStatus | undefined =>
    statuses.find((item) => item.target === targetId);

  const run = async (
    targetId: string,
    action: Exclude<BusyAction, null>,
    fn: () => Promise<unknown>,
  ) => {
    setBusy((prev) => ({ ...prev, [targetId]: action }));
    try {
      await fn();
    } catch (error) {
      toast.error(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy((prev) => ({ ...prev, [targetId]: null }));
    }
  };

  const handlePlan = (targetId: string) =>
    void run(targetId, "plan", async () => {
      const plan = await planAgentWiring(targetId, desired);
      setPlans((prev) => ({ ...prev, [targetId]: plan }));
    });

  const handleApply = (targetId: string, name: string) =>
    void run(targetId, "apply", async () => {
      if (!window.confirm(t("shared.wiring.apply.confirm", { name }))) return;
      await applyAgentWiring(targetId, desired);
      await refresh();
    });

  const handleRestore = (targetId: string) =>
    void run(targetId, "restore", async () => {
      if (!window.confirm(t("shared.wiring.restore.confirm"))) return;
      await restoreAgentWiring(targetId);
      setProbes((prev) => {
        const next = { ...prev };
        delete next[targetId];
        return next;
      });
      await refresh();
    });

  const handleTest = (targetId: string) =>
    void run(targetId, "test", async () => {
      const outcome = await testAgentWiring(desired.rootUrl, desired.key, desired.model);
      setProbes((prev) => ({ ...prev, [targetId]: outcome }));
    });

  const handleRevokeKey = (targetId: string, keyId: string) =>
    void run(targetId, "revoke", async () => {
      if (!window.confirm(t("shared.wiring.key.revokeConfirm"))) return;
      await revokeUnifiedApiKey(keyId);
      await refresh();
    });

  return (
    <Card className={className}>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <ShieldCheck className="size-4" />
          {t("shared.wiring.title")}
        </CardTitle>
        <p className="text-xs text-muted-foreground">{t("shared.wiring.subtitle")}</p>
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        {WIRING_TARGETS.map((meta) => {
          const status = statusOf(meta.id);
          const probe = probes[meta.id];
          const plan = plans[meta.id];
          const currentBusy = busy[meta.id] ?? null;
          const busyNow = currentBusy !== null;
          const statusValue = status?.status ?? "not-wired";
          const activeBoundKeys = (boundKeys[meta.id] ?? []).filter((key) => !key.revoked);
          const isDrifted = statusValue === "drifted";

          return (
            <div
              key={meta.id}
              className="flex flex-col gap-2 rounded-lg border p-3"
              data-wiring-target={meta.id}
            >
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-sm font-medium">{meta.name}</span>
                <Badge variant={badgeVariant(statusValue)}>
                  {tk(wiringStatusLabelKey(statusValue))}
                </Badge>
                <span className="ml-auto font-mono text-[11px] text-muted-foreground">
                  {meta.pathRel.join("/")}
                </span>
              </div>

              {isDrifted && (
                <p className="text-xs text-warning">{t("shared.wiring.drift.hint")}</p>
              )}

              {activeBoundKeys.map((key) => {
                const planLabel = modelPlanLabelKey(key.modelPlan);
                const revoking = currentBusy === "revoke";
                return (
                  <div key={key.id} className="flex flex-wrap items-center gap-2 text-xs">
                    <Badge variant="secondary">
                      {key.prefix}••••••••{key.suffix}
                    </Badge>
                    {planLabel ? (
                      <Badge variant="outline" className="rounded-md">
                        {tk(planLabel)}
                      </Badge>
                    ) : null}
                    {/* 绑定模型清单：空 ⇒ 不限；按该 Key 绑定的 models 展示，不混入其他客户端。 */}
                    {(key.models ?? []).map((model) => (
                      <Badge key={model} variant="secondary" className="rounded-md font-mono">
                        {model}
                      </Badge>
                    ))}
                    <Button
                      variant="ghost"
                      size="sm"
                      className="h-6 px-2 text-xs text-destructive"
                      disabled={revoking}
                      onClick={() => handleRevokeKey(meta.id, key.id)}
                    >
                      {revoking && <Loader2 className="size-3.5 animate-spin" />}
                      {t("shared.wiring.key.revoke")}
                    </Button>
                  </div>
                );
              })}

              {plan && (
                <div className="flex flex-col gap-1 text-xs text-muted-foreground">
                  {plan.entries.map((entry) => (
                    <div key={entry.key} className="flex gap-2 font-mono">
                      <span
                        className={cn(
                          entry.state === "same"
                            ? "text-muted-foreground"
                            : "text-warning",
                        )}
                      >
                        {entry.key}
                      </span>
                      <span className="truncate">
                        {entry.state === "added" ? "→" : "⇄"} {String(entry.desired)}
                      </span>
                    </div>
                  ))}
                </div>
              )}

              {probe && (
                <p
                  className={cn(
                    "text-xs",
                    probe.class === "ok" ? "text-success" : "text-destructive",
                  )}
                >
                  {tk(probeClassLabelKey(probe.class))}
                  {probe.message ? `：${probe.message}` : ""}
                </p>
              )}

              <div className="flex flex-wrap items-center gap-2">
                <Button
                  variant="outline"
                  size="sm"
                  disabled={busyNow || !canWrite}
                  onClick={() => handlePlan(meta.id)}
                >
                  {currentBusy === "plan" ? <Loader2 className="size-3.5 animate-spin" /> : null}
                  {t("shared.wiring.action.plan")}
                </Button>
                <Button
                  size="sm"
                  disabled={busyNow || !canWrite}
                  onClick={() => handleApply(meta.id, meta.name)}
                >
                  {currentBusy === "apply" ? <Loader2 className="size-3.5 animate-spin" /> : <Zap className="size-3.5" />}
                  {isDrifted ? t("shared.wiring.action.repair") : t("shared.wiring.action.apply")}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={busyNow}
                  onClick={() => handleRestore(meta.id)}
                >
                  {currentBusy === "restore" ? <Loader2 className="size-3.5 animate-spin" /> : <Undo2 className="size-3.5" />}
                  {t("shared.wiring.action.restore")}
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={busyNow || !canWrite}
                  onClick={() => handleTest(meta.id)}
                >
                  {currentBusy === "test" ? <Loader2 className="size-3.5 animate-spin" /> : <RefreshCw className="size-3.5" />}
                  {t("shared.wiring.action.test")}
                </Button>
              </div>
            </div>
          );
        })}
      </CardContent>
    </Card>
  );
}
