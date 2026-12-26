// 用量设置抽屉：会话自动同步、立即同步、重建 Codex 用量、自动刷新间隔、
// UsageDisplaySection（币种 / 汇率来源与手填汇率 / 侧栏今日 / 趋势图 / 请求日志列 /
// 定价入口 / 数据来源说明）。对应 cc-switch UsageSettingsSheet + UsageDisplaySection。
import { useEffect, useState } from "react";
import { RefreshCw, RotateCcw, Coins, Columns3, Tags, Info, Loader2, ChevronRight, Route } from "lucide-react";
import { Toggle, V4Drawer } from "@/v4/ui";
import type { UsageDisplaySettings } from "./types";
import { fetchExchangeRates } from "./api";
import { ChecklistMenu, type ChecklistItem } from "./ChecklistMenu";
import {
  DEFAULT_EXCHANGE_RATES,
  DISPLAY_CURRENCIES,
  formatRelativeTime,
  isValidExchangeRate,
  resolveMoneyDisplay,
  resolveRateProvider,
  resolveSidebarToday,
  SIDEBAR_TODAY_ITEMS,
  SIDEBAR_TODAY_MAX_ITEMS,
  shouldRefreshRates,
  type SidebarTodayItem,
} from "./logic";
import type { NotifyFn } from "./ui-kit";

const REFRESH_OPTIONS = [5000, 10000, 30000, 60000];

const SIDEBAR_TODAY_LABELS: Record<SidebarTodayItem, string> = {
  cost: "成本",
  tokens: "Tokens",
  requests: "请求数",
  hitRate: "缓存命中率",
};

function SectionTitle({ icon, children }: { icon: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="cc-settings-title">
      {icon}
      <h4>{children}</h4>
    </div>
  );
}

