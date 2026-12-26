// 账号页「回收站」抽屉（S6）：接真实 API accountTrashList / accountRestore / accountPurge / accountTrashClear。
// 原型依据：v13 html 第 7617–7644 行 v6RecycleDrawerHtml（保留 30 天自动清理、恢复 / 永久删除 / 清空）。
// 回收站按 scope 隔离（wb-cn 与 trae-global 互不可见），这里聚合读取账号型 Agent 的全部作用域，
// 每条记录携带 originScope 供恢复 / 删除 / 清空回传；单作用域失败用 allSettled 容错。
// demo 模式由 screenshot-demo 内存态承接（仅 wb-cn 有种子数据，其余作用域返回空列表），
// 真实 / demo 走同一条 API 代码路径。

import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { TrashEntry } from "@/lib/types";
import type { Scope } from "@/lib/scope";
import { V4Drawer } from "../../ui";
import { ALL_ACCOUNT_SCOPES, formatTrashTime } from "./accounts-shared";
import "./accounts.css";

type RecycleEntry = TrashEntry & { originScope: string };

export interface AccountRecycleDrawerProps {
  onClose: () => void;
  /** 恢复 / 清空后回调（页面刷新账号列表）。 */
  onChanged?: () => void;
  scopes?: readonly string[];
}

