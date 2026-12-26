// cc-switch AppGlyph 的替身：复用本项目「工作流 B」的 AppGlyph（品牌色块 + 首字母）。
import { AppGlyph as BaseGlyph } from "../../manager/AppGlyph";

interface AppGlyphProps {
  app: string;
  size?: number;
  badge?: "terminal" | "desktop";
  badgeClassName?: string;
  className?: string;
}

export function AppGlyph({ app, size = 16, className }: AppGlyphProps) {
  return (
    <span className={className} aria-hidden="true" data-app-glyph={app}>
      <BaseGlyph app={app} size={size} />
    </span>
  );
}
