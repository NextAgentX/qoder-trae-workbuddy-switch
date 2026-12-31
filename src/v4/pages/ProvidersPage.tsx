import { ProvidersTab } from "../features/providers/ProvidersTab";
import { FusionProvidersPanel } from "../features/fusion/providers/FusionProvidersPanel";

/**
 * 供应商（v13）：从统一网关子导航迁入左侧「连接」分组的独立页面。
 * 页头 = 连接 · 供应商 + 本页说明；正文沿用 ProvidersTab（真实 API：provider presets / provider 列表 / 测试 / 拉取模型 / 启停 / 删除）。
 */
export function ProvidersPage() {
  return (
    <div data-role="providers-page" data-v13="providers">
      <ProvidersTab>
        <FusionProvidersPanel />
      </ProvidersTab>
    </div>
  );
}
