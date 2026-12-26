// 官方品牌 logo 瓦片（v11 规格，spec §10）。
// 数据来自 ./agent-logos：14 SVG + 6 PNG data URI；其中豆包 / Trae 于 2026-12-21 按用户指示
// 改用官方应用图标（PNG，带约 9.8% 透明边距），由 plugins.css 按 data-logo 居中缩放 92%
// 使内容区（80.4% × 92% ≈ 74%）与其它带 13% 内边距的 logo 视觉体量一致。
// 白底圆角瓦片，深浅主题一致；关闭的插件置灰降透明。不使用 2 字母 monogram。

import { memo } from "react";

import { AGENT_LOGOS } from "./agent-logos";
import "./plugins.css";

/** 尺寸档（任务约定）：筛选条 22 / 日志行 17 / 紧凑卡 30 / 大卡与提示卡 38 / 空态 48。 */
export type AgentLogoSize = "bar" | "log" | "compact" | "card" | "empty";

const SIZE_PX: Record<AgentLogoSize, number> = {
  bar: 22,
  log: 17,
  compact: 30,
  card: 38,
  empty: 48,
};

export interface AgentLogoProps {
  /** Agent 插件 id（AGENT_PLUGINS[].id）。 */
  id: string;
  size?: AgentLogoSize;
  /** 关闭态：置灰 + 降透明。 */
  dimmed?: boolean;
  className?: string;
  /** 传入则作为 img alt / 容器 title；不传时装饰性隐藏。 */
  title?: string;
  /** 无官方 logo 的客户端（如 MCP 矩阵里的 hermes）兜底用的显示名：取首字母做文字瓦片，不传则照旧返回 null。 */
  fallback?: string;
}

export const AgentLogo = memo(function AgentLogo({
  id,
  size = "bar",
  dimmed = false,
  className,
  title,
  fallback,
}: AgentLogoProps) {
  const src = AGENT_LOGOS[id];
  const px = SIZE_PX[size];
  if (!src) {
    const letter = fallback?.trim().slice(0, 1).toUpperCase();
    if (!letter) return null;
    const fbCls = [
      "agp-logo",
      `agp-logo-${size}`,
      "agp-logo-text",
      dimmed ? "is-off" : "",
      className ?? "",
    ]
      .filter(Boolean)
      .join(" ");
    return (
      <span
        className={fbCls}
        style={{ width: px, height: px, borderRadius: Math.round(px * 0.28), fontSize: Math.round(px * 0.5) }}
        title={title}
        data-logo={id}
        aria-hidden={title ? undefined : true}
      >
        {letter}
      </span>
    );
  }
  const cls = [
    "agp-logo",
    `agp-logo-${size}`,
    dimmed ? "is-off" : "",
    className ?? "",
  ]
    .filter(Boolean)
    .join(" ");
  return (
    <span
      className={cls}
      style={{ width: px, height: px, borderRadius: Math.round(px * 0.28) }}
      title={title}
      data-logo={id}
      aria-hidden={title ? undefined : true}
    >
      <img src={src} alt={title ?? ""} draggable={false} loading="lazy" />
    </span>
  );
});
