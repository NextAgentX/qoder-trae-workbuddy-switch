/**
 * v4 · WorkBuddy 账号程序位切换行（WB / IDE / CLI / VSC / JB）。
 *
 * 旧版账号卡页脚（src/components/account-card.tsx 的 `programRow`）里的 5 个程序位按钮
 * 在 v4 账号页一度缺失，只剩一个「设为当前」（只切 WorkBuddy 主程序位）。
 * 这里补齐旧版能力，并沿用旧版的三态纪律：
 *   - 当前账号位 ⇒ `✓ 短名`（只读状态，不可再点）；
 *   - 已接入 / 已安装 ⇒ 可点；需重启的客户端（IDE / VS Code 扩展 / JetBrains 插件）
 *     与「不重开但中断会话」的 CLI 都先走确认抽屉（对齐旧版统一重启确认流程）；
 *   - 未检测到 ⇒ 仍有出口（toast 引导，不摆点不动的灰按钮）。
 *
 * 状态取数与「可用」判据与旧聚合页共用 `@/lib/wb-program-statuses`（单一来源，避免漂移）。
 */

import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import {
  wbProgramAvailability,
  type WbProgramStatuses,
} from "@/lib/wb-program-statuses";
import { V4Drawer, Icon } from "../../ui";
import { scopeLabelOf } from "../../store";
import type { V4Account } from "../../useAccountsData";
import { accountWireId } from "./accounts-shared";
import "./accounts.css";

const EMPTY_STATUSES: WbProgramStatuses = { cli: null, cnIde: null, vscode: null, jetbrains: null };

/* ── 共享状态快照：4 条本机只读状态命令全局一份（账号页卡片与详情抽屉共用） ── */
let sharedStatuses: WbProgramStatuses = EMPTY_STATUSES;
const statusListeners = new Set<() => void>();

function emitStatuses(next: WbProgramStatuses) {
  sharedStatuses = next;
  for (const listener of statusListeners) listener();
}

function subscribeStatuses(listener: () => void): () => void {
  statusListeners.add(listener);
  return () => {
    statusListeners.delete(listener);
  };
}

function useSharedWbProgramStatuses(): WbProgramStatuses {
  return useSyncExternalStore(
    subscribeStatuses,
    () => sharedStatuses,
    () => sharedStatuses,
  );
}

/** 重新拉取 4 个外部程序位状态并广播给所有订阅者（任一项失败 ⇒ 该项为 null）。 */
export async function refreshWbProgramStatuses(): Promise<void> {
  const [cli, cnIde, vscode, jetbrains] = await Promise.all([
    api.getCodebuddyCliStatus().catch(() => null),
    api.getCodebuddyCnIdeStatus().catch(() => null),
    api.getVscodeCodebuddyPluginStatus().catch(() => null),
    api.getJetbrainsCodebuddyPluginStatus().catch(() => null),
  ]);
  emitStatuses({ cli, cnIde, vscode, jetbrains });
}

/** WorkBuddy 主程序位（WB）切换：把账号写进 WorkBuddy 客户端自己的认证文件。 */
export async function switchWbMainAccount(account: V4Account): Promise<void> {
  if (account.platform !== "workbuddy") return;
  await api.switchAccount({
    accountId: accountWireId(account),
    region: account.scope.endsWith("global") ? "global" : "cn",
  });
}

/** 可切换的 4 个外部程序位（WB 主程序位复用账号页既有的「设为当前」）。 */
export type WbProgramSlot = "ide" | "cli" | "vscode" | "jetbrains";
/** 程序位行上的 5 个槽位（含 WorkBuddy 主位）。 */
export type WbProgramRowSlot = "wb" | WbProgramSlot;

export interface WbProgramMeta {
  short: string;
  label: string;
}

