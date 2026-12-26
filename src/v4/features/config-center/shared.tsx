/**
 * 配置中心共用小组件：
 * - 开关（对齐 real-shared 的 `.switch` 样式与可访问性语义）；
 * - 客户端矩阵列头（官方 logo 瓦片 + 已启用计数，点一下整列启用 / 停用）——MCP 服务器与 Skills 共用。
 */
import { AgentLogo } from "../plugins/AgentLogo";
import "./config-center.css";

export function Switch({
  on,
  label,
  onChange,
  disabled,
}: {
  on: boolean;
  label: string;
  onChange: () => void;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      className={`switch ${on ? "on" : ""}`}
      data-write=""
      role="switch"
      aria-label={label}
      aria-checked={on}
      disabled={disabled}
      onClick={onChange}
    />
  );
}

/**
 * 矩阵列头（MCP 服务器 / Skills 共用）。
 *
 * 2026-12-24 用户反馈「客户端列头显示 logo」：不再用文字平铺 17 个客户端名（会把表格撑到横向溢出、
 * 服务器列被挤窄），改成 22px 官方 logo 瓦片（与 Agent 筛选条同一套；`hermes` 没有官方资源 →
 * `AgentLogo` 的 `fallback` 首字母瓦片兜底）。logo 下方是「已启用/总数」计数；
 * 整个列头是一个按钮，点一下对该列全部启用 / 全部停用（悬停 title 里带客户端名与配置路径）。
 */
export function ClientMatrixHead({
  app,
  label,
  path,
  available = true,
  enabledCount,
  total,
  busy = false,
  onToggle,
}: {
  app: string;
  label: string;
  path?: string;
  available?: boolean;
  enabledCount: number;
  total: number;
  busy?: boolean;
  onToggle: () => void;
}) {
  const allOn = total > 0 && enabledCount === total;
  const action = allOn ? "全部停用" : "全部启用";
  const hint = `${label} · 已启用 ${enabledCount}/${total} · 点击${action}${available ? "" : "（当前客户端不可用）"}${path ? `\n${path}` : ""}`;
  return (
    <th className={`mx-col${allOn ? " is-on" : ""}${available ? "" : " is-off"}`} scope="col">
      <button
        type="button"
        className="mx-col-btn"
        disabled={total === 0 || busy || !available}
        aria-label={`${action} ${label}（已启用 ${enabledCount}/${total}）`}
        title={hint}
        onClick={onToggle}
      >
        <AgentLogo id={app} size="bar" fallback={label} dimmed={!available} />
        <span className="mx-col-count">{busy ? "…" : `${enabledCount}/${total}`}</span>
      </button>
    </th>
  );
}