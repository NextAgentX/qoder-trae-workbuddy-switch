import { useT } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { TranslationKey } from "@/locales/zh";
import donateAlipay from "@/assets/donate-alipay.jpg";
import donateWechat from "@/assets/donate-wechat.png";

/**
 * 打赏渠道。收款码随前端产物一起打包（`src/assets/`，由 Vite 处理 base 路径），
 * 因此桌面端与 webui、以及 GitHub Pages 演示都能正常显示，不依赖外部图床。
 */
const DONATE_CHANNELS: { key: string; nameKey: TranslationKey; image: string }[] = [
  { key: "wechat", nameKey: "wbSettings.donate.wechat", image: donateWechat },
  { key: "alipay", nameKey: "wbSettings.donate.alipay", image: donateAlipay },
];

/**
 * 两张收款码 —— **全仓唯一的二维码渲染实现**。
 *
 * 两处消费方：
 * - `donate-dialog.tsx`（`compact=false`）：完整打赏弹窗，`h-320` 的大图；
 * - `support-strip.tsx`（`compact=true`）：升级弹窗里的支持卡，`118px` 的小图。
 *
 * ## 为什么两处共用同一个组件
 *
 * 收款码是**外部资产 + 不可裁切**的强约束（裁掉边缘就扫不出来），一旦两处各写一份，
 * 迟早出现「大图能扫、小图被 `object-cover` 裁掉定位角」这类只在某一处复现的事故。
 * 尺寸差异只由 `compact` 切换，`object-contain` 永远是唯一画法。
 *
 * ## 为什么小图用白底
 *
 * 两张源图的像素尺寸不同（微信 425×422 / 支付宝 799×803），但都自带白色静区。
 * 深色主题下若用 `bg-muted` 托底，静区与背景的对比会让部分扫码器判定失败；
 * 小图直接给 `bg-white`，等于把静区补齐。
 */
export function DonateQrGrid({ compact = false }: { compact?: boolean }) {
  const t = useT();

  return (
    <div className={cn("grid grid-cols-2", compact ? "gap-2.5" : "gap-4")}>
      {DONATE_CHANNELS.map((channel) => (
        <figure key={channel.key} className={cn("flex flex-col", compact ? "gap-1" : "gap-2")}>
          <div
            className={cn(
              "flex items-center justify-center overflow-hidden rounded-lg border border-border",
              compact ? "size-[118px] bg-white" : "h-[320px] bg-muted/30",
            )}
          >
            <img
              src={channel.image}
              alt={t("wbSettings.donate.qrAlt", { name: t(channel.nameKey) })}
              className="h-full w-full object-contain"
            />
          </div>
          <figcaption
            className={cn(
              "text-center font-medium",
              compact ? "text-[10.5px] text-muted-foreground" : "text-sm",
            )}
          >
            {t(channel.nameKey)}
          </figcaption>
        </figure>
      ))}
    </div>
  );
}