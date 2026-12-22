// Qoder 真实模式登录组件（第 2 步抽屉内容）。
//
// 三种登录方式（#acc-mode，data-role="add-account-mode"）：
//   1. 浏览器 OAuth 登录（推荐）：qoderOauthStart(scope) → openAuthPage(`qoder-${scope}`) →
//      每 1.5s 轮询 qoderOauthStatus(scope, loginId) → done 后关授权窗、采集账号、
//      可选写备注、notifyChanged；失败落 error 并可重新发起（重发前先关旧授权窗）。
//   2. 粘贴 PAT：校验 scope / 邮箱 / `pt-` 前缀 → qoderImportPat(scope, pat, email)，
//      成功后按 outcome.uid 写备注、notifyChanged、toast 汇总并关闭抽屉。
//   3. 导入已有凭据文件：qoderImportLocal(scope)；imported+updated===0 时展示
//      problems / failed 详情且不关闭抽屉，成功后同样写备注 / 刷新 / 关闭。
//
// Qoder 没有 cancel API：卸载、关闭抽屉、重选 Agent、切换作用域 / 登录方式时，
// 只能关闭授权窗并停止轮询（settled 封堵 + 轮询 effect cleanup）。
//
// 组件只负责 #acc-mode、凭据字段、AuthLinkPanel 与 OAuth 状态区；
// 抽屉壳 / footer（取消 / 测通 / 添加账号）由 AgentLoginFrame 统一提供。

import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import { AuthLinkPanel } from "@/components/auth-link-panel";
import * as api from "@/lib/api";
import { closeAuthPage, openAuthPage } from "@/lib/auth-open";
import type { Scope } from "@/lib/scope";

import { AgentLoginFrame } from "./AgentLoginFrame";
import {
  looksLikeEmail,
  notifyChanged,
  type RealLoginProps,
} from "./shared";

/** 登录方式选项（文案与任务契约逐字一致）。 */
const OAUTH_MODE = "浏览器 OAuth 登录（推荐）";
const PAT_MODE = "粘贴 PAT";
const IMPORT_MODE = "导入已有凭据文件";
const QODER_MODES = [OAUTH_MODE, PAT_MODE, IMPORT_MODE] as const;

/** 轮询间隔（与旧 QoderOAuthDialog 同值：1500ms）。 */
const POLL_INTERVAL_MS = 1500;

const SCOPE_REQUIRED = "请先显式选择所属区域 / 作用域";
const EMAIL_INVALID = "请填写有效邮箱";
const PAT_PREFIX_INVALID = "PAT 应以 pt- 开头";
const OAUTH_WAITING_HINT = "请先在新打开的授权页完成登录";

const QODER_HINT =
  "Qoder：推荐使用浏览器 OAuth 登录（国内版 / 国际版需先选择对应作用域）；也可粘贴以 pt- 开头的 PAT，或从本机已登录的 Qoder 客户端导入凭据。凭据仅保存在本机。";

/** OAuth 成功后采集到的账号摘要（用于完成态展示与主按钮关闭）。 */
interface CollectedAccount {
  name: string;
  uid: string;
}

/** 把导入结果里的逐来源问题 / 失败明细拼成可展示文案。 */
function importDetail(outcome: api.QoderImportOutcome): string {
  const failed = (outcome.failed ?? [])
    .map((item) => item.error)
    .filter(Boolean)
    .join("；");
  const problems = (outcome.problems ?? [])
    .map((problem) => `${problem.label}：${problem.detail || problem.state}`)
    .join("；");
  return [failed, problems].filter(Boolean).join("；");
}

