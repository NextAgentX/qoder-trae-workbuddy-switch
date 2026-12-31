// WorkBuddy 真实模式第 2 步登录组件。
//
// 三种登录方式（与 AddAccountDrawer.LOGIN_MODES 文案保持一致）：
//   1. 浏览器 OAuth 登录（推荐）：oauthStart → 应用内/系统授权页 → 1500ms 轮询 oauthStatus
//      → 采集账号 → reconcileAccounts + 可选备注 → notifyChanged；再次点主按钮才关闭抽屉。
//   2. 粘贴 refresh token / cookie：校验作用域 / 邮箱 / 凭据非空后 accountsPasteCredential。
//   3. 导入已有凭据文件：校验作用域后 importLocal（由后端读取本机客户端凭据）。
//
// 清理约定（review §14 / 任务要求）：
//   - 卸载、点取消/关闭、切换作用域或登录方式时，关闭授权窗（closeAuthPage）并停止轮询；
//   - mountedRef + pollRunRef 双重守卫，防止卸载后 setState、重复轮询导致成功/失败双提示；
//   - 所有 hooks 均在任何 return 之前调用（本组件无提前 return）。
//
// 钩子：#acc-mode（data-role="add-account-mode"）、#acc-token（textarea）、#acc-email、#acc-note
//       由本组件渲染；#acc-scope-region / acc-save / acc-test 由 AgentLoginFrame 提供。
//       组件内额外提供 data-act="wb-oauth-start"、data-role="wb-oauth-waiting"、
//       data-role="auth-link-panel"、data-role="wb-login-success"。

import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import { AuthLinkPanel } from "@/components/auth-link-panel";
import { Button } from "@/components/ui/button";
import * as api from "@/lib/api";
import { closeAuthPage, openAuthPage } from "@/lib/auth-open";
import type { Scope } from "@/lib/scope";
import type { AccountMeta, Region } from "@/lib/types";
import { useAccountsStore } from "@/stores/accounts";

import { AgentLoginFrame } from "./AgentLoginFrame";
import { looksLikeEmail, notifyChanged, regionOfScope, type RealLoginProps } from "./shared";

/** 登录方式文案（与 AddAccountDrawer.LOGIN_MODES 逐字一致；此处不反向依赖抽屉文件）。 */
const MODE_OAUTH = "浏览器 OAuth 登录（推荐）";
const MODE_PASTE = "粘贴 refresh token / cookie";
const MODE_IMPORT = "导入已有凭据文件";
const LOGIN_MODES = [MODE_OAUTH, MODE_PASTE, MODE_IMPORT] as const;

/** OAuth 轮询间隔（毫秒）。 */
const POLL_INTERVAL_MS = 1500;

/** 采集到的账号摘要（成功结果提示用；id 可选，兼容后端只回名称的极端情况）。 */
interface CollectedAccount {
  name: string;
  id?: string;
}

/** 统一的作用域缺失提示（主按钮 / 测通 / 粘贴 / 导入共用）。 */
const SCOPE_REQUIRED_MSG = "请先显式选择所属区域 / 作用域";
const EMAIL_INVALID_MSG = "请填写有效邮箱";
const CREDENTIAL_EMPTY_MSG = "请粘贴 refresh token / cookie 凭据内容";

