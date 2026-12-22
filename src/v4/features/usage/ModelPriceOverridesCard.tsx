// 第五轮：自定义模型价格覆盖管理卡（policies.pricing.modelOverrides）。
// 增删改均为内存编辑态，保存走 useV4Policies 段级合并；校验失败内联提示不保存。
// 契约：单位 USD / 百万 tokens；cachedPer1M 缺省回落 inputPer1M；未配置模型不估算成本。
// 第六轮：新增顶层 cacheWritePer1M（留空=0/不写）与 tiers 阶梯档（阈值严格大于时整单按档计价）。
import { Fragment, useEffect, useRef, useState } from "react";

import { Icon } from "../../ui";
import type { V4ModelPriceOverride, V4ModelPriceTier } from "@/lib/api/policies";
import { useV4Policies } from "../policies/useV4Policies";

interface TierRow {
  key: string;
  threshold: string;
  input: string;
  output: string;
  cached: string;
  cacheWrite: string;
}

interface OverrideRow {
  key: string;
  model: string;
  input: string;
  output: string;
  cached: string;
  cacheWrite: string;
  tiers: TierRow[];
}

function rowKey(): string {
  return `pr_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 7)}`;
}

function tierKey(): string {
  return `pt_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 7)}`;
}

function overridesToRows(map: Record<string, V4ModelPriceOverride> | undefined): OverrideRow[] {
  return Object.entries(map ?? {}).map(([model, value]) => ({
    key: rowKey(),
    model,
    input: String(value.inputPer1M ?? ""),
    output: String(value.outputPer1M ?? ""),
    cached: value.cachedPer1M == null ? "" : String(value.cachedPer1M),
    cacheWrite: value.cacheWritePer1M == null ? "" : String(value.cacheWritePer1M),
    tiers: (value.tiers ?? []).map((tier) => ({
      key: tierKey(),
      threshold: String(tier.aboveInputTokens ?? ""),
      input: String(tier.inputPer1M ?? ""),
      output: String(tier.outputPer1M ?? ""),
      cached: tier.cachedPer1M == null ? "" : String(tier.cachedPer1M),
      cacheWrite: tier.cacheWritePer1M == null ? "" : String(tier.cacheWritePer1M),
    })),
  }));
}

function parseNonNegativeNumber(text: string): number | null {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  const n = Number(trimmed);
  return Number.isFinite(n) && n >= 0 ? n : null;
}

/** 阶梯阈值：有限且严格大于 0（契约：aboveInputTokens > 0）。 */
function parsePositiveNumber(text: string): number | null {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  const n = Number(trimmed);
  return Number.isFinite(n) && n > 0 ? n : null;
}

const inputStyle: React.CSSProperties = {
  width: "100%",
  height: 32,
  padding: "0 10px",
  borderRadius: 8,
  border: "1px solid var(--border)",
  background: "var(--card-2)",
  color: "var(--foreground)",
  fontSize: 12.2,
  boxSizing: "border-box",
};

const tierInputStyle: React.CSSProperties = { ...inputStyle, height: 28, fontSize: 11.8 };

