/**
 * MCP 服务器编辑器（新增 / 编辑）—— 移植 cc-switch `McpFormModal`。
 *
 * 表单页签与 JSON 页签共用一份草稿（`mcpDraft.ts`）；支持粘贴识别（mcpServers / Codex /
 * OpenCode / 单个对象 / 名称映射）、env / headers 凭据在 JSON 视图里以占位符打码、
 * 逐客户端启用开关，以及描述 / 主页 / 文档 / 标签等元信息。
 */
import { useEffect, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import {
  mcpCenterSave,
  type McpAppInfo,
  type McpAppKey,
  type McpApps,
  type McpCenterServer,
  type McpServerDraft,
} from "@/lib/api/center";
import { Icon, V4Drawer } from "../../../ui";
import {
  connectionOfSpec,
  jsonTextOf,
  parseJsonText,
  recognizePaste,
  slugifyId,
  specFromConnection,
  uniqueId,
  validateDraft,
  type KeyValueRow,
  type McpDraftConnection,
  type McpTransport,
  type NormalizedSpec,
} from "./mcpDraft";

const TRANSPORTS: { id: McpTransport; label: string }[] = [
  { id: "stdio", label: "本地命令 (stdio)" },
  { id: "http", label: "Streamable HTTP" },
  { id: "sse", label: "SSE" },
];

const ERROR_TEXT: Record<string, string> = {
  nameRequired: "请填写服务器名称",
  nameSpaces: "名称不能包含空格",
  nameExists: "该名称已存在",
  commandRequired: "请填写启动命令",
  urlRequired: "请填写服务地址",
  urlScheme: "地址需以 http:// 或 https:// 开头",
};

const ALL_APP_KEYS: McpAppKey[] = [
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

/** 快捷模板 —— 移植 cc-switch `config/mcpPresets.ts`（仅新建时可选）。 */
interface McpPreset {
  id: string;
  tags: string[];
  description: string;
  homepage: string;
  docs: string;
  connection: McpDraftConnection;
}

function presetNpx(packageName: string, extraArgs: string[] = []): McpDraftConnection {
  const windows = typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);
  return {
    transport: "stdio",
    command: windows ? "cmd" : "npx",
    args: windows ? ["/c", "npx", ...extraArgs, packageName] : [...extraArgs, packageName],
    env: [],
    url: "",
    headers: [],
  };
}

function presetUvx(packageName: string): McpDraftConnection {
  return { transport: "stdio", command: "uvx", args: [packageName], env: [], url: "", headers: [] };
}

const MCP_PRESETS: McpPreset[] = [
  {
    id: "fetch",
    tags: ["stdio", "http", "web"],
    description: "通用 HTTP 请求工具，支持 GET/POST 等 HTTP 方法，适合快速请求接口/抓取网页数据",
    homepage: "https://github.com/modelcontextprotocol/servers",
    docs: "https://github.com/modelcontextprotocol/servers/tree/main/src/fetch",
    connection: presetUvx("mcp-server-fetch"),
  },
  {
    id: "time",
    tags: ["stdio", "time", "utility"],
    description: "时间查询工具，提供当前时间、时区转换、日期计算等功能",
    homepage: "https://github.com/modelcontextprotocol/servers",
    docs: "https://github.com/modelcontextprotocol/servers/tree/main/src/time",
    connection: presetUvx("mcp-server-time"),
  },
  {
    id: "memory",
    tags: ["stdio", "memory", "graph"],
    description: "知识图谱记忆系统，支持存储实体、关系和观察，让 AI 记住对话中的重要信息",
    homepage: "https://github.com/modelcontextprotocol/servers",
    docs: "https://github.com/modelcontextprotocol/servers/tree/main/src/memory",
    connection: presetNpx("@modelcontextprotocol/server-memory", ["-y"]),
  },
  {
    id: "sequential-thinking",
    tags: ["stdio", "thinking", "reasoning"],
    description: "顺序思考工具，帮助 AI 将复杂问题分解为多个步骤，逐步深入思考",
    homepage: "https://github.com/modelcontextprotocol/servers",
    docs: "https://github.com/modelcontextprotocol/servers/tree/main/src/sequentialthinking",
    connection: presetNpx("@modelcontextprotocol/server-sequential-thinking", ["-y"]),
  },
  {
    id: "context7",
    tags: ["stdio", "docs", "search"],
    description: "Context7 文档搜索工具，提供最新的库文档和代码示例，配置 key 会有更高限额",
    homepage: "https://context7.com",
    docs: "https://github.com/upstash/context7/blob/master/README.md",
    connection: presetNpx("@upstash/context7-mcp", ["-y"]),
  },
];

const PRESET_LABELS: Record<string, string> = {
  fetch: "网页抓取",
  time: "时间",
  memory: "记忆图谱",
  "sequential-thinking": "循序思考",
  context7: "Context7 文档",
};

function emptyApps(): McpApps {
  const out = {} as McpApps;
  for (const key of ALL_APP_KEYS) out[key] = false;
  return out;
}

function connectionFromSpecValue(spec: NormalizedSpec): McpDraftConnection {
  return {
    transport: spec.transport,
    command: spec.command,
    args: spec.args,
    env: Object.entries(spec.env).map(([key, value]) => ({ key, value })),
    url: spec.url,
    headers: Object.entries(spec.headers).map(([key, value]) => ({ key, value })),
  };
}

interface McpServerDialogProps {
  open: boolean;
  initial: McpCenterServer | null;
  appInfos: McpAppInfo[];
  existingIds: readonly string[];
  existingNames: readonly string[];
  onClose: () => void;
  onSaved: (server: McpCenterServer) => void;
}

function emptyConnection(): McpDraftConnection {
  return { transport: "stdio", command: "", args: [], env: [], url: "", headers: [] };
}

export function McpServerDialog({
  open,
  initial,
  appInfos,
  existingIds,
  existingNames,
  onClose,
  onSaved,
}: McpServerDialogProps) {
  const [name, setName] = useState("");
  const [id, setId] = useState("");
  const [idTouched, setIdTouched] = useState(false);
  const [description, setDescription] = useState("");
  const [homepage, setHomepage] = useState("");
  const [docs, setDocs] = useState("");
  const [tagsText, setTagsText] = useState("");
  const [apps, setApps] = useState<McpApps>(emptyApps);
  const [conn, setConn] = useState<McpDraftConnection>(emptyConnection);
  const [mode, setMode] = useState<"form" | "json">("form");
  const [jsonText, setJsonText] = useState("");
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const [template, setTemplate] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setName(initial?.name ?? "");
    setId(initial?.id ?? "");
    setIdTouched(Boolean(initial));
    setDescription(initial?.description ?? "");
    setHomepage(initial?.homepage ?? "");
    setDocs(initial?.docs ?? "");
    setTagsText((initial?.tags ?? []).join(", "));
    setApps({ ...emptyApps(), ...(initial?.apps ?? {}) });
    setConn(initial ? connectionOfSpec(initial.server) : emptyConnection());
    setMode("form");
    setJsonText("");
    setErrors({});
    setTemplate(null);
  }, [open, initial]);

  const isEdit = Boolean(initial);
  const otherIds = existingIds.filter((item) => item !== initial?.id);
  const otherNames = existingNames.filter((item) => item !== initial?.name);

  /** 选择快捷模板：填名称 / 连接 / 元信息，与 cc-switch `pickTemplate` 一致。 */
  function pickPreset(preset: McpPreset) {
    const nextName = uniqueId(preset.id, existingIds);
    setTemplate(preset.id);
    setName(nextName);
    setIdTouched(false);
    setConn({
      ...preset.connection,
      args: [...preset.connection.args],
      env: [...preset.connection.env],
      headers: [...preset.connection.headers],
    });
    setTagsText(preset.tags.join(", "));
    setDescription(preset.description);
    setHomepage(preset.homepage);
    setDocs(preset.docs);
    setMode("form");
    setErrors({});
  }

  function patchConn(patch: Partial<McpDraftConnection>) {
    setConn((prev) => ({ ...prev, ...patch }));
    setErrors({});
  }

  function handleNameChange(next: string) {
    setName(next);
    setErrors({});
    if (!isEdit && !idTouched) {
      const base = slugifyId(next) || "mcp-server";
      setId(uniqueId(base, otherIds));
    }
  }

  function updateRow(kind: "env" | "headers", index: number, patch: Partial<KeyValueRow>) {
    setConn((prev) => {
      const rows = prev[kind].map((row, i) => (i === index ? { ...row, ...patch } : row));
      return { ...prev, [kind]: rows };
    });
  }

  function addRow(kind: "env" | "headers") {
    setConn((prev) => ({ ...prev, [kind]: [...prev[kind], { key: "", value: "" }] }));
  }

  function removeRow(kind: "env" | "headers", index: number) {
    setConn((prev) => ({ ...prev, [kind]: prev[kind].filter((_, i) => i !== index) }));
  }

  function toggleApp(app: McpAppKey) {
    setApps((prev) => ({ ...prev, [app]: !prev[app] }));
  }

  async function handlePasteRecognize() {
    let text = "";
    try {
      text = await navigator.clipboard.readText();
    } catch {
      toast("无法读取剪贴板，请直接把 JSON 粘贴到下方文本框后保存");
      return;
    }
    const result = recognizePaste(text);
    if (!result || !result.ok) {
      toast("剪贴板内容无法识别为 MCP 服务器配置");
      return;
    }
    const first = result.items[0];
    setConn(connectionFromSpecValue(first.spec));
    if (first.name && !name.trim()) {
      handleNameChange(first.name);
    }
    setMode("form");
    setErrors({});
    const extra = result.items.length > 1 ? `（共 ${result.items.length} 个，已取第一个）` : "";
    toast(`已识别配置并填入表单${extra}`);
  }

  // 把草稿收敛成保存用的提交体（JSON 页签编辑过则以解析结果为准）。
  function assemble(): McpServerDraft | null {
    let draft = conn;
    if (mode === "json") {
      const parsed = parseJsonText(jsonText, conn);
      if (!parsed.ok) {
        const message =
          parsed.error.kind === "syntax"
            ? `JSON 语法错误${parsed.error.line ? `（第 ${parsed.error.line} 行）` : ""}`
            : parsed.error.kind === "notObject"
              ? "JSON 顶层必须是一个对象"
              : `${parsed.error.field} 的「${parsed.error.key}」仍是占位符，请填写真实值`;
        setErrors({ json: message });
        return null;
      }
      draft = connectionFromSpecValue(parsed.spec);
    }
    const fieldErrors = validateDraft(name, draft, { checkName: true, existingIds: otherNames });
    const mapped: Record<string, string> = {};
    for (const [key, err] of Object.entries(fieldErrors)) {
      if (err) mapped[key] = ERROR_TEXT[err] ?? err;
    }
    const trimmedId = id.trim();
    if (!trimmedId) mapped.id = "请填写服务器 ID";
    else if (!/^[a-zA-Z0-9_-]+$/.test(trimmedId)) mapped.id = "ID 只能包含字母、数字、连字符与下划线";
    else if (otherIds.includes(trimmedId)) mapped.id = "该 ID 已存在";
    setErrors(mapped);
    if (Object.keys(mapped).length > 0) return null;

    const tags = tagsText
      .split(/[,，]/)
      .map((t) => t.trim())
      .filter(Boolean);
    return {
      id: trimmedId,
      name: name.trim(),
      server: specFromConnection(draft),
      apps: { ...apps },
      description: description.trim() || null,
      homepage: homepage.trim() || null,
      docs: docs.trim() || null,
      tags,
      originalId: initial?.id ?? null,
    };
  }

  async function handleSave() {
    const draft = assemble();
    if (!draft) return;
    setSaving(true);
    try {
      const saved = await mcpCenterSave(draft);
      toast(isEdit ? "MCP 服务器已更新" : "MCP 服务器已新增");
      onSaved(saved);
      onClose();
    } catch (e) {
      toast(`保存失败：${asError(e)}`);
    } finally {
      setSaving(false);
    }
  }

  if (!open) return null;

  const envRows = conn.env;
  const headerRows = conn.headers;
  const enabledAppCount = appInfos.filter((info) => apps[info.app as McpAppKey]).length;

  return (
    <V4Drawer
      onClose={onClose}
      wide
      title={isEdit ? `编辑 MCP 服务器 · ${initial?.name ?? ""}` : "新增 MCP 服务器"}
      data-role="mcp-server-dialog"
      closeDisabled={saving}
      busy={saving}
      footer={
        <>
          <span className="tiny" style={{ marginRight: "auto", alignSelf: "center" }}>
            {enabledAppCount > 0 ? `将启用 ${enabledAppCount} 个客户端` : "暂未启用任何客户端（仅保存到中心库）"}
          </span>
          <button type="button" className="btn" onClick={onClose} disabled={saving}>取消</button>
          <button type="button" className="btn primary" data-write="" disabled={saving} onClick={() => void handleSave()}>
            <Icon name="check" size={13} /> {saving ? "保存中…" : "保存"}
          </button>
        </>
      }
    >
      <div className="stack">
        {!isEdit ? (
          <div className="field">
            <span>快捷模板</span>
            <div className="plugin-foot" style={{ gap: 6 }} role="group" aria-label="MCP 快捷模板">
              {MCP_PRESETS.map((preset) => (
                <span key={preset.id} title={preset.description}>
                  <button
                    type="button"
                    className={`chip ${template === preset.id ? "info" : "outline"}`}
                    style={{ cursor: "pointer" }}
                    aria-pressed={template === preset.id}
                    data-role={`mcp-preset-${preset.id}`}
                    disabled={saving}
                    onClick={() => pickPreset(preset)}
                  >
                    {PRESET_LABELS[preset.id] ?? preset.id}
                  </button>
                </span>
              ))}
            </div>
          </div>
        ) : null}
        <div className="grid cols-2">
          <label className="field">
            <span>名称</span>
            <input
              value={name}
              placeholder="例如 github"
              onChange={(e) => handleNameChange(e.target.value)}
            />
            {errors.name ? <span className="tiny" style={{ color: "var(--destructive)" }}>{errors.name}</span> : null}
          </label>
          <label className="field">
            <span>服务器 ID（写入各客户端配置的键名）</span>
            <input
              value={id}
              placeholder="小写字母 / 数字 / 连字符"
              onChange={(e) => {
                setId(e.target.value);
                setIdTouched(true);
                setErrors({});
              }}
            />
            {errors.id ? <span className="tiny" style={{ color: "var(--destructive)" }}>{errors.id}</span> : null}
          </label>
        </div>

        <label className="field">
          <span>描述（可选）</span>
          <input value={description} placeholder="这个 MCP 服务器提供什么能力" onChange={(e) => setDescription(e.target.value)} />
        </label>

        <div className="tabs" role="tablist" aria-label="编辑方式" style={{ margin: "4px 0" }}>
          <button type="button" role="tab" aria-selected={mode === "form"} className={`tab ${mode === "form" ? "on" : ""}`} onClick={() => setMode("form")}>表单</button>
          <button
            type="button"
            role="tab"
            aria-selected={mode === "json"}
            className={`tab ${mode === "json" ? "on" : ""}`}
            onClick={() => {
              if (mode === "form") setJsonText(jsonTextOf(conn, false));
              setMode("json");
              setErrors({});
            }}
          >
            JSON
          </button>
          <span className="grow" />
          <button type="button" className="btn sm ghost" onClick={() => void handlePasteRecognize()}>
            <Icon name="copy" size={12} /> 粘贴识别
          </button>
        </div>

        {mode === "form" ? (
          <div className="stack">
            <div className="field">
              <span>传输类型</span>
              <div className="plugin-foot" style={{ gap: 6 }}>
                {TRANSPORTS.map((t) => (
                  <button
                    key={t.id}
                    type="button"
                    className={`chip ${conn.transport === t.id ? "info" : "outline"}`}
                    style={{ cursor: "pointer" }}
                    onClick={() => patchConn({ transport: t.id })}
                  >
                    {t.label}
                  </button>
                ))}
              </div>
            </div>

            {conn.transport === "stdio" ? (
              <>
                <label className="field">
                  <span>启动命令</span>
                  <input value={conn.command} placeholder="例如 npx" onChange={(e) => patchConn({ command: e.target.value })} />
                  {errors.command ? <span className="tiny" style={{ color: "var(--destructive)" }}>{errors.command}</span> : null}
                </label>
                <label className="field">
                  <span>参数（空格分隔，含空格的参数请用 JSON 页签编辑）</span>
                  <input
                    value={conn.args.join(" ")}
                    placeholder="例如 -y @modelcontextprotocol/server-filesystem /path"
                    onChange={(e) => patchConn({ args: e.target.value.split(/\s+/).filter(Boolean) })}
                  />
                </label>
                <KeyValueEditor
                  kind="env"
                  label="环境变量"
                  rows={envRows}
                  onUpdate={updateRow}
                  onAdd={addRow}
                  onRemove={removeRow}
                />
              </>
            ) : (
              <>
                <label className="field">
                  <span>服务地址</span>
                  <input
                    value={conn.url}
                    placeholder={conn.transport === "sse" ? "https://example.com/sse" : "https://example.com/mcp"}
                    onChange={(e) => patchConn({ url: e.target.value })}
                  />
                  {errors.url ? <span className="tiny" style={{ color: "var(--destructive)" }}>{errors.url}</span> : null}
                </label>
                <KeyValueEditor
                  kind="headers"
                  label="HTTP Header"
                  rows={headerRows}
                  onUpdate={updateRow}
                  onAdd={addRow}
                  onRemove={removeRow}
                />
              </>
            )}
          </div>
        ) : (
          <div className="stack">
            <label className="field">
              <span>JSON 配置（env / headers 的凭据以占位符展示，保存时自动换回原值）</span>
              <textarea
                rows={14}
                spellCheck={false}
                value={jsonText}
                onChange={(e) => {
                  setJsonText(e.target.value);
                  setErrors({});
                }}
                style={{ fontFamily: "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace", fontSize: 12, lineHeight: 1.55 }}
              />
              {errors.json ? <span className="tiny" style={{ color: "var(--destructive)" }}>{errors.json}</span> : null}
            </label>
            <div className="notice">
              支持直接粘贴 <b>mcpServers</b>、Codex 的 <b>mcp_servers</b>（JSON）、OpenCode 的 <b>mcp</b> 或单个服务器对象；
              也可以点右上角「粘贴识别」自动填回表单。
            </div>
          </div>
        )}

        <div className="field">
          <span>启用客户端（保存时写入对应客户端的 MCP 配置）</span>
          <div className="plugin-foot" style={{ gap: 6 }}>
            {appInfos.map((info) => {
              const key = info.app as McpAppKey;
              const on = Boolean(apps[key]);
              return (
                <button
                  key={info.app}
                  type="button"
                  className={`chip ${on ? "info" : "outline"}`}
                  style={{ cursor: info.available ? "pointer" : "not-allowed", opacity: info.available ? 1 : 0.5 }}
                  title={info.available ? info.path : `${info.path}（未检测到该客户端目录）`}
                  aria-pressed={on}
                  disabled={!info.available}
                  onClick={() => toggleApp(key)}
                >
                  {on ? <Icon name="check" size={11} /> : null}
                  {info.label}
                </button>
              );
            })}
          </div>
        </div>

        <div className="grid cols-3">
          <label className="field">
            <span>主页（可选）</span>
            <input value={homepage} placeholder="https://…" onChange={(e) => setHomepage(e.target.value)} />
          </label>
          <label className="field">
            <span>文档（可选）</span>
            <input value={docs} placeholder="https://…" onChange={(e) => setDocs(e.target.value)} />
          </label>
          <label className="field">
            <span>标签（逗号分隔）</span>
            <input value={tagsText} placeholder="files, local" onChange={(e) => setTagsText(e.target.value)} />
          </label>
        </div>
      </div>
    </V4Drawer>
  );
}

