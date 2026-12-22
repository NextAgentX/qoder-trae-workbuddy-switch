// 外部三平台（豆包 / Loomy / 小浣熊）真实模式第 2 步登录组件。
//
// 与 AgentLoginFrame（统一抽屉壳）配合：本组件只负责
//   - #acc-mode（data-role="add-account-mode"）各平台真实登录方式切换；
//   - 各方式的字段（#acc-email / #acc-token / #acc-refresh-token / #loomy-code）；
//   - 豆包应用内浏览器收割、Loomy 短信验证码、小浣熊网页授权轮询三条真实链路；
//   - 结果 / 错误 / 测通预检，以及卸载 / 关闭 / 返回 / 切模式时的资源清理。
//
// 约束：
//   - 不伪造真实网络 200：测通只做本地校验与「将打开…」预检，不调用写接口；
//   - #acc-note 后端无 remark 接口，保留输入但不随任何请求提交；
//   - 所有 hooks 在 return 之前；轮询 / 倒计时 / 应用内窗 label 均有清理，避免卸载后 setState。

import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { closeAuthPage, openAuthPage } from "@/lib/auth-open";
import { AuthLinkPanel } from "@/components/auth-link-panel";

import { AgentLoginFrame } from "./AgentLoginFrame";
import { looksLikeEmail, notifyChanged, type LoginNotice, type RealLoginProps } from "./shared";

/** 豆包三种真实方式（文案与原型 / 任务约定一致）。 */
const DOUBAO_WEBVIEW = "应用内浏览器登录（推荐）";
const DOUBAO_PASTE = "粘贴 Cookie";
const DOUBAO_LOCAL = "从本机豆包客户端导入";

/** Loomy 两种真实方式。 */
const LOOMY_SMS = "短信验证码登录（推荐）";
const LOOMY_LOCAL = "从本机 Loomy 客户端导入";

/** 小浣熊两种真实方式。 */
const RACCOON_WEB = "网页授权登录（推荐）";
const RACCOON_PASTE = "粘贴 xhx_token / Cookie";

const MODE_OPTIONS: Record<"doubao" | "loomy" | "raccoon", string[]> = {
  doubao: [DOUBAO_WEBVIEW, DOUBAO_PASTE, DOUBAO_LOCAL],
  loomy: [LOOMY_SMS, LOOMY_LOCAL],
  raccoon: [RACCOON_WEB, RACCOON_PASTE],
};

const RACCOON_POLL_INTERVAL_MS = 1500;

type Platform = "doubao" | "loomy" | "raccoon";

function platformOf(agentId: string): Platform {
  if (agentId === "loomy") return "loomy";
  if (agentId === "raccoon") return "raccoon";
  return "doubao";
}

function defaultModeOf(platform: Platform): string {
  return MODE_OPTIONS[platform][0];
}

/** 单作用域自动选中；initialScope 合法时沿用，否则唯一作用域兜底，多作用域留空显式选择。 */
function initialScopeOf(agent: RealLoginProps["agent"], initialScope?: string): string {
  if (initialScope && agent.accountScopes.includes(initialScope)) return initialScope;
  return agent.accountScopes.length === 1 ? agent.accountScopes[0] : "";
}

