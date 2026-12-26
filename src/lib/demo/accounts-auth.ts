// 演示模式（demo / 截图站）授权中心账号族夹具：10 个客户端 Agent 的内存态账号视图。
//
// 全部为会话内内存态（刷新即复原），不读真实用户数据、不触发真实进程 / 网络 / 文件写。
// 形状与 src/lib/api/upstream-accounts.ts 的 TS 类型逐字段对齐，供 screenshotDemoResponse
// 的 `accounts_*` case 分发。

/** 演示账号额度快照（脱敏：不含凭据）。 */
interface DemoQuota {
  plan: string | null;
  windows: Array<{ id: string; used: number | null; limit: number | null; resetAt: number | null }>;
  credits: {
    balance: number | null;
    used: number | null;
    remaining: number | null;
    unlimited: boolean;
    resetCredits: number | null;
  } | null;
  balance: number | null;
  fetchedAt: number | null;
  source: string | null;
}

/** 演示账号视图（脱敏：不含任何凭据）。 */
interface DemoAccount {
  id: string;
  agentId: string;
  credentialKind: "manual" | "api-key" | "oauth" | "snapshot";
  identity: { login: string | null; plan: string | null; org: string | null; edition: string | null };
  default: boolean;
  inUse: boolean;
  nativeSlot: string | null;
  needsRelogin: boolean;
  expiresAt: number | null;
  quota: DemoQuota | null;
  hasSecret: boolean;
}

/** 演示内存态：单个 Agent 下的账号列表。 */
interface DemoAgentState {
  agentId: string;
  accounts: DemoAccount[];
}

const DEMO_AGENT_IDS = [
  "claude",
  "codex",
  "copilot",
  "grokbuild",
  "kimi",
  "dsh",
  "agy",
  "workbuddy",
  "codebuddy",
  "qoder",
];

function demoQuota(plan: string, used: number, limit: number): DemoQuota {
  const remaining = Math.max(limit - used, 0);
  return {
    plan,
    windows: [
      { id: "demo-window", used, limit, resetAt: Date.now() + 86_400_000 },
    ],
    credits: { balance: remaining, used, remaining, unlimited: false, resetCredits: 0 },
    balance: remaining,
    fetchedAt: Date.now(),
    source: "demo",
  };
}

function seedAccount(
  agentId: string,
  id: string,
  fields: Partial<DemoAccount> & Pick<DemoAccount, "identity">,
): DemoAccount {
  return {
    agentId,
    credentialKind: "oauth",
    default: false,
    inUse: false,
    nativeSlot: null,
    needsRelogin: false,
    expiresAt: null,
    quota: demoQuota(fields.identity.plan ?? "Free", 80, 5000),
    hasSecret: true,
    ...fields,
    id,
  };
}

const state: { agents: DemoAgentState[] } = {
  agents: DEMO_AGENT_IDS.map((agentId) => ({ agentId, accounts: [] })),
};

// 每个授权服务 1–2 个演示账号（覆盖 oauth / snapshot 两种凭据形态与原生槽位）。
state.agents
  .find((a) => a.agentId === "codex")
  ?.accounts.push(
    seedAccount("codex", "demo-codex-1", {
      identity: { login: "demo@codex", plan: "Pro", org: "Demo Org", edition: "Pro" },
      default: true,
      inUse: true,
      nativeSlot: "slot-1",
      expiresAt: Date.now() + 30 * 24 * 3600 * 1000,
    }),
    seedAccount("codex", "demo-codex-2", {
      identity: { login: "backup@codex", plan: "Free", org: null, edition: null },
      needsRelogin: true,
    }),
  );
state.agents
  .find((a) => a.agentId === "copilot")
  ?.accounts.push(
    seedAccount("copilot", "demo-copilot-1", {
      identity: { login: "demo@copilot", plan: "Business", org: "Demo Inc", edition: "Business" },
      default: true,
      inUse: true,
      nativeSlot: "slot-1",
      expiresAt: Date.now() + 60 * 24 * 3600 * 1000,
    }),
  );
state.agents
  .find((a) => a.agentId === "grokbuild")
  ?.accounts.push(
    seedAccount("grokbuild", "demo-grok-1", {
      identity: { login: "demo@grokbuild", plan: "Pro", org: null, edition: null },
      default: true,
    }),
  );
