import { useEffect, useState, type ReactNode } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { saveSchedulePatch } from "@/lib/schedule-config";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { ScheduleConfig } from "@/lib/types/checkin";
import { DoubaoAutomationSection } from "@/plugins/platforms/doubao/sections";
import { ExitIpCard } from "@/components/settings/exit-ip-card";
import { Icon } from "./ui";
import { useAsync } from "./useAsyncData";
import { useV4AccountsShared as useV4Accounts } from "./useAccountsData";

type AnyRec = Record<string, unknown>;
const fmtBytes = (n: number | null | undefined) => {
  if (n == null) return "—";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  return `${(n / 1024 / 1024 / 1024).toFixed(2)} GB`;
};

function StateLine({ loading, error, empty }: { loading: boolean; error: string | null; empty?: string }) {
  if (loading) return <div className="notice">正在读取…</div>;
  if (error) return <div className="notice bad" role="alert">读取失败：{error}</div>;
  if (empty) return <div className="notice">{empty}</div>;
  return null;
}

function Switch({ on, label, onChange, disabled }: { on: boolean; label: string; onChange: () => void; disabled?: boolean }) {
  return (
    <button type="button" className={`switch ${on ? "on" : ""}`} data-write="" role="switch" aria-label={label} aria-checked={on} disabled={disabled} onClick={onChange} />
  );
}

function Row({ label, desc, children }: { label: string; desc?: string; children: ReactNode }) {
  return (
    <div className="kv">
      <span className="k">{label}{desc ? <div className="tiny" style={{ fontWeight: 400 }}>{desc}</div> : null}</span>
      <span className="v">{children}</span>
    </div>
  );
}

function Unavailable({ title, detail }: { title: string; detail: string }) {
  return (
    <section className="card">
      <div className="empty" style={{ padding: 26 }}>
        <div style={{ display: "inline-flex" }}><Icon name="info" size={22} /></div>
        <h3>{title}</h3>
        <p>{detail}</p>
      </div>
    </section>
  );
}

function SaveBtn({ busy, onClick, label = "保存" }: { busy: boolean; onClick: () => void; label?: string }) {
  return <button type="button" className="btn sm primary" data-write="" disabled={busy} onClick={onClick}><Icon name="check" size={12} /> {busy ? "保存中…" : label}</button>;
}

/* ── WorkBuddy Config ─────────────────────────────────────────────── */

function WbAccountSection() {
  const { accounts, reload } = useV4Accounts();
  const sw = useAsync(() => api.getSwitchConfig());
  const [busy, setBusy] = useState(false);
  const cn = accounts.find((a) => a.scope === "wb-cn" && a.current) ?? accounts.find((a) => a.scope === "wb-cn");
  const gl = accounts.find((a) => a.scope === "wb-global" && a.current) ?? accounts.find((a) => a.scope === "wb-global");
  const cfg = sw.data;
  async function toggle(key: "copy_sessions_by_default" | "pin_current_account") {
    if (!cfg) return;
    setBusy(true);
    try {
      const next = await api.saveSwitchConfig({ ...cfg, [key]: !cfg[key] });
      sw.setData(next);
      toast("切换配置已保存");
    } catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(false); }
  }
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>账号库与切换</h3><span className="chip ok">内核托管</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void reload()}>刷新账号</button></div>
        <StateLine loading={sw.loading} error={sw.error} />
        {cfg ? (
          <>
            <Row label="切号默认复制会话" desc="copy_sessions_by_default · 来自 switch_config.json"><Switch on={cfg.copy_sessions_by_default} label="切号默认复制会话" disabled={busy} onChange={() => void toggle("copy_sessions_by_default")} /></Row>
            <Row label="当前账号置顶" desc="pin_current_account · 来自 switch_config.json"><Switch on={cfg.pin_current_account} label="当前账号置顶" disabled={busy} onChange={() => void toggle("pin_current_account")} /></Row>
          </>
        ) : null}
        <div className="v4-note">切换配置真实读写 <span className="code-inline">switch_config.json</span>；账号库凭据归内核，Agent 插件不直接操作密钥。</div>
      </section>
      <section className="card">
        <div className="card-head"><h3>版本账号管理</h3><span className="chip outline">VersionAccounts</span></div>
        <div className="kv"><span className="k">国内版当前账号</span><span className="v">{cn ? <>{cn.name} <span className={`chip ${cn.current ? "ok" : ""}`}>{cn.current ? "当前" : "已保存"}</span></> : "未检测到账号"}</span></div>
        <div className="kv"><span className="k">国际版当前账号</span><span className="v">{gl ? <>{gl.name} <span className={`chip ${gl.current ? "ok" : ""}`}>{gl.current ? "当前" : "已保存"}</span></> : "未检测到账号"}</span></div>
        <div className="kv"><span className="k">国内版账号数</span><span className="v">{accounts.filter((a) => a.scope === "wb-cn").length}</span></div>
        <div className="kv"><span className="k">国际版账号数</span><span className="v">{accounts.filter((a) => a.scope === "wb-global").length}</span></div>
        <div className="v4-note">国内版 / 国际版账号库互不混用；此处只读展示真实账号库状态。</div>
      </section>
    </div>
  );
}

function WbClientSection() {
  const hook = useAsync(() => api.getAgentHookStatus());
  const [busy, setBusy] = useState(false);
  async function toggle() {
    if (!hook.data) return;
    setBusy(true);
    try {
      await api.setAgentHookEnabled(!hook.data.enabled);
      await hook.reload();
      toast(!hook.data.enabled ? "已开启会话监听" : "已关闭会话监听");
    } catch (e) { toast(`操作失败：${api.asError(e)}`); } finally { setBusy(false); }
  }
  const slots = hook.data?.slots ?? [];
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>外部 Agent 会话监听</h3><span className={`chip ${hook.data?.enabled ? "ok" : ""}`}>{hook.data?.enabled ? "已启用" : "未启用"}</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void hook.reload()}>重新检测</button></div>
        <StateLine loading={hook.loading} error={hook.error} />
        {hook.data ? (
          <>
            <Row label="监听开关" desc="真实读写 app_prefs.watch_agent_sessions 并安装 / 卸载 hook"><Switch on={hook.data.enabled} label="会话监听" disabled={busy} onChange={() => void toggle()} /></Row>
            <Row label="接收端端口"><span className="mono">{hook.data.port}</span></Row>
          </>
        ) : null}
        <div className="v4-note">客户端运行中时后端会拒绝改配置（进程守卫），请先退出对应客户端。</div>
      </section>
      <section className="card">
        <div className="card-head"><h3>Hook 槽位状态</h3><span className="card-sub">来自 get_agent_hook_status</span></div>
        {slots.length ? (
          <div className="tbl-wrap"><table className="tbl" style={{ minWidth: 560 }}><thead><tr><th>来源</th><th>客户端</th><th>运行中</th><th>Hook</th></tr></thead><tbody>
            {slots.map((s) => (
              <tr key={s.slot}><td>{s.source}<div className="tiny mono">{s.slot}</div></td><td>{s.clientInstalled ? "已安装" : "未安装"}</td><td>{s.clientRunning ? <span className="chip warn">运行中</span> : "否"}</td><td>{s.installed ? <span className="chip ok">已安装 {s.events.length} 事件</span> : <span className="chip">未安装</span>}</td></tr>
            ))}
          </tbody></table></div>
        ) : (hook.loading ? null : <div className="empty" style={{ padding: 18 }}><p>没有可用的会话监听槽位。</p></div>)}
      </section>
    </div>
  );
}