export function ExternalLogin(props: RealLoginProps) {
  const { agent, relogin, initialScope, initialName, onBack, onClose, onChanged } = props;
  const platform = platformOf(agent.id);

  const [scope, setScope] = useState<string>(() => initialScopeOf(agent, initialScope));
  const [mode, setMode] = useState<string>(() => defaultModeOf(platform));
  const [email, setEmail] = useState<string>(initialName ?? "");
  const [note, setNote] = useState<string>("");
  const [credential, setCredential] = useState<string>("");
  const [refreshCredential, setRefreshCredential] = useState<string>("");

  /* Loomy 短信验证码 */
  const [phone, setPhone] = useState<string>(initialName ?? "");
  const [smsCode, setSmsCode] = useState<string>("");
  const [msgid, setMsgid] = useState<string>("");
  const [cooldown, setCooldown] = useState<number>(0);
  const [sendingCode, setSendingCode] = useState<boolean>(false);

  /* 通用进行中 / 错误 / 测通提示 */
  const [busy, setBusy] = useState<boolean>(false);
  const [error, setError] = useState<string>("");
  const [testNotice, setTestNotice] = useState<LoginNotice | null>(null);

  /* 豆包应用内浏览器：窗口 label 与「已打开」态（打开后主按钮变为收割）。 */
  const [webviewOpened, setWebviewOpened] = useState<boolean>(false);
  const [webviewLabel, setWebviewLabel] = useState<string | null>(null);
  const doubaoLabelRef = useRef<string | null>(null);

  /* 小浣熊网页授权：loginId / 授权页 / 轮询句柄与终态标记。 */
  const [raccoonLogin, setRaccoonLogin] = useState<{
    loginId: string;
    authorizeUrl: string;
    expiresIn: number;
  } | null>(null);
  const raccoonLoginIdRef = useRef<string | null>(null);
  const raccoonAuthLabelRef = useRef<string | null>(null);
  const raccoonTerminalRef = useRef<boolean>(false);
  const pollTimerRef = useRef<number | null>(null);
  const pollSeqRef = useRef<number>(0);
  /** 小浣熊发起代际：关闭 / 返回 / 切模式会让尚未返回的 start 失效，避免卸载后还开窗轮询。 */
  const startSeqRef = useRef<number>(0);

  const mountedRef = useRef<boolean>(true);

  /* Loomy 发码冷却倒计时：卸载 / 重发时清理 timer。 */
  useEffect(() => {
    if (cooldown <= 0) return;
    const timer = window.setTimeout(() => {
      setCooldown((value) => Math.max(0, value - 1));
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [cooldown]);

  /** 小浣熊授权流程清理：停轮询、关授权窗；尚未终态时取消接收器。幂等。 */
  const teardownRaccoon = (opts: { cancel?: boolean } = {}) => {
    startSeqRef.current += 1;
    pollSeqRef.current += 1;
    if (pollTimerRef.current != null) {
      window.clearTimeout(pollTimerRef.current);
      pollTimerRef.current = null;
    }
    const loginId = raccoonLoginIdRef.current;
    const label = raccoonAuthLabelRef.current;
    raccoonLoginIdRef.current = null;
    raccoonAuthLabelRef.current = null;
    void closeAuthPage(label);
    if (opts.cancel && loginId && !raccoonTerminalRef.current) {
      void api.cancelExternalCreditLogin(loginId).catch(() => {
        /* 取消失败不影响关闭抽屉：接收器会自行过期。 */
      });
    }
    raccoonTerminalRef.current = true;
  };

  /** 豆包应用内窗清理（失败吞掉：关不掉只是留个窗，不影响已收割结果）。 */
  const closeDoubaoWebview = () => {
    const label = doubaoLabelRef.current;
    doubaoLabelRef.current = null;
    if (mountedRef.current) {
      setWebviewLabel(null);
      setWebviewOpened(false);
    }
    if (label) {
      void api.externalLoginWebviewClose(label).catch(() => {
        /* 关窗失败静默 */
      });
    }
  };

  /* 卸载兜底：停轮询 / 关授权窗 / 关豆包应用内窗。 */
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      teardownRaccoon({ cancel: true });
      const label = doubaoLabelRef.current;
      if (label) {
        void api.externalLoginWebviewClose(label).catch(() => {
          /* 卸载清理失败静默 */
        });
      }
    };
    // teardownRaccoon 只依赖 ref 与稳定导入，无需进依赖。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const failValidation = (message: string) => {
    setError(message);
    setTestNotice({ ok: false, text: message });
    toast.error(message);
  };

  const ensureScope = (): boolean => {
    if (scope && agent.accountScopes.includes(scope)) return true;
    failValidation("请先选择所属区域 / 作用域");
    return false;
  };

  const handleModeChange = (next: string) => {
    if (next === mode) return;
    /* 离开进行中的方式：先清理对应外部窗口 / 轮询，再切模式。 */
    if (mode === DOUBAO_WEBVIEW) closeDoubaoWebview();
    if (mode === RACCOON_WEB) teardownRaccoon({ cancel: true });
    setMode(next);
    setError("");
    setTestNotice(null);
    if (next !== DOUBAO_WEBVIEW) {
      setWebviewOpened(false);
      setWebviewLabel(null);
    }
    if (next !== RACCOON_WEB) setRaccoonLogin(null);
  };

  const handleScopeChange = (next: string) => {
    if (next === scope) return;
    if (webviewOpened || doubaoLabelRef.current) closeDoubaoWebview();
    if (raccoonLogin || raccoonLoginIdRef.current) {
      teardownRaccoon({ cancel: true });
      setRaccoonLogin(null);
    }
    setScope(next);
    setError("");
    setTestNotice(null);
  };

  const handleBack = () => {
    closeDoubaoWebview();
    teardownRaccoon({ cancel: true });
    onBack();
  };

  const handleClose = () => {
    closeDoubaoWebview();
    teardownRaccoon({ cancel: true });
    onClose();
  };

  /* ---------------- 豆包 ---------------- */

  const openDoubaoWebview = async () => {
    if (busy) return;
    if (!ensureScope()) return;
    setBusy(true);
    setError("");
    try {
      const opened = await api.externalLoginWebviewOpen("doubao");
      if (!mountedRef.current) {
        // 等待期间抽屉已关闭：立即关掉刚打开的窗，避免遗留。
        void api.externalLoginWebviewClose(opened.label).catch(() => {});
        return;
      }
      doubaoLabelRef.current = opened.label;
      setWebviewLabel(opened.label);
      setWebviewOpened(true);
    } catch (cause) {
      const message = api.asError(cause);
      setError(message);
      toast.error(message);
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  };

  const harvestDoubaoWebview = async () => {
    if (busy) return;
    if (!ensureScope()) return;
    setBusy(true);
    setError("");
    try {
      await api.externalLoginWebviewHarvest("doubao");
      toast.success("豆包登录成功，凭据已收割");
      notifyChanged(onChanged);
      const label = doubaoLabelRef.current;
      doubaoLabelRef.current = null;
      if (mountedRef.current) {
        setWebviewLabel(null);
        setWebviewOpened(false);
      }
      if (label) {
        try {
          await api.externalLoginWebviewClose(label);
        } catch {
          /* 关窗失败不影响收割结果 */
        }
      }
      onClose();
    } catch (cause) {
      const message = api.asError(cause);
      setError(message);
      toast.error(message);
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  };

  const submitDoubaoPaste = async () => {
    if (busy) return;
    if (!ensureScope()) return;
    const mail = email.trim();
    if (!looksLikeEmail(mail)) {
      failValidation("请填写有效邮箱");
      return;
    }
    const cookie = credential.trim();
    if (!cookie) {
      failValidation("请填写 Cookie");
      return;
    }
    setBusy(true);
    setError("");
    try {
      await api.addExternalCreditAccount({
        provider: "doubao",
        name: mail,
        credential: cookie,
      });
      toast.success("豆包账号已添加");
      notifyChanged(onChanged);
      onClose();
    } catch (cause) {
      const message = api.asError(cause);
      setError(message);
      toast.error(message);
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  };

  const importDoubaoLocal = async () => {
    if (busy) return;
    if (!ensureScope()) return;
    setBusy(true);
    setError("");
    try {
      const result = await api.importExternalCreditDoubao();
      if (result.imported) {
        /* 入库成功但余额未验证时后端给 warning：用 warning 提示，不冒充成功。 */
        if (result.warning) toast.warning(result.warning);
        else toast.success("已从本机豆包客户端导入");
        notifyChanged(onChanged);
        onClose();
      } else {
        const message = result.problem || "从本机豆包客户端导入失败";
        setError(message);
        toast.error(message);
      }
    } catch (cause) {
      const message = api.asError(cause);
      setError(message);
      toast.error(message);
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  };

  /* ---------------- Loomy ---------------- */

  const sendLoomyCode = async () => {
    if (busy || sendingCode || cooldown > 0) return;
    const phoneValue = phone.trim();
    if (!phoneValue) {
      failValidation("请填写手机号");
      return;
    }
    setSendingCode(true);
    setError("");
    try {
      const result = await api.sendExternalCreditLoomyCode(phoneValue);
      if (!mountedRef.current) return;
      setMsgid(result.msgid);
      setCooldown(Math.max(1, Math.round((result.cooldownMs || 60_000) / 1000)));
      toast.success("验证码已发送，请查收短信");
    } catch (cause) {
      const message = api.asError(cause);
      setError(message);
      toast.error(message);
    } finally {
      if (mountedRef.current) setSendingCode(false);
    }
  };

  const verifyLoomySms = async () => {
    if (busy) return;
    if (!ensureScope()) return;
    const phoneValue = phone.trim();
    const code = smsCode.trim();
    if (!phoneValue) {
      failValidation("请填写手机号");
      return;
    }
    if (!code) {
      failValidation("请填写短信验证码");
      return;
    }
    if (!msgid) {
      failValidation("请先发送短信验证码");
      return;
    }
    setBusy(true);
    setError("");
    try {
      await api.verifyExternalCreditLoomyCode({ phone: phoneValue, code, msgid });
      toast.success("Loomy 登录成功");
      notifyChanged(onChanged);
      onClose();
    } catch (cause) {
      const message = api.asError(cause);
      setError(message);
      toast.error(message);
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  };

  const importLoomyLocal = async () => {
    if (busy) return;
    if (!ensureScope()) return;
    setBusy(true);
    setError("");
    try {
      const result = await api.importExternalCreditLoomy();
      if (result.imported) {
        toast.success("已从本机 Loomy 客户端导入");
        notifyChanged(onChanged);
        onClose();
      } else {
        const message = result.problem || "从本机 Loomy 客户端导入失败";
        setError(message);
        toast.error(message);
      }
    } catch (cause) {
      const message = api.asError(cause);
      setError(message);
      toast.error(message);
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  };

  /* ---------------- 小浣熊 ---------------- */

  /** 1500ms 轮询授权结果；seq 失效（清理 / 重开）后立即停止后续调度。 */
  const scheduleRaccoonPoll = (loginId: string, seq: number) => {
    pollTimerRef.current = window.setTimeout(() => {
      if (seq !== pollSeqRef.current) return;
      void (async () => {
        let status: api.ExternalCreditLoginStatus;
        try {
          status = await api.pollExternalCreditLogin(loginId);
        } catch (cause) {
          if (seq !== pollSeqRef.current || !mountedRef.current) return;
          const message = api.asError(cause);
          setError(message);
          toast.error(message);
          return;
        }
        if (seq !== pollSeqRef.current || !mountedRef.current) return;

        if (status.status === "pending") {
          scheduleRaccoonPoll(loginId, seq);
          return;
        }

        /* 终态：停止调度并标记，清理时不再 cancel。 */
        pollSeqRef.current += 1;
        pollTimerRef.current = null;
        raccoonTerminalRef.current = true;

        if (status.status === "done") {
          raccoonLoginIdRef.current = null;
          void closeAuthPage(raccoonAuthLabelRef.current);
          raccoonAuthLabelRef.current = null;
          toast.success("小浣熊网页授权成功");
          notifyChanged(onChanged);
          onClose();
          return;
        }
        if (status.status === "canceled") {
          raccoonLoginIdRef.current = null;
          const label = raccoonAuthLabelRef.current;
          raccoonAuthLabelRef.current = null;
          void closeAuthPage(label);
          if (mountedRef.current) setRaccoonLogin(null);
          return;
        }
        const message =
          status.status === "failed" || status.status === "expired"
            ? status.error || "小浣熊授权失败或已过期"
            : "小浣熊授权状态未知";
        setError(message);
        toast.error(message);
      })();
    }, RACCOON_POLL_INTERVAL_MS);
  };

  const startRaccoonWeb = async () => {
    if (busy) return;
    if (!ensureScope()) return;
    // 重发网页授权：先取消旧接收器并关旧窗，避免两个会话叠加。
    if (raccoonLogin || raccoonLoginIdRef.current) {
      teardownRaccoon({ cancel: true });
      setRaccoonLogin(null);
    }
    const seq = ++startSeqRef.current;
    setBusy(true);
    setError("");
    try {
      const started = await api.startExternalCreditLogin();
      if (!mountedRef.current || seq !== startSeqRef.current) {
        void api.cancelExternalCreditLogin(started.loginId).catch(() => {});
        return;
      }
      let label: string | null = null;
      try {
        label = await openAuthPage("external-raccoon", started.authorizeUrl);
      } catch {
        // 开窗失败不代表授权失败：AuthLinkPanel 仍展示链接 / 二维码，并继续轮询。
        label = null;
      }
      if (!mountedRef.current || seq !== startSeqRef.current) {
        if (label) void closeAuthPage(label);
        void api.cancelExternalCreditLogin(started.loginId).catch(() => {});
        return;
      }
      raccoonTerminalRef.current = false;
      raccoonLoginIdRef.current = started.loginId;
      raccoonAuthLabelRef.current = label;
      setRaccoonLogin({
        loginId: started.loginId,
        authorizeUrl: started.authorizeUrl,
        expiresIn: started.expiresIn,
      });
      pollSeqRef.current += 1;
      scheduleRaccoonPoll(started.loginId, pollSeqRef.current);
    } catch (cause) {
      if (!mountedRef.current || seq !== startSeqRef.current) return;
      const message = api.asError(cause);
      setError(message);
      toast.error(message);
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  };

  const submitRaccoonPaste = async () => {
    if (busy) return;
    if (!ensureScope()) return;
    const mail = email.trim();
    if (!looksLikeEmail(mail)) {
      failValidation("请填写有效邮箱");
      return;
    }
    const token = credential.trim();
    if (!token) {
      failValidation("请填写 xhx_token / Cookie");
      return;
    }
    const refresh = refreshCredential.trim();
    setBusy(true);
    setError("");
    try {
      await api.addExternalCreditAccount({
        provider: "raccoon",
        name: mail,
        credential: token,
        ...(refresh ? { refreshCredential: refresh } : {}),
      });
      toast.success("小浣熊账号已添加");
      notifyChanged(onChanged);
      onClose();
    } catch (cause) {
      const message = api.asError(cause);
      setError(message);
      toast.error(message);
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  };

  /* ---------------- 测通预检（不伪造网络 200） ---------------- */

  const handleTest = () => {
    if (!ensureScope()) return;
    setTestNotice(null);

    if (platform === "doubao") {
      if (mode === DOUBAO_WEBVIEW) {
        setTestNotice({
          ok: true,
          text: webviewOpened
            ? "应用内浏览器已打开：在页面完成登录后，点击「我已登录，收割凭据」。"
            : "将打开应用内浏览器登录豆包，点击下方「添加账号」继续。",
        });
        return;
      }
      if (mode === DOUBAO_PASTE) {
        const mail = email.trim();
        if (!looksLikeEmail(mail)) return failValidation("请填写有效邮箱");
        if (!credential.trim()) return failValidation("请填写 Cookie");
        setTestNotice({ ok: true, text: "校验通过：点击「添加账号」提交 Cookie（不会伪造登录结果）。" });
        return;
      }
      setTestNotice({ ok: true, text: "将从本机豆包客户端只读导入登录态，点击下方「添加账号」继续。" });
      return;
    }

    if (platform === "loomy") {
      if (mode === LOOMY_SMS) {
        if (!phone.trim()) return failValidation("请填写手机号");
        if (!smsCode.trim()) return failValidation("请填写短信验证码");
        if (!msgid) return failValidation("请先发送短信验证码");
        setTestNotice({ ok: true, text: "校验通过：点击「添加账号」完成短信登录。" });
        return;
      }
      setTestNotice({ ok: true, text: "将从本机 Loomy 客户端只读导入登录态，点击下方「添加账号」继续。" });
      return;
    }

    /* raccoon */
    if (mode === RACCOON_WEB) {
      setTestNotice({
        ok: true,
        text: raccoonLogin
          ? "网页授权进行中，请在打开的授权页完成登录。"
          : "将打开小浣熊网页授权页，点击下方「添加账号」继续。",
      });
      return;
    }
    const mail = email.trim();
    if (!looksLikeEmail(mail)) return failValidation("请填写有效邮箱");
    if (!credential.trim()) return failValidation("请填写 xhx_token / Cookie");
    setTestNotice({ ok: true, text: "校验通过：点击「添加账号」提交凭据（不会伪造登录结果）。" });
  };

  /* ---------------- 主按钮分发 ---------------- */

  const handlePrimary = () => {
    if (busy) return;
    if (platform === "doubao") {
      if (mode === DOUBAO_WEBVIEW) {
        if (webviewOpened) void harvestDoubaoWebview();
        else void openDoubaoWebview();
        return;
      }
      if (mode === DOUBAO_PASTE) {
        void submitDoubaoPaste();
        return;
      }
      void importDoubaoLocal();
      return;
    }
    if (platform === "loomy") {
      if (mode === LOOMY_SMS) {
        void verifyLoomySms();
        return;
      }
      void importLoomyLocal();
      return;
    }
    if (mode === RACCOON_WEB) {
      void startRaccoonWeb();
      return;
    }
    void submitRaccoonPaste();
  };

  const primaryLabel = (() => {
    if (platform === "doubao") {
      if (mode === DOUBAO_WEBVIEW) return webviewOpened ? "我已登录，收割凭据" : "打开应用内浏览器登录";
      if (mode === DOUBAO_PASTE) return "添加账号";
      return "从本机豆包客户端导入";
    }
    if (platform === "loomy") {
      if (mode === LOOMY_SMS) return "校验并登录";
      return "从本机 Loomy 客户端导入";
    }
    if (mode === RACCOON_WEB) return raccoonLogin ? "重新发起网页授权" : "开始网页授权";
    return "添加账号";
  })();

  const hint =
    platform === "doubao"
      ? "豆包：推荐使用应用内浏览器登录，登录后收割 Cookie；也可粘贴 Cookie 或从本机豆包客户端只读导入。"
      : platform === "loomy"
        ? "Loomy：推荐短信验证码登录；也可从本机 Loomy 客户端只读导入登录态。"
        : "小浣熊：推荐网页授权登录；也可粘贴 xhx_token / Cookie（可选 refresh token）。";

  return (
    <AgentLoginFrame
      agent={agent}
      relogin={relogin}
      hint={hint}
      scope={scope}
      onScopeChange={handleScopeChange}
      onBack={handleBack}
      onClose={handleClose}
      testNotice={testNotice}
      error={error}
      busy={busy}
      primaryLabel={primaryLabel}
      onPrimary={handlePrimary}
      onTest={handleTest}
    >
      <label className="field">
        <span>登录方式</span>
        <select
          id="acc-mode"
          data-role="add-account-mode"
          value={mode}
          onChange={(event) => handleModeChange(event.target.value)}
        >
          {MODE_OPTIONS[platform].map((item) => (
            <option key={item} value={item}>
              {item}
            </option>
          ))}
        </select>
      </label>

      {platform === "doubao" && mode === DOUBAO_WEBVIEW ? (
        <div className="notice" data-role="doubao-webview-panel" data-webview-label={webviewLabel ?? undefined}>
          <p>应用内浏览器将打开豆包登录页；请在窗口内完成登录，然后点击下方按钮收割凭据。</p>
          {webviewOpened ? (
            <button
              type="button"
              className="btn primary"
              data-act="doubao-harvest-webview"
              disabled={busy}
              onClick={() => void harvestDoubaoWebview()}
            >
              我已登录，收割凭据
            </button>
          ) : null}
        </div>
      ) : null}

      {platform === "doubao" && mode === DOUBAO_PASTE ? (
        <>
          <label className="field">
            <span>账号邮箱 / 标识</span>
            <input
              id="acc-email"
              value={email}
              autoComplete="off"
              placeholder="name@example.com"
              onChange={(event) => {
                setEmail(event.target.value);
                setError("");
              }}
            />
          </label>
          <label className="field">
            <span>Cookie</span>
            <input
              id="acc-token"
              type="password"
              autoComplete="off"
              value={credential}
              placeholder="粘贴豆包 Cookie"
              onChange={(event) => {
                setCredential(event.target.value);
                setError("");
              }}
            />
          </label>
        </>
      ) : null}

      {platform === "doubao" && mode === DOUBAO_LOCAL ? (
        <div className="notice">将只读读取本机豆包客户端的登录态（Chromium Cookie 库），不会修改客户端文件。</div>
      ) : null}

      {platform === "loomy" && mode === LOOMY_SMS ? (
        <>
          <label className="field">
            <span>手机号</span>
            <input
              id="acc-email"
              value={phone}
              inputMode="tel"
              autoComplete="tel"
              placeholder="请输入手机号"
              onChange={(event) => {
                setPhone(event.target.value);
                setError("");
              }}
            />
          </label>
          <label className="field">
            <span>短信验证码</span>
            <div className="login-sms-row" style={{ display: "flex", gap: 8 }}>
              <input
                id="loomy-code"
                value={smsCode}
                inputMode="numeric"
                autoComplete="one-time-code"
                placeholder="6 位验证码"
                onChange={(event) => {
                  setSmsCode(event.target.value);
                  setError("");
                }}
              />
              <button
                type="button"
                className="btn"
                data-act="loomy-send-code"
                disabled={busy || sendingCode || cooldown > 0 || phone.trim().length === 0}
                onClick={() => void sendLoomyCode()}
              >
                {cooldown > 0 ? `重新发送（${cooldown}s）` : sendingCode ? "发送中…" : "发送验证码"}
              </button>
            </div>
          </label>
        </>
      ) : null}

      {platform === "loomy" && mode === LOOMY_LOCAL ? (
        <div className="notice">将只读读取本机 Loomy 桌面客户端的 auth-session.json，不会修改客户端文件。</div>
      ) : null}

      {platform === "raccoon" && mode === RACCOON_WEB ? (
        raccoonLogin ? (
          <AuthLinkPanel
            url={raccoonLogin.authorizeUrl}
            expiresIn={raccoonLogin.expiresIn}
            status={error ? "expired" : "waiting"}
          />
        ) : (
          <div className="notice">点击下方「开始网页授权」，将在应用内浏览器打开小浣熊授权页；授权完成后自动写入凭据库。</div>
        )
      ) : null}

      {platform === "raccoon" && mode === RACCOON_PASTE ? (
        <>
          <label className="field">
            <span>账号邮箱 / 标识</span>
            <input
              id="acc-email"
              value={email}
              autoComplete="off"
              placeholder="name@example.com"
              onChange={(event) => {
                setEmail(event.target.value);
                setError("");
              }}
            />
          </label>
          <label className="field">
            <span>xhx_token / Cookie</span>
            <input
              id="acc-token"
              type="password"
              autoComplete="off"
              value={credential}
              placeholder="粘贴 xhx_token 或 Cookie"
              onChange={(event) => {
                setCredential(event.target.value);
                setError("");
              }}
            />
          </label>
          <label className="field">
            <span>Refresh Token（可选）</span>
            <input
              id="acc-refresh-token"
              type="password"
              autoComplete="off"
              value={refreshCredential}
              placeholder="可选：粘贴 refresh token"
              onChange={(event) => {
                setRefreshCredential(event.target.value);
                setError("");
              }}
            />
          </label>
        </>
      ) : null}

      {/* 后端暂无 remark 接口：保留输入但不提交，避免伪造保存。 */}
      <label className="field">
        <span>备注（可选，本流程不提交后端）</span>
        <input
          id="acc-note"
          value={note}
          autoComplete="off"
          placeholder="仅用于本机区分账号"
          onChange={(event) => setNote(event.target.value)}
        />
      </label>
    </AgentLoginFrame>
  );
}
