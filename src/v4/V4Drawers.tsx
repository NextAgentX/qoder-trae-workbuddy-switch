import { useShallow } from "zustand/react/shallow";
import { useMemo, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { traeVariantOf } from "@/pages/aggregate-accounts-page-helpers";
import { V4Drawer, Chip, KV } from "./ui";
import {
  PLATFORM_FILTERS,
  platformKeyOfScope,
  scopeLabelOf,
  useV4Store,
  type V4Dest,
  type V4PlatformKey,
} from "./store";
import type { V4Account } from "./useAccountsData";
import {
  AxesDrawer, DesignNotesDrawer, DiffDrawer, GroupNewDrawer, ManifestDrawer, MaskRuleAddDrawer,
  MwConfigDrawer, PluginDetailDrawer, ProfileDrawer, ProfileLocalDrawer, SyncConfigDrawer,
} from "./V4ExtraDrawers";

const REAL_SCOPES = [
  "wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global",
  "doubao-cn", "loomy-cn", "raccoon-cn",
];


function AddAccountDrawer({ onClose }: { onClose: () => void }) {
  const store = useV4Store(useShallow((s) => ({ accountOverrides: s.accountOverrides, addAudit: s.addAudit, set: s.set })));
  const [platform, setPlatform] = useState<V4PlatformKey | "">("");
  const [scope, setScope] = useState("");
  const [email, setEmail] = useState("");
  const [note, setNote] = useState("");
  const [mode, setMode] = useState("浏览器 OAuth 登录（推荐）");
  const [token, setToken] = useState("");
  const [error, setError] = useState("");
  const [testMsg, setTestMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const scopes = platform ? REAL_SCOPES.filter((s) => platformKeyOfScope(s) === platform) : [];
  const external = platform === "external";

  function test() {
    if (email.includes("@")) setTestMsg({ ok: true, text: `测通成功 · ${email} 登录链路 200 OK（演示模式）` });
    else setTestMsg({ ok: false, text: "请先填写有效邮箱" });
  }
  function confirm() {
    if (!platform || !scope || platformKeyOfScope(scope) !== platform) {
      const msg = "请先显式选择所属平台与区域 / 作用域";
      setError(msg); toast(msg); return;
    }
    const mail = email.trim();
    if (!mail.includes("@")) { const msg = "请填写有效邮箱"; setError(msg); toast(msg); return; }
    const finalNote = note.trim() || "手动添加";
    const prev = store.accountOverrides[scope]?.added ?? [];
    if (prev.some((a) => a.name === mail)) { const msg = `该账号已存在于 ${scopeLabelOf(scope)}`; setError(msg); toast(msg); return; }
    store.set({
      accountOverrides: {
        ...store.accountOverrides,
        [scope]: {
          ...store.accountOverrides[scope],
          added: [...prev, { id: `added-${Date.now()}`, scope, name: mail, note: finalNote }],
        },
      },
    });
    store.addAudit("账号", `添加账号 ${mail}（${scopeLabelOf(scope)} · ${scope}）`, "成功");
    toast(`账号已添加到 ${scopeLabelOf(scope)}：${mail}`);
    onClose();
  }

  return (
    <V4Drawer
      title="添加账号 · 必须选择平台与区域"
      onClose={onClose}
      data-role="add-account-drawer"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button><button type="button" className="btn" data-write="" data-act="acc-test" onClick={test}>测通</button><button type="button" className="btn primary" data-write="" data-act="acc-save" data-testid="confirm-add-account" onClick={confirm}>添加账号</button></>}
    >
      <label className="field"><span>所属平台（必选）</span>
        <select id="acc-platform" data-testid="add-account-platform" data-role="add-account-platform" value={platform} onChange={(e) => { setPlatform(e.target.value as V4PlatformKey | ""); setScope(""); setError(""); setTestMsg(null); }}>
          <option value="">请选择平台…</option>
          {(Object.keys(PLATFORM_FILTERS) as V4PlatformKey[]).filter((k) => k !== "all").map((k) => <option key={k} value={k}>{PLATFORM_FILTERS[k].label}</option>)}
        </select>
      </label>
      <label className="field"><span>所属区域 / 作用域（必选）</span>
        <select id="acc-scope-region" data-testid="add-account-scope" data-role="add-account-region" value={scope} disabled={!platform} onChange={(e) => { setScope(e.target.value); setError(""); }}>
          <option value="">{platform ? "请选择区域…" : "请先选择平台"}</option>
          {scopes.map((s) => <option key={s} value={s}>{scopeLabelOf(s)}（{s}）</option>)}
        </select>
      </label>
      <label className="field"><span>账号邮箱 / 标识</span><input id="acc-email" placeholder="name@example.com" value={email} onChange={(e) => { setEmail(e.target.value); setError(""); setTestMsg(null); }} /></label>
      <label className="field"><span>备注</span><input id="acc-note" placeholder="例如：团队共享号 / 备用号" value={note} onChange={(e) => setNote(e.target.value)} /></label>
      <label className="field"><span>登录方式</span>
        <select id="acc-mode" value={mode} onChange={(e) => setMode(e.target.value)}>
          <option>浏览器 OAuth 登录（推荐）</option><option>粘贴 refresh token / cookie</option><option>导入已有凭据文件</option>
        </select>
      </label>
      {mode !== "浏览器 OAuth 登录（推荐）" ? <label className="field"><span>refresh token / cookie（可选，仅存本机 keychain）</span><input id="acc-token" placeholder="留空则走浏览器登录" value={token} onChange={(e) => setToken(e.target.value)} /></label> : null}
      <div className="notice">写操作不猜作用域：必须显式选择平台 + 区域，账号会写入对应数据分区，且只影响该平台 / 区域的当前账号。<br />凭据只存本机 keychain，不进入 Profile、备份与诊断包；添加后可立即测通。</div>
      {external ? <div className="notice">外部平台的账号与余额只读聚合，不参与平台签到或网关账号池。请到「额度」页查看对应平台的外部登录入口。</div> : null}
      {testMsg ? <div className={`notice ${testMsg.ok ? "ok" : "warn"}`} style={{ marginTop: 8 }}>{testMsg.text}</div> : null}
      <div id="acc-test-result" />
      {error ? <div className="notice bad" role="alert">{error}</div> : null}
    </V4Drawer>
  );
}

function BatchCheckinDrawer({ accounts, onClose, reload }: { accounts: V4Account[]; onClose: () => void; reload?: () => Promise<void> }) {
  const store = useV4Store(useShallow((s) => ({ accountOverrides: s.accountOverrides, addAudit: s.addAudit, set: s.set, accountPlatform: s.accountPlatform })));
  const [busy, setBusy] = useState(false);
  const activePlatform: V4PlatformKey = PLATFORM_FILTERS[store.accountPlatform] ? store.accountPlatform : "all";
  const visible = useMemo(
    () => (activePlatform === "all" ? accounts : accounts.filter((a) => a.platform === activePlatform)),
    [accounts, activePlatform],
  );
  const scopes = useMemo(() => {
    const set = new Set<string>();
    for (const a of visible) {
      if (a.platform === "external" || !a.scope) continue;
      set.add(a.scope);
    }
    return [...set];
  }, [visible]);
  const total = scopes.reduce((n, sc) => n + visible.filter((a) => a.scope === sc && a.platform !== "external" && !a.needsRelogin).length, 0);
  async function run() {
    if (!total) return;
    setBusy(true);
    const checked = new Set<string>();
    const errors: string[] = [];
    const demo = api.isDemoMode();
    for (const scope of scopes) {
      const list = visible.filter((a) => a.scope === scope && a.platform !== "external" && !a.needsRelogin);
      if (demo) { list.forEach((a) => checked.add(a.ref)); continue; }
      try {
        if (scope.startsWith("wb-")) {
          for (const account of list) {
            const id = account.ref.includes(":") ? account.ref.slice(account.ref.indexOf(":") + 1) : account.ref;
            try { await api.checkin(id, scope.endsWith("global") ? "global" : "cn"); checked.add(account.ref); } catch (e) { errors.push(`${scope}: ${api.asError(e)}`); }
          }
        } else if (scope.startsWith("trae-")) {
          const variant = traeVariantOf(scope as never);
          await api.traeCheckin({ scope: "all", variant });
          await api.traeRefreshCredits(undefined, variant).catch(() => {});
          list.forEach((a) => checked.add(a.ref));
        } else if (scope.startsWith("qoder-")) {
          for (const account of list) {
            const uid = account.ref.includes(":") ? account.ref.slice(account.ref.indexOf(":") + 1) : account.ref;
            try { await api.qoderCheckinClaim(scope as never, uid); checked.add(account.ref); } catch (e) { errors.push(`${scope}: ${api.asError(e)}`); }
          }
        }
      } catch (e) {
        errors.push(`${scope}: ${api.asError(e)}`);
      }
    }
    const prev = store.accountOverrides;
    const next = { ...prev };
    for (const scope of scopes) {
      const ids = [...new Set([...(next[scope]?.checkedIn ?? []), ...listChecked(checked, scope)])];
      next[scope] = { ...next[scope], checkedIn: ids };
    }
    store.set({ accountOverrides: next });
    /* 签到后的积分以平台真实读数为准：重拉账号与各平台积分，不在前端做 +10 乐观修正。 */
    if (!demo && checked.size > 0) await reload?.();
    store.addAudit("签到", `批量签到 ${scopes.length} 个作用域`, errors.length ? `部分成功 · ${errors.length} 个失败` : "成功");
    toast(errors.length ? `已按作用域批量签到 ${checked.size} 个账号，${errors.length} 项失败：${errors[0]}` : `已按作用域批量签到 ${checked.size} 个账号`);
    setBusy(false);
    onClose();
  }
  return (
    <V4Drawer
      title="批量签到 · 确认影响范围"
      onClose={onClose}
      data-role="batch-checkin"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button><button type="button" className="btn primary" data-write="" data-act="checkin-batch-confirm" data-testid="batch-checkin-confirm" disabled={busy || total === 0} onClick={() => void run()}>{busy ? "执行中…" : `确认批量签到（${total} 个账号）`}</button></>}
    >
      <div className="notice warn">这是跨作用域批量写操作：将按账号所属的平台 / 区域分别提交，不会改变其他配置或当前账号。请确认以下影响范围（当前账号页筛选：<b>{PLATFORM_FILTERS[activePlatform].label}</b>）。</div>
      <div style={{ marginTop: 10 }}>
        {scopes.map((s) => {
          const list = visible.filter((a) => a.scope === s);
          const okCount = list.filter((a) => !a.needsRelogin).length;
          return <div className="kv" data-batch-scope={s} key={s}><span className="k"><Chip outline>{scopeLabelOf(s)}</Chip> <span className="mono tiny">{s}</span></span><span className="v">{okCount} / {list.length} 个账号可签到</span></div>;
        })}
      </div>
      <div className="notice" style={{ marginTop: 10 }}>
        {total
          ? <>冷却中、需重新登录的账号将跳过；外部平台不参与批量签到；将对 <b>{total}</b> 个账号分别发起所属平台的签到，积分以签到后平台返回为准，并分别写入对应作用域的审计。</>
          : "当前筛选范围内没有可签到的账号（外部平台账号不支持批量签到）。"}
      </div>
    </V4Drawer>
  );
}