function WbCliSection() {
  const st = useAsync(() => api.getCodebuddyCliStatus());
  const [busy, setBusy] = useState(false);
  async function install() {
    setBusy(true);
    try { await api.installCodebuddyCliHelper(); await st.reload(); toast("CLI helper 已安装"); }
    catch (e) { toast(`安装失败：${api.asError(e)}`); } finally { setBusy(false); }
  }
  const d = st.data;
  return (
    <section className="card">
      <div className="card-head"><h3>CodeBuddy CLI 接入状态</h3><span className={`chip ${d?.configured ? "ok" : ""}`}>{d ? d.configured ? "已接入" : "未接入" : "读取中"}</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void st.reload()}>刷新</button></div>
      <StateLine loading={st.loading} error={st.error} />
      {d ? (
        <>
          <div className="kv"><span className="k">认证模式</span><span className="v">{d.authMode ?? "—"}</span></div>
          <div className="kv"><span className="k">settings.json</span><span className="v">{d.settingsPresent ? <span className="chip ok">存在</span> : <span className="chip">不存在</span>}</span></div>
          <div className="kv"><span className="k">API Key helper</span><span className="v">{d.helperPresent ? <span className="chip ok">已安装</span> : <span className="chip warn">未安装</span>} {!d.helperPresent ? <button type="button" className="btn sm" data-write="" disabled={busy} onClick={() => void install()}>安装 helper</button> : null}</span></div>
          <div className="kv"><span className="k">当前账号</span><span className="v">{d.activeAccountName ?? d.activeAccountId ?? "—"} <span className="tiny">（账号库 {d.accountCount} 个）</span></span></div>
          <div className="kv"><span className="k">状态文件</span><span className="v mono tiny">{d.statePath || "—"}</span></div>
        </>
      ) : null}
      <div className="v4-note">以上状态来自真实 get_codebuddy_cli_status；未接入时请先在 WorkBuddy / CodeBuddy CLI 中完成接入。</div>
    </section>
  );
}

/* ── Trae Config ──────────────────────────────────────────────────── */

function TraeAccountSection() {
  const { accounts } = useV4Accounts();
  const prof = useAsync(() => api.getTraeProfiles(null));
  const cn = accounts.filter((a) => a.scope === "trae-cn");
  const gl = accounts.filter((a) => a.scope === "trae-global");
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>Trae 账号库</h3><span className="card-sub">来自 v4 聚合真实账号</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void prof.reload()}>刷新登录态</button></div>
        <Row label="国内版账号"><span>{cn.length} 个{cn.find((a) => a.current) ? ` · 当前 ${cn.find((a) => a.current)?.name}` : ""}</span></Row>
        <Row label="国际版账号"><span>{gl.length} 个{gl.find((a) => a.current) ? ` · 当前 ${gl.find((a) => a.current)?.name}` : ""}</span></Row>
        <StateLine loading={prof.loading} error={prof.error} />
        {prof.data ? (
          <>
            <Row label="客户端当前账号"><span>{prof.data.currentAccountName ?? prof.data.currentAccount ?? "未返回"}</span></Row>
            <Row label="客户端运行状态"><span className={`chip ${prof.data.clientRunning ? "ok" : ""}`}>{prof.data.clientRunning ? "运行中" : "未运行"}</span></Row>
            <Row label="登录态快照"><span>{prof.data.profiles?.length ?? 0} 份</span></Row>
          </>
        ) : null}
        <div className="v4-note">账号增删改与切换请前往账号页；本分区只读展示账号库与客户端登录态。</div>
      </section>
      <section className="card">
        <div className="card-head"><h3>当前账号列表</h3><span className="card-sub">真实 Trae 账号</span></div>
        {cn.length + gl.length ? (
          <div className="tbl-wrap"><table className="tbl"><thead><tr><th>账号</th><th>区域</th><th>状态</th></tr></thead><tbody>
            {[...cn, ...gl].map((a) => (
              <tr key={a.ref}><td>{a.name}{a.current ? <span className="chip ok" style={{ marginLeft: 6 }}>当前</span> : null}</td><td>{a.scope === "trae-cn" ? "国内版" : "国际版"}</td><td>{a.state}</td></tr>
            ))}
          </tbody></table></div>
        ) : <div className="tiny">暂无 Trae 账号。</div>}
      </section>
    </div>
  );
}

function TraeClientSection() {
  const env = useAsync(() => api.getTraeEnv());
  const settings = useAsync(() => api.getTraeSettings());
  const [paths, setPaths] = useState({ cn: "", global: "" });
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (settings.data) setPaths({ cn: settings.data.traePaths?.cn ?? "", global: settings.data.traePaths?.global ?? "" });
  }, [settings.data]);
  async function save() {
    setBusy(true);
    try {
      await api.saveTraeSettings({ traePaths: { cn: paths.cn.trim() || undefined, global: paths.global.trim() || undefined } });
      await Promise.all([settings.reload(), env.reload()]);
      toast("Trae 客户端路径已保存");
    } catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(false); }
  }
  const e = env.data;
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>客户端检测</h3><span className={`chip ${e?.installed ? "ok" : "warn"}`}>{e?.installed ? "已检测" : "未检测到"}</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void env.reload()}>重新检测</button></div>
        <StateLine loading={env.loading} error={env.error} />
        {e ? (
          <>
            <Row label="安装"><span>{e.installed ? `已安装${e.version ? ` · v${e.version}` : ""}` : "未安装"} <span className={`chip ${e.running ? "ok" : ""}`}>{e.running ? "运行中" : "未运行"}</span></span></Row>
            <Row label="可执行文件"><span className="mono tiny">{e.path ?? "—"}</span></Row>
            <Row label="数据目录"><span className="mono tiny">{e.dataDir ?? "—"}{e.dataDirExists ? "" : "（不存在）"}</span></Row>
            {e.configuredPath && !e.configuredPathExists ? <div className="notice bad">已配置路径失效：{e.configuredPath}</div> : null}
          </>
        ) : null}
      </section>
      <section className="card">
        <div className="card-head"><h3>按区域指定客户端路径</h3><span className="card-sub">写入 trae_settings.traePaths</span></div>
        <label className="field"><span>国内版路径</span><input value={paths.cn} placeholder="留空跟随自动探测" onChange={(ev) => setPaths((p) => ({ ...p, cn: ev.target.value }))} /></label>
        <label className="field"><span>国际版路径</span><input value={paths.global} placeholder="留空跟随自动探测" onChange={(ev) => setPaths((p) => ({ ...p, global: ev.target.value }))} /></label>
        <div className="plugin-foot"><SaveBtn busy={busy} onClick={() => void save()} /><span className="tiny">保存后调用真实 save_trae_settings</span></div>
        <StateLine loading={settings.loading} error={settings.error} />
      </section>
    </div>
  );
}

