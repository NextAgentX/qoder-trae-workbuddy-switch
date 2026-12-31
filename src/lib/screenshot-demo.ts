// B6 物理拆分（纯搬移，语义/导出名/断言不变）：本文件保留 screenshotDemoResponse 分发 switch
// （src/lib/__tests__/screenshot-demo-smoke.test.ts 按本文件 case 标签计数）与全部对外导出；
// 实现层移至 ./demo/shared.ts，按域 barrel 见 ./demo/*.ts。
import type { AccountMeta, AccountRecord, AccountStrategyMap, ApiKeyRecord, AutoBackupConfig, CatalogSnapshot, ImportPreviewAccount, ImportResult, MigrationFrozenStatus, RiskControlSettings, TrashList, CodeBuddyCliStatus, CodeBuddyCliSwitchResult, CodeBuddyCnIdeStatus, JetbrainsCodebuddyPluginStatus, VscodeCodebuddyPluginStatus, CreditStatistics, GatewayConfig, GatewayLogEntry, GatewayStatus, GithubConfig, RotateStatus, ScheduleConfig, TokenStatistics } from "./types";
import { normalizeRiskControlSettings } from "./risk-controls";
import { TRAE_EXPIRING_SOON_MS } from "./credit-expiry";
import { isLocale, t } from "./i18n";
import type { CompanionSnapshot } from "./companion";
import type { AgentHookStatus, QoderWebProxyConfig, QoderWebWindowCookies } from "./api";
import type { PaginatedLogs, UsageStatsOverview } from "./api/usage-stats";
import type { AgentSessionsListPayload, AgentSessionContentSearchPayload } from "./api/agent-sessions";
import type { GatewayProvidersPayload } from "./api/providers";
import type { V4Policies } from "./api/policies";
import type { UnifiedGatewaySnapshot, McpServersView } from "./api/gateway";
import { demoTraeEnv, demoTraeVariants, demoTraeCapabilities, demoTraeAccounts, demoTraeCheckinStatus, demoTraeAccountTokenToday, demoTraeCheckinStatusMap, demoTraeCredits, demoTraeProfiles, demoTraeSettings, demoTraeGatewayConfig, demoTraeGatewayStatus, demoTraeGatewayModels, demoTraeClientModels, demoTraeApiKeys, demoTraeGatewayLogs, demoTraeTokenStatistics, demoTraeLogs } from "./demo/trae";
import { demoQoderAccounts, demoQoderPrograms, demoQoderUsage, demoQoderCredits, demoQoderWebPacks, demoQoderLocalSources, demoQoderGatewayConfig, demoQoderGatewayQuota, demoQoderGatewayStatus, demoQoderGatewayModels, demoQoderApiKeys, demoQoderGatewayLogs, demoQoderCheckinLogs, demoQoderCheckinStatusMap } from "./demo/qoder";
import { DEMO_AGENT_SESSIONS, demoAgentSessionsPayload, demoAgentSessionMessagesPayload } from "./demo/sessions";
import { demoGatewayProvidersPayload, demoDedicatedPortStatus, demoAgentBindingsPayload } from "./demo/providers";
import { demoProvidersImportPreview, demoProvidersImportApply } from "./demo/providers-import";
import { demoProviderQuota } from "./demo/quota";
import { demoRuntimeLogs, demoBackupEnvelope, demoAutoBackups } from "./demo/backup";
import { demoV4Policies, demoClone } from "./demo/v4-policies";
import { demoRiskControlSettings, setDemoRiskControlSettings } from "./demo/risk-controls";
import { demoSkills, demoClientSettingsSlots, demoClientSettingsRead, demoClientSettingsBackups, demoClientSettingsDiff, demoCacheScan, demoAgentWiringStatus, demoAgentWiringPlan, demoAgentWiringTest, demoAgentWiringApply, demoAgentWiringRestore, demoPluginCatalog, demoPlatformManifests } from "./demo/plugins";
import { demoActiveCliAccountId, setDemoActiveCliAccountId } from "./demo/codebuddy";
import { hydratedAccounts, DEMO_ACCOUNT_SCOPE, demoAccountStore, demoTrashEntryOf, demoParseAccountsJson, demoDisplayStr, demoAccountTokenToday, demoAccountIds } from "./demo/accounts";
import { creditExpiry, buildStatistics, demoTokenStatistics, demoUsageReconcile, demoPayload, DEMO_USAGE_PRICING, demoUsageOverview, demoUsageLogsPage, demoUsageRequestDetail, demoQuotaForecast, demoQualityLedger } from "./demo/usage";
import { demoUnifiedGatewaySnapshot, demoUnifiedGatewayKeys, demoUnifiedGatewayPool, demoUnifiedGatewayModels, demoMcpServersView, demoApplyMcpSync, demoPlanMcpSync, demoProbeMcpServer, demoRegionStatus, demoGatewayConfig, demoGatewayStatus, demoApiKeys, demoCatalog, demoStrategyMap, demoGatewayLogs, demoSessions, demoSessionReplicas, demoGatewayTokenTrend, demoGatewayUsageDim, demoClientLimits } from "./demo/gateway";
import { atLocalTime, futureAt, checkinConfig, travelConfig, travelStatus, rotateConfig, checkinLogs, rotateLogs } from "./demo/checkin-travel";
import { demoAppPrefs, demoSaveV4Policies, setDemoAppPrefs } from "./demo/system";
import { demoCenter } from "./demo/center";
import { demoRefreshFxRates } from "./demo/policies-store";
import { demoGetLocalProfile, demoSaveLocalProfile, demoGetProjectLocalProfile, demoSaveProjectLocalProfile } from "./demo/config-store";
import { demoAccountsAuth } from "./demo/accounts-auth";
import { demoFusionExec } from "./demo/fusion-exec-demo";

export { screenshotDemoEnabled } from "./demo/shared";

