/**
 * 四网关宿主 Registry 卡（P3 单网关内核）。
 *
 * 数据来自 `gateway_runtime_status`：桌面端读四个进程内 Runtime，webui 读
 * `/api/gateway/runtime-status`。本卡只读，不做启停；启停仍走各宿主的既有入口。
 */
import { useEffect, useState } from "react";

import { gatewayRuntimeStatus, type GatewayRuntimeStatus } from "@/lib/api/gateway";

const HOST_LABELS: Record<string, string> = {
  wb: "WorkBuddy",
  trae: "Trae",
  qoder: "Qoder",
  unified: "统一网关",
};

export function GatewayRuntimeCard() {
  const [status, setStatus] = useState<GatewayRuntimeStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let alive = true;
    setLoading(true);
    gatewayRuntimeStatus()
      .then((next) => {
        if (!alive) return;
        setStatus(next);
        setError(null);
      })
      .catch((reason: unknown) => {
        if (!alive) return;
        setError(reason instanceof Error ? reason.message : String(reason));
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
    };
  }, []);

  const running = status?.hosts.filter((host) => host.running).length ?? 0;
  const total = status?.hosts.length ?? 4;

  return (
    <section className="card" data-role="gw-runtime-card" style={{ marginTop: 12 }}>
      <div className="card-head">
        <h3>四宿主 Registry</h3>
        <span className="card-sub">独立端口 / 独立 Key 库 · 共享账本与观测</span>
        <span className="grow" />
        <span className={`chip ${running === total ? "ok" : running > 0 ? "warn" : "bad"}`}>
          {status ? `${running} / ${total} 运行中` : loading ? "读取中…" : "读取失败"}
        </span>
      </div>
      {error ? <div className="notice">宿主状态读取失败：{error}</div> : null}
      {status
        ? status.hosts.map((host) => (
            <div className="kv" key={host.namespace} data-role={`gw-host-${host.namespace}`}>
              <span className="k">{HOST_LABELS[host.namespace] ?? host.namespace}</span>
              <span className="v">
                <span className={`chip ${host.running ? "ok" : "bad"}`}>
                  {host.running ? "运行中" : "未运行"}
                </span>
                <span className="mono" style={{ marginLeft: 8 }}>
                  {host.addr ?? "—"}
                </span>
              </span>
            </div>
          ))
        : loading
          ? <div className="tiny">正在读取四个网关宿主…</div>
          : null}
      <div className="tiny" style={{ marginTop: 8 }}>
        单宿主失败不阻断其他宿主；端口与 Key 库保持隔离，账本 / 观测共享。
      </div>
    </section>
  );
}
