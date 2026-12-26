// 真实模式第 2 步的统一抽屉壳。
//
// 交互骨架与演示模式 / 原型 v13 + review §14 对齐：
//   - 顶部「← 重选 Agent」+ 步骤说明
//   - 已选 Agent 的品牌 logo + 名称 + role + 账号池/外部只读 chip
//   - 真实登录说明（data-role="login-real-hint"）
//   - 所属区域 / 作用域（#acc-scope-region / data-role="add-account-region"）
//   - 各平台自己的登录方式、凭据字段、授权链接 / 二维码 / 状态
//   - 底部：取消 / 测通（acc-test）/ 添加账号（acc-save + confirm-add-account）
//
// 写操作按钮（测通 / 添加账号）放在 V4Drawer footer 内，延续 v4 的主按钮与抽屉规范。

import type { ReactNode } from "react";

import { AgentLogo } from "../../plugins/AgentLogo";
import type { AgentPlugin } from "../../plugins/agent-plugins";
import { Chip, V4Drawer } from "../../../ui";
import { scopeLabelOf } from "../../../store";
import type { LoginNotice } from "./shared";

export interface AgentLoginFrameProps {
  agent: AgentPlugin;
  relogin?: boolean;
  hint: string;
  scope: string;
  onScopeChange: (scope: string) => void;
  onBack: () => void;
  onClose: () => void;
  /** 平台自己的登录方式 / 字段 / 状态区。 */
  children: ReactNode;
  testNotice?: LoginNotice | null;
  error?: string;
  busy?: boolean;
  primaryLabel?: string;
  onPrimary: () => void;
  primaryDisabled?: boolean;
  onTest?: () => void;
  testDisabled?: boolean;
}

export function AgentLoginFrame({
  agent,
  relogin,
  hint,
  scope,
  onScopeChange,
  onBack,
  onClose,
  children,
  testNotice,
  error,
  busy,
  primaryLabel = "添加账号",
  onPrimary,
  primaryDisabled,
  onTest,
  testDisabled,
}: AgentLoginFrameProps) {
  const scoped = Boolean(scope) && agent.accountScopes.includes(scope);

  return (
    <V4Drawer
      title={`${relogin ? "重新登录" : "登录"} · ${agent.name}`}
      onClose={onClose}
      data-role="add-account-drawer"
      footer={(
        <>
          <button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button>
          {onTest ? (
            <button
              type="button"
              className="btn"
              data-write=""
              data-act="acc-test"
              disabled={busy || testDisabled}
              onClick={onTest}
            >
              测通
            </button>
          ) : null}
          <button
            type="button"
            className="btn primary"
            data-write=""
            data-act="acc-save"
            data-testid="confirm-add-account"
            disabled={busy || primaryDisabled}
            onClick={onPrimary}
          >
            {primaryLabel}
          </button>
        </>
      )}
    >
      <div data-role="login-agent-step2" data-agent={agent.id}>
        <div className="login-step2-nav">
          <button
            type="button"
            className="btn sm ghost"
            data-act="login-back-to-agents"
            data-role="login-back-agent"
            onClick={onBack}
          >
            ← 重选 Agent
          </button>
          <span className="tiny login-step2-step">第 2 步 / 共 2 步 · 真实登录</span>
        </div>

        <div className="login-selected-agent" data-role="login-selected-agent">
          <AgentLogo id={agent.id} size="compact" title={agent.name} />
          <div className="login-selected-main">
            <b>{agent.name}</b>
            <span className="tiny">{agent.role}</span>
          </div>
          <Chip outline>{agent.externalLedger ? "外部只读" : "网关账号池"}</Chip>
        </div>

        <div className="notice" data-role="login-real-hint">{hint}</div>

        <label className="field">
          <span>所属区域 / 作用域（必选）</span>
          <select
            id="acc-scope-region"
            data-testid="add-account-scope"
            data-role="add-account-region"
            value={scope}
            onChange={(e) => onScopeChange(e.target.value)}
          >
            <option value="">请选择区域…</option>
            {agent.accountScopes.map((s) => (
              <option key={s} value={s}>{scopeLabelOf(s)}（{s}）</option>
            ))}
          </select>
        </label>

        {children}

        {testNotice ? (
          <div
            className={`notice ${testNotice.ok ? "ok" : "warn"}`}
            data-role="login-test-notice"
            style={{ marginTop: 8 }}
          >
            {testNotice.text}
          </div>
        ) : null}
        <div id="acc-test-result" />
        {error ? <div className="notice bad" role="alert">{error}</div> : null}

        <div className="drawer-note">
          {scoped
            ? `真实登录会写入 ${scopeLabelOf(scope)} 对应的凭据库与账号库；凭据只保存在本机，不进入 Profile、备份与诊断包。`
            : "真实账号由对应 Agent 的登录流程写入凭据库；不会写入本地演示数据或创建占位账号。"}
        </div>
      </div>
    </V4Drawer>
  );
}