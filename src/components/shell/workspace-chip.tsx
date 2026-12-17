/**
 * 顶栏左侧的**被动**工作区 chip（配置轴 · IDP-7）。
 *
 * ## 为什么是被动的
 *
 * 当前版本它只展示配置轴的绑定偏好（自动跟随 / 全局）；**不是运行时解析来源** ——
 * `cwdPrefix` / overlay 解析不依赖这里的状态，工作区 Profile 实际继承链解析属 IR-3。
 * 偏好只存本机 UI 偏好（localStorage），不写入工作区 Profile。
 */
import { Check, FolderCog, HelpCircle } from "lucide-react";

import { openAxesDrawer } from "@/lib/axes";
import { useT } from "@/lib/i18n";
import { useWorkspaceBinding, type WorkspaceBinding } from "@/lib/workspace-context";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

/** 绑定方式 → 菜单项文案键。 */
const MODE_LABEL_KEY: Record<WorkspaceBinding, "topbar.workspace.mode.auto" | "topbar.workspace.mode.global"> = {
  auto: "topbar.workspace.mode.auto",
  global: "topbar.workspace.mode.global",
};

export function WorkspaceChip() {
  const t = useT();
  const [binding, setBinding] = useWorkspaceBinding();

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="sm"
          /* 只读放行：工作区绑定是本机 UI 偏好（菜单项已标 safe），触发器一并放行。 */
          data-readonly-safe
          className="h-8 gap-2 rounded-[10px] px-2.5 text-[12.5px] text-foreground/80 hover:bg-foreground/[0.06] hover:text-foreground"
          aria-label={t("topbar.workspace.aria")}
        >
          <FolderCog className="size-3.5 text-muted-foreground" />
          <span className="truncate">
            {t("topbar.workspace.label")}
            <span className="mx-1 text-muted-foreground">·</span>
            {t("topbar.workspace.subtitle")}
            <span className="mx-1 text-muted-foreground">·</span>
            {t(MODE_LABEL_KEY[binding])}
          </span>
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-[260px]">
        <p className="px-2.5 py-1.5 text-[11.5px] leading-relaxed text-muted-foreground">
          {t("topbar.workspace.menuNote")}
        </p>
        <DropdownMenuSeparator />
        {(Object.keys(MODE_LABEL_KEY) as WorkspaceBinding[]).map((mode) => (
          <DropdownMenuItem
            key={mode}
            onClick={() => setBinding(mode)}
            className="gap-2"
            data-readonly-safe
          >
            <span className="grid size-4 shrink-0 place-items-center text-muted-foreground">
              {binding === mode ? <Check className="size-3.5" /> : null}
            </span>
            <span className="grow">{t(MODE_LABEL_KEY[mode])}</span>
          </DropdownMenuItem>
        ))}
        <DropdownMenuSeparator />
        <DropdownMenuItem onClick={openAxesDrawer} className="gap-2" data-readonly-safe>
          <HelpCircle className="size-3.5 text-muted-foreground" />
          <span className="grow">{t("topbar.workspace.axesLink")}</span>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
