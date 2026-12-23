// 演示模式（demo / 截图站）三中心夹具：MCP 服务器 / Skills / 插件。
//
// 全部为会话内内存态（刷新即复原），不读真实用户数据、不触发真实进程 / 网络 / 文件写。
// 形状与 src/lib/api/center.ts 的 TS 类型逐字段对齐，供 screenshotDemoResponse 的
// `mcp_center_*` / `skill_center_*` / `agent_plugins_*` case 分发。

import type {
  AgentSkill,
  DiscoverableSkill,
  ImportSkillSelection,
  McpAppInfo,
  McpAppKey,
  McpApps,
  McpCenterServer,
  McpCenterView,
  McpConnectivityResult,
  McpServerDraft,
  McpSyncOutcome,
  PluginAppKey,
  PluginCatalog,
  PluginEntry,
  PluginListing,
  PluginMarketplace,
  SkillAppInfo,
  SkillBackupEntry,
  SkillCenterView,
  SkillRepo,
  SkillsShSkill,
  UnmanagedSkill,
} from "../api/center";

export const MCP_APP_LABELS: Record<McpAppKey, string> = {
  claude: "Claude Code",
  codex: "Codex",
  gemini: "Gemini CLI",
  grokbuild: "Grok Build",
  opencode: "OpenCode",
  agy: "Agy",
  copilot: "GitHub Copilot CLI",
  dsh: "DSH",
  kimi: "Kimi Code",
  codebuddy: "CodeBuddy",
  mcode: "MiniMax Code",
  hermes: "Hermes",
  workbuddy: "WorkBuddy",
  pi: "Pi",
  omp: "OMP",
  zcode: "ZCode",
  qoder: "Qoder CLI",
};

const ALL_MCP_APPS: McpAppKey[] = [
  "claude",
  "codex",
  "gemini",
  "grokbuild",
  "opencode",
  "agy",
  "copilot",
  "dsh",
  "kimi",
  "codebuddy",
  "mcode",
  "hermes",
  "workbuddy",
  "pi",
  "omp",
  "zcode",
  "qoder",
];

function emptyApps(): McpApps {
  const out = {} as McpApps;
  for (const app of ALL_MCP_APPS) out[app] = false;
  return out;
}

function appsOf(...keys: McpAppKey[]): McpApps {
  const out = emptyApps();
  for (const key of keys) out[key] = true;
  return out;
}

function argStr(args: Record<string, unknown> | undefined, key: string, fallback = ""): string {
  const value = args?.[key];
  return typeof value === "string" ? value : fallback;
}

function argBool(args: Record<string, unknown> | undefined, key: string): boolean {
  return args?.[key] === true;
}

// ---------------------------------------------------------------------------
// MCP 夹具
// ---------------------------------------------------------------------------

const mcpServers: McpCenterServer[] = [
  {
    id: "filesystem",
    name: "Filesystem",
    server: {
      command: "npx",
      args: ["-y", "@modelcontextprotocol/server-filesystem", "/demo/workspace"],
      env: {},
    },
    apps: appsOf("claude", "codex"),
    description: "本地文件系统读写 MCP 服务器（演示夹具）",
    homepage: "https://github.com/modelcontextprotocol/servers",
    docs: null,
    tags: ["files", "local"],
  },
  {
    id: "github",
    name: "GitHub",
    server: {
      type: "http",
      url: "https://api.githubcopilot.com/mcp/",
      headers: { Authorization: "Bearer ****" },
    },
    apps: appsOf("claude"),
    description: "GitHub 远程 MCP（演示夹具）",
    homepage: "https://github.com/github/github-mcp-server",
    docs: null,
    tags: ["git", "remote"],
  },
  {
    id: "context7",
    name: "Context7",
    server: { command: "npx", args: ["-y", "@upstash/context7-mcp"], env: {} },
    apps: emptyApps(),
    description: "实时文档检索 MCP（演示夹具）",
    homepage: null,
    docs: null,
    tags: ["docs"],
  },
];

const mcpUnreadable: { id: string; error: string }[] = [];
const mcpIgnored: string[] = [];

function mcpAppInfos(): McpAppInfo[] {
  return ALL_MCP_APPS.map((app) => ({
    app,
    label: MCP_APP_LABELS[app],
    path: `/demo/home/.${app}/mcp.json`,
    available: app !== "dsh",
  }));
}

