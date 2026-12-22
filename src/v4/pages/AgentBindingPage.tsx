import { useCallback, useState } from "react";

import type { AgentBindingsPayload } from "@/lib/api/agent-bindings";
import { PageHead } from "../ui";
import { AgentBindingTab } from "../features/agent-binding/AgentBindingTab";
import { AGENT_TARGET_COUNT, agentPageCount } from "../features/agent-binding/agent-binding-logic";

export function AgentBindingPage() {
  const [counts, setCounts] = useState<{ bound: number | null; drift: number }>({
    bound: null,
    drift: 0,
  });

  const handleBindingsLoaded = useCallback((payload: AgentBindingsPayload) => {
    const summary = agentPageCount(payload.bindings ?? []);
    setCounts({ bound: summary.bound, drift: summary.drift });
  }, []);

  return (
    <div data-role="agent-binding-page" data-v13="agent-binding">
      <PageHead
        eyebrow="连接"
        title="Agent 绑定"
        subtitle="把本机 Agent 指向网关的供应商命名空间"
        actions={
          <span className="chip outline" data-role="v13-ag-page-count">
            {`已绑定 ${counts.bound ?? "—"} / ${AGENT_TARGET_COUNT}${counts.drift > 0 ? ` · 漂移 ${counts.drift}` : ""}`}
          </span>
        }
      />
      <AgentBindingTab onBindingsLoaded={handleBindingsLoaded} />
    </div>
  );
}
