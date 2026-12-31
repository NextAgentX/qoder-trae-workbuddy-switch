/**
 * 应用根：单壳路由（P1）。
 *
 * 旧壳（`Layout` / 顶栏 / 侧栏 / 命令面板 / 旧页面）已按 Q1 在一轮发布观察后删除；
 * 本文件只保留三件事：
 *
 * 1. **唯一产品面**：`/v4/*` → `V4App`（页面各自 lazy，见 `v4/route-registry`）；
 * 2. **旧深链重定向**：`/s/:scope/:dest` 与旧扁平路径全部 `Navigate` / 纯映射到 v4，
 *    不 404、不渲染旧页面；
 * 3. **全局壳**：Tooltip Provider、Toast、首启风险确认、打赏引导、只读带拦截器、
 *    后端语言二次校正。这些与路由无关，必须挂在 Router 外/顶层统一提供。
 *
 * 悬浮窗（`?window=companion`）由 `main.tsx` 在挂载前分流到 `CompanionApp`，不经过这里。
 */
import { Suspense, lazy, useEffect, useState } from "react";
import {
  BrowserRouter,
  HashRouter,
  Navigate,
  Route,
  Routes,
  useLocation,
  useNavigate,
  useParams,
} from "react-router-dom";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { PageFallback } from "@/components/page-fallback";
import { LegalConsentDialog } from "@/components/legal-consent-dialog";
import { DonateDialog } from "@/components/donate-dialog";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { consumeDonatePrompt, DONATE_PROMPT_AT_LAUNCH, noteLaunch } from "@/lib/donate-prompt";
import { demoModeEnabled, pagesDemoHostingEnabled } from "@/lib/demo-mode";
import { applyBackendLocale, useT } from "@/lib/i18n";
import { installReadOnlyGuard, isReadOnlyActive } from "@/lib/readonly";
import { legacyV4RedirectTarget } from "@/v4/legacy-route";

const V4App = lazy(() => import("@/v4/V4App"));

/** `/s/:scope/:dest` → `/v4/:dest?platform=…`（保留原 query / hash）。 */
function LegacyScopedRedirect() {
  const { scope: rawScope, dest: rawDest } = useParams();
  const navigate = useNavigate();
  const location = useLocation();

  useEffect(() => {
    navigate(legacyV4RedirectTarget(rawScope, rawDest, location.search, location.hash), {
      replace: true,
    });
  }, [rawScope, rawDest, navigate, location.search, location.hash]);

  return <PageFallback />;
}

export default function App() {
  const Router = pagesDemoHostingEnabled ? HashRouter : BrowserRouter;
  const t = useT();
  /** 第三次启动时自动弹一次的打赏引导（关闭后不再自动出现）。 */
  const [donatePromptOpen, setDonatePromptOpen] = useState(false);

  /* P6 · B4 后端设置二次校正语言：首屏已按 localStorage 同步渲染，这里读回
     后端 `app_prefs.language`；仅当用户显式设置过（"zh" / "en"）才校正，
     空串 / 读不到偏好都不动当前语言（老用户行为零变化）。 */
  useEffect(() => {
    void api
      .getAppPrefs()
      .then((prefs) => {
        applyBackendLocale(prefs.language);
      })
      .catch(() => {});
  }, []);

  /* IR-1：只读带全局拦截器（捕获阶段；默认关，不拦任何交互）。
     白名单靠 `data-readonly-safe` 显式标记；导航 / tab / 筛选放行。
     旧壳删除后仍必须保留 —— 拦截器与路由无关，v4 页面同样需要它。 */
  useEffect(() => {
    const cleanup = installReadOnlyGuard(document, {
      isActive: () => isReadOnlyActive(),
      onBlocked: (action) => toast.warning(t("readonly.blocked", { action })),
    });
    return cleanup;
  }, [t]);

  useEffect(() => {
    /* 自动引导只在**桌面包**里数启动次数：
       - webui 每次刷新都会算一次「启动」 ⇒ 会把引导变成骚扰；
       - demo / 截图模式更不能自动弹，否则 README 截图会全部变成同一张打赏弹窗。 */
    if (demoModeEnabled || !api.isDesktop()) return;
    if (noteLaunch() < DONATE_PROMPT_AT_LAUNCH) return;
    void api
      .getAppPrefs()
      .then((prefs) => {
        // 风险确认还没通过 ⇒ 本次不弹，也**不消耗**「已提示」：下次启动还有机会。
        if (!(prefs.legal_consent_at > 0)) return;
        if (consumeDonatePrompt()) setDonatePromptOpen(true);
      })
      // 读不到偏好就安静跳过 —— 不在错误状态下再叠一张弹窗。
      .catch(() => {});
  }, []);

  return (
    <TooltipProvider delayDuration={250}>
      <Router>
        <Routes>
          <Route path="/" element={<Navigate to="/v4/overview" replace />} />
          <Route
            path="/v4/*"
            element={
              <Suspense fallback={null}>
                <V4App />
              </Suspense>
            }
          />
          {/* 旧深链：全部重定向到 v4，不 404、不渲染旧页面。 */}
          <Route path="/s/:scope/:dest" element={<LegacyScopedRedirect />} />
          <Route path="/aggregate" element={<Navigate to="/v4/accounts?platform=all" replace />} />
          <Route path="/overview" element={<Navigate to="/v4/overview" replace />} />
          <Route path="/credit-stats" element={<Navigate to="/v4/quota?tab=quota" replace />} />
          <Route path="/token-stats" element={<Navigate to="/v4/quota?tab=usage" replace />} />
          <Route path="/api-service" element={<Navigate to="/v4/gateway" replace />} />
          <Route path="/config" element={<Navigate to="/v4/config" replace />} />
          <Route path="/plugins" element={<Navigate to="/v4/plugins" replace />} />
          <Route path="/trust" element={<Navigate to="/v4/trust" replace />} />
          <Route path="/settings" element={<Navigate to="/v4/settings" replace />} />
          <Route path="/trae" element={<Navigate to="/v4/accounts?platform=trae" replace />} />
          <Route path="/trae/accounts" element={<Navigate to="/v4/accounts?platform=trae" replace />} />
          <Route
            path="/trae/token-stats"
            element={<Navigate to="/v4/quota?platform=trae&tab=usage" replace />}
          />
          <Route
            path="/trae/credits"
            element={<Navigate to="/v4/quota?platform=trae&tab=quota" replace />}
          />
          <Route path="/trae/api-service" element={<Navigate to="/v4/gateway?platform=trae" replace />} />
          <Route path="/trae/settings" element={<Navigate to="/v4/settings?platform=trae" replace />} />
          <Route path="/trae/config" element={<Navigate to="/v4/config?platform=trae" replace />} />
          <Route path="/trae/plugins" element={<Navigate to="/v4/plugins?platform=trae" replace />} />
          <Route path="/trae/trust" element={<Navigate to="/v4/trust?platform=trae" replace />} />
          <Route path="*" element={<Navigate to="/" replace />} />
        </Routes>
        <Toaster />
      </Router>
      {/* 首启风险确认：全屏模态，只在桌面包且 `legal_consent_at == 0` 时出现。
          放在 Router 之外 —— 它不依赖路由，也不该因导航而重挂载。 */}
      <LegalConsentDialog />
      {/* 第三次启动自动弹一次打赏引导（含 Star 入口）；每台设备只自动弹一次，
          节奏与去重见 `lib/donate-prompt.ts`。 */}
      <DonateDialog open={donatePromptOpen} onOpenChange={setDonatePromptOpen} />
    </TooltipProvider>
  );
}
