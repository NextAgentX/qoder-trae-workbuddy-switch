import { ExternalLink, Heart, Star } from "lucide-react";

import { Button } from "@/components/ui/button";
import { useT } from "@/lib/i18n";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { GITHUB_REPOSITORY_URL, openReleaseUrl } from "@/lib/update";
import { IFDIAN_URL } from "@/lib/donate";
import { DonateQrGrid } from "@/components/donate-qr-grid";

/**
 * 打赏入口：点击后弹出收款码。
 *
 * **两个入口共用这一个弹层**：顶栏 ⚙ 菜单项（`app-menu.tsx`）与侧栏底部
 * 「版本号上方」的整行按钮（`App.tsx` 的 `SidebarDonate`）。两个入口各自持有
 * 自己的 `open`，因此这个弹层只有一处实现（同款先例见「更新」弹层）。
 * 收款码本身与升级弹窗的紧凑支持卡共用 `DonateQrGrid`（大图 / 小图两档）。
 *
 * ## 为什么完整弹层仍保留大图
 *
 * 打赏是**低频**操作，侧栏 / 设置里不该长期摆一面收款码墙；但升级弹窗那张卡
 * 是刻意压到 118px 的紧凑档（见 `support-strip.tsx`）—— 需要更大、更好扫的码时
 * 再点开这个弹层。大图与紧凑档共用 `DonateQrGrid`，不是两套画法。
 *
 * ## 受控形态
 *
 * `open` / `onOpenChange` 由调用方驱动（顶栏 ⚙「全局设置」抽屉里的入口 / 侧栏底部入口）；
 * 本组件**不自带触发按钮**（与 `SkillManagerDialog` / `ClientSettingsDialog` 同构）。
 */
export function DonateDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const t = useT();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>{t("wbSettings.donate.title")}</DialogTitle>
          <DialogDescription>{t("wbSettings.donate.desc")}</DialogDescription>
        </DialogHeader>
        {/* 两张码的尺寸 / 白底 / `object-contain` 约束统一在 `DonateQrGrid` 里（大图档），
            升级弹窗的紧凑档也用它 —— 二维码只有一处渲染实现。 */}
        <DonateQrGrid />
        {/* ★ 爱发电：唯一「不扫码」的通道，做成**条状**而不是第三张码 ——
            它没有收款码图，硬塞进两列 grid 会破等高，且它的主页里本来就带支付入口。
            位置紧跟收款码：这是「已经决定掏钱」的人的第二选择（境外用户往往只有这一条路）。 */}
        <button
          type="button"
          onClick={() => void openReleaseUrl(IFDIAN_URL)}
          className="flex flex-wrap items-center justify-center gap-x-2 gap-y-1 rounded-lg border border-border bg-muted/30 px-3 py-2 text-[12.5px] leading-relaxed text-muted-foreground transition-colors hover:border-primary/40 hover:text-foreground"
        >
          <Heart className="size-3.5 shrink-0 text-rose-500" aria-hidden="true" />
          <span>{t("wbSettings.donate.ifdianLead")}</span>
          <span className="shrink-0 font-medium text-primary">
            {t("wbSettings.donate.ifdianCta")}
          </span>
        </button>
        {/* ★ Star 引导：放在两条打赏入口下方、动作条上方 —— 打开这个弹层的人正处在「愿意支持」
            的意愿峰值，而 Star 对他是**零成本**动作，转化率天然高于打赏。
            链接指向仓库首页（Star 按钮在那里），不直连 `/stargazers`（那是名单，不是动作）。 */}
        <button
          type="button"
          onClick={() => void openReleaseUrl(GITHUB_REPOSITORY_URL)}
          className="flex flex-wrap items-center justify-center gap-x-2 gap-y-1 rounded-lg border border-border bg-muted/30 px-3 py-2 text-[12.5px] leading-relaxed text-muted-foreground transition-colors hover:border-primary/40 hover:text-foreground"
        >
          <Star className="size-3.5 shrink-0 text-amber-500" aria-hidden="true" />
          <span>{t("wbSettings.donate.starLead")}</span>
          <span className="shrink-0 font-medium text-primary">{t("wbSettings.donate.starCta")}</span>
        </button>
        <DialogFooter className="sm:justify-between">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => void openReleaseUrl(GITHUB_REPOSITORY_URL)}
          >
            <ExternalLink className="size-4" aria-hidden="true" />
            {t("wbSettings.donate.repoHome")}
          </Button>
          <DialogClose asChild>
            <Button type="button" variant="outline" size="sm">
              {t("wbSettings.common.close")}
            </Button>
          </DialogClose>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
