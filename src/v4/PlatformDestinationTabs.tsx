import { useShallow } from "zustand/react/shallow";
import { useState, type ReactNode } from "react";

import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import {
  agentsForDestination,
  sectionsForDestination,
  type PlatformFeaturePlugin,
  type PlatformPluginDestination,
} from "@/lib/platforms/feature-plugin";
import type { Product } from "@/lib/platforms/registry";
import { getPlatformFeaturePlugin } from "@/plugins/platforms";
import { AGENT_PLUGINS } from "./features/plugins/agent-plugins";
import { useAgentPluginStore } from "./features/plugins/useAgentPluginStore";
import { AgentLogo } from "./features/plugins/AgentLogo";
import { Icon, PageHead } from "./ui";
import { useV4Store } from "./store";
import { platformSectionNode } from "./PlatformSections";
import { RealPlatformSection } from "./RealPlatformSections";

export interface GenericSection {
  id: string;
  label: string;
  node: ReactNode;
}

const DEST_LABEL: Record<string, string> = { config: "配置与接入", automation: "自动化", trust: "隐私与安全" };

interface PlatformEntry {
  product: Product;
  name: string;
  plugin: PlatformFeaturePlugin | undefined;
  sections: ReturnType<typeof sectionsForDestination>;
}

/** 选择器 tab 文案：名称 + 分区数（放 title / aria-label，logo 不叠功能文字）。 */
function tabLabel(name: string, sectionCount: number): string {
  return `${name} · ${sectionCount} 个分区`;
}

