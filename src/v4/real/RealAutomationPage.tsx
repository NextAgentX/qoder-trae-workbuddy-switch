/**
 * 自动化（真实数据）—— R1 纯搬移自 src/v4/RealPages.tsx。
 */
import { useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { PlatformDestinationTabs, type GenericSection } from "../PlatformDestinationTabs";
import { useAsync } from "../useAsyncData";
import { WbNotificationsSection } from "../RealPlatformSections";
import { AutoRulesPanel, AutoRunsPanel } from "../features/policies/AutomationPoliciesPanels";
import { useV4Policies } from "../features/policies/useV4Policies";
import { LoadState, Switch, rec, pick, fmtBytes, fmtTs } from "./real-shared";

export function RealAutomationPage() {
  const sched = useAsync(() => api.getScheduleConfig());
  const backupCfg = useAsync(() => api.getAutoBackupConfig());
  const backups = useAsync(() => api.listAutoBackups());
  const policies = useV4Policies();
  const [busy, setBusy] = useState(false);
  const sc = sched.data;
  const bc = backupCfg.data;

  const enabledTasks = sc ? [
    ["WorkBuddy 签到", sc.checkin_enabled, sc.checkin_times],
    ["WorkBuddy 旅行", sc.travel_enabled, sc.travel_times],
    ["活跃上报", sc.activity_enabled, sc.activity_times],
    ["Token 保活", sc.keepalive_enabled, sc.keepalive_times],
    ["夜猫子", sc.cat_enabled, sc.cat_times],
    ["Trae 签到", sc.trae_checkin_enabled, sc.trae_checkin_times],
    ["Trae JWT 续期", sc.trae_jwt_refresh_enabled, sc.trae_jwt_refresh_times],
    ["Qoder 签到", sc.qoder_checkin_enabled, sc.qoder_checkin_times],
    ["Qoder 保活", sc.qoder_keepalive_enabled, sc.qoder_keepalive_times],
  ].filter((t) => Boolean(t[1])) : [];

  async function toggleBackup() {
    if (!bc) return;
    setBusy(true);
    try { await api.saveAutoBackupConfig({ ...bc, enabled: !bc.enabled }); await backupCfg.reload(); toast(!bc.enabled ? "自动备份已开启" : "自动备份已关闭"); }
    catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(false); }
  }

  const rulesNode = (
    <div className="stack">
      <div className="notice">真实定时任务与备份配置如下；「条件 → 动作」规则与运行历史在「自动化规则」分区（本机 v4-policies.json 持久化，离线试跑不触发真实任务），通知渠道在「通知渠道」分区。各 Agent 分区另提供 WorkBuddy / Trae / Qoder / 豆包签到与定时策略。</div>
      <section className="card">
        <div className="card-head"><h3>内核定时任务总览</h3><span className="card-sub">来自 get_schedule_config</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void sched.reload()}>刷新</button></div>
        <LoadState loading={sched.loading} error={sched.error} />
        {sc ? (
          <>
            <div className="kv"><span className="k">已启用任务</span><span className="v">{enabledTasks.length} / 9 类</span></div>
            {enabledTasks.length ? (
              <div className="tbl-wrap"><table className="tbl"><thead><tr><th>任务</th><th>执行时点</th></tr></thead><tbody>
                {enabledTasks.map(([label, , times]) => <tr key={String(label)}><td>{String(label)}</td><td className="mono">{(times as string[]).join("、") || "—"}</td></tr>)}
              </tbody></table></div>
            ) : <div className="tiny">当前没有启用任何定时任务；可在上方 Agent 分区中配置。</div>}
          </>
        ) : null}
      </section>
      <section className="card">
        <div className="card-head"><h3>自动备份</h3><span className={`chip ${bc?.enabled ? "ok" : ""}`}>{bc?.enabled ? "已启用" : "已关闭"}</span></div>
        <LoadState loading={backupCfg.loading} error={backupCfg.error} />
        {bc ? (
          <div className="kv"><span className="k">启用自动备份<div className="tiny" style={{ fontWeight: 400 }}>来自 auto_backup_config</div></span><span className="v"><Switch on={bc.enabled} label="自动备份" disabled={busy} onChange={() => void toggleBackup()} /></span></div>
        ) : null}
      </section>
    </div>
  );

  const runsNode = (
    <section className="card">
      <div className="card-head"><h3>自动备份记录</h3><span className="card-sub">来自 list_auto_backups</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void backups.reload()}>刷新</button></div>
      <LoadState loading={backups.loading} error={backups.error} />
      {backups.data ? ((backups.data.backups ?? []).length ? (
        <div className="tbl-wrap"><table className="tbl"><thead><tr><th>文件名</th><th>时间</th><th>大小</th></tr></thead><tbody>
          {(backups.data.backups as unknown[]).map((b, i) => {
            const br = rec(b);
            const ts = br.modifiedAt ?? br.createdAt ?? br.created_at ?? br.ts ?? br.time ?? br.mtime;
            const size = Number(br.sizeBytes ?? br.size ?? br.bytes);
            const kind = typeof br.kind === "string" ? br.kind : "";
            return (
              <tr key={i}>
                <td className="mono tiny">{pick(b, ["fileName", "filename", "name", "file"])}{kind === "auto" ? "" : <span className="chip outline" style={{ marginLeft: 6 }}>{kind === "preImport" ? "导入前备份" : kind || "备份"}</span>}{br.encrypted === true ? <span className="chip ok" style={{ marginLeft: 6 }}>已加密</span> : null}</td>
                <td className="tiny">{fmtTs(ts)}</td>
                <td className="tiny">{Number.isFinite(size) ? fmtBytes(size) : "—"}</td>
              </tr>
            );
          })}
        </tbody></table></div>
      ) : <div className="empty" style={{ padding: 20 }}><p>还没有自动备份记录。</p></div>) : null}
      <div className="notice" style={{ marginTop: 10 }}>运行历史（签到 / 轮换 / 通知日志）分别在对应 Agent 分区与通知中心查看；「条件→动作」规则运行历史尚未接入 v4 后端。</div>
    </section>
  );

  const generic: GenericSection[] = [
    { id: "auto-rules", label: "自动化规则", node: <AutoRulesPanel api={policies} /> },
    { id: "auto-runs", label: "规则运行历史", node: <AutoRunsPanel api={policies} /> },
    { id: "notify", label: "通知渠道", node: <WbNotificationsSection /> },
    { id: "rules", label: "内核任务与备份", node: rulesNode },
    { id: "runs", label: "备份记录", node: runsNode },
  ];
  return (
    <PlatformDestinationTabs dest="automation" eyebrow="自动化" title="自动化" subtitle="按 Agent 管理定时任务与签到策略；通用规则不受影响。" generic={generic} />
  );
}
