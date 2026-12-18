import { useShallow } from "zustand/react/shallow";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { Icon, PageHead, PlatformFilterBar, SegTabs, PlatformChip } from "../ui";
import { PLATFORM_FILTERS, PLATFORM_SCOPES, scopeLabelOf, useV4Store, type V4PlatformKey } from "../store";
import { useV4Accounts } from "../useAccountsData";
import { useGatewayStore } from "@/stores/gateway";

interface KeyRow {
  id: string;
  name: string;
  token: string;
  scopes: string[];
  accounts: string[];
  budget: string;
  conc: number;
  enabled: boolean;
  created: string;
}

interface LogRow {
  id: string;
  scope: string;
  time: string;
  model: string;
  account: string;
  result: string;
  latency: string;
  tags: string[];
  masked: number;
  rule: string;
  switched?: boolean;
}

const DEMO_MODELS = [
  { id: "wb-cn/deepseek-chat", ctx: "128k", vision: false, reasoning: false, enabled: true, inPrice: "$0.28", outPrice: "$0.42" },
  { id: "wb-cn/deepseek-reasoner", ctx: "128k", vision: false, reasoning: true, enabled: true, inPrice: "$0.55", outPrice: "$2.19" },
  { id: "trae-global/kimi-k2", ctx: "256k", vision: false, reasoning: false, enabled: true, inPrice: "$0.60", outPrice: "$2.50" },
  { id: "qoder-cn/qwen3-coder-plus", ctx: "1M", vision: false, reasoning: true, enabled: true, inPrice: "$0.30", outPrice: "$1.20" },
  { id: "wb-cn/glm-4v-plus", ctx: "64k", vision: true, reasoning: false, enabled: false, inPrice: "$0.35", outPrice: "$0.70" },
];

const DEMO_KEYS: KeyRow[] = [
  { id: "k1", name: "claude-code-local", token: "bs_live_7f3a9c2e41d8", scopes: ["wb-cn"], accounts: ["jackey", "qa-bot"], budget: "—", conc: 4, enabled: true, created: "2026-11-02" },
  { id: "k2", name: "ci-batch", token: "bs_live_a91d0b77e3c4", scopes: ["wb-cn", "trae-cn"], accounts: ["全部"], budget: "$20 / 月", conc: 2, enabled: true, created: "2026-12-01" },
];

const DEMO_LOGS: LogRow[] = [
  { id: "req_01HQ8Z", scope: "wb-cn", time: "11:24:08", model: "wb-cn/deepseek-chat", account: "jackey@example.com", result: "200", latency: "1.8 s", tags: ["规则 expiring-first", "遮罩 2 处"], masked: 2, rule: "expiring-first" },
  { id: "req_01HQ8Y", scope: "wb-cn", time: "11:23:41", model: "coding（路由组）", account: "qa-bot@example.com", result: "200", latency: "2.4 s", tags: ["组 coding", "遮罩 1 处"], masked: 1, rule: "route group coding" },
  { id: "req_01HQ8X", scope: "wb-cn", time: "11:23:02", model: "wb-cn/deepseek-reasoner", account: "jackey@example.com", result: "200", latency: "2.9 s", tags: ["换号 1 次", "429 → jackey"], masked: 0, rule: "expiring-first", switched: true },
  { id: "req_01HQ8W", scope: "trae-cn", time: "11:22:17", model: "trae-global/kimi-k2", account: "qa-bot@example.com", result: "200", latency: "1.1 s", tags: ["直连", "中间件 0"], masked: 0, rule: "未命中规则" },
  { id: "req_01HQ8V", scope: "qoder-cn", time: "11:21:44", model: "qoder-cn/qwen3-coder-plus", account: "jackey@example.com", result: "200", latency: "1.5 s", tags: ["换号 1 次", "流式"], masked: 1, rule: "expiring-first", switched: true },
];