export function PlatformDestinationTabs({
  dest, generic, title, subtitle, eyebrow, anno, actions, actionsForActive,
}: {
  dest: PlatformPluginDestination;
  generic: GenericSection[];
  title: string;
  subtitle: string;
  eyebrow?: ReactNode;
  anno?: ReactNode;
  actions?: ReactNode;
  /** 按当前选中的 Agent / 通用分区动态生成页头动作（如仅在「自动化规则」分区显示主按钮）。 */
  actionsForActive?: (activeKey: string | null) => ReactNode;
}) {
  const t = useT();
  const store = useV4Store(useShallow((s) => ({ set: s.set, v4Tabs: s.v4Tabs, anno: s.anno })));
  const enabled = useAgentPluginStore(useShallow((s) => s.enabled));
  // 分区切换动画节拍：不重挂载 DOM（保留分区内草稿 / 滚动），仅递增 tick，
  // 由 CSS 按奇偶交替 animation-name 重播入场动画。
  const [enterTick, setEnterTick] = useState(0);

  // 动态派生：列出所有声明了该目的地功能集、且未被关闭的 Agent 插件；
  // 只有真正贡献了分区的插件才进入选择器（关闭插件开关即消失，不造假分区）。
  const platforms: PlatformEntry[] = agentsForDestination(AGENT_PLUGINS, enabled, dest)
    .map((agent) => {
      const product = agent.id as Product;
      const plugin = getPlatformFeaturePlugin(product);
      const sections = sectionsForDestination(plugin, dest);
      return { product, name: agent.name, plugin, sections };
    })
    .filter((entry) => entry.sections.length > 0);

  const genericIds = generic.map((g) => g.id);
  let active: string | null = null;
  const saved = store.v4Tabs[dest];
  if (saved && saved.startsWith("gen:") && genericIds.includes(saved.slice(4))) {
    active = saved;
  } else if (saved && saved.startsWith("p:")) {
    const parts = saved.slice(2).split(":");
    const p = platforms.find((x) => x.product === parts[0]);
    if (p && p.sections.some((s) => s.id === parts[1])) active = saved;
  }
  if (!active) {
    const first = platforms[0];
    active = first ? `p:${first.product}:${first.sections[0].id}` : generic[0] ? `gen:${generic[0].id}` : null;
  }

  const isGeneric = Boolean(active?.startsWith("gen:"));
  const activeProduct = !isGeneric && active ? active.slice(2).split(":")[0] : null;
  const activeSectionId = !isGeneric && active ? active.slice(2).split(":")[1] : null;
  const activePlatform = platforms.find((p) => p.product === activeProduct) ?? null;
  const activeSection = activePlatform?.sections.find((s) => s.id === activeSectionId) ?? activePlatform?.sections[0] ?? null;
  const genericActive = generic.find((g) => `gen:${g.id}` === active) ?? generic[0];

  function select(key: string) {
    // 重复点击当前已激活分区：不回写 store、不递增 tick、不重播入场动画。
    if (active !== null && key === active) return;
    store.set({ v4Tabs: { ...store.v4Tabs, [dest]: key } });
    setEnterTick((n) => n + 1);
  }

  const sectionItems = isGeneric
    ? generic.map((g) => ({ key: `gen:${g.id}`, label: g.label }))
    : (activePlatform?.sections ?? []).map((s) => ({ key: `p:${activePlatform?.product}:${s.id}`, label: t(s.labelKey) }));

  const annoText = typeof anno === "string" ? anno : undefined;
  const headActions = actionsForActive ? actionsForActive(active) : actions;

  return (
    <div data-role={`${dest}-page`} data-destination={dest}>
      <PageHead
        eyebrow={eyebrow}
        anno={store.anno ? annoText : undefined}
        title={title}
        subtitle={subtitle}
        actions={headActions}
      />

      {!isGeneric && activePlatform ? (
        <div className="v4-plugin-hero" data-role="plugin-contrib">
          <AgentLogo id={activePlatform.product} size="card" title={activePlatform.name} />
          <div style={{ minWidth: 0, flex: "1 1 260px" }}>
            <b>{activePlatform.name} Agent 插件 <span className="chip ok">已注册</span> <span className="chip outline">Agent 分区</span></b>
            <small>由 {activePlatform.name} Agent 插件贡献「{DEST_LABEL[dest]}」分区；顶部 Agent 选择器只列有对应功能集的 Agent，不接管整个目的地，也不作为全局上下文。</small>
          </div>
          <div className="v4-hero-meta">
            <span className="v4-status-pill"><i />{activePlatform.sections.length} 项 ready</span>
            <span className="chip outline mono">features[] · platform tab</span>
          </div>
        </div>
      ) : (
        <div className="v4-plugin-hero" data-role="generic-contrib">
          <div className="v4-plugin-mark">内核</div>
          <div style={{ minWidth: 0, flex: "1 1 260px" }}>
            <b>通用能力 <span className="chip ok">对所有 Agent 生效</span> <span className="chip outline">内核提供</span></b>
            <small>与具体 Agent 无关的「{DEST_LABEL[dest]}」能力：所有 Agent 共享同一份内核实现，常驻可用，不需要先选 Agent。</small>
          </div>
          <div className="v4-hero-meta">
            <span className="v4-status-pill"><i />{generic.length} 项通用分区</span>
            <span className="chip outline mono">core · generic</span>
          </div>
        </div>
      )}

      <div className="v4-subnav" data-role="v4-subnav">
        <div className="v4-subgroup" data-role="nav-group-platforms">
          <div className="v4-subcap"><span>Agent</span><span className="chip outline">只列有对应功能集的 Agent</span></div>
          <div className="v4-subtabs" role="tablist" aria-label="Agent 选择">
            {platforms.map((p) => (
              <button
                key={p.product}
                type="button"
                className="v4-subtab"
                role="tab"
                aria-selected={!isGeneric && activePlatform?.product === p.product}
                title={tabLabel(p.name, p.sections.length)}
                aria-label={tabLabel(p.name, p.sections.length)}
                data-plugin-tab={p.product}
                data-act={`v4-platform|${dest}:${p.product}`}
                onClick={() => select(`p:${p.product}:${p.sections[0].id}`)}
              >
                <AgentLogo id={p.product} size="bar" title={tabLabel(p.name, p.sections.length)} />
                <span className="chip-count">{p.sections.length}</span>
              </button>
            ))}
            <button
              type="button"
              className="v4-subtab"
              role="tab"
              aria-selected={isGeneric}
              data-plugin-tab="generic"
              data-act={`v4-platform-generic|${dest}`}
              onClick={() => generic[0] && select(`gen:${generic[0].id}`)}
            >
              <span>通用能力</span>
            </button>
          </div>
        </div>
        <div className="v4-subgroup" data-role="nav-group-sections">
          <div className="v4-subcap">
            <span>{isGeneric ? "通用能力 · 常驻" : `${activePlatform?.name ?? ""} · ${DEST_LABEL[dest]}分区`}</span>
            <span className="chip">{isGeneric ? "对所有 Agent 生效" : "Agent 插件贡献"}</span>
          </div>
          <div className="v4-subtabs" role="tablist" aria-label="当前分组分区">
            {sectionItems.map((it) => (
              <button
                key={it.key}
                type="button"
                className="v4-subtab"
                role="tab"
                aria-selected={active === it.key}
                data-section-id={it.key.includes(":") ? it.key.split(":").slice(2).join(":") || it.key : it.key}
                data-act={`v4-tab|${dest}:${it.key}`}
                onClick={() => select(it.key)}
              >
                <span>{it.label}</span>
              </button>
            ))}
          </div>
        </div>
      </div>

      {!isGeneric && activePlatform && activeSection ? (
        <div
          data-role="platform-section"
          data-plugin={activePlatform.product}
          data-section={activeSection.id}
          data-enter={enterTick}
          data-enter-parity={enterTick % 2 === 0 ? "even" : "odd"}
        >
          {api.isDemoMode() ? (platformSectionNode(activePlatform.product, dest, activeSection.id) ?? <FallbackSection component={activeSection.component} />) : <RealPlatformSection product={activePlatform.product} dest={dest} sectionId={activeSection.id} />}
        </div>
      ) : null}

      {isGeneric && genericActive ? (
        <div
          data-role="generic-section"
          data-section={genericActive.id}
          data-enter={enterTick}
          data-enter-parity={enterTick % 2 === 0 ? "even" : "odd"}
        >
          {genericActive.node}
        </div>
      ) : null}
    </div>
  );
}

function FallbackSection({ component: Component }: { component: React.ComponentType }) {
  return (
    <div className="v4-fallback-section">
      <div className="notice"><Icon name="info" size={13} /> 该分区由 Agent 插件声明，当前复用现有组件渲染。</div>
      <Component />
    </div>
  );
}