function listChecked(set: Set<string>, scope: string): string[] {
  return [...set].filter((ref) => ref.startsWith(`${scope}:`));
}

function KeyNewDrawer({ onClose }: { onClose: () => void }) {
  const store = useV4Store(useShallow((s) => ({ addAudit: s.addAudit, localKeys: s.localKeys, set: s.set })));
  const [name, setName] = useState("");
  const [scope, setScope] = useState("");
  const [budget, setBudget] = useState("");
  const [conc, setConc] = useState("4");
  const [error, setError] = useState("");
  function create() {
    const keyName = name.trim();
    if (!keyName) { setError("请填写 Key 名称"); toast("请填写 Key 名称"); return; }
    if (!scope) { setError("请选择授权作用域（平台 · 区域）"); toast("请选择授权作用域（平台 · 区域）"); return; }
    const token = `bs_live_${Math.random().toString(16).slice(2, 14)}`;
    store.set({
      localKeys: [...store.localKeys, {
        id: `lk-${Date.now()}`, name: keyName, token, scopes: [scope], accounts: ["全部"], budget: budget.trim() || "—", conc: Number(conc) || 4, enabled: true,
        created: new Date().toISOString().slice(0, 10),
      }],
    });
    store.addAudit("密钥", `新建 Key ${keyName}（作用域 ${scope}）`, "成功");
    void navigator.clipboard?.writeText(token).catch(() => {});
    toast(`密钥已创建：${keyName}（完整 token 仅显示一次）`);
    onClose();
  }
  return (
    <V4Drawer
      title="新建密钥 · 选择授权作用域"
      onClose={onClose}
      data-role="key-new"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button><button type="button" className="btn primary" data-write="" data-act="save-key" data-testid="key-create-confirm" onClick={create}>创建密钥</button></>}
    >
      <label className="field"><span>Key 名称</span><input id="key-name" placeholder="例如 laptop-claude" value={name} onChange={(e) => { setName(e.target.value); setError(""); }} /></label>
      <label className="field"><span>授权作用域（平台 · 区域，必选）</span>
        <select id="key-scope" data-testid="key-scope" data-role="key-scope-select" value={scope} onChange={(e) => { setScope(e.target.value); setError(""); }}>
          <option value="">请选择平台 · 区域…</option>
          {REAL_SCOPES.map((s) => <option key={s} value={s}>{scopeLabelOf(s)}（{s}）</option>)}
        </select>
      </label>
      <label className="field"><span>月度预算（留空为不限）</span><input id="key-budget" placeholder="$20 / 月" value={budget} onChange={(e) => setBudget(e.target.value)} /></label>
      <label className="field"><span>最大并发</span><input id="key-conc" value={conc} inputMode="numeric" onChange={(e) => setConc(e.target.value)} /></label>
      <div className="notice">新 Key 默认只授权所选作用域（平台 · 区域）；创建后只在本次显示完整 token，请立即保存。</div>
      {error ? <div className="notice bad" role="alert">{error}</div> : null}
    </V4Drawer>
  );
}