// ── P1 七家（claude / kimi / dsh / agy / workbuddy / codebuddy / qoder）──
state.agents
  .find((a) => a.agentId === "claude")
  ?.accounts.push(
    seedAccount("claude", "demo-claude-1", {
      identity: { login: "demo@claude", plan: "Max", org: "Demo Org", edition: "cli" },
      credentialKind: "snapshot",
      default: true,
      inUse: true,
      nativeSlot: "file-set",
    }),
    seedAccount("claude", "demo-claude-2", {
      identity: { login: "team@claude", plan: "Pro", org: null, edition: "cli" },
      credentialKind: "snapshot",
      nativeSlot: "file-set",
    }),
  );
state.agents
  .find((a) => a.agentId === "kimi")
  ?.accounts.push(
    seedAccount("kimi", "demo-kimi-1", {
      identity: { login: "demo@kimi", plan: "Pro", org: null, edition: "cli" },
      default: true,
      inUse: true,
      nativeSlot: "file-set",
    }),
  );
state.agents
  .find((a) => a.agentId === "dsh")
  ?.accounts.push(
    seedAccount("dsh", "demo-dsh-1", {
      identity: { login: "demo@deepseek", plan: null, org: null, edition: "wallet" },
      default: true,
      inUse: true,
      nativeSlot: "file-set",
      quota: {
        plan: null,
        windows: [],
        credits: { balance: 128.5, used: null, remaining: 128.5, unlimited: false, resetCredits: null },
        balance: 128.5,
        fetchedAt: Date.now(),
        source: "demo",
      },
    }),
  );
state.agents
  .find((a) => a.agentId === "agy")
  ?.accounts.push(
    seedAccount("agy", "demo-agy-1", {
      identity: { login: "demo@gmail.com", plan: null, org: null, edition: "keychain" },
      default: true,
      inUse: true,
      nativeSlot: "keychain",
    }),
  );
state.agents
  .find((a) => a.agentId === "workbuddy")
  ?.accounts.push(
    seedAccount("workbuddy", "demo-wb-1", {
      identity: { login: "demo@workbuddy", plan: "个人版", org: "workbuddy.cn", edition: "cn" },
      credentialKind: "snapshot",
      default: true,
      inUse: true,
      nativeSlot: "file-set",
    }),
    seedAccount("workbuddy", "demo-wb-2", {
      identity: { login: "work@workbuddy", plan: null, org: "workbuddy.cn", edition: "cn" },
      credentialKind: "snapshot",
      nativeSlot: "file-set",
    }),
  );
state.agents
  .find((a) => a.agentId === "codebuddy")
  ?.accounts.push(
    seedAccount("codebuddy", "demo-codebuddy-1", {
      identity: { login: "demo@codebuddy", plan: "Pro", org: "codebuddy.cn", edition: "codebuddy.cn" },
      credentialKind: "snapshot",
      default: true,
      inUse: true,
      nativeSlot: "file-set",
    }),
  );
state.agents
  .find((a) => a.agentId === "qoder")
  ?.accounts.push(
    seedAccount("qoder", "demo-qoder-1", {
      identity: { login: "demo@qoder", plan: null, org: "demo-uid-1", edition: "cn" },
      credentialKind: "snapshot",
      default: true,
      inUse: true,
      nativeSlot: "file-set",
    }),
  );

/** 演示模式：method 字面量 → 登录流形态（与真实后端 `FlowKind` 一致）。 */
function demoFlowKindOf(method: unknown): "device" | "browser" | "paste" | "cli" | "snapshot" {
  const m = typeof method === "string" ? method : "";
  if (m === "browser" || m === "browserPkce") return "browser";
  if (m === "paste" || m === "pasteCallback") return "paste";
  if (m === "cli" || m === "cliSignin") return "cli";
  if (m === "snapshot" || m === "snapshotCollect") return "snapshot";
  return "device";
}