function TraeNetworkSection() {
  const settings = useAsync(() => api.getTraeSettings());
  const [form, setForm] = useState({ proxyPort: "", proxyDomains: "", apiPort: "", apiKey: "", apiDefaultModel: "" });
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (settings.data) setForm({
      proxyPort: String(settings.data.proxyPort ?? ""), proxyDomains: settings.data.proxyDomains ?? "",
      apiPort: String(settings.data.apiPort ?? ""), apiKey: settings.data.apiKey ?? "", apiDefaultModel: settings.data.apiDefaultModel ?? "",
    });
  }, [settings.data]);
  async function save() {
    setBusy(true);
    try {
      await api.saveTraeSettings({
        proxyPort: Number(form.proxyPort) || 0,
        proxyDomains: form.proxyDomains.trim(),
        apiPort: Number(form.apiPort) || 0,
        apiKey: form.apiKey,
        apiDefaultModel: form.apiDefaultModel.trim(),
      });
      await settings.reload();
      toast("Trae 网络设置已保存");
    } catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(false); }
  }
  return (
    <section className="card">
      <div className="card-head"><h3>端口与网络代理</h3><span className="card-sub">真实读写 trae_settings</span></div>
      <StateLine loading={settings.loading} error={settings.error} />
      <div className="v4-form-grid">
        <label className="field"><span>代理端口 proxyPort</span><input value={form.proxyPort} inputMode="numeric" onChange={(e) => setForm((f) => ({ ...f, proxyPort: e.target.value }))} /></label>
        <label className="field"><span>本地 API 端口 apiPort</span><input value={form.apiPort} inputMode="numeric" onChange={(e) => setForm((f) => ({ ...f, apiPort: e.target.value }))} /></label>
        <label className="field"><span>默认模型 apiDefaultModel</span><input value={form.apiDefaultModel} onChange={(e) => setForm((f) => ({ ...f, apiDefaultModel: e.target.value }))} /></label>
      </div>
      <label className="field"><span>代理域名 proxyDomains</span><input value={form.proxyDomains} placeholder="*.trae.ai, *.byteintlapi.com" onChange={(e) => setForm((f) => ({ ...f, proxyDomains: e.target.value }))} /></label>
      <div className="plugin-foot"><SaveBtn busy={busy} onClick={() => void save()} /><span className="tiny">保存调用 save_trae_settings；空值由后端校验</span></div>
    </section>
  );
}

/* ── Qoder Config ─────────────────────────────────────────────────── */

function QoderProgramsSection({ showAccounts }: { showAccounts?: boolean }) {
  const { accounts } = useV4Accounts();
  const cn = useAsync(() => api.qoderProgramStatus("qoder-cn"));
  const gl = useAsync(() => api.qoderProgramStatus("qoder-global"));
  function renderRegion(label: string, st: ReturnType<typeof useAsync<Awaited<ReturnType<typeof api.qoderProgramStatus>>>>, scope: string) {
    const view = st.data;
    return (
      <section className="card">
        <div className="card-head"><h3>{label}</h3><span className="chip outline mono">{scope}</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void st.reload()}>重新检测</button></div>
        <StateLine loading={st.loading} error={st.error} />
        {view ? (
          <>
            <Row label="客户端版本"><span>{view.clientVersion ?? "未探测到"}</span></Row>
            {showAccounts ? <Row label={`${label}账号`}><span>{accounts.filter((a) => a.scope === scope).length} 个{accounts.find((a) => a.scope === scope && a.current) ? ` · 当前 ${accounts.find((a) => a.scope === scope && a.current)?.name}` : ""}</span></Row> : null}
            <div className="tbl-wrap"><table className="tbl" style={{ minWidth: 660 }}><thead><tr><th>程序位</th><th>状态</th><th>运行</th><th>当前 UID</th><th>说明</th></tr></thead><tbody>
              {view.programs.map((p) => (
                <tr key={p.id}><td><b>{p.label}</b><div className="tiny mono">{p.id}</div></td><td><span className={`chip ${p.state === "ready" ? "ok" : "warn"}`}>{p.state}</span></td><td>{p.running ? "运行中" : "—"}</td><td className="mono tiny">{p.currentUid ?? "—"}</td><td className="tiny">{p.detail ?? "—"}</td></tr>
              ))}
            </tbody></table></div>
          </>
        ) : null}
      </section>
    );
  }
  return <div className="v4-grid-2">{renderRegion("Qoder 国内版", cn, "qoder-cn")}{renderRegion("Qoder 国际版", gl, "qoder-global")}</div>;
}

function QoderNetworkSection() {
  const cfg = useAsync(() => api.qoderWebProxyGet());
  const [form, setForm] = useState({ cn: "", global: "" });
  const [busy, setBusy] = useState(false);
  useEffect(() => { if (cfg.data) setForm({ cn: cfg.data.cn ?? "", global: cfg.data.global ?? "" }); }, [cfg.data]);
  async function save() {
    setBusy(true);
    try {
      const res = await api.qoderWebProxySet({ cn: form.cn.trim(), global: form.global.trim() });
      cfg.setData(res.config);
      toast("Qoder 出站代理已保存");
    } catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(false); }
  }
  return (
    <section className="card">
      <div className="card-head"><h3>Qoder 出站代理</h3><span className="card-sub">读写 qoder_web_proxy · 国内版 / 国际版独立</span></div>
      <StateLine loading={cfg.loading} error={cfg.error} />
      <label className="field"><span>国内版代理 URL</span><input value={form.cn} placeholder="留空直连，例如 http://127.0.0.1:7890" onChange={(e) => setForm((f) => ({ ...f, cn: e.target.value }))} /></label>
      <label className="field"><span>国际版代理 URL</span><input value={form.global} placeholder="国际版直连被拦时需填写" onChange={(e) => setForm((f) => ({ ...f, global: e.target.value }))} /></label>
      <div className="plugin-foot"><SaveBtn busy={busy} onClick={() => void save()} /><span className="tiny">保存前由后端校验 URL 形状</span></div>
    </section>
  );
}

