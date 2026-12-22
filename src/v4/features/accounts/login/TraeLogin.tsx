// Trae 真实模式登录组件（第 2 步抽屉内容）。
//
// 三种登录方式（#acc-mode）：
//   1. 浏览器 OAuth 登录（推荐）：traeOAuthStart → openAuthPage(`trae-${variant}`) →
//      每 1.5s 轮询 traeOAuthStatus → 成功采集账号 / 失败给重试与客户端启动入口；
//   2. 粘贴 JWT / 凭据：traeAddAccount(name, jwt, null, variant) + 可选备注；
//   3. 导入已有凭据文件：traeImportLocalAccount(variant) + 可选备注。
//
// 与旧版 src/components/trae-oauth-login-dialog.tsx 对齐的关键纪律：
//   - 终态（success/error/超时）用 settledRef 封堵，轮询 effect 重跑也绝不重复请求；
//   - 成功 / 失败在渲染层互斥（collected 与 oauthError 不同时出现）；
//   - 关闭抽屉、重选 Agent、切换作用域 / 登录方式、重新发起、卸载时，
//     未完成会话必须 traeOAuthCancel（失败吞掉）并 closeAuthPage，停止轮询；
//     成功终态会话后端已摘除，不再 cancel。
//
// 组件只负责 #acc-mode、凭据字段、AuthLinkPanel、回调粘贴框与 OAuth 状态区；
// 抽屉壳 / footer（取消 / 测通 / 添加账号）由 AgentLoginFrame 统一提供。

import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import { AuthLinkPanel } from "@/components/auth-link-panel";
import * as api from "@/lib/api";
import { closeAuthPage, openAuthPage } from "@/lib/auth-open";
import type { TraeVariantId } from "@/lib/trae-types";

import { AgentLoginFrame } from "./AgentLoginFrame";
import {
  looksLikeEmail,
  notifyChanged,
  regionOfScope,
  type RealLoginProps,
} from "./shared";

/** 登录方式选项（文案与任务契约逐字一致）。 */
const OAUTH_MODE = "浏览器 OAuth 登录（推荐）";
const PASTE_MODE = "粘贴 JWT / 凭据";
const IMPORT_MODE = "导入已有凭据文件";
const TRAE_MODES = [OAUTH_MODE, PASTE_MODE, IMPORT_MODE] as const;

/** 轮询间隔（与旧 Trae OAuth 弹窗一致：1500ms）。 */
const POLL_INTERVAL_MS = 1500;

/**
 * 前端独立超时（秒）。与旧弹窗一致：后端 300s 超时 + 10s 余量，
 * 让后端先裁决、前端再兜底，避免界面干等。
 */
const OAUTH_FRONTEND_TIMEOUT_MS = 310_000;

/** OAuth 成功后采集到的账号摘要（用于完成态展示与主按钮关闭）。 */
interface CollectedAccount {
  name: string;
  userId: string;
}

/** scope（trae-cn / trae-global）→ Trae 变体（cn / global）。 */
function traeVariantOf(scope: string): TraeVariantId {
  return regionOfScope(scope) as TraeVariantId;
}

