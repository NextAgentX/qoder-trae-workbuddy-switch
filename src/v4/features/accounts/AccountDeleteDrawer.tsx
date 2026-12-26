// 账号页「删除 / 批量删除」确认抽屉（S6）：接真实删除 API。
// 原型依据：v13 html 第 7645–7670 行 v6DeleteConfirmHtml / v6BatchDeleteHtml
// （移入回收站 · 保留 30 天可恢复；影响清单：当前账号自动切下一个、非永久删除）。
// 平台分支与 AccountsPage.setCurrent 同口径：
//   WorkBuddy → account_delete（scope=wb-cn/wb-global，后端进回收站）
//   Trae      → trae_delete_account（variant 由 scope 推导）
//   Qoder     → qoder_delete_account（scope + uid）
// 外部账本（豆包 / Loomy / 小浣熊）为只读聚合，无删除命令，页面不开放入口。
// demo 模式由 screenshot-demo 内存态承接 wb-cn 的 account_delete 完整数据流；
// Trae / Qoder 删除命令不在 demo 白名单，抽屉诚实提示 / 禁用，绝不假装成功。

import { useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { Scope } from "@/lib/scope";
import { traeVariantOf } from "@/pages/aggregate-accounts-page-helpers";
import { V4Drawer } from "../../ui";
import { scopeLabelOf } from "../../store";
import type { V4Account } from "../../useAccountsData";
import { accountWireId } from "./accounts-shared";
import "./accounts.css";

export interface AccountDeleteDrawerProps {
  /** 单个或多个账号（批量）；外部账本账号不应传入。 */
  accounts: V4Account[];
  onClose: () => void;
  /** 删除成功后回调（页面刷新账号列表）。 */
  onDeleted?: () => void;
}

async function deleteAccountViaApi(account: V4Account): Promise<void> {
  const id = accountWireId(account);
  if (account.platform === "workbuddy") {
    await api.deleteAccount(id, account.scope.endsWith("global") ? "global" : "cn");
  } else if (account.platform === "trae") {
    const variant = traeVariantOf(account.scope as never);
    await api.traeDeleteAccount(id, false, variant);
  } else if (account.platform === "qoder") {
    await api.qoderDeleteAccount(account.scope as Scope, id);
  } else {
    throw new Error("外部账本账号为只读聚合，不支持在本页删除");
  }
}

export function AccountDeleteDrawer({ accounts, onClose, onDeleted }: AccountDeleteDrawerProps) {
  const demo = api.isDemoMode();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const single = accounts.length === 1 ? accounts[0] : null;
  // 演示内存态只模拟 WorkBuddy（wb-cn）；整批都是 Trae / Qoder 时直接禁用确认，避免必败请求。
  const demoUnsupported = demo && accounts.length > 0 && accounts.every((a) => a.platform !== "workbuddy");
  const demoHasUnsupported = demo && accounts.some((a) => a.platform !== "workbuddy");

  async function confirmDelete() {
    if (busy || accounts.length === 0 || demoUnsupported) return;
    setBusy(true);
    setError("");
    const failures: string[] = [];
    let okCount = 0;
    for (const account of accounts) {
      try {
        await deleteAccountViaApi(account);
        okCount += 1;
      } catch (e) {
        failures.push(`${account.name}：${api.asError(e)}`);
      }
    }
    setBusy(false);
    if (okCount > 0) {
      toast.success(`已将 ${okCount} 个账号移入回收站（保留 30 天，可恢复）`);
      onDeleted?.();
    }
    if (failures.length > 0) {
      // 部分 / 全部失败：保留抽屉展示逐条错误，不假装成功；成功的账号已通过 onDeleted 刷新列表。
      setError(failures.join("；"));
      if (okCount === 0) toast.error("删除失败，请查看抽屉内错误信息");
      return;
    }
    onClose();
  }

  const title = single ? "移入回收站 · 确认" : `批量删除 · 确认（${accounts.length}）`;

  return (
    <V4Drawer
      title={title}
      onClose={onClose}
      data-role="account-delete-drawer"
      footer={
        <>
          <button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button>
          <button
            type="button"
            className="btn danger"
            data-write=""
            data-act="account-delete-confirm"
            disabled={busy || accounts.length === 0 || demoUnsupported}
            title={demoUnsupported ? "演示模式仅支持 WorkBuddy（wb-cn）账号的删除数据流" : undefined}
            onClick={() => void confirmDelete()}
          >
            {busy ? "删除中…" : single ? "移入回收站" : `确认删除 ${accounts.length} 个账号`}
          </button>
        </>
      }
    >
      {demoHasUnsupported ? (
        <div className="notice warn" data-role="account-delete-demo-note" style={{ marginBottom: 10 }}>
          演示环境仅模拟 WorkBuddy（wb-cn）账号的「删除 → 回收站」数据流；Trae / Qoder 账号的删除命令在演示模式不可用，将逐条返回错误，不会假装成功。
        </div>
      ) : null}
      {single ? (
        <>
          <p className="v7-confirm-lead">
            将把 <b>{single.name}</b>（{scopeLabelOf(single.scope)}）移入回收站：保留 30 天，可随时恢复。
          </p>
          <div className="v7-confirm-impact">
            <h4>影响清单</h4>
            <ul>
              <li>
                <b>账号</b>：{single.name} · {scopeLabelOf(single.scope)} · <span className={`chip ${single.tone}`}>{single.state}</span>
              </li>
              <li>
                {single.current ? (
                  <><b>当前账号</b>：会自动切到同 Agent / 作用域的下一个账号</>
                ) : (
                  <><b>非当前账号</b>：不影响正在使用的账号</>
                )}
              </li>
              <li>只是移入回收站，不是永久删除：可在「账号 › 回收站」恢复</li>
            </ul>
          </div>
        </>
      ) : (
        <>
          <p className="v7-confirm-lead">
            将把已选的 <b>{accounts.length}</b> 个账号移入回收站，保留 30 天，可恢复。
          </p>
          <div className="v7-confirm-impact">
            <h4>影响清单</h4>
            <ul>
              <li>
                <b>被选账号（{accounts.length}）</b>：
                <span style={{ display: "inline-flex", flexWrap: "wrap", gap: 4, marginTop: 4 }}>
                  {accounts.map((a) => (
                    <span key={a.ref} className="chip outline" style={{ margin: "2px 4px 2px 0" }}>{a.name}</span>
                  ))}
                </span>
              </li>
              <li>正在使用的账号会自动切到同 Agent / 作用域的下一个账号</li>
              <li>只是移入回收站，可在「账号 › 回收站」恢复</li>
            </ul>
          </div>
        </>
      )}

      {error ? <div className="notice bad" style={{ marginTop: 10 }} data-role="account-delete-error">{error}</div> : null}
    </V4Drawer>
  );
}