function RuleDrawer({ id, onClose }: { id: string; onClose: () => void }) {
  const store = useV4Store(useShallow((s) => ({ addAudit: s.addAudit, rules: s.rules, set: s.set })));
  const existing = store.rules.find((r) => r.id === id);
  const [ruleId, setRuleId] = useState(existing?.id ?? "");
  const [name, setName] = useState(existing?.name ?? "");
  const [order, setOrder] = useState(String(existing?.order ?? 50));
  const [when, setWhen] = useState((existing?.when ?? ["timeRange 22:00–08:00"]).join("; "));
  const [then, setThen] = useState((existing?.then ?? ["prefer 低成本组"]).join("; "));
  const [error, setError] = useState("");
  function save() {
    const rid = ruleId.trim();
    const split = (v: string) => v.split(/[;；]/).map((s) => s.trim()).filter(Boolean);
    if (!rid) { setError("规则 id 不能为空"); return; }
    if (!name.trim()) { setError("规则名称不能为空"); return; }
    if (existing?.locked) { setError("内置规则不可编辑"); return; }
    const whenList = split(when);
    if (!whenList.length) { setError("至少填写一个 when 条件"); return; }
    const thenList = split(then);
    const finalThen = thenList.length ? thenList : ["prefer 低成本组"];
    const next = existing
      ? store.rules.map((r) => (r.id === existing.id ? { ...r, name: name.trim(), order: Number(order) || 50, when: whenList, then: finalThen, draft: true, enabled: false, match: "草稿 · 需仿真 + fixture 后应用" } : r))
      : [...store.rules, { id: rid, order: Number(order) || 50, name: name.trim(), draft: true, enabled: false, when: whenList, then: finalThen, match: "草稿 · 需仿真 + fixture 后应用" }];
    store.set({ rules: next, simCandidateId: rid });
    store.addAudit("路由", `${existing ? "编辑" : "新建"}规则 ${rid}（草稿）`, "成功");
    toast(`已保存草稿规则 ${rid}`);
    onClose();
  }
  return (
    <V4Drawer
      title={existing ? `编辑规则 · ${existing.name}` : "新建路由规则"}
      onClose={onClose}
      wide
      data-role="rule-drawer"
      footer={<><button className="btn" onClick={onClose}>取消</button><button className="btn primary" onClick={save}>保存为草稿</button></>}
    >
      <div className="drawer-note">规则条件是纯函数求值，首条命中，零模型调用。支持 <code className="code-inline">platform = workbuddy</code>、<code className="code-inline">scope = wb-cn</code> 等显式条件。</div>
      <div className="v4-form-grid">
        <label className="field"><span>规则 id</span><input id="rule-id" value={ruleId} disabled={Boolean(existing)} onChange={(e) => setRuleId(e.target.value)} /></label>
        <label className="field"><span>名称</span><input id="rule-name" value={name} onChange={(e) => setName(e.target.value)} /></label>
        <label className="field"><span>顺序</span><input id="rule-order" type="number" value={order} onChange={(e) => setOrder(e.target.value)} /></label>
      </div>
      <label className="field"><span>when（分号分隔）</span><textarea id="rule-when" rows={3} value={when} onChange={(e) => setWhen(e.target.value)} /></label>
      <label className="field"><span>then（分号分隔）</span><textarea id="rule-then" rows={3} value={then} onChange={(e) => setThen(e.target.value)} /></label>
      {error ? <div className="notice bad" role="alert">{error}</div> : null}
    </V4Drawer>
  );
}

