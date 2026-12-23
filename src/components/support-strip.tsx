import { Coffee, ExternalLink, Heart, Star } from "lucide-react";

import { DonateQrGrid } from "@/components/donate-qr-grid";
import { IFDIAN_URL } from "@/lib/donate";
import { useT } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { GITHUB_REPOSITORY_URL, openReleaseUrl } from "@/lib/update";

/**
 * 「支持作者」卡 —— 升级弹窗里**唯一**的变现元素。
 *
 * ## 为什么现在是「卡 + 两张码」，而不是一行入口
 *
 * 第一版只放了一行文字入口，实际看下来**不够明显**（用户反馈）。升级弹窗里能拿来
 * 做转化的窗口只有两段：下载中的等待、装好待重启的几秒。入口藏在一行灰字里，
 * 等于没有。
 *
 * 现在把两张收款码直接摆出来（`DonateQrGrid compact`，118px / 张），右侧给标题、
 * 「更新完全免费」的徽标与两个不扫码的去处（爱发电 / Star）。仍然是**一张卡**，
 * 不是三块广告：二维码与文案共用一张浅色底，视觉重量压在「支持」这一件事上。
 *
 * ## 为什么在 `available` / `downloading` / `ready`
 *
 * - `available`：还没点「立即升级」时就能看到（用户 2026-12-15 明确要求），位置在
 *   版本说明**上方**，与下载中同一位置；说明仍完整可读，只是整体下移；
 * - `downloading`：等待是纯死时间，且弹窗不可关闭，注意力天然在这里；
 * - `ready`：更新已装好，是「它确实帮到我了」的好感峰值。
 *
 * `error` 不放：失败时谈钱是冒犯，也解决不了问题。
 *
 * ## 文案第一句必须是「更新完全免费」
 *
 * 徽标与说明都先讲免费：不打赏不影响任何功能，也不影响更新。这句话不写清楚，
 * 下载中出现的收款码就会被读成「不付钱是不是会卡住」。这是本组件存在的前提。
 */
export function SupportStrip({ className }: { className?: string }) {
  const t = useT();

  return (
    <div
      data-support-strip
      className={cn("rounded-xl border border-primary-25 bg-primary-5 p-3", className)}
    >
      <div className="flex gap-3.5">
        {/* 两张码：与完整打赏弹窗共用 `DonateQrGrid`（大图 / 小图两档，唯一实现）。 */}
        <div className="shrink-0">
          <DonateQrGrid compact />
        </div>
        <div className="flex min-w-0 flex-1 flex-col justify-center text-center">
          <div className="flex flex-wrap items-center justify-center gap-x-2 gap-y-1">
            <Heart className="size-4 shrink-0 text-rose-500" aria-hidden="true" />
            <span className="truncate text-[13px] font-semibold text-foreground">
              {t("wbSettings.support.title")}
            </span>
            <span className="shrink-0 rounded-full bg-primary-10 px-2 py-0.5 text-[10px] font-medium text-primary">
              {t("wbSettings.support.badge")}
            </span>
          </div>
          <p className="mt-1.5 text-[11.5px] leading-relaxed text-muted-foreground">
            {t("wbSettings.support.desc")}
          </p>
          <div className="mt-2.5 flex flex-wrap items-center justify-center gap-2">
            <button
              type="button"
              onClick={() => void openReleaseUrl(IFDIAN_URL)}
              className="flex items-center gap-1.5 rounded-md border border-border bg-background/60 px-2.5 py-1 text-[11.5px] font-medium text-muted-foreground transition-colors hover:border-primary-40 hover:text-foreground"
            >
              <Coffee className="size-3 shrink-0 text-rose-500" aria-hidden="true" />
              {t("wbSettings.donate.ifdianCta")}
              <ExternalLink className="size-3 shrink-0 opacity-60" aria-hidden="true" />
            </button>
            <button
              type="button"
              onClick={() => void openReleaseUrl(GITHUB_REPOSITORY_URL)}
              className="flex items-center gap-1.5 rounded-md border border-border bg-background/60 px-2.5 py-1 text-[11.5px] font-medium text-muted-foreground transition-colors hover:border-primary-40 hover:text-foreground"
            >
              <Star className="size-3 shrink-0 text-amber-500" aria-hidden="true" />
              {t("wbSettings.donate.starCta")}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}