// 账号页「导出账号备份」抽屉（S6）：接真实 API exportAccounts / exportAccountsToPath。
// 原型依据：v13 html 第 7581–7599 行 v6ExportDrawerHtml（选作用域 → 勾选账号 → 导出）。
// 浏览器 / demo：exportAccounts 拿到记录后在抽屉内生成可复制 JSON 文本并支持 Blob 下载（demo 也可用）；
// 真实桌面端：走系统保存对话框 + exportAccountsToPath（桌面专属，demo 不显示该路径）。
// 真实 / demo 走同一条 API 代码路径；失败显著报错，不假装成功。

import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { Scope } from "@/lib/scope";
import { V4Drawer } from "../../ui";
import type { V4Account } from "../../useAccountsData";
import { GATEWAY_ACCOUNT_SCOPES, accountWireId, accountsExportFileName } from "./accounts-shared";
import "./accounts.css";

export interface AccountExportDrawerProps {
  onClose: () => void;
  /** 当前账号页聚合账号（抽屉内只列网关三平台账号；外部账本不参与该备份格式）。 */
  accounts: readonly V4Account[];
}

export function AccountExportDrawer({ onClose, accounts }: AccountExportDrawerProps) {
  const candidates = useMemo(() => accounts.filter((a) => !a.external), [accounts]);
  const scopeOptions = useMemo<Scope[]>(() => {
    const fromAccounts = GATEWAY_ACCOUNT_SCOPES.filter((s) => candidates.some((a) => a.scope === s));
    return fromAccounts.length > 0 ? fromAccounts : GATEWAY_ACCOUNT_SCOPES;
  }, [candidates]);
  const [scope, setScope] = useState<Scope>(scopeOptions[0] ?? "wb-cn");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [savedPath, setSavedPath] = useState<string | null>(null);
  const [exportedJson, setExportedJson] = useState<string | null>(null);
  const [exportedCount, setExportedCount] = useState(0);
  const [copied, setCopied] = useState(false);

  const scopeAccounts = useMemo(() => candidates.filter((a) => a.scope === scope), [candidates, scope]);

  // 切换作用域后默认全选该作用域账号（原型 v6ExportDrawerHtml 默认全选），并清空上一次导出结果。
  useEffect(() => {
    setSelected(new Set(scopeAccounts.map(accountWireId)));
    setSavedPath(null);
    setExportedJson(null);
    setCopied(false);
    setError("");
  }, [scope, scopeAccounts]);

  // A2-14：accounts 异步到达后，若当前 scope 下没有账号，自动切到首个有账号的 scope。
  useEffect(() => {
    if (scopeAccounts.length > 0) return;
    const firstWithAccounts = scopeOptions.find((s) => candidates.some((a) => a.scope === s));
    if (firstWithAccounts && firstWithAccounts !== scope) setScope(firstWithAccounts);
  }, [scopeAccounts.length, scopeOptions, candidates, scope]);

  function toggleAll() {
    setSelected((prev) => {
      if (scopeAccounts.length > 0 && prev.size === scopeAccounts.length) return new Set();
      return new Set(scopeAccounts.map(accountWireId));
    });
  }

  function toggleOne(id: string) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  async function doExport() {
    if (busy || selected.size === 0) return;
    setBusy(true);
    setError("");
    try {
      const ids = [...selected];
      // demo 即使跑在桌面 webview 也强制走白名单内的 accounts_export（exportAccountsToPath 桌面专属、demo 不可用）。
      if (api.isDemoMode() || api.isWebui()) {
        const res = await api.exportAccounts(ids, scope);
        const json = JSON.stringify(res.accounts, null, 2);
        setExportedJson(json);
        setExportedCount(res.accounts.length);
        setCopied(false);
        toast.success(`已导出 ${res.accounts.length} 个账号（抽屉内生成 JSON，可复制 / 下载）`);
      } else {
        const { save } = await import("@tauri-apps/plugin-dialog");
        const path = await save({
          defaultPath: accountsExportFileName(),
          filters: [{ name: "JSON", extensions: ["json"] }],
        });
        if (typeof path !== "string" || path.trim() === "") return; // 用户取消保存对话框
        const res = await api.exportAccountsToPath(ids, path, scope);
        setSavedPath(res.path);
        toast.success(`已导出 ${ids.length} 个账号到 ${res.path}`);
      }
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setBusy(false);
    }
  }

  async function copyExportedJson() {
    if (!exportedJson) return;
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(exportedJson);
      } else {
        const ta = document.querySelector<HTMLTextAreaElement>('[data-role="account-export-json"]');
        ta?.select();
        document.execCommand("copy");
      }
      setCopied(true);
      toast.success("已复制导出 JSON");
    } catch (e) {
      toast.error(`复制失败：${api.asError(e)}`);
    }
  }

  function downloadExportedJson() {
    if (!exportedJson) return;
    const blob = new Blob([exportedJson], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = accountsExportFileName();
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
    URL.revokeObjectURL(url);
  }

  const allSelected = scopeAccounts.length > 0 && selected.size === scopeAccounts.length;

  return (
    <V4Drawer
      title="导出账号备份"
      wide
      onClose={onClose}
      data-role="account-export-drawer"
      footer={
        exportedJson || savedPath ? (
          <button type="button" className="btn primary" data-act="account-export-done-close" onClick={onClose}>完成</button>
        ) : (
          <>
            <button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button>
            <button
              type="button"
              className="btn primary"
              data-write=""
              data-act="account-export-confirm"
              disabled={busy || selected.size === 0}
              onClick={() => void doExport()}
            >
              {busy ? "导出中…" : `导出${selected.size ? `（${selected.size}）` : ""}`}
            </button>
          </>
        )
      }
    >
      <>
          <div className="notice warn" data-role="account-export-warning">
            导出文件包含登录凭据（refresh token / Cookie），等同于账号密码；请仅保存在可信位置，不要通过聊天或邮件发送。
          </div>

          <div className="acct-drawer-field" style={{ marginTop: 10 }}>
            <label htmlFor="account-export-scope">导出 Agent 范围</label>
            <select id="account-export-scope" value={scope} onChange={(e) => setScope(e.target.value as Scope)}>
              {scopeOptions.map((s) => (
                <option key={s} value={s}>{s}</option>
              ))}
            </select>
          </div>

          <div className="toolbar" style={{ margin: "4px 0 8px" }}>
            <button type="button" className="btn sm ghost" data-act="account-export-select-all" onClick={toggleAll}>
              {allSelected ? "取消全选" : "全选可导出账号"}
            </button>
            <span className="tiny">将导出 {selected.size} / {scopeAccounts.length} 个账号</span>
          </div>

          {scopeAccounts.length === 0 ? (
            <div className="acct-drawer-demo-empty">该作用域没有可导出的网关账号；豆包 / Loomy / 小浣熊为独立账本，不参与此备份格式。</div>
          ) : (
            <div className="acct-drawer-list">
              {scopeAccounts.map((a) => {
                const id = accountWireId(a);
                const checked = selected.has(id);
                return (
                  <label key={a.ref} className="acct-drawer-row" style={{ cursor: "pointer" }}>
                    <input
                      type="checkbox"
                      className="acct-drawer-check"
                      checked={checked}
                      onChange={() => toggleOne(id)}
                      aria-label={`选择导出 ${a.name}`}
                    />
                    <span className="acct-drawer-main">
                      <span className="acct-drawer-name">{a.name}</span>
                      <span className="acct-drawer-sub">{a.scope} · {a.state}{a.note ? ` · ${a.note}` : ""}</span>
                    </span>
                    <span className={`chip ${a.tone}`}>{a.state}</span>
                  </label>
                );
              })}
            </div>
          )}

          {error ? <div className="notice bad" style={{ marginTop: 10 }} data-role="account-export-error">{error}</div> : null}
          {savedPath ? (
            <div className="notice ok" style={{ marginTop: 10 }} data-role="account-export-done">
              已导出到 <span className="mono">{savedPath}</span>
            </div>
          ) : null}
          {exportedJson ? (
            <div className="acct-drawer-export-result" data-role="account-export-result" style={{ marginTop: 10 }}>
              <div className="notice ok">
                已导出 {exportedCount} 个账号（含 access_token / refresh_token 等凭据），可复制 JSON 或下载备份文件。
              </div>
              <textarea
                readOnly
                data-role="account-export-json"
                value={exportedJson}
                spellCheck={false}
                style={{ width: "100%", minHeight: 170, boxSizing: "border-box", marginTop: 8, fontFamily: "ui-monospace, Menlo, Consolas, monospace", fontSize: 11.5 }}
              />
              <div className="toolbar" style={{ margin: "8px 0 0" }}>
                <button type="button" className="btn sm" data-act="account-export-copy" onClick={() => void copyExportedJson()}>
                  {copied ? "已复制" : "复制 JSON"}
                </button>
                <button type="button" className="btn sm" data-act="account-export-download" onClick={downloadExportedJson}>
                  下载 .json 文件
                </button>
              </div>
            </div>
          ) : null}
      </>
    </V4Drawer>
  );
}