/* ── Automation: schedule editor ─────────────────────────────────── */

type TimesKey = Extract<keyof ScheduleConfig, `${string}_times`>;
interface TaskDef { label: string; enabledKey: keyof ScheduleConfig; timesKey: TimesKey; jitterKey: keyof ScheduleConfig; task?: string; desc: string }

// 与核心 default_schedule 的时点保持一致；恢复时不切换开关。
const defaultTimes: Record<TimesKey, string> = {
  checkin_times: "09:00, 21:00", travel_times: "09:00, 21:00", activity_times: "10:00",
  keepalive_times: "22:00", cat_times: "01:00", trae_checkin_times: "09:00, 21:00",
  trae_jwt_refresh_times: "09:00, 21:00", qoder_checkin_times: "10:05, 21:00", qoder_keepalive_times: "22:00",
};

function ScheduleEditor({ title, tasks }: { title: string; tasks: TaskDef[] }) {
  const st = useAsync(() => api.getScheduleConfig());
  const [draft, setDraft] = useState<Partial<Record<TimesKey, string>>>({});
  const [errors, setErrors] = useState<Partial<Record<TimesKey, string>>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const cfg = st.data;
  function edit(key: TimesKey, value: string) {
    setDraft({ ...draft, [key]: value });
    setErrors({ ...errors, [key]: undefined });
  }
  if (!cfg) return <section className="card"><div className="card-head"><h3>{title}</h3></div><StateLine loading={st.loading} error={st.error} /></section>;
  async function save() {
    if (!cfg || busy) return;
    const patch: Partial<ScheduleConfig> = {};
    const invalid: typeof errors = {};
    for (const { timesKey, enabledKey } of tasks) {
      const text = draft[timesKey] ?? cfg[timesKey]?.join(", ") ?? "";
      const values = text.split(/[,，;；\s]+/).filter(Boolean);
      if (!values.length && cfg[enabledKey]) invalid[timesKey] = "请填写执行时点，或停用任务。";
      else if (values.some((v) => !/^(?:[01]?\d|2[0-3]):[0-5]?\d$/.test(v))) {
        invalid[timesKey] = "请输入 00:00–23:59 之间的时点，多个时点用逗号分隔。";
      } else {
        const normalized = values.map((v) => v.split(":").map((n) => n.padStart(2, "0")).join(":"));
        patch[timesKey] = [...new Set(normalized)].sort();
      }
    }
    setErrors(invalid);
    if (Object.keys(invalid).length) return;
    setBusy("save");
    try {
      const next = await saveSchedulePatch(cfg, patch);
      st.setData(next);
      setDraft({});
      toast("定时任务配置已保存");
    } catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(null); }
  }
  async function run(task: string, label: string) {
    setBusy(task);
    try {
      const res = await api.runScheduleTask(task);
      toast(`已执行 ${label}：${JSON.stringify(res).slice(0, 140)}`);
    } catch (e) { toast(`执行失败：${api.asError(e)}`); } finally { setBusy(null); }
  }
  return (
    <section className="card">
      <div className="card-head"><h3>{title}</h3><span className="card-sub">真实读写 schedule_config.json</span><span className="grow" /><SaveBtn busy={busy === "save"} onClick={() => void save()} /></div>
      <StateLine loading={st.loading} error={st.error} />
      {tasks.map((t) => {
        const enabled = Boolean(cfg[t.enabledKey]);
        const times = draft[t.timesKey] ?? cfg[t.timesKey]?.join(", ") ?? "";
        const jitter = String(cfg[t.jitterKey] ?? 0);
        const error = errors[t.timesKey];
        const toggle = () => {
          st.setData({ ...cfg, [t.enabledKey]: !enabled });
          setErrors({ ...errors, [t.timesKey]: undefined });
        };
        return (
          <div className="v4-field" key={String(t.enabledKey)} data-setting={String(t.enabledKey)}>
            <div style={{ display: "flex", alignItems: "flex-start", gap: 12 }}>
              <div style={{ flex: 1, minWidth: 0 }}><div className="v4-label">{t.label}</div><div className="v4-help">{t.desc}</div></div>
              <Switch on={enabled} label={t.label} disabled={!!busy} onChange={toggle} />
            </div>
            <div className="v4-input-row" style={{ marginTop: 6 }}>
              <label htmlFor={t.timesKey} className="tiny" style={{ minWidth: 58 }}>执行时点</label>
              <Input id={t.timesKey} aria-label={`${t.label}执行时点`} disabled={!!busy} value={times} placeholder="HH:MM, HH:MM"
                aria-invalid={!!error} aria-describedby={error ? `${t.timesKey}-error` : undefined}
                onChange={(e) => edit(t.timesKey, e.target.value)} />
              <Button type="button" size="sm" variant="ghost" disabled={!!busy} onClick={() => edit(t.timesKey, defaultTimes[t.timesKey])}>恢复默认</Button>
              <label htmlFor={t.jitterKey} className="tiny" style={{ minWidth: 58 }}>抖动分钟</label>
              <Input id={t.jitterKey} disabled={!!busy} style={{ maxWidth: 90 }} value={jitter} inputMode="numeric" onChange={(e) => st.setData({ ...cfg, [t.jitterKey]: Math.max(0, Math.min(60, Number(e.target.value) || 0)) })} />
              {t.task ? <Button type="button" size="sm" data-write="" disabled={!!busy} onClick={() => void run(t.task as string, t.label)}><Icon name="play" size={12} /> 立即运行</Button> : null}
            </div>
            {error && <div role="alert" id={`${t.timesKey}-error`} className="notice bad">
              {error}
              {enabled && !times.replace(/[,，;；\s]/g, "") && <Button type="button" size="sm" onClick={toggle}>停用任务</Button>}
            </div>}
          </div>
        );
      })}
      <div className="v4-note">北京时间（UTC+8）HH:MM，多个时点用逗号分隔，保存时排序去重。停用后可清空时点；抖动范围 0–60 分钟，0 表示关闭抖动。</div>
    </section>
  );
}

