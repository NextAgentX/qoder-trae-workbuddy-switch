// v14 W9：跨 Agent 通用「手动凭据导入 / 登录」组件。
//
// 覆盖图2 的 10 个客户端 Agent（Kimi / ZCode / CodeBuddy / Gemini / Copilot / Pi /
// Grok Build / MiniMax Code / Antigravity / Oh My Pi）。这些 Agent 的交互流程
// （设备码 / OAuth 回调 / CLI 登录 / 短信验证码）按各 provider 协议逐步落地；
// 在对应流程接线前，统一由本组件提供「手动粘贴 token / cookie / API Key」兜底入口，
// 凭据只写本机，不进入 Profile、备份与诊断包。
//
// 与既有 WorkBuddy / Trae / Qoder / ExternalLogin 共用 RealLoginProps 契约。

import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import {
  pollDeviceLogin,
  startDeviceLogin,
  type DeviceStart,
} from "@/lib/api/upstream-accounts";
import { addUpstreamAccount } from "@/lib/api/upstream-accounts";
import {
  LOGIN_KIND_LABELS,
  type LoginKind,
} from "../../plugins/agent-plugins";
import { AgentLoginFrame } from "./AgentLoginFrame";
import {
  looksLikeEmail,
  notifyChanged,
  type LoginNotice,
  type RealLoginProps,
} from "./shared";

/** 需要后端交互流程、暂未在本组件内自动化的登录方式。 */
const INTERACTIVE_KINDS: ReadonlySet<LoginKind> = new Set([
  "browser-oauth",
  "device-code",
  "oauth-callback",
  "sms",
  "cli-signin",
]);

/** 可自跑设备流状态（当前仅 GitHub Copilot）。 */
type DeviceStatus =
  | "idle"
  | "starting"
  | "pending"
  | "authorized"
  | "expired"
  | "denied"
  | "failed";

/** Copilot 设备码登录段：发起 → 展示用户码 / 校验链接 → 轮询授权 → 成功落账本。 */
function CopilotDeviceLogin({
  agentId,
  onAuthorized,
}: {
  agentId: string;
  onAuthorized: () => void;
}) {
  const [start, setStart] = useState<DeviceStart | null>(null);
  const [status, setStatus] = useState<DeviceStatus>("idle");
  const [message, setMessage] = useState("");
  const timerRef = useRef<number | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    };
  }, []);

  const schedulePoll = (deviceCode: string, intervalSec: number) => {
    timerRef.current = window.setTimeout(async () => {
      if (!mountedRef.current) return;
      try {
        const poll = await pollDeviceLogin(agentId, deviceCode);
        if (!mountedRef.current) return;
        if (poll.status === "pending") {
          schedulePoll(deviceCode, intervalSec);
          return;
        }
        setStatus(poll.status);
        setMessage(poll.message);
        if (poll.status === "authorized") onAuthorized();
      } catch (cause) {
        if (!mountedRef.current) return;
        setStatus("failed");
        setMessage(cause instanceof Error ? cause.message : String(cause));
      }
    }, Math.max(intervalSec, 1) * 1000);
  };

  const begin = async () => {
    setStatus("starting");
    setMessage("");
    try {
      const device = await startDeviceLogin(agentId);
      if (!mountedRef.current) return;
      setStart(device);
      setStatus("pending");
      schedulePoll(device.deviceCode, device.interval);
    } catch (cause) {
      if (!mountedRef.current) return;
      setStatus("failed");
      setMessage(cause instanceof Error ? cause.message : String(cause));
    }
  };

  const busy = status === "starting" || status === "pending";

  return (
    <div className="field" data-role="upstream-device-login">
      {status !== "pending" && status !== "authorized" ? (
        <>
          <span>GitHub Copilot 设备码授权</span>
          <button
            type="button"
            className="btn primary"
            data-act="device-start"
            disabled={busy}
            onClick={() => void begin()}
          >
            {status === "idle" ? "发起设备码登录" : "重试设备码登录"}
          </button>
          {message ? <div className="notice bad" role="alert">{message}</div> : null}
        </>
      ) : null}

      {status === "pending" && start ? (
        <>
          <span>在浏览器打开校验链接，输入下方用户码完成授权</span>
          <div className="notice ok" data-role="device-user-code" style={{ fontSize: 18, letterSpacing: 2 }}>
            {start.userCode}
          </div>
          <a
            className="tiny"
            data-role="device-uri"
            href={start.verificationUriComplete ?? start.verificationUri}
            target="_blank"
            rel="noreferrer"
          >
            {start.verificationUriComplete ?? start.verificationUri}
          </a>
          <div className="tiny" data-role="device-pending">等待授权确认…（{start.interval}s 轮询一次）</div>
        </>
      ) : null}

      {status === "authorized" ? (
        <div className="notice ok" data-role="device-authorized">授权成功，正在保存到本机账本…</div>
      ) : null}
      {busy ? null : null}
    </div>
  );
}

/** 凭据字段按登录方式的提示文案。 */
function credentialPlaceholder(kind: LoginKind): string {
  switch (kind) {
    case "browser-oauth":
      return "粘贴 OAuth 回调后的 access token";
    case "device-code":
      return "粘贴设备码授权换取的 access token";
    case "oauth-callback":
      return "粘贴 OAuth 回调拿到的 access token / refresh token";
    case "sms":
      return "粘贴短信登录后的会话凭据";
    case "cli-signin":
      return "粘贴 CLI 登录后落盘的 token / 凭据内容";
    case "local-import":
      return "粘贴本机客户端登录态文件内容（可选）";
    case "manual-credential":
    default:
      return "粘贴 token / cookie / API Key";
  }
}

