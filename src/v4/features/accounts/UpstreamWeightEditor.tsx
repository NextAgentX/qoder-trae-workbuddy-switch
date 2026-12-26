// 上游账本账号独立权重编辑器（账号页卡片 / 表格共用）。
//
// 权重 1..=100；输入框留空即清除（恢复默认权重）。保存走账本 core 写接口，
// 成功后由页面回调重载账号数据；失败 toast 展示后端错误。

import { useEffect, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api";
import { updateUpstreamAccountWeight } from "@/lib/api/upstream-accounts";
import type { V4Account } from "../../useAccountsData";

interface UpstreamWeightEditorProps {
  account: V4Account;
  /** 保存成功后的刷新回调（页面重取上游账本列表）。 */
  onSaved: () => void | Promise<void>;
  /** 只读模式下禁用编辑。 */
  readonly?: boolean;
}

export function UpstreamWeightEditor({ account, onSaved, readonly }: UpstreamWeightEditorProps) {
  const [text, setText] = useState(() =>
    account.upstreamWeight == null ? "" : String(account.upstreamWeight),
  );
  const [busy, setBusy] = useState(false);

  // 列表重载后（权重被后端刷新）同步本地输入；未编辑时保持与后端一致。
  useEffect(() => {
    setText(account.upstreamWeight == null ? "" : String(account.upstreamWeight));
  }, [account.upstreamWeight]);

  async function saveWeight() {
    if (!account.upstreamId || busy) return;
    const raw = text.trim();
    let weight: number | null;
    if (raw === "") {
      weight = null;
    } else {
      const parsed = Number(raw);
      if (!Number.isInteger(parsed) || parsed < 1 || parsed > 100) {
        toast.error("权重需为 1–100 的整数；留空则清除并恢复默认权重");
        return;
      }
      weight = parsed;
    }
    setBusy(true);
    try {
      await updateUpstreamAccountWeight(account.upstreamId, weight);
      toast.success(weight == null ? `已清除 ${account.name} 的权重` : `已设置 ${account.name} 权重为 ${weight}`);
      await onSaved();
    } catch (e) {
      toast.error(`权重保存失败：${asError(e)}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <span
      className="tiny"
      data-role="upstream-weight-editor"
      style={{ display: "inline-flex", alignItems: "center", gap: 4, whiteSpace: "nowrap" }}
    >
      <label className="tiny" title="路由权重 1–100；留空清除恢复默认">权重</label>
      <input
        type="text"
        inputMode="numeric"
        value={text}
        disabled={busy || readonly}
        aria-label={`${account.name} 路由权重`}
        data-role="upstream-weight-input"
        placeholder="默认"
        style={{ width: 58, height: 28, padding: "0 6px", borderRadius: 8 }}
        onChange={(event) => setText(event.target.value)}
      />
      <button
        type="button"
        className="btn sm ghost"
        data-write=""
        data-role="upstream-weight-save"
        data-act={`upstream-weight-save|${account.ref}`}
        disabled={busy || readonly}
        aria-busy={busy || undefined}
        onClick={() => void saveWeight()}
      >
        {busy ? "保存中…" : "保存"}
      </button>
    </span>
  );
}
