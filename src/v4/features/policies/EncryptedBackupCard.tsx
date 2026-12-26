/**
 * 真实模式「加密备份」卡（.buddy-backup）：导出 / 导入预览 / 事务导入 / 迁移冻结解除。
 *
 * 后端契约（src/lib/api/backup.ts）：
 * - export_encrypted_backup(selection, password) → EncryptedBackupArtifact
 * - preview_import_encrypted_backup(fileText, password, policy) → ImportPreview（只读 dry-run）
 * - import_encrypted_backup(fileText, password, policy, selection, onlyScopes) → ImportSummary
 * - migration_frozen_status / clear_migration_frozen
 *
 * 勾选态与入参组装复用 `@/lib/backup-selection`（defaultBackupSelection / buildSelectionState /
 * hasAnySelection / selectedPartCount / selectedScopeCount），口令强度复用 assessBackupPassword。
 * 不写任何演示数字：所有展示值都来自以上命令的返回值。
 */
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { CORE_SCOPES } from "@/lib/scope";
import {
  BACKUP_PARTS,
  buildSelectionState,
  defaultBackupSelection,
  hasAnySelection,
  scopeCheckState,
  selectedPartCount,
  selectedScopeCount,
  toggleScopeAll,
  toggleScopePart,
  type BackupPart,
} from "@/lib/backup-selection";
import { assessBackupPassword } from "@/lib/backup-password-strength";
import type { BackupConflictPolicy, EncryptedBackupArtifact, ImportPreview, ImportSummary, MigrationFrozenStatus } from "@/lib/types";

const POLICY_LABEL: Record<BackupConflictPolicy, string> = {
  keepLocal: "保留本机（跳过冲突）",
  overwrite: "覆盖本机",
  keepBoth: "两者都保留",
};

const STRENGTH_LABEL: Record<number, string> = { 0: "弱", 1: "中", 2: "强", 3: "很强" };

const PART_LABEL: Record<BackupPart, string> = {
  accounts: "账号",
  config: "配置",
  gateway: "网关",
};

