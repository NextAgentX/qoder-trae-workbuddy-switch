/**
 * 三.7：v4 策略 JSON 的**客户端**加密导出 / 导入（WebCrypto AES-GCM + PBKDF2）。
 *
 * 与 `EncryptedBackupCard` 的区别（不重复加密）：
 * - EncryptedBackupCard 走后端 `export_encrypted_backup`（服务端 PBKDF2+AES-GCM，加密账号/配置/网关分区）；
 * - 本卡只对本机 `v4_policies` 策略 JSON 做离线客户端加密信封（e2ee.ts），口令不落盘、不经过后端。
 * 导入时先校验信封与 GCM 认证（篡改/错口令即失败），解密后再校验 v4 策略结构，最后走 useV4Policies 段级保存。
 */
import { useRef, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import type { V4Policies } from "@/lib/api/policies";
import { useV4Policies } from "./useV4Policies";
import { decryptWithPassphrase, encryptJson, isEncryptedEnvelope } from "./e2ee";

const EXPORT_FILE_NAME = "v4-policies.enc.json";

interface CryptoResult {
  tone: "ok" | "bad";
  text: string;
}

export function PolicyClientCryptoCard() {
  const { policies, saving, save } = useV4Policies();
  const [expPwd, setExpPwd] = useState("");
  const [expConfirm, setExpConfirm] = useState("");
  const [expBusy, setExpBusy] = useState(false);
  const [impPwd, setImpPwd] = useState("");
  const [impBusy, setImpBusy] = useState(false);
  const [fileName, setFileName] = useState("");
  const [fileText, setFileText] = useState("");
  const [result, setResult] = useState<CryptoResult | null>(null);
  const fileRef = useRef<HTMLInputElement>(null);

  async function doExport() {
    if (!policies) {
      toast.error("策略尚未加载完成，无法导出");
      return;
    }
    if (expPwd.length < 8) {
      toast.error("导出口令至少 8 位");
      return;
    }
    if (expPwd !== expConfirm) {
      toast.error("两次输入的口令不一致");
      return;
    }
    setExpBusy(true);
    try {
      const envelope = await encryptJson(policies, expPwd);
      const blob = new Blob([JSON.stringify(envelope, null, 2)], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = EXPORT_FILE_NAME;
      document.body.appendChild(anchor);
      anchor.click();
      anchor.remove();
      URL.revokeObjectURL(url);
      setExpPwd("");
      setExpConfirm("");
      setResult({ tone: "ok", text: `已在本机用 AES-GCM 加密导出 ${EXPORT_FILE_NAME}（口令不落盘）。` });
      toast.success("策略已客户端加密导出");
    } catch (e) {
      const msg = asError(e);
      setResult({ tone: "bad", text: `加密导出失败：${msg}` });
      toast.error(`加密导出失败：${msg}`);
    } finally {
      setExpBusy(false);
    }
  }

  function onPickFile(event: React.ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      setFileText(String(reader.result ?? ""));
      setFileName(file.name);
      setResult(null);
    };
    reader.readAsText(file);
  }

  async function doImport() {
    if (!fileText) {
      toast.error("请先选择加密策略文件");
      return;
    }
    if (!impPwd) {
      toast.error("请输入解密口令");
      return;
    }
    setImpBusy(true);
    try {
      let parsed: unknown;
      try {
        parsed = JSON.parse(fileText);
      } catch {
        throw new Error("文件不是合法 JSON");
      }
      if (!isEncryptedEnvelope(parsed)) {
        throw new Error("文件不是本工具导出的加密信封（缺少 v/alg/kdf/iv/ct 字段）");
      }
      const plain = await decryptWithPassphrase(parsed, impPwd);
      if (!plain || typeof plain !== "object" || !("schemaVersion" in plain) || !("routing" in plain)) {
        throw new Error("解密内容不是 v4 策略结构（缺少 schemaVersion/routing），已拒绝写入");
      }
      const ok = await save(plain as V4Policies, "已解密并恢复 v4 策略（客户端 AES-GCM）");
      if (ok) {
        setResult({ tone: "ok", text: `已解密 ${fileName || EXPORT_FILE_NAME} 并恢复 v4 策略。` });
        setImpPwd("");
        setFileText("");
        setFileName("");
        if (fileRef.current) fileRef.current.value = "";
        toast.success("加密策略已解密恢复");
      }
    } catch (e) {
      const msg = asError(e);
      setResult({ tone: "bad", text: `解密导入失败：${msg}` });
      toast.error(`解密导入失败：${msg}`);
    } finally {
      setImpBusy(false);
    }
  }

  return (
    <section className="card" data-role="trust-policy-crypto">
      <div className="card-head">
        <h3>本机策略加密导出 / 导入</h3>
        <span className="card-sub">客户端 AES-GCM 256 · PBKDF2-SHA256 · 口令不落盘</span>
        <span className="grow" />
        <span className={`chip ${result?.tone === "ok" ? "ok" : result?.tone === "bad" ? "bad" : ""}`}>
          {result ? (result.tone === "ok" ? "已完成" : "失败") : "本地离线"}
        </span>
      </div>

      <div className="notice" style={{ marginBottom: 10 }}>
        对 <span className="code-inline">v4_policies.json</span> 策略 JSON 做<b>本机离线</b>加密导出；加密 / 解密均在浏览器内完成，口令不经过后端、不写入磁盘。
        它<b>不做跨设备网络同步</b>，也不替代上方「加密备份」（后者由后端加密账号 / 配置 / 网关分区）。
      </div>

      <div className="v4-form-grid">
        <label className="field">
          <span>导出口令（≥ 8 位）</span>
          <input
            type="password"
            autoComplete="new-password"
            value={expPwd}
            onChange={(e) => setExpPwd(e.target.value)}
            data-role="policy-crypto-export-pwd"
            placeholder="用于本地 AES-GCM 派生密钥"
          />
        </label>
        <label className="field">
          <span>确认导出口令</span>
          <input
            type="password"
            autoComplete="new-password"
            value={expConfirm}
            onChange={(e) => setExpConfirm(e.target.value)}
            data-role="policy-crypto-export-confirm"
            placeholder="再次输入以确认"
          />
        </label>
      </div>
      <div className="plugin-foot" style={{ marginTop: 8 }}>
        <span className="tiny">导出为自描述信封（v1 / AES-GCM / PBKDF2），可在另一台机器的本卡片导入。</span>
        <span className="grow" />
        <button
          type="button"
          className="btn sm primary"
          data-write=""
          disabled={expBusy || saving || !policies}
          onClick={() => void doExport()}
          data-role="policy-crypto-export-btn"
        >
          {expBusy ? "加密中…" : "加密导出策略"}
        </button>
      </div>

      <hr style={{ border: 0, borderTop: "1px solid var(--line, rgba(148,163,184,.16))", margin: "14px 0" }} />

      <div className="kv">
        <span className="k">导入加密策略</span>
        <span className="v tiny">
          {fileName ? <span className="mono">{fileName} · {fileText.length} 字符</span> : "选择 .enc.json 加密信封文件，输入口令解密后恢复"}
        </span>
      </div>
      <input
        ref={fileRef}
        type="file"
        accept=".json,.enc,application/json"
        style={{ display: "none" }}
        onChange={onPickFile}
        data-role="policy-crypto-import-file"
      />
      <div className="v4-form-grid" style={{ marginTop: 8 }}>
        <label className="field">
          <span>解密口令</span>
          <input
            type="password"
            autoComplete="off"
            value={impPwd}
            onChange={(e) => setImpPwd(e.target.value)}
            data-role="policy-crypto-import-pwd"
            placeholder="导出时设置的口令"
          />
        </label>
      </div>
      <div className="plugin-foot" style={{ marginTop: 8 }}>
        <button type="button" className="btn sm" onClick={() => fileRef.current?.click()}>选择加密文件…</button>
        <span className="grow" />
        <button
          type="button"
          className="btn sm"
          data-write=""
          disabled={impBusy || !fileText || !impPwd}
          onClick={() => void doImport()}
          data-role="policy-crypto-import-btn"
        >
          {impBusy ? "解密中…" : "解密并恢复"}
        </button>
      </div>

      {result ? (
        <div className={`notice ${result.tone === "bad" ? "bad" : "ok"}`} data-role="policy-crypto-result" style={{ marginTop: 10 }}>
          {result.text}
        </div>
      ) : null}
    </section>
  );
}
