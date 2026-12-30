import { PageHead } from "../ui";
import { useV4Store } from "../store";
import { ProvidersTab } from "../features/providers/ProvidersTab";
import { FusionProvidersPanel } from "../features/fusion/providers/FusionProvidersPanel";

/**
 * 供应商（v13）：从统一网关子导航迁入左侧「连接」分组的独立页面。
 * 页头 = 连接 · 供应商 + 本页说明；正文沿用 ProvidersTab（真实 API：provider presets / provider 列表 / 测试 / 拉取模型 / 启停 / 删除）。
 */
export function ProvidersPage() {
  const anno = useV4Store((s) => s.anno);
  return (
    <div data-role="providers-page" data-v13="providers">
      <PageHead
        eyebrow="连接"
        anno={anno ? "v13 · 供应商迁入左侧「连接」" : undefined}
        title="供应商"
        subtitle="上游供给：API Key / OAuth / 本机模型"
      />
      <ProvidersTab />
      <FusionProvidersPanel />
    </div>
  );
}