import { useShallow } from "zustand/react/shallow";
import type { ReactNode } from "react";

import { useT } from "@/lib/i18n";
import { sectionsForDestination, type PlatformPluginDestination } from "@/lib/platforms/feature-plugin";
import { getPlatformFeaturePlugin } from "@/plugins/platforms";
import { Icon, PageHead } from "./ui";
import { useV4Store } from "./store";
import { platformSectionNode } from "./PlatformSections";

export interface GenericSection {
  id: string;
  label: string;
  node: ReactNode;
}

const PLATFORMS = [
  { product: "workbuddy" as const, name: "WorkBuddy", short: "WB", features: 17 },
  { product: "trae" as const, name: "Trae", short: "TR", features: 10 },
  { product: "qoder" as const, name: "Qoder", short: "QD", features: 6 },
];

const DEST_LABEL: Record<string, string> = { config: "配置与接入", automation: "自动化", trust: "隐私与安全" };

export function PlatformDestinationTabs({
  dest, generic, title, subtitle, eyebrow, anno, actions,
}: {
  dest: PlatformPluginDestination;
  generic: GenericSection[];
  title: string;
  subtitle: string;
  eyebrow?: ReactNode;
  anno?: ReactNode;
  actions?: ReactNode;
}) {
  const t = useT();
  const store = useV4Store(useShallow((s) => ({ set: s.set, v4Tabs: s.v4Tabs, anno: s.anno })));

  const platforms = PLATFORMS.map((platform) => ({
    ...platform,
    plugin: getPlatformFeaturePlugin(platform.product),
    sections: sectionsForDestination(getPlatformFeaturePlugin(platform.product), dest),
  })).filter((platform) => platform.sections.length > 0);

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
    store.set({ v4Tabs: { ...store.v4Tabs, [dest]: key } });
  }

  const sectionItems = isGeneric
    ? generic.map((g) => ({ key: `gen:${g.id}`, label: g.label }))
    : (activePlatform?.sections ?? []).map((s) => ({ key: `p:${activePlatform?.product}:${s.id}`, label: t(s.labelKey) }));

  const annoText = typeof anno === "string" ? anno : undefined;

  return (
    <div data-role={`${dest}-page`} data-destination={dest}>
      <PageHead
        eyebrow={eyebrow}
        anno={store.anno ? annoText : undefined}
        title={title}
        subtitle={subtitle}
        actions={actions}
      />

      {!isGeneric && activePlatform ? (
        <div className="v4-plugin-hero" data-role="plugin-contrib">
          <div className="v4-plugin-mark">{activePlatform.short}</div>
          <div style={{ minWidth: 0, flex: "1 1 260px" }}>
            <b>{activePlatform.name} 平台插件 <span className="chip ok">已注册</span> <span className="chip outline">页内平台分类</span></b>
            <small>由平台插件向「{DEST_LABEL[dest]}」页贡献本平台分区；只在页内按平台切换，不接管整个目的地，也不作为全局上下文。</small>
          </div>
          <div className="v4-hero-meta">
            <span className="v4-status-pill"><i />{activePlatform.features} 项 ready</span>
            <span className="chip outline mono">features[] · platform tab</span>
          </div>
        </div>
      ) : (
        <div className="v4-plugin-hero" data-role="generic-contrib">
          <div className="v4-plugin-mark">内核</div>
          <div style={{ minWidth: 0, flex: "1 1 260px" }}>
            <b>通用能力 <span className="chip ok">跨平台常驻</span> <span className="chip outline">内核提供</span></b>
            <small>与平台无关的「{DEST_LABEL[dest]}」能力：所有平台共享同一份内核实现，默认聚合展示，不需要先选平台。</small>
          </div>
          <div className="v4-hero-meta">
            <span className="v4-status-pill"><i />{generic.length} 项通用分区</span>
            <span className="chip outline mono">core · generic</span>
          </div>
        </div>
      )}

      <div className="v4-subnav" data-role="v4-subnav">
        <div className="v4-subgroup" data-role="nav-group-platforms">
          <div className="v4-subcap"><span>平台设置 · 页内分类</span><span className="chip outline">只列有贡献的平台</span></div>
          <div className="v4-subtabs" role="tablist" aria-label="页内平台分类">
            {platforms.map((p) => (
              <button
                key={p.product}
                type="button"
                className="v4-subtab"
                role="tab"
                aria-selected={!isGeneric && activePlatform?.product === p.product}
                data-plugin-tab={p.product}
                data-act={`v4-platform|${dest}:${p.product}`}
                onClick={() => select(`p:${p.product}:${p.sections[0].id}`)}
              >
                <span className="dot-mini" /><span>{p.name}</span><span className="chip-count">{p.sections.length}</span>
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
            <span>{isGeneric ? "通用能力分区" : `${activePlatform?.name ?? ""} · 分区`}</span>
            <span className="chip">{isGeneric ? "内核常驻" : "平台插件贡献"}</span>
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
        <div data-role="platform-section" data-plugin={activePlatform.product} data-section={activeSection.id}>
          {platformSectionNode(activePlatform.product, dest, activeSection.id) ?? <FallbackSection component={activeSection.component} />}
        </div>
      ) : null}

      {isGeneric && genericActive ? (
        <div data-role="generic-section" data-section={genericActive.id}>
          {genericActive.node}
        </div>
      ) : null}
    </div>
  );
}

function FallbackSection({ component: Component }: { component: React.ComponentType }) {
  return (
    <div className="v4-fallback-section">
      <div className="notice"><Icon name="info" size={13} /> 该分区由平台插件声明，当前复用现有组件渲染。</div>
      <Component />
    </div>
  );
}
