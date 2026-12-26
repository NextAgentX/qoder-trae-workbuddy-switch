// 账号页「登录 / 添加账号」抽屉 —— 两步式登录选择器（用户指示 2026-12-20）。
//
// 交互（覆盖冻结原型 v13 的下拉选择，偏差记于 docs/history/review-2026-12-20.md §14）：
//   第 1 步：列出所有受支持的账号型 Agent 官方 logo（AGENT_PLUGINS 中 kind==="account" 的 6 个，
//            顺序同注册表：WorkBuddy / Trae / Qoder / 豆包 / Loomy / 小浣熊）；已关闭插件的 Agent
//            同样列出（置灰 +「插件已关闭」），点击只提示去「扩展」页打开，不进入第 2 步。
//   第 2 步（演示模式）：作用域 / 登录方式 / 字段 / 测通 / 保存，写入 accountOverrides（仅演示数据）。
//   第 2 步（真实模式）：同一个抽屉内由各平台真实登录组件完成登录（不再跳转旧版 /aggregate）：
//            login/WorkBuddyLogin.tsx · TraeLogin.tsx · QoderLogin.tsx · ExternalLogin.tsx。
//            所有平台共用 AgentLoginFrame（头部 logo / 作用域 / 测通 / 添加账号 / 写操作提示）。
// 样式：features/accounts/accounts.css（.login-*，沿用 v4 既有 token 与 .card/.btn/.chip/.notice/.field 风格）。
// 钩子契约：data-role="add-account-drawer" / "login-agent-grid" / "login-agent-option" /
//           data-act="login-pick-agent|<agentId>" / "login-back-to-agents" / "login-go-plugins" /
//           "acc-test" / "acc-save" / "close-drawer"。

import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { useShallow } from "zustand/react/shallow";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { V4Drawer, Chip } from "../../ui";
import { platformKeyOfScope, scopeLabelOf, useV4Store } from "../../store";
import {
  AGENT_PLUGINS,
  loginableAgents,
  type AgentPlugin,
} from "../plugins/agent-plugins";
import { AgentLogo } from "../plugins/AgentLogo";
import { useAgentPluginStore } from "../plugins/useAgentPluginStore";
import { WorkBuddyLogin } from "./login/WorkBuddyLogin";
import { TraeLogin } from "./login/TraeLogin";
import { QoderLogin } from "./login/QoderLogin";
import { ExternalLogin } from "./login/ExternalLogin";
import { UpstreamManualLogin } from "./login/UpstreamManualLogin";
import "./accounts.css";

/** 登录方式（演示模式保持既有 3 项与文案不变）。 */
export const LOGIN_MODES = [
  "浏览器 OAuth 登录（推荐）",
  "粘贴 refresh token / cookie",
  "导入已有凭据文件",
] as const;

export type LoginMode = (typeof LOGIN_MODES)[number];

/** 打开抽屉时可携带的预选信息（重新登录入口使用；不含任何凭据）。 */
export interface AddAccountInitial {
  agentId?: string;
  scope?: string;
  accountName?: string;
  relogin?: boolean;
}

/** 既有 6 个账号型 Agent（网关 + 独立账本），顺序同注册表。 */
export const ACCOUNT_AGENTS: AgentPlugin[] = AGENT_PLUGINS.filter((p) => p.kind === "account");

/** v14：第 1 步网格列出的全部可登录 Agent（6 账号型 + 图2 的 10 个客户端）。 */
export const LOGINABLE_AGENTS: AgentPlugin[] = loginableAgents();

/** 第一步瓦片辅助小字：区域 / 作用域数量 + 网关账号池 / 外部只读 / 接入客户端。 */
export function agentTileSub(agent: AgentPlugin): string {
  const n = agent.accountScopes.length;
  const scopePart = `${n} 个${n > 1 ? "区域" : "作用域"}`;
  if (agent.externalLedger) return `${scopePart} · 外部只读`;
  if (agent.kind === "account") return `${scopePart} · ${agent.gateway ? "网关账号池" : "外部只读"}`;
  const api2Part =
    agent.api2Status === "planned"
      ? "2API 适配位（待接线）"
      : agent.api2Status === "config"
        ? "2API 按本地配置"
        : "2API";
  return `${scopePart} · 接入客户端 · ${api2Part}`;
}

