/**
 * P5 路由 / 限流 / 代理配置编辑卡：`groups`、`fallback_chains`、`upstream_routing`、
 * `upstream_proxy` 与来源 / 账号并发、RPM、排队等待。直接复用统一网关配置保存接口（snake_case 键）。
 */
import { useEffect, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import {
  listRoutingStrategies,
  type RoutingStrategyEntry,
} from "@/lib/api/routing-strategies";

type UnifiedConfig = Awaited<ReturnType<typeof api.getUnifiedGatewayConfig>>;

const ROUTING_STRATEGIES = [
  "order", "rotate", "usage", "pace", "weight", "fast", "cheap", "drain", "pace-drain",
  "free", "expiring", "free-cheap", "fit",
];

/** 自定义策略名规则（与 Provider 表单 / gateway 校验同口径）。 */
const ROUTING_NAME_PATTERN = /^[a-z0-9][a-z0-9-]{0,31}$/;
const RESERVED_CUSTOM_ROUTING_NAMES = ["smart", "default", "none", "custom", "auto", "off", "disable"];

/** 自定义策略映射：`自定义名 → 内置基础策略`；名字不得占用内置 / 保留名。 */
function parseCustomRoutingMap(text: string): Record<string, string> {
  const trimmed = text.trim();
  if (!trimmed) return {};
  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    throw new Error("custom_routings 不是合法 JSON");
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new Error("custom_routings 必须是对象（自定义策略名 → 内置基础策略名）");
  }
  const out: Record<string, string> = {};
  for (const [rawName, rawBase] of Object.entries(parsed as Record<string, unknown>)) {
    const name = rawName.trim().toLowerCase();
    if (!ROUTING_NAME_PATTERN.test(name)) {
      throw new Error(`custom_routings 策略名非法：${rawName}（小写字母/数字开头，可含连字符，长度 ≤32）`);
    }
    if (ROUTING_STRATEGIES.includes(name) || RESERVED_CUSTOM_ROUTING_NAMES.includes(name)) {
      throw new Error(`custom_routings.${rawName} 不能占用内置 / 保留名`);
    }
    if (typeof rawBase !== "string") {
      throw new Error(`custom_routings.${rawName} 的基础策略必须是字符串`);
    }
    const base = rawBase.trim().toLowerCase();
    if (!ROUTING_STRATEGIES.includes(base)) {
      throw new Error(`custom_routings.${rawName} 的基础策略不受支持：${rawBase}（可选：${ROUTING_STRATEGIES.join(" / ")}）`);
    }
    out[name] = base;
  }
  return out;
}

function parseStringMap(text: string, label: string): Record<string, string> {
  const trimmed = text.trim();
  if (!trimmed) return {};
  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    throw new Error(`${label} 不是合法 JSON`);
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new Error(`${label} 必须是对象（来源 id → 策略名）`);
  }
  const out: Record<string, string> = {};
  for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
    if (typeof value !== "string" || !value.trim()) {
      throw new Error(`${label}.${key} 必须是策略名字符串`);
    }
    const strategy = value.trim().toLowerCase();
    const allowed = strategy === "smart" || ROUTING_NAME_PATTERN.test(strategy);
    if (!allowed) {
      throw new Error(`${label}.${key} 策略名不受支持：${value}（内置：${ROUTING_STRATEGIES.join(" / ")}；自定义名需为小写字母/数字开头、可含连字符）`);
    }
    out[key] = strategy;
  }
  return out;
}

