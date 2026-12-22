/**
 * 统一网关 · Qoder 限额护栏（G1 余额地板 / G2 当日 token / G4 单模型当日 token）。
 *
 * 合并自旧 `src/pages/QoderApiServicePage.tsx` 里的 `QoderQuotaGuard`：
 * 护栏是 Qoder 产品网关的**共享运行态**（`qoder_gateway::shared_state()` 的 quota 记账，
 * 两区两本计数文件），统一网关的 Qoder 命名空间中继复用同一份状态与同一条拦截链，
 * 因此这里直接读产品命令 `qoder_gateway_quota`、保存走 `save_qoder_gateway_config`
 * （阈值是 Qoder 网关配置的一部分），**不另起一套护栏存储或运行态**。
 *
 * 旧 UI 组件 `@/components/gateway/qoder-quota-guard` 原样复用（不重写交互），
 * 本文件只负责 v4 页面的作用域切换、数据加载与配置合并保存。
 */
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { QoderGatewayQuotaView } from "@/lib/api";
import type { Scope } from "@/lib/scope";
import {
  normalizeQoderGatewayConfig,
  toQoderGatewayConfigRaw,
} from "@/lib/qoder-gateway";
import { QoderQuotaGuard } from "@/components/gateway/qoder-quota-guard";

const QODER_QUOTA_SCOPES: { key: Scope; label: string }[] = [
  { key: "qoder-cn", label: "国内版 qoder-cn" },
  { key: "qoder-global", label: "国际版 qoder-global" },
];

export interface QoderQuotaLimits {
  reserveCredits: number;
  dailyTokenLimit: number;
  dailyCreditLimit: number;
  modelDailyTokenLimit: number;
}

export function QoderQuotaGuardCard({ guardWrite }: { guardWrite?: () => boolean }) {
  const [scope, setScope] = useState<Scope>("qoder-cn");
  const [quota, setQuota] = useState<QoderGatewayQuotaView | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (next: Scope) => {
    setRefreshing(true);
    setError(null);
    try {
      setQuota(await api.qoderGatewayQuota(next));
    } catch (e) {
      setError(api.asError(e));
      setQuota(null);
    } finally {
      setRefreshing(false);
    }
  }, []);

  useEffect(() => {
    void load(scope);
  }, [scope, load]);

  async function onRefresh() {
    await load(scope);
  }

  /**
   * 保存四条阈值：读回当前 Qoder 网关配置 → 合并阈值 → 整体序列化保存。
   * 与旧 QoderApiServicePage.persist 的合并口径一致（保留端口 / 开关 / 其余字段），
   * 保存后 Qoder 兼容监听重启，统一网关 Qoder 命名空间中继读同一份共享状态。
   */
  async function onSave(limits: QoderQuotaLimits) {
    if (guardWrite && !guardWrite()) return;
    setSaving(true);
    try {
      const raw = await api.getQoderGatewayConfig();
      const config = normalizeQoderGatewayConfig(raw);
      const merged = { ...config, ...limits };
      await api.saveQoderGatewayConfig(toQoderGatewayConfigRaw(merged));
      await load(scope);
      toast.success("Qoder 限额护栏已保存");
    } catch (e) {
      toast.error("Qoder 限额护栏保存失败", { description: api.asError(e) });
    } finally {
      setSaving(false);
    }
  }

  return (
    <div data-role="qoder-quota-guard-card">
      <div
        className="v7-gw-models-head"
        style={{ display: "flex", alignItems: "center", gap: 10, flexWrap: "wrap", marginBottom: 10 }}
      >
        <span className="tiny" style={{ fontWeight: 600 }}>区域</span>
        <div className="seg" role="group" aria-label="Qoder 护栏区域">
          {QODER_QUOTA_SCOPES.map((s) => (
            <button
              key={s.key}
              type="button"
              className={scope === s.key ? "on" : ""}
              data-act={`qoder-quota-scope|${s.key}`}
              aria-pressed={scope === s.key}
              onClick={() => setScope(s.key)}
            >
              {s.label}
            </button>
          ))}
        </div>
        <span className="tiny">
          护栏记账与统一网关 Qoder 命名空间共用同一运行态；阈值保存会重启 Qoder 兼容监听。
        </span>
      </div>
      {error ? (
        <section className="card">
          <div className="empty">
            <h3>限额护栏加载失败</h3>
            <p>{error}</p>
          </div>
        </section>
      ) : (
        <QoderQuotaGuard
          quota={quota}
          refreshing={refreshing}
          saving={saving}
          onRefresh={onRefresh}
          onSave={onSave}
        />
      )}
    </div>
  );
}