function buildView(agent: DemoAgentState): {
  agentId: string;
  capacity: { total: number; enabled: number; needsRelogin: number; defaultAccountId: string | null };
  sections: { platform: Record<string, unknown>; external: Record<string, unknown>; ledger: Record<string, unknown>; auth: Record<string, unknown> };
  accounts: DemoAccount[];
} {
  const accounts = agent.accounts;
  return {
    agentId: agent.agentId,
    capacity: {
      total: accounts.length,
      enabled: accounts.length,
      needsRelogin: accounts.filter((a) => a.needsRelogin).length,
      defaultAccountId: accounts.find((a) => a.default)?.id ?? null,
    },
    sections: { platform: {}, external: {}, ledger: {}, auth: {} },
    accounts,
  };
}

/**
 * 授权中心账号族演示夹具。
 * 空参 `{}` 下任何分支都不抛错、不返回 undefined；返回形状与后端同构。
 */
export function demoAccountsAuth(command: string, args: Record<string, unknown> = {}): unknown {
  switch (command) {
    case "accounts_overview": {
      const agentId = typeof args.agentId === "string" ? args.agentId : null;
      const agents = state.agents.map(buildView);
      return { agents: agentId ? agents.filter((view) => view.agentId === agentId) : agents };
    }
    case "accounts_login_start":
    case "accounts_relogin": {
      const kind = demoFlowKindOf(args.method);
      const base = {
        flowId: `demo-flow-${kind}`,
        kind,
        url: null as string | null,
        userCode: null as string | null,
        verifyUrl: null as string | null,
        expiresAt: Date.now() + 600_000,
      };
      if (kind === "device") {
        return { ...base, userCode: "DEMO-CODE", verifyUrl: "https://example.invalid/device" };
      }
      if (kind === "browser" || kind === "paste") {
        return { ...base, url: "https://example.invalid/authorize" };
      }
      // cli / snapshot：不联网，等待用户在界面确认后读本机登录。
      return base;
    }
    case "accounts_login_poll":
      return { status: "pending", accountId: null, error: null };
    case "accounts_login_submit":
      return { status: "done", accountId: "demo-oauth", error: null };
    case "accounts_login_cancel":
      return { ok: true };
    case "accounts_collect": {
      const agentId = typeof args.agentId === "string" ? args.agentId : "";
      const agent = state.agents.find((a) => a.agentId === agentId);
      const first = agent?.accounts[0];
      return { accountId: first ? first.id : "demo-collected" };
    }
    case "accounts_set_default": {
      const agentId = typeof args.agentId === "string" ? args.agentId : "";
      const agent = state.agents.find((a) => a.agentId === agentId);
      if (agent && agent.accounts.length > 0) {
        const accountId = typeof args.accountId === "string" ? args.accountId : "";
        const target =
          agent.accounts.find((a) => a.id === accountId) ?? agent.accounts[0];
        for (const acc of agent.accounts) acc.default = acc.id === target.id;
      }
      return { ok: true };
    }
    case "accounts_switch_app": {
      const agentId = typeof args.agentId === "string" ? args.agentId : "";
      const agent = state.agents.find((a) => a.agentId === agentId);
      const accountId = typeof args.accountId === "string" ? args.accountId : "";
      const target = agent?.accounts.find((a) => a.id === accountId);
      if (agent && target) {
        for (const acc of agent.accounts) acc.inUse = acc.id === target.id;
        return {
          ok: true,
          appRunning: false,
          requiresRestart: (target.nativeSlot ?? "none") !== "none",
        };
      }
      return { ok: true, appRunning: false, requiresRestart: false };
    }
    case "accounts_remove_preview":
      return {
        impact: {
          isDefault: false,
          inUse: false,
          providerRefs: [],
          agentBindings: [],
          keyScopes: [],
        },
      };
    case "accounts_remove":
      return { ok: true };
    case "accounts_quota_refresh": {
      const accountId = typeof args.accountId === "string" ? args.accountId : null;
      const agentId = typeof args.agentId === "string" ? args.agentId : null;
      const all = args.all === true;
      let refreshed = 0;
      for (const agent of state.agents) {
        if (!all && agentId && agent.agentId !== agentId) continue;
        if (!all && !agentId && !accountId) continue;
        for (const acc of agent.accounts) {
          if (accountId && acc.id !== accountId) continue;
          if (acc.quota) acc.quota.fetchedAt = Date.now();
          refreshed += 1;
        }
      }
      return { refreshed };
    }
    case "accounts_open_terminal":
      return { ok: true };
    default:
      return { ok: false };
  }
}