/** 条件路由规则子集（与后端 `routing_rules::validate_rule` 同口径）：来源 id → 规则数组。 */
function parseRoutingRules(text: string): Record<string, unknown[]> {
  const trimmed = text.trim();
  if (!trimmed) return {};
  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    throw new Error("routing_rules 不是合法 JSON");
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new Error("routing_rules 必须是对象（来源 id → 规则数组）");
  }
  const out: Record<string, unknown[]> = {};
  for (const [source, value] of Object.entries(parsed as Record<string, unknown>)) {
    if (!Array.isArray(value)) {
      throw new Error(`routing_rules.${source} 必须是规则数组`);
    }
    value.forEach((raw, index) => {
      const label = `routing_rules.${source}[${index + 1}]`;
      if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
        throw new Error(`${label} 必须是对象`);
      }
      const rule = raw as Record<string, unknown>;
      const allowedKinds = new Set(["use", "more", "pause", "tokens", "images", "effort", "time"]);
      for (const key of Object.keys(rule)) {
        if (!allowedKinds.has(key)) {
          throw new Error(`${label} 含未知字段 ${key}（可用：use / more / pause / tokens / images / effort / time）`);
        }
      }
      const use = typeof rule.use === "string" ? rule.use.trim() : "";
      const more = Array.isArray(rule.more) ? rule.more : [];
      if (more.some((item) => typeof item !== "string" || !item.trim())) {
        throw new Error(`${label}.more 必须是非空字符串数组`);
      }
      if (rule.pause === true) {
        if (!use) throw new Error(`${label} pause 规则必须给出 use`);
        if (more.length > 0) throw new Error(`${label} pause 规则不支持 more`);
      } else if (!use && more.length === 0) {
        throw new Error(`${label} 必须给出 use 或 more`);
      }
      if (rule.tokens !== undefined && (typeof rule.tokens !== "number" || rule.tokens < 0)) {
        throw new Error(`${label}.tokens 必须是非负数字`);
      }
      if (rule.effort !== undefined) {
        const effort = typeof rule.effort === "string" ? rule.effort.trim().toLowerCase() : "";
        if (!["off", "low", "medium", "high", "xhigh", "on"].includes(effort)) {
          throw new Error(`${label}.effort 不受支持：可选 off / low / medium / high / xhigh / on`);
        }
      }
      if (rule.time !== undefined) {
        const time = rule.time as Record<string, unknown> | null;
        if (!time || typeof time !== "object" || typeof time.startHour !== "number" || typeof time.endHour !== "number") {
          throw new Error(`${label}.time 必须是 { startHour, endHour }`);
        }
        if (time.startHour < 0 || time.startHour >= 24 || time.endHour < 0 || time.endHour > 24) {
          throw new Error(`${label}.time startHour 必须 < 24，endHour 必须 <= 24`);
        }
      }
    });
    out[source] = value;
  }
  return out;
}

function parseStringArrayMap(text: string, label: string): Record<string, string[]> {
  const trimmed = text.trim();
  if (!trimmed) return {};
  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    throw new Error(`${label} 不是合法 JSON`);
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new Error(`${label} 必须是对象（key → 字符串数组）`);
  }
  const out: Record<string, string[]> = {};
  for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
    if (!Array.isArray(value) || value.some((item) => typeof item !== "string")) {
      throw new Error(`${label}.${key} 必须是字符串数组`);
    }
    out[key] = value as string[];
  }
  return out;
}