function WbScheduleSection() {
  return (
    <ScheduleEditor title="WorkBuddy 定时任务" tasks={[
      { label: "自动签到", desc: "每日为 WorkBuddy 账号签到", enabledKey: "checkin_enabled", timesKey: "checkin_times", jitterKey: "checkin_jitter_minutes", task: "checkin" },
      { label: "自动旅行（猫猫）", desc: "派出旅行与领取奖励", enabledKey: "travel_enabled", timesKey: "travel_times", jitterKey: "travel_jitter_minutes", task: "travel" },
      { label: "活跃地图上报", desc: "每日活跃上报", enabledKey: "activity_enabled", timesKey: "activity_times", jitterKey: "activity_jitter_minutes", task: "activity" },
      { label: "Token 保活", desc: "刷新账号凭据避免过期", enabledKey: "keepalive_enabled", timesKey: "keepalive_times", jitterKey: "keepalive_jitter_minutes", task: "keepalive" },
      { label: "夜猫子领取", desc: "夜间领取猫猫奖励", enabledKey: "cat_enabled", timesKey: "cat_times", jitterKey: "cat_jitter_minutes", task: "cat" },
    ]} />
  );
}

function TraeScheduleSection() {
  return (
    <ScheduleEditor title="Trae 定时任务" tasks={[
      { label: "Trae 自动签到", desc: "默认关闭（opt-in），开启后按区域账号库签到", enabledKey: "trae_checkin_enabled", timesKey: "trae_checkin_times", jitterKey: "trae_checkin_jitter_minutes" },
      { label: "Trae JWT 自动续期", desc: "使用 refresh_token 续期，默认开启", enabledKey: "trae_jwt_refresh_enabled", timesKey: "trae_jwt_refresh_times", jitterKey: "trae_jwt_refresh_jitter_minutes" },
    ]} />
  );
}

function QoderScheduleSection() {
  return (
    <ScheduleEditor title="Qoder 定时任务" tasks={[
      { label: "Qoder 自动签到", desc: "默认关闭（opt-in）", enabledKey: "qoder_checkin_enabled", timesKey: "qoder_checkin_times", jitterKey: "qoder_checkin_jitter_minutes" },
      { label: "Qoder 令牌保活", desc: "到期前提前刷新，默认开启", enabledKey: "qoder_keepalive_enabled", timesKey: "qoder_keepalive_times", jitterKey: "qoder_keepalive_jitter_minutes" },
    ]} />
  );
}

function WbCheckinSection() {
  const st = useAsync(async () => {
    const [checkin, travel, rotate] = await Promise.all([api.getAutoCheckinConfig(), api.getAutoTravelConfig(), api.getAutoRotateConfig()]);
    return { checkin, travel, rotate };
  });
  const [ci, setCi] = useState<Awaited<ReturnType<typeof api.getAutoCheckinConfig>> | null>(null);
  const [tv, setTv] = useState<Awaited<ReturnType<typeof api.getAutoTravelConfig>> | null>(null);
  const [rt, setRt] = useState<Awaited<ReturnType<typeof api.getAutoRotateConfig>> | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => { if (st.data) { setCi(st.data.checkin); setTv(st.data.travel); setRt(st.data.rotate); } }, [st.data]);
  async function save() {
    if (!ci || !tv || !rt) return;
    setBusy(true);
    try {
      const [a, b, c] = await Promise.all([api.saveAutoCheckinConfig(ci), api.saveAutoTravelConfig(tv), api.saveAutoRotateConfig(rt)]);
      setCi(a); setTv(b); setRt(c);
      toast("自动签到 / 旅行 / 轮换配置已保存");
    } catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(false); }
  }
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>自动签到配置</h3><span className={`chip ${ci?.enabled ? "ok" : ""}`}>{ci?.enabled ? "已启用" : "已关闭"}</span><span className="grow" /><SaveBtn busy={busy} onClick={() => void save()} /></div>
        <StateLine loading={st.loading} error={st.error} />
        {ci ? (
          <>
            <Row label="启用自动签到" desc="每日定时为账号签到；调用前检查是否已签"><Switch on={ci.enabled} label="启用自动签到" onChange={() => setCi({ ...ci, enabled: !ci.enabled })} /></Row>
            <label className="field"><span>keepalive_days</span><input value={ci.keepalive_days} inputMode="numeric" onChange={(e) => setCi({ ...ci, keepalive_days: Number(e.target.value) || 0 })} /></label>
            <label className="field"><span>lazy_refresh_hours</span><input value={ci.lazy_refresh_hours} inputMode="numeric" onChange={(e) => setCi({ ...ci, lazy_refresh_hours: Number(e.target.value) || 0 })} /></label>
          </>
        ) : null}
      </section>
      <section className="card">
        <div className="card-head"><h3>自动旅行 / 自动轮换</h3><span className="chip outline">真实配置</span></div>
        {tv && rt ? (
          <>
            <Row label="自动旅行" desc="旅行期间暂停定时签到，返回后自动补签"><Switch on={tv.enabled} label="自动旅行" onChange={() => setTv({ ...tv, enabled: !tv.enabled })} /></Row>
            <Row label="自动轮换" desc="积分低于阈值或冷却时轮换到健康账号"><Switch on={rt.enabled} label="自动轮换" onChange={() => setRt({ ...rt, enabled: !rt.enabled })} /></Row>
            <div className="v4-form-grid">
              <label className="field"><span>检查间隔（分钟）</span><input value={rt.check_interval_minutes} inputMode="numeric" onChange={(e) => setRt({ ...rt, check_interval_minutes: Number(e.target.value) || 0 })} /></label>
              <label className="field"><span>冷却（分钟）</span><input value={rt.cooldown_minutes} inputMode="numeric" onChange={(e) => setRt({ ...rt, cooldown_minutes: Number(e.target.value) || 0 })} /></label>
              <label className="field"><span>最小剩余积分</span><input value={rt.min_remaining_credits} inputMode="numeric" onChange={(e) => setRt({ ...rt, min_remaining_credits: Number(e.target.value) || 0 })} /></label>
            </div>
          </>
        ) : null}
        <div className="v4-note">与账号页、自动化定时任务读写同一份后端配置，避免两处漂移。</div>
      </section>
    </div>
  );
}

