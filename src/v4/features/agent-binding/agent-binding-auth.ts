// Agent 绑定 ↔ 授权中心：目标 Agent 若为授权中心 10 家之一（claude-code 归一到 claude），
// 提供「使用官方登录」入口跳转到账号页授权中心深链 `?view=auth&agent=x`（§5.8 / §7.4）。

/** 绑定目标 id / 插件 id → 授权中心 Agent id（非授权服务返回 null）。 */
const AUTH_TARGET_AGENTS: Record<string, string> = {
  "claude-code": "claude",
  claude: "claude",
  codex: "codex",
  dsh: "dsh",
  copilot: "copilot",
  grokbuild: "grokbuild",
  kimi: "kimi",
  qoder: "qoder",
  workbuddy: "workbuddy",
  wb: "workbuddy",
  codebuddy: "codebuddy",
  agy: "agy",
};

export function authAgentForBindingTarget(agentId: string | null | undefined): string | null {
  const raw = String(agentId ?? "").trim().toLowerCase();
  if (!raw) return null;
  return AUTH_TARGET_AGENTS[raw] ?? AUTH_TARGET_AGENTS[raw.replace(/-(cn|global)$/, "")] ?? null;
}

/** 账号页 → 授权中心视图 → 指定 Agent 筛选的深链。 */
export function officialLoginPath(agentId: string): string {
  return `/v4/accounts?view=auth&agent=${encodeURIComponent(agentId)}`;
}