/** 短名逐字对齐旧版程序位按钮（WB / IDE / CLI / VSC / JB）。 */
export const WB_PROGRAM_META: Record<WbProgramRowSlot, WbProgramMeta> = {
  wb: { short: "WB", label: "WorkBuddy" },
  ide: { short: "IDE", label: "CodeBuddy IDE" },
  cli: { short: "CLI", label: "CodeBuddy CLI" },
  vscode: { short: "VSC", label: "VS Code CodeBuddy 扩展" },
  jetbrains: { short: "JB", label: "JetBrains CodeBuddy 插件" },
};

const EXTERNAL_SLOTS: WbProgramSlot[] = ["ide", "cli", "vscode", "jetbrains"];

/** CLI 已走本机网关：选号由网关按模型决定，切号会被后端拒绝（issue #109）。 */
export const WB_CLI_GATEWAY_TEXT = "CLI 已走本机网关：选号由网关按模型决定，切号不生效";

/** 未检测到 / 未接入时的引导文案（可点 → 说明该做什么，不是死胡同）。 */
export function wbProgramGuideText(slot: WbProgramSlot): string {
  switch (slot) {
    case "ide":
      return "未检测到 CodeBuddy IDE：请先安装并登录 CodeBuddy IDE 客户端，装好后回到本页即可切换";
    case "cli":
      return "未接入 CodeBuddy CLI：请先在本机完成 CodeBuddy CLI 接入，完成后回到本页即可切换";
    case "vscode":
      return "未检测到 VS Code CodeBuddy 扩展：请先在 VS Code 里安装该扩展，装好后回到本页即可切换";
    case "jetbrains":
      return "未检测到 JetBrains CodeBuddy 插件：请先在 JetBrains IDE 里安装该插件，装好后回到本页即可切换";
  }
}

/** 某外部程序位是否「可用」—— 与旧版账号卡 / 聚合页共用同一组判据。 */
export function isWbProgramAvailable(
  slot: WbProgramSlot,
  availability: ReturnType<typeof wbProgramAvailability>,
): boolean {
  switch (slot) {
    case "ide":
      return availability.cnIdeAvailable;
    case "cli":
      return availability.cliConfigured;
    case "vscode":
      return availability.vscodeAvailable;
    case "jetbrains":
      return availability.jetbrainsAvailable;
  }
}

/** 某程序位当前的账号 id（状态没取到时为 null）。 */
function activeAccountIdOf(statuses: WbProgramStatuses, slot: WbProgramSlot): string | null {
  switch (slot) {
    case "ide":
      return statuses.cnIde?.activeAccountId ?? null;
    case "cli":
      return statuses.cli?.activeAccountId ?? null;
    case "vscode":
      return statuses.vscode?.activeAccountId ?? null;
    case "jetbrains":
      return statuses.jetbrains?.activeAccountId ?? null;
  }
}

export interface WbProgramSwitchPending {
  account: V4Account;
  slot: WbProgramSlot;
}

export interface WbProgramSwitcher {
  statuses: WbProgramStatuses;
  availability: ReturnType<typeof wbProgramAvailability>;
  /** 正在切换的程序位 + 目标账号（锁该位全部按钮，并给被点的账号转圈）。 */
  busy: { slot: WbProgramSlot; accountId: string } | null;
  /** 等待确认的切换请求（确认抽屉据此渲染）。 */
  pending: WbProgramSwitchPending | null;
  request: (account: V4Account, slot: WbProgramSlot) => void;
  guide: (slot: WbProgramSlot) => void;
  cancel: () => void;
  confirm: (restart: boolean) => Promise<void>;
  reloadStatuses: () => Promise<void>;
}

/**
 * 4 个外部程序位的状态 + 切换流程。
 *
 * @param onSwitched 切换成功后的回调（页面据此重取账号列表）。
 */