function mcpView(): McpCenterView {
  return {
    servers: mcpServers.map((s) => ({ ...s, apps: { ...s.apps }, tags: [...s.tags] })),
    unreadable: mcpUnreadable.map((u) => ({ ...u })),
    discovery: { servers: [], failedApps: [] },
    ignored: [...mcpIgnored],
    appInfos: mcpAppInfos(),
  };
}

function mcpOkOutcomes(apps: McpAppKey[]): McpSyncOutcome[] {
  return apps.map((app) => ({ app, label: MCP_APP_LABELS[app], ok: true, error: null }));
}

function mcpCenter(args: Record<string, unknown> | undefined): unknown {
  const cmd = argStr(args, "__cmd");
  switch (cmd) {
    case "mcp_center_list":
      return mcpView();
    case "mcp_center_save": {
      const draft = args?.server as McpServerDraft | undefined;
      if (!draft || typeof draft.id !== "string" || !draft.id.trim()) {
        return undefined;
      }
      const id = draft.id.trim();
      const originalId = typeof draft.originalId === "string" ? draft.originalId : null;
      const apps = { ...emptyApps(), ...(draft.apps ?? {}) };
      const record: McpCenterServer = {
        id,
        name: (draft.name || id).trim(),
        server: draft.server ?? {},
        apps,
        description: draft.description ?? null,
        homepage: draft.homepage ?? null,
        docs: draft.docs ?? null,
        tags: Array.isArray(draft.tags) ? draft.tags : [],
      };
      const index = mcpServers.findIndex((s) => s.id === (originalId ?? id));
      if (index >= 0) mcpServers[index] = record;
      else mcpServers.push(record);
      return record;
    }
    case "mcp_center_delete": {
      const id = argStr(args, "id");
      const index = mcpServers.findIndex((s) => s.id === id);
      if (index < 0) return [];
      const [removed] = mcpServers.splice(index, 1);
      const enabled = ALL_MCP_APPS.filter((app) => removed.apps[app]);
      return mcpOkOutcomes(enabled);
    }
    case "mcp_center_toggle_app": {
      const serverId = argStr(args, "serverId");
      const app = argStr(args, "app") as McpAppKey;
      const enabled = argBool(args, "enabled");
      const server = mcpServers.find((s) => s.id === serverId);
      if (!server) return undefined;
      if (app in server.apps) server.apps[app] = enabled;
      return { ...server, apps: { ...server.apps } };
    }
    case "mcp_center_import":
      return { imported: 0, failures: [] };
    case "mcp_center_resync": {
      const apps = Array.isArray(args?.apps) ? (args?.apps as string[]) : undefined;
      const targets = (apps && apps.length > 0 ? apps : ALL_MCP_APPS.filter((a) => a !== "dsh")) as McpAppKey[];
      return mcpOkOutcomes(targets);
    }
    case "mcp_center_check": {
      const ids = Array.isArray(args?.ids) ? (args?.ids as string[]) : [];
      const targets = ids.length > 0 ? ids : mcpServers.map((s) => s.id);
      return targets.map((id, i): McpConnectivityResult => ({
        serverId: id,
        status: i % 3 === 2 ? "failed" : "connected",
        detail: i % 3 === 2 ? "演示：未在超时时间内收到 initialize 响应" : "initialize 握手成功（演示）",
      }));
    }
    case "mcp_center_ignore": {
      const ids = Array.isArray(args?.ids) ? (args?.ids as string[]) : [];
      for (const id of ids) if (!mcpIgnored.includes(id)) mcpIgnored.push(id);
      return [...mcpIgnored];
    }
    case "mcp_center_delete_unreadable": {
      const id = argStr(args, "id");
      const index = mcpUnreadable.findIndex((u) => u.id === id);
      if (index >= 0) mcpUnreadable.splice(index, 1);
      return mcpUnreadable.map((u) => u.id);
    }
    default:
      return undefined;
  }
}

// ---------------------------------------------------------------------------
// Skills 夹具
// ---------------------------------------------------------------------------

const SKILL_APPS: McpAppKey[] = ALL_MCP_APPS.filter((app) => app !== "dsh");

