import { useLocation, useNavigate, useParams } from "react-router-dom";
import { Construction } from "lucide-react";

import { ScopeChip, scopeLabel } from "@/components/scope-chip";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import { useT } from "@/lib/i18n";
import {
  DESTINATION_LABEL_KEY,
  IR_PHASE_BY_DEST,
  destinationOfLegacyPath,
  platformDescriptor,
  platformOfPath,
  type Destination,
} from "@/lib/platforms/registry";
import { scopeOf } from "@/lib/scope";
import { useScope } from "@/lib/use-scope";

/**
 * IR-1 尚未落地目的地的**结构化占位空态**（交互重设计 2026-12 §9 迁移分期）。
 *
 * ## 为什么需要它
 *
 * IR-1 只落地壳层与三轴上下文；路由 / 隐私与安全（IR-2）、配置与接入（IR-3）、
 * 扩展 / 自动化（IR-4）的业务页面还没实现。导航与旧深链必须可达且不 404 ——
 * 本页承接这些目的地，讲清「将在哪一期落地」，并给出返回概览的出口。
 *
 * ⚠️ 本页**不加载任何数据**，也不渲染计数：报告编出来的「0」等于臆造（§3.5）。
 * 已落地目的地不会走到本页（`SCOPED_ROUTES` 各自映射真实组件）。
 */
export default function IrPlaceholderPage() {
  const t = useT();
  const navigate = useNavigate();
  const location = useLocation();
  const params = useParams<{ scope: string; dest: string }>();

  const product = platformOfPath(location.pathname);
  const [region] = useScope(product);
  const scope = scopeOf(product, region);
  const productLabel = t(platformDescriptor(product).labelKey);

  /* 路由段 → 目的地；非法段回落旧路径映射，仍不认识则回概览（fail-closed）。 */
  const dest = (params.dest ??
    destinationOfLegacyPath(location.pathname) ??
    "overview") as Destination;
  const phase = IR_PHASE_BY_DEST[dest];
  const title = t(DESTINATION_LABEL_KEY[dest]);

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

      <Card className="gap-0 py-0">
        <EmptyState
          icon={Construction}
          title={title}
          description={
            phase
              ? t(`ir.placeholder.phase.${phase}` as const)
              : t("ir.placeholder.fallback")
          }
          action={
            <Button
              variant="outline"
              size="sm"
              data-readonly-safe
              onClick={() => navigate(`/s/${scope}/overview`)}
            >
              {t("ir.placeholder.back")}
            </Button>
          }
        />
      </Card>
    </div>
  );
}