export function ModelPriceOverridesCard() {
  const { policies, saving, save } = useV4Policies();
  const [rows, setRows] = useState<OverrideRow[]>([]);
  const [error, setError] = useState<string | null>(null);
  // 已与 policies 同步过的 pricing 段 JSON；保存回读 / reload 后据此重建行（后端归一化 cached 等）。
  const lastSyncedJson = useRef<string>("");

  const pricingJson = JSON.stringify(policies?.pricing?.modelOverrides ?? {});
  useEffect(() => {
    if (!policies) return;
    if (lastSyncedJson.current === pricingJson) return;
    lastSyncedJson.current = pricingJson;
    setRows(overridesToRows(policies.pricing?.modelOverrides));
  }, [policies, pricingJson]);

  const updateRow = (key: string, patch: Partial<OverrideRow>) => {
    setRows((prev) => prev.map((row) => (row.key === key ? { ...row, ...patch } : row)));
    setError(null);
  };

  const addRow = () => {
    setRows((prev) => [
      ...prev,
      { key: rowKey(), model: "", input: "", output: "", cached: "", cacheWrite: "", tiers: [] },
    ]);
    setError(null);
  };

  const removeRow = (key: string) => {
    setRows((prev) => prev.filter((row) => row.key !== key));
    setError(null);
  };

  const updateTier = (modelKey: string, tierKey: string, patch: Partial<TierRow>) => {
    setRows((prev) =>
      prev.map((row) =>
        row.key === modelKey
          ? {
              ...row,
              tiers: row.tiers.map((tier) => (tier.key === tierKey ? { ...tier, ...patch } : tier)),
            }
          : row,
      ),
    );
    setError(null);
  };

  const addTier = (modelKey: string) => {
    setRows((prev) =>
      prev.map((row) =>
        row.key === modelKey
          ? {
              ...row,
              tiers: [
                ...row.tiers,
                { key: tierKey(), threshold: "", input: "", output: "", cached: "", cacheWrite: "" },
              ],
            }
          : row,
      ),
    );
    setError(null);
  };

  const removeTier = (modelKey: string, tierKey: string) => {
    setRows((prev) =>
      prev.map((row) =>
        row.key === modelKey
          ? { ...row, tiers: row.tiers.filter((tier) => tier.key !== tierKey) }
          : row,
      ),
    );
    setError(null);
  };

  const onSave = async () => {
    if (!policies || saving) return;
    const next: Record<string, V4ModelPriceOverride> = {};
    const seen = new Set<string>();
    for (const row of rows) {
      const model = row.model.trim();
      if (!model) {
        setError("存在未填写模型名的行，请填写模型名或删除该行");
        return;
      }
      if (seen.has(model)) {
        setError(`模型「${model}」重复，请合并为一行`);
        return;
      }
      seen.add(model);
      const input = parseNonNegativeNumber(row.input);
      const output = parseNonNegativeNumber(row.output);
      if (input === null || output === null) {
        setError(`模型「${model}」的输入 / 输出价格必须是不小于 0 的数字`);
        return;
      }
      let cached: number;
      if (row.cached.trim() === "") {
        cached = input; // 缓存价缺省回落输入价
      } else {
        const cachedNum = parseNonNegativeNumber(row.cached);
        if (cachedNum === null) {
          setError(`模型「${model}」的缓存价格必须是不小于 0 的数字，或留空回落输入价`);
          return;
        }
        cached = cachedNum;
      }
      const override: V4ModelPriceOverride = {
        inputPer1M: input,
        outputPer1M: output,
        cachedPer1M: cached,
      };
      // 顶层缓存写入价：留空 = 0 / 不写键（保持第五轮旧行为）。
      if (row.cacheWrite.trim() !== "") {
        const cacheWrite = parseNonNegativeNumber(row.cacheWrite);
        if (cacheWrite === null) {
          setError(`模型「${model}」的缓存写入价必须是不小于 0 的数字，或留空按 0 计价`);
          return;
        }
        override.cacheWritePer1M = cacheWrite;
      }
      // 阶梯档：阈值严格 >0；输入 / 输出 ≥0；档缓存留空回落档输入；档缓存写入留空省略。
      const tiers: V4ModelPriceTier[] = [];
      for (const tier of row.tiers) {
        const threshold = parsePositiveNumber(tier.threshold);
        if (threshold === null) {
          setError(`模型「${model}」存在非法阶梯阈值：必须是大于 0 的数字`);
          return;
        }
        const tierInput = parseNonNegativeNumber(tier.input);
        const tierOutput = parseNonNegativeNumber(tier.output);
        if (tierInput === null || tierOutput === null) {
          setError(`模型「${model}」阶梯档的输入 / 输出价格必须是不小于 0 的数字`);
          return;
        }
        const tierCached =
          tier.cached.trim() === "" ? tierInput : parseNonNegativeNumber(tier.cached);
        if (tierCached === null) {
          setError(`模型「${model}」阶梯档缓存价必须是不小于 0 的数字，或留空回落该档输入价`);
          return;
        }
        const tierOut: V4ModelPriceTier = {
          aboveInputTokens: threshold,
          inputPer1M: tierInput,
          outputPer1M: tierOutput,
          cachedPer1M: tierCached,
        };
        if (tier.cacheWrite.trim() !== "") {
          const tierCacheWrite = parseNonNegativeNumber(tier.cacheWrite);
          if (tierCacheWrite === null) {
            setError(`模型「${model}」阶梯档缓存写入价必须是不小于 0 的数字，或留空按 0 计价`);
            return;
          }
          tierOut.cacheWritePer1M = tierCacheWrite;
        }
        tiers.push(tierOut);
      }
      // 无合法档时不写 tiers 键（清空阶梯后保存即省略）。
      if (tiers.length > 0) override.tiers = tiers;
      next[model] = override;
    }
    setError(null);
    const ok = await save(
      { ...policies, pricing: { ...policies.pricing, modelOverrides: next } },
      "自定义模型价格已保存",
    );
    if (!ok) setError("自定义模型价格保存失败，请稍后重试");
  };

  return (
    <section className="card" data-role="pricing-overrides-card" style={{ marginTop: 12 }}>
      <div className="card-head">
        <h3>自定义模型价格</h3>
        <span className="card-sub">
          未配置价格的模型不估算成本，仅记 token；覆盖值优先于内置价格表，单位 USD / 百万 tokens，命中缓存按缓存价（缺省=输入价）；缓存写入价留空按 0；输入 tokens 超过阈值的请求整单按该档计价（阈值严格大于）
        </span>
        <span className="grow" />
        <button type="button" className="btn sm" data-act="pricing-override-add" onClick={addRow} disabled={saving}>
          <Icon name="plus" size={13} />
          新增模型
        </button>
      </div>

      {rows.length === 0 ? (
        <div className="empty" style={{ padding: 18 }} data-role="pricing-overrides-empty">
          <p>暂无自定义模型价格</p>
          <p className="tiny">添加后，命中模型将按覆盖价估算成本；未配置的模型只记录 token，不臆造成本。</p>
        </div>
      ) : (
        <div className="tbl-wrap">
          <table className="tbl" data-role="pricing-overrides-table">
            <thead>
              <tr>
                <th>模型名</th>
                <th style={{ textAlign: "right" }}>输入 $/1M</th>
                <th style={{ textAlign: "right" }}>输出 $/1M</th>
                <th style={{ textAlign: "right" }}>缓存 $/1M</th>
                <th style={{ textAlign: "right" }}>缓存写入 $/1M</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <Fragment key={row.key}>
                  <tr data-role="pricing-override-row" data-row-key={row.key}>
                    <td>
                      <input
                        data-role="pricing-override-model"
                        value={row.model}
                        placeholder="例如 gpt-4o"
                        onChange={(event) => updateRow(row.key, { model: event.target.value })}
                        style={inputStyle}
                        aria-label="模型名"
                      />
                    </td>
                    <td style={{ textAlign: "right" }}>
                      <input
                        data-role="pricing-override-input"
                        value={row.input}
                        inputMode="decimal"
                        placeholder="0.00"
                        onChange={(event) => updateRow(row.key, { input: event.target.value })}
                        style={inputStyle}
                        aria-label="输入价格（USD / 百万 tokens）"
                      />
                    </td>
                    <td style={{ textAlign: "right" }}>
                      <input
                        data-role="pricing-override-output"
                        value={row.output}
                        inputMode="decimal"
                        placeholder="0.00"
                        onChange={(event) => updateRow(row.key, { output: event.target.value })}
                        style={inputStyle}
                        aria-label="输出价格（USD / 百万 tokens）"
                      />
                    </td>
                    <td style={{ textAlign: "right" }}>
                      <input
                        data-role="pricing-override-cached"
                        value={row.cached}
                        inputMode="decimal"
                        placeholder="缺省=输入价"
                        onChange={(event) => updateRow(row.key, { cached: event.target.value })}
                        style={inputStyle}
                        aria-label="缓存价格（USD / 百万 tokens）"
                      />
                    </td>
                    <td style={{ textAlign: "right" }}>
                      <input
                        data-role="pricing-override-cache-write"
                        value={row.cacheWrite}
                        inputMode="decimal"
                        placeholder="留空=0"
                        onChange={(event) => updateRow(row.key, { cacheWrite: event.target.value })}
                        style={inputStyle}
                        aria-label="缓存写入价格（USD / 百万 tokens）"
                      />
                    </td>
                    <td>
                      <button
                        type="button"
                        className="btn sm danger"
                        data-act="pricing-override-delete"
                        onClick={() => removeRow(row.key)}
                        disabled={saving}
                      >
                        删除
                      </button>
                    </td>
                  </tr>
                  <tr>
                    <td colSpan={6} style={{ padding: "6px 12px 12px" }}>
                      <div data-role="pricing-tiers" data-row-key={row.key}>
                        <div className="tiny" style={{ marginBottom: 6, color: "var(--muted-fg)" }}>
                          阶梯档：本次请求输入 tokens 严格大于阈值时，整单按该档计价；档缓存价留空回落该档输入价，缓存写入价留空按 0。
                        </div>
                        {row.tiers.map((tier) => (
                          <div
                            key={tier.key}
                            data-role="pricing-tier-row"
                            data-tier-key={tier.key}
                            style={{
                              display: "flex",
                              gap: 8,
                              flexWrap: "wrap",
                              alignItems: "flex-end",
                              marginBottom: 8,
                            }}
                          >
                            <label className="field" style={{ minWidth: 150 }}>
                              <span>阈值（输入 tokens &gt;）</span>
                              <input
                                data-role="pricing-tier-threshold"
                                value={tier.threshold}
                                inputMode="numeric"
                                placeholder="例如 100000"
                                onChange={(event) =>
                                  updateTier(row.key, tier.key, { threshold: event.target.value })
                                }
                                style={tierInputStyle}
                                aria-label="阶梯阈值（输入 tokens，严格大于）"
                              />
                            </label>
                            <label className="field" style={{ minWidth: 120 }}>
                              <span>档输入 $/1M</span>
                              <input
                                data-role="pricing-tier-input"
                                value={tier.input}
                                inputMode="decimal"
                                placeholder="0.00"
                                onChange={(event) =>
                                  updateTier(row.key, tier.key, { input: event.target.value })
                                }
                                style={tierInputStyle}
                                aria-label="阶梯档输入价格"
                              />
                            </label>
                            <label className="field" style={{ minWidth: 120 }}>
                              <span>档输出 $/1M</span>
                              <input
                                data-role="pricing-tier-output"
                                value={tier.output}
                                inputMode="decimal"
                                placeholder="0.00"
                                onChange={(event) =>
                                  updateTier(row.key, tier.key, { output: event.target.value })
                                }
                                style={tierInputStyle}
                                aria-label="阶梯档输出价格"
                              />
                            </label>
                            <label className="field" style={{ minWidth: 120 }}>
                              <span>档缓存 $/1M</span>
                              <input
                                data-role="pricing-tier-cached"
                                value={tier.cached}
                                inputMode="decimal"
                                placeholder="缺省=档输入"
                                onChange={(event) =>
                                  updateTier(row.key, tier.key, { cached: event.target.value })
                                }
                                style={tierInputStyle}
                                aria-label="阶梯档缓存价格"
                              />
                            </label>
                            <label className="field" style={{ minWidth: 130 }}>
                              <span>档缓存写入 $/1M</span>
                              <input
                                data-role="pricing-tier-cache-write"
                                value={tier.cacheWrite}
                                inputMode="decimal"
                                placeholder="留空=0"
                                onChange={(event) =>
                                  updateTier(row.key, tier.key, { cacheWrite: event.target.value })
                                }
                                style={tierInputStyle}
                                aria-label="阶梯档缓存写入价格"
                              />
                            </label>
                            <button
                              type="button"
                              className="btn sm danger"
                              data-act="pricing-tier-remove"
                              onClick={() => removeTier(row.key, tier.key)}
                              disabled={saving}
                            >
                              删除该档
                            </button>
                          </div>
                        ))}
                        <button
                          type="button"
                          className="btn sm ghost"
                          data-act="pricing-tier-add"
                          onClick={() => addTier(row.key)}
                          disabled={saving}
                        >
                          <Icon name="plus" size={12} />
                          新增阶梯档
                        </button>
                      </div>
                    </td>
                  </tr>
                </Fragment>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {error ? (
        <div className="notice warn" role="alert" style={{ marginTop: 10 }}>
          {error}
        </div>
      ) : null}

      <div className="toolbar" style={{ marginTop: 12, justifyContent: "flex-end" }}>
        <button
          type="button"
          className="btn primary"
          data-act="pricing-override-save"
          onClick={() => void onSave()}
          disabled={saving}
        >
          <Icon name="check" size={14} />
          {saving ? "保存中…" : "保存价格"}
        </button>
      </div>
    </section>
  );
}