const skillRepos: SkillRepo[] = [
  { host: "github.com", owner: "anthropics", name: "skills", branch: "main", enabled: true },
  { host: "github.com", owner: "obra", name: "superpowers", branch: "main", enabled: false },
];

function seedSkill(
  id: string,
  name: string,
  description: string,
  apps: McpApps,
  repo?: { owner: string; repo: string; directory: string },
): AgentSkill {
  return {
    id,
    name,
    description,
    directory: name,
    repoHost: repo ? "github.com" : null,
    repoOwner: repo?.owner ?? null,
    repoName: repo?.repo ?? null,
    repoBranch: repo ? "main" : null,
    sourcePath: repo ? `skills/${repo.directory}/SKILL.md` : null,
    readmeUrl: null,
    apps,
    installedAt: 1766000000000,
    updatedAt: null,
    contentHash: "demo-hash",
    remoteSha: repo ? "demo-sha" : null,
  };
}

const agentSkills: AgentSkill[] = [
  seedSkill(
    "anthropics:skills:pdf",
    "pdf",
    "处理 PDF 文件的读写、拆分合并、表单填写与文本抽取。",
    appsOf("claude", "codex"),
    { owner: "anthropics", repo: "skills", directory: "pdf" },
  ),
  seedSkill(
    "anthropics:skills:skill-creator",
    "skill-creator",
    "按规范创建、修改并校验新的 Agent Skill。",
    appsOf("claude"),
    { owner: "anthropics", repo: "skills", directory: "skill-creator" },
  ),
];

const unmanagedSkills: UnmanagedSkill[] = [
  {
    directory: "my-local-skill",
    name: "my-local-skill",
    description: "手动放进 ~/.claude/skills 的本地 Skill（未纳入管理）",
    foundIn: ["claude"],
    path: "/demo/home/.claude/skills/my-local-skill",
  },
];

let skillSyncMethod: "copy" | "symlink" = "copy";
let skillStorageLocation: "cc_switch" | "unified" = "cc_switch";
let skillBackups: SkillBackupEntry[] = [
  {
    backupId: "1766000123_pdf",
    backupPath: "/demo/home/.buddy-switch/agent-skills/skill-backups/1766000123_pdf",
    createdAt: 1766000123,
    skill: seedSkill(
      "anthropics:skills:pdf",
      "pdf",
      "处理 PDF 文件的读写、拆分合并、表单填写与文本抽取。",
      appsOf("claude"),
      { owner: "anthropics", repo: "skills", directory: "pdf" },
    ),
  },
];
const missingSkillIds: string[] = [];
const repoTokenHosts = new Set<string>(["github.com"]);

function demoSkillsStoreDir(): string {
  return skillStorageLocation === "unified"
    ? "/demo/home/.agents/skills"
    : "/demo/home/.buddy-switch/agent-skills/store";
}

function skillAppInfos(): SkillAppInfo[] {
  return SKILL_APPS.map((app) => ({
    app,
    label: MCP_APP_LABELS[app],
    path: `/demo/home/.${app}/skills`,
  }));
}

function skillView(): SkillCenterView {
  return {
    skills: agentSkills.map((s) => ({ ...s, apps: { ...s.apps } })),
    unmanaged: unmanagedSkills.map((u) => ({ ...u, foundIn: [...u.foundIn] })),
    settings: { syncMethod: skillSyncMethod, storageLocation: skillStorageLocation },
    storeDir: demoSkillsStoreDir(),
    appInfos: skillAppInfos(),
    repos: skillRepos.map((r) => ({ ...r })),
  };
}

function skillOkOutcomes(): { app: string; label: string; ok: boolean; error: null; failedSkills: [] }[] {
  return SKILL_APPS.map((app) => ({
    app,
    label: MCP_APP_LABELS[app],
    ok: true,
    error: null,
    failedSkills: [],
  }));
}