function TraeCheckinPolicySection() {
  const st = useAsync(() => api.getTraeSettings());
  const [form, setForm] = useState<{ checkinSkipChecked: boolean; checkinSkipExpired: boolean; retry: number; notify: string } | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (st.data) setForm({ checkinSkipChecked: st.data.checkinSkipChecked, checkinSkipExpired: st.data.checkinSkipExpired, retry: st.data.retry, notify: st.data.notify ?? "" });
  }, [st.data]);
  async function save() {
    if (!form) return;
    setBusy(true);
    try { await api.saveTraeSettings(form); await st.reload(); toast("Trae 签到策略已保存"); }
    catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(false); }
  }
  return (
    <section className="card">
      <div className="card-head"><h3>Trae 签到策略</h3><span className="card-sub">读写 trae_settings</span><span className="grow" /><SaveBtn busy={busy} onClick={() => void save()} /></div>
      <StateLine loading={st.loading} error={st.error} />
      {form ? (
        <>
          <Row label="跳过今日已签账号"><Switch on={form.checkinSkipChecked} label="跳过已签" onChange={() => setForm({ ...form, checkinSkipChecked: !form.checkinSkipChecked })} /></Row>
          <Row label="跳过已过期账号"><Switch on={form.checkinSkipExpired} label="跳过过期" onChange={() => setForm({ ...form, checkinSkipExpired: !form.checkinSkipExpired })} /></Row>
          <label className="field"><span>失败重试次数 retry</span><input value={form.retry} inputMode="numeric" onChange={(e) => setForm({ ...form, retry: Number(e.target.value) || 0 })} /></label>
          <label className="field"><span>通知 notify</span><input value={form.notify} onChange={(e) => setForm({ ...form, notify: e.target.value })} /></label>
        </>
      ) : null}
    </section>
  );
}

/** 通知中心（真实读写 notify.json）；导出供 RealAutomationPage 通用分区复用。 */
export function WbNotificationsSection() {
  const st = useAsync(async () => {
    const [cfg, logs] = await Promise.all([api.getNotifyConfig(), api.listNotifyLogs(20)]);
    return { cfg: cfg.config, logs: logs.entries };
  });
  const [cfg, setCfg] = useState<Awaited<ReturnType<typeof api.getNotifyConfig>>["config"] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  useEffect(() => { if (st.data) setCfg(st.data.cfg); }, [st.data]);
  const channels = cfg?.channels ?? [];
  async function save(next: NonNullable<typeof cfg>) {
    setBusy("save");
    try { const res = await api.saveNotifyConfig(next); setCfg(res.config); await st.reload(); toast("通知配置已保存"); }
    catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(null); }
  }
  async function test(ch: (typeof channels)[number]) {
    setBusy(ch.id);
    try {
      const res = await api.testNotifyChannel(ch);
      toast(res.ok ? `测试发送成功：${ch.name}` : `测试发送失败：${res.reason ?? (res.results?.map((r) => r.error).filter(Boolean).join("; ") || "未知错误")}`);
      await st.reload();
    } catch (e) { toast(`测试失败：${api.asError(e)}`); } finally { setBusy(null); }
  }
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>通知中心</h3><span className={`chip ${cfg?.enabled ? "ok" : ""}`}>{cfg?.enabled ? "已启用" : "未启用"}</span><span className="grow" />{cfg ? <SaveBtn busy={busy === "save"} onClick={() => void save(cfg)} /> : null}</div>
        <StateLine loading={st.loading} error={st.error} />
        {cfg ? (
          <>
            <Row label="总开关" desc="定时任务结果 / 凭据告警 / 额度告警的通知投递"><Switch on={cfg.enabled} label="通知总开关" onChange={() => setCfg({ ...cfg, enabled: !cfg.enabled })} /></Row>
            <Row label="定时任务结果通知"><Switch on={cfg.events.scheduleResult} label="定时任务结果通知" onChange={() => setCfg({ ...cfg, events: { ...cfg.events, scheduleResult: !cfg.events.scheduleResult } })} /></Row>
            <Row label="凭据告警通知"><Switch on={cfg.events.credentialAlert} label="凭据告警通知" onChange={() => setCfg({ ...cfg, events: { ...cfg.events, credentialAlert: !cfg.events.credentialAlert } })} /></Row>
            <Row label="额度告警通知" desc="供应商额度阈值（quota.alerts）触达时派发"><Switch on={cfg.events.quotaAlert ?? true} label="额度告警通知" onChange={() => setCfg({ ...cfg, events: { ...cfg.events, quotaAlert: !(cfg.events.quotaAlert ?? true) } })} /></Row>
            <div className="tbl-wrap" style={{ marginTop: 8 }}><table className="tbl"><thead><tr><th>渠道</th><th>状态</th><th /></tr></thead><tbody>
              {channels.length ? channels.map((ch) => (
                <tr key={ch.id}><td><b>{ch.name}</b><div className="tiny mono">{ch.kind}{ch.url ? ` · ${ch.url}` : " · 未配置地址"}</div></td><td><span className={`chip ${ch.enabled ? "ok" : ""}`}>{ch.enabled ? "已启用" : "未启用"}</span></td><td><button type="button" className="btn sm ghost" data-write="" disabled={busy === ch.id} onClick={() => void test(ch)}>测试</button></td></tr>
              )) : <tr><td colSpan={3} className="tiny">尚未配置通知渠道；请在桌面端通知设置中添加。</td></tr>}
            </tbody></table></div>
          </>
        ) : null}
        <div className="v4-note">通知配置真实读写 notify.json；密钥类字段不回显。</div>
      </section>
      <section className="card">
        <div className="card-head"><h3>通知日志</h3><span className="card-sub">最近 {st.data?.logs.length ?? 0} 条</span></div>
        {st.data?.logs.length ? (
          <div className="tbl-wrap"><table className="tbl"><thead><tr><th>时间</th><th>事件</th><th>结果</th></tr></thead><tbody>
            {st.data.logs.map((l) => (
              <tr key={l.id}><td className="mono tiny">{new Date(l.at).toLocaleString("zh-CN")}</td><td>{l.title}<div className="tiny">{l.event}</div></td><td><span className={`chip ${l.ok ? "ok" : "bad"}`}>{l.ok ? "成功" : "失败"}</span></td></tr>
            ))}
          </tbody></table></div>
        ) : (st.loading ? null : <div className="empty" style={{ padding: 18 }}><p>还没有通知发送记录。</p></div>)}
      </section>
    </div>
  );
}

/* ── Trust sections ──────────────────────────────────────────────── */