export function WorkBuddyLogin({
  agent,
  relogin,
  initialScope,
  initialName,
  onBack,
  onClose,
  onChanged,
}: RealLoginProps) {
  // —— 内部状态（任务契约逐项对应） ——
  const [scope, setScope] = useState<string>(() =>
    initialScope && agent.accountScopes.includes(initialScope) ? initialScope : "",
  );
  const [mode, setMode] = useState<string>(MODE_OAUTH);
  const [credential, setCredential] = useState("");
  const [accountName, setAccountName] = useState(initialName ?? "");
  const [note, setNote] = useState("");
  const [error, setError] = useState("");
  const [testNotice, setTestNotice] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [loginId, setLoginId] = useState<string | null>(null);
  const [restoreRequired, setRestoreRequired] = useState(false);
  const activeRef = useRef<{ id: string; region: Region } | null>(null);
  const [uri, setUri] = useState("");
  const [expiresIn, setExpiresIn] = useState<number | null>(null);
  const [collected, setCollected] = useState<CollectedAccount | null>(null);

  // —— 轮询 / 授权窗 / 卸载守卫 refs ——
  const mountedRef = useRef(true);
  const startingRef = useRef(false);
  const pollTimerRef = useRef<number | null>(null);
  /** 每次发起 / 取消 / 卸载递增；旧轮询链在 await 后比对，失效即退出。 */
  const pollRunRef = useRef(0);
  /** 本次授权窗 label（关窗凭据；不能用 `wb-<region>` 当窗口身份）。 */
  const authLabelRef = useRef<string | null>(null);
  /** 轮询完成时读取最新备注 / 回调，避免闭包捕获旧值。 */
  const noteRef = useRef(note);
  noteRef.current = note;
  const onChangedRef = useRef(onChanged);
  onChangedRef.current = onChanged;

  /** 停止轮询并使旧轮询链失效（不碰授权窗）。 */
  const stopPolling = useCallback(() => {
    pollRunRef.current += 1;
    const active = activeRef.current;
    activeRef.current = null;
    if (active) void api.oauthDecision(active.id, active.region, false).catch(() => {});
    if (pollTimerRef.current !== null) {
      window.clearTimeout(pollTimerRef.current);
      pollTimerRef.current = null;
    }
  }, []);

  /** 关闭授权窗（幂等；label 为空时 closeAuthPage 自身是空操作）。 */
  const disposeAuthWindow = useCallback(() => {
    void closeAuthPage(authLabelRef.current);
    authLabelRef.current = null;
  }, []);

  /** 切换作用域 / 登录方式时：停轮询、关旧窗、清空等待态与采集态。 */
  const cancelAuth = useCallback(() => {
    stopPolling();
    disposeAuthWindow();
    setRestoreRequired(false);
    setBusy(false);
    setLoginId(null);
    setUri("");
    setExpiresIn(null);
    setCollected(null);
  }, [disposeAuthWindow, stopPolling]);

  // 卸载：停轮询 + 关授权窗；mountedRef 阻止卸载后的 setState。
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      stopPolling();
      disposeAuthWindow();
    };
  }, [disposeAuthWindow, stopPolling]);

  /** OAuth 失败终态：停轮询、关授权窗、清掉等待会话，让主按钮可重新发起（不能卡在「等待授权」）。 */
  function failOAuth(msg: string): void {
    cancelAuth();
    setError(msg);
    toast.error(msg);
  }

  /** 校验作用域已显式选择且属于当前 Agent；失败写 error + toast，返回 null。 */
  function ensureScope(): string | null {
    if (!scope || !agent.accountScopes.includes(scope)) {
      setError(SCOPE_REQUIRED_MSG);
      toast(SCOPE_REQUIRED_MSG);
      return null;
    }
    return scope;
  }

  /** 登录成功后的公共收尾：可选备注写入 + 刷新账号库 + 通知父级。 */
  async function persistAccountAfterSave(account: AccountMeta | undefined, region: Region): Promise<void> {
    const remark = noteRef.current.trim();
    if (account?.id && remark) {
      try {
        await api.setAccountRemark(account.id, remark, region);
      } catch {
        // 备注写入失败不回滚「账号已登录 / 已导入」这一事实。
      }
    }
    notifyChanged(onChangedRef.current);
  }

  async function completeOAuth(account: AccountMeta, region: Region, restored: boolean) {
    activeRef.current = null;
    const runId = ++pollRunRef.current;
    setLoginId(null);
    setRestoreRequired(false);
    setBusy(false);
    setCollected({ name: account.email || account.nickname || account.id, id: account.id });
    try {
      await useAccountsStore.getState().reconcileAccounts(region);
    } catch {
      // 账号已保存，父级仍可刷新。
    }
    if (!mountedRef.current || runId !== pollRunRef.current) return;
    if (restored) notifyChanged(onChangedRef.current);
    else await persistAccountAfterSave(account, region);
  }

  async function confirmRestore() {
    const active = activeRef.current;
    if (!active || !restoreRequired) return;
    activeRef.current = null;
    const runId = pollRunRef.current;
    setBusy(true);
    try {
      const res = await api.oauthDecision(active.id, active.region, true);
      if (!mountedRef.current || runId !== pollRunRef.current) return;
      if (res.result) await completeOAuth(res.result, active.region, true);
      else failOAuth(res.error || "恢复失败，请重新登录");
    } catch {
      if (mountedRef.current && runId === pollRunRef.current) failOAuth("未能确认恢复结果，请检查账号库");
    }
  }

  /** OAuth 轮询链：done 后关窗、采集、reconcile、备注、通知；失败写 error。 */
  function pollOAuth(loginIdValue: string, region: Region, runId: number): void {
    const tick = async () => {
      let res: Awaited<ReturnType<typeof api.oauthStatus>>;
      try {
        res = await api.oauthStatus(loginIdValue, region);
      } catch (e) {
        if (!mountedRef.current || runId !== pollRunRef.current) return;
        failOAuth(api.asError(e));
        return;
      }
      if (!mountedRef.current || runId !== pollRunRef.current) return;

      if (res.done) {
        pollTimerRef.current = null;
        disposeAuthWindow();
        setUri("");
        setExpiresIn(null);
        setTestNotice(null);
        if (res.restoreRequired) {
          pollRunRef.current += 1;
          setRestoreRequired(true);
        } else if (res.result) {
          await completeOAuth(res.result, region, false);
        } else {
          failOAuth(res.error || "授权失败，请重新发起登录");
        }
        return;
      }

      pollTimerRef.current = window.setTimeout(tick, POLL_INTERVAL_MS);
    };

    // 首次立即轮询一次（与旧 OAuthLoginDialog 一致），之后每 1500ms 一次。
    void tick();
  }

  /** 发起 OAuth：校验作用域 → oauthStart → 开授权窗 → 启动轮询。 */
  async function startOAuth(): Promise<void> {
    if (startingRef.current || loginId) return;
    const scoped = ensureScope();
    if (!scoped) return;

    const region = regionOfScope(scoped);
    startingRef.current = true;
    const runId = ++pollRunRef.current;
    setBusy(true);
    setError("");
    setTestNotice(null);
    try {
      const res = await api.oauthStart(region);
      if (!mountedRef.current || runId !== pollRunRef.current) {
        void api.oauthDecision(res.loginId, region, false).catch(() => {});
        return;
      }

      // 每次发起都开新窗：先关掉上一轮残留窗口，避免两个授权页叠着。
      void closeAuthPage(authLabelRef.current);
      authLabelRef.current = null;

      activeRef.current = { id: res.loginId, region };
      setLoginId(res.loginId);
      setUri(res.verificationUri);
      setExpiresIn(res.expiresIn ?? null);
      setCollected(null);

      void openAuthPage(`wb-${region}`, res.verificationUri)
        .then((label) => {
          if (mountedRef.current && runId === pollRunRef.current) {
            authLabelRef.current = label;
          } else void closeAuthPage(label);
        })
        .catch(() => {
          // 开窗失败（宿主不支持 / 被拦截）不影响面板内链接与二维码这条完整路径。
        });

      pollOAuth(res.loginId, region, runId);
    } catch (e) {
      if (!mountedRef.current || runId !== pollRunRef.current) return;
      const msg = api.asError(e);
      setError(msg);
      toast.error(msg);
    } finally {
      startingRef.current = false;
      if (mountedRef.current) setBusy(false);
    }
  }

  /** 粘贴 refresh token / cookie 保存。 */
  async function savePaste(): Promise<void> {
    const scoped = ensureScope();
    if (!scoped) return;
    if (!looksLikeEmail(accountName)) {
      setError(EMAIL_INVALID_MSG);
      toast(EMAIL_INVALID_MSG);
      return;
    }
    const text = credential.trim();
    if (!text) {
      setError(CREDENTIAL_EMPTY_MSG);
      toast(CREDENTIAL_EMPTY_MSG);
      return;
    }

    const region = regionOfScope(scoped);
    setBusy(true);
    setError("");
    try {
      const res = await api.accountsPasteCredential(scoped as Scope, text);
      if (!mountedRef.current) return;
      await persistAccountAfterSave(res.account, region);
      const name = res.account?.email || res.account?.nickname || res.account?.id || accountName.trim();
      toast.success(`账号已添加：${name}`);
      onClose();
    } catch (e) {
      if (!mountedRef.current) return;
      const msg = api.asError(e);
      setError(msg);
      toast.error(msg);
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  }

  /** 从本机客户端凭据文件导入。 */
  async function saveImport(): Promise<void> {
    const scoped = ensureScope();
    if (!scoped) return;

    const region = regionOfScope(scoped);
    setBusy(true);
    setError("");
    try {
      const res = await api.importLocal(region);
      if (!mountedRef.current) return;
      await persistAccountAfterSave(res.account, region);
      const name = res.account?.email || res.account?.nickname || res.account?.id;
      toast.success(name ? `已从本机导入账号：${name}` : "已从本机导入账号");
      onClose();
    } catch (e) {
      if (!mountedRef.current) return;
      const msg = api.asError(e);
      setError(msg);
      toast.error(msg);
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  }

  /** 壳底「添加账号」主按钮语义：OAuth 采集后关闭 / 等待中提示 / 未开始发起；其余方式保存。 */
  function handlePrimary(): void {
    if (mode === MODE_OAUTH) {
      if (collected) {
        toast.success(`登录成功：${collected.name}`);
        onClose();
        return;
      }
      if (loginId) {
        toast("请先在新打开的授权页完成登录");
        return;
      }
      void startOAuth();
      return;
    }
    if (mode === MODE_PASTE) {
      void savePaste();
      return;
    }
    void saveImport();
  }

  /** 壳底「测通」：OAuth 走真实发起 / 状态提示；粘贴与导入只做本地预检，不伪造网络结果。 */
  function handleTest(): void {
    if (mode === MODE_OAUTH) {
      if (collected) {
        setTestNotice({ ok: true, text: `账号已保存：${collected.name}。` });
        return;
      }
      if (loginId) {
        setTestNotice({ ok: false, text: "授权进行中，请在新打开的授权页完成登录后再测通。" });
        return;
      }
      void startOAuth();
      return;
    }

    if (mode === MODE_PASTE) {
      const scoped = ensureScope();
      if (!scoped) return;
      if (!looksLikeEmail(accountName)) {
        setError(EMAIL_INVALID_MSG);
        toast(EMAIL_INVALID_MSG);
        return;
      }
      if (!credential.trim()) {
        setError(CREDENTIAL_EMPTY_MSG);
        toast(CREDENTIAL_EMPTY_MSG);
        return;
      }
      setTestNotice({ ok: true, text: "预检通过：作用域、邮箱与凭据内容有效，点击「添加账号」完成保存。" });
      return;
    }

    // 导入模式：只校验作用域，随后提示将读取本机凭据文件（不提前调用 importLocal）。
    const scoped = ensureScope();
    if (!scoped) return;
    setTestNotice({ ok: true, text: "预检通过：将读取本机 WorkBuddy 凭据文件，点击「添加账号」开始导入。" });
  }

  function handleScopeChange(next: string): void {
    setScope(next);
    setError("");
    setTestNotice(null);
    // 旧区域的授权流程作废：关窗 + 停轮询 + 清等待态。
    if (startingRef.current || loginId || uri || collected) cancelAuth();
  }

  function handleModeChange(next: string): void {
    setMode(next);
    setError("");
    setTestNotice(null);
    // 切换登录方式同样清理进行中的 OAuth 授权窗与轮询。
    if (startingRef.current || loginId || uri || collected) cancelAuth();
  }

  /** 抽屉关闭（取消 / X / 遮罩 / Esc）：先收授权窗，再通知父级关闭。 */
  function handleClose(): void {
    cancelAuth();
    onClose();
  }

  const primaryLabel =
    mode === MODE_OAUTH
      ? collected
        ? "完成添加"
        : loginId
          ? "等待授权完成"
          : error
            ? "重新发起 OAuth 登录"
            : "开始 OAuth 登录"
      : "添加账号";

  const hint =
    "WorkBuddy 真实登录：推荐浏览器 OAuth（国内版 / 国际版分区独立）；也可粘贴 refresh token / cookie，" +
    "或从本机凭据文件导入。凭据仅保存在本机，不进入 Profile、备份与诊断包。";

  return (
    <AgentLoginFrame
      agent={agent}
      relogin={relogin}
      hint={hint}
      scope={scope}
      onScopeChange={handleScopeChange}
      onBack={() => { cancelAuth(); onBack(); }}
      onClose={handleClose}
      testNotice={testNotice}
      error={error}
      busy={busy}
      primaryLabel={restoreRequired ? "等待恢复确认" : primaryLabel}
      primaryDisabled={restoreRequired}
      testDisabled={restoreRequired}
      onPrimary={handlePrimary}
      onTest={handleTest}
    >
      <label className="field">
        <span>登录方式</span>
        <select
          id="acc-mode"
          data-role="add-account-mode"
          value={mode}
          onChange={(e) => handleModeChange(e.target.value)}
        >
          {LOGIN_MODES.map((m) => (
            <option key={m} value={m}>{m}</option>
          ))}
        </select>
      </label>

      {mode !== MODE_OAUTH ? (
        <label className="field">
          <span>{mode === MODE_PASTE ? "refresh token / cookie（整段粘贴，仅存本机）" : "本机凭据文件（导入模式由后端读取）"}</span>
          <textarea
            id="acc-token"
            rows={4}
            placeholder={
              mode === MODE_PASTE
                ? "粘贴 refresh token / cookie（WorkBuddy 客户端 auth/workbuddy-desktop-ai.info 的完整内容）…"
                : "导入模式将读取本机 WorkBuddy 凭据文件；此处无需手动粘贴。"
            }
            value={credential}
            onChange={(e) => setCredential(e.target.value)}
          />
        </label>
      ) : null}

      <label className="field">
        <span>账号邮箱 / 标识</span>
        <input
          id="acc-email"
          placeholder="name@example.com"
          value={accountName}
          onChange={(e) => {
            setAccountName(e.target.value);
            setError("");
          }}
        />
      </label>

      <label className="field">
        <span>备注</span>
        <input
          id="acc-note"
          disabled={restoreRequired}
          placeholder="例如：团队共享号 / 备用号"
          value={note}
          onChange={(e) => setNote(e.target.value)}
        />
      </label>

      {mode === MODE_OAUTH && !loginId && !collected ? (
        <button
          type="button"
          className="btn"
          data-act="wb-oauth-start"
          disabled={busy}
          onClick={() => void startOAuth()}
        >
          {busy ? "正在发起授权…" : "开始浏览器 OAuth 登录"}
        </button>
      ) : null}

      {restoreRequired ? (
        <div className="notice" role="status">
          <p>本区域的回收站中有同一账号。恢复将保留原账号 ID 和原备注，并使用本次登录结果。取消则保持删除状态。</p>
          <Button type="button" data-write="" disabled={busy} onClick={() => void confirmRestore()}>
            {busy ? "正在恢复…" : "恢复并使用本次登录结果"}
          </Button>
        </div>
      ) : null}

      {mode === MODE_OAUTH && loginId && !collected && !restoreRequired ? (
        <div data-role="wb-oauth-waiting">
          <div data-role="auth-link-panel">
            <AuthLinkPanel
              url={uri}
              expiresIn={expiresIn}
              status={error ? "expired" : "waiting"}
            />
          </div>
        </div>
      ) : null}

      {collected ? (
        <div className="notice ok" data-role="wb-login-success" data-act="wb-login-success">
          已采集账号：{collected.name}
          {collected.id ? `（${collected.id}）` : ""}
          ，已写入账号库。
        </div>
      ) : null}
    </AgentLoginFrame>
  );
}

export default WorkBuddyLogin;
