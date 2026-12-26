// 登录进行态卡片（LoginFlowCard）：设备码 / 浏览器 PKCE / 粘贴 / CLI / 快照收录共用同一张卡片。
// 设计依据：docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §7.2 / §5.10。
// 无障碍：状态区 aria-live="polite"；设备码可点复制；过期可重开；取消始终可用。
import { useEffect, useRef, useState } from "react";

import { Icon } from "../../ui";

export type LoginFlowKind = "device" | "browser" | "paste" | "cli" | "snapshot";

export interface LoginFlowModel {
  flowId: string;
  agentId: string;
  agentName: string;
  /** 重新登录（relogin）时归属的既有账号 id；普通添加账号为空。终端入口等按账号动作依赖它。 */
  accountId?: string | null;
  /** 登录方式（决定卡片主体展示哪一步）。 */
  method: LoginFlowKind | string;
  status: "pending" | "done" | "error" | "expired";
  /** 设备码（device 模式）。 */
  userCode?: string | null;
  /** 验证页地址（device / browser 模式）。 */
  verifyUrl?: string | null;
  /** 凭据 / 提示补充（cli 模式的命令行可在 message 中给出）。 */
  message?: string | null;
  error?: string | null;
  expiresAt?: number | null;
  /** 副标题里的模式说明（如「浏览器 OAuth · PKCE · 注入 codex/*」）。 */
  hint?: string | null;
}

export interface LoginFlowCardProps {
  flow: LoginFlowModel;
  submitting?: boolean;
  onOpenVerify?: (url: string) => void;
  /** 提交粘贴的回调 / 授权码；cli / snapshot 模式传空串表示「我已完成」。 */
  onSubmit?: (codeOrUrl: string) => void;
  onCancel: () => void;
  /** 过期 / 出错后的重开（重新发起登录流）。 */
  onRetry?: () => void;
  /** cli 模式：在本机终端打开该服务的登录命令（P1 联动；未提供时不渲染按钮）。 */
  onOpenTerminal?: () => void;
}

function copyText(text: string): void {
  try {
    void navigator.clipboard?.writeText(text);
  } catch {
    // 非安全上下文下无 clipboard API：静默降级（用户可手动选中复制）。
  }
}

const KIND_HINT: Record<string, string> = {
  device: "设备码登录",
  browser: "浏览器授权（PKCE 回调由本机接收）",
  paste: "粘贴授权码 / 回调地址",
  cli: "终端登录",
  snapshot: "收录本机登录快照",
};

