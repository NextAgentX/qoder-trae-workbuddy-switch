// RealConfigPage「项目配置」分区的纯逻辑：
// 校验 / 项目增删切换 / profile + overlay 合并与继承链推导 / 读改写保存。
//
// 重要边界（与后端契约一致，见 src/lib/api/policies.ts）：
// - config 段是 **v4 控制面持久化**（<store_dir>/v4-policies.json），
//   后端只归一化存储 profile / overlay 文本，**不解析业务语义**；
// - 这里的合并 / 继承链是前端确定性推导，不代表网关数据面已加载，
//   也**不会**写入项目目录的 .buddy/profile.json / profile.local.json。
import type { V4ConfigPolicies, V4ConfigProject, V4Policies } from "@/lib/api/policies";

/* ── JSON 文本校验 ─────────────────────────────────────────────────── */

export type JsonParseResult =
  | { ok: true; value: Record<string, unknown> }
  | { ok: false; error: string };

export function isPlainObject(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

/** 校验用户编辑的 profile / overlay 文本：必须是非空 JSON 对象。非法时返回明确中文报错。 */
export function parseJsonObject(text: string): JsonParseResult {
  const trimmed = text.trim();
  if (!trimmed) return { ok: false, error: "内容为空：请输入合法 JSON 对象（至少 {}）" };
  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch (e) {
    return { ok: false, error: `JSON 语法错误：${e instanceof Error ? e.message : String(e)}` };
  }
  if (!isPlainObject(parsed)) {
    return { ok: false, error: "顶层必须是 JSON 对象（{}），不能是数组、字符串、数字或 null" };
  }
  return { ok: true, value: parsed };
}

/* ── 项目增删 / 切换 ───────────────────────────────────────────────── */

export function emptyConfig(): V4ConfigPolicies {
  return { activeProject: "", projects: [] };
}

/** 从 policies 防御性取 config 段（首帧 / 后端缺段时回退空结构）。 */
export function configFromPolicies(policies: V4Policies | null | undefined): V4ConfigPolicies {
  const c = policies?.config;
  if (!c || !Array.isArray(c.projects)) return emptyConfig();
  return {
    activeProject: typeof c.activeProject === "string" ? c.activeProject : "",
    projects: c.projects.filter((p): p is V4ConfigProject => Boolean(p && typeof p.id === "string")),
  };
}

export function validateProjectForm(name: string, path: string): string | null {
  if (!name.trim()) return "请填写项目名称";
  if (!path.trim()) return "请填写项目目录路径（仅作控制面记录，不会被写入该目录）";
  return null;
}

export function makeProjectId(existing: V4ConfigProject[]): string {
  let id = `proj_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 7)}`;
  while (existing.some((p) => p.id === id)) id = `${id}_x`;
  return id;
}

/** 新建项目的初始文本模板（合法 JSON 对象；用户可随意改写）。 */
export const DEFAULT_PROFILE_TEXT = JSON.stringify(
  {
    model: "wb-cn/deepseek-chat",
    mcpServers: [],
    prompts: [],
    middleware: {},
  },
  null,
  2,
);

export const DEFAULT_OVERLAY_TEXT = JSON.stringify(
  {
    model: "wb-cn/deepseek-chat",
    mcpServers: [],
    middleware: { "history-trim": { enabled: true } },
  },
  null,
  2,
);

export function createProject(
  input: { name: string; path: string },
  existing: V4ConfigProject[],
): V4ConfigProject {
  return {
    id: makeProjectId(existing),
    name: input.name.trim(),
    path: input.path.trim(),
    profile: DEFAULT_PROFILE_TEXT,
    overlay: DEFAULT_OVERLAY_TEXT,
  };
}

export function addProject(config: V4ConfigPolicies, project: V4ConfigProject): V4ConfigPolicies {
  return { ...config, projects: [...config.projects, project] };
}

/** 删除项目；若删的是当前绑定项，同时解除 activeProject。 */
export function removeProject(config: V4ConfigPolicies, id: string): V4ConfigPolicies {
  return {
    activeProject: config.activeProject === id ? "" : config.activeProject,
    projects: config.projects.filter((p) => p.id !== id),
  };
}

/** 绑定 / 切换当前项目；id 为空串 = 解除绑定。未知 id 不做改动（防止脏数据）。 */
export function setActiveProject(config: V4ConfigPolicies, id: string): V4ConfigPolicies {
  if (id && !config.projects.some((p) => p.id === id)) return config;
  return { ...config, activeProject: id };
}

export function updateProject(
  config: V4ConfigPolicies,
  id: string,
  patch: Partial<Pick<V4ConfigProject, "name" | "path" | "profile" | "overlay">>,
): V4ConfigPolicies {
  return {
    ...config,
    projects: config.projects.map((p) => (p.id === id ? { ...p, ...patch } : p)),
  };
}

/* ── 合并 / 继承链推导（前端确定性，overlay 优先） ───────────────────── */

/** 深度合并两个普通对象；数组 / 标量由 override 整体覆盖。 */
export function deepMerge(base: unknown, override: unknown): unknown {
  if (isPlainObject(base) && isPlainObject(override)) {
    const out: Record<string, unknown> = { ...base };
    for (const [key, value] of Object.entries(override)) {
      out[key] = deepMerge(base[key], value);
    }
    return out;
  }
  return override === undefined ? base : override;
}

export interface LayerMergeResult {
  profile: Record<string, unknown> | null;
  overlay: Record<string, unknown> | null;
  merged: Record<string, unknown> | null;
  errors: string[];
}

/** 解析并合并 profile / overlay 文本；任一非法都收集错误，merged 仅在两者都合法时给出。 */
export function mergeLayers(profileText: string, overlayText: string): LayerMergeResult {
  const profileResult = parseJsonObject(profileText);
  const overlayResult = parseJsonObject(overlayText);
  const errors: string[] = [];
  if (!profileResult.ok) errors.push(`profile：${profileResult.error}`);
  if (!overlayResult.ok) errors.push(`个人覆写：${overlayResult.error}`);
  if (!profileResult.ok || !overlayResult.ok) {
    return { profile: null, overlay: null, merged: null, errors };
  }
  const merged = deepMerge(profileResult.value, overlayResult.value);
  return {
    profile: profileResult.value,
    overlay: overlayResult.value,
    merged: isPlainObject(merged) ? merged : {},
    errors: [],
  };
}

/** 把任意 JSON 值压缩成一行可读摘要（继承链展示用）。 */
export function summarizeJsonValue(v: unknown): string {
  if (v === undefined || v === null) return "未声明";
  if (typeof v === "string") return v.trim() ? v : "空字符串";
  if (typeof v === "number" || typeof v === "boolean") return String(v);
  if (Array.isArray(v)) {
    if (!v.length) return "空数组";
    const head = v
      .slice(0, 4)
      .map((x) => (typeof x === "string" ? x : JSON.stringify(x)))
      .join("、");
    return `${v.length} 项：${head}${v.length > 4 ? " …" : ""}`;
  }
  if (isPlainObject(v)) {
    const keys = Object.keys(v);
    if (!keys.length) return "空对象";
    return keys
      .slice(0, 5)
      .map((k) => {
        const val = v[k];
        if (isPlainObject(val) && "enabled" in val) {
          return `${k}:${(val as { enabled?: unknown }).enabled ? "开" : "关"}`;
        }
        if (typeof val === "boolean") return `${k}:${val ? "开" : "关"}`;
        if (typeof val === "string" || typeof val === "number") return `${k}:${String(val)}`;
        return `${k}:{…}`;
      })
      .join("、");
  }
  return String(v);
}

export interface ConfigInheritRow {
  key: string;
  label: string;
  profileSummary: string;
  overlaySummary: string;
  effectiveSummary: string;
  /** ok = 合并出值；empty = 两层都未声明；error = JSON 非法无法推导。 */
  state: "ok" | "empty" | "error";
}

export interface InheritanceResult {
  rows: ConfigInheritRow[];
  profileError: string | null;
  overlayError: string | null;
  merged: Record<string, unknown> | null;
  basis: string;
}

export const INHERITANCE_BASIS =
  "由 v4-policies.json 的 config 段保存的 profile / overlay 文本在前端确定性合并推导（个人 overlay 优先）；后端只归一化存储文本，不解析业务语义，不代表网关运行时已加载。";

const INHERIT_KEYS: { key: string; label: string }[] = [
  { key: "model", label: "默认模型" },
  { key: "mcpServers", label: "MCP 服务器" },
  { key: "prompts", label: "提示词 / 规则" },
  { key: "middleware", label: "中间件覆写" },
];

/** 依据当前项目的 profile / overlay 文本推导继承链行；无项目时返回空结果。 */
export function deriveInheritance(project: V4ConfigProject | null): InheritanceResult {
  if (!project) {
    return { rows: [], profileError: null, overlayError: null, merged: null, basis: INHERITANCE_BASIS };
  }
  const profileResult = parseJsonObject(project.profile);
  const overlayResult = parseJsonObject(project.overlay);
  const profileError = profileResult.ok ? null : profileResult.error;
  const overlayError = overlayResult.ok ? null : overlayResult.error;
  const merged =
    profileResult.ok && overlayResult.ok
      ? (deepMerge(profileResult.value, overlayResult.value) as Record<string, unknown>)
      : null;

  const rows: ConfigInheritRow[] = INHERIT_KEYS.map(({ key, label }) => {
    const profileVal = profileResult.ok ? profileResult.value[key] : undefined;
    const overlayVal = overlayResult.ok ? overlayResult.value[key] : undefined;
    const effectiveVal = merged ? merged[key] : undefined;
    const state: ConfigInheritRow["state"] =
      profileError || overlayError ? "error" : effectiveVal === undefined ? "empty" : "ok";
    return {
      key,
      label,
      profileSummary: profileResult.ok ? summarizeJsonValue(profileVal) : "解析失败",
      overlaySummary: overlayResult.ok ? summarizeJsonValue(overlayVal) : "解析失败",
      effectiveSummary:
        state === "error" ? "无法推导（JSON 非法）" : summarizeJsonValue(effectiveVal),
      state,
    };
  });

  return { rows, profileError, overlayError, merged, basis: INHERITANCE_BASIS };
}

/** 生效配置预览：两层都合法时返回合并后的美化 JSON；否则返回首个错误。 */
export function previewEffectiveJson(
  project: V4ConfigProject,
): { ok: true; json: string } | { ok: false; error: string } {
  const merged = mergeLayers(project.profile, project.overlay);
  if (merged.errors.length) return { ok: false, error: merged.errors.join("；") };
  return { ok: true, json: JSON.stringify(merged.merged ?? {}, null, 2) };
}

/* ── 读改写保存（避免覆盖其它页面刚保存的段） ───────────────────────── */

/** 以最新 policies 为底，只替换 config 段，产出整体覆盖保存的 next。 */
export function buildSavePolicies(latest: V4Policies, config: V4ConfigPolicies): V4Policies {
  return { ...latest, config };
}
