/**
 * 应用级设置页（IR-1 M-10 / §4.11）—— WorkBuddy / Trae / Qoder 三平台共用同一份 UI。
 *
 * ## 页面只保留 4 组应用级内容
 *
 * 1. 外观（主题 / 语言 / 紧凑 / 快捷键）与启动、更新、作用域可见性等应用框架偏好
 *    —— 复用 `AppSettingsGroups`（与顶栏 ⚙ 全局设置抽屉同一份实现）；
 * 2. 去向说明卡片：旧产品设置分区迁往的新目的地，点击直达；
 * 3. 备份与恢复（导出 / 导入 / 自动备份）—— `BackupSection`；
 * 4. 版本与关于信息随「启动与更新」组一起呈现。
 *
 * 旧的 10 个产品设置分区（account / checkin / schedule / client / network / cli /
 * diagnostics / logs / plugins / backup）**不在本页渲染**；旧深链 `?section=<old>`
 * 由 `relocateLegacySection` 映射到新目的地并重定向，保留作用域、其它 query 与 hash。
 */

import { Link, Navigate, useLocation, useSearchParams } from "react-router-dom";
import { ArrowRight } from "lucide-react";

import { ScopeChip, scopeLabel } from "@/components/scope-chip";
import { AppSettingsGroups } from "@/components/app-settings";
import { BackupSection } from "@/components/settings/backup-section";
import {
  relocateLegacySection,
  RELOCATION_ENTRIES,
} from "@/lib/settings-relocation";
import {
  DESTINATION_LABEL_KEY,
  type Product,
} from "@/lib/platforms/registry";
import { scopedRedirectTarget, scopeOf, type Scope } from "@/lib/scope";
import type { Region } from "@/lib/types";
import { useT } from "@/lib/i18n";
import type { TranslationKey } from "@/locales/zh";

interface AppLevelSettingsPageProps {
  product: Product;
  region: Region;
}

/** 旧分区标签文案键（与 `settings-subnav.tsx` 旧 id 一一对应，仅供映射 / 展示引用）。 */
function legacyLabelKey(legacy: string): TranslationKey {
  return `settings.subnav.${legacy}` as TranslationKey;
}

export function AppLevelSettingsPage({ product, region }: AppLevelSettingsPageProps) {
  const t = useT();
  const location = useLocation();
  const [searchParams] = useSearchParams();
  const scope: Scope = scopeOf(product, region);

  /**
   * 旧深链重定向：`?section=<old>` 映射到新目的地后 `replace` 跳转。
   * 备份 / 恢复留在本页；未知 section 不重定向（fail-closed 落到设置页默认视图）。
   */
  const relocated = relocateLegacySection(searchParams.get("section"));
  if (relocated && relocated !== "settings") {
    return (
      <Navigate
        to={scopedRedirectTarget(scope, relocated, location.search, location.hash)}
        replace
      />
    );
  }

  return (
    <div className="mx-auto min-w-0 w-full max-w-[1240px] px-7 pt-[26px] pb-[60px]">
      <header className="mb-5 flex items-start gap-4">
        <div className="min-w-0">
          <h1 className="text-[28px] font-[640] tracking-[-0.02em]">
            {t("settings.page.title", { scope: scopeLabel(t, scope) })}
          </h1>
          <p className="mt-1.5 text-[12.5px] text-muted-foreground">
            {t("pageHead.settings")}
          </p>
        </div>
        <div className="grow" />
        <ScopeChip scope={scope} />
      </header>

      <main className="min-w-0 flex-1 space-y-4">
        {/* 应用框架偏好：语言 / 外观 / 快捷键 / 启动 / 授权 / 更新 / 作用域可见性 / 积分刷新。 */}
        <AppSettingsGroups variant="card" />

        {/* 去向说明：旧产品设置分区迁往的新目的地，点击直达。 */}
        <section
          aria-label={t("settings.relocation.title")}
          className="rounded-[10px] border border-border bg-card px-3.5 py-3"
        >
          <p className="text-[13px] font-[640]">{t("settings.relocation.title")}</p>
          <p className="mt-0.5 text-[12px] text-muted-foreground">
            {t("settings.relocation.description")}
          </p>
          <ul className="mt-2 grid gap-1.5 sm:grid-cols-2">
            {RELOCATION_ENTRIES.map((entry) => (
              <li key={entry.legacy}>
                <Link
                  to={scopedRedirectTarget(scope, entry.dest, "", "")}
                  className="flex items-center gap-2 rounded-md px-2 py-1.5 text-[12.5px] hover:bg-muted/60"
                >
                  <span className="grow">{t(legacyLabelKey(entry.legacy))}</span>
                  <span className="text-muted-foreground">{t(DESTINATION_LABEL_KEY[entry.dest])}</span>
                  <ArrowRight className="size-3.5 text-muted-foreground" aria-hidden="true" />
                </Link>
              </li>
            ))}
          </ul>
        </section>

        {/* 备份与恢复：导出 / 导入 / 自动备份，应用级能力保留可用。 */}
        <BackupSection />
      </main>
    </div>
  );
}
