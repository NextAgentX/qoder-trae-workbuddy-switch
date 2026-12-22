/**
 * MCP 服务器中心：列表 CRUD / 启停 / 连接探测 / 各客户端同步矩阵（plan · apply · restore）。
 *
 * 数据与写操作全部走后端真实命令；视图对齐 cc-switch `UnifiedMcpPanel`，样式沿用本仓 v4 体系。
 */
import { useCallback, useMemo, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import {
  applyMcpSync,
  deleteMcpServer,
  listMcpServers,
  planMcpSync,
  probeMcpServer,
  restoreMcpSync,
  saveMcpServer,
  type McpProbeResult,
} from "@/lib/api/config-center";
import type { McpServer, McpTargetStatus } from "@/lib/api/gateway";
import { useAsyncData } from "../../../useAsyncData";
import { Icon, SectionCard } from "../../../ui";
import { Switch } from "../shared";
import { summaryOf } from "./mcpDraft";
import { McpServerDialog } from "./McpServerDialog";

const STATUS_LABEL: Record<string, string> = {
  wired: "已接入",
  drifted: "有漂移",
  "not-wired": "未接入",
  "parse-failed": "解析失败",
};

export function McpCenterPanel() {
  const mcp = useAsyncData(listMcpServers);
  const [query, setQuery] = useState("");
  const [editor, setEditor] = useState<{ open: boolean; initial: McpServer | null }>({
    open: false,
    initial: null,
  });
  const [probes, setProbes] = useState<Record<string, McpProbeResult>>({});
  const [busyId, setBusyId] = useState<string | null>(null);
  const [planNote, setPlanNote] = useState<{ target: string; text: string } | null>(null);
  const [syncBusy, setSyncBusy] = useState<string | null>(null);

  const servers = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = mcp.data?.servers ?? [];
    if (!q) return list;
    return list.filter((s) =>
      [s.id, s.name, s.description, summaryOf(s)].join("\n").toLowerCase().includes(q),
    );
  }, [mcp.data, query]);

  const enabledIds = useMemo(
    () => (mcp.data?.servers ?? []).filter((s) => s.enabled).map((s) => s.id),
    [mcp.data],
  );

  const reload = useCallback(() => {
    void mcp.reload();
  }, [mcp]);

  async function toggleEnabled(server: McpServer, next: boolean) {
    setBusyId(server.id);
    try {
      await saveMcpServer({ ...server, enabled: next });
      await mcp.reload();
      toast(next ? `已启用「${server.name}」` : `已停用「${server.name}」`);
    } catch (e) {
      toast(`操作失败：${asError(e)}`);
    } finally {
      setBusyId(null);
    }
  }

  async function handleProbe(server: McpServer) {
    setBusyId(server.id);
    try {
      const result = await probeMcpServer(server);
      setProbes((prev) => ({ ...prev, [server.id]: result }));
    } catch (e) {
      toast(`探测失败：${asError(e)}`);
    } finally {
      setBusyId(null);
    }
  }

  async function handleDelete(server: McpServer) {
    const ok = window.confirm(`确认删除 MCP 服务器「${server.name}」？\n已同步到各客户端的配置不会被自动移除。`);
    if (!ok) return;
    setBusyId(server.id);
    try {
      await deleteMcpServer(server.id);
      await mcp.reload();
      toast("MCP 服务器已删除");
    } catch (e) {
      toast(`删除失败：${asError(e)}`);
    } finally {
      setBusyId(null);
    }
  }

  async function handlePlan(target: string) {
    setSyncBusy(target);
    setPlanNote(null);
    try {
      const { plan } = await planMcpSync(target, enabledIds);
      const changes = plan.changes
        .map((c) => `${c.serverId} · ${c.action}${c.externalConflict ? "（外部冲突）" : ""}`)
        .join("；");
      const text = `预检：${plan.changes.length} 条变更（${changes || "无"}）${
        plan.warnings.length ? `；警告：${plan.warnings.join("；")}` : ""
      }${plan.parseError ? `；解析失败：${plan.parseError}` : ""}`;
      setPlanNote({ target, text });
    } catch (e) {
      toast(`预检失败：${asError(e)}`);
    } finally {
      setSyncBusy(null);
    }
  }

  async function handleApply(target: string) {
    setSyncBusy(target);
    try {
      const res = await applyMcpSync(target, enabledIds);
      await mcp.reload();
      toast(res.ok ? `已同步到 ${target}` : "同步未完成");
    } catch (e) {
      toast(`同步失败：${asError(e)}`);
    } finally {
      setSyncBusy(null);
    }
  }

  async function handleRestore(target: string) {
    setSyncBusy(target);
    try {
      const res = await restoreMcpSync(target);
      await mcp.reload();
      toast(res.ok ? `已恢复 ${target} 的托管配置` : "恢复未完成");
    } catch (e) {
      toast(`恢复失败：${asError(e)}`);
    } finally {
      setSyncBusy(null);
    }
  }

  return (
    <div className="stack" data-role="config-mcp-center">
      <SectionCard
        title="MCP 服务器"
        subtitle={`来自 get_mcp_servers · 共 ${mcp.data?.servers.length ?? 0} 个，启用 ${enabledIds.length} 个`}
        actions={
          <>
            <input
              aria-label="搜索 MCP 服务器"
              placeholder="搜索名称 / 命令 / 地址"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              style={{ maxWidth: 220 }}
            />
            <button type="button" className="btn sm ghost" onClick={reload}>
              <Icon name="refresh" size={13} /> 刷新
            </button>
            <button type="button" className="btn sm primary" data-write="" onClick={() => setEditor({ open: true, initial: null })}>
              <Icon name="plus" size={13} /> 新增服务器
            </button>
          </>
        }
      >
        {mcp.loading ? <div className="notice">正在读取…</div> : null}
        {mcp.error ? <div className="notice bad" role="alert">读取失败：{mcp.error}</div> : null}
        {mcp.data && servers.length === 0 ? (
          <div className="empty" style={{ padding: 18 }}>
            <p>尚未配置 MCP 服务器，点「新增服务器」从命令、HTTP 或 SSE 接入。</p>
          </div>
        ) : null}
        {mcp.data && servers.length > 0 ? (
          <div className="tbl-wrap">
            <table className="tbl">
              <thead>
                <tr><th>名称</th><th>传输</th><th>命令 / 地址</th><th>探测</th><th>启用</th><th>操作</th></tr>
              </thead>
              <tbody>
                {servers.map((server) => {
                  const probe = probes[server.id];
                  return (
                    <tr key={server.id}>
                      <td>
                        <b>{server.name}</b>
                        <div className="tiny mono">{server.id}</div>
                        {server.description ? <div className="tiny">{server.description}</div> : null}
                      </td>
                      <td><span className="chip outline">{server.transport}</span></td>
                      <td className="mono tiny" style={{ wordBreak: "break-all" }}>{summaryOf(server) || "—"}</td>
                      <td>
                        {probe ? (
                          <span className={`chip ${probe.reachable ? "ok" : "bad"}`}>{probe.reachable ? "可达" : "不可达"}</span>
                        ) : (
                          <span className="tiny">未探测</span>
                        )}
                        {probe ? <div className="tiny" style={{ maxWidth: 200 }}>{probe.detail}</div> : null}
                      </td>
                      <td>
                        <Switch
                          on={server.enabled}
                          label={`启用 ${server.name}`}
                          disabled={busyId === server.id}
                          onChange={() => void toggleEnabled(server, !server.enabled)}
                        />
                      </td>
                      <td className="nowrap">
                        <button type="button" className="btn sm ghost" disabled={busyId === server.id} onClick={() => void handleProbe(server)}>
                          <Icon name="wifi" size={12} /> 探测
                        </button>
                        <button type="button" className="btn sm ghost" onClick={() => setEditor({ open: true, initial: server })}>
                          编辑
                        </button>
                        <button type="button" className="btn sm danger" data-write="" disabled={busyId === server.id} onClick={() => void handleDelete(server)}>
                          <Icon name="trash" size={12} /> 删除
                        </button>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        ) : null}
      </SectionCard>

      <SectionCard title="同步到客户端" subtitle="按目标客户端对账式写入；只同步已启用的服务器">
        {(mcp.data?.targets ?? []).length === 0 ? (
          <div className="tiny">没有检测到 MCP 目标客户端。</div>
        ) : (
          <div className="tbl-wrap">
            <table className="tbl">
              <thead>
                <tr><th>目标</th><th>状态</th><th>配置文件</th><th>托管服务</th><th>操作</th></tr>
              </thead>
              <tbody>
                {(mcp.data?.targets ?? []).map((target) => (
                  <TargetRow
                    key={target.target}
                    target={target}
                    busy={syncBusy === target.target}
                    planActive={planNote?.target === target.target}
                    planText={planNote?.target === target.target ? planNote.text : null}
                    onPlan={() => void handlePlan(target.target)}
                    onApply={() => void handleApply(target.target)}
                    onRestore={() => void handleRestore(target.target)}
                  />
                ))}
              </tbody>
            </table>
          </div>
        )}
        <div className="v4-note" style={{ padding: "8px 0 0" }}>
          「预检」只算变更不写盘；「同步」先备份再写入并回读校验；「恢复」剔除本工具托管块。
        </div>
      </SectionCard>

      <McpServerDialog
        open={editor.open}
        initial={editor.initial}
        existingIds={(mcp.data?.servers ?? [])
          .filter((s) => s.id !== editor.initial?.id)
          .map((s) => s.id)}
        onClose={() => setEditor({ open: false, initial: null })}
        onSaved={() => void mcp.reload()}
      />
    </div>
  );
}

interface TargetRowProps {
  target: McpTargetStatus;
  busy: boolean;
  planActive: boolean;
  planText: string | null;
  onPlan: () => void;
  onApply: () => void;
  onRestore: () => void;
}

function TargetRow({ target, busy, planActive, planText, onPlan, onApply, onRestore }: TargetRowProps) {
  const tone =
    target.status === "wired" ? "ok" : target.status === "drifted" || target.status === "parse-failed" ? "warn" : "";
  return (
    <tr>
      <td>
        <b>{target.label}</b>
        <div className="tiny mono">{target.target}</div>
      </td>
      <td><span className={`chip ${tone}`}>{STATUS_LABEL[target.status] ?? target.status}</span></td>
      <td className="mono tiny" style={{ wordBreak: "break-all", maxWidth: 260 }}>{target.path}</td>
      <td className="tiny" style={{ maxWidth: 220 }}>
        {target.managedIds.length ? target.managedIds.join("、") : "—"}
        {target.error ? <div className="notice bad" style={{ marginTop: 4 }}>{target.error}</div> : null}
        {planActive && planText ? <div className="notice" style={{ marginTop: 4 }}>{planText}</div> : null}
      </td>
      <td className="nowrap">
        <button type="button" className="btn sm ghost" disabled={busy} onClick={onPlan}>预检</button>
        <button type="button" className="btn sm" data-write="" disabled={busy} onClick={onApply}>同步</button>
        <button type="button" className="btn sm ghost" data-write="" disabled={busy} onClick={onRestore}>恢复</button>
      </td>
    </tr>
  );
}
