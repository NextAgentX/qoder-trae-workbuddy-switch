// 扩展页（v13 原型 1:1 对齐；2026-12-24 用户指示：Agent 之间不再分隔）。
// 原型依据：docs/prototype/iteration-2026-12-v13.html 第 11006–11044 行 v10ViewPlugins。
// 两个顶层 tab：Agent 插件（20 张统一大卡，不再分组，见 features/plugins/PluginsAgentTab）
// 与功能插件（按用途筛选，见 features/plugins/FunctionPluginsTab）。
// 开关状态由 features/plugins/useAgentPluginStore 持久化，不修改 src/v4/store.ts。

import { useState } from "react";
import { useShallow } from "zustand/react/shallow";

import { PageHead, SegTabs } from "../ui";
import { PluginsAgentTab } from "../features/plugins/PluginsAgentTab";
import { FunctionPluginsTab, FUNCTION_PLUGIN_COUNT } from "../features/plugins/FunctionPluginsTab";
import { AGENT_PLUGINS } from "../features/plugins/agent-plugins";
import { useAgentPluginStore } from "../features/plugins/useAgentPluginStore";
import { FusionPluginsWorkbench } from "../features/fusion/plugins/FusionPluginsWorkbench";
import { ImportLinkConfirmCard } from "../features/fusion/import-link/ImportLinkConfirmCard";
import "./v4-owned-pages.css";

type PluginPageTab = "platform" | "functions";

export function PluginsPage() {
  const [tab, setTab] = useState<PluginPageTab>("platform");
  const enabled = useAgentPluginStore(useShallow((s) => s.enabled));

  const onN = AGENT_PLUGINS.filter((p) => enabled[p.id] !== false).length;
  // 全部 Agent 同一口径：只计真实已接通 / 可用的（planned 适配位不呈现为可用，v14 口径）。
  const apiN = AGENT_PLUGINS.filter((p) => enabled[p.id] !== false && p.api2).length;
  const chkN = AGENT_PLUGINS.filter((p) => enabled[p.id] !== false && p.checkin).length;
  const functionsN = FUNCTION_PLUGIN_COUNT;

  return (
    <div data-role="plugins-page">
      <PageHead
        eyebrow="安全与扩展"
        title="扩展"
        subtitle="所有 Agent 都是插件，功能集不同；开关立即生效。"
        actions={
          <>
            <span
              className={`chip ${onN === 20 ? "ok" : onN === 0 ? "warn" : "outline"}`}
              data-role="agent-plugin-count"
            >
              Agent 插件 {onN} / 20 已打开
            </span>
            <span className="chip outline" data-role="agent-plugin-summary">
              {apiN} 个提供 2API · {chkN} 个支持签到
            </span>
          </>
        }
      />
      <div style={{ marginBottom: 12 }}>
        <SegTabs
          tabs={[
            { id: "platform", label: `Agent 插件 ${onN} / 20` },
            { id: "functions", label: `功能插件 ${functionsN}` },
          ]}
          active={tab}
          onSelect={(v) => setTab(v as PluginPageTab)}
          actPrefix="plugin-page-tab"
        />
      </div>
      {tab === "platform" ? <PluginsAgentTab /> : <FunctionPluginsTab />}
      <FusionPluginsWorkbench />
      <ImportLinkConfirmCard />
    </div>
  );
}
