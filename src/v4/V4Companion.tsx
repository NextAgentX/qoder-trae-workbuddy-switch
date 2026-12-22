import { useMemo } from "react";

import * as api from "@/lib/api";
import { useGatewayStore } from "@/stores/gateway";
import { useV4Store, type V4Dest } from "./store";
import type { V4Account } from "./useAccountsData";

export function V4Companion({
  accounts, gwRunning, navigate,
}: { accounts: V4Account[]; gwRunning: boolean; navigate: (dest: V4Dest) => void }) {
  const companion = useV4Store((s) => s.companion);
  const set = useV4Store((s) => s.set);
  const demo = api.isDemoMode();
  const gwLogs = useGatewayStore((s) => s.logs);
  const gwLastLoadedAt = useGatewayStore((s) => s.lastLoadedAt);

  // A1-05：demo 保持原夹具；真实模式复用网关当日请求日志口径（与 GatewayPage todayStats 一致），
  // 网关数据尚未加载时显示「—」，不造假数字。
  const todayRequests = useMemo(() => {
    if (demo) return gwRunning ? "1,284" : "0";
    if (!gwLastLoadedAt) return "—";
    const start = new Date();
    start.setHours(0, 0, 0, 0);
    const startMs = start.getTime();
    const count = gwLogs.filter((l) => l.ts >= startMs && l.ts < startMs + 86_400_000).length;
    return String(count);
  }, [demo, gwRunning, gwLogs, gwLastLoadedAt]);

  // 在池账号按真实账号状态派生：需重登 / 冷却中 / 标记需处理的不计入可用池；无账号数据显「—」。
  const poolText = useMemo(() => {
    if (demo) return `${accounts.length} / ${accounts.length}`;
    if (!accounts.length) return "—";
    const usable = accounts.filter((a) => !a.needsRelogin && !a.cooling && a.state !== "需处理").length;
    return `${usable} / ${accounts.length}`;
  }, [demo, accounts]);

  if (!companion) return null;
  const expiring = accounts.filter((a) => a.state === "临期" || a.tone === "warn");
  const soonCredits = expiring.reduce((sum, a) => sum + (Number(a.credits.replace(/,/g, "")) || 0), 0);
  return (
    <div className="companion" role="complementary" aria-label="桌面悬浮窗" data-testid="v4-companion">
      <div className="companion-head">
        <span className={`chip ${gwRunning ? "ok" : "bad"}`} style={{ padding: "1px 6px" }}>{gwRunning ? "网关运行中" : "网关已停止"}</span>
        <span className="grow" />
        <button type="button" className="icon-btn" data-act="toggle-companion" aria-label="关闭悬浮窗" onClick={() => set({ companion: false })}>×</button>
      </div>
      <div className="companion-row">平台范围<b>全部平台（WorkBuddy · Trae · Qoder · 外部）</b></div>
      <div className="companion-row">今日请求<b>{todayRequests}</b></div>
      <div className="companion-row">临期积分<b>{soonCredits || 0}{expiring.length ? ` · ${expiring.length} 个账号` : ""}</b></div>
      <div className="companion-row">在池账号<b>{poolText}</b></div>
      <div className="companion-foot">
        <button type="button" className="btn sm" data-act="nav|overview" onClick={() => navigate("overview")}>打开概览</button>
        <button type="button" className="btn sm ghost" data-act="overview-sim" onClick={() => { set({ routeTab: "sim" }); navigate("routing"); }}>What-if 仿真</button>
        <button type="button" className="btn sm ghost" data-act="nav|accounts" onClick={() => navigate("accounts")}>账号</button>
      </div>
    </div>
  );
}
