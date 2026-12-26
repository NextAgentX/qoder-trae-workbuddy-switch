// 工作流 B2 · 应用品牌图标（对齐 cc-switch components/shell/AppGlyph.tsx + APP_DISPLAY_NAME）。
// 应用筛选、列表行、阅读器头部统一使用：有官方 logo 的应用（AGENT_LOGOS）显示官方 logo 瓦片；
// 尚无官方 logo 的应用（如 Hermes / OpenClaw）与未知 provider 保留品牌色底 + 首字符兜底，绝不伪造外部图片。

import { memo } from "react";
import { AGENT_LOGOS } from "../../plugins/agent-logos";
import { APP_DISPLAY_NAME, isSessionAppId } from "./session-manager-utils";

/** 各应用品牌色（无官方 logo 时的兜底底色，与 manager.css 的 [data-app] 底色保持一致）。 */
export const APP_GLYPH_COLORS: Record<string, string> = {
  claude: "#d97757",
  codex: "#10a37f",
  opencode: "#6366f1",
  hermes: "#8b5cf6",
  gemini: "#4285f4",
  pi: "#0ea5e9",
  omp: "#f59e0b",
  grokbuild: "#0f172a",
  openclaw: "#ef4444",
  mcode: "#ec4899",
  kimi: "#111827",
  codebuddy: "#2563eb",
  dsh: "#0d9488",
  agy: "#8b5cf6",
  copilot: "#24292f",
  workbuddy: "#0ea5e9",
  zcode: "#16a34a",
  qoder: "#7c3aed",
};

export const APP_GLYPH_FALLBACK_COLOR = "#64748b";

export interface AppGlyphProps {
  app: string;
  /** 边长 px，默认 18。 */
  size?: number;
  className?: string;
  /** 无障碍标题；缺省用应用展示名。 */
  title?: string;
}

export const AppGlyph = memo(function AppGlyph({ app, size = 18, className, title }: AppGlyphProps) {
  const known = isSessionAppId(app);
  const label = known ? APP_DISPLAY_NAME[app] : app;
  const logoSrc = AGENT_LOGOS[app];

  if (logoSrc) {
    return (
      <span
        className={`sm-app-logo${className ? ` ${className}` : ""}`}
        data-app={app}
        data-logo={app}
        title={title ?? label}
        aria-hidden="true"
        style={{
          width: size,
          height: size,
          borderRadius: Math.max(4, Math.round(size * 0.28)),
        }}
      >
        <img src={logoSrc} alt="" draggable={false} loading="lazy" />
      </span>
    );
  }

  const initial = (label || app || "?").trim().charAt(0).toUpperCase();
  const color = APP_GLYPH_COLORS[app] ?? APP_GLYPH_FALLBACK_COLOR;
  return (
    <span
      className={`sm-app-glyph${className ? ` ${className}` : ""}`}
      data-app={app}
      title={title ?? label}
      aria-hidden="true"
      style={{
        width: size,
        height: size,
        fontSize: Math.max(9, Math.round(size * 0.58)),
        background: color,
      }}
    >
      {initial}
    </span>
  );
});