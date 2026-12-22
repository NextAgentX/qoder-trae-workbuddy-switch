import { useCallback, useEffect, useState } from "react";
import { Loader2, RefreshCw, ShieldCheck, Trash2, Undo2, Zap } from "lucide-react";
import { toast } from "sonner";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  agentWiringCleanupLegacy,
  applyAgentWiring,
  getAgentWiringStatus,
  isDesktop,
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
  buildWiringModels,
  modelPlanLabelKey,
  probeClassLabelKey,
  rootUrlOf,
  wiringCleanupEntryVisible,
  wiringStatusLabelKey,
} from "@/lib/agent-wiring";
import { cn } from "@/lib/utils";

/**
 * 方向 D · 客户端接入向导（接入面板）。
 *
 * ## 职责边界
 *
 * 只把本网关的端点 / Key / 模型写进接入向导覆盖的客户端**官方配置入口**
 * （目标清单以后端 `WIRING_TARGETS` 为准），并提供预检、一键接入、还原、测通。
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

type BusyAction = "plan" | "apply" | "restore" | "test" | "revoke" | "cleanup-legacy" | null;

/** dsh 旧条目清理的行内反馈（成功计数 / 幂等空操作 / 失败错误三态，不把空操作伪装成成功）。 */
type CleanupFeedback =
  | { kind: "success"; message: string }
  | { kind: "empty"; message: string }
  | { kind: "error"; message: string };

export function AgentWiringGuide({
  baseUrl,
  apiKey,
  key = "",
  model,
  className,
}: {
  baseUrl: string;
  /**
   * 本网关 Key 明文。**必须用 `apiKey` 传入**：`key` 是 React 保留 prop，JSX 上的 `key=` 不会进入
   * props（父级曾误用 `key={activePlaintextKey}` 导致写入按钮恒置灰）。保留 `key` 仅为兼容旧调用方。
   */
  apiKey?: string;
  /** @deprecated 用 `apiKey`；仅当 `apiKey` 未传时回退（普通对象调用方可用）。 */
  key?: string;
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
  const [cleanupFeedback, setCleanupFeedback] = useState<Record<string, CleanupFeedback>>({});

  const desired = {
    baseUrl: baseUrl.trim(),
    rootUrl: rootUrlOf(baseUrl),
    key: (apiKey ?? key).trim(),
    model: model.trim(),
  };
  const canWrite = desired.key.length > 0 && desired.baseUrl.length > 0;

  // v17：把该目标已绑定 Key 的模型白名单（台账 string[]）归一为 models 载荷；
  // 无模型时传 undefined，core 回落单 model。reasoningEfforts 需网关目录对象，向导暂只有 id。
  const desiredFor = (targetId: string) => {
    const models = buildWiringModels(
      (boundKeys[targetId] ?? []).flatMap((item) => item.models ?? []),
    );
    return { ...desired, models: models.length > 0 ? models : undefined };
  };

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
      const plan = await planAgentWiring(targetId, desiredFor(targetId));
      setPlans((prev) => ({ ...prev, [targetId]: plan }));
    });

  const handleApply = (targetId: string, name: string) =>
    void run(targetId, "apply", async () => {
      if (!window.confirm(t("shared.wiring.apply.confirm", { name }))) return;
      await applyAgentWiring(targetId, desiredFor(targetId));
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

  // v17 显式清理 dsh 旧命名条目（仅 desktop 入口可见）。二次确认说明范围与口径；
  // core 幂等空操作也返回 cleaned:true，故按 removedCount 区分「已清理 N 项」与「无旧条目」。
  const handleCleanupLegacy = (targetId: string) => {
    if (busy[targetId]) return;
    if (!window.confirm(t("shared.wiring.cleanup.confirm"))) return;
    setBusy((prev) => ({ ...prev, [targetId]: "cleanup-legacy" }));
    setCleanupFeedback((prev) => {
      const next = { ...prev };
      delete next[targetId];
      return next;
    });
    void (async () => {
      try {
        const report = await agentWiringCleanupLegacy(targetId, {
          routes: true,
          refs: true,
          env: true,
        });
        if (report.removedCount > 0) {
          const doneMessage = t("shared.wiring.cleanup.done", { count: report.removedCount });
          // 清理后 refresh 会让入口按 legacy.detected=false 隐藏，成功反馈同时走 toast 留存。
          toast.success(doneMessage);
          setCleanupFeedback((prev) => ({
            ...prev,
            [targetId]: {
              kind: "success",
              message: doneMessage,
            },
          }));
        } else {
          setCleanupFeedback((prev) => ({
            ...prev,
            [targetId]: { kind: "empty", message: t("shared.wiring.cleanup.empty") },
          }));
        }
        // 清理后刷新状态，legacy 报告 / 漂移徽章随之变化。
        await refresh();
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        setCleanupFeedback((prev) => ({
          ...prev,
          [targetId]: { kind: "error", message },
        }));
        toast.error(message);
      } finally {
        setBusy((prev) => ({ ...prev, [targetId]: null }));
      }
    })();
  };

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
          // v17.2：清理入口仅在 desktop 且后端明确探测到 dsh 旧条目（legacy.detected=true）
          // 时渲染；无旧条目 / 状态缺失 / 非 desktop 一律隐藏，不再常驻。
          const cleanupVisible =
            meta.id === "dsh" && isDesktop() && wiringCleanupEntryVisible(status?.legacy);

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

              {/* v17.2：dsh 旧 buddy 路由 / 旧 Key 显式清理入口。仅桌面宿主且
                  legacy.detected=true 时渲染（web/demo 无本机配置写权限；无旧条目不常驻）。 */}
              {cleanupVisible && (
                <div
                  className="flex flex-col gap-1.5 rounded-md border border-dashed p-2.5"
                  data-wiring-cleanup={meta.id}
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <Button
                      variant="outline"
                      size="sm"
                      className="h-7 px-2 text-xs"
                      disabled={busyNow}
                      onClick={() => handleCleanupLegacy(meta.id)}
                    >
                      {currentBusy === "cleanup-legacy" ? (
                        <Loader2 className="size-3.5 animate-spin" />
                      ) : (
                        <Trash2 className="size-3.5" />
                      )}
                      {t("shared.wiring.cleanup.action")}
                    </Button>
                    <span className="text-[11px] leading-relaxed text-muted-foreground">
                      {t("shared.wiring.cleanup.hint")}
                    </span>
                  </div>
                  {cleanupFeedback[meta.id] && (
                    <p
                      role="status"
                      className={cn(
                        "text-xs",
                        cleanupFeedback[meta.id].kind === "error"
                          ? "text-destructive"
                          : cleanupFeedback[meta.id].kind === "success"
                            ? "text-success"
                            : "text-muted-foreground",
                      )}
                    >
                      {cleanupFeedback[meta.id].message}
                    </p>
                  )}
                </div>
              )}
            </div>
          );
        })}
      </CardContent>
    </Card>
  );
}