function WbDiagnosticsSection() {
  const st = useAsync(async () => {
    const [doctor, health] = await Promise.all([api.doctorReport(), api.credentialHealth("all", 7)]);
    return { doctor, health };
  });
  const d = st.data;
  return (
    <div className="stack">
      <ExitIpCard />
      <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>系统体检</h3><span className={`chip ${d?.doctor?.summary?.healthy ? "ok" : "warn"}`}>{d?.doctor?.summary ? (d.doctor.summary.healthy ? "健康" : `${d.doctor.summary.warn} 警告 · ${d.doctor.summary.fail} 失败`) : "读取中"}</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void st.reload()}>重新体检</button></div>
        <StateLine loading={st.loading} error={st.error} />
        {d?.doctor ? (
          <>
            <div className="kv"><span className="k">应用版本</span><span className="v">{d.doctor.app?.version ?? "—"} · {d.doctor.app?.os ?? ""} {d.doctor.app?.arch ?? ""}</span></div>
            <div className="kv"><span className="k">检查结果</span><span className="v">通过 {d.doctor.summary?.ok ?? 0} · 警告 {d.doctor.summary?.warn ?? 0} · 失败 {d.doctor.summary?.fail ?? 0} · 跳过 {d.doctor.summary?.skip ?? 0}</span></div>
            <div className="tbl-wrap" style={{ marginTop: 8 }}><table className="tbl"><thead><tr><th>检查项</th><th>状态</th><th>说明</th></tr></thead><tbody>
              {(d.doctor.items ?? []).map((it, idx) => {
                const rec = it as unknown as AnyRec;
                const title = String(rec.title ?? rec.name ?? rec.id ?? rec.label ?? `检查 ${idx + 1}`);
                const rawStatus = String(rec.status ?? rec.level ?? rec.severity ?? "ok").toLowerCase();
                const statusLabel = /ok|pass|healthy/.test(rawStatus) ? "通过" : /fail|error/.test(rawStatus) ? "失败" : /skip|ignored/.test(rawStatus) ? "跳过" : rawStatus === "warn" || rawStatus === "warning" ? "警告" : rawStatus;
                const msg = String(rec.evidence ?? rec.message ?? rec.detail ?? rec.summary ?? rec.hint ?? "");
                const next = String(rec.nextAction ?? "").trim();
                return <tr key={`${title}-${idx}`}><td>{title}</td><td><span className={`chip ${/ok|pass|healthy/.test(rawStatus) ? "ok" : /fail|error/.test(rawStatus) ? "bad" : "warn"}`}>{statusLabel}</span></td><td className="tiny">{msg || "—"}{next ? <div className="tiny" style={{ marginTop: 2 }}>下一步：{next}</div> : null}</td></tr>;
              })}
            </tbody></table></div>
          </>
        ) : null}
      </section>
      <section className="card">
        <div className="card-head"><h3>凭据健康（近 7 天）</h3><span className="card-sub">来自 credential_health</span></div>
        {d?.health ? (
          <>
            <div className="kv"><span className="k">账号数</span><span className="v">{d.health.totals?.accounts ?? d.health.accounts?.length ?? "—"}</span></div>
            <div className="kv"><span className="k">刷新次数</span><span className="v">{d.health.totals?.refreshes ?? 0}</span></div>
            <div className="kv"><span className="k">吊销次数</span><span className="v">{d.health.totals?.revocations ?? 0}</span></div>
            <div className="kv"><span className="k">24h 内吊销</span><span className="v">{d.health.totals?.revokedWithin24h ?? 0}</span></div>
            <div className="tbl-wrap" style={{ marginTop: 8 }}><table className="tbl"><thead><tr><th>账号</th><th>区域</th><th>刷新</th><th>吊销</th></tr></thead><tbody>
              {d.health.accounts?.length ? d.health.accounts.map((a) => (
                <tr key={`${a.region}-${a.accountId}`}><td className="mono tiny">{a.accountLabel}</td><td>{a.region}</td><td>{a.refreshes}</td><td>{a.revocations}</td></tr>
              )) : <tr><td colSpan={4} className="tiny">窗口内没有凭据刷新 / 吊销记录。</td></tr>}
            </tbody></table></div>
          </>
        ) : null}
      </section>
      </div>
    </div>
  );
}

function WbLogsSection() {
  const st = useAsync(() => api.runtimeLogs({ limit: 100 }));
  const d = st.data;
  return (
    <section className="card">
      <div className="card-head"><h3>运行日志</h3><span className="card-sub">本工具自身日志 · 最多显示 100 条</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void st.reload()}>刷新</button></div>
      <StateLine loading={st.loading} error={st.error} />
      {d ? (
        <>
          <div className="kv"><span className="k">日志级别 / 目录</span><span className="v">{d.level} · <span className="mono tiny">{d.logDir}</span></span></div>
          <div className="tbl-wrap"><table className="tbl" style={{ minWidth: 560 }}><thead><tr><th>时间</th><th>级别</th><th>来源</th><th>消息</th></tr></thead><tbody>
            {d.entries.length ? d.entries.map((e, i) => (
              <tr key={`${e.ts}-${i}`}><td className="mono tiny">{e.time}</td><td><span className={`chip ${e.level === "error" ? "bad" : e.level === "warn" ? "warn" : "outline"}`}>{e.level}</span></td><td>{e.scope || "—"}</td><td className="tiny" style={{ wordBreak: "break-word", maxWidth: 480 }}>{e.message}</td></tr>
            )) : <tr><td colSpan={4} className="tiny">当前筛选下没有运行日志。</td></tr>}
          </tbody></table></div>
        </>
      ) : null}
    </section>
  );
}

function WbStorageSection() {
  const st = useAsync(() => api.cacheScan());
  const [busy, setBusy] = useState(false);
  const d = st.data;
  async function clear() {
    if (!d) return;
    setBusy(true);
    try {
      const ids = d.categories.map((c) => c.id).filter((id) => id !== "session_backups");
      if (!ids.length) { toast("没有可清理的缓存类别"); return; }
      await api.cacheClear(ids);
      await st.reload();
      toast("缓存已清理");
    } catch (e) { toast(`清理失败：${api.asError(e)}`); } finally { setBusy(false); }
  }
  return (
    <section className="card">
      <div className="card-head"><h3>缓存与存储</h3><span className="card-sub">来自 cache_scan</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void st.reload()}>重新扫描</button><button type="button" className="btn sm" data-write="" disabled={busy || !d} onClick={() => void clear()}>清理缓存（保留会话备份）</button></div>
      <StateLine loading={st.loading} error={st.error} />
      {d ? (
        <>
          <div className="kv"><span className="k">数据目录</span><span className="v mono tiny">{d.storePath}</span></div>
          <div className="kv"><span className="k">总占用</span><span className="v">{fmtBytes(d.totalBytes)}</span></div>
          <div className="tbl-wrap"><table className="tbl"><thead><tr><th>类别</th><th className="r">文件数</th><th className="r">体积</th></tr></thead><tbody>
            {d.categories.map((c) => {
              const rec = c as unknown as AnyRec;
              const id = String(rec.id ?? "");
              const bytes = Number(rec.bytes ?? 0);
              const entries = Number(rec.entries ?? rec.files ?? 0);
              const label = String(rec.label ?? rec.name ?? id);
              return <tr key={id}><td>{label}<div className="tiny mono">{id}</div></td><td className="r">{entries}</td><td className="r">{fmtBytes(bytes)}</td></tr>;
            })}
          </tbody></table></div>
        </>
      ) : null}
      <div className="v4-note">清理调用 cache_clear，仅清理缓存 / 快照 / 日志，不删除会话备份与账号数据。</div>
    </section>
  );
}