export function QoderLogin(props: RealLoginProps) {
  const { agent, relogin, initialScope, initialName, onBack, onClose, onChanged } = props;

  // —— 表单状态 ——
  const [scope, setScope] = useState<string>(() =>
    initialScope && agent.accountScopes.includes(initialScope) ? initialScope : "",
  );
  const [mode, setMode] = useState<string>(OAUTH_MODE);
  const [email, setEmail] = useState<string>(initialName ?? "");
  const [note, setNote] = useState<string>("");
  const [token, setToken] = useState<string>("");
  /** 框架级错误（作用域 / 邮箱 / PAT / 导入等校验与写操作失败），由 AgentLoginFrame 渲染。 */
  const [error, setError] = useState<string>("");
  const [testNotice, setTestNotice] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);

  // —— OAuth 会话状态 ——
  const [loginId, setLoginId] = useState<string | null>(null);
  const [uri, setUri] = useState("");
  const [expiresIn, setExpiresIn] = useState<number | null>(null);
  /** OAuth 轮询 / 终态错误（与 collected 互斥）。 */
  const [oauthError, setOauthError] = useState("");
  const [collected, setCollected] = useState<CollectedAccount | null>(null);
  const [starting, setStarting] = useState(false);

  // —— refs：定时器回调 / effect 重跑里必须读到最新值 ——
  const authLabelRef = useRef<string | null>(null);
  /** 终态封堵：success / error / 主动 abort 后置 true，轮询绝不再发第二次。 */
  const settledRef = useRef(false);
  const noteRef = useRef(note);
  const scopeRef = useRef(scope);
  const onChangedRef = useRef(onChanged);
  const mountedRef = useRef(true);
  /** 发起代际：关闭 / 切作用域 / 重发会让旧 start 的 await 结果失效，避免关抽屉后仍开授权窗。 */
  const startSeqRef = useRef(0);

  useEffect(() => {
    noteRef.current = note;
  }, [note]);
  useEffect(() => {
    scopeRef.current = scope;
  }, [scope]);
  useEffect(() => {
    onChangedRef.current = onChanged;
  }, [onChanged]);

  /** 校验当前 scope 是该 Agent 合法的 Scope（agent.accountScopes 内）。 */
  function validScope(): Scope | null {
    if (!scope || !agent.accountScopes.includes(scope)) return null;
    return scope as Scope;
  }

  /** 备注写入：失败只吞掉，不推翻登录 / 导入成功这一事实。 */
  async function writeRemark(scopeValue: Scope, uid: string, remark: string): Promise<void> {
    const value = remark.trim();
    if (!value || !uid) return;
    try {
      await api.qoderSetAccountRemark(scopeValue, uid, value);
    } catch {
      /* 备注写入失败不影响登录 / 导入结果 */
    }
  }

  // —— 轮询 OAuth 结果（依赖只有 loginId；回调走 ref，避免父级内联函数引用变化重跑） ——
  useEffect(() => {
    if (!loginId) return;
    if (settledRef.current) return;
    let cancelled = false;
    let timer: number | undefined;

    const poll = async () => {
      if (cancelled || settledRef.current) return;
      try {
        const res = await api.qoderOauthStatus(scopeRef.current as Scope, loginId);
        if (cancelled || settledRef.current) return;
        if (res.done) {
          // 先落定再改界面：终态后任何 effect 重跑都不会再轮询。
          settledRef.current = true;
          void closeAuthPage(authLabelRef.current);
          authLabelRef.current = null;
          if (res.result) {
            const result = res.result;
            // 展示名走唯一回落链：nickname || name || uid；uid 保留用于写备注。
            const name = result.nickname || result.name || result.uid || "";
            const uid = result.uid;
            setCollected({ name, uid });
            await writeRemark(scopeRef.current as Scope, uid, noteRef.current);
            if (cancelled) return;
            notifyChanged(onChangedRef.current);
          } else {
            setOauthError(res.error || "Qoder 授权失败，请重新发起。");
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
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loginId]);

  // —— 卸载清理：关闭授权窗（Qoder 无 cancel API；轮询由 effect cleanup 停止） ——
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      startSeqRef.current += 1;
      void closeAuthPage(authLabelRef.current);
      authLabelRef.current = null;
    };
  }, []);

  /**
   * 中止当前 OAuth 会话（关闭抽屉 / 重选 Agent / 切作用域 / 切登录方式时调用）。
   * Qoder 没有 cancel API：置 settled 封堵旧轮询、清空 loginId 触发 effect cleanup，
   * 并关闭授权窗。
   */
  function abortOAuthSession() {
    startSeqRef.current += 1;
    const label = authLabelRef.current;
    authLabelRef.current = null;
    settledRef.current = true;
    setLoginId(null);
    setUri("");
    setExpiresIn(null);
    setOauthError("");
    setCollected(null);
    setStarting(false);
    void closeAuthPage(label);
  }

  /** 发起 OAuth：校验 scope → 关旧窗 → start → 保存会话 → 开新授权页。 */
  async function startOAuth() {
    const scopeValue = validScope();
    if (!scopeValue) {
      setError(SCOPE_REQUIRED);
      toast.error(SCOPE_REQUIRED);
      return;
    }
    setError("");
    setOauthError("");
    setCollected(null);
    settledRef.current = false;
    const seq = ++startSeqRef.current;
    setStarting(true);
    // 每次发起都开新窗：重新发起前先关掉上一轮残留的授权窗。
    void closeAuthPage(authLabelRef.current);
    authLabelRef.current = null;
    try {
      const res = await api.qoderOauthStart(scopeValue);
      if (!mountedRef.current || seq !== startSeqRef.current) return;
      // 授权 URL 由后端构造，前端只负责打开；开窗失败不视为登录失败（面板里仍有链接 / 二维码）。
      // 先拿到窗口 label 再落会话状态，保证轮询 done 关窗时凭据已就绪。
      let label: string | null = null;
      try {
        label = await openAuthPage(`qoder-${scopeValue}`, res.verificationUri);
      } catch {
        label = null;
      }
      if (!mountedRef.current || seq !== startSeqRef.current) {
        if (label) void closeAuthPage(label);
        return;
      }
      authLabelRef.current = label;
      setLoginId(res.loginId);
      setUri(res.verificationUri);
      setExpiresIn(res.expiresIn ?? null);
    } catch (e) {
      if (!mountedRef.current || seq !== startSeqRef.current) return;
      const msg = api.asError(e);
      setOauthError(msg);
      toast.error(msg);
    } finally {
      if (mountedRef.current) setStarting(false);
    }
  }

  /** 粘贴 PAT 导入。 */
  async function submitPat() {
    const scopeValue = validScope();
    if (!scopeValue) {
      setError(SCOPE_REQUIRED);
      toast.error(SCOPE_REQUIRED);
      return;
    }
    const mail = email.trim();
    if (!looksLikeEmail(mail)) {
      setError(EMAIL_INVALID);
      toast.error(EMAIL_INVALID);
      return;
    }
    const pat = token.trim();
    if (!pat || !pat.startsWith("pt-")) {
      setError(PAT_PREFIX_INVALID);
      toast.error(PAT_PREFIX_INVALID);
      return;
    }
    setBusy(true);
    setError("");
    try {
      const outcome = await api.qoderImportPat(scopeValue, pat, mail || undefined);
      const imported = outcome.imported ?? 0;
      const updated = outcome.updated ?? 0;
      if (imported + updated === 0) {
        const detail = importDetail(outcome);
        setError(detail || "PAT 导入失败，请检查 PAT 后重试");
        if ((outcome.failed ?? []).length > 0) {
          toast.error(detail || "PAT 导入失败");
        } else {
          toast.message("PAT 未导入任何账号", { description: detail || undefined });
        }
        return;
      }
      await writeRemark(scopeValue, outcome.uid ?? "", note);
      notifyChanged(onChangedRef.current);
      toast.success(`Qoder PAT 导入完成：新增 ${imported} 条，更新 ${updated} 条`);
      onClose();
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setBusy(false);
    }
  }

  /** 从本机 Qoder 客户端导入已有凭据。 */
  async function submitImportLocal() {
    const scopeValue = validScope();
    if (!scopeValue) {
      setError(SCOPE_REQUIRED);
      toast.error(SCOPE_REQUIRED);
      return;
    }
    setBusy(true);
    setError("");
    try {
      const outcome = await api.qoderImportLocal(scopeValue);
      const imported = outcome.imported ?? 0;
      const updated = outcome.updated ?? 0;
      if (imported + updated === 0) {
        // 没导到东西时把逐来源问题 / 失败明细带上，且不关闭抽屉。
        const detail = importDetail(outcome);
        setError(detail || "未从本机导入到 Qoder 账号");
        if ((outcome.failed ?? []).length > 0) {
          toast.error(detail || "本机凭据导入失败");
        } else {
          toast.message("未从本机导入到 Qoder 账号", { description: detail || undefined });
        }
        return;
      }
      await writeRemark(scopeValue, outcome.uid ?? "", note);
      notifyChanged(onChangedRef.current);
      toast.success(`Qoder 导入完成：新增 ${imported} 条，更新 ${updated} 条`);
      onClose();
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setBusy(false);
    }
  }

  function handleScopeChange(next: string) {
    abortOAuthSession();
    setScope(next);
    setError("");
    setTestNotice(null);
  }

  function handleModeChange(next: string) {
    abortOAuthSession();
    setMode(next);
    setError("");
    setTestNotice(null);
    setToken("");
  }

  function handleBack() {
    abortOAuthSession();
    onBack();
  }

  function handleClose() {
    abortOAuthSession();
    onClose();
  }

  /** 主按钮（添加账号 / 完成）。 */
  function handlePrimary() {
    if (mode === OAUTH_MODE) {
      if (collected) {
        toast.success(`Qoder 账号登录成功：${collected.name}`);
        onClose();
        return;
      }
      if (loginId && !oauthError) {
        toast.info(OAUTH_WAITING_HINT);
        return;
      }
      // 未开始（或失败 / 超时后）→ 发起 OAuth。
      void startOAuth();
      return;
    }

    if (mode === PAT_MODE) {
      void submitPat();
      return;
    }
    void submitImportLocal();
  }

  /** 测通：只做本地校验与真实状态提示，不伪造网络 200。 */
  function handleTest() {
    const scopeValue = validScope();
    if (!scopeValue) {
      const msg = SCOPE_REQUIRED;
      setError(msg);
      setTestNotice({ ok: false, text: msg });
      return;
    }

    if (mode === OAUTH_MODE) {
      if (collected) {
        setTestNotice({
          ok: true,
          text: `Qoder 授权已完成：${collected.name}（${collected.uid}），点击「添加账号」完成写入。`,
        });
        return;
      }
      if (loginId && !oauthError) {
        setTestNotice({ ok: false, text: "OAuth 登录进行中：请先在新打开的授权页完成登录。" });
        return;
      }
      // 未开始（或失败后）只提示可启动，不在「测通」里发起网络请求。
      setTestNotice({
        ok: true,
        text: "OAuth 可启动：点击「添加账号」发起浏览器授权；测通不发起网络请求。",
      });
      return;
    }

    if (mode === PAT_MODE) {
      const mail = email.trim();
      if (!looksLikeEmail(mail)) {
        const msg = EMAIL_INVALID;
        setError(msg);
        setTestNotice({ ok: false, text: msg });
        return;
      }
      const pat = token.trim();
      if (!pat || !pat.startsWith("pt-")) {
        const msg = PAT_PREFIX_INVALID;
        setError(msg);
        setTestNotice({ ok: false, text: msg });
        return;
      }
      setTestNotice({
        ok: true,
        text: "PAT 格式预检通过（未发起网络请求）；点击「添加账号」执行导入。",
      });
      return;
    }

    // IMPORT_MODE：scope 合法即给提示，真正导入由主按钮执行。
    setTestNotice({
      ok: true,
      text: "作用域已选择：点击「添加账号」将从本机 Qoder 客户端导入凭据。",
    });
  }

  const oauthActive = Boolean(loginId) && !collected;

  return (
    <AgentLoginFrame
      agent={agent}
      relogin={relogin}
      hint={QODER_HINT}
      scope={scope}
      onScopeChange={handleScopeChange}
      onBack={handleBack}
      onClose={handleClose}
      testNotice={testNotice}
      error={error}
      busy={busy || starting}
      onPrimary={handlePrimary}
      onTest={handleTest}
      testDisabled={busy || starting}
    >
      <label className="field">
        <span>登录方式</span>
        <select
          id="acc-mode"
          data-role="add-account-mode"
          value={mode}
          onChange={(e) => handleModeChange(e.target.value)}
        >
          {QODER_MODES.map((m) => (
            <option key={m} value={m}>
              {m}
            </option>
          ))}
        </select>
      </label>

      {mode !== OAUTH_MODE ? (
        <label className="field">
          <span>
            {mode === PAT_MODE
              ? "PAT（以 pt- 开头，仅保存在本机凭据库）"
              : "凭据文件路径（可选）"}
          </span>
          <input
            id="acc-token"
            type={mode === PAT_MODE ? "password" : "text"}
            autoComplete="off"
            spellCheck={false}
            placeholder={mode === PAT_MODE ? "pt-..." : "留空则自动探测本机 Qoder 客户端"}
            value={token}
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
            <div data-role="qoder-oauth-panel" style={{ marginTop: 8 }}>
              <AuthLinkPanel
                url={uri}
                expiresIn={expiresIn}
                status={error || oauthError ? "expired" : "waiting"}
              />
              {oauthError ? (
                <div className="notice bad" role="alert" data-role="qoder-oauth-error" style={{ marginTop: 8 }}>
                  {oauthError}
                </div>
              ) : null}
            </div>
          ) : null}

          {collected ? (
            <div className="notice ok" data-role="qoder-oauth-collected" style={{ marginTop: 8 }}>
              已采集 Qoder 账号：{collected.name}（uid：{collected.uid}）。点击「添加账号」完成登录。
            </div>
          ) : null}

          {!oauthActive && !collected ? (
            <div className="notice" data-role="qoder-oauth-idle" style={{ marginTop: 8 }}>
              选择所属区域后点击「添加账号」发起浏览器 OAuth 登录；授权页会自动打开，也可复制链接手动访问。
            </div>
          ) : null}
        </>
      ) : null}
    </AgentLoginFrame>
  );
}
