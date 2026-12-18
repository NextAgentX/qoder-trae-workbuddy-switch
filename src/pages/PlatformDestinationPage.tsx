/**
 * 平台功能插槽目的地页（IR 目的地宿主）。
 *
 * 壳层不再为 `config / automation / trust / plugins / routing` 写死占位页：
 * 从当前路由推平台，向平台功能插件要该目的地下的分区贡献；
 * - 有贡献：渲染区块 tabs + 插件组件（如 WorkBuddy 的自动化 / 配置 / 信任 / 扩展）；
 * - 无贡献：回落到原 `IrPlaceholderPage`（IR-2/3/4 仍未实现的平台保持诚实空态）。
 *
 * 路由位置真值仍在 URL：`?section=<id>`（旧深链保留的原 query 可直接命中分区）。
 */

import { useLocation, useParams, useSearchParams } from "react-router-dom";

import { ScopeChip, scopeLabel } from "@/components/scope-chip";
import { SideSubnav, type SideSubnavItem } from "@/components/shell/side-subnav";
import { useT } from "@/lib/i18n";
import {
  DESTINATION_LABEL_KEY,
  destinationOfLegacyPath,
  platformDescriptor,
  platformOfPath,
  type Destination,
} from "@/lib/platforms/registry";
import {
  resolveActiveSection,
  sectionsForDestination,
} from "@/lib/platforms/feature-plugin";
import { scopeOf } from "@/lib/scope";
import { useScope } from "@/lib/use-scope";
import { getPlatformFeaturePlugin } from "@/plugins/platforms";
import IrPlaceholderPage from "@/pages/IrPlaceholderPage";

export default function PlatformDestinationPage() {
  const t = useT();
  const location = useLocation();
  const params = useParams<{ scope: string; dest: string }>();
  const [searchParams, setSearchParams] = useSearchParams();

  const product = platformOfPath(location.pathname);
  const [region] = useScope(product);
  const scope = scopeOf(product, region);
  const productLabel = t(platformDescriptor(product).labelKey);

  const dest = (params.dest ??
    destinationOfLegacyPath(location.pathname) ??
    "overview") as Destination;
  const plugin = getPlatformFeaturePlugin(product);
  const sections = sectionsForDestination(plugin, dest);

  if (sections.length === 0) {
    return <IrPlaceholderPage />;
  }

  const active = resolveActiveSection(sections, searchParams.get("section")) ?? sections[0];
  const title = t(DESTINATION_LABEL_KEY[dest]);
  const items: readonly SideSubnavItem[] = sections.map((section) => ({
    id: section.id,
    labelKey: section.labelKey,
  }));
  const ActiveSection = active.component;

  function onSelect(id: string) {
    const next = new URLSearchParams(searchParams);
    next.set("section", id);
    setSearchParams(next, { replace: true });
  }

  return (
    <div className="mx-auto flex w-full max-w-[1240px] flex-col gap-5 px-7 pt-[26px] pb-[60px]">
      <header className="flex items-start gap-4">
        <div className="min-w-0">
          <h1 className="text-[28px] font-[640] tracking-[-0.02em]">{title}</h1>
          <p className="mt-1.5 text-[12.5px] text-muted-foreground">
            {productLabel} · {scopeLabel(t, scope)}
          </p>
        </div>
        <div className="grow" />
        <ScopeChip scope={scope} />
      </header>

      <div className="flex min-w-0 flex-col gap-4 md:flex-row md:items-start md:gap-6">
        {sections.length > 1 ? (
          <SideSubnav
            active={active.id}
            items={items}
            onSelect={onSelect}
            ariaLabel={t("settings.subnav.aria")}
          />
        ) : null}
        <div className="min-w-0 flex-1 space-y-4" data-platform-destination={dest}>
          <ActiveSection />
        </div>
      </div>
    </div>
  );
}