export function GatewayRoutingPolicyCard({
  unified, busy, guardWrite, setBusy, loadUnified,
}: {
  unified: UnifiedConfig | null;
  busy: boolean;
  guardWrite: () => boolean;
  setBusy: (b: boolean) => void;
  loadUnified: () => Promise<void>;
}) {
  const [groups, setGroups] = useState("{}");
  const [chains, setChains] = useState("{}");
  const [routing, setRouting] = useState("{}");
  const [customRoutings, setCustomRoutings] = useState("{}");
  const [routingRules, setRoutingRules] = useState("{}");
  const [proxy, setProxy] = useState("");
  const [sourceConc, setSourceConc] = useState("8");
  const [sourceRpm, setSourceRpm] = useState("0");
  const [accountConc, setAccountConc] = useState("2");
  const [accountRpm, setAccountRpm] = useState("0");
  const [queueWait, setQueueWait] = useState("30000");
  const [cacheInjection, setCacheInjection] = useState(false);
  const [error, setError] = useState("");
  const [registeredStrategies, setRegisteredStrategies] = useState<RoutingStrategyEntry[]>([]);

  // 加载已注册自定义策略清单（只读展示；编辑入口仍是下方 custom_routings JSON）。
  useEffect(() => {
    let cancelled = false;
    listRoutingStrategies()
      .then((result) => {
        if (!cancelled) setRegisteredStrategies(result.custom);
      })
      .catch((e) => {
        if (!cancelled) setError(api.asError(e));
      });
    return () => {
      cancelled = true;
    };
  }, [unified]);

  useEffect(() => {
    if (!unified) return;
    const config = unified.config as typeof unified.config & {
      groups?: Record<string, string[]>;
      fallback_chains?: Record<string, string[]>;
      upstream_routing?: Record<string, string>;
      custom_routings?: Record<string, string>;
      routing_rules?: Record<string, unknown[]>;
      upstream_proxy?: string | null;
      source_max_concurrency?: number;
      source_max_rpm?: number;
      account_max_concurrency?: number;
      account_max_rpm?: number;
      queue_max_wait_ms?: number;
      cache_injection?: boolean;
    };
    setGroups(JSON.stringify(config.groups ?? {}, null, 2));
    setChains(JSON.stringify(config.fallback_chains ?? {}, null, 2));
    setRouting(JSON.stringify(config.upstream_routing ?? {}, null, 2));
    setCustomRoutings(JSON.stringify(config.custom_routings ?? {}, null, 2));
    setRoutingRules(JSON.stringify(config.routing_rules ?? {}, null, 2));
    setProxy(config.upstream_proxy ?? "");
    setSourceConc(String(config.source_max_concurrency ?? 8));
    setSourceRpm(String(config.source_max_rpm ?? 0));
    setAccountConc(String(config.account_max_concurrency ?? 2));
    setAccountRpm(String(config.account_max_rpm ?? 0));
    setQueueWait(String(config.queue_max_wait_ms ?? 30000));
    setCacheInjection(Boolean(config.cache_injection));
  }, [unified]);

  const parseNumber = (raw: string, label: string, min = 0): number => {
    const value = Number(raw);
    if (!Number.isFinite(value) || value < min || !Number.isInteger(value)) {
      throw new Error(`${label} 必须是不小于 ${min} 的整数`);
    }
    return value;
  };

  async function save() {
    if (!unified || busy || !guardWrite()) return;
    setError("");
    let payload: Record<string, unknown>;
    try {
      payload = {
        ...unified.config,
        groups: parseStringArrayMap(groups, "groups"),
        fallback_chains: parseStringArrayMap(chains, "fallback_chains"),
        upstream_routing: parseStringMap(routing, "upstream_routing"),
        custom_routings: parseCustomRoutingMap(customRoutings),
        routing_rules: parseRoutingRules(routingRules),
        upstream_proxy: proxy.trim() || null,
        source_max_concurrency: parseNumber(sourceConc, "来源最大并发", 1),
        source_max_rpm: parseNumber(sourceRpm, "来源 RPM", 0),
        account_max_concurrency: parseNumber(accountConc, "账号最大并发", 1),
        account_max_rpm: parseNumber(accountRpm, "账号 RPM", 0),
        queue_max_wait_ms: parseNumber(queueWait, "排队等待（ms）", 0),
        cache_injection: cacheInjection,
      };
    } catch (e) {
      const message = api.asError(e);
      setError(message);
      toast(`保存失败：${message}`);
      return;
    }
    setBusy(true);
    try {
      await api.saveUnifiedGatewayConfig(payload as unknown as (typeof unified)["config"]);
      await loadUnified();
      toast("路由 / 限流配置已保存");
    } catch (e) {
      const message = api.asError(e);
      setError(message);
      toast(`保存失败：${message}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card" data-role="routing-policy-card">
      <div className="card-head">
        <h3>路由组 · 降级链 · 代理与限流</h3>
        <span className="card-sub">P5：groups / fallback_chains / upstream_routing / upstream_proxy / 来源与账号并发、RPM、排队等待</span>
        <span className="grow" />
        <button
          type="button"
          className="btn sm primary"
          data-write=""
          data-act="save-routing-policy"
          disabled={busy || !unified}
          onClick={() => void save()}
        >
          {busy ? "保存中…" : "保存配置"}
        </button>
      </div>
      <div className="grid cols-2" style={{ gap: 10 }}>
        <label className="field">
          <span>虚拟分组 groups（JSON：组名 → 成员数组）</span>
          <textarea
            data-role="routing-groups"
            rows={4}
            className="mono"
            value={groups}
            placeholder={'{ "fast": ["prov-a/gpt-4o", "prov-b/*"] }'}
            onChange={(e) => setGroups(e.target.value)}
          />
        </label>
        <label className="field">
          <span>显式降级链 fallback_chains（JSON：来源 → 目标成员数组）</span>
          <textarea
            data-role="routing-fallback-chains"
            rows={4}
            className="mono"
            value={chains}
            placeholder={'{ "prov-a": ["prov-b/gpt-4o"] }'}
            onChange={(e) => setChains(e.target.value)}
          />
        </label>
        <label className="field">
          <span>上游账号选号策略 upstream_routing（JSON：来源 id → 内置策略或自定义策略名；内置 order / rotate / usage / pace / weight / fast / drain / pace-drain / cheap）</span>
          <textarea
            data-role="routing-upstream-routing"
            rows={4}
            className="mono"
            value={routing}
            placeholder={'{ "agent-codex": "pace-drain" }'}
            onChange={(e) => setRouting(e.target.value)}
          />
        </label>
        <label className="field">
          <span>自定义策略注册 custom_routings（JSON：自定义策略名 → 内置基础策略；Provider 的 routing 或 upstream_routing 可引用该名字）</span>
          <textarea
            data-role="routing-custom-routings"
            rows={4}
            className="mono"
            value={customRoutings}
            placeholder={'{ "smart-la": "fast" }'}
            onChange={(e) => setCustomRoutings(e.target.value)}
          />
        </label>
        <label className="field">
          <span>条件路由规则 routing_rules（JSON：来源 id → 规则数组；条件 tokens / images / effort / time，动作 use / more / pause）</span>
          <textarea
            data-role="routing-rules"
            rows={4}
            className="mono"
            value={routingRules}
            placeholder={
              '{ "agent-codex": [{ "use": "acct-a", "more": ["acct-b"], "tokens": 4000 }, { "use": "acct-c", "pause": true, "time": { "startHour": 9, "endHour": 18 } }] }'
            }
            onChange={(e) => setRoutingRules(e.target.value)}
          />
        </label>
        <div className="field" data-role="routing-strategy-list" style={{ gridColumn: "1 / -1" }}>
          <span>已注册自定义策略（name → 基础策略；修改请编辑上方 JSON 后保存配置）</span>
          {registeredStrategies.length === 0 ? (
            <p className="hint">暂无已注册自定义策略</p>
          ) : (
            <ul className="mono">
              {registeredStrategies.map((entry) => (
                <li key={entry.name}>
                  {entry.name} → {entry.base}
                </li>
              ))}
            </ul>
          )}
        </div>
        <label className="field">
          <span>上游代理 upstream_proxy（http/https/socks5，留空 = 直连）</span>
          <input
            data-role="routing-upstream-proxy"
            placeholder="socks5://127.0.0.1:1080"
            value={proxy}
            onChange={(e) => setProxy(e.target.value)}
          />
        </label>
      </div>
      <div className="grid cols-2" style={{ gap: 8, marginTop: 8 }}>
        <label className="field">
          <span>来源最大并发</span>
          <input data-role="routing-source-concurrency" inputMode="numeric" value={sourceConc} onChange={(e) => setSourceConc(e.target.value)} />
        </label>
        <label className="field">
          <span>来源 RPM（0 = 不限）</span>
          <input data-role="routing-source-rpm" inputMode="numeric" value={sourceRpm} onChange={(e) => setSourceRpm(e.target.value)} />
        </label>
        <label className="field">
          <span>账号最大并发</span>
          <input data-role="routing-account-concurrency" inputMode="numeric" value={accountConc} onChange={(e) => setAccountConc(e.target.value)} />
        </label>
        <label className="field">
          <span>账号 RPM（0 = 不限）</span>
          <input data-role="routing-account-rpm" inputMode="numeric" value={accountRpm} onChange={(e) => setAccountRpm(e.target.value)} />
        </label>
        <label className="field">
          <span>排队等待上限（ms）</span>
          <input data-role="routing-queue-wait" inputMode="numeric" value={queueWait} onChange={(e) => setQueueWait(e.target.value)} />
        </label>
        <label className="field" style={{ gridColumn: "1 / -1" }}>
          <span style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <input
              type="checkbox"
              data-role="routing-cache-injection"
              checked={cacheInjection}
              onChange={(e) => setCacheInjection(e.target.checked)}
            />
            Prompt cache 断点注入 cache_injection（默认关；仅 Anthropic 出站协议，最多补 4 个 cache_control，已有标记原样保留）
          </span>
        </label>
      </div>
      {error ? <div className="notice bad" role="alert">{error}</div> : null}
    </section>
  );
}
