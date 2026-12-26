import { useEffect, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { DEFAULT_RISK_CONTROL_SETTINGS, normalizeRiskControlSettings } from "@/lib/risk-controls";
import type { RiskControlSettings } from "@/lib/types";
import { useV4Store } from "../../store";
import { Icon, V4Drawer } from "../../ui";

/**
 * 请求风控卡（原型 v6RiskCardHtml + v6RiskDrawerHtml）。
 *
 * 真实后端（任务 A · 本轮遗留 #1）：
 * - 挂载时 `getRiskControlSettings()` 回填卡片与抽屉表单；
 * - 卡片总开关与抽屉保存都走 `saveRiskControlSettings(next)`；
 * - 保存中禁用、失败 toast 且保留抽屉内用户输入、成功用返回值回填；
 * - 不再写 store.v4Settings 做本地假持久化。
 * 形态对齐 v13：卡内只展示 6 个指标砖 + 总开关 +「编辑风控设置」；
 * 完整表单在抽屉（v6RiskDrawerHtml）里。
 */

type RiskNumericKey = Exclude<keyof RiskControlSettings, "enabled">;

interface RiskField {
  key: RiskNumericKey;
  id: string;
  label: string;
  min: number;
  max: number;
  unit: string;
  hint: string;
}

/* 字段命名 / 文案 / 帮助文字逐项对齐原型 V6_RISK_FIELDS（iteration-2026-12-v13.html:1930）。 */
const RISK_FIELDS: RiskField[] = [
  { key: "requests_per_minute", id: "risk-rpm", label: "每账号每分钟请求上限", min: 0, max: 600, unit: "次 / 分钟", hint: "0 表示只约束并发，不限制速率。" },
  { key: "max_in_flight_per_account", id: "risk-conc-acct", label: "单账号并发上限", min: 1, max: 256, unit: "个", hint: "同一账号同时进行中的请求数。" },
  { key: "max_in_flight_global", id: "risk-conc-global", label: "Agent 区域总并发上限", min: 1, max: 256, unit: "个", hint: "同一 Agent 区域内所有账号合计的并发请求数。" },
  { key: "min_account_gap_ms", id: "risk-gap", label: "账号级最小请求间隔", min: 0, max: 3600000, unit: "毫秒", hint: "连续命中同一账号时强制等待的时间。" },
  { key: "max_transient_attempts", id: "risk-retry", label: "Qoder 临时故障额外重试", min: 0, max: 10, unit: "次", hint: "只对 Qoder 402 / 400 的临时故障生效。" },
  { key: "fallback_cooldown_secs", id: "risk-cooldown", label: "限流默认冷却时间", min: 1, max: 2592000, unit: "秒", hint: "上游未给出恢复时间时使用；与项目 / 账号冷却取最严。" },
];

function tileValue(field: RiskField, value: number): string {
  if (field.key === "requests_per_minute" && value === 0) return "不限速";
  return `${value} ${field.unit}`;
}

/** 与原型 risk-save 一致的整数 + 范围校验；失败返回可直接展示的中文错误。 */
function validateDraft(
  draft: Record<string, string>,
  enabled: boolean,
): { ok: true; value: RiskControlSettings } | { ok: false; error: string } {
  const numbers: Partial<Record<keyof RiskControlSettings, number>> = {};
  for (const f of RISK_FIELDS) {
    const raw = (draft[f.key] ?? "").trim();
    if (!/^-?\d+$/.test(raw)) {
      return { ok: false, error: `${f.label} 必须是整数（范围 ${f.min}–${f.max} ${f.unit}）` };
    }
    const n = Number(raw);
    if (n < f.min || n > f.max) {
      return { ok: false, error: `${f.label} 范围为 ${f.min}–${f.max} ${f.unit}，当前为 ${n}` };
    }
    numbers[f.key] = n;
  }
  return {
    ok: true,
    value: {
      enabled,
      requests_per_minute: numbers.requests_per_minute ?? DEFAULT_RISK_CONTROL_SETTINGS.requests_per_minute,
      max_in_flight_per_account: numbers.max_in_flight_per_account ?? DEFAULT_RISK_CONTROL_SETTINGS.max_in_flight_per_account,
      max_in_flight_global: numbers.max_in_flight_global ?? DEFAULT_RISK_CONTROL_SETTINGS.max_in_flight_global,
      min_account_gap_ms: numbers.min_account_gap_ms ?? DEFAULT_RISK_CONTROL_SETTINGS.min_account_gap_ms,
      max_transient_attempts: numbers.max_transient_attempts ?? DEFAULT_RISK_CONTROL_SETTINGS.max_transient_attempts,
      fallback_cooldown_secs: numbers.fallback_cooldown_secs ?? DEFAULT_RISK_CONTROL_SETTINGS.fallback_cooldown_secs,
    },
  };
}

export function RiskControlCard() {
  const addAudit = useV4Store((s) => s.addAudit);
  const readonly = useV4Store((s) => s.readonly);

  const [settings, setSettings] = useState<RiskControlSettings | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [draft, setDraft] = useState<Record<string, string> | null>(null);
  const [draftEnabled, setDraftEnabled] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [toggling, setToggling] = useState(false);

  async function loadSettings() {
    setLoading(true);
    setLoadError(null);
    try {
      const next = await api.getRiskControlSettings();
      setSettings(normalizeRiskControlSettings(next));
    } catch (e) {
      setLoadError(api.asError(e));
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void loadSettings();
  }, []);

  const view = settings ?? DEFAULT_RISK_CONTROL_SETTINGS;
  const enabled = view.enabled === true;

  function openDrawer() {
    if (readonly || !settings) return;
    const next: Record<string, string> = {};
    for (const f of RISK_FIELDS) next[f.key] = String(settings[f.key]);
    setDraft(next);
    setDraftEnabled(settings.enabled);
    setFormError(null);
    setDrawerOpen(true);
  }

  function closeDrawer() {
    if (saving) return;
    setDrawerOpen(false);
    setDraft(null);
    setFormError(null);
  }

  async function onToggle(next: boolean) {
    if (readonly || toggling || !settings) return;
    setToggling(true);
    try {
      const saved = await api.saveRiskControlSettings({ ...settings, enabled: next });
      const normalized = normalizeRiskControlSettings(saved);
      setSettings(normalized);
      addAudit("网关·请求风控", next ? "请求风控已启用" : "请求风控已关闭", "成功");
      toast.success(next ? "请求风控已启用" : "请求风控已关闭");
    } catch (e) {
      toast.error(`操作失败：${api.asError(e)}`);
    } finally {
      setToggling(false);
    }
  }

  async function onSave() {
    if (!draft || saving || readonly) return;
    const result = validateDraft(draft, draftEnabled);
    if (!result.ok) {
      setFormError(result.error);
      return;
    }
    setSaving(true);
    setFormError(null);
    try {
      const saved = await api.saveRiskControlSettings(result.value);
      const normalized = normalizeRiskControlSettings(saved);
      setSettings(normalized);
      setDrawerOpen(false);
      setDraft(null);
      addAudit(
        "网关·请求风控",
        `保存风控设置：${normalized.enabled ? "启用" : "关闭"} · 速率 ${normalized.requests_per_minute}/min · 单账号并发 ${normalized.max_in_flight_per_account} · 总并发 ${normalized.max_in_flight_global} · 间隔 ${normalized.min_account_gap_ms} ms`,
        "成功",
      );
      toast.success("风控设置已保存");
    } catch (e) {
      const msg = api.asError(e);
      /* 失败：抽屉保持打开、草稿保留，错误可见，不假装成功 */
      setFormError(`保存失败：${msg}`);
      toast.error(`风控设置保存失败：${msg}`);
    } finally {
      setSaving(false);
    }
  }

  return (
    <section className="card" data-role="risk-card">
      <div className="card-head">
        <h3>请求风控</h3>
        <span className={`chip ${enabled ? "ok" : "outline"}`} data-role="risk-state">{enabled ? "已启用" : "已关闭"}</span>
        <span className="card-sub">跨 WorkBuddy / Trae / Qoder 共用同一份参数；默认关闭</span>
        <span className="grow" />
        <button
          type="button"
          className={`switch ${enabled ? "on" : ""}`}
          role="switch"
          aria-label="启用或关闭请求风控"
          aria-checked={enabled}
          disabled={readonly || loading || toggling || !settings}
          data-write=""
          data-act="risk-toggle"
          onClick={() => void onToggle(!enabled)}
        />
        <button
          type="button"
          className="btn sm"
          data-write=""
          data-act="risk-open"
          disabled={readonly || loading || !settings}
          onClick={openDrawer}
        >
          <Icon name="settings2" size={12} /> 编辑风控设置
        </button>
      </div>

      {loading && !settings ? <div className="tiny" style={{ padding: "8px 2px" }}>读取风控设置…</div> : null}
      {loadError && !settings ? (
        <div className="notice bad" style={{ marginTop: 10 }}>
          读取风控设置失败：{loadError}
          <button type="button" className="btn sm" style={{ marginLeft: 8 }} data-act="risk-retry" onClick={() => void loadSettings()}>重试</button>
        </div>
      ) : null}

      {settings ? (
        <>
          <div className="v4gw-risk-grid">
            {RISK_FIELDS.map((f) => (
              <div className="v4gw-risk-tile" key={f.key}>
                <span>{f.label}</span>
                <b>{tileValue(f, view[f.key])}</b>
              </div>
            ))}
          </div>
          <div className="tiny" style={{ marginTop: 8 }}>
            {enabled ? "当前生效：" : "未启用（仅展示默认值）；启用后："}
            每账号每分钟最多 {view.requests_per_minute} 次、单账号并发 ≤ {view.max_in_flight_per_account}、Agent 区域总并发 ≤ {view.max_in_flight_global}、同一账号两次请求至少间隔 {view.min_account_gap_ms} ms；上游未给出恢复时间时冷却 {view.fallback_cooldown_secs} 秒。
          </div>
        </>
      ) : null}

      {drawerOpen && draft ? (
        <V4Drawer
          title="请求风控设置"
          data-role="risk-drawer"
          onClose={closeDrawer}
          footer={(
            <>
              <button type="button" className="btn" data-act="close-drawer" disabled={saving} onClick={closeDrawer}>取消</button>
              <button
                type="button"
                className="btn primary"
                data-write=""
                data-act="risk-save"
                disabled={saving || readonly}
                onClick={() => void onSave()}
              >
                {saving ? "保存中…" : "保存风控设置"}
              </button>
            </>
          )}
        >
          <p className="tiny">风控参数由 WorkBuddy / Trae / Qoder 共用（同一份设置，不分进程）。默认关闭；开启后按请求速率、并发与最小间隔限制上游请求，避免把账号打出风控。</p>
          <label className="v4gw-risk-enable">
            <input
              type="checkbox"
              id="risk-enabled"
              checked={draftEnabled}
              disabled={saving}
              onChange={(e) => setDraftEnabled(e.target.checked)}
            />
            <b>启用请求风控（总开关）</b>
          </label>
          <div className="v4gw-risk-grid">
            {RISK_FIELDS.map((f) => (
              <div className="v4gw-risk-field" key={f.key}>
                <label htmlFor={f.id}>{f.label}（{f.unit}，{f.min}–{f.max}）</label>
                <input
                  id={f.id}
                  type="number"
                  min={f.min}
                  max={f.max}
                  inputMode="numeric"
                  value={draft[f.key] ?? ""}
                  disabled={saving}
                  onChange={(e) => setDraft({ ...draft, [f.key]: e.target.value })}
                />
                <div className="tiny" style={{ marginTop: 3 }}>{f.hint}</div>
              </div>
            ))}
          </div>
          {formError ? <div className="notice bad" data-role="risk-error" style={{ marginTop: 8 }}>{formError}</div> : null}
        </V4Drawer>
      ) : null}
    </section>
  );
}
