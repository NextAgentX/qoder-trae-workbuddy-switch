/**
 * MCP 服务器编辑器（新增 / 编辑）：表单页签 + JSON 页签共用一份草稿。
 *
 * 移植自 cc-switch `McpFormModal` / `mcpDraft.ts`；样式与交互对齐本仓 v4 Rhea 体系。
 * 凭据（env / headers）在 JSON 视图里以占位符展示，保存时换回原值。
 */
import { useEffect, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import {
  deleteMcpServer,
  probeMcpServer,
  saveMcpServer,
  type McpProbeResult,
} from "@/lib/api/config-center";
import type { McpServer } from "@/lib/api/gateway";
import { Icon, V4Drawer } from "../../../ui";
import {
  connectionOf,
  jsonTextOf,
  parseJsonText,
  specOf,
  uniqueId,
  validateDraft,
  type KeyValueRow,
  type McpDraftConnection,
  type McpTransport,
} from "./mcpDraft";

const TRANSPORTS: { id: McpTransport; label: string }[] = [
  { id: "stdio", label: "本地命令" },
  { id: "http", label: "HTTP" },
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

interface McpServerDialogProps {
  open: boolean;
  initial: McpServer | null;
  existingIds: readonly string[];
  onClose: () => void;
  onSaved: (server: McpServer) => void;
}

function emptyConnection(): McpDraftConnection {
  return { transport: "stdio", command: "", args: [], env: [], url: "", headers: [] };
}

export function McpServerDialog({ open, initial, existingIds, onClose, onSaved }: McpServerDialogProps) {
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [conn, setConn] = useState<McpDraftConnection>(emptyConnection());
  const [mode, setMode] = useState<"form" | "json">("form");
  const [jsonText, setJsonText] = useState("");
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const [probe, setProbe] = useState<McpProbeResult | null>(null);
  const [probeBusy, setProbeBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    setName(initial?.name ?? "");
    setDescription(initial?.description ?? "");
    setConn(initial ? connectionOf(initial) : emptyConnection());
    setMode("form");
    setJsonText("");
    setErrors({});
    setProbe(null);
  }, [open, initial]);

  const isEdit = Boolean(initial);

  function patchConn(patch: Partial<McpDraftConnection>) {
    setConn((prev) => ({ ...prev, ...patch }));
    setErrors({});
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

  // 把草稿收敛成保存用的服务器体（JSON 页签编辑过则以解析结果为准）。
  function assemble(): McpServer | null {
    let draft = conn;
    if (mode === "json") {
      const parsed = parseJsonText(jsonText, conn);
      if (!parsed.ok) {
        const key =
          parsed.error.kind === "syntax"
            ? "command"
            : parsed.error.kind === "maskedUnknown"
              ? "headers"
              : "command";
        setErrors({ [key]: parsed.error.kind === "notObject" ? "需为 JSON 对象" : ERROR_TEXT.commandRequired });
        return null;
      }
      draft = {
        transport: parsed.spec.transport,
        command: parsed.spec.command,
        args: parsed.spec.args,
        env: Object.entries(parsed.spec.env).map(([k, v]) => ({ key: k, value: v })),
        url: parsed.spec.url,
        headers: Object.entries(parsed.spec.headers).map(([k, v]) => ({ key: k, value: v })),
      };
    }
    const fieldErrors = validateDraft(name, draft, { checkName: true, existingIds });
    const mapped: Record<string, string> = {};
    for (const [key, err] of Object.entries(fieldErrors)) {
      if (err) mapped[key] = ERROR_TEXT[err] ?? err;
    }
    setErrors(mapped);
    if (Object.keys(mapped).length > 0) return null;

    const spec = specOf(draft);
    const id = initial?.id || uniqueId(name, existingIds);
    return {
      id,
      name: name.trim(),
      description: description.trim(),
      transport: spec.transport,
      command: spec.command,
      args: spec.args,
      env: spec.env,
      url: spec.url,
      headers: spec.headers,
      enabled: initial?.enabled ?? true,
      createdAt: initial?.createdAt,
      updatedAt: initial?.updatedAt,
    };
  }

  async function handleSave() {
    const server = assemble();
    if (!server) return;
    setSaving(true);
    try {
      const res = await saveMcpServer(server);
      toast(res.ok ? (isEdit ? "MCP 服务器已更新" : "MCP 服务器已新增") : "保存未完成");
      onSaved(res.server);
      onClose();
    } catch (e) {
      toast(`保存失败：${asError(e)}`);
    } finally {
      setSaving(false);
    }
  }

  async function handleProbe() {
    const server = assemble();
    if (!server) return;
    setProbeBusy(true);
    try {
      const result = await probeMcpServer(server);
      setProbe(result);
    } catch (e) {
      toast(`探测失败：${asError(e)}`);
    } finally {
      setProbeBusy(false);
    }
  }

  async function handleDelete() {
    if (!initial) return;
    const ok = window.confirm(`确认删除 MCP 服务器「${initial.name}」？\n已同步到各客户端的配置不会被自动移除。`);
    if (!ok) return;
    try {
      await deleteMcpServer(initial.id);
      toast("MCP 服务器已删除");
      onClose();
    } catch (e) {
      toast(`删除失败：${asError(e)}`);
    }
  }

  const envRows = conn.env;
  const headerRows = conn.headers;

  if (!open) return null;

  return (
    <V4Drawer
      onClose={onClose}
      title={isEdit ? `编辑 MCP 服务器 · ${initial?.name ?? ""}` : "新增 MCP 服务器"}
      data-role="mcp-server-dialog"
      footer={
        <>
          {isEdit ? (
            <button type="button" className="btn sm danger" data-write="" onClick={() => void handleDelete()}>
              <Icon name="trash" size={13} /> 删除
            </button>
          ) : null}
          <span className="grow" />
          <button type="button" className="btn sm ghost" disabled={probeBusy} onClick={() => void handleProbe()}>
            <Icon name="wifi" size={13} /> {probeBusy ? "探测中…" : "连接探测"}
          </button>
          <button type="button" className="btn" onClick={onClose}>取消</button>
          <button type="button" className="btn primary" data-write="" disabled={saving} onClick={() => void handleSave()}>
            <Icon name="check" size={13} /> {saving ? "保存中…" : "保存"}
          </button>
        </>
      }
    >
      <div className="v4-form-grid" style={{ gap: 12 }}>
        <label className="field">
          <span>名称</span>
          <input value={name} placeholder="例如 filesystem-server" onChange={(e) => { setName(e.target.value); setErrors({}); }} />
          {errors.name ? <span className="tiny" style={{ color: "var(--rhea-danger, #ef4444)" }}>{errors.name}</span> : null}
        </label>
        <label className="field">
          <span>描述（可选）</span>
          <input value={description} placeholder="这个 MCP 服务提供什么能力" onChange={(e) => setDescription(e.target.value)} />
        </label>
      </div>

      <div className="tabs" role="tablist" style={{ margin: "12px 0" }}>
        <button type="button" role="tab" className={`tab ${mode === "form" ? "on" : ""}`} onClick={() => setMode("form")}>表单</button>
        <button type="button" role="tab" className={`tab ${mode === "json" ? "on" : ""}`} onClick={() => { setMode("json"); setJsonText(jsonTextOf(conn, false)); }}>JSON</button>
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
                {errors.command ? <span className="tiny" style={{ color: "var(--rhea-danger, #ef4444)" }}>{errors.command}</span> : null}
              </label>
              <label className="field">
                <span>参数（空格分隔）</span>
                <input
                  value={conn.args.join(" ")}
                  placeholder="例如 -y @modelcontextprotocol/server-filesystem"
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
                <input value={conn.url} placeholder="https://example.com/sse" onChange={(e) => patchConn({ url: e.target.value })} />
                {errors.url ? <span className="tiny" style={{ color: "var(--rhea-danger, #ef4444)" }}>{errors.url}</span> : null}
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
        <label className="field">
          <span>JSON 配置（env / headers 凭据以占位符展示）</span>
          <textarea
            rows={14}
            spellCheck={false}
            value={jsonText}
            onChange={(e) => setJsonText(e.target.value)}
            style={{ fontFamily: "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace", fontSize: 12, lineHeight: 1.55 }}
          />
          {errors.command ? <span className="tiny" style={{ color: "var(--rhea-danger, #ef4444)" }}>{errors.command}</span> : null}
        </label>
      )}

      {probe ? (
        <div className={`notice ${probe.reachable ? "ok" : "bad"}`} data-role="mcp-probe-result">
          <b>{probe.reachable ? "探测可达" : "探测不可达"}</b>
          <span className="tiny mono" style={{ marginLeft: 8 }}>{probe.target}</span>
          <div className="tiny" style={{ marginTop: 4 }}>{probe.detail}</div>
        </div>
      ) : null}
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
          <div className="kv" key={i} style={{ gap: 6 }}>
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
        <button type="button" className="btn sm ghost" onClick={() => onAdd(kind)}>
          <Icon name="plus" size={12} /> 新增一行
        </button>
      </div>
    </div>
  );
}
