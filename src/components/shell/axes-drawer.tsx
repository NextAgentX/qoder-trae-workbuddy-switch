/**
 * 三轴说明抽屉（交互重设计 2026-12 §5 跨页原语）。
 *
 * 入口：账号空间菜单底部、工作区菜单底部、概览页头「三轴说明」、概览运行状态「为什么这样分？」、⌘K。
 * 用 Radix Dialog 组合：`role="dialog"` / `aria-modal` / Esc 关闭 / 焦点管理 / 背景滚动锁定由底层提供。
 *
 * ## a11y 约束（IR-1 m-10）
 *
 * Radix Dialog 要求**全抽屉只有一个 `DialogTitle` 与一个 `DialogDescription`**：
 * 每张轴卡的标题 / 问句改用普通语义标题（`h3` / `p`），不再重复挂 DialogTitle/Description。
 * 内容区自带独立滚动容器（`overflow-y-auto` + `max-h`），窄屏 / 矮窗口不裁切；
 * 宽度走 `dialog.tsx` 的 `max` 档位（~760px），不靠覆盖类抢基础样式。
 */
import { FolderCog, Plug, Users, type LucideIcon } from "lucide-react";

import {
  AXES,
  AXES_IS_PLUGINS,
  AXES_NOT_PLUGINS,
  closeAxesDrawer,
  useAxesDrawerOpen,
} from "@/lib/axes";
import { useT } from "@/lib/i18n";
import { Card } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";

/** 每根轴对应的图标（纯展示，不参与逻辑）。 */
const AXIS_ICONS: Record<(typeof AXES)[number]["id"], LucideIcon> = {
  data: Users,
  config: FolderCog,
  capability: Plug,
};

export function AxesDrawer() {
  const t = useT();
  const open = useAxesDrawerOpen();

  return (
    <Dialog open={open} onOpenChange={(next) => (next ? undefined : closeAxesDrawer())}>
      <DialogContent width="max" flush className="axes-drawer-content">
        <div className="axes-drawer-scroll flex max-h-[calc(100dvh-12vh)] flex-col gap-5 overflow-y-auto p-5 sm:p-6">
          <DialogHeaderBlock />
          <div className="grid gap-3 md:grid-cols-3">
            {AXES.map((axis) => {
              const Icon = AXIS_ICONS[axis.id];
              return (
                <Card key={axis.id} className="flex flex-col gap-2.5 p-4">
                  <div className="flex items-center gap-2.5">
                    <span className="grid size-8 shrink-0 place-items-center rounded-[10px] bg-muted text-muted-foreground">
                      <Icon className="size-4" />
                    </span>
                    <h3 className="text-[13.5px] font-[640] leading-tight">{t(axis.titleKey)}</h3>
                  </div>
                  <p className="text-[12.5px] leading-relaxed">{t(axis.questionKey)}</p>
                  <ul className="flex flex-col gap-1.5">
                    {axis.rules.map((rule) => (
                      <li
                        key={rule.labelKey}
                        className="flex items-start gap-2 text-[12.5px] text-foreground/80"
                      >
                        <span className="mt-[7px] size-1 shrink-0 rounded-full bg-muted-foreground/50" />
                        {t(rule.labelKey)}
                      </li>
                    ))}
                  </ul>
                  <p className="mt-auto pt-1 text-[11.5px] text-muted-foreground">{t(axis.locationKey)}</p>
                </Card>
              );
            })}
          </div>

          <div className="grid gap-3 md:grid-cols-2">
            <Card className="flex flex-col gap-2 p-4">
              <p className="text-[13px] font-[640]">{t(AXES_NOT_PLUGINS.titleKey)}</p>
              <ul className="flex flex-col gap-1.5">
                {AXES_NOT_PLUGINS.items.map((item) => (
                  <li key={item} className="flex items-center gap-2 text-[12.5px] text-foreground/80">
                    <span className="size-1 shrink-0 rounded-full bg-muted-foreground/40" />
                    {t(item)}
                  </li>
                ))}
              </ul>
            </Card>
            <Card className="flex flex-col gap-2 p-4">
              <p className="text-[13px] font-[640]">{t(AXES_IS_PLUGINS.titleKey)}</p>
              <ul className="flex flex-col gap-1.5">
                {AXES_IS_PLUGINS.items.map((item) => (
                  <li key={item} className="flex items-center gap-2 text-[12.5px] text-foreground/80">
                    <span className="size-1 shrink-0 rounded-full bg-primary/60" />
                    {t(item)}
                  </li>
                ))}
              </ul>
            </Card>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

/** 抽屉页头（全抽屉唯一的标题 + 一句说明）。 */
function DialogHeaderBlock() {
  const t = useT();
  return (
    <div className="flex flex-col gap-1.5">
      <DialogTitle className="text-[16px] font-[640]">{t("axes.title")}</DialogTitle>
      <DialogDescription className="text-[12.5px] leading-relaxed">
        {t("axes.description")}
      </DialogDescription>
    </div>
  );
}