export function EncryptedBackupCard() {
  const [selection, setSelection] = useState(defaultBackupSelection);
  const [creds, setCreds] = useState(true);
  const [pwd, setPwd] = useState("");
  const [busy, setBusy] = useState(false);
  const [artifact, setArtifact] = useState<EncryptedBackupArtifact | null>(null);
  const [frozen, setFrozen] = useState<MigrationFrozenStatus | null>(null);

  const [fileText, setFileText] = useState("");
  const [fileName, setFileName] = useState("");
  const [impPwd, setImpPwd] = useState("");
  const [policy, setPolicy] = useState<BackupConflictPolicy>("keepLocal");
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [summary, setSummary] = useState<ImportSummary | null>(null);
  const fileRef = useRef<HTMLInputElement>(null);

  async function loadFrozen() {
    try { setFrozen(await api.migrationFrozenStatus()); } catch { /* 读不到冻结态不阻塞卡片 */ }
  }
  useEffect(() => { void loadFrozen(); }, []);

  const strength = assessBackupPassword(pwd);
  const canExport = hasAnySelection(selection) && strength.strong && !busy;

  async function doExport() {
    if (!canExport) return;
    setBusy(true);
    try {
      const art = await api.exportEncryptedBackup(buildSelectionState(selection, creds), pwd);
      setArtifact(art);
      setPwd("");
      toast(`加密备份已导出：${art.fileName}`);
      await loadFrozen();
    } catch (e) {
      toast(`导出失败：${api.asError(e)}`);
    } finally { setBusy(false); }
  }

  function onPickFile(e: React.ChangeEvent<HTMLInputElement>) {
    const f = e.target.files?.[0];
    e.target.value = "";
    if (!f) return;
    const reader = new FileReader();
    reader.onload = () => {
      setFileText(String(reader.result ?? ""));
      setFileName(f.name);
      setPreview(null);
      setSummary(null);
    };
    reader.readAsText(f);
  }

  async function doPreview() {
    if (!fileText || !impPwd || busy) return;
    setBusy(true);
    try {
      setSummary(null);
      setPreview(await api.previewImportEncryptedBackup(fileText, impPwd, policy));
    } catch (e) {
      setPreview(null);
      toast(`预览失败：${api.asError(e)}`);
    } finally { setBusy(false); }
  }

  async function doImport(onlyScopes: readonly string[] = []) {
    if (!fileText || !impPwd || busy) return;
    setBusy(true);
    try {
      const res = await api.importEncryptedBackup(fileText, impPwd, policy, buildSelectionState(selection, creds), onlyScopes);
      setSummary(res);
      setPreview(null);
      toast(res.failed > 0 ? `导入完成，但有 ${res.failed} 个分区失败` : "加密备份已导入");
      await loadFrozen();
    } catch (e) {
      toast(`导入失败：${api.asError(e)}`);
    } finally { setBusy(false); }
  }

  async function doUnfreeze() {
    setBusy(true);
    try {
      setFrozen(await api.clearMigrationFrozen());
      toast("已解除迁移冻结");
    } catch (e) {
      toast(`解除失败：${api.asError(e)}`);
    } finally { setBusy(false); }
  }

  return (
    <section className="card" data-role="trust-encrypted-backup">
      <div className="card-head">
        <h3>加密备份</h3>
        <span className="card-sub">.buddy-backup · PBKDF2 + AES-GCM · export_encrypted_backup</span>
        <span className="grow" />
        <span className={`chip ${artifact ? "ok" : ""}`}>{artifact ? "已导出" : "已就绪"}</span>
      </div>

      {frozen?.frozen ? (
        <div className="notice" data-role="trust-backup-frozen" style={{ marginBottom: 10 }}>
          <b>迁移冻结中</b>
          {frozen.frozenAt ? `（${frozen.frozenAt} 起）` : ""}：本机后台刷新 / 签到已暂停，迁移到新机后请在新机解除，或在此手动解除。
          <button type="button" className="btn sm" disabled={busy} onClick={() => void doUnfreeze()} style={{ marginLeft: 8 }}>解除迁移冻结</button>
        </div>
      ) : null}

      <div className="kv">
        <span className="k">导出范围</span>
        <span className="v" data-role="trust-backup-scope">
          {selectedScopeCount(selection)} 个作用域 · {selectedPartCount(selection)} 个分区（账号 / 配置 / 网关）
          <label className="tiny" style={{ marginLeft: 10, fontWeight: 400 }}>
            <input type="checkbox" checked={creds} onChange={(e) => setCreds(e.target.checked)} /> 含凭据（不含则导入后需重新登录）
          </label>
        </span>
      </div>
      <div
        className="backup-scope-picker"
        data-role="trust-backup-picker"
        style={{ margin: "4px 0 8px 68px", display: "flex", flexDirection: "column", gap: 4 }}
      >
        {CORE_SCOPES.map((scope) => {
          const checkState = scopeCheckState(selection, scope);
          return (
            <div
              key={scope}
              className="backup-scope-row"
              data-role="trust-backup-scope-row"
              data-scope={scope}
              style={{ display: "flex", flexWrap: "wrap", gap: 10, alignItems: "center", padding: "3px 0" }}
            >
              <label className="tiny" style={{ fontWeight: 600, minWidth: 104 }}>
                <input
                  type="checkbox"
                  checked={checkState === "all"}
                  aria-checked={checkState === "mixed" ? "mixed" : checkState === "all"}
                  onChange={() => setSelection((prev) => toggleScopeAll(prev, scope))}
                  data-role="trust-backup-scope-all"
                  data-scope={scope}
                />{" "}
                {scope}
              </label>
              {BACKUP_PARTS.map((part) => (
                <label key={part} className="tiny" style={{ fontWeight: 400 }}>
                  <input
                    type="checkbox"
                    checked={selection[scope][part]}
                    onChange={() => setSelection((prev) => toggleScopePart(prev, scope, part))}
                    data-role="trust-backup-scope-part"
                    data-scope={scope}
                    data-part={part}
                  />{" "}
                  {PART_LABEL[part]}
                </label>
              ))}
            </div>
          );
        })}
      </div>
      <div className="v4-form-grid">
        <label className="field">
          <span>备份口令（≥ 8 位且至少两类字符）</span>
          <input type="password" autoComplete="new-password" value={pwd} onChange={(e) => setPwd(e.target.value)} data-role="trust-backup-export-pwd" />
        </label>
      </div>
      <div className="plugin-foot" style={{ marginTop: 8 }}>
        <span className="tiny" data-role="trust-backup-strength">
          {pwd ? `口令强度：${STRENGTH_LABEL[strength.score]}${strength.strong ? "" : "（未达导出要求）"}` : "口令只用于本次导出加密，不会上传或保存。"}
        </span>
        <span className="grow" />
        <button type="button" className="btn sm" data-write="" disabled={!canExport} onClick={() => void doExport()}>
          {busy ? "处理中…" : "导出加密备份"}
        </button>
      </div>
      {artifact ? (
        <div data-role="trust-backup-artifact" style={{ marginTop: 8 }}>
          <div className="kv"><span className="k">文件名</span><span className="v mono">{artifact.fileName}</span></div>
          <div className="kv"><span className="k">保存路径</span><span className="v mono tiny">{artifact.path}</span></div>
          <div className="kv"><span className="k">状态</span><span className="v">
            <span className={`chip ${artifact.encrypted ? "ok" : "warn"}`}>{artifact.encrypted ? "已加密" : "未加密"}</span>{" "}
            <span className="chip outline">{artifact.includesCredentials ? "含凭据" : "不含凭据"}</span>{" "}
            {artifact.frozenAt ? <span className="chip warn">迁移冻结 {artifact.frozenAt}</span> : null}
          </span></div>
        </div>
      ) : null}

      <hr style={{ border: 0, borderTop: "1px solid var(--line, rgba(148,163,184,.16))", margin: "14px 0" }} />

      <div className="kv">
        <span className="k">导入备份</span>
        <span className="v tiny">{fileName ? <span className="mono">{fileName} · {fileText.length} 字符</span> : "选择 .buddy-backup 文件后输入口令，先只读预览差异再确认导入"}</span>
      </div>
      <input ref={fileRef} type="file" accept=".buddy-backup,application/json,.json" style={{ display: "none" }} onChange={onPickFile} data-role="trust-backup-file" />
      <div className="v4-form-grid">
        <label className="field">
          <span>备份口令</span>
          <input type="password" autoComplete="off" value={impPwd} onChange={(e) => { setImpPwd(e.target.value); setPreview(null); setSummary(null); }} data-role="trust-backup-import-pwd" />
        </label>
        <label className="field">
          <span>冲突策略</span>
          <select value={policy} onChange={(e) => { setPolicy(e.target.value as BackupConflictPolicy); setPreview(null); }}>
            {(Object.keys(POLICY_LABEL) as BackupConflictPolicy[]).map((p) => <option key={p} value={p}>{POLICY_LABEL[p]}</option>)}
          </select>
        </label>
      </div>
      <div className="plugin-foot" style={{ marginTop: 8 }}>
        <button type="button" className="btn sm" onClick={() => fileRef.current?.click()}>选择备份文件…</button>
        <button type="button" className="btn sm" data-write="" disabled={busy || !fileText || !impPwd} onClick={() => void doPreview()}>预览差异</button>
        <span className="grow" />
        <button type="button" className="btn sm" data-write="" disabled={busy || !preview} onClick={() => void doImport()}>确认导入</button>
      </div>

      {preview ? (
        <div data-role="trust-backup-preview" style={{ marginTop: 8 }}>
          <div className="kv"><span className="k">备份信息</span><span className="v tiny">
            formatVersion {preview.formatVersion} · 导出于 {preview.exportedAt} ·{" "}
            <span className={`chip ${preview.includesCredentials ? "ok" : "warn"}`}>{preview.includesCredentials ? "含凭据" : "不含凭据"}</span>{" "}
            {preview.needRelogin > 0 ? <span className="chip warn">{preview.needRelogin} 个账号需重新登录</span> : null}
          </span></div>
          {preview.scopes.length ? (
            <div className="tbl-wrap"><table className="tbl" style={{ minWidth: 620 }}>
              <thead><tr><th>作用域</th><th>新增</th><th>覆盖</th><th>跳过</th><th>冲突</th><th>状态</th></tr></thead>
              <tbody>
                {preview.scopes.map((r) => (
                  <tr key={r.scope}>
                    <td className="mono tiny">{r.scope}</td><td>{r.added}</td><td>{r.overwritten}</td><td>{r.skipped}</td><td>{r.conflicts}</td>
                    <td>{r.rejected ? <span className="chip warn">拒绝：{r.error ?? "未知作用域"}</span> : <span className="chip ok">可导入</span>}</td>
                  </tr>
                ))}
              </tbody>
            </table></div>
          ) : <div className="tiny">预览未返回任何作用域行。</div>}
          {preview.configOverwrites.length ? (
            <div className="tiny" style={{ marginTop: 6 }}>将被覆盖的配置项：{preview.configOverwrites.join("、")}</div>
          ) : null}
        </div>
      ) : null}

      {summary ? (
        <div data-role="trust-backup-summary" style={{ marginTop: 8 }}>
          <div className="kv"><span className="k">导入结果</span><span className="v">
            <span className={`chip ${summary.failed > 0 ? "warn" : "ok"}`}>{summary.failed > 0 ? `${summary.failed} 个分区失败` : "全部成功"}</span>{" "}
            {summary.retryable > 0 ? <span className="chip outline">{summary.retryable} 项可重试</span> : null}
          </span></div>
          <div className="kv"><span className="k">导入前快照</span><span className="v mono tiny">{summary.snapshotPath || "—"}</span></div>
          {summary.perScope.length ? (
            <div className="tbl-wrap"><table className="tbl" style={{ minWidth: 560 }}>
              <thead><tr><th>作用域</th><th>新增</th><th>覆盖</th><th>跳过</th><th>状态</th></tr></thead>
              <tbody>
                {summary.perScope.map((r) => (
                  <tr key={r.scope}>
                    <td className="mono tiny">{r.scope}</td><td>{r.added}</td><td>{r.overwritten}</td><td>{r.skipped}</td>
                    <td>{r.rejected || (r.error ? true : false) ? <span className="chip warn">{r.error ?? "失败"}</span> : <span className="chip ok">完成</span>}</td>
                  </tr>
                ))}
              </tbody>
            </table></div>
          ) : null}
          {summary.retryableScopes && summary.retryableScopes.length ? (
            <div className="plugin-foot" style={{ marginTop: 8 }}>
              <button type="button" className="btn sm" data-write="" disabled={busy} onClick={() => void doImport(summary.retryableScopes ?? [])}>只重试失败项（{summary.retryableScopes.join("、")}）</button>
            </div>
          ) : null}
        </div>
      ) : null}

      <div className="tiny" style={{ marginTop: 8 }}>
        明文备份文件与口令都不离开本机；导出后本机进入迁移冻结，导入前后端会强制生成快照（可从「自动备份记录」恢复）。
      </div>
    </section>
  );
}