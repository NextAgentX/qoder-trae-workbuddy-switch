import { useShallow } from "zustand/react/shallow";
import * as api from "@/lib/api";
import { RealTrustPage } from "../RealPages";
import { useState } from "react";
import { toast } from "sonner";

import { PlatformDestinationTabs, type GenericSection } from "../PlatformDestinationTabs";
import { Icon } from "../ui";
import { useV4Store } from "../store";
import { DemoBadge } from "../features/shared/DemoBadge";
import { FusionTrustWorkbench } from "../features/fusion/trust/FusionTrustWorkbench";
import "./v4-owned-pages.css";

const ORIGINAL = "请检查 Authorization: Bearer sk-live-7f3a9c2e 对应账号 jackey@example.com，证件 440305199001011234，结果发到 13800138000。";

function escHtml(s: string) {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

function TrustDemoPage() {
  const store = useV4Store(useShallow((s) => ({
    maskOn: s.maskOn, maskMode: s.maskMode, maskCustom: s.maskCustom, audit: s.audit,
    auditFilter: s.auditFilter, auditQuery: s.auditQuery, egress: s.egress, sync: s.sync,
    readonly: s.readonly, pairingCode: s.pairingCode, addAudit: s.addAudit, set: s.set,
  })));
  const [diagOptions, setDiagOptions] = useState({ route: true, perf: false, wiring: true });
  const [diagDone, setDiagDone] = useState(false);
  const [egressChecked, setEgressChecked] = useState("今天 11:20");
  const [backupExported, setBackupExported] = useState(false);

  const guard = () => {
    if (store.readonly) { toast("只读模式下不可执行写操作"); return false; }
    return true;
  };

  const hasBlockRule = store.maskCustom.some((r) => r.mode === "block" && r.pattern && ORIGINAL.includes(r.pattern));
  const blockMode = (store.maskOn && store.maskMode === "block") || (store.maskOn && hasBlockRule);
  const warnMode = store.maskOn && store.maskMode === "warn";
  const maskMode = store.maskOn && store.maskMode === "mask" && !hasBlockRule;
  let masked = '请检查 Authorization: Bearer <span class="ph">{{KEY_7K2M9QXR}}</span> 对应账号 <span class="ph">{{EMAIL_2F8A1C7D}}</span>，证件 <span class="ph">{{ID_44B1E8F2}}</span>，结果发到 <span class="ph">{{PHONE_9D3C0A12}}</span>。';
  store.maskCustom.forEach((r, i) => {
    if (!r.pattern || r.mode === "block") return;
    masked = masked.split(escHtml(r.pattern)).join(`<span class="ph">{{${escHtml(r.label || "CUSTOM")}_${i + 1}}}</span>`);
  });
  const modeDesc = !store.maskOn ? "<b>已关闭（原型演示）</b> · 原文会直接发往上游 —— 审计仍记录「未遮罩」，不推荐。"
    : blockMode ? "<b>block · 命中即阻断</b> · 返回 422 err.privacy.blocked，请求不会发往上游（fail-closed）。"
    : store.maskMode === "warn" ? "<b>warn · 仅警示</b> · 原文会发往上游，同时写审计与收件箱提示；适合灰度观察期。"
    : "<b>mode: mask</b> · 出站前替换为稳定占位符，回复与 tool_calls 增量回填；检测器异常时返回 503，绝不发原文。";

  const maskNode = (
    <>
      <section className="card">
        <div className="card-head"><h3>隐私遮罩</h3><span className="card-sub">on_request / on_event / on_response · fail-closed</span><span className="grow" /><span className="anno">WP-B</span>
          <button type="button" className={`switch ${store.maskOn ? "on" : ""}`} data-write="" data-act="mask-toggle" role="switch" aria-label="开关隐私遮罩" aria-checked={store.maskOn} onClick={() => {
            if (!guard()) return;
            const next = !store.maskOn;
            store.set({ maskOn: next });
            store.addAudit("遮罩", `隐私遮罩总开关：${next ? "开启" : "关闭"}`, "成功");
            toast(`隐私遮罩已${next ? "开启" : "关闭"}`);
          }} />
        </div>
        <div className="toolbar" style={{ marginBottom: 8 }}>
          <span className="tiny">模式</span>
          <div className="seg">
            {(["mask", "warn", "block"] as const).map((m) => (
              <button key={m} type="button" className={store.maskMode === m ? "on" : ""} data-write="" data-act={`mask-mode|${m}`} disabled={!store.maskOn} onClick={() => { if (guard()) { store.set({ maskMode: m }); store.addAudit("遮罩", `切换遮罩模式：${m}`, "成功"); } }}>{m}</button>
            ))}
          </div>
          <span className="tiny">当前：<b className="mono">{store.maskOn ? store.maskMode : "off"}</b>{hasBlockRule && store.maskMode !== "block" ? " · 命中自定义阻断规则" : ""}</span>
        </div>
        <div className={`notice ${store.maskOn ? (blockMode ? "warn" : "ok") : "warn"}`} dangerouslySetInnerHTML={{ __html: modeDesc }} />
        <div className={`mask-grid ${store.maskOn ? "" : "mask-off"}`} style={{ marginTop: 12 }}>
          <div className="mask-panel"><div className="mp-head"><Icon name="file" size={13} /> 原始请求（仅本机可见）</div><div className="mp-body raw-warn">{ORIGINAL}</div></div>
          <div className="mask-panel masked"><div className="mp-head"><Icon name="shield" size={13} /> 上游实际收到</div>
            {blockMode ? (
              <div className="mp-body bad-text"><b>已阻断 · 422 err.privacy.blocked</b><br /><span className="tiny">请求未发往上游；命中 {hasBlockRule && store.maskMode !== "block" ? "自定义阻断规则" : "block 模式"}，失败策略 fail-closed。</span></div>
            ) : maskMode ? (
              <div className="mp-body" dangerouslySetInnerHTML={{ __html: masked }} />
            ) : (
              <div className="mp-body raw-warn">{ORIGINAL}{warnMode ? <div className="warn-text" style={{ marginTop: 6 }}>⚠ warn 模式：原文已发往上游，同时写入审计警示（不阻断）。</div> : null}</div>
            )}
          </div>
        </div>
        <div className="tiny" style={{ marginTop: 8 }}>同值同占位（prompt cache 前缀稳定）；映射表只在内存（LRU 50k / TTL 24h），重启即失效；审计只记类型 / 长度 / 前 3 位 / 占位符。</div>
      </section>
      <section className="card" style={{ marginTop: 12 }}>
        <div className="card-head"><h3>检测规则</h3><span className="card-sub">v1 只做规则，不做本地小模型</span><span className="grow" /><span className="chip outline">自定义 {store.maskCustom.length} 条</span></div>
        {[["API Key / Bearer / PEM 私钥 / JWT", "sk- · Bearer · PEM · JWT"], ["邮箱", "标准邮箱格式"], ["手机号 / 证件 / 银行卡", "含校验位规则"]].map((r) => (
          <div className="kv" key={r[0]}><span className="k">{r[0]}</span><span className="v"><span className="chip ok">启用</span><span className="mono tiny">{r[1]}</span></span></div>
        ))}
        {store.maskCustom.map((r, i) => (
          <div className="kv" data-mask-rule={i} key={`${r.pattern}-${i}`}><span className="k">{r.label || "CUSTOM"} <span className="mono tiny">{r.pattern}</span></span><span className="v"><span className={`chip ${r.mode === "block" ? "bad" : "info"}`}>{r.mode === "block" ? "block" : "mask"}</span><button type="button" className="btn sm ghost" data-write="" data-act={`mask-rule-del|${i}`} onClick={() => {
            if (!guard()) return;
            store.set({ maskCustom: store.maskCustom.filter((_, idx) => idx !== i) });
            store.addAudit("遮罩", `删除自定义遮罩规则 #${i + 1}`, "成功");
            toast("已删除规则");
          }}>删除</button></span></div>
        ))}
        <div className="plugin-foot" style={{ marginTop: 10 }}><button type="button" className="btn sm" data-write="" data-act="open-mask-rule" onClick={() => { if (guard()) store.set({ drawer: { type: "mask-rule-add" } }); }}><Icon name="plus" size={12} /> 添加自定义规则</button><span className="tiny">RE2 · 限长 256 · 单中间件 50 ms 超时 · 整链 150 ms</span></div>
      </section>
    </>
  );

  const kinds = ["all", "遮罩", "权限", "路由", "诊断", "自动化"];
  const q = (store.auditQuery || "").trim().toLowerCase();
  const auditRows = store.audit.filter((a) => (store.auditFilter === "all" || a.kind === store.auditFilter) && (!q || `${a.kind} ${a.text} ${a.result} ${a.time}`.toLowerCase().includes(q)));
  const auditNode = (
    <section className="card">
      <div className="card-head"><h3>审计</h3><span className="card-sub">遮罩命中 · 授权 / 撤销 · 规则应用 · 诊断包生成 · 全部只记元数据</span><span className="grow" /><span className="chip outline">{auditRows.length} / {store.audit.length} 条</span></div>
      <div className="toolbar" style={{ marginBottom: 10 }}>
        <div className="seg">{kinds.map((k) => <button key={k} type="button" className={store.auditFilter === k ? "on" : ""} data-act={`audit-filter|${k}`} onClick={() => store.set({ auditFilter: k })}>{k === "all" ? "全部" : k}</button>)}</div>
        <label className="search-input"><Icon name="search" size={13} /><input id="audit-search" type="text" placeholder="搜索摘要 / 类型 / 结果…" value={store.auditQuery || ""} onChange={(e) => store.set({ auditQuery: e.target.value })} /></label>
        {store.auditQuery ? <button type="button" className="btn sm ghost" data-act="audit-clear" onClick={() => store.set({ auditQuery: "", auditFilter: "all" })}>清空</button> : null}
      </div>
      {auditRows.length ? (
        <div className="tbl-wrap"><table className="tbl" data-role="audit-table" style={{ minWidth: 560 }}><thead><tr><th>时间</th><th>类型</th><th>摘要</th><th>结果</th></tr></thead><tbody>
          {auditRows.map((a, i) => (
            <tr data-audit={a.kind} key={`${a.time}-${i}`}><td className="mono" style={{ fontSize: 11 }}>{a.time}</td><td><span className="chip">{a.kind}</span></td><td>{a.text}</td><td>{a.result}</td></tr>
          ))}
        </tbody></table></div>
      ) : <div className="empty"><h3>没有匹配的审计记录</h3><p>试试清空筛选或搜索关键词。</p><button type="button" className="btn" data-act="audit-clear" onClick={() => store.set({ auditQuery: "", auditFilter: "all" })}>清空筛选</button></div>}
      <div className="notice" style={{ marginTop: 10 }}>原值 0 落盘：审计不包含请求正文、凭据或遮罩前的值；保留 30 天（可配）。</div>
    </section>
  );

  const kb = 120 + (diagOptions.route ? 40 : 0) + (diagOptions.wiring ? 24 : 0) + (diagOptions.perf ? 18 : 0);
  const diagNode = (
    <section className="card">
      <div className="card-head"><h3>脱敏诊断包</h3><DemoBadge /><span className="card-sub">只写本地文件 · 不自动上传</span><span className="grow" /><span className="anno">X8</span></div>
      <div className="grid cols-2">
        <div>
          <div className="kv"><span className="k">固定元数据</span><span className="v">网关配置摘要 · 错误码 · doctor 检查项（120 KB）</span></div>
          <div className="kv"><span className="k">可选项</span><span className="v" style={{ flexWrap: "wrap", justifyContent: "flex-end" }}>
            <label className="check-chip"><input type="checkbox" data-diag-opt="route" checked={diagOptions.route} onChange={(e) => setDiagOptions({ ...diagOptions, route: e.target.checked })} /> 路由决策摘要 +40 KB</label>
            <label className="check-chip"><input type="checkbox" data-diag-opt="wiring" checked={diagOptions.wiring} onChange={(e) => setDiagOptions({ ...diagOptions, wiring: e.target.checked })} /> wiring 预检 +24 KB</label>
            <label className="check-chip"><input type="checkbox" data-diag-opt="perf" checked={diagOptions.perf} onChange={(e) => setDiagOptions({ ...diagOptions, perf: e.target.checked })} /> 性能采样 +18 KB</label>
          </span></div>
          <div className="kv"><span className="k">剔除</span><span className="v">凭据 · 请求正文 · 通知配置 · 账号隐私字段</span></div>
          <div className="kv"><span className="k">上传</span><span className="v">从不自动上传（§6）</span></div>
        </div>
        <div>
          <button type="button" className="btn primary" data-write="" data-act="gen-diag" onClick={() => { if (guard()) { setDiagDone(true); store.addAudit("诊断", `生成脱敏诊断包（${kb} KB，原值 0 命中）`, "成功"); toast(`脱敏诊断包已生成（${kb} KB）`); } }}><Icon name="shield" size={13} /> 生成脱敏诊断包（{kb} KB）</button>
          {diagDone ? (
            <div className="notice ok" style={{ marginTop: 10 }} data-role="diag-result">
              <b>diagnostics-20261217-1126.zip · {kb} KB</b><br />
              <span className="chip ok">原值 0 命中</span> <span className="chip ok">预检通过</span> <span className="chip">仅本地文件</span><br />
              <span className="tiny">已写入本地用户目录，等待你决定发给谁。</span><br />
              <button type="button" className="btn sm" style={{ marginTop: 8 }} data-write="" data-act="save-diag" onClick={() => { if (guard()) { store.addAudit("诊断", "另存脱敏诊断包", "成功"); toast("已另存脱敏诊断包"); } }}><Icon name="file" size={12} /> 另存为…</button>
            </div>
          ) : <div className="notice" style={{ marginTop: 10 }}>点击生成后会先跑一次脱敏预检；发现原值残留会中止并指出位置。</div>}
        </div>
      </div>
    </section>
  );

  const anomalies = store.egress.filter((e) => e.suspicious && e.allowed).length;
  const egressNode = (
    <section className="card">
      <div className="card-head"><h3>出站连接监视</h3><span className="card-sub">默认零出站；任何新增外联都会出现在这里</span><span className="grow" /><span className="chip outline">最近检查：{egressChecked}</span>
        <button type="button" className="btn sm" data-write="" data-act="egress-refresh" onClick={() => { if (guard()) { setEgressChecked("今天 11:24"); store.addAudit("诊断", "刷新出站连接监视", "成功"); toast("已刷新出站连接列表"); } }}><Icon name="refresh" size={12} /> 刷新</button></div>
      <div className="tbl-wrap"><table className="tbl" style={{ minWidth: 640 }}><thead><tr><th>域名</th><th>用途</th><th>触发方式</th><th>状态</th><th>允许</th></tr></thead><tbody>
        {store.egress.map((e) => (
          <tr data-egress={e.id} key={e.id}>
            <td className="mono tiny">{e.domain}</td>
            <td>{e.purpose}</td>
            <td className="tiny">{e.trigger}</td>
            <td><span className={`chip ${e.suspicious && e.allowed ? "bad" : e.allowed ? "ok" : ""}`}>{e.suspicious && e.allowed ? "异常外联" : e.allowed ? "允许" : "已阻止"}</span></td>
            <td><button type="button" className={`switch ${e.allowed ? "on" : ""}`} data-write="" data-act={`egress-toggle|${e.id}`} role="switch" aria-label={`允许出站 ${e.domain}`} aria-checked={e.allowed} onClick={() => {
              if (!guard()) return;
              store.set({ egress: store.egress.map((x) => (x.id === e.id ? { ...x, allowed: !x.allowed } : x)) });
              store.addAudit("权限", `${e.allowed ? "阻止" : "允许"}出站 ${e.domain}`, "成功");
            }} /></td>
          </tr>
        ))}
      </tbody></table></div>
      <div className={`notice ${anomalies ? "warn" : ""}`} style={{ marginTop: 10 }}>{anomalies ? <>有 <b>{anomalies}</b> 个异常外联处于允许状态：已进入概览行动收件箱，建议立即阻止。</> : "本页只读本机连接日志；异常外联（未授权域名）会标红并进入行动收件箱。当前无异常。"}</div>
    </section>
  );

  const syncNode = (
    <div className="grid cols-2">
      <section className="card">
        <div className="card-head"><h3>E2EE 多设备同步</h3><DemoBadge /><span className={`chip ${store.sync.configured ? "ok" : ""}`}>{store.sync.configured ? `已配置 · ${store.sync.provider}` : "未配置"}</span><span className="grow" /><span className="anno">X9 · 第二波 L</span></div>
        <div className="tiny" style={{ lineHeight: 1.65 }}>客户端加密后再上传到用户自建 WebDAV / S3 / 网盘目录；同步范围白名单：配置（非凭据）/ wiring 方案 / 路由规则 / 预设 / 账本聚合 / 设置。<b>不同步账号库</b>。</div>
        <div className="kv" style={{ marginTop: 8 }}><span className="k">远端</span><span className="v mono tiny">{store.sync.configured ? store.sync.endpoint : "—"}</span></div>
        <div className="kv"><span className="k">最近同步</span><span className="v">{store.sync.last}</span></div>
        <div className="plugin-foot" style={{ marginTop: 10 }}>
          <button type="button" className="btn sm" data-write="" data-act="open-sync-config" onClick={() => { if (guard()) store.set({ drawer: { type: "sync-config" } }); }}>{store.sync.configured ? "修改配置" : "配置同步"}</button>
          <button type="button" className="btn sm primary" data-write="" data-act="sync-now" disabled={!store.sync.configured} onClick={() => {
            if (!guard() || !store.sync.configured) return;
            const d = new Date();
            const hh = [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
            store.set({ sync: { ...store.sync, last: `今天 ${hh} · 已同步（加密）` } });
            store.addAudit("同步", "立即同步（E2EE · 白名单范围）", "成功");
            toast("已完成端到端加密同步");
          }}><Icon name="refresh" size={12} /> 立即同步</button>
          <span className="chip outline">默认关</span>
        </div>
      </section>
      <section className="card">
        <div className="card-head"><h3>远程只读</h3><DemoBadge /><span className={`chip ${store.readonly ? "warn" : ""}`}>{store.readonly ? "预览中" : "未开启"}</span><span className="grow" /><span className="anno">X9 · DP-15</span></div>
        <div className="tiny" style={{ lineHeight: 1.65 }}>局域网 + 配对码（先做）；可查看状态 / 额度 / 请求解释，所有写操作禁用并解释原因。下面是原型演示开关：</div>
        {store.pairingCode ? <div className="kv"><span className="k">当前配对码</span><span className="v mono">{store.pairingCode} <span className="tiny">（10 分钟有效 · 一次性）</span></span></div> : null}
        <div className="plugin-foot" style={{ marginTop: 10 }}>
          <button type="button" className="btn sm" aria-pressed={store.readonly} data-act="toggle-readonly" onClick={() => { const next = !store.readonly; store.set({ readonly: next }); toast(next ? "已进入远程只读预览：写操作全部禁用" : "已退出只读预览"); }}>{store.readonly ? "退出只读预览" : "开启只读预览"}</button>
          <button type="button" className="btn sm" data-write="" data-act="remote-pairing" onClick={() => { if (guard()) { store.set({ pairingCode: "884 219" }); store.addAudit("权限", "生成远程只读配对码（10 分钟一次性）", "成功"); toast("已生成配对码：884 219（10 分钟内有效）"); } }}><Icon name="shield" size={12} /> 生成配对码</button>
          <span className="tiny">开启后顶栏出现只读带，带 <span className="code-inline">data-write</span> 的动作全部禁用。</span>
        </div>
      </section>
      <section className="card">
        <div className="card-head"><h3>加密备份</h3><DemoBadge /><span className={`chip ${backupExported ? "ok" : ""}`}>{backupExported ? "已导出" : "已就绪"}</span></div>
        <div className="tiny" style={{ lineHeight: 1.65 }}>PBKDF2 + AES-256-GCM 的 <span className="code-inline">.buddy-backup</span> 信封；导出 / 预览 / 事务导入；迁移冻结（换机后旧机自动任务暂停）。</div>
        <div className="plugin-foot" style={{ marginTop: 10 }}>
          <button type="button" className="btn sm" data-write="" data-act="export-backup" onClick={() => { if (guard()) { setBackupExported(true); store.addAudit("诊断", "导出加密备份 .buddy-backup", "成功"); toast("已导出加密备份 .buddy-backup（PBKDF2 + AES-256-GCM）"); } }}>导出加密备份</button>
          <button type="button" className="btn sm" data-write="" data-act="open-backup-import" onClick={() => { if (guard()) toast("选择 .buddy-backup 文件：先预览变更，再事务导入"); }}>导入备份…</button>
        </div>
      </section>
      <section className="card">
        <div className="card-head"><h3>风险标签与自愈</h3><span className="chip outline">WP-I · X2</span></div>
        <div className="kv"><span className="k">风险标签</span><span className="v">低 6 · 中 1 · 高 1</span></div>
        <div className="kv"><span className="k">自愈剧本</span><span className="v">429 冷却 → 自动换号；needs_relogin → 通知</span></div>
        <div className="kv"><span className="k">异常外联</span><span className="v">{anomalies ? <span className="chip bad">{anomalies} 个待处理</span> : <span className="chip ok">0</span>}</span></div>
        <div className="tiny" style={{ marginTop: 6 }}>只做「降低风险」，不做「对抗检测」（§6）。</div>
      </section>
    </div>
  );

  /* 危险操作：不可逆动作需二次确认；真实重置由各 Agent 插件分区提供，这里不伪造后端执行。 */
  const confirmDanger = (label: string) => {
    if (!guard()) return;
    if (!window.confirm(`确认执行「${label}」？该操作不可逆，将写入审计。`)) return;
    store.addAudit("危险操作", `${label}（二次确认后）`, "成功");
    toast(`已记录：${label}（演示模式，真实执行以 Agent 插件分区为准）`);
  };
  const dangerNode = (
    <section className="card">
      <div className="card-head"><h3>危险操作</h3><span className="chip warn">不可逆 · 需二次确认</span><span className="grow" /><span className="anno">DP-15</span></div>
      <div className="tiny" style={{ lineHeight: 1.65, marginBottom: 10 }}>重置客户端状态、重置设备标识等不可逆动作只在对应 Agent 插件分区提供真实实现；通用能力这里只做二次确认与审计记录，不伪造后端执行。</div>
      <div className="plugin-foot" style={{ gap: 10, flexWrap: "wrap" }}>
        <button type="button" className="btn sm danger" data-write="" data-act="trust-danger-reset-client" onClick={() => confirmDanger("重置客户端状态")}>重置客户端状态</button>
        <button type="button" className="btn sm danger" data-write="" data-act="trust-danger-reset-device" onClick={() => confirmDanger("重置设备标识")}>重置设备标识</button>
      </div>
      <div className="notice" style={{ marginTop: 10 }}>所有危险操作先二次确认，再写入审计；账号库与凭据不受影响。</div>
    </section>
  );

  const generic: GenericSection[] = [
    { id: "mask", label: "隐私遮罩", node: maskNode },
    { id: "audit", label: "审计", node: auditNode },
    { id: "diag", label: "诊断包", node: diagNode },
    { id: "egress", label: "出站监视", node: egressNode },
    { id: "sync", label: "同步与远程", node: syncNode },
    { id: "danger", label: "危险操作", node: dangerNode },
  ];

  return (
    <PlatformDestinationTabs
      dest="trust"
      eyebrow="安全与扩展"
      anno="WP-B · X8 · X9 · WP-I · 页内平台分类"
      title="隐私与安全"
      subtitle="管理隐私、审计与诊断等通用能力，以及各 Agent 的分区。"
      actions={<><span className={`chip ${store.maskOn ? "ok" : "warn"}`}>遮罩 {store.maskOn ? "开启" : "关闭"}</span>{store.maskOn ? <span className="chip info">mode: {store.maskMode}</span> : null}<span className={`chip ${anomalies ? "bad" : "ok"}`}>外联异常 {anomalies}</span></>}
      generic={generic}
    />
  );
}

export function TrustPage() {
  return api.isDemoMode() ? (
    <>
      <TrustDemoPage />
      <FusionTrustWorkbench />
    </>
  ) : (
    <>
      <RealTrustPage />
      <FusionTrustWorkbench />
    </>
  );
}