export function UpstreamManualLogin(props: RealLoginProps) {
  const { agent, relogin, initialScope, initialName, onBack, onClose, onChanged } = props;

  const kinds = agent.loginKinds;
  const manualAvailable = kinds.includes("manual-credential");
  const defaultKind: LoginKind = manualAvailable
    ? "manual-credential"
    : (kinds[0] ?? "manual-credential");

  const [scope, setScope] = useState<string>(() => {
    if (initialScope && agent.accountScopes.includes(initialScope)) return initialScope;
    return agent.accountScopes.length === 1 ? agent.accountScopes[0] : "";
  });
  const [kind, setKind] = useState<LoginKind>(defaultKind);
  const [name, setName] = useState<string>(initialName ?? "");
  const [credential, setCredential] = useState("");
  const [refreshCredential, setRefreshCredential] = useState("");
  const [note, setNote] = useState("");
  const [weight, setWeight] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [testNotice, setTestNotice] = useState<LoginNotice | null>(null);

  /* 卸载兜底：清空临时态（无轮询 / 外部窗口需要清理）。 */
  useEffect(() => () => setTestNotice(null), []);

  const interactive = INTERACTIVE_KINDS.has(kind);
  const isDevice = kind === "device-code" && agent.id === "copilot";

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

  const handleTest = () => {
    if (!ensureScope()) return;
    if (!credential.trim()) {
      failValidation("请填写 token / cookie / API Key");
      return;
    }
    if (kind !== "manual-credential" && !looksLikeEmail(name) && !name.trim()) {
      failValidation("请填写账号标识（邮箱 / 昵称）");
      return;
    }
    setTestNotice({ ok: true, text: "本地校验通过：点击「添加账号」提交凭据（不会伪造登录结果）。" });
  };

  const handlePrimary = async () => {
    if (busy) return;
    if (!ensureScope()) return;
    const credentialValue = credential.trim();
    if (!credentialValue) {
      failValidation("请填写 token / cookie / API Key");
      return;
    }
    const weightValue = weight.trim() === "" ? undefined : Number(weight);
    if (weightValue !== undefined && (!Number.isInteger(weightValue) || weightValue < 1 || weightValue > 100)) {
      failValidation("路由权重必须是 1–100 的整数");
      return;
    }
    const displayName = name.trim() || agent.name;
    setBusy(true);
    setError("");
    try {
      await addUpstreamAccount({
        agentId: agent.id,
        scope,
        name: displayName,
        credential: credentialValue,
        ...(refreshCredential.trim() ? { refreshCredential: refreshCredential.trim() } : {}),
        ...(note.trim() ? { note: note.trim() } : {}),
        ...(weightValue !== undefined ? { weight: weightValue } : {}),
      });
      toast.success(`${agent.name} 账号已添加`);
      notifyChanged(onChanged);
      onClose();
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      setError(message);
      toast.error(message);
    } finally {
      setBusy(false);
    }
  };

  const hint = interactive
    ? `${agent.name} 的${LOGIN_KIND_LABELS[kind]}流程正在按 provider 协议接线；当前可先手动粘贴凭据入库，交互流程落地后可重新登录切换。`
    : `${agent.name}：粘贴从对应客户端 / 官网后台取得的 token / cookie / API Key，凭据只保存在本机。`;

  return (
    <AgentLoginFrame
      agent={agent}
      relogin={relogin}
      hint={hint}
      scope={scope}
      onScopeChange={(next) => {
        setScope(next);
        setError("");
        setTestNotice(null);
      }}
      onBack={onBack}
      onClose={onClose}
      testNotice={testNotice}
      error={error}
      busy={busy}
      primaryLabel="添加账号"
      onPrimary={isDevice ? () => undefined : () => void handlePrimary()}
      primaryDisabled={isDevice}
      onTest={isDevice ? undefined : handleTest}
    >
      <label className="field">
        <span>登录方式</span>
        <select
          id="acc-mode"
          data-role="add-account-mode"
          value={kind}
          onChange={(event) => {
            setKind(event.target.value as LoginKind);
            setError("");
            setTestNotice(null);
          }}
        >
          {kinds.map((k) => (
            <option key={k} value={k}>{LOGIN_KIND_LABELS[k]}</option>
          ))}
        </select>
      </label>

      {isDevice ? (
        <CopilotDeviceLogin
          agentId={agent.id}
          onAuthorized={() => {
            notifyChanged(onChanged);
            onClose();
          }}
        />
      ) : (
        <>
          {interactive ? (
            <div className="notice" data-role="upstream-interactive-notice">
              {LOGIN_KIND_LABELS[kind]}需要 Agent 侧交互确认（设备码 / OAuth 回调 / CLI 拉起 / 短信）；
              未接线前可在下方手动粘贴凭据兜底导入。
            </div>
          ) : null}

          <label className="field">
            <span>账号标识（邮箱 / 昵称，便于区分）</span>
            <input
              id="acc-email"
              value={name}
              autoComplete="off"
              placeholder="name@example.com"
              onChange={(event) => setName(event.target.value)}
            />
          </label>
          <label className="field">
            <span>凭据（token / cookie / API Key）</span>
            <input
              id="acc-token"
              type="password"
              autoComplete="off"
              value={credential}
              placeholder={credentialPlaceholder(kind)}
              onChange={(event) => setCredential(event.target.value)}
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
              onChange={(event) => setRefreshCredential(event.target.value)}
            />
          </label>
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
          <label className="field">
            <span>路由权重（可选，1–100；weight 策略按权重轮转）</span>
            <input
              id="acc-weight"
              type="number"
              min={1}
              max={100}
              value={weight}
              placeholder="留空使用默认权重"
              onChange={(event) => setWeight(event.target.value)}
            />
          </label>
        </>
      )}
    </AgentLoginFrame>
  );
}