export function useWbProgramSwitcher(onSwitched?: () => void): WbProgramSwitcher {
  const statuses = useSharedWbProgramStatuses();
  const [pending, setPending] = useState<WbProgramSwitchPending | null>(null);
  const [busy, setBusy] = useState<{ slot: WbProgramSlot; accountId: string } | null>(null);

  const reloadStatuses = useCallback(async () => {
    await refreshWbProgramStatuses();
  }, []);

  useEffect(() => {
    void reloadStatuses();
  }, [reloadStatuses]);

  const availability = useMemo(() => wbProgramAvailability(statuses), [statuses]);

  const guide = useCallback((slot: WbProgramSlot) => {
    toast.info(wbProgramGuideText(slot));
  }, []);

  const request = useCallback(
    (account: V4Account, slot: WbProgramSlot) => {
      if (slot === "cli" && availability.cliGatewayMode) {
        toast.info(WB_CLI_GATEWAY_TEXT);
        return;
      }
      // 同一程序位在途时忽略重复点击；其它位不被锁（与旧版逐程序位 busy 同口径）。
      if (busy?.slot === slot) return;
      setPending({ account, slot });
    },
    [availability.cliGatewayMode, busy],
  );

  const cancel = useCallback(() => setPending(null), []);

  const confirm = useCallback(
    async (restart: boolean) => {
      const target = pending;
      if (!target) return;
      if (busy?.slot === target.slot) return;
      const id = accountWireId(target.account);
      const meta = WB_PROGRAM_META[target.slot];
      const isCli = target.slot === "cli";
      // CLI 不重开客户端 ⇒ restart 恒 false（诚实文案：不写「并重启」）。
      const effectiveRestart = isCli ? false : restart;
      setPending(null);
      setBusy({ slot: target.slot, accountId: id });
      const toastId = toast.loading(`正在切换 ${meta.label}…`, {
        description: effectiveRestart
          ? `将注入凭证并重启 ${meta.label}`
          : `${target.account.name} · 稍后请手动重新打开 ${meta.label}`,
      });
      try {
        let message: string | undefined;
        if (target.slot === "cli") {
          const result = await api.switchCodebuddyCliAccount(id);
          message = result.message;
        } else if (target.slot === "ide") {
          const result = await api.switchCodebuddyCnIdeAccount(id, effectiveRestart);
          message = result.message;
        } else if (target.slot === "vscode") {
          const result = await api.switchVscodeCodebuddyPluginAccount(id, effectiveRestart);
          message = result.message;
        } else {
          const result = await api.switchJetbrainsCodebuddyPluginAccount(id, effectiveRestart);
          message = result.message;
        }
        await reloadStatuses();
        toast.success(`${meta.label} 已切换到 ${target.account.name}`, {
          id: toastId,
          description: message || undefined,
        });
        onSwitched?.();
      } catch (error) {
        toast.error(`${meta.label} 切换失败`, { id: toastId, description: api.asError(error) });
      } finally {
        setBusy(null);
      }
    },
    [pending, busy, reloadStatuses, onSwitched],
  );

  return { statuses, availability, busy, pending, request, guide, cancel, confirm, reloadStatuses };
}

export interface WbProgramRowProps {
  account: V4Account;
  statuses: WbProgramStatuses;
  availability: ReturnType<typeof wbProgramAvailability>;
  busy: { slot: WbProgramSlot; accountId: string } | null;
  /** WorkBuddy 主程序位是否为当前账号（页面 `account.current`）。 */
  wbActive: boolean;
  /** WorkBuddy 主程序位切换在途态（页面单卡 pending）；在途时禁用并标记 busy。 */
  wbBusy?: boolean;
  /** 点击 WB 位：复用账号页既有的「设为当前」。 */
  onSwitchWb: () => void;
  onRequest: (slot: WbProgramSlot) => void;
  onGuide: (slot: WbProgramSlot) => void;
}

/** 当前账号位：`✓ + 短名`（只读状态，与旧版 `.prog.on` 同一形态）。 */
function CurrentSlot({ slot, short, label }: { slot: WbProgramRowSlot; short: string; label: string }) {
  return (
    <span
      className="prog on"
      role="status"
      title={`${label} 当前账号`}
      aria-label={`${label} 当前账号`}
      data-program-active={slot}
    >
      <Icon name="check" size={11} />
      <span>{short}</span>
    </span>
  );
}

