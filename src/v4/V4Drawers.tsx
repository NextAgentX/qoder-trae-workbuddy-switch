import { useShallow } from "zustand/react/shallow";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import { traeVariantOf } from "@/pages/aggregate-accounts-page-helpers";
import {
  SOURCE_GROUP_ORDER, sourceGroupLabelKey, sourceKindOf, sourceLabel, type SourceKind,
} from "./features/gateway/gateway-source-model";
import { V4Drawer, Chip, KV } from "./ui";
import {
  PLATFORM_FILTERS,
  scopeLabelOf,
  useV4Store,
  type V4Dest,
  type V4PlatformKey,
} from "./store";
import type { V4Account } from "./useAccountsData";
import { formatCreditNumber } from "./accounts-credit";
import {
  AxesDrawer, DesignNotesDrawer, GroupNewDrawer, ManifestDrawer, MaskRuleAddDrawer,
  MwConfigDrawer, PluginDetailDrawer, ProfileLocalDrawer, SyncConfigDrawer,
} from "./V4ExtraDrawers";

import { AddAccountDrawer } from "./features/accounts/AddAccountDrawer";
import { WbProgramSection } from "./features/accounts/wb-program-switch";

const REAL_SCOPES = [
  "wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global",
  "doubao-cn", "loomy-cn", "raccoon-cn",
];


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
  const canCheck = (a: V4Account) => a.platform !== "external" && !a.needsRelogin && a.checkedIn !== true
    && !a.checkinDetail?.unsupported
    && !(a.platform === "qoder" && (a.checkinDetail?.active === false || a.checkinDetail?.status === "DISABLED"));
  const total = scopes.reduce((n, sc) => n + visible.filter((a) => a.scope === sc && canCheck(a)).length, 0);
  async function run() {
    if (!total) return;
    setBusy(true);
    const checked = new Set<string>();
    const errors: string[] = [];
    const demo = api.isDemoMode();
    for (const scope of scopes) {
      const list = visible.filter((a) => a.scope === scope && canCheck(a));
      if (!list.length) continue;
      if (demo) { list.forEach((a) => checked.add(a.ref)); continue; }
      try {
        if (scope.startsWith("wb-")) {
          for (const account of list) {
            const id = account.rawId ?? (account.ref.includes(":") ? account.ref.slice(account.ref.indexOf(":") + 1) : account.ref);
            try {
              const result = await api.checkin(id, scope.endsWith("global") ? "global" : "cn");
              if (result?.unsupported) errors.push(`${scope}: ${result.error ?? "未开放签到"}`);
              else if (result?.error) errors.push(`${scope}: ${result.error}`);
              else checked.add(account.ref);
            } catch (e) { errors.push(`${scope}: ${api.asError(e)}`); }
          }
        } else if (scope.startsWith("trae-")) {
          const variant = traeVariantOf(scope as never);
          // A1-10：按 traeCheckin 返回的 failed / totalOk 标记，不无条件把整组标记为成功。
          const report = await api.traeCheckin({ scope: "all", variant });
          await api.traeRefreshCredits(undefined, variant).catch(() => {});
          if (report && report.failed > 0) {
            errors.push(`${scope}: ${report.failed} 个账号签到失败${report.warnings?.length ? `（${report.warnings[0]}）` : ""}`);
            // 部分成功时不做前端乐观标记；签到状态由随后的 reload 回读真实结果。
          } else {
            list.forEach((a) => checked.add(a.ref));
          }
        } else if (scope.startsWith("qoder-")) {
          for (const account of list) {
            const uid = account.rawId ?? (account.ref.includes(":") ? account.ref.slice(account.ref.indexOf(":") + 1) : account.ref);
            try { await api.qoderCheckinClaim(scope as never, uid); checked.add(account.ref); } catch (e) { errors.push(`${scope}: ${api.asError(e)}`); }
          }
        }
      } catch (e) {
        errors.push(`${scope}: ${api.asError(e)}`);
      }
    }
    if (demo) {
      const prev = store.accountOverrides;
      const next = { ...prev };
      for (const scope of scopes) {
        const ids = [...new Set([...(next[scope]?.checkedIn ?? []), ...listChecked(checked, scope)])];
        next[scope] = { ...next[scope], checkedIn: ids };
      }
      store.set({ accountOverrides: next });
    }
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
      <div className="notice warn">这是跨作用域批量写操作：将按账号所属的 Agent / 区域分别提交，不会改变其他配置或当前账号。请确认以下影响范围（当前账号页筛选：<b>{PLATFORM_FILTERS[activePlatform].label}</b>）。</div>
      <div style={{ marginTop: 10 }}>
        {scopes.map((s) => {
          const list = visible.filter((a) => a.scope === s);
          const okCount = list.filter(canCheck).length;
          return <div className="kv" data-batch-scope={s} key={s}><span className="k"><Chip outline>{scopeLabelOf(s)}</Chip> <span className="mono tiny">{s}</span></span><span className="v">{okCount} / {list.length} 个账号可签到</span></div>;
        })}
      </div>
      <div className="notice" style={{ marginTop: 10 }}>
        {total
          ? <>冷却中、需重新登录的账号将跳过；外部 Agent 不参与批量签到；将对 <b>{total}</b> 个账号分别发起所属 Agent 的签到，积分以签到后返回为准，并分别写入对应作用域的审计。</>
          : "当前筛选范围内没有可签到的账号（外部 Agent 账号不支持批量签到）。"}
      </div>
    </V4Drawer>
  );
}