/** 第二步（演示模式）：按 Agent 给出演示模式的登录提示（外部平台保留只读聚合口径）。 */
export function agentLoginHint(agent: AgentPlugin, mode: string): string {
  const base: Record<string, string> = {
    workbuddy: "WorkBuddy：浏览器 OAuth 登录后写入本机凭据库；国内版与国际版分区独立，互不混用。",
    trae: "Trae：使用 Trae 登录 / 导入已有凭据文件；国内版与国际版账号库互不混用。",
    qoder: "Qoder：浏览器登录后在弹窗中选择区域（国内版 / 国际版）；需本机已安装 Qoder 客户端。",
    doubao: "豆包：网页 Cookie / 应用内浏览器登录；账号与余额只读聚合，不参与签到或网关账号池。请到「额度」页查看对应 Agent 的外部登录入口。",
    loomy: "Loomy：客户端导入 / 短信验证码登录；外部只读聚合，不参与签到或网关账号池。",
    raccoon: "小浣熊：网页授权 / xhx_token 登录；外部只读聚合，不参与签到或网关账号池。",
  };
  const text = base[agent.id] ?? `${agent.name}：选择登录方式并填写账号标识。`;
  if (mode === LOGIN_MODES[0]) return text;
  return `${text} 当前方式「${mode}」的凭据只保存在本机 keychain。`;
}

/** 第二步（真实模式）：按 Agent 给出真实登录入口说明（由各平台真实登录组件展示）。 */
export function agentRealLoginHint(agent: AgentPlugin): string {
  const map: Record<string, string> = {
    workbuddy: "选择区域后发起 WorkBuddy 浏览器 OAuth 登录，或粘贴 refresh token / cookie、从本机客户端导入已有凭据。",
    trae: "选择区域后发起 Trae 浏览器授权（支持手工粘贴回调链接），或粘贴 JWT、从本机客户端导入已有凭据。",
    qoder: "选择区域后发起 Qoder 设备授权登录，或粘贴 PAT、从本机 Qoder 客户端导入已有凭据。",
    doubao: "在应用内浏览器登录豆包并收割 Cookie，或粘贴 Cookie、从本机豆包客户端导入；只读聚合，不参与网关账号池。",
    loomy: "使用手机号 + 短信验证码登录，或从本机 Loomy 桌面客户端只读导入；只读聚合，不参与网关账号池。",
    raccoon: "发起小浣熊网页授权登录（应用内浏览器 / 链接与二维码），或粘贴 xhx_token / Cookie；只读聚合，不参与网关账号池。",
  };
  if (map[agent.id]) return map[agent.id];
  if (agent.loginKinds.includes("manual-credential")) {
    return `${agent.name}：当前支持手动粘贴 token / cookie / API Key 导入；设备码 / OAuth 回调 / CLI 交互流程按 provider 协议逐步接线。`;
  }
  return `使用 ${agent.name} 的真实登录流程写入本机凭据库。`;
}

/** 单一 scope 的 Agent 默认选中唯一作用域；多 scope（国内版 / 国际版）保持空值要求显式选择。 */
function initialScopeOf(agent: AgentPlugin): string {
  return agent.accountScopes.length === 1 ? agent.accountScopes[0] : "";
}

function initialAgentOf(initial?: AddAccountInitial): AgentPlugin | null {
  if (!initial?.agentId) return null;
  return LOGINABLE_AGENTS.find((p) => p.id === initial.agentId) ?? null;
}

function initialScopeFor(agent: AgentPlugin | null, initial?: AddAccountInitial): string {
  if (!agent) return "";
  if (initial?.scope && agent.accountScopes.includes(initial.scope)) return initial.scope;
  return initialScopeOf(agent);
}

