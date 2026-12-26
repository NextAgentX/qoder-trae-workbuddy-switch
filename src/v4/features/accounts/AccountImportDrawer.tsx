// 账号页「导入账号」抽屉（S6）：接真实 API previewImportAccounts / importAccounts。
// 原型依据：v13 html 第 7600–7611 行 v6ImportDrawerHtml（粘贴 JSON → 校验预览 → 确认导入）。
// 真实 / demo 走同一条 API 代码路径（demo 由 screenshot-demo 内存态承接，导入后 accounts_list 随之变化）；
// 解析失败显式报错，不假装成功；导入完成后抽屉保留结果摘要并刷新账号列表。

import { useEffect, useRef, useState, type ChangeEvent } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { ImportPreviewAccount } from "@/lib/types";
import type { Scope } from "@/lib/scope";
import { V4Drawer } from "../../ui";
import { GATEWAY_ACCOUNT_SCOPES } from "./accounts-shared";
import "./accounts.css";

export interface AccountImportDrawerProps {
  onClose: () => void;
  /** 导入成功后回调（页面刷新账号列表）。 */
  onChanged?: () => void;
  defaultScope?: Scope;
}

export function AccountImportDrawer({ onClose, onChanged, defaultScope = "wb-cn" }: AccountImportDrawerProps) {
  const [scope, setScope] = useState<Scope>(defaultScope);
  const [text, setText] = useState("");
  const [preview, setPreview] = useState<ImportPreviewAccount[]>([]);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [parsing, setParsing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  // A2-10：校验请求序号守卫，过期响应（连续粘贴 / 切作用域 / 换文件）一律丢弃。
  const validateSeq = useRef(0);

  useEffect(() => {
    setScope(defaultScope);
  }, [defaultScope]);

  function resetPreview() {
    // 使在途校验响应过期，避免切作用域 / 改文本后旧预览回写。
    validateSeq.current += 1;
    setPreview([]);
    setSelected(new Set());
    setDone(null);
    setError("");
  }

  async function validate(nextText?: string) {
    const content = (nextText ?? text).trim();
    if (!content) {
      setError("请先粘贴导出的 JSON，或选择备份文件。");
      return;
    }
    const seq = ++validateSeq.current;
    setParsing(true);
    setError("");
    setDone(null);
    try {
      const res = await api.previewImportAccounts(content, scope);
      if (seq !== validateSeq.current) return; // 过期响应丢弃
      setPreview(res.accounts ?? []);
      setSelected(new Set((res.accounts ?? []).map((item) => item.index)));
      if ((res.accounts ?? []).length === 0) {
        setError("未在文件中解析到可导入的账号条目。");
      }
    } catch (e) {
      if (seq !== validateSeq.current) return;
      setPreview([]);
      setSelected(new Set());
      setError(api.asError(e));
    } finally {
      if (seq === validateSeq.current) setParsing(false);
    }
  }

  function onPickFile(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      const content = String(reader.result ?? "");
      setText(content);
      void validate(content);
    };
    reader.onerror = () => setError("读取文件失败，请改用粘贴 JSON。");
    reader.readAsText(file);
  }

  function toggleAll() {
    setSelected((prev) => {
      if (preview.length > 0 && prev.size === preview.length) return new Set();
      return new Set(preview.map((item) => item.index));
    });
  }

  function toggleOne(index: number) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(index)) next.delete(index);
      else next.add(index);
      return next;
    });
  }

  async function doImport() {
    if (busy || parsing || !text.trim() || selected.size === 0) return;
    setBusy(true);
    setError("");
    try {
      const result = await api.importAccounts(text, [...selected], scope);
      const summary = `导入完成：新增 ${result.imported} · 跳过 ${result.skipped} · 覆盖 ${result.overwritten}`;
      setDone(summary);
      toast.success(summary);
      // 保留抽屉展示 imported / skipped / overwritten 结果；列表刷新由 onChanged 触发，用户点「完成」再关闭。
      onChanged?.();
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setBusy(false);
    }
  }

  const allSelected = preview.length > 0 && selected.size === preview.length;

  return (
    <V4Drawer
      title="导入账号"
      wide
      onClose={onClose}
      data-role="account-import-drawer"
      footer={
        done ? (
          <button type="button" className="btn primary" data-act="account-import-done-close" onClick={onClose}>完成</button>
        ) : (
          <>
            <button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button>
            <button
              type="button"
              className="btn primary"
              data-write=""
              data-act="account-import-confirm"
              disabled={busy || parsing || selected.size === 0}
              onClick={() => void doImport()}
            >
              {busy ? "导入中…" : `确认导入${selected.size ? `（${selected.size}）` : ""}`}
            </button>
          </>
        )
      }
    >
      <>
          <div className="notice">
            只接受 buddy-switch / accounts JSON：按「Agent + 作用域」写入对应数据分区；与现有账号同名（同作用域）的条目会跳过，不会覆盖。
          </div>

          <div className="acct-drawer-field" style={{ marginTop: 10 }}>
            <label htmlFor="account-import-scope">写入作用域</label>
            <select
              id="account-import-scope"
              value={scope}
              onChange={(e) => {
                setScope(e.target.value as Scope);
                resetPreview();
              }}
            >
              {GATEWAY_ACCOUNT_SCOPES.map((s) => (
                <option key={s} value={s}>{s}</option>
              ))}
            </select>
          </div>

          <div className="acct-drawer-field">
            <label htmlFor="account-import-text">粘贴导出的 JSON（或选择备份文件）</label>
            <textarea
              id="account-import-text"
              spellCheck={false}
              placeholder='{"accounts":[...]}'
              value={text}
              onChange={(e) => {
                setText(e.target.value);
                if (preview.length) resetPreview();
              }}
            />
            <div className="toolbar" style={{ margin: 0 }}>
              <button type="button" className="btn sm ghost" data-act="account-import-pick-file" onClick={() => fileInputRef.current?.click()}>
                选择 JSON 文件…
              </button>
              <button
                type="button"
                className="btn sm"
                data-write=""
                data-act="account-import-validate"
                disabled={parsing || !text.trim()}
                onClick={() => void validate()}
              >
                {parsing ? "校验中…" : "校验并预览"}
              </button>
              <input ref={fileInputRef} type="file" accept=".json,application/json" style={{ display: "none" }} onChange={onPickFile} />
            </div>
          </div>

          {error ? <div className="notice bad" data-role="account-import-error">{error}</div> : null}
          {done ? <div className="notice ok" data-role="account-import-done">{done}</div> : null}

          {preview.length > 0 ? (
            <>
              <div className="toolbar" style={{ margin: "8px 0" }}>
                <button type="button" className="btn sm ghost" data-act="account-import-select-all" onClick={toggleAll}>
                  {allSelected ? "取消全选" : "全选预览条目"}
                </button>
                <span className="tiny">校验结果：可导入 {preview.length} 个 · 已选 {selected.size} 个</span>
              </div>
              <div className="acct-drawer-preview">
                <table className="tbl">
                  <thead>
                    <tr>
                      <th style={{ width: 34 }} />
                      <th>账号</th>
                      <th>邮箱 / UID</th>
                      <th>凭据</th>
                    </tr>
                  </thead>
                  <tbody>
                    {preview.map((item) => (
                      <tr key={item.index}>
                        <td>
                          <input
                            type="checkbox"
                            className="acct-drawer-check"
                            checked={selected.has(item.index)}
                            onChange={() => toggleOne(item.index)}
                            aria-label={`选择导入 ${item.nickname ?? item.email ?? item.index}`}
                          />
                        </td>
                        <td><b>{item.nickname || `条目 ${item.index + 1}`}</b></td>
                        <td className="tiny">{item.email || item.uid || "—"}</td>
                        <td>{item.hasToken ? <span className="chip ok">含凭据</span> : <span className="chip outline">无凭据</span>}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </>
          ) : (
            <div className="tiny" style={{ padding: "6px 2px" }}>还没有校验结果：粘贴 JSON 或选择文件后点「校验并预览」。</div>
          )}
      </>
    </V4Drawer>
  );
}