function AutoRuleDrawer({ id, onClose }: { id?: string; onClose: () => void }) {
  const store = useV4Store(useShallow((s) => ({ addAudit: s.addAudit, autoRules: s.autoRules, set: s.set })));
  const existing = id ? store.autoRules.find((r) => r.id === id) : undefined;
  const whenOptions = ["客户端配置漂移 > 0 处", "额度预测耗尽 < 2h", "凭据 needs_relogin", "近 15 分钟路由失败率 > 20%"];
  const actionOptions = ["发送通知（飞书）", "切换默认账号", "暂停自动任务", "生成脱敏诊断包"];
  const [name, setName] = useState(existing?.name ?? "配置漂移提醒（新）");
  const [when, setWhen] = useState(existing?.when && whenOptions.includes(existing.when) ? existing.when : whenOptions[0]);
  const [action, setAction] = useState(existing?.action && actionOptions.includes(existing.action) ? existing.action : actionOptions[0]);
  const [error, setError] = useState("");
  function save() {
    const finalName = name.trim() || "配置漂移提醒（新）";
    if (!when) { setError("请选择触发条件"); return; }
    const next = existing
      ? store.autoRules.map((r) => (r.id === existing.id ? { ...r, name: finalName, when, action } : r))
      : [...store.autoRules, { id: `auto-${Date.now()}`, name: finalName, when, action, on: false, last: "从未运行" }];
    store.set({ autoRules: next });
    store.addAudit("自动化", `${existing ? "编辑" : "新建"}规则「${finalName}」`, "成功");
    toast(existing ? "规则已保存" : "规则已保存（默认关闭）");
    onClose();
  }
  return (
    <V4Drawer title={existing ? `编辑自动化规则 · ${existing.name}` : "新建自动化规则"} onClose={onClose} data-role="auto-rule-drawer"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button><button type="button" className="btn primary" data-write="" data-act="save-auto" onClick={save}>保存规则</button></>}>
      <label className="field"><span>规则名称</span><input id="auto-name" value={name} placeholder="规则名称" onChange={(e) => setName(e.target.value)} /></label>
      <label className="field"><span>触发条件</span>
        <select id="auto-when" value={when} onChange={(e) => setWhen(e.target.value)}>
          {whenOptions.map((w) => <option key={w}>{w}</option>)}
        </select>
      </label>
      <label className="field"><span>执行动作（内置安全动作白名单）</span>
        <select id="auto-action" value={action} onChange={(e) => setAction(e.target.value)}>
          {actionOptions.map((a) => <option key={a}>{a}</option>)}
        </select>
        <div className="hint">不允许任意脚本或 HTTP 回调动作（§6）。</div>
      </label>
      <div className="notice">{existing ? "修改会写入审计；规则保持当前启停状态。" : "新规则默认关闭；保存后可在列表中手动启用。"}</div>
      {error ? <div className="notice bad" role="alert">{error}</div> : null}
    </V4Drawer>
  );
}