export function AddAccountDrawer({
  onClose,
  onChanged,
  initial,
}: {
  onClose: () => void;
  /** 登录成功后刷新账号页真实数据。 */
  onChanged?: () => void | Promise<void>;
  /** 重新登录 / 定向入口的预选信息。 */
  initial?: AddAccountInitial;
}) {
  const navigate = useNavigate();
  const store = useV4Store(useShallow((s) => ({ accountOverrides: s.accountOverrides, addAudit: s.addAudit, set: s.set })));
  const enabled = useAgentPluginStore((s) => s.enabled);
  const demo = api.isDemoMode();

  const seededAgent = initialAgentOf(initial);
  const [selectedId, setSelectedId] = useState<string | null>(seededAgent?.id ?? null);
  const [gridNotice, setGridNotice] = useState("");
  const [scope, setScope] = useState(() => initialScopeFor(seededAgent, initial));
  const [email, setEmail] = useState(initial?.accountName ?? "");
  const [note, setNote] = useState("");
  const [mode, setMode] = useState<string>(LOGIN_MODES[0]);
  const [token, setToken] = useState("");
  const [error, setError] = useState("");
  const [testMsg, setTestMsg] = useState<{ ok: boolean; text: string } | null>(null);

  const agent = selectedId ? LOGINABLE_AGENTS.find((p) => p.id === selectedId) ?? null : null;
  const external = agent?.externalLedger === true;

  function pickAgent(next: AgentPlugin) {
    if (enabled[next.id] === false) {
      const msg = `「${next.name}」插件已关闭，请先到「扩展」页打开后再登录。`;
      setGridNotice(msg);
      toast(msg);
      return;
    }
    setSelectedId(next.id);
    setScope(initialScopeOf(next));
    setEmail(next.id === seededAgent?.id ? (initial?.accountName ?? "") : "");
    setNote("");
    setMode(LOGIN_MODES[0]);
    setToken("");
    setError("");
    setTestMsg(null);
    setGridNotice("");
  }

  function backToAgents() {
    setSelectedId(null);
    setError("");
    setTestMsg(null);
    setGridNotice("");
  }

  function goPlugins() {
    onClose();
    navigate("/v4/plugins");
  }

  function test() {
    if (email.includes("@")) setTestMsg({ ok: true, text: `测通成功 · ${email} 登录链路 200 OK（演示模式）` });
    else setTestMsg({ ok: false, text: "请先填写有效邮箱" });
  }

  function confirm() {
    if (!agent) return;
    const legacyMatch = agent.legacyPlatform ? platformKeyOfScope(scope) === agent.legacyPlatform : true;
    if (!scope || !agent.accountScopes.includes(scope) || !legacyMatch) {
      const msg = "请先显式选择所属区域 / 作用域";
      setError(msg); toast(msg); return;
    }
    const mail = email.trim();
    if (!mail.includes("@")) { const msg = "请填写有效邮箱"; setError(msg); toast(msg); return; }
    const finalNote = note.trim() || "手动添加";
    const prev = store.accountOverrides[scope]?.added ?? [];
    if (prev.some((a) => a.name === mail)) { const msg = `该账号已存在于 ${scopeLabelOf(scope)}`; setError(msg); toast(msg); return; }
    store.set({
      accountOverrides: {
        ...store.accountOverrides,
        [scope]: {
          ...store.accountOverrides[scope],
          added: [...prev, { id: `added-${Date.now()}`, scope, name: mail, note: finalNote }],
        },
      },
    });
    store.addAudit("账号", `添加账号 ${mail}（${scopeLabelOf(scope)} · ${scope}）`, "成功");
    toast(`账号已添加到 ${scopeLabelOf(scope)}：${mail}`);
    onClose();
  }

  // —— 第 1 步：选择要登录的 Agent（官方 logo 瓦片；6 个齐全，关闭插件置灰但仍列出） ——
  const grid = (
    <div data-role="login-agent-step1">
      <div className="login-agent-head">
        <span className="login-agent-head-title">选择要登录的 Agent</span>
        <Chip outline>第 1 步 / 共 2 步</Chip>
      </div>
      <div className="login-agent-grid" role="group" aria-label="选择要登录的 Agent" data-role="login-agent-grid">
        {LOGINABLE_AGENTS.map((item) => {
          const off = enabled[item.id] === false;
          return (
            <button
              key={item.id}
              type="button"
              className={`login-agent-tile${off ? " is-off" : ""}`}
              data-role="login-agent-option"
              data-act={`login-pick-agent|${item.id}`}
              data-agent={item.id}
              data-disabled={off ? "true" : undefined}
              aria-disabled={off || undefined}
              aria-label={`登录 ${item.name}${off ? "（插件已关闭）" : ""}`}
              onClick={() => pickAgent(item)}
            >
              <AgentLogo id={item.id} size="card" dimmed={off} />
              <span className="login-agent-tile-main">
                <span className="login-agent-tile-name">{item.name}</span>
                <span className="login-agent-tile-sub">{agentTileSub(item)}</span>
              </span>
              {off ? <span className="chip warn login-agent-tile-flag">插件已关闭</span> : <span className="login-agent-tile-arrow" aria-hidden="true">›</span>}
            </button>
          );
        })}
      </div>
      <div className="drawer-note">账号与登录方式按 Agent 独立管理；选择后进入第 2 步设置作用域与登录方式。</div>
      {gridNotice ? (
        <div className="notice warn" role="status" data-role="login-plugin-off-notice">
          {gridNotice}{" "}
          <button type="button" className="btn sm ghost" data-act="login-go-plugins" onClick={goPlugins}>去扩展打开</button>
        </div>
      ) : null}
    </div>
  );

  if (!agent) {
    return (
      <V4Drawer
        title="登录 · 选择要登录的 Agent"
        onClose={onClose}
        data-role="add-account-drawer"
        footer={<button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button>}
      >
        {grid}
      </V4Drawer>
    );
  }

  // —— 第 2 步（真实模式）：同一抽屉内执行各平台真实登录，不再跳转旧版 /aggregate ——
  if (!demo) {
    const realProps = {
      agent,
      relogin: initial?.relogin,
      initialScope: scope || initial?.scope,
      initialName: email || initial?.accountName,
      onBack: backToAgents,
      onClose,
      onChanged,
    };
    if (agent.id === "workbuddy") return <WorkBuddyLogin {...realProps} />;
    if (agent.id === "trae") return <TraeLogin {...realProps} />;
    if (agent.id === "qoder") return <QoderLogin {...realProps} />;
    if (agent.kind === "account") return <ExternalLogin {...realProps} />;
    // v14：图2 的 10 个客户端 Agent 走通用手动凭据导入组件（交互流程逐步接线）。
    return <UpstreamManualLogin {...realProps} />;
  }

  // —— 第 2 步（演示模式）：作用域 / 登录方式 / 账号字段 / 测通 / 保存 ——
  const nonOauth = mode !== LOGIN_MODES[0];
  return (
    <V4Drawer
      title={`${initial?.relogin ? "重新登录" : "登录"} · ${agent.name}`}
      onClose={onClose}
      data-role="add-account-drawer"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button><button type="button" className="btn" data-write="" data-act="acc-test" onClick={test}>测通</button><button type="button" className="btn primary" data-write="" data-act="acc-save" data-testid="confirm-add-account" onClick={confirm}>添加账号</button></>}
    >
      <div data-role="login-agent-step2" data-agent={agent.id}>
        <div className="login-step2-nav">
          <button type="button" className="btn sm ghost" data-act="login-back-to-agents" data-role="login-back-agent" onClick={backToAgents}>← 重选 Agent</button>
          <span className="tiny login-step2-step">第 2 步 / 共 2 步 · 选择登录方式</span>
        </div>
        <div className="login-selected-agent" data-role="login-selected-agent">
          <AgentLogo id={agent.id} size="compact" title={agent.name} />
          <div className="login-selected-main">
            <b>{agent.name}</b>
            <span className="tiny">{agent.role}</span>
          </div>
          <Chip outline>{agent.externalLedger ? "外部只读" : "网关账号池"}</Chip>
        </div>
        <div className="notice" data-role="login-agent-hint">{agentLoginHint(agent, mode)}</div>
        <label className="field"><span>所属区域 / 作用域（必选）</span>
          <select id="acc-scope-region" data-testid="add-account-scope" data-role="add-account-region" value={scope} onChange={(e) => { setScope(e.target.value); setError(""); }}>
            <option value="">请选择区域…</option>
            {agent.accountScopes.map((s) => <option key={s} value={s}>{scopeLabelOf(s)}（{s}）</option>)}
          </select>
        </label>
        <label className="field"><span>登录方式</span>
          <select id="acc-mode" data-role="add-account-mode" value={mode} onChange={(e) => { setMode(e.target.value); setError(""); }}>
            {LOGIN_MODES.map((m) => <option key={m}>{m}</option>)}
          </select>
        </label>
        {nonOauth ? <label className="field"><span>refresh token / cookie（可选，仅存本机 keychain）</span><input id="acc-token" placeholder="留空则走浏览器登录" value={token} onChange={(e) => setToken(e.target.value)} /></label> : null}
        <label className="field"><span>账号邮箱 / 标识</span><input id="acc-email" placeholder="name@example.com" value={email} onChange={(e) => { setEmail(e.target.value); setError(""); setTestMsg(null); }} /></label>
        <label className="field"><span>备注</span><input id="acc-note" placeholder="例如：团队共享号 / 备用号" value={note} onChange={(e) => setNote(e.target.value)} /></label>
        <div className="notice">写操作不猜作用域：已选 Agent「{agent.name}」，账号会写入所选区域 / 作用域对应的数据分区，且只影响该区域当前账号。<br />凭据只存本机 keychain，不进入 Profile、备份与诊断包；添加后可立即测通。</div>
        {external ? <div className="notice">外部 Agent 的账号与余额只读聚合，不参与签到或网关账号池。请到「额度」页查看对应 Agent 的外部登录入口。</div> : null}
        {testMsg ? <div className={`notice ${testMsg.ok ? "ok" : "warn"}`} style={{ marginTop: 8 }}>{testMsg.text}</div> : null}
        <div id="acc-test-result" />
        {error ? <div className="notice bad" role="alert">{error}</div> : null}
      </div>
    </V4Drawer>
  );
}