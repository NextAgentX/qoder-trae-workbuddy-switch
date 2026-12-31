// v4 store · UI 偏好 slice（P2 拆分）。
//
// 这里只放「看什么 / 怎么看」的纯 UI 状态：主题、壳层开关、页面筛选与视图、
// 设置项取值。业务数据（规则 / 遮罩规则 / 审计等）在 `./rules`，插件开关在
// `./plugins`，页签在 `./tabs`。
//
// persist 白名单由 `pickUiPersisted` 给出：只落纯偏好，抽屉 / 命令面板 /
// 跨页瞬态动作等「刷新即应消失」的状态不落盘。

import { INITIAL_V4_SETTINGS } from "../seed";
import type { V4Drawer, V4PlatformKey } from "../types";

export interface UiSlice {
  /* shell */
  theme: "dark" | "light";
  sidebarCollapsed: boolean;
  readonly: boolean;
  anno: boolean;
  companion: boolean;
  drawer: V4Drawer | null;
  paletteOpen: boolean;
  /** v19：命令面板触发的跨页瞬态动作（如「添加供应商…」→ providers 页消费后打开添加抽屉并清空）；不持久化。 */
  pendingAction: "provider-add" | null;
  showDesignNotes: boolean;
  activeProject: string | null;

  /* page filters */
  accountPlatform: V4PlatformKey;
  accountFilter: string;
  accountQuery: string;
  /** 账号页视图：卡片 / 表格（v10 · 刷新后保持）。 */
  accountView: "cards" | "table";
  /** 账号页多选中的账号 ref 列表（刷新后保持；退出多选即清空）。 */
  accountSelected: string[];
  /** 账号页 Agent 筛选条当前选中的 Agent（`"all"` = 全部 Agent；刷新后保持）。 */
  accountAgent: string;
  quotaPlatform: V4PlatformKey;
  quotaTab: string;
  qPriority: boolean;
  sessionPlatform: V4PlatformKey;
  sessionSource: "platform" | "agents";
  sessionView: "list" | "tree";
  sessionFilter: string;
  sessionQuery: string;
  gwSub: string;
  logPlatform: V4PlatformKey;
  logFilter: string;
  logQuery: string;
  routeTab: "rules" | "mw" | "groups" | "sim";
  simPlatform: V4PlatformKey;
  simOn: boolean;
  simApplied: boolean;
  simCandidateId: string;
  v4Settings: Record<string, boolean | string>;
  /** 第五轮：跨页定位高亮信号（如概览「查看差异」→ 配置页接线分区）；瞬态，不持久化。 */
  configHighlight: string | null;
}

/** 初始值：全部为常量 / 空值，不携带任何业务数据。 */
export function createUiSlice(): UiSlice {
  return {
    theme: "dark",
    sidebarCollapsed: false,
    readonly: false,
    anno: false,
    companion: false,
    drawer: null,
    paletteOpen: false,
    pendingAction: null,
    showDesignNotes: true,
    activeProject: "workbuddy-switch",
    accountPlatform: "all",
    accountFilter: "all",
    accountQuery: "",
    accountView: "cards",
    accountSelected: [],
    accountAgent: "all",
    quotaPlatform: "all",
    // 额度页重设计后的 3 tab：quota（额度）/ usage（用量）/ cost（成本）；旧值由 QuotaPage.normalizeQuotaTab 归一。
    quotaTab: "quota",
    qPriority: false,
    sessionPlatform: "all",
    sessionSource: "platform",
    sessionView: "list",
    sessionFilter: "all",
    sessionQuery: "",
    gwSub: "u-ov",
    logPlatform: "all",
    logFilter: "all",
    logQuery: "",
    routeTab: "rules",
    simPlatform: "all",
    simOn: false,
    simApplied: false,
    simCandidateId: "night-cheap",
    v4Settings: INITIAL_V4_SETTINGS,
    configHighlight: null,
  };
}

/**
 * persist 白名单：只留纯 UI 偏好。
 *
 * 刻意不含 `drawer` / `paletteOpen` / `pendingAction` / `configHighlight` /
 * `showDesignNotes` / 各页筛选条（平台 / 搜索词等）—— 它们是「本次会话的瞬时
 * 视图状态」，刷新后回到默认更符合预期。
 */
export function pickUiPersisted(state: UiSlice) {
  return {
    theme: state.theme,
    sidebarCollapsed: state.sidebarCollapsed,
    anno: state.anno,
    companion: state.companion,
    activeProject: state.activeProject,
    accountView: state.accountView,
    accountSelected: state.accountSelected,
    accountAgent: state.accountAgent,
    qPriority: state.qPriority,
    v4Settings: state.v4Settings,
  };
}