const DEMO_NAMESPACES = [
  { id: "wb-cn", models: 2, enabled: true },
  { id: "wb-global", models: 0, enabled: true },
  { id: "trae-cn", models: 0, enabled: true },
  { id: "trae-global", models: 1, enabled: true },
  { id: "qoder-cn", models: 1, enabled: true },
];

export function GatewayPage() {
  const store = useV4Store(useShallow((s) => ({
    addAudit: s.addAudit, gwSub: s.gwSub, gwType: s.gwType, localKeys: s.localKeys, localLogs: s.localLogs,
    logFilter: s.logFilter, logPlatform: s.logPlatform, logQuery: s.logQuery, set: s.set, tls: s.tls,
    v4Settings: s.v4Settings, readonly: s.readonly, anno: s.anno,
  })));
  const { accounts } = useV4Accounts();
  const gatewayStatus = useGatewayStore((s) => s.status);
  const [apiKeys, setApiKeys] = useState<KeyRow[]>([]);
  const [apiLogs, setApiLogs] = useState<LogRow[]>([]);
  const [excluded, setExcluded] = useState<Set<string>>(new Set());
  const [revealed, setRevealed] = useState<Set<string>>(new Set());
  const [disabledKeys, setDisabledKeys] = useState<Set<string>>(new Set());
  const [models, setModels] = useState(DEMO_MODELS);
  const [priceSynced, setPriceSynced] = useState<string | null>(null);
  const [namespaces, setNamespaces] = useState(DEMO_NAMESPACES);
  const [poolSticky, setPoolSticky] = useState(true);
  const [poolFailover, setPoolFailover] = useState(false);
  const [poolEmptyProbe, setPoolEmptyProbe] = useState(true);
  const [gwFailover, setGwFailover] = useState(false);
  const [localRunning, setLocalRunning] = useState<boolean | null>(null);
  const demo = api.isDemoMode();

  useEffect(() => {
    let cancelled = false;
    void Promise.all([
      api.listApiKeys().then((r) => r.keys).catch(() => []),
      api.getGatewayLogs().then((r) => r.logs).catch(() => []),
    ]).then(([keys, logs]) => {
      if (cancelled) return;
      setApiKeys(keys.map((k) => ({
        id: k.id,
        name: k.name,
        token: k.plaintext || `${k.prefix}${k.suffix ? `••••••••${k.suffix}` : "••••••••"}`,
        scopes: [`wb-${k.region}`],
        accounts: k.scopeAccounts?.length ? k.scopeAccounts : ["全部"],
        budget: k.quotaLimit ? `${k.quotaLimit} ${k.quotaUnit ?? ""} / ${k.quotaPeriod ?? ""}` : "—",
        conc: 4,
        enabled: true,
        created: "—",
      })));
      setApiLogs(logs.slice(0, 80).map((log, index) => ({
        id: `log-${log.ts}-${index}`,
        scope: `wb-${log.region}`,
        time: new Date(log.ts).toLocaleTimeString("zh-CN", { hour12: false }),
        model: log.model ?? log.endpoint,
        account: log.account ?? "—",
        result: String(log.status),
        latency: "—",
        tags: [log.keyId ? "Key 调用" : "本地直连"],
        masked: 0,
        rule: "—",
      })));
    });
    return () => { cancelled = true; };
  }, []);

  const keyRows: KeyRow[] = (demo ? [...DEMO_KEYS, ...store.localKeys] : [...apiKeys, ...store.localKeys]).map((k) => ({
    ...k,
    enabled: disabledKeys.has(k.id) ? false : k.enabled,
  }));
  const logRows: LogRow[] = demo ? (store.localLogs.length ? store.localLogs : DEMO_LOGS) : apiLogs;
  const running = localRunning ?? (gatewayStatus?.running ?? false);
  const isUni = store.gwType === "unified";
  const port = isUni ? "57892" : "57890";
  const secs = isUni
    ? [["u-ov", "概览"], ["u-ns", "命名空间"], ["u-keys", "密钥"], ["u-pool", "账号池"], ["logs", "请求日志"]]
    : [["overview", "概览"], ["keys", "密钥"], ["models", "模型目录"], ["pool", "账号池"], ["logs", "请求日志"]];
  const sub = secs.some((s) => s[0] === store.gwSub) ? store.gwSub : secs[0][0];

  const platformCounts = useMemo(() => {
    const counts: Partial<Record<V4PlatformKey, number>> = { all: logRows.length };
    for (const key of Object.keys(PLATFORM_SCOPES) as V4PlatformKey[]) {
      counts[key] = logRows.filter((l) => PLATFORM_SCOPES[key].includes(l.scope)).length;
    }
    return counts;
  }, [logRows]);

  const filteredLogs = logRows.filter((l) => {
    if (!PLATFORM_SCOPES[store.logPlatform].includes(l.scope)) return false;
    if (store.logFilter === "switched" && !l.tags.join(" ").includes("换号")) return false;
    if (store.logFilter === "masked" && !(l.masked > 0)) return false;
    const q = store.logQuery.trim().toLowerCase();
    if (q && !`${l.id} ${l.model} ${l.account}`.toLowerCase().includes(q)) return false;
    return true;
  });

  const copyText = (text: string, msg: string) => {
    try { void navigator.clipboard?.writeText(text).catch(() => {}); } catch { /* ignore */ }
    toast(msg);
  };
  const guardWrite = () => {
    if (store.readonly) { toast("只读模式下不可执行写操作"); return false; }
    return true;
  };

  let body: React.ReactNode = null;
  if (sub === "logs") {
    const platformFilter: V4PlatformKey = store.logPlatform;
    body = (
      <section className="card">
        <div className="card-head"><h3>请求日志</h3><span className="card-sub">点击「解释」→ 决策时间线抽屉（规则 / 中间件 / 选号 / 换号）</span><span className="grow" /><span className="chip outline">显示 {filteredLogs.length} / {logRows.length}</span></div>
        <div className="notice">路由规则、中间件管线、What-if 仿真已从本页迁到 <b>路由</b>；本页只保留「请求事实 + 解释入口」。<button type="button" className="btn sm" style={{ marginLeft: 6 }} data-act="nav|routing" onClick={() => store.set({ drawer: null })}>打开路由实验室</button></div>
        <PlatformFilterBar dest="log" active={platformFilter} onSelect={(k) => store.set({ logPlatform: k })} counts={platformCounts} />
        <div className="toolbar" style={{ marginTop: 4 }}>
          <div className="seg">
            <button type="button" className={store.logFilter === "all" ? "on" : ""} data-act="log-filter|all" onClick={() => store.set({ logFilter: "all" })}>全部</button>
            <button type="button" className={store.logFilter === "switched" ? "on" : ""} data-act="log-filter|switched" onClick={() => store.set({ logFilter: "switched" })}>换号</button>
            <button type="button" className={store.logFilter === "masked" ? "on" : ""} data-act="log-filter|masked" onClick={() => store.set({ logFilter: "masked" })}>遮罩命中</button>
          </div>
          <label className="search-input"><Icon name="search" size={14} /><input id="log-search" type="text" placeholder="搜索模型 / 账号 / 请求 id…" value={store.logQuery} onChange={(e) => store.set({ logQuery: e.target.value })} /></label>
          {(store.logQuery || store.logFilter !== "all" || platformFilter !== "all") ? <button type="button" className="btn sm ghost" data-act="log-clear" onClick={() => store.set({ logQuery: "", logFilter: "all", logPlatform: "all" })}>清空筛选</button> : null}
          <span className="tiny">数据源：route_decisions.jsonl（本地）</span>
        </div>
        {filteredLogs.length ? (
          <div className="tbl-wrap">
            <table className="tbl">
              <thead><tr><th>时间</th><th>平台 / 区域</th><th>模型</th><th>账号</th><th>结果</th><th className="r">耗时</th><th>标记</th><th /></tr></thead>
              <tbody>
                {filteredLogs.map((l) => (
                  <tr data-log={l.id} data-scope={l.scope} key={l.id}>
                    <td className="mono" style={{ fontSize: 11 }}>{l.time}</td>
                    <td><PlatformChip scope={l.scope} /></td>
                    <td className="mono" style={{ fontSize: 11.3 }}>{l.model}</td>
                    <td>{l.account}</td>
                    <td><span className="chip ok">{l.result}</span></td>
                    <td className="r">{l.latency}</td>
                    <td>{l.tags.map((t) => <span className="chip outline" style={{ marginRight: 3 }} key={t}>{t}</span>)}</td>
                    <td><button type="button" className="btn sm primary" data-act={`open-trace|${l.id}`} onClick={() => store.set({ drawer: { type: "trace", payload: l.id } })}>解释</button></td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          <div className="empty">
            <h3>没有匹配的请求</h3>
            <p>当前筛选：{PLATFORM_FILTERS[platformFilter].label} · {store.logFilter}{store.logQuery ? ` · 搜索「${store.logQuery}」` : ""}</p>
            <button type="button" className="btn" data-act="log-clear" onClick={() => store.set({ logQuery: "", logFilter: "all", logPlatform: "all" })}>清空筛选</button>
          </div>
        )}
      </section>
    );
  } else if (sub === "overview" || sub === "u-ov") {
    body = (
      <>
        <div className="grid cols-2">
          <section className="card">
            <div className="card-head">
              <h3>{isUni ? "统一网关" : "独立网关"}服务状态</h3>
              <span className={`chip ${running ? "ok" : "bad"}`}>{running ? "运行中" : "已停止"}</span>
              <span className="grow" />
              <button
                type="button"
                className={`switch ${running ? "on" : ""}`}
                data-write=""
                data-act="gw-toggle"
                role="switch"
                aria-label="启动或停止网关"
                aria-checked={running}
                onClick={() => {
                  if (!guardWrite()) return;
                  const next = !running;
                  setLocalRunning(next);
                  store.addAudit("网关", next ? "启动网关" : "停止网关", "成功");
                  toast(next ? "网关已启动" : "网关已停止");
                }}
              />
            </div>
            <div className="kv"><span className="k">监听地址</span><span className="v mono">127.0.0.1:{port}</span></div>
            <div className="kv"><span className="k">鉴权</span><span className="v">Key 必填 · 本机回环</span></div>
            <div className="kv"><span className="k">协议入口</span><span className="v">OpenAI Chat / Responses · Anthropic Messages{isUni ? " · Gemini（S3 规划）" : ""}</span></div>
            <div className="kv"><span className="k">自动切换（auto_failover）</span><span className="v"><span className={`chip ${gwFailover ? "ok" : ""}`}>{gwFailover ? "开启" : "关闭"}</span><button type="button" className={`switch ${gwFailover ? "on" : ""}`} data-write="" data-act="gw-failover" role="switch" aria-checked={gwFailover} onClick={() => { if (guardWrite()) setGwFailover((v) => !v); }} /></span></div>
            <div className="kv"><span className="k">SSE 健壮性</span><span className="v">首帧前换号 · 流结束保护 · 失败分类</span></div>
            <div className="kv"><span className="k">今日请求</span><span className="v">{running ? "1,284 · 成功率 98.7% · 换号 3.1%" : "0"}</span></div>
            <div className="toolbar" style={{ margin: "10px 0 0" }}>
              <button type="button" className="btn sm" data-act="gw-sub|logs" onClick={() => store.set({ gwSub: "logs" })}>查看请求日志与解释</button>
              <button type="button" className="btn sm" data-act="nav|routing" onClick={() => store.set({ drawer: null })}>路由与中间件</button>
            </div>
          </section>
          <div className="stack">
            <section className="card">
              <div className="card-head"><h3>快速接入</h3><span className="card-sub">客户端配置由「配置与接入」统一管理</span></div>
              <div className="pre">{`ANTHROPIC_BASE_URL=http://127.0.0.1:${port}/anthropic\nOPENAI_BASE_URL=http://127.0.0.1:${port}/v1${isUni ? `\nGEMINI_BASE_URL=http://127.0.0.1:${port}/v1beta  # S3 规划` : ""}`}</div>
              <div className="toolbar" style={{ margin: "10px 0 0" }}>
                <button type="button" className="btn sm" data-act="copy-endpoint|base" onClick={() => copyText(`http://127.0.0.1:${port}/v1`, "已复制 OpenAI 地址")}><Icon name="copy" size={12} /> 复制 OpenAI 地址</button>
                <button type="button" className="btn sm" data-act="copy-endpoint|anthropic" onClick={() => copyText(`http://127.0.0.1:${port}/anthropic`, "已复制 Anthropic 地址")}><Icon name="copy" size={12} /> 复制 Anthropic 地址</button>
              </div>
            </section>
            <section className="card">
              <div className="card-head"><h3>协议入口</h3><span className="card-sub">WP-D · S3</span></div>
              <div className="kv"><span className="k">OpenAI Chat / Responses</span><span className="v"><span className="chip ok">已启用</span></span></div>
              <div className="kv"><span className="k">Anthropic Messages</span><span className="v"><span className="chip ok">已启用</span></span></div>
              <div className="kv"><span className="k">Gemini /v1beta generateContent</span><span className="v"><span className={`chip ${isUni ? "info" : ""}`}>{isUni ? "规划中（S3）" : "统一网关可见"}</span></span></div>
              <div className="tiny" style={{ marginTop: 6 }}>{isUni ? "统一网关额外暴露 /v1beta 入口与跨作用域命名空间。" : "独立网关只暴露 OpenAI / Anthropic 兼容入口。"}</div>
            </section>
          </div>
        </div>
        <section className="card tls-panel" data-role="tls-card">
          <div className="card-head">
            <h3>上游 TLS 与企业 CA</h3>
            <span className="card-sub">{store.tls.mode === "custom" ? "仅追加信任 · 不替换系统根证书" : "默认使用系统根证书 · 零配置"}</span>
            <span className={`chip ${store.tls.mode === "custom" ? "ok" : ""}`} data-role="tls-status">{store.tls.mode === "custom" ? `企业 CA 已加载 · ${store.tls.loaded} 张` : "使用系统根证书"}</span>
            {store.tls.lastError ? <span className="chip bad">上次校验失败</span> : null}
            <span className="grow" />
            {store.anno ? <span className="anno">WS-28 · WP-E</span> : null}
            <button type="button" className="btn sm" data-write="" data-act="open-tls" onClick={() => { if (guardWrite()) store.set({ drawer: { type: "tls" } }); }}><Icon name="lock" size={12} /> 配置企业 CA</button>
          </div>
          <div className="tls-grid">
            <div className="tls-kv"><span>自定义根证书 · upstream_ca_path</span><span className="mono" data-role="tls-path">{store.tls.mode === "custom" ? store.tls.caPath : "未配置（对现有连接零影响）"}</span></div>
            <div className="tls-kv"><span>加载方式</span><span>仅用 add_root_certificate + PEM bundle 追加信任；从不跳过 TLS 校验</span></div>
            <div className="tls-kv"><span>重定向限制（WS-4）</span><span>仅同主机 · 最多 3 跳；CA 配置失败时仍保留同一 TLS 客户端策略</span></div>
            <div className="tls-kv"><span>生效范围</span><span>Trae / Qoder / 上游 HTTPS；unified 回环 127.0.0.1 为明文回环，无 TLS</span></div>
          </div>
          {store.tls.lastError ? <div className="tls-error-box" data-role="tls-last-error"><b>上次校验失败：</b>{store.tls.lastError}。已保留上一次有效配置，网关继续运行。</div> : null}
          <div className="notice" style={{ marginTop: 10 }}>企业 CA 用于自签代理或公司 TLS 检查：留空或未配置为零影响；缺文件、空文件、损坏 PEM 会带路径报错，但只记 <span className="code-inline">last_error</span>，不阻断网关启动。</div>
        </section>
      </>
    );
  } else if (sub === "keys" || sub === "u-keys") {
    body = (
      <section className="card">
        <div className="card-head">
          <h3>密钥</h3><span className="card-sub">按 Key 配额 / 并发 / 可访问账号（沿用现有能力）</span><span className="grow" /><span className="chip outline">{keyRows.length} 个 Key</span>
          <button type="button" className="btn sm primary" data-write="" data-act="open-key-new" onClick={() => { if (guardWrite()) store.set({ drawer: { type: "key-new" } }); }}><Icon name="plus" size={12} /> 新建密钥</button>
        </div>
        <div className="tbl-wrap">
          <table className="tbl">
            <thead><tr><th>名称</th><th>Token</th><th>授权范围</th><th>可访问账号</th><th>预算</th><th className="r">并发</th><th>状态</th><th /></tr></thead>
            <tbody>
              {keyRows.map((k) => {
                const show = revealed.has(k.id);
                return (
                  <tr data-key={k.id} key={k.id}>
                    <td><b>{k.name}</b><div className="tiny mono">{k.id} · {k.created}</div></td>
                    <td className="token-mono" data-role="key-token">{show ? k.token : `${k.token.slice(0, 10)}••••`}</td>
                    <td>{k.scopes.map((s) => <span className="chip" title={s} key={s}>{scopeLabelOf(s).replace(" · ", " · ")}</span>)}</td>
                    <td className="tiny">{(k.accounts || []).join("、")}</td>
                    <td>{k.budget}</td>
                    <td className="r">{k.conc}</td>
                    <td><span className={`chip ${k.enabled ? "ok" : ""}`}>{k.enabled ? "启用" : "已停用"}</span></td>
                    <td className="nowrap">
                      <button type="button" className="btn sm ghost" data-write="" data-act={`key-reveal|${k.id}`} onClick={() => setRevealed((prev) => { const next = new Set(prev); if (next.has(k.id)) next.delete(k.id); else next.add(k.id); return next; })}>{show ? "隐藏" : "显示"}</button>
                      <button type="button" className="btn sm ghost" data-act={`key-copy|${k.id}`} onClick={() => copyText(k.token, `已复制 Key：${k.name}`)}><Icon name="copy" size={12} /></button>
                      <button type="button" className={`switch ${k.enabled ? "on" : ""}`} data-write="" data-act={`key-toggle|${k.id}`} role="switch" aria-label={`切换 Key ${k.name}`} aria-checked={k.enabled} onClick={() => { if (!guardWrite()) return; setDisabledKeys((prev) => { const next = new Set(prev); if (next.has(k.id)) next.delete(k.id); else next.add(k.id); return next; }); }} />
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
        <div className="notice" style={{ marginTop: 10 }}>Key 的访问权限（token 配额 + 可访问账号白名单）沿用既有 <span className="code-inline">KeyActor</span> 口径；新 Key 必须显式选择授权作用域（平台 · 区域），默认只授权所选作用域。</div>
      </section>
    );
  } else if (sub === "models") {
    body = (
      <section className="card">
        <div className="card-head">
          <h3>模型目录（C6）</h3><span className="card-sub">模型元数据 + 价格表 + 启用开关</span><span className="grow" />
          <span className="tiny" data-role="price-sync">{priceSynced ? `价格已同步：${priceSynced}` : "价格目录：2026-12-17（models.dev · 512 模型）"}</span>
          <button type="button" className="btn sm" data-write="" data-act="sync-prices" onClick={() => {
            if (!guardWrite()) return;
            const now = new Date().toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" });
            setPriceSynced(now);
            store.addAudit("价格", "models.dev 价格目录同步 · 512 模型", "成功");
            toast("价格目录已同步");
          }}><Icon name="refresh" size={12} /> 同步价格目录</button>
        </div>
        <div className="tbl-wrap">
          <table className="tbl">
            <thead><tr><th>模型 id</th><th>contextWindow</th><th>能力</th><th className="r">输入 $/M</th><th className="r">输出 $/M</th><th>启用</th></tr></thead>
            <tbody>
              {models.map((m) => (
                <tr data-model={m.id} key={m.id}>
                  <td className="mono" style={{ fontSize: 11.5 }}>{m.id}</td>
                  <td>{m.ctx}</td>
                  <td>{m.vision ? <span className="chip info">vision</span> : null} {m.reasoning ? <span className="chip">reasoning</span> : null} {!m.vision && !m.reasoning ? <span className="chip outline">chat</span> : null}</td>
                  <td className="r">{m.inPrice}</td>
                  <td className="r">{m.outPrice}</td>
                  <td><button type="button" className={`switch ${m.enabled ? "on" : ""}`} data-write="" data-act={`model-toggle|${m.id}`} role="switch" aria-label={`启用模型 ${m.id}`} aria-checked={m.enabled} onClick={() => { if (guardWrite()) setModels((list) => list.map((x) => (x.id === m.id ? { ...x, enabled: !x.enabled } : x))); }} /></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <div className="notice" style={{ marginTop: 10 }}>虚模型 / 路由组（<span className="code-inline">coding</span>、<span className="code-inline">vision</span>）在「路由 › 路由组」管理；规则依赖的 contextWindow / supportsVision 缺失时规则不生效并写 <span className="code-inline">meta_missing</span>。</div>
      </section>
    );
  } else if (sub === "u-ns") {
    body = (
      <section className="card">
        <div className="card-head"><h3>命名空间</h3><span className="card-sub">模型 id 的来源前缀 · 整段精确匹配</span></div>
        <table className="tbl">
          <thead><tr><th>命名空间</th><th className="r">模型数</th><th>状态</th><th>启用</th></tr></thead>
          <tbody>
            {namespaces.map((n) => (
              <tr data-ns={n.id} key={n.id}>
                <td className="mono">{n.id}</td><td className="r">{n.models}</td>
                <td><span className={`chip ${n.enabled ? "ok" : ""}`}>{n.enabled ? "已启用" : "已停用"}</span></td>
                <td><button type="button" className={`switch ${n.enabled ? "on" : ""}`} data-write="" data-act={`ns-toggle|${n.id}`} role="switch" aria-checked={n.enabled} onClick={() => { if (guardWrite()) setNamespaces((list) => list.map((x) => (x.id === n.id ? { ...x, enabled: !x.enabled } : x))); }} /></td>
              </tr>
            ))}
          </tbody>
        </table>
        <div className="notice" style={{ marginTop: 10 }}>统一网关的跨作用域降级与路由组共用同一套命名空间解析；改名规则仍在路由页。</div>
      </section>
    );
  } else {
    body = (
      <section className="card">
        <div className="card-head"><h3>账号池（跨平台统一入口）</h3><span className="card-sub">在池账号 {accounts.length - excluded.size} / {accounts.length}{excluded.size ? ` · 已排除 ${excluded.size}` : ""} · 按账号所属平台 / 区域分别生效</span><span className="grow" /></div>
        <div className="grid cols-3" style={{ marginBottom: 10 }}>
          <div className="sim-tile"><span>粘性会话</span><b>{poolSticky ? "开" : "关"}</b><em>同一会话尽量复用账号</em></div>
          <div className="sim-tile"><span>自动换号（首帧前）</span><b>{poolFailover ? "开" : "关"}</b><em>429 / 错误分类后换号</em></div>
          <div className="sim-tile"><span>池为空短探测</span><b>{poolEmptyProbe ? "开" : "关"}</b><em>尽快填充账号池</em></div>
        </div>
        <div className="toolbar">
          <button type="button" className={`btn sm ${poolSticky ? "primary" : ""}`} data-write="" data-act="pool-setting|sticky" onClick={() => { if (guardWrite()) setPoolSticky((v) => !v); }}>{poolSticky ? "✓ " : ""}粘性会话</button>
          <button type="button" className={`btn sm ${poolFailover ? "primary" : ""}`} data-write="" data-act="pool-setting|failover" onClick={() => { if (guardWrite()) setPoolFailover((v) => !v); }}>{poolFailover ? "✓ " : ""}自动换号</button>
          <button type="button" className={`btn sm ${poolEmptyProbe ? "primary" : ""}`} data-write="" data-act="pool-setting|empty" onClick={() => { if (guardWrite()) setPoolEmptyProbe((v) => !v); }}>{poolEmptyProbe ? "✓ " : ""}池空短探测</button>
          <span className="tiny">排除的账号不参与选号，也不用于自动换号。</span>
        </div>
        <div className="tbl-wrap">
          <table className="tbl">
            <thead><tr><th>平台 / 区域</th><th>账号</th><th>状态</th><th className="r">健康分</th><th className="r">冷却</th><th>在池</th><th>操作</th></tr></thead>
            <tbody>
              {accounts.map((a) => {
                const inPool = !excluded.has(a.ref);
                return (
                  <tr data-pool={a.ref} data-scope={a.scope} key={a.ref}>
                    <td><PlatformChip scope={a.scope} /></td>
                    <td>{a.name} {a.current ? <span className="chip outline">当前</span> : null}</td>
                    <td><span className={`chip ${a.tone}`}>{a.state}</span></td>
                    <td className="r">{a.health ?? (a.tone === "bad" ? "41%" : "96%")}</td>
                    <td className="r">{a.cooling ? "4 分钟" : "—"}</td>
                    <td><span className={`chip ${inPool ? "ok" : "bad"}`}>{inPool ? "在池" : "已排除"}</span></td>
                    <td className="nowrap">
                      <button type="button" className="btn sm ghost" data-write="" data-act={`pool-toggle|${a.ref}`} onClick={() => { if (guardWrite()) setExcluded((prev) => { const next = new Set(prev); if (next.has(a.ref)) next.delete(a.ref); else next.add(a.ref); return next; }); }}>{inPool ? "排除" : "加入"}</button>
                      {a.cooling ? <button type="button" className="btn sm" data-write="" data-act={`pool-recover|${a.ref}`} onClick={() => { if (guardWrite()) toast("冷却已恢复，账号回到候选池"); }}>恢复冷却</button> : null}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </section>
    );
  }

  return (
    <div data-role="gateway-page">
      <PageHead
        eyebrow="流量 · 网关运行时"
        anno={store.anno ? "WP-D · WP-E · C6 · W3" : undefined}
        title="网关"
        subtitle="只管「服务 / 凭据 / 接入 / 请求事实」；策略类能力全部去『路由』，避免网关页继续膨胀成杂物间。"
        actions={(
          <>
            <span className={`chip ${running ? "ok" : "bad"}`}>{running ? "运行中" : "已停止"}</span>
            <div className="seg">
              <button type="button" className={!isUni ? "on" : ""} data-act="gw-type|independent" onClick={() => store.set({ gwType: "independent", gwSub: "logs" })}>独立网关</button>
              <button type="button" className={isUni ? "on" : ""} data-act="gw-type|unified" onClick={() => store.set({ gwType: "unified", gwSub: "logs" })}>统一网关</button>
            </div>
          </>
        )}
      />
      <SegTabs actPrefix="gw-sub" active={sub} onSelect={(id) => store.set({ gwSub: id })} tabs={secs.map(([id, label]) => ({ id, label }))} />
      {body}
    </div>
  );
}

