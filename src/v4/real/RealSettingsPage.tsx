/**
 * 设置（真实偏好）—— R1 纯搬移自 src/v4/RealPages.tsx。
 */
import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";
import { useShallow } from "zustand/react/shallow";

import * as api from "@/lib/api";
import type { AppPrefs } from "@/lib/types/system";
import { IFDIAN_URL } from "@/lib/donate";
import { useAccountsStore } from "@/stores/accounts";
import { PageHead } from "../ui";
import { useV4Store } from "../store";
import { useAsync } from "../useAsyncData";
import { CompactModePanel } from "../features/policies/SettingsCompactPanel";
import { LoadState, Switch, pick } from "./real-shared";

export function RealSettingsPage() {
  const store = useV4Store(
    useShallow((s) => ({ theme: s.theme, sidebarCollapsed: s.sidebarCollapsed, companion: s.companion, set: s.set })),
  );
  const version = useAccountsStore((s) => s.status?.version ?? s.global.status?.version ?? "");
  const prefs = useAsync(() => api.getAppPrefs());
  const launch = useAsync(() => api.getLaunchAtLoginEnabled());
  const manifests = useAsync(() => api.listPlatformManifests());
  const cat = useAsync(() => api.listPlugins());
  const backup = useAsync(() => api.getAutoBackupConfig());
  const [busy, setBusy] = useState<string | null>(null);
  const [updateMsg, setUpdateMsg] = useState<string | null>(null);

  async function savePrefs(patch: Partial<AppPrefs>) {
    if (!prefs.data) return;
    setBusy("prefs");
    try { const res = await api.setAppPrefs({ ...prefs.data, ...patch }); prefs.setData(res); toast("应用偏好已保存"); }
    catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(null); }
  }
  async function toggleLaunch() {
    if (launch.data == null) return;
    setBusy("launch");
    try { const res = await api.setLaunchAtLoginEnabled(!launch.data); launch.setData(res); toast(res ? "已开启开机自启" : "已关闭开机自启"); }
    catch (e) { toast(`操作失败：${api.asError(e)}`); } finally { setBusy(null); }
  }
  async function toggleBackup() {
    if (!backup.data) return;
    setBusy("backup");
    try { const res = await api.saveAutoBackupConfig({ ...backup.data, enabled: !backup.data.enabled }); backup.setData(res); toast(res.enabled ? "自动备份已开启" : "自动备份已关闭"); }
    catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(null); }
  }
  async function exportBackup() {
    setBusy("backup-export");
    try {
      const env = await api.exportBackup({ scopes: {}, includesCredentials: false });
      const blob = new Blob([JSON.stringify(env, null, 2)], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `buddy-switch-backup-${new Date().toISOString().slice(0, 10)}.json`;
      document.body.appendChild(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
      toast("已导出全局备份（凭据已剥离，导入后需重新登录）");
    } catch (e) {
      toast(`导出失败：${api.asError(e)}`);
    } finally { setBusy(null); }
  }
  async function checkUpdate() {
    setBusy("update"); setUpdateMsg(null);
    try {
      const res = await api.checkUpdate();
      setUpdateMsg(pick(res, ["message", "status", "latestVersion", "latest", "version", "error"], JSON.stringify(res).slice(0, 180)));
      toast("已检查更新");
    } catch (e) { const msg = api.asError(e); setUpdateMsg(msg); toast(`检查更新失败：${msg}`); } finally { setBusy(null); }
  }

  const navigate = useNavigate();
  const appPrefs = prefs.data;
  const manifestList = manifests.data ?? [];
  const plugins = cat.data?.plugins ?? [];

  return (
    <div data-role="settings-page">
      <PageHead eyebrow="系统" title="全局设置" subtitle="管理外观、启动等应用级偏好。" actions={<span className="chip outline">应用级 · 对全部平台生效</span>} />
      <div className="grid cols-2">
        <section className="card">
          <div className="card-head"><h3>外观</h3></div>
          <div className="kv"><span className="k">主题</span><span className="v"><button type="button" className="btn sm" data-write="" data-act="toggle-theme" onClick={() => store.set({ theme: store.theme === "dark" ? "light" : "dark" })}>{store.theme === "dark" ? "深色" : "浅色"} · 点击切换</button></span></div>
          <div className="kv"><span className="k">界面语言</span><span className="v">简体中文</span></div>
          <div className="kv"><span className="k">左侧导航</span><span className="v"><button type="button" className="btn sm" data-write="" data-act="toggle-sidebar" onClick={() => store.set({ sidebarCollapsed: !store.sidebarCollapsed })}>{store.sidebarCollapsed ? "展开侧栏" : "折叠为图标栏"}</button></span></div>
          <div className="kv"><span className="k">桌面悬浮窗<div className="tiny" style={{ fontWeight: 400 }}>显示网关状态 / 今日请求 / 临期积分的小卡片</div></span><span className="v"><Switch on={store.companion} label="桌面悬浮窗" onChange={() => store.set({ companion: !store.companion })} /></span></div>
          <div className="v4-note" style={{ padding: "8px 0 0" }}>Agent 插件与功能插件的开关统一在「扩展」页；这里只保留应用级外观偏好。</div>
        </section>

        <CompactModePanel />

        <section className="card">
          <div className="card-head"><h3>启动与更新</h3><span className="card-sub">真实读写 app_prefs / 开机自启</span></div>
          <LoadState loading={prefs.loading} error={prefs.error} />
          <LoadState loading={launch.loading} error={launch.error} />
          {appPrefs ? (
            <>
              <div className="kv"><span className="k">关闭窗口时最小化到托盘<div className="tiny" style={{ fontWeight: 400 }}>close_to_tray</div></span><span className="v"><Switch on={appPrefs.close_to_tray} label="最小化到托盘" disabled={busy === "prefs"} onChange={() => void savePrefs({ close_to_tray: !appPrefs.close_to_tray })} /></span></div>
              <div className="kv"><span className="k">账号授权默认在应用内完成<div className="tiny" style={{ fontWeight: 400 }}>auth_in_app</div></span><span className="v"><Switch on={appPrefs.auth_in_app} label="应用内授权" disabled={busy === "prefs"} onChange={() => void savePrefs({ auth_in_app: !appPrefs.auth_in_app })} /></span></div>
            </>
          ) : null}
          {launch.data != null ? (
            <div className="kv"><span className="k">开机自启<div className="tiny" style={{ fontWeight: 400 }}>登录系统后自动启动应用与托盘</div></span><span className="v"><Switch on={launch.data} label="开机自启" disabled={busy === "launch"} onChange={() => void toggleLaunch()} /></span></div>
          ) : null}
        </section>

        <section className="card">
          <div className="card-head"><h3>配置与扩展去哪了？</h3><span className="card-sub">在对象旁边改；Agent 不是顶栏全局上下文</span></div>
          <div className="kv"><span className="k">账号与登录</span><span className="v">账号页（Agent 筛选 / 分组）</span></div>
          <div className="kv"><span className="k">签到与积分</span><span className="v">概览行动 + 账号页 + 自动化 › Agent 分区</span></div>
          <div className="kv"><span className="k">网关 / 路由</span><span className="v">网关 · 路由（全局统一，Agent 差异用规则条件）</span></div>
          <div className="kv"><span className="k">项目配置（profile 控制面）</span><span className="v">配置与接入 › 通用能力 › 项目配置 <button type="button" className="btn sm" data-act="nav|config" onClick={() => navigate("/v4/config")}>前往配置页</button></span></div>
          <div className="kv"><span className="k">客户端接入 / MCP</span><span className="v">配置与接入 › 通用能力（客户端接入 / 内容库 / 预设包）</span></div>
          <div className="kv"><span className="k">Agent 专属配置</span><span className="v">配置与接入 › 顶部 Agent 选择（WorkBuddy / Trae / Qoder）</span></div>
          <div className="kv"><span className="k">通知渠道 / 自动化</span><span className="v">自动化 › 通用能力（规则 / 通知渠道 / 运行历史）+ Agent 分区</span></div>
          <div className="kv"><span className="k">隐私诊断 / 日志 / 存储</span><span className="v">隐私与安全 › Agent 分区（只列有诊断 / 日志的 Agent）</span></div>
          <div className="kv"><span className="k">危险操作</span><span className="v">隐私与安全 › 通用能力 › 危险操作 <button type="button" className="btn sm" data-act="nav|trust-danger" onClick={() => { const st = useV4Store.getState(); st.set({ v4Tabs: { ...st.v4Tabs, trust: "gen:danger" } }); navigate("/v4/trust"); }}>前往安全页</button></span></div>
          <div className="kv"><span className="k">插件开关</span><span className="v">扩展页（Agent 插件 + 功能插件） <button type="button" className="btn sm" data-act="nav|plugins" onClick={() => navigate("/v4/plugins")}>前往扩展页</button></span></div>
          <div className="kv"><span className="k">边界说明</span><span className="v"><button type="button" className="btn sm ghost" data-act="open-axes" onClick={() => store.set({ drawer: { type: "axes" } })}>Agent、配置与扩展有什么区别？</button></span></div>
          <div className="kv"><span className="k">个人覆写层（store_dir/profile.local.json）</span><span className="v">由后端落盘到本机 store_dir/profile.local.json（不进入 Git） <button type="button" className="btn sm" data-act="open-profile-local" onClick={() => store.set({ drawer: { type: "profile-local" } })}>查看个人覆写层</button></span></div>
        </section>

        <section className="card">
          <div className="card-head"><h3>Agent 插件与功能插件</h3><span className="card-sub">真实 manifest 与插件状态 · 开关在「扩展」页</span><span className="grow" /><button type="button" className="btn sm" data-act="nav|plugins" onClick={() => navigate("/v4/plugins")}>前往扩展页</button><button type="button" className="btn sm ghost" data-act="open-design-notes" onClick={() => store.set({ drawer: { type: "design-notes" } })}>查看边界</button><button type="button" className="btn sm ghost" onClick={() => { void manifests.reload(); void cat.reload(); }}>刷新</button></div>
          <LoadState loading={manifests.loading} error={manifests.error} />
          {manifestList.length ? manifestList.map((m) => (
            <div className="kv" key={m.id}><span className="k">{m.displayName}</span><span className="v"><span className="chip ok">已注册</span>{m.scopes.join(" / ")} · {m.capabilities.length} 项能力</span></div>
          )) : (manifests.data ? <div className="tiny">未返回 Agent 插件清单。</div> : null)}
          <div className="kv"><span className="k">插件目录</span><span className="v">{cat.data ? `${plugins.length} 个（启用 ${plugins.filter((p) => p.enabled).length}）` : "读取中…"}</span></div>
          <div className="v4-note" style={{ padding: "8px 0 0" }}>Agent 插件不持有凭据、不直接操作账号库；插件启停与权限在「扩展」页管理，Agent 筛选只作用于所在功能页。</div>
        </section>

        <section className="card" data-role="settings-donate">
          <div className="card-head"><h3>支持 Buddy Switch</h3><span className="chip outline">自愿支持</span></div>
          <div className="tiny" style={{ lineHeight: 1.65 }}>
            如果本工具帮你节省了时间，欢迎通过爱发电支持作者持续维护；微信 / 支付宝二维码可在应用外壳侧栏的「打赏」入口查看。
          </div>
          <div className="plugin-foot" style={{ marginTop: 10 }}>
            <a className="btn sm primary" href={IFDIAN_URL} target="_blank" rel="noreferrer">前往爱发电支持</a>
          </div>
        </section>

        <section className="card">
          <div className="card-head"><h3>备份与关于</h3><span className={`chip ${backup.data?.enabled ? "ok" : ""}`}>{backup.data ? (backup.data.enabled ? "自动备份已开启" : "自动备份已关闭") : "读取中"}</span></div>
          {backup.data ? <div className="kv"><span className="k">自动备份</span><span className="v"><Switch on={backup.data.enabled} label="自动备份" disabled={busy === "backup"} onChange={() => void toggleBackup()} /></span></div> : null}
          <div className="kv"><span className="k">全局备份（不含凭据）</span><span className="v"><button type="button" className="btn sm" data-write="" disabled={busy === "backup-export"} onClick={() => void exportBackup()}>{busy === "backup-export" ? "导出中…" : "导出 JSON 备份"}</button><span className="tiny" style={{ marginLeft: 8 }}>凭据已剥离，导入后需重新登录；加密备份 / 事务导入待接入</span></span></div>
          <div className="kv"><span className="k">版本</span><span className="v">{version ? `v${version}` : "读取中…"}</span></div>
          <div className="kv"><span className="k">检查更新</span><span className="v"><button type="button" className="btn sm" disabled={busy === "update"} onClick={() => void checkUpdate()}>{busy === "update" ? "检查中…" : "检查更新"}</button>{updateMsg ? <span className="tiny" style={{ marginLeft: 8 }}>{updateMsg}</span> : null}</span></div>
          <div className="kv"><span className="k">数据目录</span><span className="v"><button type="button" className="btn sm ghost" onClick={() => { void api.openAccountsDir().catch((e) => toast(`打开失败：${api.asError(e)}`)); }}>打开账号库目录</button></span></div>
        </section>
      </div>
    </div>
  );
}
