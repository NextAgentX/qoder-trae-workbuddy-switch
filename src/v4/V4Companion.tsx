import { useV4Store, type V4Dest } from "./store";
import type { V4Account } from "./useAccountsData";

export function V4Companion({
  accounts, gwRunning, navigate,
}: { accounts: V4Account[]; gwRunning: boolean; navigate: (dest: V4Dest) => void }) {
  const companion = useV4Store((s) => s.companion);
  const set = useV4Store((s) => s.set);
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
      <div className="companion-row">今日请求<b>{gwRunning ? "1,284" : "0"}</b></div>
      <div className="companion-row">临期积分<b>{soonCredits || 0}{expiring.length ? ` · ${expiring.length} 个账号` : ""}</b></div>
      <div className="companion-row">在池账号<b>{accounts.length} / {accounts.length}</b></div>
      <div className="companion-foot">
        <button type="button" className="btn sm" data-act="nav|overview" onClick={() => navigate("overview")}>打开概览</button>
        <button type="button" className="btn sm ghost" data-act="overview-sim" onClick={() => { set({ routeTab: "sim" }); navigate("routing"); }}>What-if 仿真</button>
        <button type="button" className="btn sm ghost" data-act="nav|accounts" onClick={() => navigate("accounts")}>账号</button>
      </div>
    </div>
  );
}