/** Read-only demo response provider. It never reads or mutates real user data. */
export function screenshotDemoResponse(command: string, args?: Record<string, unknown>): unknown {
  const demoAccounts = hydratedAccounts();
  const activeIndex = Math.max(0, demoAccounts.findIndex((account) => account.id === demoActiveCliAccountId));
  const activeAccount = demoAccounts[activeIndex] ?? demoAccounts[0];
  const cliStatus: CodeBuddyCliStatus = { configured: true, settingsPresent: true, helperPresent: true, helperSupportsAccountIds: true, activeIndex, activeAccountId: activeAccount.id, activeAccountName: activeAccount.nickname, accountCount: demoAccounts.length, statePath: "/demo/codebuddy-cli-state.json" };
  const config = rotateConfig();
  const rotateStatus: RotateStatus = { config, cliConfigured: true, activeAccountId: demoAccounts[0].id, activeAccountName: demoAccounts[0].nickname, lastCheckAt: atLocalTime(0, 9, 30), lastSwitchAt: atLocalTime(1, 16, 20) };
  const githubConfig: GithubConfig = { owner: "zhangjia", repo: "buddy-switch", proxy: "" };
  switch (command) {
    case "fusion_exec_config_apply": return demoFusionExec("fusion_exec_config_apply", args);
    case "fusion_exec_mode_switch": return demoFusionExec("fusion_exec_mode_switch", args);
    case "fusion_exec_migration_apply": return demoFusionExec("fusion_exec_migration_apply", args);
    case "fusion_exec_migration_undo": return demoFusionExec("fusion_exec_migration_undo", args);
    case "fusion_exec_delta_tree_apply": return demoFusionExec("fusion_exec_delta_tree_apply", args);
    case "fusion_exec_backup_seal": return demoFusionExec("fusion_exec_backup_seal", args);
    case "fusion_exec_backup_open": return demoFusionExec("fusion_exec_backup_open", args);
    case "fusion_exec_library_skill_approve": return demoFusionExec("fusion_exec_library_skill_approve", args);
    case "fusion_exec_models_fetch": return demoFusionExec("fusion_exec_models_fetch", args);
    case "fusion_exec_provider_import": return demoFusionExec("fusion_exec_provider_import", args);
    case "get_status": return demoRegionStatus(args?.region === "global" ? "global" : "cn");
    // P2 · 出口 IP 诊断：演示返回固定夹具（TEST-NET-3 地址），**不触网络**。
    case "diagnose_exit_ip": return {
      samples: [
        { source: "icanhazip.com", ip: "203.0.113.10", latencyMs: 128, error: null },
        { source: "ipify.org", ip: "203.0.113.10", latencyMs: 156, error: null },
      ],
      location: {
        ip: "203.0.113.10",
        country: "Example",
        region: "Region",
        city: "City",
        connection: { asn: 64500, isp: "Example ISP", org: "Example Org" },
        timezone: { id: "Etc/UTC", utc: "+00:00" },
      },
      locationError: null,
      egress: { state: "ok", loc: "US", ip: "203.0.113.10", mine: false, error: null },
    };
    case "get_accounts": return { accounts: demoAccounts };
    case "get_external_credit_accounts": return { accounts: [] };
    case "get_external_credit_accounts_for_provider": return { accounts: [] };
    // A3-05：get_external_credit_trash 的 demo case 已删除——external-credit.ts 的
    // getExternalCreditTrash 在 demoModeEnabled 时直接 return []，call() 不可达，case 是死分支。
    case "get_external_doubao_checkin_status": return {
      provider: "doubao",
      today: "2026-12-14",
      now: Date.now(),
      browser: { available: true, path: null },
      scheduler: { enabled: false, time: "09:30", nextAt: null, lastRunAt: null },
      accounts: [],
      records: [],
    };
    case "get_external_gateway_status": {
      const provider = String(args?.provider ?? "doubao");
      const port = provider === "loomy" ? 57897 : provider === "raccoon" ? 57898 : 57896;
      return { provider, baseUrl: `http://127.0.0.1:${port}`, apiKey: "sk-ext-demo", running: false, port };
    }
    case "get_external_gateway_models": return { object: "list", data: [] };
    case "get_external_gateway_usage": return { object: "list", data: [] };
    /* P5 T03：`accounts_list` 是 WorkBuddy / Trae **共用**的参数化命令（靠 `scope` 区分平台），
       所以演示数据也必须按 scope 分 —— 否则 Trae 页面在演示模式下会拿到 WB 的账号
       （那是最难发现的一类假通过：页面有数据、只是数据是错的）。 */
    case "accounts_list": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "");
      return scope.startsWith("trae") ? demoTraeAccounts() : { accounts: demoAccountStore().live };
    }
    /* v4 账号页 · 删除 / 回收站 / 导入 / 导出（演示内存态；口径与后端 export_import / 回收站一致）。 */
    case "account_delete": {
      const scope = String(args?.scope ?? DEMO_ACCOUNT_SCOPE);
      const mem = demoAccountStore(scope);
      const accountId = String(args?.accountId ?? "");
      const index = mem.live.findIndex((account) => account.id === accountId);
      if (index < 0) throw new Error("账号不存在或已被删除");
      const [removed] = mem.live.splice(index, 1);
      mem.trash.unshift(demoTrashEntryOf(removed, Date.now(), scope));
      return { ok: true, scope, removed: 1 };
    }
    case "account_trash_list": {
      const scope = String(args?.scope ?? DEMO_ACCOUNT_SCOPE);
      const entries = demoAccountStore(scope)
        .trash.filter((entry) => entry.originScope === scope)
        .sort((left, right) => right.deletedAt - left.deletedAt);
      return { scope, entries } satisfies TrashList;
    }
    case "account_restore": {
      const scope = String(args?.scope ?? DEMO_ACCOUNT_SCOPE);
      const mem = demoAccountStore(scope);
      const key = String(args?.key ?? "");
      const index = mem.trash.findIndex((entry) => entry.originScope === scope && entry.key === key);
      if (index < 0) throw new Error("回收站中没有该账号");
      const [entry] = mem.trash.splice(index, 1);
      mem.live.push({
        id: entry.id ?? entry.key,
        uid: entry.uid ?? null,
        email: null,
        nickname: entry.name,
        enterpriseName: null,
        expiresAt: futureAt(12, 18, 30),
        refreshExpiresAt: futureAt(40),
        refreshedAt: atLocalTime(0, 9, 12),
        // 复用 credit-expiry 的 7 天镜像常量（值与原 7*86_400_000 完全一致），
        // 避免在 demo 种子里再写死临期窗口字面量（check-credit-packs 用法断言）。
        createdAt: entry.deletedAt - TRAE_EXPIRING_SOON_MS,
        needsRelogin: false,
        needsReloginReason: null,
      });
      return { ok: true };
    }
    case "account_purge": {
      const scope = String(args?.scope ?? DEMO_ACCOUNT_SCOPE);
      const mem = demoAccountStore(scope);
      const key = String(args?.key ?? "");
      const index = mem.trash.findIndex((entry) => entry.originScope === scope && entry.key === key);
      if (index < 0) throw new Error("回收站中没有该账号");
      mem.trash.splice(index, 1);
      return { ok: true };
    }
    case "account_trash_clear": {
      const scope = String(args?.scope ?? DEMO_ACCOUNT_SCOPE);
      const mem = demoAccountStore(scope);
      const before = mem.trash.length;
      mem.trash = mem.trash.filter((entry) => entry.originScope !== scope);
      return { ok: true, removed: before - mem.trash.length };
    }
    case "accounts_export": {
      const mem = demoAccountStore();
      const rawIds = Array.isArray(args?.accountIds) ? (args!.accountIds as unknown[]) : [];
      const ids = rawIds.map((id) => String(id));
      const picked = ids.length > 0 ? mem.live.filter((account) => ids.includes(account.id)) : mem.live;
      return {
        ok: true,
        accounts: picked.map((account): AccountRecord => ({
          id: account.id,
          uid: account.uid,
          nickname: account.nickname,
          email: account.email,
          access_token: `demo-access-token-${account.id}`,
          refresh_token: `demo-refresh-token-${account.id}`,
          token_type: "Bearer",
          domain: "demo",
          expiresAt: account.expiresAt,
          refreshExpiresAt: account.refreshExpiresAt,
          createdAt: account.createdAt,
        })),
      };
    }
    case "preview_import_accounts": {
      const array = demoParseAccountsJson(String(args?.fileText ?? ""));
      const accounts: ImportPreviewAccount[] = array.map((item, index) => ({
        index,
        uid: demoDisplayStr(item.uid) || null,
        nickname: demoDisplayStr(item.nickname) || null,
        email: demoDisplayStr(item.email) || null,
        hasToken: demoDisplayStr(item.access_token).length > 0,
      }));
      return { accounts, total: array.length };
    }
    case "accounts_import": {
      const mem = demoAccountStore();
      const array = demoParseAccountsJson(String(args?.fileText ?? ""));
      const rawIndexes = Array.isArray(args?.indexes) ? (args!.indexes as unknown[]) : [];
      let imported = 0;
      let skipped = 0;
      let overwritten = 0;
      for (const rawIndex of rawIndexes) {
        const index = Number(rawIndex);
        const item = Number.isInteger(index) ? array[index] : undefined;
        if (!item) { skipped += 1; continue; }
        const accessToken = demoDisplayStr(item.access_token);
        if (!accessToken) { skipped += 1; continue; }
        const uid = demoDisplayStr(item.uid) || null;
        const existing = uid ? mem.live.findIndex((account) => account.uid === uid) : -1;
        const meta: AccountMeta = {
          id: existing >= 0 ? mem.live[existing].id : demoDisplayStr(item.id) || `demo-import-${mem.nextId++}`,
          uid,
          email: demoDisplayStr(item.email) || null,
          nickname: demoDisplayStr(item.nickname) || null,
          enterpriseName: null,
          expiresAt: typeof item.expiresAt === "number" ? item.expiresAt : futureAt(12, 18, 30),
          refreshExpiresAt: typeof item.refreshExpiresAt === "number" ? item.refreshExpiresAt : futureAt(40),
          refreshedAt: atLocalTime(0, 9, 12),
          createdAt: atLocalTime(0, 10, 0),
          needsRelogin: false,
          needsReloginReason: null,
        };
        if (existing >= 0) {
          mem.live[existing] = { ...mem.live[existing], ...meta };
          overwritten += 1;
        } else {
          mem.live.push(meta);
        }
        imported += 1;
      }
      return { ok: true, imported, skipped, overwritten } satisfies ImportResult;
    }
    /* P5 T03：`credits` 是 WorkBuddy / Trae **共用**的参数化命令（靠 `scope` 区分平台），
       演示数据也必须按 scope 分 —— 否则 Trae 页面在演示模式下会拿到 WB 的积分形状。 */
    case "credits": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "");
      return scope.startsWith("trae")
        ? demoTraeCredits()
        : creditExpiry(String(args?.accountId ?? ""));
    }
    /* P5 T03：`checkin_status` 是 WorkBuddy / Trae **共用**的参数化命令（靠 `scope` 区分平台），
       演示数据也必须按 scope 分 —— 否则 Trae 页面在演示模式下会拿到 WB 的单账号签到形状。 */
    case "checkin_status": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "");
      return scope.startsWith("trae")
        ? demoTraeCheckinStatus()
        : { ok: true, todayCheckedIn: true };
    }
    case "get_codebuddy_cli_status": return cliStatus;
    case "get_codebuddy_cn_ide_status": return {
      installed: true,
      running: false,
      dataDir: "/demo/CodeBuddy CN",
      dbPath: "/demo/CodeBuddy CN/User/globalStorage/state.vscdb",
      dbExists: true,
      appPath: "/demo/CodeBuddy CN.app",
      activeAccountId: demoAccounts[0].id,
      activeAccountName: demoAccounts[0].nickname,
      detectedFrom: "state.vscdb",
      statePath: "/demo/codebuddy-cn-ide-state.json",
    } satisfies CodeBuddyCnIdeStatus;
    /* 编辑器内 CodeBuddy 插件（VS Code / JetBrains）：演示态刻意给**两种档位** ——
       VS Code 已装且记录了当前账号（渲染「当前账号」角标），JetBrains 已装但未记录
       （渲染可切换按钮）⇒ 截图与 `build:demo` 冒烟一次覆盖两种形态。 */
    case "get_vscode_codebuddy_plugin_status": return {
      installed: true,
      extensionInstalled: true,
      running: false,
      loggedIn: true,
      dataDir: "/demo/Code",
      dbPath: "/demo/Code/User/globalStorage/state.vscdb",
      dbExists: true,
      activeAccountId: demoAccounts[1].id,
      activeAccountName: demoAccounts[1].nickname,
      detectedFrom: "state",
      statePath: "/demo/vscode-ext-state.json",
    } satisfies VscodeCodebuddyPluginStatus;
    case "get_jetbrains_codebuddy_plugin_status": return {
      installed: true,
      pluginInstalled: true,
      running: false,
      loggedIn: false,
      configRoot: "/demo/JetBrains",
      targets: [
        {
          configDir: "IntelliJIdea2026.2",
          pluginInstalled: true,
          running: false,
          loggedIn: false,
          secretPath: "/demo/JetBrains/IntelliJIdea2026.2/options/secret-storage.xml",
        },
      ],
      activeAccountId: null,
      activeAccountName: null,
      detectedFrom: "secret-storage",
      statePath: "/demo/jetbrains-state.json",
    } satisfies JetbrainsCodebuddyPluginStatus;
    case "switch_codebuddy_cli_account": {
      const target = demoAccounts.find((account) => account.id === args?.accountId);
      if (!target) throw new Error(t("shared.demo.error.accountMissing"));
      setDemoActiveCliAccountId(target.id);
      return { ok: true, configured: true, synced: true, verified: true, activeIndex: demoAccounts.indexOf(target), activeAccountId: target.id, message: t("shared.demo.switchDone") } satisfies CodeBuddyCliSwitchResult;
    }
    case "get_checkin_status": {
      /* ★ 按账号给：原型里 qa-bot / design-lab 是「今日未签到」，其余「已签到」。
         `api.getCheckinStatusMap` 在演示模式下**逐个账号**调这里（见 `api.ts`）。 */
      const accountId = String((args as { accountId?: unknown } | undefined)?.accountId ?? "");
      const notCheckedIn = accountId === "demo-account-d" || accountId === "demo-account-e";
      return { ok: true, todayCheckedIn: !notCheckedIn };
    }
    case "get_credit_expiry": return creditExpiry(String(args?.accountId ?? ""));
    case "get_credit_statistics": return buildStatistics() satisfies CreditStatistics;
    case "get_token_statistics": return demoTokenStatistics(typeof args?.days === "number" ? args.days : undefined) satisfies TokenStatistics;
    case "get_auto_checkin_config": return checkinConfig();
    case "get_checkin_logs": return { logs: checkinLogs() };
    case "get_travel_status": return travelStatus(String(args?.accountId ?? ""));
    case "get_auto_travel_config": return travelConfig();
    case "get_switch_config": return { copy_sessions_by_default: false, pin_current_account: true };
    case "get_schedule_config": return {
      // 演示数据用**非整点**（09:07 / 21:23）：截图要能自证「分钟粒度真的生效」，
      // 全用整点的话，控件退化成只能选整点也看不出来。
      checkin_times: ["09:07", "21:23"],
      travel_times: ["09:00", "21:00"],
      activity_times: ["10:00"],
      keepalive_times: ["22:00"],
      cat_times: ["01:00"],
      trae_checkin_times: ["09:00", "21:00"],
      trae_jwt_refresh_times: ["09:00", "21:00"],
      // Qoder 的奖励 10:00 才刷新 ⇒ 默认排在 10:05（演示数据跟默认值保持一致）。
      qoder_checkin_times: ["10:05", "21:00"],
      qoder_keepalive_times: ["22:00"],
      // 签到开 ±15 分钟抖动：截图要能自证「这个能力存在且真的在界内」，
      // 全为 0 的话控件看起来就只是个永远不动的下拉框。
      checkin_jitter_minutes: 15,
      travel_jitter_minutes: 0,
      activity_jitter_minutes: 0,
      keepalive_jitter_minutes: 0,
      cat_jitter_minutes: 0,
      trae_checkin_jitter_minutes: 0,
      trae_jwt_refresh_jitter_minutes: 0,
      qoder_checkin_jitter_minutes: 0,
      qoder_keepalive_jitter_minutes: 0,
      checkin_enabled: true,
      travel_enabled: true,
      activity_enabled: true,
      keepalive_enabled: true,
      cat_enabled: true,
      // 与后端默认值一致（Trae 自动签到默认关闭）——演示数据也必须如实，
      // 否则截图会误导成「装上就是开着的」。
      trae_checkin_enabled: false,
      // 与后端默认值一致（Trae JWT 续期**默认开启**，与上面那条方向相反）。
      trae_jwt_refresh_enabled: true,
      // Qoder 两条同样照后端默认值（签到关、保活开）。
      qoder_checkin_enabled: false,
      qoder_keepalive_enabled: true,
      activity_report_count: 5,
    } satisfies ScheduleConfig;
    case "get_auto_rotate_config": return config;
    case "rotate_status": return rotateStatus;
    case "get_rotate_logs": return { logs: rotateLogs() };
    case "get_github_config": return githubConfig;
    case "check_update": return { ok: true, current: "2026.12.242302", latest: "2026.12.242302", latestTag: "v2026.12.242302", hasUpdate: false, releaseUrl: "https://github.com/NextAgentX/qoder-trae-workbuddy-switch/releases" };
    case "get_launch_at_login_enabled": return true;
    /* 应用级偏好（宿主也要读的那一类）。演示站里「关闭窗口」本来就没有真窗口，
       但开关必须能显示、也必须能记住 → 读写同一份会话内状态，归一化规则与后端
       `app_prefs::normalize_app_prefs` 一致（非布尔 ⇒ 回落默认 true）。 */
    case "get_app_prefs": return { ...demoAppPrefs };
    // 「清除缓存」的只读扫描（清除动作是写操作，由 DemoAction 统一拦截）。
    case "cache_scan": return demoCacheScan();
    case "set_app_prefs": {
      const next = (args?.prefs ?? {}) as {
        close_to_tray?: unknown;
        auth_in_app?: unknown;
        watch_agent_sessions?: unknown;
        language?: unknown;
      };
      /* 只改**传进来的**已知键，其余键保持原值 —— 与后端「部分字段写入不会
         抹掉其它已知键」的语义一致（同意时间戳不能被一次开关切换清掉）。
         `language` 与后端白名单一致：只认 "" 或 8 语言代码，其余保持原值。 */
      const nextLanguage =
        next.language === "" || isLocale(next.language)
          ? next.language
          : (demoAppPrefs.language ?? "");
      setDemoAppPrefs({
        close_to_tray:
          typeof next.close_to_tray === "boolean" ? next.close_to_tray : demoAppPrefs.close_to_tray,
        legal_consent_at: demoAppPrefs.legal_consent_at,
        auth_in_app:
          typeof next.auth_in_app === "boolean" ? next.auth_in_app : demoAppPrefs.auth_in_app,
        watch_agent_sessions:
          typeof next.watch_agent_sessions === "boolean"
            ? next.watch_agent_sessions
            : (demoAppPrefs.watch_agent_sessions ?? false),
        language: nextLanguage,
      });
      return { ...demoAppPrefs };
    }
    case "switch_progress": return { running: false, progress: null };
    /* P8 T02 · 会话页两个只读命令。`list_session_replicas` 形状与后端逐字段一致；
       `list_sessions` 是既有命令，补进演示面以便会话页 join 标题 / updatedAt。 */
    case "list_sessions":
      return { sessions: demoSessions(), current: "demo-user-001", source: "db" };
    case "list_session_replicas":
      return demoSessionReplicas();
    /* 客户端限流台账（只读观测）。演示数据为**虚构**：一条仍受限 + 一条已恢复，
       用于呈现「仍受限置顶 / 已恢复灰显」的排序与状态（不伪造真实账号数据）。 */
    case "client_limits": return demoClientLimits();
    /* 「今日 Token」按账号聚合（只读）。演示数据**如实演示三条诚实边界**：
       demo-user-002 **刻意缺席** ⇒ 卡片渲染「—」（今日无记录/未知，非 0）；
       demo-user-003 值为**全 0** ⇒ 渲染真实 `0`；`gatewayTruncated: true` ⇒ 渲染下界 `≥N`。 */
    case "get_account_token_today": return demoAccountTokenToday();
    /* 网关逐日趋势（只读）。演示数据覆盖「有量 / 缺日 / 下界」三条边界（见上）。 */
    case "get_gateway_token_trend": return demoGatewayTokenTrend();
    /* 账本视图（issue #63）：三维度历史 + 今日对账。演示数据守住「三维度合计 = 网关卡」。 */
    case "get_gateway_usage_dim": return demoGatewayUsageDim();
    /* Trae / Qoder 的账本与 WB **返回体同形** ⇒ 演示站共用同一份构造：
       演示只演「形状与自洽约束」，不追求与真实平台同模型名。 */
    case "get_trae_gateway_usage_dim":
    case "get_qoder_gateway_usage_dim": return demoGatewayUsageDim();
    /* Trae 客户端账本（导入明文库）：演示站固定演「还没导入」这一态 ——
       它正是这条链路最常见、也最需要讲清楚的状态（不是空图，是「你还没导出」）。 */
    case "probe_trae_client_db":
      return {
        ok: false,
        path: "",
        error: { code: "missing", message: "还没有指定明文库" },
        tables: [],
      };
    case "get_trae_client_db_config": return { path: null, exists: false };
    case "get_trae_client_token_stats":
      return { source: "trae-client", configured: false };
    case "get_usage_reconcile": return demoUsageReconcile();
    /* Skill 管理清单（只读）。演示数据覆盖启用 / 停用 / 不一致 / 无 frontmatter 四种形态。 */
    case "list_skills": return demoSkills(args?.region === "global" ? "global" : "cn");
    /* 上游客户端 settings.json 托管（**只读** 4 条）。演示数据**虚构**，覆盖
       未安装 / 运行中 / 四种排版等分支（patch / restore 是写操作，不进演示只读面）。 */
    case "list_client_settings_slots": return demoClientSettingsSlots();
    case "read_client_settings":
      return demoClientSettingsRead(String(args?.slot ?? "workbuddy-cn"));
    case "list_client_settings_backups":
      return demoClientSettingsBackups(String(args?.slot ?? "workbuddy-cn"));
    case "diff_client_settings":
      return demoClientSettingsDiff(
        String(args?.slotA ?? "workbuddy-cn"),
        String(args?.slotB ?? "trae-code-cn"),
      );
    case "get_gateway_config": return demoGatewayConfig() satisfies GatewayConfig;
    /* 统一网关（demo 只读）：配置快照 / 密钥 / 账号池总览 / 模型预览。 */
    case "get_unified_gateway_config": return demoUnifiedGatewaySnapshot() satisfies UnifiedGatewaySnapshot;
    case "list_unified_api_keys": return demoUnifiedGatewayKeys();
    case "unified_gateway_pool_overview": return demoUnifiedGatewayPool();
    case "get_unified_gateway_models": return demoUnifiedGatewayModels();
    /* 统一网关请求日志（demo 只读）：复用网关日志夹具，形状与 get_gateway_logs 同形。 */
    case "get_unified_gateway_logs": return { logs: demoGatewayLogs() satisfies GatewayLogEntry[] };
    /* 二.14：Config 页 MCP 中心只读夹具（get_mcp_servers）；save/delete/restore_mcp_sync 等真实写命令不 mock。 */
    case "get_mcp_servers": return demoMcpServersView() satisfies McpServersView;
    /* v17.2：apply_mcp_sync 为 demo 内存态模拟写，由 client.ts 的 DEMO_SIMULATED_WRITE_COMMANDS
       触发（非 DEMO_READ_COMMANDS 只读白名单成员）；把 server_ids 写入目标视图，不触真实客户端配置。 */
    case "apply_mcp_sync":
      return demoApplyMcpSync(
        typeof args?.target === "string" ? args.target : undefined,
        (Array.isArray(args?.serverIds) ? args.serverIds : Array.isArray(args?.server_ids) ? args.server_ids : []) as string[],
      );
    /* v17 · V6 H1：plan_mcp_sync 只读 dry-run 预检（{ plan: McpSyncPlan }）；probe_mcp_server 只读探测
       （夹具不 spawn 进程 / 不触真实网络，形状对齐 core McpProbeResult）。 */
    case "plan_mcp_sync":
      return demoPlanMcpSync(
        typeof args?.target === "string" ? args.target : undefined,
        (Array.isArray(args?.serverIds) ? args.serverIds : Array.isArray(args?.server_ids) ? args.server_ids : []) as string[],
      );
    case "probe_mcp_server":
      return demoProbeMcpServer(args?.server);
    /* v17 · V6 H1：插件目录 / 平台 manifest 只读夹具（形状对齐 core PluginCatalog / PlatformManifest），
       供配置中心插件页与 Overview 扩展卡片渲染。 */
    case "list_plugins":
      return demoPluginCatalog();
    case "list_platform_manifests":
      return demoPlatformManifests();
    /* v18 · 配置与接入三中心（cc-switch MCP / Skills / 插件移植）：全部由 ./demo/center 的
       会话内内存态承接（读命令走只读白名单，写命令走 DEMO_SIMULATED_WRITE_COMMANDS）。 */
    case "mcp_center_list":
    case "mcp_center_save":
    case "mcp_center_delete":
    case "mcp_center_toggle_app":
    case "mcp_center_import":
    case "mcp_center_resync":
    case "mcp_center_check":
    case "mcp_center_ignore":
    case "mcp_center_delete_unreadable":
    case "skill_center_list":
    case "skill_center_toggle_app":
    case "skill_center_delete":
    case "skill_center_resync":
    case "skill_center_set_settings":
    case "skill_center_import_unmanaged":
    case "skill_center_add_repo":
    case "skill_center_remove_repo":
    case "skill_center_toggle_repo":
    case "skill_center_discover":
    case "skill_center_discover_repo":
    case "skill_center_open_dir":
    case "skill_center_install":
    case "skill_center_check_updates":
    case "skill_center_update":
    case "skill_center_install_zip":
    case "skill_center_search_sh":
    case "skill_center_install_sh":
    case "skill_center_backups":
    case "skill_center_delete_backup":
    case "skill_center_restore_backup":
    case "skill_center_missing":
    case "skill_center_remove_missing":
    case "skill_center_refresh_metadata":
    case "skill_center_migrate_storage":
    case "skill_center_repo_tokens":
    case "skill_center_set_repo_token":
    case "skill_center_delete_repo_token":
    case "agent_plugins_list":
    case "agent_plugins_catalog":
    case "agent_plugins_install":
    case "agent_plugins_uninstall":
    case "agent_plugins_set_enabled":
    case "agent_plugins_update":
    case "agent_plugins_add_marketplace":
    case "agent_plugins_remove_marketplace":
    case "agent_plugins_refresh_marketplaces":
      return demoCenter(command, args);
    case "get_risk_control_settings": return { ...demoRiskControlSettings } satisfies RiskControlSettings;
    case "save_risk_control_settings": {
      const submitted = (args as { settings?: unknown } | undefined)?.settings;
      setDemoRiskControlSettings(normalizeRiskControlSettings(submitted ?? demoRiskControlSettings));
      return { ...demoRiskControlSettings };
    }
    case "gateway_status": return demoGatewayStatus() satisfies GatewayStatus;
    case "gateway_runtime_status": return {
      hosts: [
        { namespace: "wb", running: true, addr: "127.0.0.1:57891" },
        { namespace: "trae", running: true, addr: "127.0.0.1:57894" },
        { namespace: "qoder", running: false, addr: null },
        { namespace: "unified", running: true, addr: "127.0.0.1:57892" },
      ],
    };
    case "list_api_keys": return { keys: demoApiKeys() satisfies ApiKeyRecord[] };
    case "get_gateway_models": return demoCatalog(args?.region === "global" ? "global" : "cn") satisfies CatalogSnapshot;
    case "get_account_strategy": return demoStrategyMap() satisfies AccountStrategyMap;
    /* P11：禁用偏好只读命令。演示数据**如实为空**（默认全开，D27）——
       截图里若凭空标出「已禁用」会误导用户以为装上就有模型被关掉。
       ⚠️ **例外**：Qoder 国内版演示里**真的**有一条被禁用（`demoQoderGatewayModels`
       把 `Kimi-K3` 标成 `disabled`，与原型 `GATEWAY["qoder-cn"]` 一致）。
       两份数据必须**同源**：清单说「已禁用」而这里说「没禁用」，表格与计数就会各说各话
       （实测：行不标灰、计数显示 4/4 —— 正是「图在撒谎」）。 */
    case "get_disabled_models": {
      /* 形状与真机同构（键 = **作用域**）。 */
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "wb-cn");
      return { scope, ids: scope === "qoder-cn" ? ["Kimi-K3"] : [] };
    }
    /* 模型降级链（P13）：演示站给**真实形状**的链 —— 目标里留一个「闸门中」的，
       这样状态点（黄）与诊断带都会出现。全绿的空壳截图看不出这功能在解决什么问题。
       ⚠️ 模型名必须与 `demoCatalog` **同源**（GLM-5.3 / GLM-5.2 / DeepSeek-V4-Pro）：
       两边不一致时抽屉里的下拉一个都匹配不上，链会显示成一串空占位符。 */
    case "get_model_fallback": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "wb-cn");
      const now = Date.now();
      const chains =
        scope === "wb-cn"
          ? [
              {
                from: "GLM-5.3",
                targets: [
                  // 目录里 GLM-5.2 也不支持图片（见表格「图片输入」列）⇒ 与真实派生保持一致：
                  // 一个目标可以同时「闸门中」+「不支持图片」，两条诊断都会出现。
                  { model: "GLM-5.2", state: "gated", gated_for_secs: 42, caps_lost: ["image"] },
                  // 这一条让「不支持图片输入」的诊断在演示站也能看见（真实数据来自目录声明）。
                  { model: "DeepSeek-V4-Pro", state: "healthy", gated_for_secs: null, caps_lost: ["image"] },
                ],
                triggers: ["gate", "model_rate", "model_blocked", "server"],
                enabled: true,
              },
              {
                from: "GLM-5.2",
                targets: [
                  { model: "DeepSeek-V4-Pro", state: "healthy", gated_for_secs: null, caps_lost: [] },
                ],
                triggers: ["gate", "model_rate"],
                enabled: true,
              },
            ]
          : [];
      return {
        scope,
        enabled: chains.length > 0,
        chains,
        max_targets: 2,
        baseline: ["gate", "model_rate", "model_blocked"],
        events:
          scope === "wb-cn"
            ? [
                {
                  scope: "wb-cn",
                  at_ms: now - 6 * 60_000,
                  from: "GLM-5.3",
                  path: ["GLM-5.2", "DeepSeek-V4-Pro"],
                  reason: "model_rate",
                  account: "jackey",
                  ms: 3800,
                  result: "degraded",
                },
                {
                  scope: "wb-cn",
                  at_ms: now - 24 * 60_000,
                  from: "GLM-5.3",
                  path: ["GLM-5.2"],
                  reason: "model_gate",
                  account: "jackey",
                  ms: 1200,
                  result: "degraded",
                },
                {
                  scope: "wb-cn",
                  at_ms: now - 41 * 60_000,
                  from: "GLM-5.3",
                  path: [],
                  reason: "",
                  account: "jackey",
                  ms: 300,
                  result: "blocked",
                },
              ]
            : [],
      };
    }
    /* 降级链**预演**（P13）：后端是纯计算（零副作用），所以演示模式也照形状返回。
       演示数据里 GLM-5.2 是「闸门中」的那个 —— 预演要如实跳过它，否则截图在撒谎。 */
    case "get_fallback_stats": {
      const scope = String((args as { scope?: unknown })?.scope ?? "wb-cn");
      const days = 7;
      const items = Array.from({ length: days }, (_, index) => {
        const date = new Date(Date.now() - index * 86_400_000);
        const iso = date.toISOString().slice(0, 10);
        // 前三天给点真实感：降级确实发生过，不是「全 0」的空壳。
        const degraded = index === 0 ? 3 : index === 1 ? 5 : index === 2 ? 2 : 0;
        const failed = index === 0 ? 1 : 0;
        return { date: iso, degraded, failed };
      });
      return {
        scope,
        days: items,
        total: {
          degraded: items.reduce((sum, item) => sum + item.degraded, 0),
          failed: items.reduce((sum, item) => sum + item.failed, 0),
        },
      };
    }
    case "preview_model_fallback": {
      const payload = (args ?? {}) as { from?: unknown; targets?: unknown };
      const from = String(payload.from ?? "");
      const targets = Array.isArray(payload.targets)
        ? payload.targets.filter((item): item is string => typeof item === "string")
        : [];
      const steps = [
        { model: from, role: "primary", action: "try", gated_for_secs: null as number | null },
        ...targets.slice(0, 2).map((model) =>
          model === "GLM-5.2"
            ? { model, role: "target", action: "skip_gated", gated_for_secs: 42 }
            : { model, role: "target", action: "try", gated_for_secs: null as number | null },
        ),
      ];
      return { ok: true, scope: String((args as { scope?: unknown })?.scope ?? "wb-cn"), steps };
    }
    /* 图片能力覆盖（issue #101）：演示站给一条「手动指定」样例，让三态都能画出来
       （其余模型缺键 = 跟随上游）。写操作 `set_model_image_cap` 不进演示面。 */
    case "get_model_image_caps": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "wb-cn");
      return { scope, caps: scope === "wb-cn" ? { "deepseek-v4.1-flash": true } : {} };
    }
    case "get_gateway_logs": return { logs: demoGatewayLogs() satisfies GatewayLogEntry[] };
    // C2 · 选号决策台账（只读归因）：演示站无历史决策 ⇒ 空表（前端显示空态，不造假）。
    case "route_decisions_recent": return { decisions: [] };
    case "route_metrics": return {
      sampleCount: 0,
      successCount: 0,
      failoverCount: 0,
      successRate: null,
      failoverRate: null,
      ttftP50Ms: null,
      ttftP95Ms: null,
      ttftAvgMs: null,
      totalP95Ms: null,
      cacheHitRate: null,
      promptTokens: 0,
      completionTokens: 0,
      cachedTokens: 0,
    };
    /* 限流探测**只读**状态：演示站从未跑过探测 ⇒ 如实返回 idle（与真机 `model_probe::status` 同形）。
       `probe_start` / `probe_cancel` 是写操作，不进 DEMO_READ_COMMANDS，由 DemoAction 统一拦截。 */
    case "probe_status": return { phase: "idle" };
    /* 探测结果台账（跨重启）：演示站从未探过 ⇒ 空表 + `updated_at_ms: null`。
       ⚠️ 返回 `cells: []` 而不是 `null`：前端按 `cells.length` 判断「没探过」。 */
    case "probe_ledger":
      return {
        scope: String((args as { scope?: unknown } | undefined)?.scope ?? "wb-cn"),
        updated_at_ms: null,
        cells: [],
      };
    // ---- Trae 分区（只读；写操作不进这里，由 DemoAction 统一拦截）----
    case "get_trae_env": return demoTraeEnv();
    case "get_trae_variants": return demoTraeVariants();
    case "get_trae_capabilities": return demoTraeCapabilities();
    case "get_trae_accounts": return demoTraeAccounts();
    case "get_trae_checkin_status": return demoTraeCheckinStatus();
    /* issue #47：逐账号「今日」只读重取（演示数据保留「缺席 / 读失败 / 不可得」三条边界）。 */
    case "get_trae_checkin_status_map": return demoTraeCheckinStatusMap(demoAccountIds(args));
    case "get_trae_account_token_today": return demoTraeAccountTokenToday();
    case "get_trae_credits": return demoTraeCredits();
    case "get_trae_profiles": return demoTraeProfiles(args);
    case "get_trae_settings": return demoTraeSettings();
    case "get_trae_token_statistics":
      return demoTraeTokenStatistics(typeof args?.days === "number" ? args.days : undefined);
    case "get_trae_logs": return demoTraeLogs(args);
    case "runtime_logs": return demoRuntimeLogs(args);
    case "get_trae_gateway_config": return demoTraeGatewayConfig();
    case "trae_gateway_status": return demoTraeGatewayStatus();
    case "get_trae_gateway_models": return demoTraeGatewayModels(args);
    case "get_trae_client_models": return demoTraeClientModels(args);
    case "list_trae_api_keys": return demoTraeApiKeys();
    case "get_trae_gateway_logs": return demoTraeGatewayLogs();
    /* P9 · 悬浮窗**只读**快照。
       ⚠️ 演示数据**如实**反映「本期只接已有数据源的来源」：演示时没有进行中的操作 ⇒
       **结构化空态**（`items: []` + `source: "unavailable"`），由 T03 渲染空态四要素。
       **绝不**为「看起来丰富」塞演示行（P9 §1.3 / §6 R7）——真实 provider 同款
       （见 `src-tauri/src/commands.rs::companion_snapshot`）。 */
    case "companion_status": return {
      items: [],
      source: "unavailable",
      updated_at: Date.now(),
    } satisfies CompanionSnapshot;
    /* P15 · 外部 Agent 会话监听状态（**只读**）。
       ⚠️ 演示站**必须**如实反映「默认关、什么都没装」：`enabled: false` + 空 `slots`。
       演示环境绝不能出现「看起来已经装了 hook」的假象 —— 那会让读者以为本工具
       会偷偷改客户端配置（真实实现是默认关 + 用户显式同意，见 P15 决策 D41）。 */
    case "get_agent_hook_status": return {
      enabled: false,
      port: 57893,
      slots: [],
    } satisfies AgentHookStatus;
    /* Qoder（第三个平台）· 只读两条 —— 与 `DEMO_READ_COMMANDS` 的登记一一对应
       （门禁 `check-api-contract.cjs` 校验 case 存在，缺了演示模式会抛
       「演示模式缺少只读数据」）。 */
    case "get_qoder_accounts": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "");
      return demoQoderAccounts(scope);
    }
    case "get_qoder_local_sources": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "");
      return demoQoderLocalSources(scope);
    }
    /* issue #111 · 逐资源包明细（只读）。演示里给三条**不同状态**的包 + 一条套餐占位，
       截图能同时看到「正常 / 临期 / 已过期 / 零额度」四种行内形态。 */
    case "qoder_credits": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "");
      return demoQoderCredits(scope);
    }
    case "qoder_web_credit_packs": {
      const uid = String((args as { uid?: unknown } | undefined)?.uid ?? "");
      return demoQoderWebPacks(uid);
    }
    case "qoder_web_session_status":
      /* 演示站「已登录」：浮层直接展示逐包，不需要登录引导。 */
      return {
        hasSession: true,
        expired: false,
        pending: false,
        source: "stored",
        cookieNames: ["qoder_session"],
        savedAtMs: Date.now() - 3_600_000,
        verifiedAtMs: Date.now() - 600_000,
      };
    /* 登录窗 Cookie 探针（只读、不打上游）：演示站没有登录窗 ⇒ 如实回「没开」。
       ⚠️ 不要在这里假装 `windowOpen: true` + 有 cookie：那会让演示端的登录轮询
       永远「发现变化」并去调 probe，而 probe 在演示面里是动作（不可用）。 */
    /* 逐包出站代理配置（只读）：演示站没有代理需求，如实回「直连」。 */
    case "qoder_web_proxy_get":
      return {
        cn: "",
        global: "",
      } satisfies QoderWebProxyConfig;
    case "qoder_web_window_cookies":
      return {
        windowOpen: false,
        cookieCount: 0,
        cookieNames: [] as string[],
        fingerprint: "",
      } satisfies QoderWebWindowCookies;
    case "qoder_program_status": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "");
      return demoQoderPrograms(scope);
    }
    case "qoder_usage": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "");
      return demoQoderUsage(scope);
    }
    /* issue #47：逐账号「今日签到状态」（只读；演示数据保留「缺席 / 未开放」两条边界）。 */
    case "qoder_checkin_status_map": return demoQoderCheckinStatusMap(demoAccountIds(args));
    /* 自动签到台账（只读）：演示里给一轮「09:00 跑过、等 10:05 补跑」，把新文案也拍进去。 */
    case "qoder_checkin_logs":
      return demoQoderCheckinLogs();
    /* 限额护栏视图（只读）：演示里三条状态各占一个账号，截图能同时看到。 */
    case "qoder_gateway_quota":
      return demoQoderGatewayQuota();
    /* 一次性 Pro 升级包（+1800）：演示里**活动在线且可领**，截图才看得到入口。 */
    case "qoder_pro_pack_status":
      return { available: true, eligible: true, error: null };
    case "qoder_pro_pack_claim":
      return {
        ok: true,
        already: false,
        available: true,
        message: "已领取 Pro 升级包（+1800 积分）",
      };
    /* Qoder 网关（只读五条）—— 形状与真机逐字段同构（snake_case / 未过滤清单 +
       逐条 `disabled` / 来源三级）。写操作（保存配置 / 建 Key / 吊销…）不进演示只读面。 */
    case "get_qoder_gateway_config": return demoQoderGatewayConfig();
    case "qoder_gateway_status": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "qoder-cn");
      return demoQoderGatewayStatus(scope);
    }
    case "get_qoder_gateway_models": {
      const scope = String((args as { scope?: unknown } | undefined)?.scope ?? "qoder-cn");
      return demoQoderGatewayModels(scope);
    }
    case "list_qoder_api_keys": return demoQoderApiKeys();
    case "get_qoder_gateway_logs": return demoQoderGatewayLogs();
    /* P7 全局备份：只登记**只读**命令（导出 / 预览 / 导入 / 恢复是动作，不进演示只读面 ——
       由页面侧的错误提示处理）。`get_auto_backup_config` **如实返回默认开**（§7 #7），
       否则截图会误导成「装上就是关着的」。 */
    case "export_backup": return demoBackupEnvelope();
    case "list_auto_backups": return demoAutoBackups();
    case "get_auto_backup_config": return { enabled: true } satisfies AutoBackupConfig;
    case "migration_frozen_status":
      return { frozen: false, frozenAt: null, reason: null, invalid: false } satisfies MigrationFrozenStatus;