export function LoginFlowCard({
  flow,
  submitting = false,
  onOpenVerify,
  onSubmit,
  onCancel,
  onRetry,
  onOpenTerminal,
}: LoginFlowCardProps) {
  const [input, setInput] = useState("");
  const [copied, setCopied] = useState(false);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => () => {
    if (copyTimer.current) clearTimeout(copyTimer.current);
  }, []);

  const mode = (flow.method as LoginFlowKind) || "device";
  const verifyUrl = flow.verifyUrl ?? null;
  const needsInput = mode === "device" || mode === "browser" || mode === "paste";
  const expired = flow.status === "expired";
  const failed = flow.status === "error";
  const pending = flow.status === "pending";

  const statusText = expired
    ? "登录流已过期，请重新发起。"
    : failed
      ? flow.error || "登录失败，请重试。"
      : flow.status === "done"
        ? "授权完成，正在保存账号…"
        : flow.message || "等待授权…";

  const handleCopy = () => {
    if (!flow.userCode) return;
    copyText(flow.userCode);
    setCopied(true);
    if (copyTimer.current) clearTimeout(copyTimer.current);
    copyTimer.current = setTimeout(() => setCopied(false), 1600);
  };

  const submitDisabled = submitting || !pending || (needsInput && input.trim() === "");

  return (
    <section
      className="ac-flow-card"
      data-role="login-flow"
      data-agent={flow.agentId}
      data-mode={mode}
      data-status={flow.status}
      aria-label={`${flow.agentName} 登录进行中`}
      style={{
        display: "grid",
        gap: 10,
        padding: 14,
        borderRadius: "var(--radius)",
        border: "1px solid var(--border-strong)",
        background: "var(--card)",
      }}
    >
      <header style={{ display: "flex", alignItems: "center", gap: 8 }}>
        <div style={{ display: "grid", gap: 1, flex: 1, minWidth: 0 }}>
          <b style={{ fontSize: 13.5 }}>添加 {flow.agentName} 账号</b>
          <span className="tiny" style={{ color: "var(--muted-fg)" }}>
            {flow.hint || KIND_HINT[mode] || "登录"}
          </span>
        </div>
        <button type="button" className="btn sm ghost" aria-label="取消登录" data-act="login-cancel" onClick={onCancel}>
          <Icon name="x" size={13} /> 取消
        </button>
      </header>

      {mode === "device" ? (
        <div style={{ display: "grid", gap: 8 }}>
          <div className="tiny" style={{ color: "var(--muted-fg)" }}>
            1. 打开验证页并输入下方设备码；2. 授权完成后回到这里等待自动完成。
          </div>
          <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
            <code
              data-role="user-code"
              style={{
                fontFamily: "var(--mono, ui-monospace, monospace)",
                fontSize: 15,
                letterSpacing: ".08em",
                padding: "3px 10px",
                borderRadius: 8,
                border: "1px solid var(--border)",
                background: "var(--card-2)",
              }}
            >
              {flow.userCode ?? "—"}
            </code>
            <button type="button" className="btn sm" data-act="copy-code" onClick={handleCopy} disabled={!flow.userCode}>
              <Icon name={copied ? "check" : "copy"} size={12} /> {copied ? "已复制" : "复制"}
            </button>
            {verifyUrl ? (
              <button type="button" className="btn sm ghost" data-act="open-verify" onClick={() => onOpenVerify?.(verifyUrl)}>
                <Icon name="external" size={12} /> 打开验证页
              </button>
            ) : null}
          </div>
        </div>
      ) : null}

      {mode === "browser" ? (
        <div style={{ display: "grid", gap: 8 }}>
          <div className="tiny" style={{ color: "var(--muted-fg)" }}>
            1. 在浏览器完成授权（PKCE 回调由本机接收）；2. 如浏览器未自动回到本机，可粘贴回调 URL 兜底。
          </div>
          {verifyUrl ? (
            <div>
              <button type="button" className="btn sm" data-act="open-verify" onClick={() => onOpenVerify?.(verifyUrl)}>
                <Icon name="external" size={12} /> 打开授权页
              </button>
            </div>
          ) : null}
        </div>
      ) : null}

      {mode === "cli" ? (
        <div style={{ display: "grid", gap: 8 }}>
          <div className="tiny" style={{ color: "var(--muted-fg)" }}>
            {flow.message || "在终端完成对应 CLI 的登录；完成后点下方「我已完成登录」。"}
          </div>
          {onOpenTerminal && pending ? (
            <div>
              <button type="button" className="btn sm ghost" data-act="login-open-terminal" onClick={onOpenTerminal}>
                打开本机终端
              </button>
            </div>
          ) : null}
        </div>
      ) : null}

      {mode === "snapshot" ? (
        <div className="tiny" style={{ color: "var(--muted-fg)" }}>
          只做显式收录：确认客户端当前登录的就是要收录的账号，然后点下方「收录当前登录」。不自动收录、不代登录。
        </div>
      ) : null}

      {needsInput ? (
        <label className="field">
          <span>{mode === "device" ? "粘贴回调 / 授权码（可选）" : "粘贴回调 URL / 授权码"}</span>
          <input
            type="text"
            className="inp"
            data-role="login-paste"
            aria-label="粘贴回调或授权码"
            placeholder={mode === "device" ? "https://… 或 code" : "http://localhost:1455/auth/callback?code=…"}
            value={input}
            onChange={(event) => setInput(event.target.value)}
            disabled={!pending || submitting}
          />
        </label>
      ) : null}

      <div
        role="status"
        aria-live="polite"
        data-role="login-status"
        data-tone={expired || failed ? "warn" : pending ? "muted" : "ok"}
        className="tiny"
        style={{ color: expired || failed ? "var(--warning)" : "var(--muted-fg)" }}
      >
        {statusText}
      </div>

      <footer style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
        {expired || failed ? (
          onRetry ? (
            <button type="button" className="btn sm" data-act="login-retry" onClick={onRetry}>
              <Icon name="refresh" size={12} /> 重新发起
            </button>
          ) : null
        ) : (
          <button
            type="button"
            className="btn sm"
            data-act="login-submit"
            disabled={submitDisabled}
            aria-busy={submitting || undefined}
            onClick={() => onSubmit?.(needsInput ? input.trim() : "")}
          >
            <Icon name="check" size={12} />
            {submitting ? "提交中…" : mode === "snapshot" ? "收录当前登录" : mode === "cli" ? "我已完成登录" : "我已授权，完成添加"}
          </button>
        )}
        <span className="tiny" style={{ color: "var(--muted-fg)" }}>
          凭据只保存在本机，不进备份与诊断包。
        </span>
      </footer>
    </section>
  );
}