function ConsentDrawer({ onClose }: { onClose: () => void }) {
  const store = useV4Store(useShallow((s) => ({ addAudit: s.addAudit, pluginConsent: s.pluginConsent, set: s.set })));
  function decide(value: "always" | "once" | "denied") {
    store.set({ pluginConsent: value });
    store.addAudit("扩展", `feishu-bridge 授权：${value === "always" ? "始终允许" : value === "once" ? "仅本次允许" : "拒绝"}`, "成功");
    toast(value === "denied" ? "已拒绝 feishu-bridge 的能力申请" : "已授权 feishu-bridge");
    onClose();
  }
  return (
    <V4Drawer title="feishu-bridge 能力授权" onClose={onClose} data-role="consent-drawer"
      footer={<><button type="button" className="btn bad" data-act="consent|denied" onClick={() => decide("denied")}>拒绝</button><button type="button" className="btn" data-act="consent|once" onClick={() => decide("once")}>仅本次允许</button><button type="button" className="btn primary" data-act="consent|always" onClick={() => decide("always")}>始终允许</button></>}>
      <div className="drawer-note">外部插件 <code className="code-inline">feishu-bridge 0.3.1</code>（sidecar）默认不加载。它申请以下 2 项能力：</div>
      <div className="v4-perm-list">
        <div><b>notify:send</b><span>向已配置的飞书通知渠道投递消息</span></div>
        <div><b>config:read</b><span>读取通知渠道配置（不包含账号凭据）</span></div>
      </div>
      <div className="notice">当前状态：{store.pluginConsent === "pending" ? "待授权" : store.pluginConsent === "always" ? "始终允许" : store.pluginConsent === "once" ? "仅本次允许" : "已拒绝"}。授权变更会写入审计台账。</div>
    </V4Drawer>
  );
}