/**
 * 程序位行（账号卡页脚 / 详情抽屉共用）。
 *
 * 顺序与旧版逐字一致：WB → IDE → CLI → VSC → JB（见 account-card.tsx 的 `programRow`）。
 */
export function WbProgramRow({
  account,
  statuses,
  availability,
  busy,
  wbActive,
  wbBusy = false,
  onSwitchWb,
  onRequest,
  onGuide,
}: WbProgramRowProps) {
  const id = accountWireId(account);
  return (
    <div className="acct-progs" data-role="account-program-row" data-account={account.ref}>
      {wbActive ? (
        <CurrentSlot slot="wb" short="WB" label={WB_PROGRAM_META.wb.label} />
      ) : (
        <button
          type="button"
          className={`prog ${wbBusy ? "is-busy" : ""}`}
          data-write=""
          data-act={`program-switch|wb|${account.ref}`}
          title="设为 WorkBuddy 当前账号（会重启 WorkBuddy）"
          aria-label="设为 WorkBuddy 当前账号"
          disabled={wbBusy}
          aria-busy={wbBusy || undefined}
          onClick={onSwitchWb}
        >
          {wbBusy ? "切换中…" : "WB"}
        </button>
      )}
      {EXTERNAL_SLOTS.map((slot) => {
        const meta = WB_PROGRAM_META[slot];
        const active = activeAccountIdOf(statuses, slot) === id;
        const gatewayBlocked = slot === "cli" && availability.cliGatewayMode;
        const available = isWbProgramAvailable(slot, availability);
        const slotBusy = busy?.slot === slot;
        const loading = slotBusy && busy?.accountId === id;

        if (active) return <CurrentSlot key={slot} slot={slot} short={meta.short} label={meta.label} />;

        if (gatewayBlocked) {
          return (
            <button
              key={slot}
              type="button"
              className="prog off"
              disabled
              title={WB_CLI_GATEWAY_TEXT}
              aria-label={WB_CLI_GATEWAY_TEXT}
            >
              {meta.short}
            </button>
          );
        }

        if (!available) {
          const guideText = wbProgramGuideText(slot);
          return (
            <button
              key={slot}
              type="button"
              className="prog off"
              data-act={`program-guide|${slot}|${account.ref}`}
              title={guideText}
              aria-label={guideText}
              onClick={() => onGuide(slot)}
            >
              {meta.short}
            </button>
          );
        }

        return (
          <button
            key={slot}
            type="button"
            className="prog"
            data-write=""
            data-act={`program-switch|${slot}|${account.ref}`}
            disabled={slotBusy}
            aria-busy={loading || undefined}
            title={loading ? `正在切换 ${meta.label}` : `切换到 ${meta.label}`}
            aria-label={loading ? `正在切换 ${meta.label}` : `切换到 ${meta.label}`}
            onClick={() => onRequest(slot)}
          >
            {loading ? "切换中…" : meta.short}
          </button>
        );
      })}
    </div>
  );
}

export interface WbProgramConfirmDrawerProps {
  pending: WbProgramSwitchPending | null;
  onCancel: () => void;
  onConfirm: (restart: boolean) => void;
}

/**
 * 统一重启确认（v4 抽屉版）：**所有**需要关/重开客户端的程序位走同一条流程。
 *
 * - IDE / VS Code 扩展 / JetBrains 插件：提示未保存文件风险，默认勾选「自动重开」；
 * - CLI 例外：**不渲染**「自动重开」勾选，如实写「当前 CLI 会话会中断」。
 */
