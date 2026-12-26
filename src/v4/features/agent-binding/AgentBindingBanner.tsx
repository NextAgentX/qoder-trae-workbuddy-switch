// §D Agent 绑定页顶部操作条（添加绑定 / 计数 chip / 校验全部 / 刷新）与网关停止横幅。
import { Icon } from "../../ui";
import { AGENT_TARGET_COUNT } from "./agent-binding-logic";

interface AgentBindingActionsProps {
  boundCount: number;
  driftCount: number;
  verifyingAll: boolean;
  hasBindings: boolean;
  refreshing: boolean;
  onAdd: () => void;
  onVerifyAll: () => void;
  onRefresh: () => void;
}

export function AgentBindingActions({
  boundCount,
  driftCount,
  verifyingAll,
  hasBindings,
  refreshing,
  onAdd,
  onVerifyAll,
  onRefresh,
}: AgentBindingActionsProps) {
  return (
    <>
      <button
        type="button"
        className="btn sm primary"
        data-role="ag-add-btn"
        onClick={onAdd}
        title="手动选择目标 Agent、供应商 / Agent 与模型并保存绑定"
      >
        <Icon name="plus" size={13} />
        添加绑定
      </button>
      <span className="chip outline" data-role="ag-count" title="已绑定 / 全部目标 · 漂移数">
        已绑定 {boundCount} / {AGENT_TARGET_COUNT}
        {driftCount > 0 ? ` · 漂移 ${driftCount}` : ""}
      </span>
      <button
        type="button"
        className={`btn sm${verifyingAll ? " is-busy" : ""}`}
        onClick={onVerifyAll}
        disabled={verifyingAll || !hasBindings}
        aria-busy={verifyingAll || undefined}
        title={hasBindings ? "校验全部已绑定 Agent" : "暂无绑定可校验"}
      >
        <Icon name="shield" size={13} />
        {verifyingAll ? "校验中…" : "校验全部"}
      </button>
      <button
        type="button"
        className={`btn sm${refreshing ? " is-busy" : ""}`}
        onClick={onRefresh}
        disabled={refreshing}
        aria-busy={refreshing || undefined}
      >
        <Icon name="refresh" size={13} />
        {refreshing ? "刷新中…" : "刷新"}
      </button>
    </>
  );
}

interface GatewayStoppedBannerProps {
  gwStarting: boolean;
  onStart: () => void;
}

export function GatewayStoppedBanner({ gwStarting, onStart }: GatewayStoppedBannerProps) {
  return (
    <div className="notice warn" data-role="ag-gw-stopped" style={{ marginBottom: 12 }}>
      <b>统一网关当前未运行</b>：绑定仍可写入 Agent 托管配置，但实际转发请求需先启动网关。
      <button
        type="button"
        className={`btn sm${gwStarting ? " is-busy" : ""}`}
        style={{ marginLeft: 8 }}
        disabled={gwStarting}
        aria-busy={gwStarting || undefined}
        onClick={onStart}
      >
        <Icon name="play" size={13} />
        {gwStarting ? "启动中…" : "启动网关"}
      </button>
    </div>
  );
}