interface KeyValueEditorProps {
  kind: "env" | "headers";
  label: string;
  rows: KeyValueRow[];
  onUpdate: (kind: "env" | "headers", index: number, patch: Partial<KeyValueRow>) => void;
  onAdd: (kind: "env" | "headers") => void;
  onRemove: (kind: "env" | "headers", index: number) => void;
}

function KeyValueEditor({ kind, label, rows, onUpdate, onAdd, onRemove }: KeyValueEditorProps) {
  return (
    <div className="field">
      <span>{label}</span>
      <div className="stack" style={{ gap: 6 }}>
        {rows.map((row, i) => (
          <div className="kv" key={i} style={{ gap: 6, borderTop: 0, padding: 0 }}>
            <input
              aria-label={`${label}键 ${i + 1}`}
              placeholder="键"
              value={row.key}
              onChange={(e) => onUpdate(kind, i, { key: e.target.value })}
            />
            <input
              aria-label={`${label}值 ${i + 1}`}
              placeholder="值"
              value={row.value}
              onChange={(e) => onUpdate(kind, i, { value: e.target.value })}
            />
            <button type="button" className="btn sm ghost" aria-label="删除该行" onClick={() => onRemove(kind, i)}>
              <Icon name="x" size={13} />
            </button>
          </div>
        ))}
        <button type="button" className="btn sm ghost" onClick={() => onAdd(kind)} style={{ alignSelf: "flex-start" }}>
          <Icon name="plus" size={12} /> 新增一行
        </button>
      </div>
    </div>
  );
}