export function AccountRecycleDrawer({ onClose, onChanged, scopes = ALL_ACCOUNT_SCOPES }: AccountRecycleDrawerProps) {
  const [entries, setEntries] = useState<RecycleEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState("");
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [confirmPurge, setConfirmPurge] = useState<string | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  // A2-09：加载 / 清空的部分失败作用域显式列出，避免静默吞掉。
  const [loadFailedScopes, setLoadFailedScopes] = useState<string[]>([]);
  const [clearFailedScopes, setClearFailedScopes] = useState<string[]>([]);

  const load = useCallback(async () => {
    setLoading(true);
    setLoadError("");
    const results = await Promise.allSettled(scopes.map((s) => api.accountTrashList(s as Scope)));
    const collected: RecycleEntry[] = [];
    let fulfilled = 0;
    const failedScopes: string[] = [];
    results.forEach((result, index) => {
      if (result.status === "fulfilled") {
        fulfilled += 1;
        const scope = result.value.scope || scopes[index];
        for (const entry of result.value.entries ?? []) {
          collected.push({ ...entry, originScope: entry.originScope || scope });
        }
      } else {
        // 单个作用域不支持 / 读取失败：allSettled 容错，不拖垮其它作用域，但要可见。
        failedScopes.push(String(scopes[index]));
      }
    });
    collected.sort((a, b) => b.deletedAt - a.deletedAt);
    setEntries(collected);
    setLoadFailedScopes(failedScopes);
    // 仅当所有作用域都失败时才显著报错；部分失败在抽屉内列出失败作用域。
    if (fulfilled === 0) {
      setLoadError("回收站读取失败：所有账号作用域均不可用（部分 Agent 可能不支持回收站）。");
    } else {
      setLoadError("");
    }
    setLoading(false);
  }, [scopes]);

  useEffect(() => {
    void load();
  }, [load]);

  async function restoreEntry(entry: RecycleEntry) {
    const key = `${entry.originScope}:${entry.key}`;
    setBusyKey(key);
    try {
      await api.accountRestore(entry.originScope as Scope, entry.key);
      toast.success(`已恢复：${entry.name || entry.key}`);
      await load();
      onChanged?.();
    } catch (e) {
      toast.error(`恢复失败：${api.asError(e)}`);
    } finally {
      setBusyKey(null);
    }
  }

  async function purgeSelectedEntry(entry: RecycleEntry) {
    const key = `${entry.originScope}:${entry.key}`;
    setBusyKey(`purge:${key}`);
    try {
      await api.accountPurge(entry.originScope as Scope, entry.key);
      toast.success("已永久删除");
      setConfirmPurge(null);
      await load();
      onChanged?.();
    } catch (e) {
      toast.error(`永久删除失败：${api.asError(e)}`);
    } finally {
      setBusyKey(null);
    }
  }

  async function clearAll() {
    setBusyKey("clear");
    setClearFailedScopes([]);
    try {
      const byScope = new Map<string, number>();
      for (const entry of entries) {
        byScope.set(entry.originScope, (byScope.get(entry.originScope) ?? 0) + 1);
      }
      const scopeEntries = [...byScope.entries()];
      const results = await Promise.allSettled(
        scopeEntries.map(async ([scope]) => api.accountTrashClear(scope as Scope)),
      );
      let removed = 0;
      const failedScopes: string[] = [];
      results.forEach((result, index) => {
        if (result.status === "fulfilled") {
          removed += result.value.removed ?? 0;
        } else {
          failedScopes.push(scopeEntries[index][0]);
        }
      });
      if (failedScopes.length === 0) {
        toast.success(`已清空回收站（${removed} 项）`);
        setConfirmClear(false);
        await load();
        onChanged?.();
      } else if (removed > 0) {
        // 部分作用域清空成功：warning 带失败数，抽屉内列出未清空作用域。
        toast.warning(
          `清空完成：已删除 ${removed} 项；${failedScopes.length} 个作用域清空失败：${failedScopes.join("、")}`,
        );
        setClearFailedScopes(failedScopes);
        setConfirmClear(false);
        await load();
        onChanged?.();
      } else {
        // 全部作用域失败：报错态并保留确认抽屉以便重试。
        toast.error(`清空失败：${failedScopes.length} 个作用域均未清空（${failedScopes.join("、")}）`);
        setClearFailedScopes(failedScopes);
      }
    } catch (e) {
      toast.error(`清空失败：${api.asError(e)}`);
    } finally {
      setBusyKey(null);
    }
  }

  const purgeTarget = confirmPurge ? entries.find((e) => `${e.originScope}:${e.key}` === confirmPurge) ?? null : null;

  return (
    <V4Drawer
      title="回收站"
      wide
      onClose={onClose}
      data-role="account-recycle-drawer"
      footer={
        <>
          <button type="button" className="btn" data-act="close-drawer" onClick={onClose}>关闭</button>
          <button
            type="button"
            className="btn danger"
            data-write=""
            data-act="recycle-clear"
            disabled={loading || entries.length === 0 || busyKey !== null}
            onClick={() => {
              setClearFailedScopes([]);
              setConfirmClear(true);
            }}
          >
            清空回收站
          </button>
        </>
      }
    >
      <div className="notice">
        删除的账号会先移到这里，保留 30 天后自动清理（仅本地记录，不上传）。所有账号型 Agent（WorkBuddy / Trae / Qoder / 豆包 / Loomy / 小浣熊）的账号统一在此查看；恢复后回到原 Agent / 作用域。
      </div>

      {loading ? (
        <div className="tiny" style={{ padding: "22px 4px", textAlign: "center" }}>正在读取回收站…</div>
      ) : (
        <>
          {loadError ? <div className="notice warn" style={{ marginTop: 10 }}>{loadError}</div> : null}
          {loadFailedScopes.length > 0 && loadError === "" ? (
            <div className="notice warn" data-role="recycle-load-partial" style={{ marginTop: 10 }}>
              部分作用域回收站读取失败：{loadFailedScopes.join("、")}（其它作用域已正常加载）。
            </div>
          ) : null}
          {clearFailedScopes.length > 0 ? (
            <div className="notice bad" data-role="recycle-clear-failed" style={{ marginTop: 10 }}>
              以下作用域清空失败：{clearFailedScopes.join("、")}；可重试清空或稍后再试。
            </div>
          ) : null}

          {entries.length > 0 ? (
            <div className="acct-drawer-list" style={{ marginTop: 10 }}>
              {entries.map((entry) => {
                const rowKey = `${entry.originScope}:${entry.key}`;
                const restoring = busyKey === rowKey;
                return (
                  <div className="acct-drawer-row" key={rowKey} data-recycle-id={entry.key}>
                    <div className="acct-drawer-main">
                      <div className="acct-drawer-name">
                        {entry.name || "未命名账号"}
                        <span className="chip outline" style={{ marginLeft: 8 }}>{entry.originScope}</span>
                      </div>
                      <div className="acct-drawer-sub">
                        删除于 {formatTrashTime(entry.deletedAt)} · 到期 {formatTrashTime(entry.expiresAt)}
                      </div>
                    </div>
                    <div className="acct-drawer-actions">
                      <button
                        type="button"
                        className="btn sm"
                        data-write=""
                        data-act={`recycle-restore|${entry.key}`}
                        disabled={busyKey !== null}
                        onClick={() => void restoreEntry(entry)}
                      >
                        {restoring ? "恢复中…" : "恢复"}
                      </button>
                      <button
                        type="button"
                        className="btn sm ghost"
                        data-write=""
                        data-act={`recycle-purge|${entry.key}`}
                        disabled={busyKey !== null}
                        onClick={() => setConfirmPurge(rowKey)}
                      >
                        永久删除
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          ) : (
            <div className="acct-drawer-demo-empty" style={{ marginTop: 10 }}>
              <b>回收站是空的</b>
              <div style={{ marginTop: 4 }}>被删除的账号会出现在这里，30 天内可以恢复。</div>
            </div>
          )}

          {purgeTarget ? (
            <div className="acct-drawer-confirm" data-role="recycle-confirm">
              <p className="v7-confirm-lead">永久删除后无法恢复。确认永久删除这个账号？</p>
              <div className="v7-confirm-impact">
                <h4>影响清单</h4>
                <ul>
                  <li>只删除这一条回收站记录，<b>不影响</b>其它条目</li>
                  <li>删除后无法恢复，相关凭据与配置一并清除</li>
                </ul>
              </div>
              <div className="toolbar">
                <button type="button" className="btn sm" data-act="recycle-confirm-cancel" onClick={() => setConfirmPurge(null)}>取消</button>
                <button
                  type="button"
                  className="btn sm danger"
                  data-write=""
                  data-act="recycle-purge-confirm"
                  disabled={busyKey !== null}
                  onClick={() => void purgeSelectedEntry(purgeTarget)}
                >
                  {busyKey?.startsWith("purge:") ? "删除中…" : "确认永久删除"}
                </button>
              </div>
            </div>
          ) : null}

          {confirmClear ? (
            <div className="acct-drawer-confirm" data-role="recycle-confirm">
              <p className="v7-confirm-lead">清空回收站后无法恢复。将永久删除全部 {entries.length} 项。</p>
              <div className="v7-confirm-impact">
                <h4>影响清单</h4>
                <ul>
                  <li>共 <b>{entries.length}</b> 项：账号型 Agent 的账号统一清空</li>
                  <li>清空后无法恢复</li>
                </ul>
              </div>
              <div className="toolbar">
                <button type="button" className="btn sm" data-act="recycle-confirm-cancel" onClick={() => setConfirmClear(false)}>取消</button>
                <button
                  type="button"
                  className="btn sm danger"
                  data-write=""
                  data-act="recycle-clear-confirm"
                  disabled={busyKey !== null}
                  onClick={() => void clearAll()}
                >
                  {busyKey === "clear" ? "清空中…" : "确认清空"}
                </button>
              </div>
            </div>
          ) : null}
        </>
      )}
    </V4Drawer>
  );
}
