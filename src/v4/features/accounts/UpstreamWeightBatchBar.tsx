// 上游账号权重批量操作栏：多选当前可见上游账号 → 批量设置 / 清除权重。
//
// 选择集合由页面持有；本栏只负责输入校验、触发页面回调与展示计数。
// 只读模式下禁用全部批量操作；批量结果（成功 / 失败）由页面在 `onApply` 内 toast。

import { useState } from "react";
import { toast } from "sonner";

import type { V4Account } from "../../useAccountsData";
import { parseBatchWeight } from "./upstream-weight-batch";

interface UpstreamWeightBatchBarProps {
  /** 当前筛选 / 当前页可见的上游账号。 */
  visibleUpstream: V4Account[];
  /** 当前选中的上游账号键（`upstreamId`）。 */
  selectedIds: ReadonlySet<string>;
  /** 只读模式：禁用批量操作。 */
  readonly: boolean;
  onSelectAllVisible: () => void;
  onClearSelection: () => void;
  /** 批量应用权重（null = 清除恢复默认）；页面内一次调用原子批量接口。 */
  onApply: (weight: number | null) => Promise<void>;
}

export function UpstreamWeightBatchBar({
  visibleUpstream,
  selectedIds,
  readonly,
  onSelectAllVisible,
  onClearSelection,
  onApply,
}: UpstreamWeightBatchBarProps) {
  const [weightText, setWeightText] = useState("");
  const [busy, setBusy] = useState(false);

  async function runApply(weight: number | null) {
    if (readonly || busy) return;
    setBusy(true);
    try {
      await onApply(weight);
    } finally {
      setBusy(false);
    }
  }

  function applySet() {
    const { weight, error } = parseBatchWeight(weightText);
    if (error) {
      toast.error(error);
      return;
    }
    void runApply(weight);
  }

  const selectedCount = selectedIds.size;
  const allSelected = visibleUpstream.length > 0 && visibleUpstream.every((a) => selectedIds.has(a.upstreamId ?? a.ref));

  return (
    <section className="card" data-role="upstream-weight-batch-bar" style={{ marginBottom: 12 }}>
      <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
        <span className="tiny">
          已选 {selectedCount} / {visibleUpstream.length} 个上游账号
        </span>
        <button
          type="button"
          className="btn sm ghost"
          data-act="batch-weight-select-all"
          disabled={readonly || visibleUpstream.length === 0 || allSelected}
          onClick={onSelectAllVisible}
        >
          全选当前可见
        </button>
        <button
          type="button"
          className="btn sm ghost"
          data-act="batch-weight-clear-selection"
          disabled={readonly || selectedCount === 0}
          onClick={onClearSelection}
        >
          清空选择
        </button>
        <label className="tiny" style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
          权重
          <input
            type="text"
            inputMode="numeric"
            data-role="batch-weight-input"
            placeholder="1–100，留空清除"
            disabled={readonly || busy}
            value={weightText}
            onChange={(event) => setWeightText(event.target.value)}
            style={{ width: 96, height: 28, padding: "0 6px", borderRadius: 8 }}
          />
        </label>
        <button
          type="button"
          className="btn sm primary"
          data-write=""
          data-role="batch-weight-apply"
          data-act="batch-weight-apply"
          disabled={readonly || busy || selectedCount === 0}
          onClick={applySet}
        >
          {busy ? "保存中…" : "批量设置"}
        </button>
        <button
          type="button"
          className="btn sm ghost"
          data-write=""
          data-role="batch-weight-clear"
          data-act="batch-weight-clear"
          disabled={readonly || busy || selectedCount === 0}
          onClick={() => void runApply(null)}
        >
          批量清除
        </button>
      </div>
    </section>
  );
}
