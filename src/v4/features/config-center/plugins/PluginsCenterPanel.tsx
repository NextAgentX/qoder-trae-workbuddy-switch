/**
 * 插件中心 —— 移植 cc-switch `PluginsPage`。
 *
 * 按客户端切换（Claude Code / Codex / Grok Build / MiniMax Code / OpenClaw / Pi / Antigravity），
 * 每个客户端三个子页签：已安装（启停 / 更新 / 卸载）、发现（可安装目录）、市场（Claude Code /
 * Codex / Grok Build 支持增删刷新，其余客户端只读展示说明）。
 * 全部经对应 CLI（`claude` / `codex` / `grok` / `mcode` / `openclaw` / `pi` / `agy`）真实执行；
 * CLI 不在 PATH 时给出提示。
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import {
  agentPluginsAddMarketplace,
  agentPluginsCatalog,
  agentPluginsInstall,
  agentPluginsList,
  agentPluginsRefreshMarketplaces,
  agentPluginsRemoveMarketplace,
  agentPluginsSetEnabled,
  agentPluginsUninstall,
  agentPluginsUpdate,
  type PluginActionOutcome,
  type PluginAppKey,
  type PluginCatalog,
  type PluginEntry,
  type PluginListing,
} from "@/lib/api/center";
import { Chip, EmptyState, Icon, SectionCard, SegTabs } from "../../../ui";
import { Switch } from "../shared";
import { describePluginError } from "./pluginErrors";

const PLUGIN_APPS: { id: PluginAppKey; label: string; cli: string }[] = [
  { id: "claude", label: "Claude Code", cli: "claude" },
  { id: "codex", label: "Codex", cli: "codex" },
  { id: "grokbuild", label: "Grok Build", cli: "grok" },
  { id: "mcode", label: "MiniMax Code", cli: "mcode" },
  { id: "openclaw", label: "OpenClaw", cli: "openclaw" },
  { id: "pi", label: "Pi", cli: "pi" },
  { id: "agy", label: "Antigravity", cli: "agy" },
];

type PluginTab = "installed" | "discover" | "market";

export function PluginsCenterPanel() {
  const [app, setApp] = useState<PluginAppKey>("claude");
  const [tab, setTab] = useState<PluginTab>("installed");
  const [listing, setListing] = useState<PluginListing | null>(null);
  const [catalog, setCatalog] = useState<PluginCatalog | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [marketInput, setMarketInput] = useState("");
  const loadSeq = useRef(0);

  const load = useCallback(async (target: PluginAppKey, quiet = false) => {
    const seq = ++loadSeq.current;
    if (!quiet) setLoading(true);
    try {
      const [nextListing, nextCatalog] = await Promise.all([
        agentPluginsList(target),
        agentPluginsCatalog(target).catch((): PluginCatalog => ({ entries: [] })),
      ]);
      if (seq !== loadSeq.current) return;
      setListing(nextListing);
      setCatalog(nextCatalog);
      setError(null);
    } catch (e) {
      if (seq !== loadSeq.current) return;
      setListing(null);
      setCatalog(null);
      setError(asError(e));
    } finally {
      if (seq === loadSeq.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    setTab("installed");
    void load(app);
  }, [app, load]);

  const appMeta = PLUGIN_APPS.find((item) => item.id === app) ?? PLUGIN_APPS[0];
  const installed = listing?.installed ?? [];
  const marketplaces = listing?.marketplaces ?? [];
  const cliAvailable = listing?.cliAvailable ?? false;

  const catalogEntries = (catalog?.entries ?? []).filter((entry) => !entry.installed);

  async function runAction(
    key: string,
    action: () => Promise<PluginActionOutcome>,
    fallback: string,
    installId?: string,
  ) {
    setBusy(key);
    try {
      const outcome = await action();
      if (outcome.needsConfiguration) {
        toast(`${outcome.message ?? fallback}，但还需要在插件配置里启用或完成配置`);
      } else if (outcome.changed) toast(outcome.message ?? fallback);
      else toast(outcome.message ?? "操作未完成：CLI 返回了未变更结果");
      await load(app, true);
    } catch (e) {
      toast(`操作失败：${describePluginError(asError(e), appMeta, installId)}`);
    } finally {
      setBusy(null);
    }
  }

  function handleToggle(entry: PluginEntry, enabled: boolean) {
    void runAction(
      `toggle:${entry.id}`,
      () => agentPluginsSetEnabled(app, entry.id, enabled),
      enabled ? `已启用 ${entry.name}` : `已停用 ${entry.name}`,
    );
  }

  function handleUpdate(entry: PluginEntry) {
    void runAction(`update:${entry.id}`, () => agentPluginsUpdate(app, entry.id), `已更新 ${entry.name}`);
  }

  function handleUninstall(entry: PluginEntry) {
    if (!window.confirm(`确认卸载插件「${entry.name}」？`)) return;
    void runAction(`uninstall:${entry.id}`, () => agentPluginsUninstall(app, entry.id), `已卸载 ${entry.name}`);
  }

  function handleInstall(entry: PluginEntry) {
    void runAction(
      `install:${entry.id}`,
      () => agentPluginsInstall(app, entry.id),
      `已安装 ${entry.name}`,
      entry.id,
    );
  }

  function handleAddMarketplace() {
    const source = marketInput.trim();
    if (!source) {
      toast("请填写市场来源，例如 owner/repo 或 Git 仓库地址");
      return;
    }
    setBusy("market:add");
    agentPluginsAddMarketplace(app, source)
      .then(async (outcome) => {
        if (outcome.changed) {
          toast(outcome.message ?? "市场已添加");
          setMarketInput("");
        } else {
          toast(outcome.message ?? "市场未能添加");
        }
        await load(app, true);
      })
      .catch((e) => toast(`添加市场失败：${describePluginError(asError(e), appMeta)}`))
      .finally(() => setBusy(null));
  }

  function handleRemoveMarketplace(name: string) {
    if (!window.confirm(`确认移除插件市场「${name}」？`)) return;
    void runAction(`market:remove:${name}`, () => agentPluginsRemoveMarketplace(app, name), `已移除市场 ${name}`);
  }

  function handleRefreshMarketplaces() {
    void runAction("market:refresh", () => agentPluginsRefreshMarketplaces(app), "市场已刷新");
  }

  const tabs = [
    { id: "installed", label: "已安装", badge: installed.length },
    { id: "discover", label: "发现", badge: catalogEntries.length },
    { id: "market", label: "市场", badge: marketplaces.length },
  ];

  return (
    <div className="stack" data-role="plugins-center-panel">
      <SectionCard
        title="插件"
        subtitle="按客户端管理 Agent 插件：已安装、可安装目录与插件市场"
        actions={
          <button type="button" className="btn sm" data-write="" disabled={loading || busy !== null} onClick={() => void load(app)}>
            <Icon name="refresh" size={13} /> {loading ? "读取中…" : "刷新"}
          </button>
        }
      >
        <SegTabs
          tabs={PLUGIN_APPS.map((item) => ({ id: item.id, label: item.label }))}
          active={app}
          onSelect={(id) => setApp(id as PluginAppKey)}
          dataRole="plugins-app-tabs"
          actPrefix="plugins-app"
        />

        {error ? (
          <div className="notice bad" data-role="plugins-load-error">
            <b>读取 {appMeta.label} 插件信息失败</b>
            <div className="tiny" style={{ marginTop: 4 }}>{describePluginError(error, appMeta)}</div>
            <button type="button" className="btn sm" style={{ marginTop: 8 }} onClick={() => void load(app)}>重试</button>
          </div>
        ) : null}

        {loading && !listing && !error ? (
          <div className="tiny" style={{ padding: "18px 4px" }}>正在通过 `{appMeta.cli}` 读取插件信息…</div>
        ) : null}

        {listing && !cliAvailable ? (
          <div className="notice warn" data-role="plugins-cli-missing" style={{ marginBottom: 10 }}>
            <b>未检测到 `{appMeta.cli}` 命令</b>
            <div className="tiny" style={{ marginTop: 4 }}>
              {listing.error
                ? describePluginError(listing.error, appMeta)
                : `请先安装 ${appMeta.label} CLI 并确保它在 PATH 中可用，然后点右上角「刷新」。`}
            </div>
          </div>
        ) : null}

        {listing ? (
          <>
            <div className="tiny" style={{ marginBottom: 8 }}>
              客户端：<b style={{ color: "var(--foreground)" }}>{listing.label}</b>
              {listing.cliAvailable ? " · CLI 可用" : " · CLI 不可用"}
              {listing.supportsMarketplace ? " · 支持插件市场" : " · 不支持插件市场"}
              {listing.supportsUpdate ? " · 支持更新" : " · 不支持更新"}
            </div>

            <SegTabs
              tabs={tabs}
              active={tab}
              onSelect={(id) => setTab(id as PluginTab)}
              dataRole="plugins-tabs"
              actPrefix="plugins-tab"
            />

            {tab === "installed" ? (
              <div className="stack" data-role="plugins-installed-tab">
                {installed.length === 0 ? (
                  <EmptyState
                    icon="plug"
                    title={cliAvailable ? "还没有安装任何插件" : "无法读取已安装插件"}
                    desc={
                      cliAvailable
                        ? "到「发现」页安装目录里的插件，或在「市场」页添加插件市场。"
                        : `安装 ${appMeta.label} CLI 并加入 PATH 后刷新即可管理插件。`
                    }
                  />
                ) : (
                  installed.map((entry) => (
                    <div key={entry.id} className="inbox-item">
                      <div className="inbox-main">
                        <div className="inbox-title">
                          {entry.name}
                          {entry.version ? <Chip outline>v{entry.version}</Chip> : null}
                          {entry.marketplace ? <Chip outline>{entry.marketplace}</Chip> : null}
                          {entry.enabled ? null : <Chip>已停用</Chip>}
                          {entry.updateAvailable ? <Chip warn>可更新</Chip> : null}
                        </div>
                        <div className="mw-id">{entry.id}</div>
                        {entry.description ? <div className="inbox-desc">{entry.description}</div> : null}
                        {entry.author ? <div className="tiny" style={{ marginTop: 2 }}>作者：{entry.author}</div> : null}
                      </div>
                      <div className="inbox-act" style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                        <Switch
                          on={entry.enabled}
                          label={`${entry.enabled ? "停用" : "启用"} ${entry.name}`}
                          disabled={!cliAvailable || busy === `toggle:${entry.id}`}
                          onChange={() => handleToggle(entry, !entry.enabled)}
                        />
                        {listing.supportsUpdate ? (
                          <button
                            type="button"
                            className="btn sm"
                            data-write=""
                            disabled={!cliAvailable || busy !== null}
                            onClick={() => handleUpdate(entry)}
                          >
                            {busy === `update:${entry.id}` ? "更新中…" : "更新"}
                          </button>
                        ) : null}
                        {entry.removable ? (
                          <button
                            type="button"
                            className="btn sm ghost"
                            title="卸载"
                            aria-label={`卸载 ${entry.name}`}
                            data-write=""
                            disabled={!cliAvailable || busy !== null}
                            onClick={() => handleUninstall(entry)}
                          >
                            <Icon name="trash" size={13} />
                          </button>
                        ) : null}
                      </div>
                    </div>
                  ))
                )}
              </div>
            ) : null}

            {tab === "discover" ? (
              <div className="stack" data-role="plugins-discover-tab">
                {!cliAvailable ? (
                  <EmptyState icon="plug" title="CLI 不可用" desc={`安装 ${appMeta.label} CLI 后即可查看可安装的插件目录。`} />
                ) : catalogEntries.length === 0 ? (
                  <EmptyState
                    icon="sparkles"
                    title="没有发现可安装的插件"
                    desc="目录来自已配置的插件市场；先到「市场」页添加市场并刷新。"
                  />
                ) : (
                  catalogEntries.map((entry) => (
                    <div key={entry.id} className="inbox-item">
                      <div className="inbox-main">
                        <div className="inbox-title">
                          {entry.name}
                          {entry.version ? <Chip outline>v{entry.version}</Chip> : null}
                          {entry.marketplace ? <Chip outline>{entry.marketplace}</Chip> : null}
                          {entry.installed ? <Chip ok>已安装</Chip> : null}
                        </div>
                        <div className="mw-id">{entry.id}</div>
                        {entry.description ? <div className="inbox-desc">{entry.description}</div> : null}
                        {entry.author ? <div className="tiny" style={{ marginTop: 2 }}>作者：{entry.author}</div> : null}
                      </div>
                      <div className="inbox-act">
                        {entry.installed ? (
                          <Chip ok>已安装</Chip>
                        ) : (
                          <button
                            type="button"
                            className="btn sm"
                            data-write=""
                            disabled={!cliAvailable || busy !== null}
                            onClick={() => handleInstall(entry)}
                          >
                            {busy === `install:${entry.id}` ? "安装中…" : "安装"}
                          </button>
                        )}
                      </div>
                    </div>
                  ))
                )}
              </div>
            ) : null}

            {tab === "market" ? (
              <div className="stack" data-role="plugins-market-tab">
                {!listing.supportsMarketplace ? (
                  <div className="notice">
                    <b>{listing.label} 不支持插件市场管理</b>
                    <div className="tiny" style={{ marginTop: 4 }}>
                      该客户端只支持列出 / 启停已安装插件；请用其自身 CLI 添加插件来源。
                    </div>
                  </div>
                ) : (
                  <>
                    <div className="toolbar" style={{ marginBottom: 0 }}>
                      <div className="search-input" style={{ width: 320 }}>
                        <Icon name="route" size={13} />
                        <input
                          value={marketInput}
                          placeholder="市场来源：owner/repo 或 Git 仓库地址"
                          aria-label="插件市场来源"
                          onChange={(e) => setMarketInput(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") handleAddMarketplace();
                          }}
                        />
                      </div>
                      <button type="button" className="btn sm" data-write="" disabled={!cliAvailable || busy !== null} onClick={handleAddMarketplace}>
                        <Icon name="plus" size={13} /> 添加市场
                      </button>
                      <span className="grow" />
                      <button type="button" className="btn sm" data-write="" disabled={!cliAvailable || busy !== null} onClick={handleRefreshMarketplaces}>
                        <Icon name="refresh" size={13} /> {busy === "market:refresh" ? "刷新中…" : "刷新市场"}
                      </button>
                    </div>
                    {marketplaces.length === 0 ? (
                      <EmptyState icon="globe" title="还没有配置插件市场" desc="添加一个市场来源后，可到「发现」页安装其中的插件。" />
                    ) : (
                      marketplaces.map((market) => (
                        <div key={market.name} className="inbox-item">
                          <div className="inbox-main">
                            <div className="inbox-title">
                              {market.name}
                              {market.source ? <Chip outline>{market.source}</Chip> : null}
                            </div>
                            {market.location ? <div className="tiny mono" style={{ marginTop: 2 }}>{market.location}</div> : null}
                          </div>
                          <div className="inbox-act">
                            {market.removable ? (
                              <button
                                type="button"
                                className="btn sm ghost"
                                title="移除市场"
                                aria-label={`移除市场 ${market.name}`}
                                data-write=""
                                disabled={!cliAvailable || busy !== null}
                                onClick={() => handleRemoveMarketplace(market.name)}
                              >
                                <Icon name="trash" size={13} /> 移除
                              </button>
                            ) : (
                              <Chip outline>内置</Chip>
                            )}
                          </div>
                        </div>
                      ))
                    )}
                  </>
                )}
              </div>
            ) : null}
          </>
        ) : null}
      </SectionCard>
    </div>
  );
}