/* 四 tab 移植（只读）：使用量 / Agent 会话 / 供应商 / Agent 绑定 —— 演示数据与
       真实后端同形且非空；写操作不进 DEMO_READ_COMMANDS（见 client.ts）。 */
    case "usage_stats_overview": return demoUsageOverview(demoPayload(args)) satisfies UsageStatsOverview;
    case "usage_stats_logs": return demoUsageLogsPage(demoPayload(args)) satisfies PaginatedLogs;
    /* v18 D2：单条请求明细（只读；命中 demo 日志返回同形记录，未命中诚实 found:false）。 */
    case "usage_stats_request_detail": return demoUsageRequestDetail(String(args?.requestId ?? demoPayload(args).requestId ?? ""));
    case "usage_stats_pricing": return DEMO_USAGE_PRICING;
    /* A3/A4：本月耗尽预测 / 质量账本（只读；demo 给确定性零值 / 空组，不伪造用量）。 */
    case "get_quota_forecast": return demoQuotaForecast();
    case "get_quality_ledger": return demoQualityLedger();
    case "agent_sessions_list": return demoAgentSessionsPayload() satisfies AgentSessionsListPayload;
    case "agent_sessions_messages": return demoAgentSessionMessagesPayload(demoPayload(args));
    /* A4 会话删除：对齐后端 agent_sessions::delete 的 { success, error? }（失败不抛）。
       demo 从内存种子按 sessionId / sourcePath 移除；空参或未命中返回 success:false（冒烟不抛）。 */
    case "agent_sessions_delete": {
      // call() 按桌面 payload:Value 约定包一层 { payload }；与其它 demo 命令一致解包，
      // 否则演示模式下删除永远命中失败分支（v20 B5/B13 浏览器复验时发现）。
      const body = demoPayload(args);
      const sessionId = String(body?.sessionId ?? "");
      const sourcePath = String(body?.sourcePath ?? "");
      const index = DEMO_AGENT_SESSIONS.findIndex(
        (session) => session.sessionId === sessionId || (sourcePath !== "" && session.sourcePath === sourcePath),
      );
      if (index < 0) return { success: false, error: "演示会话不存在或已被删除" };
      const [removed] = DEMO_AGENT_SESSIONS.splice(index, 1);
      return { success: true, removed: 1, sessionId: removed.sessionId } satisfies { success: boolean; removed: number; sessionId: string };
    }
    /* v18 D3：跨会话正文搜索 demo —— 只读、确定性空结果，不伪造会话正文片段。 */
    case "agent_sessions_search_content": {
      // v19 修复：call() 按桌面 payload:Value 约定包一层 { payload }，这里与其它 demo 命令一样兼容
      // { payload: { query } } 与平铺 { query }，避免回显 query 为空串。
      const body = ((args as { payload?: unknown } | undefined)?.payload ?? args) as { query?: unknown } | undefined;
      return {
        query: String(body?.query ?? (args as { query?: unknown } | undefined)?.query ?? ""),
        total: 0,
        scannedFiles: 0,
        hits: [],
      } satisfies AgentSessionContentSearchPayload;
    }
    case "gateway_providers_list": return demoGatewayProvidersPayload() satisfies GatewayProvidersPayload;
    /* A2 独立端口：status 只读投影；restart 为 demo 内存态模拟动作（同 account_delete 先例，不触真实进程）。 */
    case "dedicated_port_status": return demoDedicatedPortStatus();
    case "dedicated_port_restart": {
      const id = String(args?.id ?? "");
      const current = id ? demoDedicatedPortStatus()[id] : undefined;
      return { ok: true, dedicatedStatus: current ?? { running: true } };
    }
    case "agent_bindings_list": return demoAgentBindingsPayload();
    /* 二.14：客户端接入只读三件（status / plan 预检 / test 无副作用探测）；apply/restore 是写操作，不 mock。
       plan 透传 target；test 空参也安全（smoke 会以空参调用全部 case）。 */
    case "agent_wiring_status": return demoAgentWiringStatus();
    case "agent_wiring_plan": return demoAgentWiringPlan(typeof args?.target === "string" ? args.target : undefined);
    case "agent_wiring_test": return demoAgentWiringTest();
    /* 第四轮：apply/restore 为 demo 内存态模拟写（目标 wired / 复原 not-wired），不写真实 settings.json。 */
    case "agent_wiring_apply": return demoAgentWiringApply(typeof args?.target === "string" ? args.target : undefined);
    case "agent_wiring_restore": return demoAgentWiringRestore(typeof args?.target === "string" ? args.target : undefined);
    /* v4 控制面轻量持久化：演示模式给与后端 default_policies 同形的默认空结构，
       写命令 save_v4_policies 写进会话内内存态（get 回读一致）。 */
    case "get_v4_policies":
      return { policies: demoClone(demoV4Policies()) satisfies V4Policies };
    case "save_v4_policies": {
      const submitted = (args as { policies?: unknown } | undefined)?.policies;
      return { ok: true, policies: demoClone(demoSaveV4Policies(submitted)) satisfies V4Policies };
    }
    /* 第五轮：汇率刷新固定 fixture（写回 demo policies 内存态，get_v4_policies 回读一致）。 */
    case "refresh_fx_rates":
      return demoRefreshFxRates();
    /* 第五轮：个人覆写层 profile.local.json 读 / 写（demo 内存态，校验语义对齐后端）。 */
    case "get_local_profile":
      return demoGetLocalProfile();
    case "save_local_profile": {
      // 生产 call() 按桌面 payload:Value 约定包一层 { payload: { content, force } }；
      // smoke 直调 screenshotDemoResponse 时可能传平铺 { content, force }，两者兼容。
      const body = (args?.payload ?? args) as
        | { content?: unknown; force?: unknown }
        | undefined;
      const content = typeof body?.content === "string" ? body.content : "";
      const force = body?.force === true;
      return demoSaveLocalProfile(content, force);
    }
    /* 第六轮：项目级 .buddy/profile.local.json 读 / 写（demo 按 projectId 内存态）。 */
    case "get_project_local_profile": {
      const projectId = typeof args?.projectId === "string" ? args.projectId : undefined;
      return demoGetProjectLocalProfile(projectId);
    }
    case "save_project_local_profile": {
      // 生产 call() 包一层 { payload: { projectId, content, force } }；smoke 直调兼容平铺。
      const body = (args?.payload ?? args) as
        | { projectId?: unknown; content?: unknown; force?: unknown }
        | undefined;
      const projectId = typeof body?.projectId === "string" ? body.projectId : "default";
      const content = typeof body?.content === "string" ? body.content : "";
      const force = body?.force === true;
      return demoSaveProjectLocalProfile(projectId, content, force);
    }
    // 授权中心 P0+P1 · 跨 Agent 账号族（10 家服务；夹具见 ./demo/accounts-auth.ts）。
    case "accounts_overview":
    case "accounts_login_start":
    case "accounts_login_poll":
    case "accounts_login_submit":
    case "accounts_login_cancel":
    case "accounts_collect":
    case "accounts_set_default":
    case "accounts_switch_app":
    case "accounts_relogin":
    case "accounts_remove_preview":
    case "accounts_remove":
    case "accounts_quota_refresh":
    case "accounts_open_terminal":
      return demoAccountsAuth(command, args);
    // P6 · 供应商导入：preview 只读（DEMO_READ_COMMANDS），apply 模拟写（DEMO_SIMULATED_WRITE_COMMANDS）。
    // 夹具见 ./demo/providers-import.ts：纯内存，不读真实文件 / 剪贴板，不写真实台账 / 授权账号。
    case "providers_import_preview":
      return demoProvidersImportPreview(args);
    case "providers_import_apply":
      return demoProvidersImportApply(args);
    // 波次八 P5 B7 · 供应商额度 / 余额 / 预算 / 告警 / 签到 / 预热：固定夹具（DEMO_SIMULATED_WRITE_COMMANDS）。
    // 夹具见 ./demo/quota.ts：纯内存，不读真实文件 / 不触网络 / 不写 providers_quota_state.json。
    case "providers_balance_probe":
    case "providers_usage_probe":
    case "providers_budget_status":
    case "providers_models_refresh":
    case "providers_checkin":
    case "providers_warmup_now":
      return demoProviderQuota(command, args);
    case "fusion_strategy_pick_preview": return { ok: true, demo: true, previewOf: "fusion_strategy_pick_preview" };
    case "fusion_netproxy_decide_preview": return { ok: true, demo: true, previewOf: "fusion_netproxy_decide_preview" };
    case "fusion_region_alias_resolve": return { ok: true, demo: true, previewOf: "fusion_region_alias_resolve" };
    case "fusion_config_apply_preview": return { ok: true, demo: true, previewOf: "fusion_config_apply_preview" };
    case "fusion_merge_aggregate_models": return { ok: true, demo: true, previewOf: "fusion_merge_aggregate_models" };
    case "fusion_provider_schema_describe": return { ok: true, demo: true, previewOf: "fusion_provider_schema_describe" };
    case "fusion_provider_schema_validate": return { ok: true, demo: true, previewOf: "fusion_provider_schema_validate" };
    case "fusion_deeplink_import_preview": return { ok: true, demo: true, previewOf: "fusion_deeplink_import_preview" };
    case "fusion_skill_security_scan": return { ok: true, demo: true, previewOf: "fusion_skill_security_scan" };
    case "fusion_desktop_shell_audit": return { ok: true, demo: true, previewOf: "fusion_desktop_shell_audit" };
    case "fusion_brand_icons_report": return { ok: true, demo: true, previewOf: "fusion_brand_icons_report" };
    case "fusion_schema_safety_check": return { ok: true, demo: true, previewOf: "fusion_schema_safety_check" };
    case "fusion_yaml_merge_preview": return { ok: true, demo: true, previewOf: "fusion_yaml_merge_preview" };
    case "fusion_balance_dsl_eval": return { ok: true, demo: true, previewOf: "fusion_balance_dsl_eval" };
    case "fusion_vendor_balance_parse": return { ok: true, demo: true, previewOf: "fusion_vendor_balance_parse" };
    case "fusion_presets_search": return { ok: true, demo: true, previewOf: "fusion_presets_search" };
    case "fusion_search_standin_plan": return { ok: true, demo: true, previewOf: "fusion_search_standin_plan" };
    case "fusion_delta_plan_upgrade": return { ok: true, demo: true, previewOf: "fusion_delta_plan_upgrade" };
    case "fusion_delta_verify_patch": return { ok: true, demo: true, previewOf: "fusion_delta_verify_patch" };
    case "fusion_wire_decode_preview": return { ok: true, demo: true, previewOf: "fusion_wire_decode_preview" };
    case "fusion_outbound_compression_preview": return { ok: true, demo: true, previewOf: "fusion_outbound_compression_preview" };
    case "fusion_aggregate_catalog_preview": return { ok: true, demo: true, previewOf: "fusion_aggregate_catalog_preview" };
    case "fusion_codex_catalog_preview": return { ok: true, demo: true, previewOf: "fusion_codex_catalog_preview" };
    case "fusion_skills_archive_preview": return { ok: true, demo: true, previewOf: "fusion_skills_archive_preview" };
    case "fusion_pull_sync_plan_preview": return { ok: true, demo: true, previewOf: "fusion_pull_sync_plan_preview" };
    case "fusion_restore_args_preview": return { ok: true, demo: true, previewOf: "fusion_restore_args_preview" };
    case "fusion_restore_plan_preview": return { ok: true, demo: true, previewOf: "fusion_restore_plan_preview" };
    case "fusion_route_activity_preview": return { ok: true, demo: true, previewOf: "fusion_route_activity_preview" };
    case "fusion_route_access_preview": return { ok: true, demo: true, previewOf: "fusion_route_access_preview" };
    case "fusion_route_replay_preview": return { ok: true, demo: true, previewOf: "fusion_route_replay_preview" };
    case "fusion_txn_journal_selftest": return { ok: true, demo: true, previewOf: "fusion_txn_journal_selftest" };
    case "fusion_data_move_precheck_preview": return { ok: true, demo: true, previewOf: "fusion_data_move_precheck_preview" };
    case "fusion_migration_stats_preview": return { ok: true, demo: true, previewOf: "fusion_migration_stats_preview" };
    case "fusion_session_rescan_selftest": return { ok: true, demo: true, previewOf: "fusion_session_rescan_selftest" };
    case "fusion_nonfile_link_verify_preview": {
      const pm = String((args as Record<string, unknown> | undefined)?.probeMode ?? "none");
      const statusKind = pm === "added" ? "added" : pm === "not_added" ? "not_added" : "unknown";
      const label = statusKind === "added" ? "已接入" : statusKind === "not_added" ? "未接入" : "请在目标应用确认";
      return {
        ok: true,
        demo: true,
        channelKind: "import_link",
        statusKind,
        unknownReason: statusKind === "unknown" ? (pm === "read_failed" ? "probe_read_failed" : "no_probe_exposed") : null,
        userFacingLabel: label,
        isConfirmedAdded: statusKind === "added",
        checksPassed: [],
        checksFailed: [],
        linkPreview: { scheme: "cindy://provider/import?", maskedPayload: {}, endpointsCount: 3 },
        readOnly: true,
      };
    }
    case "fusion_fork_audit_validate": return { ok: true, demo: true, previewOf: "fusion_fork_audit_validate" };
    case "fusion_compression_preview": return { ok: true, demo: true, previewOf: "fusion_compression_preview" };
    default: throw new Error(t("shared.demo.error.missingReadOnly", { command }));
  }
}