export function V4Drawers({ accounts, navigate, reload }: { accounts: V4Account[]; navigate: (dest: V4Dest) => void; reload?: () => Promise<void> }) {
  const drawer = useV4Store((s) => s.drawer);
  const store = useV4Store(useShallow((s) => ({ addAudit: s.addAudit, localLogs: s.localLogs, set: s.set, tls: s.tls })));
  const close = () => store.set({ drawer: null });
  if (!drawer) return null;

  switch (drawer.type) {
    case "design-notes": return <DesignNotesDrawer onClose={close} />;
    case "axes": return <AxesDrawer onClose={close} />;
    case "add-account": return <AddAccountDrawer onClose={close} />;
    case "batch-checkin": return <BatchCheckinDrawer accounts={accounts} onClose={close} reload={reload} />;
    case "key-new": return <KeyNewDrawer onClose={close} />;
    case "rule": return drawer.payload === "__new__" ? <RuleDrawer id="" onClose={close} /> : <RuleDrawer id={drawer.payload} onClose={close} />;
    case "auto-new": return <AutoRuleDrawer onClose={close} />;
    case "auto-edit": return <AutoRuleDrawer id={drawer.payload} onClose={close} />;
    case "consent": return <ConsentDrawer onClose={close} />;
    case "account": {
      const account = accounts.find((a) => a.ref === drawer.payload);
      return (
        <V4Drawer title="账号详情" onClose={close} data-role="account-detail">
          {account ? (
            <>
              <KV k="账号">{account.name}</KV>
              <KV k="平台 · 区域">{scopeLabelOf(account.scope)}</KV>
              <KV k="状态"><Chip tone={account.tone}>{account.state}</Chip></KV>
              <KV k="额度">{account.credits}</KV>
              <KV k="说明">{account.note || account.subtitle || "—"}</KV>
              <div className="drawer-note">状态变更与写操作（切换、签到、重新登录）均作用于该账号所属作用域：{scopeLabelOf(account.scope)}。</div>
              <button type="button" className="btn" onClick={() => { navigate("accounts"); close(); }}>到账号页查看</button>
            </>
          ) : <div className="notice">账号不存在或已移除。</div>}
        </V4Drawer>
      );
    }
    case "trace": {
      const log = store.localLogs.find((l) => l.id === drawer.payload);
      return (
        <V4Drawer title={`请求追踪 · ${drawer.payload}`} onClose={close} data-role="trace-drawer">
          {log ? (
            <>
              <KV k="平台 / 区域"><Chip outline>{scopeLabelOf(log.scope)}</Chip></KV>
              <KV k="模型" mono>{log.model}</KV>
              <KV k="账号">{log.account}</KV>
              <KV k="命中规则">{log.rule}</KV>
              <KV k="结果">{log.result} · {log.latency}</KV>
              <KV k="隐私遮罩">{log.masked} 处</KV>
              <div className="drawer-note">该请求的授权作用域是 {scopeLabelOf(log.scope)}。平台 / 区域在请求进入时即固定，路由与换号不会跨作用域。</div>
            </>
          ) : <div className="notice">未找到请求记录。</div>}
        </V4Drawer>
      );
    }
    case "plugin-detail": return <PluginDetailDrawer id={drawer.payload} onClose={close} />;
    case "open-manifest": return <ManifestDrawer onClose={close} />;
    case "diff": return <DiffDrawer onClose={close} />;
    case "mask-rule-add": return <MaskRuleAddDrawer onClose={close} />;
    case "sync-config": return <SyncConfigDrawer onClose={close} />;
    case "mw-config": return <MwConfigDrawer id={drawer.payload} onClose={close} />;
    case "group-new": return <GroupNewDrawer onClose={close} />;
    case "profile": return <ProfileDrawer onClose={close} />;
    case "profile-local": return <ProfileLocalDrawer onClose={close} />;
    case "impact": {
      return (
        <V4Drawer title="变更影响预览" onClose={close} data-role="impact-drawer">
          <div className="drawer-note">应用预设前先预览影响范围；不会修改任何账号凭据，也不会跨作用域写入。</div>
          <div className="notice">受影响的通用配置：模型别名、路由组、中间件与项目 Profile 片段。平台账号与凭据不受影响。</div>
        </V4Drawer>
      );
    }
    case "tls": {
      const tls = store.tls;
      return (
        <V4Drawer title="配置企业 CA（上游 TLS）" onClose={close} data-role="tls-drawer"
          footer={<><button className="btn" onClick={close}>取消</button><button className="btn primary" onClick={() => { store.set({ tls: { ...tls, mode: tls.formPath ? "custom" : "system", caPath: tls.formPath, loaded: tls.formPath ? 1 : 0, lastError: "" } }); store.addAudit("网关", "更新上游 TLS 证书", "成功"); toast("企业 CA 配置已保存"); close(); }}>保存并重载 TLS</button></>}>
          <label className="field"><span>CA 证书路径（PEM）</span><input value={tls.formPath} onChange={(e) => store.set({ tls: { ...tls, formPath: e.target.value } })} placeholder="留空使用系统根证书" /></label>
          <div className="notice">当前状态：{tls.mode === "custom" ? `企业 CA 已加载 · ${tls.loaded} 张` : "使用系统根证书"}。证书仅用于上游 TLS 校验，不会写入请求日志。</div>
        </V4Drawer>
      );
    }
    case "help":
      return <V4Drawer title="帮助" onClose={close}><div className="drawer-note">v4 采用页内聚合与页内平台筛选；如需边界说明请打开「边界说明 · 平台 / 配置 / 扩展」。</div></V4Drawer>;
    default:
      return null;
  }
}