function skillCenter(args: Record<string, unknown> | undefined): unknown {
  const cmd = argStr(args, "__cmd");
  switch (cmd) {
    case "skill_center_list":
      return skillView();
    case "skill_center_toggle_app": {
      const id = argStr(args, "id");
      const app = argStr(args, "app") as McpAppKey;
      const enabled = argBool(args, "enabled");
      const skill = agentSkills.find((s) => s.id === id);
      if (!skill) return undefined;
      if (app in skill.apps) skill.apps[app] = enabled;
      return { ...skill, apps: { ...skill.apps } };
    }
    case "skill_center_delete": {
      const id = argStr(args, "id");
      const index = agentSkills.findIndex((s) => s.id === id);
      if (index >= 0) agentSkills.splice(index, 1);
      return { ok: true };
    }
    case "skill_center_resync":
      return skillOkOutcomes();
    case "skill_center_set_settings": {
      const method = argStr(args, "syncMethod");
      if (method === "copy" || method === "symlink") skillSyncMethod = method;
      return { syncMethod: skillSyncMethod, storageLocation: skillStorageLocation };
    }
    case "skill_center_backups":
      return skillBackups.map((b) => ({ ...b, skill: { ...b.skill, apps: { ...b.skill.apps } } }));
    case "skill_center_delete_backup": {
      const backupId = argStr(args, "backupId");
      skillBackups = skillBackups.filter((b) => b.backupId !== backupId);
      return { ok: true };
    }
    case "skill_center_restore_backup": {
      const backupId = argStr(args, "backupId");
      const backup = skillBackups.find((b) => b.backupId === backupId);
      if (!backup) return undefined;
      const restored: AgentSkill = {
        ...backup.skill,
        apps: emptyApps(),
        installedAt: Math.floor(Date.now() / 1000),
        updatedAt: null,
      };
      const app = argStr(args, "app") as McpAppKey;
      if (app && app in restored.apps) restored.apps[app] = true;
      if (!agentSkills.some((s) => s.id === restored.id)) agentSkills.push(restored);
      return { ...restored, apps: { ...restored.apps } };
    }
    case "skill_center_missing":
      return [...missingSkillIds];
    case "skill_center_remove_missing": {
      const ids = Array.isArray(args?.ids) ? (args?.ids as string[]) : [];
      return ids.filter((id) => missingSkillIds.includes(id));
    }
    case "skill_center_refresh_metadata":
      return { refreshed: 0 };
    case "skill_center_migrate_storage": {
      const target = argStr(args, "target");
      let migratedCount = 0;
      if ((target === "cc_switch" || target === "unified") && target !== skillStorageLocation) {
        migratedCount = agentSkills.length;
        skillStorageLocation = target;
      }
      return { migratedCount, skippedCount: 0, errors: [] };
    }
    case "skill_center_repo_tokens":
      return { hosts: [...repoTokenHosts].sort(), secureStorage: false };
    case "skill_center_set_repo_token": {
      const host = argStr(args, "host").trim().toLowerCase() || "github.com";
      repoTokenHosts.add(host);
      return { host };
    }
    case "skill_center_delete_repo_token": {
      const host = argStr(args, "host").trim().toLowerCase();
      repoTokenHosts.delete(host);
      return { host };
    }
    case "skill_center_import_unmanaged": {
      const imports = Array.isArray(args?.imports) ? (args?.imports as ImportSkillSelection[]) : [];
      const created: AgentSkill[] = [];
      for (const item of imports) {
        if (!item || typeof item.directory !== "string") continue;
        const existing = unmanagedSkills.find((u) => u.directory === item.directory);
        const record: AgentSkill = {
          id: `local:${item.directory}`,
          name: existing?.name ?? item.directory,
          description: existing?.description ?? "",
          directory: item.directory,
          repoHost: null,
          repoOwner: null,
          repoName: null,
          repoBranch: null,
          sourcePath: null,
          readmeUrl: null,
          apps: { ...emptyApps(), ...(item.apps ?? {}) },
          installedAt: Date.now(),
          updatedAt: null,
          contentHash: "demo-hash",
          remoteSha: null,
        };
        const index = agentSkills.findIndex((s) => s.id === record.id);
        if (index >= 0) agentSkills[index] = record;
        else agentSkills.push(record);
        created.push(record);
      }
      return created;
    }
    case "skill_center_add_repo": {
      const source = argStr(args, "source").trim();
      if (!source) return skillRepos.map((r) => ({ ...r }));
      const branch = argStr(args, "branch") || "main";
      const cleaned = source.replace(/^https?:\/\/(www\.)?github\.com\//i, "");
      const [pathPart] = cleaned.split("@");
      const [owner, name] = pathPart.split("/").filter(Boolean);
      if (!owner || !name) return skillRepos.map((r) => ({ ...r }));
      const exists = skillRepos.some((r) => r.owner === owner && r.name === name);
      if (!exists) skillRepos.push({ host: "github.com", owner, name, branch, enabled: true });
      return skillRepos.map((r) => ({ ...r }));
    }
    case "skill_center_remove_repo": {
      const owner = argStr(args, "owner");
      const name = argStr(args, "name");
      const index = skillRepos.findIndex((r) => r.owner === owner && r.name === name);
      if (index >= 0) skillRepos.splice(index, 1);
      return skillRepos.map((r) => ({ ...r }));
    }
    case "skill_center_toggle_repo": {
      const owner = argStr(args, "owner");
      const name = argStr(args, "name");
      const enabled = argBool(args, "enabled");
      const repo = skillRepos.find((r) => r.owner === owner && r.name === name);
      if (repo) repo.enabled = enabled;
      return skillRepos.map((r) => ({ ...r }));
    }
    case "skill_center_discover_repo": {
      const owner = argStr(args, "owner");
      const name = argStr(args, "name");
      const repo = skillRepos.find((r) => r.enabled && r.owner === owner && r.name === name);
      if (!repo) return { skills: [], failures: [] };
      return {
        skills: [
          {
            key: `${owner}:${name}:demo-skill`,
            name: "demo-skill",
            description: "演示：来自该仓库的可安装 Skill。",
            directory: "demo-skill",
            sourcePath: "skills/demo-skill/SKILL.md",
            readmeUrl: null,
            repoHost: repo.host ?? null,
            repoOwner: owner,
            repoName: name,
            repoBranch: repo.branch || "main",
          },
        ].filter((s) => !agentSkills.some((installed) => installed.id === s.key)),
        failures: [],
      };
    }
    case "skill_center_open_dir":
      return null;
    case "skill_center_discover": {
      const skills: DiscoverableSkill[] = [
        {
          key: "anthropics:skills:frontend-design",
          name: "frontend-design",
          description: "生成有辨识度的前端界面与组件。",
          directory: "frontend-design",
          sourcePath: "skills/frontend-design/SKILL.md",
          readmeUrl: null,
          repoHost: "github.com",
          repoOwner: "anthropics",
          repoName: "skills",
          repoBranch: "main",
        },
        {
          key: "anthropics:skills:docx",
          name: "docx",
          description: "Word 文档的创建、读取与编辑。",
          directory: "docx",
          sourcePath: "skills/docx/SKILL.md",
          readmeUrl: null,
          repoHost: "github.com",
          repoOwner: "anthropics",
          repoName: "skills",
          repoBranch: "main",
        },
      ].filter((s) => !agentSkills.some((installed) => installed.id === s.key));
      return { skills, failures: [] };
    }
    case "skill_center_install": {
      const raw = args?.skill as DiscoverableSkill | undefined;
      if (!raw || typeof raw.key !== "string") return undefined;
      const existing = agentSkills.find((s) => s.id === raw.key);
      if (existing) return { ...existing, apps: { ...existing.apps } };
      const app = argStr(args, "app") as McpAppKey;
      const record = seedSkill(
        raw.key,
        raw.name,
        raw.description,
        app && app in emptyApps() ? appsOf(app) : emptyApps(),
        { owner: raw.repoOwner, repo: raw.repoName, directory: raw.directory },
      );
      agentSkills.push(record);
      return { ...record, apps: { ...record.apps } };
    }
    case "skill_center_check_updates":
      return { updates: [], failures: [] };
    case "skill_center_update": {
      const id = argStr(args, "id");
      const skill = agentSkills.find((s) => s.id === id);
      if (!skill) return undefined;
      skill.updatedAt = Date.now();
      return { ...skill, apps: { ...skill.apps } };
    }
    case "skill_center_install_zip": {
      const filePath = argStr(args, "filePath");
      const base = filePath.split(/[\\/]/).pop()?.replace(/\.zip$/i, "") || "zip-skill";
      const record = seedSkill(`local:${base}`, base, "从 ZIP 安装的 Skill（演示）", emptyApps());
      agentSkills.push(record);
      return { installed: [record], skipped: [] };
    }
    case "skill_center_search_sh": {
      const query = argStr(args, "query").toLowerCase();
      const all: SkillsShSkill[] = [
        {
          key: "vercel-labs:skills:react-best-practices",
          name: "react-best-practices",
          directory: "react-best-practices",
          repoOwner: "vercel-labs",
          repoName: "skills",
          repoBranch: "main",
          installs: 12840,
          readmeUrl: null,
        },
        {
          key: "obra:superpowers:brainstorming",
          name: "brainstorming",
          directory: "brainstorming",
          repoOwner: "obra",
          repoName: "superpowers",
          repoBranch: "main",
          installs: 9320,
          readmeUrl: null,
        },
        {
          key: "anthropics:skills:webapp-testing",
          name: "webapp-testing",
          directory: "webapp-testing",
          repoOwner: "anthropics",
          repoName: "skills",
          repoBranch: "main",
          installs: 7615,
          readmeUrl: null,
        },
      ];
      const skills = query ? all.filter((s) => s.name.includes(query)) : all;
      return { skills, totalCount: skills.length, query };
    }
    case "skill_center_install_sh": {
      const raw = args?.skill as SkillsShSkill | undefined;
      if (!raw || typeof raw.key !== "string") return undefined;
      const existing = agentSkills.find((s) => s.id === raw.key);
      if (existing) return { ...existing, apps: { ...existing.apps } };
      const app = argStr(args, "app") as McpAppKey;
      const record = seedSkill(
        raw.key,
        raw.name,
        `来自 skills.sh 的 Skill（${raw.repoOwner}/${raw.repoName}）`,
        app && app in emptyApps() ? appsOf(app) : emptyApps(),
        { owner: raw.repoOwner, repo: raw.repoName, directory: raw.directory },
      );
      agentSkills.push(record);
      return { ...record, apps: { ...record.apps } };
    }
    default:
      return undefined;
  }
}

// ---------------------------------------------------------------------------
// 插件夹具（claude / codex / grokbuild / mcode / openclaw / pi / agy）
// ---------------------------------------------------------------------------

const PLUGIN_LABELS: Record<PluginAppKey, string> = {
  claude: "Claude Code",
  codex: "Codex",
  grokbuild: "Grok Build",
  mcode: "MiniMax Code",
  openclaw: "OpenClaw",
  pi: "Pi",
  agy: "Antigravity",
};

interface DemoPluginState {
  cliAvailable: boolean;
  supportsMarketplace: boolean;
  supportsUpdate: boolean;
  installed: PluginEntry[];
  marketplaces: PluginMarketplace[];
  catalog: PluginEntry[];
}

function pluginEntry(partial: Partial<PluginEntry> & { id: string; name: string }): PluginEntry {
  return {
    marketplace: "claude-plugins-official",
    version: "1.0.0",
    description: null,
    author: null,
    enabled: true,
    installed: true,
    installable: false,
    removable: true,
    updateAvailable: false,
    location: null,
    source: null,
    ...partial,
  };
}

const demoPluginStates: Record<PluginAppKey, DemoPluginState> = {
  claude: {
    cliAvailable: true,
    supportsMarketplace: true,
    supportsUpdate: true,
    installed: [
      pluginEntry({
        id: "feature-dev@claude-plugins-official",
        name: "feature-dev",
        description: "端到端功能开发工作流：探索、设计、实现、审查。",
        author: "Anthropic",
        version: "2.1.0",
      }),
      pluginEntry({
        id: "code-review@claude-plugins-official",
        name: "code-review",
        description: "对当前改动做多角度代码审查。",
        author: "Anthropic",
        enabled: false,
        updateAvailable: true,
        version: "1.4.0",
      }),
    ],
    marketplaces: [
      {
        name: "claude-plugins-official",
        source: "anthropics/claude-plugins",
        location: "/demo/home/.claude/plugins/marketplaces/claude-plugins-official",
        removable: false,
      },
      {
        name: "team-tools",
        source: "acme/team-plugins",
        location: "/demo/home/.claude/plugins/marketplaces/team-tools",
        removable: true,
      },
    ],
    catalog: [
      pluginEntry({
        id: "security-review@claude-plugins-official",
        name: "security-review",
        description: "安全审计与漏洞模式检查。",
        author: "Anthropic",
        installed: false,
        installable: true,
        removable: false,
      }),
      pluginEntry({
        id: "frontend-kit@team-tools",
        name: "frontend-kit",
        marketplace: "team-tools",
        description: "团队前端规范与组件生成插件。",
        author: "ACME",
        installed: false,
        installable: true,
        removable: false,
      }),
    ],
  },
  codex: {
    cliAvailable: true,
    supportsMarketplace: true,
    supportsUpdate: true,
    installed: [
      pluginEntry({
        id: "browser-use@codex-plugins",
        name: "browser-use",
        marketplace: "codex-plugins",
        description: "驱动真实浏览器完成网页操作。",
        version: "0.9.2",
      }),
    ],
    marketplaces: [
      {
        name: "codex-plugins",
        source: "openai/codex-plugins",
        location: "/demo/home/.codex/plugins/marketplaces/codex-plugins",
        removable: true,
      },
    ],
    catalog: [
      pluginEntry({
        id: "docs-helper@codex-plugins",
        name: "docs-helper",
        marketplace: "codex-plugins",
        description: "文档检索与摘录插件。",
        installed: false,
        installable: true,
        removable: false,
      }),
    ],
  },
  grokbuild: {
    cliAvailable: true,
    supportsMarketplace: true,
    supportsUpdate: true,
    installed: [],
    marketplaces: [],
    catalog: [
      pluginEntry({
        id: "grok-search",
        name: "grok-search",
        marketplace: null,
        description: "实时搜索插件。",
        installed: false,
        installable: true,
        removable: false,
      }),
    ],
  },
  mcode: {
    cliAvailable: false,
    supportsMarketplace: false,
    supportsUpdate: false,
    installed: [],
    marketplaces: [],
    catalog: [],
  },
  openclaw: {
    cliAvailable: true,
    supportsMarketplace: false,
    supportsUpdate: true,
    installed: [
      pluginEntry({
        id: "memory-lancedb",
        name: "Memory LanceDB",
        marketplace: null,
        description: "为 OpenClaw 提供本地向量记忆存储。",
        author: "OpenClaw",
        version: "0.4.1",
        removable: true,
        source: "global",
      }),
    ],
    marketplaces: [],
    catalog: [
      pluginEntry({
        id: "web-search-plus",
        name: "Web Search Plus",
        marketplace: "clawhub",
        description: "多引擎联网搜索插件。",
        installed: false,
        installable: true,
        removable: false,
      }),
    ],
  },
  pi: {
    cliAvailable: true,
    supportsMarketplace: false,
    supportsUpdate: true,
    installed: [
      pluginEntry({
        id: "npm:pi-mcp-extension",
        name: "pi-mcp-extension",
        marketplace: null,
        description: "在 Pi 中接入 MCP 服务器的扩展包。",
        version: "1.2.0",
        removable: true,
        source: "npm:pi-mcp-extension",
      }),
    ],
    marketplaces: [],
    catalog: [
      pluginEntry({
        id: "npm:pi-git-tools",
        name: "pi-git-tools",
        marketplace: null,
        description: "Git 工作流工具包。",
        installed: false,
        installable: true,
        removable: false,
      }),
    ],
  },
  agy: {
    cliAvailable: true,
    supportsMarketplace: false,
    supportsUpdate: true,
    installed: [
      pluginEntry({
        id: "firebase",
        name: "Firebase",
        marketplace: "antigravity-plugins-official",
        description: "Firebase 项目与部署辅助插件。",
        version: "1.0.0",
        removable: true,
        source: "firebase",
      }),
    ],
    marketplaces: [],
    catalog: [
      pluginEntry({
        id: "supabase@antigravity-plugins-partners",
        name: "Supabase",
        marketplace: "antigravity-plugins-partners",
        description: "Supabase 数据库与边缘函数插件。",
        installed: false,
        installable: true,
        removable: false,
      }),
    ],
  },
};

function pluginListing(app: PluginAppKey): PluginListing {
  const state = demoPluginStates[app];
  return {
    app,
    label: PLUGIN_LABELS[app],
    cliAvailable: state.cliAvailable,
    supportsMarketplace: state.supportsMarketplace,
    supportsUpdate: state.supportsUpdate,
    installed: state.installed.map((e) => ({ ...e })),
    marketplaces: state.marketplaces.map((m) => ({ ...m })),
    error: state.cliAvailable ? null : `未在 PATH 中找到 \`${app === "grokbuild" ? "grok" : app}\` 命令`,
  };
}

function pluginCatalog(app: PluginAppKey): PluginCatalog {
  return { entries: demoPluginStates[app].catalog.map((e) => ({ ...e })) };
}

function pluginAppArg(args: Record<string, unknown> | undefined): PluginAppKey {
  const app = argStr(args, "app");
  return app in demoPluginStates ? (app as PluginAppKey) : "claude";
}

function pluginOutcome(changed: boolean, message: string) {
  return { changed, message };
}

function agentPlugins(args: Record<string, unknown> | undefined): unknown {
  const cmd = argStr(args, "__cmd");
  const app = pluginAppArg(args);
  const state = demoPluginStates[app];
  switch (cmd) {
    case "agent_plugins_list":
      return pluginListing(app);
    case "agent_plugins_catalog":
      return pluginCatalog(app);
    case "agent_plugins_install": {
      const id = argStr(args, "id");
      const entry = state.catalog.find((e) => e.id === id);
      if (!entry) return pluginOutcome(false, "插件不存在");
      state.catalog = state.catalog.filter((e) => e.id !== id);
      state.installed.push({ ...entry, installed: true, installable: false, removable: true });
      return pluginOutcome(true, `已安装 ${entry.name}`);
    }
    case "agent_plugins_uninstall": {
      const id = argStr(args, "id");
      const index = state.installed.findIndex((e) => e.id === id);
      if (index < 0) return pluginOutcome(false, "插件未安装");
      const [removed] = state.installed.splice(index, 1);
      state.catalog.push({ ...removed, installed: false, installable: true, removable: false });
      return pluginOutcome(true, `已卸载 ${removed.name}`);
    }
    case "agent_plugins_set_enabled": {
      const id = argStr(args, "id");
      const enabled = argBool(args, "enabled");
      const entry = state.installed.find((e) => e.id === id);
      if (!entry) return pluginOutcome(false, "插件未安装");
      entry.enabled = enabled;
      return pluginOutcome(true, enabled ? `已启用 ${entry.name}` : `已停用 ${entry.name}`);
    }
    case "agent_plugins_update": {
      const id = argStr(args, "id");
      const entry = state.installed.find((e) => e.id === id);
      if (!entry) return pluginOutcome(false, "插件未安装");
      entry.updateAvailable = false;
      return pluginOutcome(true, `已更新 ${entry.name}`);
    }
    case "agent_plugins_add_marketplace": {
      const source = argStr(args, "source").trim();
      if (!source) return pluginOutcome(false, "缺少市场来源");
      const name = source.split("/").pop() || source;
      if (!state.marketplaces.some((m) => m.name === name)) {
        state.marketplaces.push({ name, source, location: `/demo/home/.${app}/plugins/marketplaces/${name}`, removable: true });
      }
      return pluginOutcome(true, `已添加市场 ${name}`);
    }
    case "agent_plugins_remove_marketplace": {
      const name = argStr(args, "name");
      const index = state.marketplaces.findIndex((m) => m.name === name);
      if (index < 0) return pluginOutcome(false, "市场不存在");
      state.marketplaces.splice(index, 1);
      return pluginOutcome(true, `已移除市场 ${name}`);
    }
    case "agent_plugins_refresh_marketplaces":
      return pluginOutcome(true, "市场已刷新");
    default:
      return undefined;
  }
}

/** 三中心 demo 总入口（`args.__cmd` 为命令名）。空参安全：不抛错；无匹配时返回 null（冒烟测试要求非 undefined）。 */
export function demoCenter(command: string, args?: Record<string, unknown>): unknown {
  const withCmd = { ...(args ?? {}), __cmd: command };
  let result: unknown;
  if (command.startsWith("mcp_center_")) result = mcpCenter(withCmd);
  else if (command.startsWith("skill_center_")) result = skillCenter(withCmd);
  else if (command.startsWith("agent_plugins_")) result = agentPlugins(withCmd);
  return result === undefined ? null : result;
}