export function WbProgramConfirmDrawer({ pending, onCancel, onConfirm }: WbProgramConfirmDrawerProps) {
  const [autoReopen, setAutoReopen] = useState(true);
  const pendingKey = pending ? `${pending.account.ref}|${pending.slot}` : "";

  // 每次打开都复位成默认「自动重开」：上次取消勾选不该影响下一次确认。
  useEffect(() => {
    if (pendingKey) setAutoReopen(true);
  }, [pendingKey]);

  if (!pending) return null;

  const meta = WB_PROGRAM_META[pending.slot];
  const isCli = pending.slot === "cli";
  const restart = isCli ? false : autoReopen;

  return (
    <V4Drawer
      title={`切换到 ${meta.label} · 确认`}
      onClose={onCancel}
      dirty={false}
      data-role="program-switch-confirm"
      footer={
        <>
          <button type="button" className="btn" data-act="program-switch-cancel" onClick={onCancel}>
            取消
          </button>
          <button
            type="button"
            className="btn primary"
            data-write=""
            data-act="program-switch-confirm"
            onClick={() => onConfirm(restart)}
          >
            {isCli ? "仍要切换" : "确认切换"}
          </button>
        </>
      }
    >
      <p className="v7-confirm-lead">
        将把 <b>{meta.label}</b> 的当前账号切换为 <b>{pending.account.name}</b>（{scopeLabelOf(pending.account.scope)}）。
      </p>
      <div className="notice warn" style={{ marginTop: 10 }} data-role="program-switch-warning">
        {isCli
          ? "CodeBuddy CLI 不会自动重开客户端，但当前 CLI 会话会中断；之后新开的 CLI 会话将使用目标账号。"
          : `未保存的文件可能丢失，请先保存 ${meta.label} 中的工作。切换会写入登录凭证${
              autoReopen ? "，并在写入后重启该客户端。" : "；未勾选自动重开，稍后需手动重新打开客户端。"
            }`}
      </div>
      {!isCli ? (
        <label className="prog-confirm-auto" data-role="program-switch-auto-reopen">
          <input
            type="checkbox"
            checked={autoReopen}
            onChange={(event) => setAutoReopen(event.target.checked)}
          />
          <span>切换完成后自动重开 {meta.label}</span>
        </label>
      ) : null}
      <div className="drawer-note">
        仅影响本机的 {meta.label} 程序位；账号库中其它账号与其它程序位不变。
      </div>
    </V4Drawer>
  );
}

export interface WbProgramSectionProps {
  account: V4Account;
  /** 切换成功后的回调（详情抽屉用于重取账号列表）。 */
  onSwitched?: () => void;
}

/**
 * 详情抽屉里的「程序位 · 切换到此账号」区块（自包含：状态取数 / 确认抽屉都在内部）。
 * 只在打开 WorkBuddy 账号详情时挂载 ⇒ 状态命令按需拉取，不会在 App 启动时无谓常驻。
 */
export function WbProgramSection({ account, onSwitched }: WbProgramSectionProps) {
  const sw = useWbProgramSwitcher(onSwitched);
  const [wbBusy, setWbBusy] = useState(false);

  const handleSwitchWb = useCallback(async () => {
    if (wbBusy) return;
    setWbBusy(true);
    try {
      await switchWbMainAccount(account);
      toast.success(`已切换 WorkBuddy 当前账号：${account.name}`);
      onSwitched?.();
    } catch (error) {
      toast.error(`切换失败：${api.asError(error)}`);
    } finally {
      setWbBusy(false);
    }
  }, [account, onSwitched, wbBusy]);

  return (
    <div className="acct-progs-section" data-role="account-detail-program-switch">
      <div className="acct-progs-title">程序位 · 切换到此账号</div>
      <WbProgramRow
        account={account}
        statuses={sw.statuses}
        availability={sw.availability}
        busy={sw.busy}
        wbActive={account.current}
        wbBusy={wbBusy}
        onSwitchWb={() => void handleSwitchWb()}
        onRequest={(slot) => sw.request(account, slot)}
        onGuide={sw.guide}
      />
      <WbProgramConfirmDrawer
        pending={sw.pending}
        onCancel={sw.cancel}
        onConfirm={(restart) => void sw.confirm(restart)}
      />
    </div>
  );
}