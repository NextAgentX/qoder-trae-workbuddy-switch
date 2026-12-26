/**
 * 隐私与安全（真实数据）—— R1 纯搬移自 src/v4/RealPages.tsx。
 */
import { useEffect, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { Icon } from "../ui";
import { PlatformDestinationTabs, type GenericSection } from "../PlatformDestinationTabs";
import { useAsync } from "../useAsyncData";
import { EgressPanel, MaskPanel } from "../features/policies/TrustPoliciesPanels";
import { useV4Policies } from "../features/policies/useV4Policies";
import { EncryptedBackupCard } from "../features/policies/EncryptedBackupCard";
import { PolicyClientCryptoCard } from "../features/policies/PolicyClientCryptoCard";
import { TrustPolicyPanels } from "../features/policies/TrustPolicyPanels";
import { LoadState, pick, decisionScope, decisionAccount, decisionSummary, decisionTime } from "./real-shared";

export function RealTrustPage() {
  const gwCfg = useAsync(() => api.getGatewayConfig());
  const decisions = useAsync(() => api.getRouteDecisions("", 50));
  const proxy = useAsync(() => api.proxyStatus());
  const gh = useAsync(() => api.getGithubConfig());
  const [ghForm, setGhForm] = useState({ owner: "", repo: "", proxy: "" });
  const [busy, setBusy] = useState(false);
  const [diag, setDiag] = useState<{ name: string; text: string } | null>(null);
  const policies = useV4Policies();

  useEffect(() => { if (gh.data) setGhForm({ owner: gh.data.owner ?? "", repo: gh.data.repo ?? "", proxy: gh.data.proxy ?? "" }); }, [gh.data]);

  async function saveGithub() {
    setBusy(true);
    try { const res = await api.saveGithubConfig({ owner: ghForm.owner.trim(), repo: ghForm.repo.trim(), proxy: ghForm.proxy.trim() }); gh.setData(res); toast("GitHub 配置已保存"); }
    catch (e) { toast(`保存失败：${api.asError(e)}`); } finally { setBusy(false); }
  }
  async function loadDiag() {
    setBusy(true);
    try { const res = await api.exportDiagnostic(); setDiag(res); toast(`诊断包已生成：${res.name}`); }
    catch (e) { toast(`生成失败：${api.asError(e)}`); } finally { setBusy(false); }
  }

  const maskNode = (
    <div className="stack">
      <MaskPanel api={policies} />
      <section className="card">
        <div className="card-head"><h3>网关请求体日志</h3><span className="card-sub">来自 get_gateway_config</span></div>
        <LoadState loading={gwCfg.loading} error={gwCfg.error} />
        {gwCfg.data ? (
          <>
            <div className="kv"><span className="k">log_bodies（是否记录请求体）</span><span className="v"><span className={`chip ${gwCfg.data.log_bodies ? "warn" : "ok"}`}>{gwCfg.data.log_bodies ? "开启" : "关闭"}</span></span></div>
            <div className="kv"><span className="k">log_keep</span><span className="v">{gwCfg.data.log_keep}</span></div>
            <div className="kv"><span className="k">上下文上限</span><span className="v">{gwCfg.data.max_context ? "启用" : "停用"}</span></div>
          </>
        ) : null}
        <div className="tiny" style={{ marginTop: 8 }}>请求体日志默认关闭；修改请前往网关页保存网关配置。</div>
      </section>
    </div>
  );

  const list = (decisions.data?.decisions ?? []) as unknown[];
  const auditNode = (
    <section className="card">
      <div className="card-head"><h3>路由决策审计</h3><span className="card-sub">来自 route_decisions_recent · 最近 50 条</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void decisions.reload()}>刷新</button></div>
      <LoadState loading={decisions.loading} error={decisions.error} />
      {decisions.data ? (list.length ? (
        <div className="tbl-wrap"><table className="tbl" style={{ minWidth: 680 }}><thead><tr><th>时间</th><th>作用域</th><th>账号</th><th>模型</th><th>决策</th></tr></thead><tbody>
          {list.map((d, i) => {
            const summary = decisionSummary(d);
            return <tr key={i}><td className="mono tiny">{decisionTime(d)}</td><td className="tiny">{decisionScope(d)}</td><td>{decisionAccount(d)}</td><td className="mono tiny">{pick(d, ["model", "modelId", "endpoint"])}</td><td className="tiny">{summary}</td></tr>;
          })}
        </tbody></table></div>
      ) : <div className="empty" style={{ padding: 20 }}><p>还没有路由决策记录。发起网关请求后，可在此查看真实决策与候选信息。</p></div>) : null}
      <div className="notice" style={{ marginTop: 10 }}>审计只展示后端实际记录的决策；规则命中、中间件字段记录来自 route_decisions，不在前端补造。</div>
    </section>
  );

  const diagNode = (
    <section className="card">
      <div className="card-head"><h3>诊断包</h3><span className="card-sub">来自 export_diagnostic · 脱敏文本</span><span className="grow" /><button type="button" className="btn sm primary" data-write="" disabled={busy} onClick={() => void loadDiag()}>{busy ? "生成中…" : "生成诊断包"}</button></div>
      <div className="notice">诊断包用于排查问题，不包含账号凭据明文；生成后可复制保存。系统体检与凭据健康在「WorkBuddy › 诊断」分区。</div>
      {diag ? (
        <>
          <div className="kv"><span className="k">文件名</span><span className="v mono">{diag.name}</span></div>
          <div className="pre" style={{ maxHeight: 320, overflow: "auto", whiteSpace: "pre-wrap" }} data-role="diag-preview">{diag.text}</div>
          <div className="plugin-foot" style={{ marginTop: 10 }}>
            <button type="button" className="btn sm" onClick={() => { void navigator.clipboard?.writeText(diag.text).catch(() => {}); toast("已复制诊断包内容"); }}><Icon name="copy" size={12} /> 复制内容</button>
            <a className="btn sm" href={`data:text/plain;charset=utf-8,${encodeURIComponent(diag.text)}`} download={diag.name} data-act="download-diag">下载诊断包</a>
          </div>
        </>
      ) : null}
    </section>
  );

  const egressNode = (
    <div className="stack">
      <EgressPanel api={policies} />
      <section className="card">
        <div className="card-head"><h3>系统代理与网关代理状态</h3><span className="card-sub">来自 proxy_status</span><span className="grow" /><button type="button" className="btn sm ghost" onClick={() => void proxy.reload()}>刷新</button></div>
        <LoadState loading={proxy.loading} error={proxy.error} />
        {proxy.data ? (
          <>
            <div className="kv"><span className="k">系统代理已启用</span><span className="v"><span className={`chip ${proxy.data.enabled ? "ok" : ""}`}>{proxy.data.enabled ? "是" : "否"}</span></span></div>
            <div className="kv"><span className="k">网关基地址</span><span className="v mono">{proxy.data.gatewayBase ?? "—"}</span></div>
          </>
        ) : null}
        <div className="tiny" style={{ marginTop: 8 }}>当前隐私边界：网关只监听本机回环（除非显式允许非回环）；上游请求由各 Agent 适配器按对应域名发起。</div>
      </section>
    </div>
  );

  const syncNode = (
    <section className="card">
      <div className="card-head"><h3>GitHub 配置</h3><span className="card-sub">真实读写 get/save_github_config</span></div>
      <LoadState loading={gh.loading} error={gh.error} />
      <div className="v4-form-grid">
        <label className="field"><span>owner</span><input value={ghForm.owner} onChange={(e) => setGhForm((f) => ({ ...f, owner: e.target.value }))} /></label>
        <label className="field"><span>repo</span><input value={ghForm.repo} onChange={(e) => setGhForm((f) => ({ ...f, repo: e.target.value }))} /></label>
        <label className="field"><span>proxy</span><input value={ghForm.proxy} onChange={(e) => setGhForm((f) => ({ ...f, proxy: e.target.value }))} /></label>
      </div>
      <div className="plugin-foot"><button type="button" className="btn sm primary" data-write="" disabled={busy} onClick={() => void saveGithub()}><Icon name="check" size={12} /> 保存 GitHub 配置</button></div>
      <div className="notice" style={{ marginTop: 10 }}>远程同步 / 多端合并尚未接入 v4；本页不提供假同步开关。GitHub 配置仅保存到本机真实配置文件。</div>
    </section>
  );

  // A9：E2EE / 远程只读 / 风险标签 / 通用重置均为真实策略表单（写 v4_policies 新段），
  // 并如实标注「仅本地策略配置，不执行网络同步 / 监听 / 伪造评分」。
  const syncBoundaryNode = <TrustPolicyPanels api={policies} />;

  const dangerNode = (
    <section className="card" data-role="trust-danger">
      <div className="card-head"><h3>危险操作</h3><span className="chip warn">不可逆 · 需二次确认</span></div>
      <div className="tiny" style={{ lineHeight: 1.65, marginBottom: 10 }}>
        重置客户端状态、重置设备标识等不可逆动作由对应 Agent 插件分区提供真实实现（例如 Trae Agent 能力中的设备标识重置）；v4 通用控制面暂无对应后端命令，这里不伪造执行、不写假审计。
      </div>
      <div className="plugin-foot" style={{ gap: 10, flexWrap: "wrap" }}>
        <button type="button" className="btn sm danger" disabled title="v4 通用控制面未接入该命令">重置客户端状态（未接入）</button>
        <button type="button" className="btn sm danger" disabled title="v4 通用控制面未接入该命令">重置设备标识（未接入）</button>
      </div>
      <div className="notice" style={{ marginTop: 10 }}>真实重置请前往「配置与接入 › 对应 Agent › 安全与诊断」分区；操作前请先在设置中导出备份。</div>
    </section>
  );

  const generic: GenericSection[] = [
    { id: "mask", label: "隐私遮罩", node: maskNode },
    { id: "audit", label: "审计", node: auditNode },
    { id: "diag", label: "诊断包", node: diagNode },
    { id: "egress", label: "出站监视", node: egressNode },
    { id: "sync", label: "同步与远程", node: <div className="stack">{syncNode}<EncryptedBackupCard /><PolicyClientCryptoCard />{syncBoundaryNode}</div> },
    { id: "danger", label: "危险操作", node: dangerNode },
  ];
  return (
    <PlatformDestinationTabs dest="trust" eyebrow="安全与扩展" title="隐私与安全" subtitle="管理隐私、审计与诊断等通用能力，以及各 Agent 的分区。" generic={generic} />
  );
}
