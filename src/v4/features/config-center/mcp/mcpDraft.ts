/**
 * MCP 抽屉草稿：表单与 JSON 两边共用的一份数据。
 *
 * 纯函数，不碰界面与 i18n；移植自 cc-switch `mcpDraft.ts`，字段对齐本仓
 * `McpServer`（无 cwd / extra 段）。出错时返回错误码，由组件翻译文案。
 */

export type McpTransport = "stdio" | "http" | "sse";

export interface KeyValueRow {
  key: string;
  value: string;
}

/** 表单草稿（env / headers 以键值行编辑，保存时再收敛成对象）。 */
export interface McpDraftConnection {
  transport: McpTransport;
  command: string;
  args: string[];
  env: KeyValueRow[];
  url: string;
  headers: KeyValueRow[];
}

/** JSON 里看不到真实的 env / headers 值，用这个占位。 */
export const SECRET_MASK = "••••••••";

function isObject(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function rowsOf(value: unknown): KeyValueRow[] {
  if (!isObject(value)) return [];
  return Object.entries(value).map(([key, v]) => ({
    key,
    value: v == null ? "" : String(v),
  }));
}

function objectOf(rows: KeyValueRow[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (const row of rows) {
    const key = row.key.trim();
    if (key) out[key] = row.value;
  }
  return out;
}

/** 归一后的服务器规格（不含 id / name / description）。 */
export interface NormalizedSpec {
  transport: McpTransport;
  command: string;
  args: string[];
  env: Record<string, string>;
  url: string;
  headers: Record<string, string>;
}

export function transportOf(server: {
  transport?: string;
  url?: string;
  command?: string;
} | undefined): McpTransport {
  const explicit = server?.transport;
  if (explicit === "http" || explicit === "sse") return explicit;
  // 对齐 cc-switch `mcp/validation.rs::spec_transport_type`：没有命令、只有 url 时，
  // 即便 type 缺省或写成 stdio，也应归为 http（避免被投影成没有 url 的 stdio 条目）。
  const hasCommand = typeof server?.command === "string" && server.command.trim().length > 0;
  const hasUrl = typeof server?.url === "string" && server.url.trim().length > 0;
  if (!hasCommand && hasUrl) return "http";
  return "stdio";
}

/** 列表第二行：stdio 显示命令 + 参数，http/sse 显示去掉协议头的 URL。永不含 env / headers。 */
export function summaryOf(server: {
  transport?: string;
  command?: string;
  args?: string[];
  url?: string;
} | undefined): string {
  if (!server) return "";
  if (transportOf(server) !== "stdio") {
    return String(server.url ?? "").replace(/^https?:\/\//i, "");
  }
  const args = Array.isArray(server.args) ? server.args.map(String) : [];
  return [server.command ?? "", ...args].join(" ").trim();
}

/** 已保存服务器 → 表单草稿。 */
export function connectionOf(server: {
  transport?: string;
  command?: string;
  args?: string[];
  env?: Record<string, string>;
  url?: string;
  headers?: Record<string, string>;
} | undefined): McpDraftConnection {
  const source = server ?? {};
  return {
    transport: transportOf(source),
    command: typeof source.command === "string" ? source.command : "",
    args: Array.isArray(source.args) ? source.args.map(String) : [],
    env: rowsOf(source.env),
    url: typeof source.url === "string" ? source.url : "",
    headers: rowsOf(source.headers),
  };
}

/** 草稿 → 归一规格。mask=true 时把 env / headers 的值换成占位符（只用于 JSON 显示）。 */
export function specOf(conn: McpDraftConnection, mask = false): NormalizedSpec {
  const env = objectOf(conn.env);
  const headers = objectOf(conn.headers);
  if (mask) {
    for (const key of Object.keys(env)) env[key] = SECRET_MASK;
    for (const key of Object.keys(headers)) headers[key] = SECRET_MASK;
  }
  if (conn.transport === "stdio") {
    return {
      transport: "stdio",
      command: conn.command.trim(),
      args: [...conn.args],
      env,
      url: "",
      headers,
    };
  }
  return {
    transport: conn.transport,
    command: "",
    args: [],
    env,
    url: conn.url.trim(),
    headers,
  };
}

/** 草稿 → JSON 文本（mask 时凭据占位）。 */
export function jsonTextOf(conn: McpDraftConnection, reveal: boolean): string {
  return JSON.stringify(specOf(conn, !reveal), null, 2);
}

export function secretCountOf(conn: McpDraftConnection): number {
  const rows = conn.transport === "stdio" ? conn.env : conn.headers;
  return rows.filter((row) => row.key.trim()).length;
}

// ─── 写法归一（OpenCode local/remote、streamable-http、http_headers） ─────────

function fromOpenCode(value: Record<string, unknown>): NormalizedSpec {
  if (typeof value.url === "string" && !value.command) {
    const spec: NormalizedSpec = {
      transport: "http",
      command: "",
      args: [],
      env: {},
      url: value.url,
      headers: {},
    };
    if (isObject(value.headers)) {
      spec.headers = Object.fromEntries(
        Object.entries(value.headers).map(([k, v]) => [k, v == null ? "" : String(v)]),
      );
    }
    return spec;
  }
  const command = Array.isArray(value.command)
    ? value.command.map(String)
    : [String(value.command ?? "")];
  const spec: NormalizedSpec = {
    transport: "stdio",
    command: command[0] ?? "",
    args: command.slice(1),
    env: {},
    url: "",
    headers: {},
  };
  if (isObject(value.environment)) {
    spec.env = Object.fromEntries(
      Object.entries(value.environment).map(([k, v]) => [k, v == null ? "" : String(v)]),
    );
  }
  if (isObject(value.env)) {
    spec.env = Object.fromEntries(
      Object.entries(value.env).map(([k, v]) => [k, v == null ? "" : String(v)]),
    );
  }
  return spec;
}

/** 把外部写法（OpenCode、streamable-http、http_headers）归一到本仓规格。 */
export function normalizeSpec(value: Record<string, unknown>): NormalizedSpec {
  if (Array.isArray(value.command) || value.type === "local" || value.type === "remote") {
    return fromOpenCode(value);
  }
  const rawType = String(value.type ?? "");
  const rawCommand = typeof value.command === "string" ? value.command.trim() : "";
  const rawUrl = typeof value.url === "string" ? value.url.trim() : "";
  let transport: McpTransport;
  if (rawType === "http" || rawType === "streamable-http" || rawType === "streamableHttp") {
    transport = "http";
  } else if (rawType === "sse") {
    transport = "sse";
  } else {
    // stdio 或缺省：没有命令、只有 url 时归为 http（对齐 ref `spec_transport_type`）。
    transport = !rawCommand && rawUrl ? "http" : "stdio";
  }
  const spec: NormalizedSpec = {
    transport,
    command: typeof value.command === "string" ? value.command : "",
    args: Array.isArray(value.args) ? value.args.map(String) : [],
    env: isObject(value.env)
      ? Object.fromEntries(Object.entries(value.env).map(([k, v]) => [k, v == null ? "" : String(v)]))
      : {},
    url: typeof value.url === "string" ? value.url : "",
    headers: {},
  };
  const rawHeaders = isObject(value.http_headers) ? value.http_headers : value.headers;
  if (isObject(rawHeaders)) {
    spec.headers = Object.fromEntries(
      Object.entries(rawHeaders).map(([k, v]) => [k, v == null ? "" : String(v)]),
    );
  }
  return spec;
}

function looksLikeSpec(value: unknown): value is Record<string, unknown> {
  return (
    isObject(value) &&
    (typeof value.command === "string" ||
      Array.isArray(value.command) ||
      typeof value.url === "string")
  );
}

function entriesOf(map: Record<string, unknown>) {
  return Object.entries(map)
    .filter(([, value]) => isObject(value))
    .map(([name, value]) => ({ name, spec: normalizeSpec(value as Record<string, unknown>) }));
}

// ─── 粘贴识别 ─────────────────────────────────────────────────────────────

export type PasteFormat = "mcpServers" | "opencode" | "codex" | "single" | "named";

export interface PastedServer {
  /** 单个服务器对象没有名称时为空。 */
  name: string;
  spec: NormalizedSpec;
}

export type PasteResult =
  | { ok: true; format: PasteFormat; items: PastedServer[] }
  | { ok: false };

function recognizeObject(obj: Record<string, unknown>): PasteResult {
  let items: PastedServer[] | null = null;
  let format: PasteFormat = "single";
  if (isObject(obj.mcpServers)) {
    items = entriesOf(obj.mcpServers);
    format = "mcpServers";
  } else if (isObject(obj.mcp)) {
    items = Object.entries(obj.mcp)
      .filter(([, value]) => isObject(value))
      .map(([name, value]) => ({
        name,
        spec: fromOpenCode(value as Record<string, unknown>),
      }));
    format = "opencode";
  } else if (isObject(obj.mcp_servers)) {
    items = entriesOf(obj.mcp_servers);
    format = "codex";
  } else if (looksLikeSpec(obj)) {
    items = [{ name: "", spec: normalizeSpec(obj) }];
    format = "single";
  } else {
    const keys = Object.keys(obj);
    if (keys.length && keys.every((key) => looksLikeSpec(obj[key]))) {
      items = entriesOf(obj);
      format = "named";
    }
  }
  if (!items || items.length === 0) return { ok: false };
  return { ok: true, format, items };
}

/**
 * 识别粘贴进来的 MCP 配置：单个服务器对象、"名称": {…}、{"mcpServers": {…}}、
 * Codex 的 mcp_servers（JSON）、OpenCode 的 mcp.local / remote。空文本返回 null。
 *
 * 注意：本仓前端未引入 TOML 解析器，Codex TOML（`[mcp_servers.名称]`）不识别。
 */
export function recognizePaste(text: string): PasteResult | null {
  const trimmed = text.trim();
  if (!trimmed) return null;

  let parsed: unknown = null;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    try {
      parsed = JSON.parse(`{${trimmed.replace(/,\s*$/, "")}}`);
    } catch {
      parsed = null;
    }
  }
  if (!isObject(parsed)) return { ok: false };
  return recognizeObject(parsed);
}

// ─── JSON 页签的文字 → spec ───────────────────────────────────────────────

export type JsonParseError =
  | { kind: "syntax"; line: number | null }
  | { kind: "notObject" }
  /** 值还是占位符，但草稿里没有这个键的原值可换回（改了键名、或新加的键）。 */
  | { kind: "maskedUnknown"; field: "env" | "headers"; key: string };

export type JsonParseResult =
  | { ok: true; spec: NormalizedSpec }
  | { ok: false; error: JsonParseError };

function lineOfError(error: unknown, text: string): number | null {
  const message = String((error as Error)?.message ?? "");
  const lineMatch = /line (\d+)/.exec(message);
  if (lineMatch) return Number(lineMatch[1]);
  const posMatch = /position (\d+)/.exec(message);
  if (posMatch) return text.slice(0, Number(posMatch[1])).split("\n").length;
  return null;
}

/**
 * 解析 JSON 页签；占位符的值换回草稿里的原值。原值按键名找：改了键名、或新加的键
 * 还留着占位符，就没有原值可换，不能悄悄存成空串（凭据会丢），报错让用户填真实值。
 */
export function parseJsonText(
  text: string,
  previous: McpDraftConnection,
): JsonParseResult {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (error) {
    return {
      ok: false,
      error: { kind: "syntax", line: lineOfError(error, text) },
    };
  }
  if (!isObject(parsed)) return { ok: false, error: { kind: "notObject" } };
  const before = {
    env: objectOf(previous.env),
    headers: objectOf(previous.headers),
  };
  for (const field of ["env", "headers"] as const) {
    const map = parsed[field];
    if (!isObject(map)) continue;
    for (const key of Object.keys(map)) {
      if (map[key] !== SECRET_MASK) continue;
      const original = before[field][key];
      if (original === undefined) {
        return { ok: false, error: { kind: "maskedUnknown", field, key } };
      }
      map[key] = original;
    }
  }
  return { ok: true, spec: normalizeSpec(parsed) };
}

// ─── 校验 ──────────────────────────────────────────────────────────────────

export type McpFieldError =
  | "nameRequired"
  | "nameSpaces"
  | "nameExists"
  | "commandRequired"
  | "urlRequired"
  | "urlScheme";

export interface McpDraftErrors {
  name?: McpFieldError;
  command?: McpFieldError;
  url?: McpFieldError;
}

export function validateDraft(
  name: string,
  conn: McpDraftConnection,
  options: { checkName: boolean; existingIds: readonly string[] },
): McpDraftErrors {
  const errors: McpDraftErrors = {};
  if (options.checkName) {
    const trimmed = name.trim();
    if (!trimmed) errors.name = "nameRequired";
    else if (/\s/.test(trimmed)) errors.name = "nameSpaces";
    else if (options.existingIds.includes(trimmed)) errors.name = "nameExists";
  }
  if (conn.transport === "stdio") {
    if (!conn.command.trim()) errors.command = "commandRequired";
  } else if (!conn.url.trim()) {
    errors.url = "urlRequired";
  } else if (!/^https?:\/\//i.test(conn.url.trim())) {
    errors.url = "urlScheme";
  }
  return errors;
}

export function uniqueId(base: string, existingIds: readonly string[]): string {
  const candidate = base.trim() || "mcp-server";
  if (!existingIds.includes(candidate)) return candidate;
  let index = 1;
  while (existingIds.includes(`${candidate}-${index}`)) index += 1;
  return `${candidate}-${index}`;
}

// ─── 统一规范（中心库 server 字段：{ type, command, args, env } / { type, url, headers }）──

/** 已保存服务器的 `server` 字段 → 表单草稿。 */
export function connectionOfSpec(spec: Record<string, unknown> | null | undefined): McpDraftConnection {
  const normalized = normalizeSpec(spec ?? {});
  return {
    transport: normalized.transport,
    command: normalized.command,
    args: normalized.args,
    env: rowsOf(normalized.env),
    url: normalized.url,
    headers: rowsOf(normalized.headers),
  };
}

/** 归一规格 → 中心库 `server` 字段（stdio 写 type/command/args/env；远程写 type/url/headers）。 */
export function specValueOf(spec: NormalizedSpec): Record<string, unknown> {
  const conn: McpDraftConnection = {
    transport: spec.transport,
    command: spec.command,
    args: spec.args,
    env: rowsOf(spec.env),
    url: spec.url,
    headers: rowsOf(spec.headers),
  };
  const normalized = specOf(conn);
  if (normalized.transport === "stdio") {
    return {
      type: "stdio",
      command: normalized.command,
      args: normalized.args,
      env: normalized.env,
    };
  }
  return { type: normalized.transport, url: normalized.url, headers: normalized.headers };
}

/** 表单草稿 → 中心库 `server` 字段。 */
export function specFromConnection(conn: McpDraftConnection): Record<string, unknown> {
  return specValueOf(specOf(conn));
}

/** 列表第二行：stdio 显示命令 + 参数，远程显示去掉协议头的 URL。永不含 env / headers。 */
export function summaryOfSpec(spec: Record<string, unknown> | null | undefined): string {
  const normalized = normalizeSpec(spec ?? {});
  if (normalized.transport !== "stdio") return normalized.url.replace(/^https?:\/\//i, "");
  return [normalized.command, ...normalized.args].join(" ").trim();
}

/** 把任意名称/ID 归一为服务器 id（小写、连字符）。 */
export function slugifyId(name: string): string {
  return name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^-+|-+$/g, "");
}