function listChecked(set: Set<string>, scope: string): string[] {
  return [...set].filter((ref) => ref.startsWith(`${scope}:`));
}

function KeyNewDrawer({ onClose }: { onClose: () => void }) {
  const t = useT();
  const store = useV4Store(useShallow((s) => ({ addAudit: s.addAudit, localKeys: s.localKeys, set: s.set })));
  const demo = api.isDemoMode();
  const [name, setName] = useState("");
  const [scope, setScope] = useState("");
  const [nsOptions, setNsOptions] = useState<string[]>([]);
  const [nsGrouped, setNsGrouped] = useState<Record<SourceKind, Array<{ id: string; labelKey?: string | null }>>>({
    platform: [], external: [], upstream: [], provider: [],
  });
  const [nsSel, setNsSel] = useState<string[]>([]);
  const [budget, setBudget] = useState("");
  const [conc, setConc] = useState("4");
  const [modelPatternsText, setModelPatternsText] = useState("");
  const [aliasesText, setAliasesText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [created, setCreated] = useState<{ name: string; token: string } | null>(null);

  useEffect(() => {
    if (demo) return;
    let cancelled = false;
    api.getUnifiedGatewayConfig().then((snap) => {
      if (cancelled) return;
      const avail = snap.allNamespaces.filter((ns) => (snap.namespaceAccounts[ns] ?? 0) > 0 || snap.config.namespaces.includes(ns));
      const availSet = new Set(avail);
      const grouped: Record<SourceKind, Array<{ id: string; labelKey?: string | null }>> = {
        platform: [], external: [], upstream: [], provider: [],
      };
      if (snap.sources?.length) {
        for (const source of snap.sources) {
          if (availSet.has(source.id)) grouped[sourceKindOf(source.id)].push({ id: source.id, labelKey: source.labelKey });
        }
      } else {
        for (const id of avail) grouped[sourceKindOf(id)].push({ id });
      }
      setNsOptions(avail);
      setNsGrouped(grouped);
      setNsSel(snap.config.namespaces.filter((ns) => avail.includes(ns)).slice(0, 1));
    }).catch((e) => { if (!cancelled) setError(api.asError(e)); });
    return () => { cancelled = true; };
  }, [demo]);

  function toggleNs(ns: string) {
    setNsSel((prev) => (prev.includes(ns) ? prev.filter((x) => x !== ns) : [...prev, ns]));
    setError("");
  }

  async function create() {
    const keyName = name.trim();
    if (!keyName) { setError("请填写 Key 名称"); toast("请填写 Key 名称"); return; }
    if (demo) {
      if (!scope) { setError("请选择授权作用域（Agent · 区域）"); toast("请选择授权作用域（Agent · 区域）"); return; }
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
      return;
    }
    if (!nsSel.length) { setError("请至少选择一个命名空间"); return; }
    setBusy(true);
    setError("");
    try {
      const modelPatterns = modelPatternsText.split("\n").map((line) => line.trim()).filter(Boolean);
      const aliases: Record<string, string> = {};
      for (const raw of aliasesText.split("\n")) {
        const line = raw.trim();
        if (!line) continue;
        const eq = line.indexOf("=");
        if (eq <= 0) throw new Error(`别名行格式应为 别名=目标：${line}`);
        aliases[line.slice(0, eq).trim()] = line.slice(eq + 1).trim();
      }
      const res = await api.createUnifiedApiKey(keyName, nsSel, null, null, null, null, [], modelPatterns, aliases);
      if (!res.ok) throw new Error(res.error ?? "创建失败");
      const token = res.key ?? res.record?.plaintext ?? "";
      store.addAudit("密钥", `新建统一网关 Key ${keyName}（${nsSel.join("、")}）`, "成功");
      window.dispatchEvent(new Event("v4-gateway-refresh"));
      if (token) void navigator.clipboard?.writeText(token).catch(() => {});
      toast(token ? `密钥已创建：${keyName}（已尝试复制到剪贴板）` : `密钥已创建：${keyName}`);
      if (token) setCreated({ name: keyName, token });
      else onClose();
    } catch (e) {
      const msg = api.asError(e);
      setError(msg);
      toast(`创建失败：${msg}`);
    } finally {
      setBusy(false);
    }
  }

  if (created) {
    return (
      <V4Drawer
        title="密钥已创建 · 请立即保存"
        onClose={onClose}
        data-role="key-new"
        footer={<button type="button" className="btn primary" data-act="close-drawer" onClick={onClose}>我已保存，完成</button>}
      >
        <div className="notice">完整 token 只在此刻显示，关闭后不再回显明文，请立即复制保存。</div>
        <div className="field"><span>Key 名称</span><div><b>{created.name}</b></div></div>
        <div className="field"><span>完整 Token</span><div className="pre" data-role="key-created-token">{created.token}</div></div>
        <button type="button" className="btn sm" data-act="copy-created-key" onClick={() => { void navigator.clipboard?.writeText(created.token).catch(() => {}); toast("已复制完整 Token"); }}>复制 Token</button>
      </V4Drawer>
    );
  }

  return (
    <V4Drawer
      title="新建密钥 · 统一网关命名空间授权"
      onClose={onClose}
      data-role="key-new"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button><button type="button" className="btn primary" data-write="" disabled={busy} data-act="save-key" data-testid="key-create-confirm" onClick={() => void create()}>{busy ? "创建中…" : "创建密钥"}</button></>}
    >
      <label className="field"><span>Key 名称</span><input id="key-name" placeholder="例如 laptop-claude" value={name} onChange={(e) => { setName(e.target.value); setError(""); }} /></label>
      <div className="field">
        <span>授权命名空间（可多选，必选）</span>
        {demo ? (
          <div className="tiny">演示模式：使用下方作用域选择</div>
        ) : nsOptions.length ? (
          <div data-role="key-ns-select">
            {SOURCE_GROUP_ORDER.map((kind) => {
              const list = nsGrouped[kind];
              if (list.length === 0) return null;
              return (
                <div key={kind} style={{ margin: "6px 0" }}>
                  <div className="tiny" style={{ marginBottom: 4 }}>{t(sourceGroupLabelKey(kind))} · {list.length}</div>
                  <div className="chips">
                    {list.map((entry) => {
                      const on = nsSel.includes(entry.id);
                      return (
                        <button type="button" key={entry.id} className={`chip ${on ? "ok" : "outline"}`} data-act={`key-ns|${entry.id}`} onClick={() => toggleNs(entry.id)}>{on ? "✓ " : ""}{sourceLabel(entry, t)}</button>
                      );
                    })}
                  </div>
                </div>
              );
            })}
          </div>
        ) : (
          <div className="tiny">正在读取可用命名空间…</div>
        )}
      </div>
      {demo ? (
        <label className="field"><span>授权作用域（演示）</span>
          <select id="key-scope" data-testid="key-scope" data-role="key-scope-select" value={scope} onChange={(e) => { setScope(e.target.value); setError(""); }}>
            <option value="">请选择 Agent · 区域…</option>
            {REAL_SCOPES.map((s) => <option key={s} value={s}>{scopeLabelOf(s)}（{s}）</option>)}
          </select>
        </label>
      ) : null}
      <label className="field"><span>模型授权模式 modelPatterns（可选，每行一条；支持 * 通配与 re:正则）</span><textarea id="key-model-patterns" rows={2} className="mono" placeholder={'prov-a/gpt-4o\nprov-b/re:^claude-.*\n*'} value={modelPatternsText} onChange={(e) => setModelPatternsText(e.target.value)} /></label>
      <label className="field"><span>模型别名 aliases（可选，每行 别名=目标）</span><textarea id="key-aliases" rows={2} className="mono" placeholder="fast=prov-a/gpt-4o" value={aliasesText} onChange={(e) => setAliasesText(e.target.value)} /></label>
      <label className="field"><span>月度预算（可选，仅记录展示）</span><input id="key-budget" placeholder="$20 / 月" value={budget} onChange={(e) => setBudget(e.target.value)} /></label>
      <label className="field"><span>最大并发（仅记录展示）</span><input id="key-conc" value={conc} inputMode="numeric" onChange={(e) => setConc(e.target.value)} /></label>
      <div className="notice">新 Key 只会授权所选命名空间；创建调用统一网关真实接口。创建后只在本次显示完整 token，请立即保存。</div>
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
    // A1-11：合法的 0 是有效排序值，不能被 `|| 50` 吞掉；仅 NaN / 非有限数回退默认。
    const orderNum = Number(order);
    const orderValue = Number.isFinite(orderNum) ? orderNum : 50;
    const next = existing
      ? store.rules.map((r) => (r.id === existing.id ? { ...r, name: name.trim(), order: orderValue, when: whenList, then: finalThen, draft: true, enabled: false, match: "草稿 · 需仿真 + fixture 后应用" } : r))
      : [...store.rules, { id: rid, order: orderValue, name: name.trim(), draft: true, enabled: false, when: whenList, then: finalThen, match: "草稿 · 需仿真 + fixture 后应用" }];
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
    case "add-account": return <AddAccountDrawer onClose={close} onChanged={reload} initial={drawer.payload} />;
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
              <KV k="Agent · 区域">{scopeLabelOf(account.scope)}</KV>
              <KV k="状态"><Chip tone={account.tone}>{account.state}</Chip>{account.needsRelogin ? <Chip tone="bad">需重新登录</Chip> : null}{account.cooling ? <Chip tone="warn">冷却中</Chip> : null}</KV>
              <KV k="可用额度">{account.credits}</KV>
              <KV k="当前账号">{account.external ? "外部 Agent 无当前账号概念" : account.current ? "该 Agent 当前账号" : "非当前"}</KV>
              {account.groupName ? <KV k="分组 / 企业">{account.groupName}</KV> : null}
              {!account.external ? (
                <KV k="今日签到">{account.checkedIn === true ? "已签到" : account.checkedIn === false ? "未签到" : account.checkinDetail?.unsupported || (account.platform === "qoder" && account.checkinDetail?.active === false) ? "未开放" : "—"}
                  {account.checkinDetail?.todayCredit != null ? <span className="tiny"> · 今日 +{account.checkinDetail.todayCredit}</span> : null}
                  {account.checkinDetail?.streakDays != null ? <span className="tiny"> · 连续 {account.checkinDetail.streakDays} 天</span> : null}
                </KV>
              ) : null}
              {account.expiring ? <KV k="临期积分">{formatCreditNumber(account.expiringCredits ?? 0)}{account.expiringAt ? ` · ${new Date(account.expiringAt).toLocaleDateString("zh-CN", { month: "2-digit", day: "2-digit" })} 到期` : ""}</KV> : null}
              {account.programLabel || account.programId ? <KV k="Qoder 程序位">{account.programLabel ?? account.programId}{account.programId ? <span className="mono tiny"> · {account.programId}</span> : null}</KV> : null}
              {account.todayTokens ? (
                <KV k="今日 Token">
                  <span className="mono">
                    {formatCreditNumber(
                      account.todayTokens.gatewayIn + account.todayTokens.gatewayOut
                      + account.todayTokens.clientIn + account.todayTokens.clientOut,
                    )}
                  </span>
                  <span className="tiny"> · 网关 {formatCreditNumber(account.todayTokens.gatewayIn + account.todayTokens.gatewayOut)} · 客户端 {formatCreditNumber(account.todayTokens.clientIn + account.todayTokens.clientOut)}（两侧独立记录）</span>
                </KV>
              ) : null}
              {account.creditUpdatedAt ? <KV k="积分更新时间">{new Date(account.creditUpdatedAt).toLocaleString("zh-CN")}</KV> : null}
              <KV k="说明">{account.note || account.subtitle || "—"}</KV>
              {account.risk ? <KV k="风险提示">{account.risk === "高" ? "凭据失效 / 需重新登录" : account.risk === "中" ? "冷却或临期，需关注" : "低"}</KV> : null}
              {/* 旧版详情抽屉的「切换到此账号」程序位（WB / IDE / CLI / VSC / JB）——仅 WorkBuddy 账号。 */}
              {account.platform === "workbuddy" && !account.external ? (
                <WbProgramSection account={account} onSwitched={() => { void reload?.(); }} />
              ) : null}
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
              <KV k="Agent / 区域"><Chip outline>{scopeLabelOf(log.scope)}</Chip></KV>
              <KV k="模型" mono>{log.model}</KV>
              <KV k="账号">{log.account}</KV>
              <KV k="命中规则">{log.rule}</KV>
              <KV k="结果">{log.result} · {log.latency}</KV>
              <KV k="隐私遮罩">{log.masked} 处</KV>
              <div className="drawer-note">该请求的授权作用域是 {scopeLabelOf(log.scope)}。Agent / 区域在请求进入时即固定，路由与换号不会跨作用域。</div>
            </>
          ) : <div className="notice">未找到请求记录。</div>}
        </V4Drawer>
      );
    }
    case "plugin-detail": return <PluginDetailDrawer id={drawer.payload} onClose={close} />;
    case "open-manifest": return <ManifestDrawer onClose={close} />;
    case "mask-rule-add": return <MaskRuleAddDrawer onClose={close} />;
    case "sync-config": return <SyncConfigDrawer onClose={close} />;
    case "mw-config": return <MwConfigDrawer id={drawer.payload} onClose={close} />;
    case "group-new": return <GroupNewDrawer onClose={close} />;
    case "profile-local": return <ProfileLocalDrawer onClose={close} />;
    case "impact": {
      const parts = String(drawer.payload ?? "").split("|");
      const [sessionId, scope, title] = parts;
      const scopeAccounts = accounts.filter((a) => a.scope === scope);
      const current = scopeAccounts.find((a) => a.current) ?? scopeAccounts[0];
      return (
        <V4Drawer title="会话关联" onClose={close} data-role="impact-drawer">
          {sessionId ? (
            <>
              <KV k="会话">{title || "未命名会话"}</KV>
              <KV k="会话 ID" mono>{sessionId}</KV>
              <KV k="Agent · 区域">{scope ? scopeLabelOf(scope) : "—"}</KV>
              <KV k="该作用域当前账号">{current ? current.name : "未返回当前账号"}</KV>
              <KV k="作用域账号数">{scopeAccounts.length}</KV>
              <div className="drawer-note">这里只展示会话在当前作用域内的账号归属与索引信息；会话索引不含缓存命中 / 轮次字段，因此不预测换号对缓存的影响，也不会修改账号凭据。</div>
            </>
          ) : (
            <div className="notice">未找到会话信息。</div>
          )}
        </V4Drawer>
      );
    }
    case "tls": {
      const tls = store.tls;
      // A1-02：真实模式没有企业 CA 写入后端命令，不得写 store.tls / 提示「已保存」；仅演示模式保留假保存交互。
      const tlsReal = !api.isDemoMode();
      return (
        <V4Drawer title="配置企业 CA（上游 TLS）" onClose={close} data-role="tls-drawer"
          footer={<><button className="btn" onClick={close}>取消</button><button className="btn primary" data-write="" onClick={() => {
            if (tlsReal) {
              toast.info("真实模式暂未接入企业 CA 写入（无对应后端命令）；当前仅演示模式可预览");
              return;
            }
            store.set({ tls: { ...tls, mode: tls.formPath ? "custom" : "system", caPath: tls.formPath, loaded: tls.formPath ? 1 : 0, lastError: "" } }); store.addAudit("网关", "更新上游 TLS 证书", "成功"); toast("企业 CA 配置已保存"); close();
          }}>保存并重载 TLS</button></>}>
          {tlsReal ? <div className="notice" role="status">真实模式暂未接入企业 CA 写入（无对应后端命令）；当前仅演示模式可预览该抽屉交互，不会修改本机 TLS 配置。</div> : null}
          <label className="field"><span>CA 证书路径（PEM）</span><input value={tls.formPath} disabled={tlsReal} onChange={(e) => store.set({ tls: { ...tls, formPath: e.target.value } })} placeholder="留空使用系统根证书" /></label>
          <div className="notice">当前状态：{tls.mode === "custom" ? `企业 CA 已加载 · ${tls.loaded} 张` : "使用系统根证书"}。证书仅用于上游 TLS 校验，不会写入请求日志。</div>
        </V4Drawer>
      );
    }
    case "help":
      return <V4Drawer title="帮助" onClose={close}><div className="drawer-note">v4 采用页内聚合与页内 Agent 筛选；如需边界说明请打开「边界说明 · Agent / 配置 / 扩展」。</div></V4Drawer>;
    default:
      return null;
  }
}