export function TraeLogin(props: RealLoginProps) {
  const { agent, relogin, initialScope, initialName, onBack, onClose, onChanged } = props;

  // —— 表单状态 ——
  const [scope, setScope] = useState<string>(() =>
    initialScope && agent.accountScopes.includes(initialScope) ? initialScope : "",
  );
  const [mode, setMode] = useState<string>(OAUTH_MODE);
  const [email, setEmail] = useState<string>(initialName ?? "");
  const [note, setNote] = useState("");
  const [token, setToken] = useState("");
  /** 框架级错误（作用域 / 邮箱 / JWT / 导入等校验与写操作失败），由 AgentLoginFrame 渲染。 */
  const [error, setError] = useState("");
  const [testNotice, setTestNotice] = useState<{ ok: boolean; text: string } | null>(null);

  // —— OAuth 会话状态 ——
  const [loginId, setLoginId] = useState<string | null>(null);
  const [uri, setUri] = useState("");
  const [port, setPort] = useState<number | null>(null);
  const [expiresIn, setExpiresIn] = useState<number | null>(null);
  /** OAuth 轮询 / 超时终态错误（与 collected 互斥）。 */
  const [oauthError, setOauthError] = useState("");
  const [collected, setCollected] = useState<CollectedAccount | null>(null);
  const [starting, setStarting] = useState(false);
  const [saving, setSaving] = useState(false);
  const [callbackUrl, setCallbackUrl] = useState("");
  const [callbackBusy, setCallbackBusy] = useState(false);
  const [callbackError, setCallbackError] = useState("");
  const [launching, setLaunching] = useState(false);
  const [launchNote, setLaunchNote] = useState("");

  // —— refs：定时器回调 / effect 重跑里必须读到最新值 ——
  const loginIdRef = useRef<string | null>(null);
  const authLabelRef = useRef<string | null>(null);
  /** 终态封堵：success / error / 超时 / 主动 abort 后置 true，轮询绝不再发第二次。 */
  const settledRef = useRef(false);
  const noteRef = useRef(note);
  const scopeRef = useRef(scope);
  const onChangedRef = useRef(onChanged);
  const mountedRef = useRef(true);
  /** 操作代际：关闭 / 重选 / 切 scope / 切 mode / 重试时递增，旧 await 链失效。 */
  const opSeqRef = useRef(0);

  useEffect(() => {
    noteRef.current = note;
  }, [note]);
  useEffect(() => {
    scopeRef.current = scope;
  }, [scope]);
  useEffect(() => {
    onChangedRef.current = onChanged;
  }, [onChanged]);

  // —— 轮询 OAuth 结果（依赖只有 loginId；回调走 ref，避免父级内联函数引用变化重跑） ——
  useEffect(() => {
    if (!loginId) return;
    if (settledRef.current) return;
    let cancelled = false;
    let timer: number | undefined;

    const poll = async () => {
      if (cancelled || settledRef.current) return;
      try {
        const res = await api.traeOAuthStatus(loginId);
        if (cancelled || settledRef.current) return;
        if (res.done) {
          // 先落定再改界面：终态会话后端已摘除，此后任何 effect 重跑都不会再轮询。
          settledRef.current = true;
          void closeAuthPage(authLabelRef.current);
          authLabelRef.current = null;
          if (res.account) {
            const account = res.account;
            setCollected({ name: account.name || account.userId, userId: account.userId });
            const remark = noteRef.current.trim();
            if (remark) {
              try {
                await api.traeSetAccountRemark(account.userId, remark, traeVariantOf(scopeRef.current));
              } catch {
                /* 备注写入失败不回滚「登录成功」这一事实 */
              }
            }
            notifyChanged(onChangedRef.current);
          } else {
            setOauthError(res.error || "Trae 授权失败，请重试。");
          }
          return;
        }
        timer = window.setTimeout(poll, POLL_INTERVAL_MS);
      } catch (e) {
        // 传输层异常：同样落终态，避免无限重试。
        if (cancelled || settledRef.current) return;
        settledRef.current = true;
        setOauthError(api.asError(e));
      }
    };

    void poll();
    return () => {
      cancelled = true;
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [loginId]);

  // —— 前端独立超时：到点落 error 终态并停轮询，重试入口随之出现 ——
  useEffect(() => {
    if (!loginId || collected) return;
    const timer = window.setTimeout(() => {
      if (settledRef.current) return;
      settledRef.current = true;
      const label = authLabelRef.current;
      authLabelRef.current = null;
      void closeAuthPage(label);
      setOauthError("授权等待超时，请重新发起授权。");
    }, OAUTH_FRONTEND_TIMEOUT_MS);
    return () => window.clearTimeout(timer);
  }, [loginId, collected]);

  // —— 卸载清理：未完成会话 cancel + 关授权窗；成功 / 错误终态后端已摘除，不再 cancel ——
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      opSeqRef.current += 1;
      const id = loginIdRef.current;
      if (id && !settledRef.current) {
        void api.traeOAuthCancel(id).catch(() => {
          /* 取消失败不阻断卸载：后端会话有超时兜底 */
        });
      }
      void closeAuthPage(authLabelRef.current);
    };
  }, []);

  /**
   * 中止当前 OAuth 会话（关闭抽屉 / 重选 Agent / 切作用域 / 切登录方式时调用）。
   * 未完成才 cancel；无论是否 cancel 都关闭授权窗并清空会话状态、停止轮询。
   */
  async function abortOAuthSession() {
    opSeqRef.current += 1;
    const id = loginIdRef.current;
    const label = authLabelRef.current;
    const wasSettled = settledRef.current;
    loginIdRef.current = null;
    authLabelRef.current = null;
    settledRef.current = true;
    setLoginId(null);
    setUri("");
    setPort(null);
    setExpiresIn(null);
    setOauthError("");
    setCollected(null);
    setCallbackUrl("");
    setCallbackError("");
    setCallbackBusy(false);
    setLaunchNote("");
    setLaunching(false);
    setSaving(false);
    // 先关授权窗，再等待后端 cancel；避免关闭抽屉时窗口因 await 停留。
    void closeAuthPage(label);
    if (id && !wasSettled) {
      try {
        await api.traeOAuthCancel(id);
      } catch {
        /* 取消失败吞掉：后端会话有超时兜底，不阻断切换 / 关闭 */
      }
    }
  }

  /** 发起 OAuth：校验 scope → start → 保存会话 → 关旧窗 → 开新授权页。 */
  async function startOAuth() {
    if (!scope || !agent.accountScopes.includes(scope)) {
      const msg = "请先显式选择所属区域 / 作用域";
      setError(msg);
      toast.error(msg);
      return;
    }
    const seq = ++opSeqRef.current;
    const variant = traeVariantOf(scope);
    // 重试 / 失败后重新发起：无论旧会话是否已落前端终态，都 best-effort cancel 释放端口。
    const oldId = loginIdRef.current;
    loginIdRef.current = null;
    if (oldId) {
      try {
        await api.traeOAuthCancel(oldId);
      } catch {
        /* 取消失败不阻断重试：后端会话有超时兜底 */
      }
    }
    if (!mountedRef.current || seq !== opSeqRef.current) return;
    setError("");
    setOauthError("");
    setCollected(null);
    setCallbackError("");
    setLaunchNote("");
    setStarting(true);
    settledRef.current = false;
    try {
      const res = await api.traeOAuthStart(variant);
      if (!mountedRef.current || seq !== opSeqRef.current) {
        void api.traeOAuthCancel(res.loginId).catch(() => {});
        return;
      }
      loginIdRef.current = res.loginId;
      setLoginId(res.loginId);
      setUri(res.verificationUri);
      setPort(res.port);
      setExpiresIn(res.expiresIn ?? null);
      // 每次发起都开新窗：先关掉上一轮残留的授权窗。
      const oldLabel = authLabelRef.current;
      authLabelRef.current = null;
      if (oldLabel) void closeAuthPage(oldLabel);
      void openAuthPage(`trae-${variant}`, res.verificationUri)
        .then((label) => {
          if (!mountedRef.current || seq !== opSeqRef.current) {
            void closeAuthPage(label);
            return;
          }
          authLabelRef.current = label;
        })
        .catch(() => {
          /* 开窗失败不是登录失败：链接与二维码在面板里，远程部署照常可用 */
        });
    } catch (e) {
      if (!mountedRef.current || seq !== opSeqRef.current) return;
      const msg = api.asError(e);
      setOauthError(msg);
      toast.error(msg);
    } finally {
      if (mountedRef.current) setStarting(false);
    }
  }

  /** 失败 / 超时后重试：先 cancel 旧 loginId 释放端口，再重新 start。 */
  async function retryOAuth() {
    opSeqRef.current += 1;
    const oldId = loginIdRef.current;
    const oldLabel = authLabelRef.current;
    loginIdRef.current = null;
    authLabelRef.current = null;
    if (oldLabel) void closeAuthPage(oldLabel);
    if (oldId) {
      try {
        await api.traeOAuthCancel(oldId);
      } catch {
        /* 取消失败不阻断重试：后端会话有超时兜底 */
      }
    }
    if (!mountedRef.current) return;
    settledRef.current = false;
    setLoginId(null);
    setUri("");
    setPort(null);
    setExpiresIn(null);
    setOauthError("");
    setCollected(null);
    setCallbackUrl("");
    setCallbackError("");
    setLaunchNote("");
    await startOAuth();
  }

  /** 手工提交回调链接（远程部署：回调打不回本机端口时的备用路径）。 */
  async function submitCallback() {
    const id = loginIdRef.current;
    if (!id) return;
    const seq = opSeqRef.current;
    const url = callbackUrl.trim();
    if (!url) {
      setCallbackError("请粘贴授权页地址栏中的完整回调链接。");
      return;
    }
    setCallbackBusy(true);
    setCallbackError("");
    try {
      const account = await api.traeOAuthSubmitCallback(id, url);
      settledRef.current = true;
      const label = authLabelRef.current;
      authLabelRef.current = null;
      if (label) void closeAuthPage(label);
      loginIdRef.current = null;
      const remark = noteRef.current.trim();
      if (remark) {
        try {
          await api.traeSetAccountRemark(account.userId, remark, traeVariantOf(scopeRef.current));
        } catch {
          /* 备注失败不影响登录成功 */
        }
      }
      // 不管抽屉是否已关闭，账号都已写入凭据库：必须通知父级刷新。
      notifyChanged(onChangedRef.current);
      if (!mountedRef.current || seq !== opSeqRef.current) return;
      setCollected({ name: account.name || account.userId, userId: account.userId });
      setLoginId(null);
      setUri("");
      setPort(null);
      setExpiresIn(null);
    } catch (e) {
      if (!mountedRef.current) return;
      setCallbackError(api.asError(e));
    } finally {
      if (mountedRef.current) setCallbackBusy(false);
    }
  }

  /** 启动当前变体的 Trae 客户端（无回调端口 = 取设备凭证阶段失败时的前置动作）。 */
  async function launchClient() {
    if (!scope) return;
    const variant = traeVariantOf(scope);
    setLaunching(true);
    setLaunchNote("");
    try {
      await api.launchTraeClient(variant);
      setLaunchNote(
        `已启动 Trae 客户端（${variant === "cn" ? "国内版" : "国际版"}）；请在客户端完成登录后，回到这里重新发起授权。`,
      );
    } catch (e) {
      setLaunchNote(api.asError(e));
    } finally {
      setLaunching(false);
    }
  }

  function handleScopeChange(next: string) {
    void abortOAuthSession();
    setScope(next);
    setError("");
    setTestNotice(null);
  }

  function handleModeChange(next: string) {
    void abortOAuthSession();
    setMode(next);
    setError("");
    setTestNotice(null);
  }

  function handleBack() {
    void abortOAuthSession();
    onBack();
  }

  function handleClose() {
    void abortOAuthSession();
    onClose();
  }

  /** 主按钮（添加账号 / 完成）。 */
  function handlePrimary() {
    if (saving) return;
    if (mode === OAUTH_MODE) {
      if (collected) {
        toast.success(`Trae 账号已添加：${collected.name}`);
        onClose();
        return;
      }
      if (loginId && !oauthError) {
        toast.info("请先在新打开的授权页完成登录");
        return;
      }
      // 未开始（或失败 / 超时后）→ 发起 OAuth；旧会话由 startOAuth 统一 cancel。
      void startOAuth();
      return;
    }

    if (!scope || !agent.accountScopes.includes(scope)) {
      const msg = "请先显式选择所属区域 / 作用域";
      setError(msg);
      toast.error(msg);
      return;
    }
    const variant = traeVariantOf(scope);

    if (mode === PASTE_MODE) {
      const mail = email.trim();
      if (!looksLikeEmail(mail)) {
        const msg = "请填写有效邮箱";
        setError(msg);
        toast.error(msg);
        return;
      }
      const jwt = token.trim();
      if (!jwt) {
        const msg = "请填写 JWT / 凭据";
        setError(msg);
        toast.error(msg);
        return;
      }
      setSaving(true);
      setError("");
      void (async () => {
        try {
          const result = await api.traeAddAccount(
            email.trim() || "Trae 账号",
            token.trim(),
            null,
            variant,
          );
          const remark = note.trim();
          if (remark) {
            try {
              await api.traeSetAccountRemark(result.userId, remark, variant);
            } catch {
              /* 备注失败不阻断添加结果 */
            }
          }
          notifyChanged(onChanged);
          if (!mountedRef.current) return;
          toast.success(`Trae 账号已添加：${email.trim() || "Trae 账号"}`);
          onClose();
        } catch (e) {
          if (!mountedRef.current) return;
          const msg = api.asError(e);
          setError(msg);
          toast.error(msg);
        } finally {
          if (mountedRef.current) setSaving(false);
        }
      })();
      return;
    }

    // IMPORT_MODE：从本机 Trae 客户端导入已有凭据。
    setSaving(true);
    setError("");
    void (async () => {
      try {
        const result = await api.traeImportLocalAccount(variant);
        const remark = note.trim();
        if (remark) {
          try {
            await api.traeSetAccountRemark(result.userId, remark, variant);
          } catch {
            /* 备注失败不阻断导入结果 */
          }
        }
        notifyChanged(onChanged);
        if (!mountedRef.current) return;
        toast.success(`已导入 Trae 账号：${result.name || result.userId}（${result.userId}）`);
        onClose();
      } catch (e) {
        if (!mountedRef.current) return;
        const msg = api.asError(e);
        setError(msg);
        toast.error(msg);
      } finally {
        if (mountedRef.current) setSaving(false);
      }
    })();
  }

  /** 测通：只做本地校验与真实状态提示，不伪造 200 / 网络结果。 */
  function handleTest() {
    if (!scope || !agent.accountScopes.includes(scope)) {
      const msg = "请先显式选择所属区域 / 作用域";
      setError(msg);
      setTestNotice({ ok: false, text: msg });
      toast.error(msg);
      return;
    }
    const variant = traeVariantOf(scope);

    if (mode === OAUTH_MODE) {
      if (collected) {
        setTestNotice({
          ok: true,
          text: `Trae 授权已完成：${collected.name}（${collected.userId}），点击「添加账号」完成写入。`,
        });
        return;
      }
      if (loginId && !oauthError) {
        setTestNotice({ ok: false, text: "授权进行中：请先在新打开的授权页完成登录。" });
        return;
      }
      // 未开始（或失败后）可直接发起真实 OAuth。
      void startOAuth();
      setTestNotice({ ok: true, text: "已发起 Trae 浏览器授权，请在新打开的页面完成登录。" });
      return;
    }

    if (mode === PASTE_MODE) {
      const mail = email.trim();
      if (!looksLikeEmail(mail)) {
        const msg = "请填写有效邮箱";
        setError(msg);
        setTestNotice({ ok: false, text: msg });
        toast.error(msg);
        return;
      }
      if (!token.trim()) {
        const msg = "请填写 JWT / 凭据";
        setError(msg);
        setTestNotice({ ok: false, text: msg });
        toast.error(msg);
        return;
      }
      setTestNotice({
        ok: true,
        text: "预检通过：邮箱与 JWT / 凭据已填写，点击「添加账号」写入本机凭据库。",
      });
      return;
    }

    // IMPORT_MODE
    setTestNotice({
      ok: true,
      text: `预检通过：将从本机 Trae 客户端导入${variant === "cn" ? "国内版" : "国际版"}账号。`,
    });
  }

  const oauthActive = Boolean(loginId) && !collected;

  return (
    <AgentLoginFrame
      agent={agent}
      relogin={relogin}
      hint="Trae：支持浏览器 OAuth 登录（可手工粘贴回调链接）、粘贴 JWT / 凭据，或从本机客户端导入已有凭据文件；国内版与国际版账号库互不混用。"
      scope={scope}
      onScopeChange={handleScopeChange}
      onBack={handleBack}
      onClose={handleClose}
      testNotice={testNotice}
      error={error}
      busy={starting || saving || callbackBusy || launching}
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
          {TRAE_MODES.map((m) => (
            <option key={m} value={m}>
              {m}
            </option>
          ))}
        </select>
      </label>

      {mode !== OAUTH_MODE ? (
        <label className="field">
          <span>JWT / 凭据（仅存本机 keychain）</span>
          <input
            id="acc-token"
            type="password"
            placeholder="粘贴 Trae JWT / 凭据"
            value={token}
            autoComplete="off"
            spellCheck={false}
            onChange={(e) => setToken(e.target.value)}
          />
        </label>
      ) : null}

      <label className="field">
        <span>账号邮箱 / 标识</span>
        <input
          id="acc-email"
          placeholder="name@example.com"
          value={email}
          onChange={(e) => {
            setEmail(e.target.value);
            setError("");
            setTestNotice(null);
          }}
        />
      </label>

      <label className="field">
        <span>备注（可选）</span>
        <input
          id="acc-note"
          placeholder="例如：团队共享号 / 备用号"
          value={note}
          onChange={(e) => setNote(e.target.value)}
        />
      </label>

      {mode === OAUTH_MODE ? (
        <>
          {oauthActive ? (
            <div data-role="trae-oauth-panel" style={{ marginTop: 8 }}>
              <AuthLinkPanel
                url={uri}
                expiresIn={expiresIn}
                status={oauthError ? "expired" : "waiting"}
              >
                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: 6,
                    borderRadius: 11,
                    border: "1px solid var(--border)",
                    background: "var(--card-2, var(--card))",
                    padding: 10,
                  }}
                >
                  <b style={{ fontSize: 12 }}>手工粘贴回调链接</b>
                  <p className="tiny" style={{ margin: 0, color: "var(--muted-foreground)" }}>
                    远程部署 / 浏览器不在本机时，把授权页地址栏整串回调链接粘贴到这里提交。
                  </p>
                  <div style={{ display: "flex", gap: 8 }}>
                    <input
                      id="trae-callback-url"
                      type="text"
                      placeholder="https://trae.ai/authorize?code=…"
                      value={callbackUrl}
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(e) => setCallbackUrl(e.target.value)}
                      style={{ flex: 1, minWidth: 0, fontFamily: "monospace", fontSize: 11 }}
                    />
                    <button
                      type="button"
                      className="btn sm"
                      data-act="trae-oauth-submit-callback"
                      disabled={callbackBusy}
                      onClick={() => void submitCallback()}
                    >
                      {callbackBusy ? "提交中…" : "提交回调链接"}
                    </button>
                  </div>
                  {callbackError ? (
                    <p role="alert" style={{ margin: 0, fontSize: 11, color: "var(--destructive)" }}>
                      {callbackError}
                    </p>
                  ) : null}
                </div>
              </AuthLinkPanel>

              {oauthError ? (
                <div className="notice bad" role="alert" data-role="trae-oauth-error" style={{ marginTop: 8 }}>
                  {oauthError}
                </div>
              ) : null}

              {oauthError && port === null ? (
                <div style={{ marginTop: 8, display: "flex", flexDirection: "column", gap: 6 }}>
                  <button
                    type="button"
                    className="btn"
                    data-act="trae-launch-client"
                    disabled={launching}
                    onClick={() => void launchClient()}
                  >
                    {launching ? "正在启动…" : "启动 Trae 客户端"}
                  </button>
                  {launchNote ? (
                    <p className="tiny" data-role="trae-launch-note" style={{ margin: 0 }}>
                      {launchNote}
                    </p>
                  ) : null}
                </div>
              ) : null}

              {oauthError && port !== null ? (
                <p className="tiny" data-role="trae-callback-address" style={{ marginTop: 8, marginBottom: 0 }}>
                  回调地址：<code>http://127.0.0.1:{port}/authorize</code>
                </p>
              ) : null}

              {oauthError ? (
                <button
                  type="button"
                  className="btn"
                  data-act="trae-oauth-retry"
                  disabled={starting}
                  style={{ marginTop: 8 }}
                  onClick={() => void retryOAuth()}
                >
                  {starting ? "正在重新发起…" : "重新发起授权"}
                </button>
              ) : null}
            </div>
          ) : null}

          {collected ? (
            <div className="notice ok" data-role="trae-oauth-collected" style={{ marginTop: 8 }}>
              已完成 Trae 授权：{collected.name}（{collected.userId}）。点击「添加账号」完成写入。
            </div>
          ) : null}

          {!oauthActive && !collected ? (
            <div className="notice" data-role="trae-oauth-idle" style={{ marginTop: 8 }}>
              选择所属区域后点击「添加账号」发起浏览器 OAuth 登录；授权页会自动打开，也可复制链接手动访问。
            </div>
          ) : null}
        </>
      ) : null}
    </AgentLoginFrame>
  );
}