export function UsageSettingsSheet({
  open,
  onOpenChange,
  sessionAutoSyncEnabled,
  onSessionAutoSyncEnabledChange,
  syncedLabel,
  syncing,
  onSyncNow,
  rebuildingCodex,
  onRebuildCodex,
  refreshIntervalMs,
  onRefreshIntervalChange,
  display,
  onDisplayChange,
  onOpenPricing,
  onOpenRoutingSettings,
  notify,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  sessionAutoSyncEnabled: boolean;
  onSessionAutoSyncEnabledChange: (v: boolean) => void;
  syncedLabel?: string;
  syncing: boolean;
  onSyncNow: () => void;
  rebuildingCodex: boolean;
  onRebuildCodex: () => void;
  refreshIntervalMs: number;
  onRefreshIntervalChange: (ms: number) => void;
  display: UsageDisplaySettings;
  onDisplayChange: (next: UsageDisplaySettings) => void;
  onOpenPricing: () => void;
  /** 打开本仓路由 / 代理设置页（对应 cc-switch 的「设置 → 本地路由 → 记录请求用量」）。 */
  onOpenRoutingSettings?: () => void;
  notify: NotifyFn;
}) {
  const [fetchingRates, setFetchingRates] = useState(false);
  const [rateFetchFailed, setRateFetchFailed] = useState(false);
  const money = resolveMoneyDisplay(display);

  // 手填汇率草稿：失焦 / 回车提交，非法值标红，未改动的预置值不落盘。
  const manualRateValue =
    display.exchangeRates?.[money.currency] ??
    (money.currency !== "USD"
      ? DEFAULT_EXCHANGE_RATES[money.currency as Exclude<typeof money.currency, "USD">]
      : 1);
  const [rateDraft, setRateDraft] = useState<string>(String(manualRateValue));
  const [rateInvalid, setRateInvalid] = useState(false);
  useEffect(() => {
    setRateDraft(String(manualRateValue));
    setRateInvalid(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [money.currency, manualRateValue]);

  // 侧栏「今日」勾选（最多两项，勾满后未勾项禁用）。
  const savedTodayItems = resolveSidebarToday(display);
  const savedTodayKey = savedTodayItems.join(",");
  const [todayItems, setTodayItems] = useState<SidebarTodayItem[]>(savedTodayItems);
  useEffect(() => {
    setTodayItems(resolveSidebarToday(display));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [savedTodayKey]);
  const todayFull = todayItems.length >= SIDEBAR_TODAY_MAX_ITEMS;

  const setCurrency = (currency: string) => {
    const next = { ...display, currency };
    onDisplayChange(next);
    // 刚切到非美元且自动汇率过期：顺手取一次，不等下次打开用量页（对齐 cc-switch）。
    if (currency !== "USD" && shouldRefreshRates(next)) {
      void fetchRates(next);
    }
  };

  const setRateSource = (rateSource: "auto" | "manual") => {
    const next = { ...display, rateSource };
    onDisplayChange(next);
    if (rateSource === "auto" && shouldRefreshRates(next)) {
      void fetchRates(next);
    }
  };

  const commitManualRate = () => {
    if (money.currency === "USD") return;
    const parsed = Number.parseFloat(rateDraft.trim());
    if (!isValidExchangeRate(parsed)) {
      setRateInvalid(true);
      return;
    }
    setRateInvalid(false);
    // 没改就不写：没动过的预置汇率不落进设置，以后调整预置值还能跟上。
    if (parsed === manualRateValue) return;
    onDisplayChange({
      ...display,
      exchangeRates: { ...(display.exchangeRates ?? {}), [money.currency]: parsed },
    });
  };

  const fetchRates = async (base: UsageDisplaySettings = display) => {
    if (fetchingRates) return;
    setFetchingRates(true);
    setRateFetchFailed(false);
    try {
      const result = await fetchExchangeRates();
      onDisplayChange({
        ...base,
        rateSource: "auto",
        autoExchangeRates: result.rates,
        rateFetchedAt: result.fetchedAt,
        rateProvider: result.source,
      });
      notify("success", `汇率已更新（来源：${result.source}）`);
    } catch (e) {
      setRateFetchFailed(true);
      notify("error", `获取汇率失败：${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setFetchingRates(false);
    }
  };

  const toggleTodayItem = (id: string) => {
    const item = id as SidebarTodayItem;
    const next = SIDEBAR_TODAY_ITEMS.filter((i) =>
      i === item ? !todayItems.includes(i) : todayItems.includes(i),
    );
    if (next.length > SIDEBAR_TODAY_MAX_ITEMS) return;
    setTodayItems(next);
    onDisplayChange({ ...display, sidebarTodayItems: next });
  };

  const resetTodayItems = () => {
    setTodayItems(["cost"]);
    onDisplayChange({ ...display, sidebarTodayItems: ["cost"] });
  };

  const todayChecklistItems: ChecklistItem[] = SIDEBAR_TODAY_ITEMS.map((item) => ({
    id: item,
    label: SIDEBAR_TODAY_LABELS[item],
    checked: todayItems.includes(item),
    disabled: todayFull && !todayItems.includes(item),
  }));
  const todaySummary =
    todayItems.length > 0
      ? todayItems.map((i) => SIDEBAR_TODAY_LABELS[i]).join(" + ")
      : "不显示";

  const rateProvider = resolveRateProvider(display.rateProvider);

  if (!open) return null;

  return (
    <V4Drawer title="用量设置" onClose={() => onOpenChange(false)} wide dirty={false} data-role="usage-settings">
      <div className="cc-settings">
        {/* 会话同步 */}
        <section className="cc-settings-section">
          <SectionTitle icon={<RefreshCw size={15} />}>会话日志同步</SectionTitle>
          <div className="cc-settings-row">
            <div>
              <div className="cc-settings-label">打开页面时自动同步会话用量</div>
              <div className="cc-muted tiny">按下方间隔扫描本机 Claude / Codex 等会话日志；窗口隐藏时暂停。</div>
            </div>
            <Toggle checked={sessionAutoSyncEnabled} onChange={onSessionAutoSyncEnabledChange} label="自动同步会话用量" />
          </div>
          <div className="cc-settings-row">
            <div>
              <div className="cc-settings-label">最近同步</div>
              <div className="cc-muted tiny">{syncedLabel ?? "尚未同步"}</div>
            </div>
            <button type="button" className="cc-btn" onClick={onSyncNow} disabled={syncing}>
              {syncing ? <Loader2 size={13} className="cc-spin" /> : <RefreshCw size={13} />}立即同步
            </button>
          </div>
          <div className="cc-settings-row">
            <div>
              <div className="cc-settings-label">重建 Codex 用量</div>
              <div className="cc-muted tiny">清空已导入的 Codex 记录并重新扫描会话文件，用于修复缺失 / 错误的 Codex 用量。</div>
            </div>
            <button type="button" className="cc-btn" onClick={onRebuildCodex} disabled={rebuildingCodex}>
              {rebuildingCodex ? <Loader2 size={13} className="cc-spin" /> : <RotateCcw size={13} />}
              {rebuildingCodex ? "重建中…" : "重建"}
            </button>
          </div>
          {onOpenRoutingSettings ? (
            <div className="cc-settings-row">
              <div>
                <div className="cc-settings-label">本地路由 / 代理设置</div>
                <div className="cc-muted tiny">
                  路由规则、中间件与网关请求日志在「路由」「网关」页管理；本仓用量统计以会话日志导入为主，暂无独立的「记录请求用量」开关。
                </div>
              </div>
              <button type="button" className="cc-btn" onClick={onOpenRoutingSettings} aria-label="前往路由设置页">
                <Route size={13} />
                前往路由
                <ChevronRight size={13} />
              </button>
            </div>
          ) : null}
        </section>

        {/* 自动刷新间隔 */}
        <section className="cc-settings-section">
          <SectionTitle icon={<RefreshCw size={15} />}>自动刷新间隔</SectionTitle>
          <div className="cc-segmented">
            {REFRESH_OPTIONS.map((ms) => (
              <button
                key={ms}
                type="button"
                className={`cc-seg-btn${refreshIntervalMs === ms ? " active" : ""}`}
                onClick={() => onRefreshIntervalChange(ms)}
              >
                {ms / 1000} 秒
              </button>
            ))}
          </div>
          <div className="cc-muted tiny">仅在「自动同步」开启时按此间隔静默扫描；新记录到达后由事件桥即时刷新统计。</div>
        </section>

        {/* 显示设置 */}
        <section className="cc-settings-section">
          <SectionTitle icon={<Coins size={15} />}>金额显示</SectionTitle>
          <div className="cc-settings-row">
            <div className="cc-settings-label">显示币种</div>
            <select className="cc-input cc-select-inline" value={display.currency ?? "USD"} onChange={(e) => setCurrency(e.target.value)}>
              {DISPLAY_CURRENCIES.map((c) => (
                <option key={c} value={c}>{c}</option>
              ))}
            </select>
          </div>
          {money.currency !== "USD" ? (
            <>
              <div className="cc-settings-row">
                <div className="cc-settings-label">汇率来源</div>
                <div className="cc-segmented">
                  <button type="button" className={`cc-seg-btn${(display.rateSource ?? "manual") === "manual" ? " active" : ""}`} onClick={() => setRateSource("manual")}>手动填写</button>
                  <button type="button" className={`cc-seg-btn${display.rateSource === "auto" ? " active" : ""}`} onClick={() => setRateSource("auto")}>自动获取</button>
                </div>
              </div>
              <div className="cc-settings-row">
                <div className="cc-settings-label">1 USD =</div>
                <div className="cc-rate-line">
                  <input
                    className={`cc-input cc-rate-input${rateInvalid ? " cc-input-invalid" : ""}`}
                    inputMode="decimal"
                    value={rateDraft}
                    readOnly={display.rateSource === "auto"}
                    aria-invalid={rateInvalid}
                    onChange={(e) => {
                      setRateDraft(e.target.value);
                      setRateInvalid(false);
                    }}
                    onBlur={commitManualRate}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") commitManualRate();
                    }}
                  />
                  <span className="cc-rate-currency">{money.currency}</span>
                  {display.rateSource === "auto" && (
                    <button type="button" className="cc-btn cc-btn-compact" onClick={() => void fetchRates()} disabled={fetchingRates}>
                      {fetchingRates ? <Loader2 size={13} className="cc-spin" /> : <RefreshCw size={13} />}更新汇率
                    </button>
                  )}
                </div>
              </div>
              <div className={`cc-rate-hint${rateInvalid || rateFetchFailed ? " cc-rate-hint-error" : ""}`}>
                {rateInvalid ? (
                  "请输入大于 0 的有效汇率。"
                ) : display.rateSource === "auto" ? (
                  <>
                    {rateFetchFailed
                      ? "自动获取失败，已保留上次汇率；可稍后重试。"
                      : typeof display.rateFetchedAt === "number"
                        ? `上次更新：${formatRelativeTime(display.rateFetchedAt)}（${display.rateProvider ?? "自动汇率"}）。`
                        : "尚未获取；切到自动模式后会在进入用量页时自动拉取。"}
                    {" "}自动汇率每日更新，仅用于显示换算。数据来源：
                    <a href={rateProvider.url} target="_blank" rel="noreferrer" className="cc-rate-attribution">
                      {rateProvider.name}
                    </a>
                  </>
                ) : (
                  "手动填写的汇率仅用于显示换算，库里仍按美元存储；未改动的预置汇率会随版本更新。"
                )}
              </div>
            </>
          ) : (
            <div className="cc-muted tiny">美元为记账本位币，无需汇率换算。</div>
          )}
          <div className="cc-settings-row">
            <div className="cc-settings-label">趋势图样式</div>
            <div className="cc-segmented">
              <button type="button" className={`cc-seg-btn${(display.trendChartType ?? "bar") === "bar" ? " active" : ""}`} onClick={() => onDisplayChange({ ...display, trendChartType: "bar" })}>柱形图</button>
              <button type="button" className={`cc-seg-btn${display.trendChartType === "area" ? " active" : ""}`} onClick={() => onDisplayChange({ ...display, trendChartType: "area" })}>面积图</button>
            </div>
          </div>
          <div className="cc-settings-row cc-settings-row-top">
            <div className="cc-settings-label">侧栏「今日」显示</div>
            <ChecklistMenu
              label="侧栏今日显示项"
              summary={todaySummary}
              items={todayChecklistItems}
              onToggle={toggleTodayItem}
              onReset={resetTodayItems}
              note={`最多显示 ${SIDEBAR_TODAY_MAX_ITEMS} 项；不勾选则侧栏不显示今日指标。`}
              className="cc-checklist-field"
            />
          </div>
        </section>

        {/* 列与定价入口 */}
        <section className="cc-settings-section">
          <SectionTitle icon={<Columns3 size={15} />}>请求日志列</SectionTitle>
          <div className="cc-settings-row">
            <div>
              <div className="cc-settings-label">显示列偏好</div>
              <div className="cc-muted tiny">在「请求日志」Tab 工具栏点击「列」勾选 / 取消显示列，偏好随用量设置保存到本机。</div>
            </div>
          </div>
          <div className="cc-settings-row">
            <div className="cc-settings-label">模型定价</div>
            <button type="button" className="cc-btn" onClick={onOpenPricing}>
              <Tags size={13} />打开定价配置
            </button>
          </div>
        </section>

        {/* 数据来源 */}
        <section className="cc-settings-section">
          <SectionTitle icon={<Info size={15} />}>数据来源说明</SectionTitle>
          <ul className="cc-source-list">
            <li><b>代理请求日志</b>：本地网关 / 路由服务记录的请求，含精确 Token、成本、首字与耗时。</li>
            <li><b>会话日志导入</b>：扫描本机 Claude Code / Codex / Gemini 等会话文件导入，部分性能字段为按时间戳估算，会标注来源。</li>
            <li><b>成本口径</b>：库里一律存美元，显示时按所选币种与汇率换算；定价可在「定价配置」中维护或从 models.dev 同步。</li>
            <li><b>隐私</b>：所有统计仅在本机存储与计算，不向第三方上传请求内容。</li>
          </ul>
        </section>
      </div>
    </V4Drawer>
  );
}