function TraeDiagnosticsSection() {
  const st = useAsync(async () => {
    const [caps, env] = await Promise.all([api.getTraeCapabilities(), api.getTraeEnv()]);
    return { caps, env };
  });
  const d = st.data;
  return (
    <div className="v4-grid-2">
      <section className="card">
        <div className="card-head"><h3>Trae Agent 能力</h3><span className="card-sub">来自 get_trae_capabilities</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void st.reload()}>刷新</button></div>
        <StateLine loading={st.loading} error={st.error} />
        {d ? (
          <>
            <Row label="平台"><span>{d.caps.platform}</span></Row>
            <Row label="进程控制 / 客户端检测"><span>{d.caps.processControl ? "支持" : "不支持"} / {d.caps.clientDetection ? "支持" : "不支持"}</span></Row>
            <Row label="计划任务"><span>{d.caps.scheduledTask ? "支持" : "不支持"}</span></Row>
            <Row label="设备标识重置"><span>{d.caps.machineGuidReset ? "支持" : "不支持"}</span></Row>
            <Row label="用户数据目录"><span className="mono tiny">{d.caps.userDataDir ?? "—"}</span></Row>
            {d.caps.unsupported?.length ? (
              <div className="notice" style={{ marginTop: 8 }}>
                <b>不支持项</b>
                <ul style={{ margin: "4px 0 0", paddingLeft: 18 }}>
                  {d.caps.unsupported.map((u, i) => {
                    if (typeof u === "string") return <li key={i}>{u}</li>;
                    const r = u as unknown as AnyRec;
                    const label = String(r.label ?? r.capability ?? "未命名能力");
                    const reason = typeof r.reason === "string" ? r.reason : "";
                    const on = typeof r.supportedOn === "string" ? r.supportedOn : "";
                    return <li key={i}><b>{label}</b>{reason ? `：${reason}` : ""}{on ? <span className="tiny">（仅在 {on} 提供）</span> : null}</li>;
                  })}
                </ul>
              </div>
            ) : null}
          </>
        ) : null}
      </section>
      <section className="card">
        <div className="card-head"><h3>客户端环境</h3><span className={`chip ${d?.env.installed ? "ok" : "warn"}`}>{d?.env.installed ? "已安装" : "未检测到"}</span></div>
        {d ? (
          <>
            <Row label="版本 / 运行"><span>{d.env.version ?? "—"} · {d.env.running ? "运行中" : "未运行"}</span></Row>
            <Row label="路径"><span className="mono tiny">{d.env.path ?? "—"}</span></Row>
            <Row label="数据目录"><span className="mono tiny">{d.env.dataDir ?? "—"}</span></Row>
            <Row label="系统"><span>{d.env.platform}</span></Row>
          </>
        ) : null}
      </section>
    </div>
  );
}

function TraeLogsSection() {
  const st = useAsync(() => api.getTraeLogs({ limit: 100 }));
  const d = st.data;
  return (
    <section className="card">
      <div className="card-head"><h3>Trae 日志</h3><span className="card-sub">最多显示 100 条</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void st.reload()}>刷新</button></div>
      <StateLine loading={st.loading} error={st.error} />
      {d ? (
        <>
          <div className="kv"><span className="k">日志目录</span><span className="v mono tiny">{d.logDir}</span></div>
          {d.note ? <div className="notice">{d.note}</div> : null}
          <div className="tbl-wrap"><table className="tbl"><thead><tr><th>时间</th><th>类型</th><th>消息</th></tr></thead><tbody>
            {d.entries.length ? d.entries.map((e, i) => (
              <tr key={`${e.time}-${i}`}><td className="mono tiny">{e.time || e.date || "—"}</td><td><span className="chip outline">{e.kind}</span></td><td className="tiny" style={{ wordBreak: "break-word", maxWidth: 480 }}>{e.message}</td></tr>
            )) : <tr><td colSpan={3} className="tiny">暂无 Trae 日志。</td></tr>}
          </tbody></table></div>
        </>
      ) : null}
    </section>
  );
}

export function RealPlatformSection({ product, dest, sectionId }: { product: string; dest: string; sectionId: string }) {
  if (product === "workbuddy") {
    if (dest === "config") {
      if (sectionId === "account") return <WbAccountSection />;
      if (sectionId === "client") return <WbClientSection />;
      if (sectionId === "cli") return <WbCliSection />;
    }
    if (dest === "automation") {
      if (sectionId === "schedule") return <WbScheduleSection />;
      if (sectionId === "checkin") return <WbCheckinSection />;
      if (sectionId === "notifications") return <WbNotificationsSection />;
    }
    if (dest === "trust") {
      if (sectionId === "diagnostics") return <WbDiagnosticsSection />;
      if (sectionId === "logs") return <WbLogsSection />;
      if (sectionId === "storage") return <WbStorageSection />;
    }
  }
  if (product === "trae") {
    if (dest === "config") {
      if (sectionId === "account") return <TraeAccountSection />;
      if (sectionId === "client") return <TraeClientSection />;
      if (sectionId === "network") return <TraeNetworkSection />;
    }
    if (dest === "automation") {
      if (sectionId === "schedule") return <TraeScheduleSection />;
      if (sectionId === "checkin") return <TraeCheckinPolicySection />;
    }
    if (dest === "trust") {
      if (sectionId === "diagnostics") return <TraeDiagnosticsSection />;
      if (sectionId === "logs") return <TraeLogsSection />;
    }
  }
  if (product === "qoder") {
    if (dest === "config") {
      if (sectionId === "account") return <QoderProgramsSection showAccounts />;
      if (sectionId === "client") return <QoderProgramsSection />;
      if (sectionId === "network") return <QoderNetworkSection />;
    }
    if (dest === "automation" && sectionId === "schedule") return <QoderScheduleSection />;
  }
  if (product === "doubao") {
    if (dest === "automation" && sectionId === "schedule") return <DoubaoAutomationSection />;
  }
  return <Unavailable title="该分区暂无可接入的真实数据源" detail={`${product} · ${dest} · ${sectionId}：v4 不展示本地演示数据，等待对应后端能力接入。`} />;
}
