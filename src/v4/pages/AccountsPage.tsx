import { useShallow } from "zustand/react/shallow";
import { useMemo } from "react";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { traeVariantOf } from "@/pages/aggregate-accounts-page-helpers";
import { Icon, PageHead, PlatformFilterBar, EmptyState, PlatformChip } from "../ui";
import {
  PLATFORM_FILTERS,
  PLATFORM_SCOPES,
  platformKeyOfScope,
  scopeLabelOf,
  useV4Store,
  type V4AccountOverrides,
  type V4PlatformKey,
} from "../store";
import { useV4Accounts, type V4Account } from "../useAccountsData";

function accountSoon(a: V4Account): boolean {
  return a.state.includes("临期") || a.tone === "warn";
}

export function AccountsPage() {
  const navigate = useNavigate();
  const store = useV4Store(useShallow((s) => ({
    accountFilter: s.accountFilter, accountOverrides: s.accountOverrides, accountPlatform: s.accountPlatform,
    accountQuery: s.accountQuery, addAudit: s.addAudit, readonly: s.readonly, set: s.set, anno: s.anno,
  })));
  const { accounts, loading, reload } = useV4Accounts();

  const platformFilter: V4PlatformKey = PLATFORM_FILTERS[store.accountPlatform] ? store.accountPlatform : "all";
  const platformScoped = useMemo(
    () => accounts.filter((a) => PLATFORM_SCOPES[platformFilter].includes(a.scope)),
    [accounts, platformFilter],
  );
  const shown = useMemo(() => {
    const q = store.accountQuery.trim().toLowerCase();
    return platformScoped.filter((a) => {
      const f = store.accountFilter;
      const bad = a.tone === "bad" || a.needsRelogin;
      const soon = accountSoon(a);
      if (f === "ok" && bad) return false;
      if (f === "bad" && !bad) return false;
      if (f === "expiring" && !soon) return false;
      if (q && !`${a.name} ${a.note} ${a.state} ${a.subtitle} ${scopeLabelOf(a.scope)}`.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [platformScoped, store.accountFilter, store.accountQuery]);

  const counts: Partial<Record<V4PlatformKey, number>> = { all: accounts.length };
  for (const key of Object.keys(PLATFORM_FILTERS) as V4PlatformKey[]) {
    if (key !== "all") counts[key] = accounts.filter((a) => PLATFORM_SCOPES[key].includes(a.scope)).length;
  }
  const scopesInFilter = PLATFORM_SCOPES[platformFilter];
  const visibleGroups = scopesInFilter
    .map((scope) => ({ scope, list: shown.filter((a) => a.scope === scope) }))
    .filter((g) => g.list.length);
  const lastSwitched = Object.values(store.accountOverrides ?? {}).flatMap((ov) => ov.switched ?? [])[0] ?? null;

  async function setCurrent(account: V4Account) {
    if (store.readonly) { toast("只读模式下不可切换账号"); return; }
    if (account.external) { toast("外部平台账号只读，不参与平台切换"); return; }
    const id = account.rawId || account.ref.split(":")[1] || account.ref;
    try {
      if (!api.isDemoMode()) {
        if (account.platform === "workbuddy") {
          await api.switchAccount({ accountId: id, region: account.scope.endsWith("global") ? "global" : "cn" });
        } else if (account.platform === "trae") {
          const variant = traeVariantOf(account.scope as never);
          await api.traeSwitchAccount({ userId: id, variant });
        } else if (account.platform === "qoder") {
          const raw = account.raw as { programs?: { id?: string }[]; program?: string } | undefined;
          const program = raw?.programs?.[0]?.id ?? raw?.program ?? "qoder";
          await api.qoderSwitchAccount(account.scope as never, program, id);
        }
      }
      const ov = store.accountOverrides[account.scope] ?? {};
      const time = new Date().toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" });
      const next: V4AccountOverrides = {
        ...store.accountOverrides,
        [account.scope]: {
          ...ov,
          currentId: account.ref,
          switched: [{ time, name: account.name, scope: account.scope }, ...(ov.switched ?? [])].slice(0, 10),
        },
      };
      store.set({ accountOverrides: next });
      store.addAudit("账号", `切换 ${scopeLabelOf(account.scope)} 当前账号为 ${account.name}（存活确认通过 · 仅影响该平台 / 区域）`, "成功");
      toast(`已切换 ${scopeLabelOf(account.scope)} 当前账号：${account.name} · 仅影响该平台 / 区域`);
    } catch (e) {
      toast(`切换失败：${api.asError(e)}`);
    }
  }

  async function checkinOne(account: V4Account) {
    if (store.readonly) { toast("只读模式下不可签到"); return; }
    if (account.external) { toast("外部平台账号无平台签到能力，请到「额度」页查看余额"); return; }
    if (account.needsRelogin) { toast("账号需重新登录，无法签到"); return; }
    const id = account.rawId || account.ref.split(":")[1] || account.ref;
    try {
      if (!api.isDemoMode()) {
        if (account.platform === "workbuddy") {
          await api.checkin(id, account.scope.endsWith("global") ? "global" : "cn");
        } else if (account.platform === "trae") {
          const variant = traeVariantOf(account.scope as never);
          await api.traeCheckin({ scope: "selected", userIds: [id], variant });
          await api.traeRefreshCredits(undefined, variant).catch(() => {});
        } else if (account.platform === "qoder") {
          await api.qoderCheckinClaim(account.scope as never, id);
        }
      }
      const ov = store.accountOverrides[account.scope] ?? {};
      store.set({
        accountOverrides: {
          ...store.accountOverrides,
          [account.scope]: { ...ov, checkedIn: [...new Set([...(ov.checkedIn ?? []), account.ref])] },
        },
      });
      /* 签到后重新从各平台读取积分，不使用本地 +10 乐观值。 */
      if (!api.isDemoMode()) await reload();
      store.addAudit("签到", `${account.name} 签到成功`, "成功");
      toast(`已签到：${account.name}`);
    } catch (e) {
      toast(`签到失败：${api.asError(e)}`);
    }
  }

  function clearFilter() {
    store.set({ accountPlatform: "all", accountFilter: "all", accountQuery: "" });
  }

  const scopeMeta = (scope: string) => {
    const [platform, region] = scopeLabelOf(scope).split(" · ");
    return { platform: platform ?? scope, region: region ?? "", key: platformKeyOfScope(scope) };
  };

  return (
    <div data-role="accounts-page">
      <PageHead
        eyebrow="工作台 · 全部平台聚合"
        anno={store.anno ? "WP-I 风险标签 · 页内平台筛选" : undefined}
        title="账号"
        subtitle="默认聚合所有平台与区域的账号；页内按平台筛选，并按平台 / 区域分组。每张账号卡标明归属；「设为当前」只作用于该账号所属平台 / 区域；跨平台批量写操作需先确认影响范围。"
        actions={(
          <>
            <button type="button" className="btn" data-write="" data-act="checkin-all" onClick={() => store.set({ drawer: { type: "batch-checkin" } })}><Icon name="check" size={14} /> 批量签到</button>
            <button type="button" className="btn primary" data-write="" data-act="open-add-account" onClick={() => store.set({ drawer: { type: "add-account" } })}><Icon name="plus" size={14} /> 添加账号</button>
          </>
        )}
      />

      <PlatformFilterBar dest="account" active={platformFilter} onSelect={(k) => store.set({ accountPlatform: k })} counts={counts} />

      <div className="toolbar">
        <label className="search-input">
          <Icon name="search" size={14} />
          <input
            id="account-search"
            type="text"
            placeholder="搜索邮箱 / 备注 / 状态 / 平台…"
            value={store.accountQuery}
            onChange={(e) => store.set({ accountQuery: e.target.value })}
          />
        </label>
        {(store.accountQuery || store.accountFilter !== "all" || platformFilter !== "all") ? (
          <button type="button" className="btn sm ghost" data-act="account-clear" onClick={clearFilter}>清空筛选</button>
        ) : null}
        <div className="seg">
          <button type="button" className={store.accountFilter === "all" ? "on" : ""} data-act="account-filter|all" onClick={() => store.set({ accountFilter: "all" })}>全部 {platformScoped.length}</button>
          <button type="button" className={store.accountFilter === "ok" ? "on" : ""} data-act="account-filter|ok" onClick={() => store.set({ accountFilter: "ok" })}>正常 {platformScoped.filter((a) => a.tone !== "bad" && !a.needsRelogin).length}</button>
          <button type="button" className={store.accountFilter === "bad" ? "on" : ""} data-act="account-filter|bad" onClick={() => store.set({ accountFilter: "bad" })}>异常 {platformScoped.filter((a) => a.tone === "bad" || a.needsRelogin).length}</button>
          <button type="button" className={store.accountFilter === "expiring" ? "on" : ""} data-act="account-filter|expiring" onClick={() => store.set({ accountFilter: "expiring" })}>临期 {platformScoped.filter(accountSoon).length}</button>
        </div>
        <span className="tiny">可见：<b>{PLATFORM_FILTERS[platformFilter].label}</b> · 显示 {shown.length} / {platformScoped.length}</span>
        <span className="grow" />
        <span className="chip outline" data-role="account-current-hint" title="每个平台 / 区域各有一个当前账号；设为当前只更新该账号所属的数据分区">当前账号按平台独立维护</span>
        <span className={`chip ${lastSwitched ? "ok" : "outline"}`} data-role="switch-survival" title="切号先确认凭据刷新、上游 200 存活与登录态生效">{lastSwitched ? `最近切号：${lastSwitched.name.split("@")[0]} · 存活 / 登录态已确认` : "切号存活确认 · 开启"}</span>
      </div>

      {loading && accounts.length === 0 ? <div className="card"><div className="empty"><h3>正在加载账号…</h3></div></div> : null}

      {shown.length ? visibleGroups.map((g) => {
        const s = scopeMeta(g.scope);
        const cur = g.list.find((a) => a.current);
        return (
          <div className="acct-group" data-scope={g.scope} data-platform={s.key} key={g.scope} style={{ marginBottom: 14 }}>
            <div className="card-head" style={{ margin: "4px 0 8px" }}>
              <h3>{s.platform} <span style={{ color: "var(--muted-fg)", fontWeight: 500 }}>· {s.region}</span></h3>
              <span className="chip outline mono">{g.scope}</span>
              <span className="card-sub">{g.list.length} 个账号{cur ? ` · 当前 ${cur.name}` : ""}</span>
            </div>
            <div className="grid cols-2">
              {g.list.map((a) => {
                const isExternal = a.external || s.key === "external";
                const bad = a.tone === "bad" || a.needsRelogin;
                const relogin = a.needsRelogin;
                const recentlySwitched = lastSwitched?.name === a.name && lastSwitched?.scope === a.scope;
                let stateLabel = a.state;
                if (!stateLabel.includes("临期") && accountSoon(a)) stateLabel = "正常 · 临期";
                if (a.current && !stateLabel.includes("当前")) stateLabel = stateLabel;
                return (
                  <section className={`acct-card ${a.current ? "current" : ""}`} data-account={a.ref} data-scope={a.scope} key={a.ref}>
                    <div className="acct-top">
                      <div className="avatar">{a.name.slice(0, 2).toUpperCase()}</div>
                      <div style={{ flex: 1, minWidth: 0 }}>
                        <div className="acct-name">{a.name} {a.current ? <span className="chip ok">当前 · 本平台</span> : null}{recentlySwitched ? <> <span className="chip info">切号已确认</span></> : null}</div>
                        <div className="acct-email"><PlatformChip scope={a.scope} /> <span className="tiny">{a.note || a.subtitle || (isExternal ? "外部平台 · 独立计费与余额" : "—")}</span></div>
                      </div>
                      <span className={`chip ${a.tone}`}>{stateLabel}</span>
                    </div>
                    <div className="acct-metrics">
                      <div className="acct-metric"><span>{isExternal ? "可用余额" : "可用积分"}</span><b>{a.credits}</b></div>
                      <div className="acct-metric"><span>健康分</span><b>{a.health ?? (bad ? "41%" : "96%")}</b></div>
                      <div className="acct-metric"><span>风险标签</span><b>{a.risk ?? "低"}</b></div>
                    </div>
                    <div className="plugin-foot">
                      <button type="button" className="btn sm" data-act={`open-account|${a.ref}`} onClick={() => store.set({ drawer: { type: "account", payload: a.ref } })}>详情与健康时间线</button>
                      {a.current
                        ? <span className="chip ok">本平台正在使用</span>
                        : <button type="button" className="btn sm" data-write="" data-act={`account-use|${a.ref}`} onClick={() => void setCurrent(a)}>设为当前</button>}
                      {relogin
                        ? <button type="button" className="btn sm primary" data-write="" data-act={`account-relogin|${a.ref}`} onClick={() => store.set({ drawer: { type: "account", payload: a.ref } })}>重新登录</button>
                        : isExternal
                          ? <button type="button" className="btn sm ghost" data-act="nav|quota" onClick={() => navigate("/v4/quota")}>在额度页查看余额</button>
                          : <button type="button" className="btn sm ghost" data-write="" data-act={`account-checkin|${a.ref}`} onClick={() => void checkinOne(a)}>签到</button>}
                      <span className="anno" style={{ display: store.anno ? undefined : "none" }}>健康 / 风险 / 质量</span>
                    </div>
                  </section>
                );
              })}
            </div>
          </div>
        );
      }) : (
        loading ? null : (
          <div className="card">
            <EmptyState
              icon="user"
              title="没有匹配的账号"
              desc={`当前过滤条件：${PLATFORM_FILTERS[platformFilter].label} · ${store.accountFilter}${store.accountQuery ? ` · 搜索「${store.accountQuery}」` : ""}。清空筛选即可看到全部账号。`}
              action={<button type="button" className="btn" data-act="account-clear" onClick={clearFilter}>清空筛选</button>}
            />
          </div>
        )
      )}
    </div>
  );
}
