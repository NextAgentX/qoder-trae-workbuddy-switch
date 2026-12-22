// 扩展页 · Agent 插件 tab（v13 原型 1:1 对齐）。
// 原型依据：v13 html 第 10962–11039 行（v10PlatCard / v10ClientCard / v10ViewPlugins），
// logo 瓦片见第 11796–11818 行（v11LogoTile）。
// 6 张账号型大卡 + 14 张接入/用量型紧凑卡；开关默认写入 useAgentPluginStore（localStorage 持久化）。
// 能映射到旧后端插件目录（listPlugins / setPluginEnabled）的条目走真实 API：当前仅
// mcode → minimax-code（显式别名，见 ./agent-backend-map），其余 19 个仅本地；
// 成功后 dispatch v4:refresh-badges，失败回退本地并 toast（不新增后端命令）。

import { useNavigate } from "react-router-dom";
import { useShallow } from "zustand/react/shallow";

import { useV4Store } from "../../store";
import { useV4AccountsShared } from "../../useAccountsData";
import { AgentLogo } from "./AgentLogo";
import {
  AGENT_PLUGINS,
  accountAgents,
  agentFeatureChips,
  clientAgents,
  type AgentPlugin,
} from "./agent-plugins";
import { accountCountForAgent } from "./agent-filter";
import { useAgentPluginStore } from "./useAgentPluginStore";
import { useAgentPluginBackendSync } from "./useAgentPluginBackendSync";
import { useAgentPluginPersistence } from "./useAgentPluginPersistence";
import { persistLocalAgentsBulk } from "./agent-plugin-persistence";

function FeatureChips({ agent }: { agent: AgentPlugin }) {
  return (
    <span className="agp-feats">
      {agentFeatureChips(agent).map((chip) => (
        <span
          key={chip.id}
          className={`agp-feat agp-feat-${chip.id}${chip.planned ? " is-planned" : ""}`}
          title={chip.tip}
        >
          {chip.label}
        </span>
      ))}
    </span>
  );
}

function Switch({
  agent,
  on,
  disabled,
  onToggle,
}: {
  agent: AgentPlugin;
  on: boolean;
  /** 后端写请求进行中：禁用防重复点击。 */
  disabled?: boolean;
  onToggle: (next: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-busy={disabled || undefined}
      aria-label={`${on ? "关闭" : "打开"} ${agent.name}`}
      className={`agp-switch${on ? " on" : ""}`}
      data-role="platform-switch"
      data-plugin-toggle={agent.id}
      data-act={`platform-plugin-toggle|${agent.id}`}
      disabled={disabled}
      onClick={() => onToggle(!on)}
    />
  );
}

export function PluginsAgentTab() {
  const navigate = useNavigate();
  const { accounts } = useV4AccountsShared();
  const enabled = useAgentPluginStore(useShallow((s) => s.enabled));
  const setAgentEnabled = useAgentPluginStore(useShallow((s) => s.setAgentEnabled));
  const setV4 = useV4Store(useShallow((s) => s.set));
  const setV4Tabs = useV4Store(useShallow((s) => s.v4Tabs));
  const backendSync = useAgentPluginBackendSync();
  // 挂载时以 v4-policies.json agentPlugins.enabled 权威合并（后端映射 Agent 除外）。
  useAgentPluginPersistence({ catalog: backendSync.catalog });

  const accountAgentsList = accountAgents();
  const clientAgentsList = clientAgents();
  const accOn = accountAgentsList.filter((a) => enabled[a.id] !== false).length;
  const cliOn = clientAgentsList.filter((a) => enabled[a.id] !== false).length;
  const onN = accOn + cliOn;

  function handleToggle(agent: AgentPlugin, next: boolean) {
    // 本地乐观更新 + 可映射条目走真实 setPluginEnabled（失败回退本地并 toast），
    // 映射规则与初始状态对齐见 useAgentPluginBackendSync / agent-backend-map。
    void backendSync.toggleAgent(agent, next);
  }

  function openConfig(agent: AgentPlugin) {
    setV4({ v4Tabs: { ...setV4Tabs, config: `p:${agent.id}:account` } });
    navigate("/v4/config");
  }

  function openAll() {
    // 乐观全开（含 mcode 本地态），随后：
    // 1) 本地持久化条目（排除后端映射）一次性合并保存到 policies，失败由 bulk 回滚并 toast；
    // 2) 后端映射条目（mcode / 运行时同名外部插件）逐个走真实 setPluginEnabled，
    //    避免只乐观写本地、重挂载被目录权威值回弹且无提示。
    const previousEnabled = useAgentPluginStore.getState().enabled;
    for (const p of AGENT_PLUGINS) setAgentEnabled(p.id, true);
    void persistLocalAgentsBulk(useAgentPluginStore.getState().enabled, {
      catalog: backendSync.catalog,
      previousEnabled,
    });
    const mappedAgents = AGENT_PLUGINS.filter((p) => backendSync.backendIdFor(p.id) !== null);
    for (const agent of mappedAgents) {
      void backendSync.toggleAgent(agent, true);
    }
  }

  return (
    <>
      {onN === 0 ? (
        <div className="notice warn agp-all-off" data-role="agent-all-off" style={{ marginBottom: 10 }}>
          <b>所有 Agent 插件都已关闭：</b>
          账号、额度、会话、模型目录与用量账本暂不可用；配置与接入 / 自动化 / 隐私与安全的通用能力仍可使用。
          <button
            type="button"
            className="btn sm"
            data-act="agent-open-all"
            onClick={openAll}
            style={{ marginLeft: 8 }}
          >
            全部打开
          </button>
        </div>
      ) : null}

      <div className="agp-group-head" data-role="agent-group-account">
        <h3>提供账号与 2API</h3>
        <span className="agp-group-n">{accOn} / 6 已打开</span>
        <span className="agp-group-hint">
          账号池、2API 端口、签到与余额都在这一组；WorkBuddy / Trae / Qoder 另有配置、自动化、隐私分区
        </span>
      </div>
      <div className="agp-big-grid" data-role="platform-plugin-group">
        {accountAgentsList.map((agent) => {
          const on = enabled[agent.id] !== false;
          const accN = accountCountForAgent(accounts, agent.id);
          const sectionN = (["config", "automation", "privacy"] as const).filter((f) =>
            agent.features.includes(f),
          ).length;
          return (
            <article
              key={agent.id}
              className={`agp-big-card${on ? "" : " is-off"}`}
              data-plugin-group={agent.id}
              data-plugin-enabled={on}
            >
              <div className="agp-big-head">
                <AgentLogo id={agent.id} size="card" dimmed={!on} title={agent.name} />
                <div className="agp-big-title">
                  <div className="agp-big-name">
                    {agent.name}
                    <span className={`agp-state${on ? " ok" : ""}`}>{on ? "已打开" : "已关闭"}</span>
                  </div>
                  <div className="agp-big-role">{agent.role}</div>
                </div>
                <Switch
                  agent={agent}
                  on={on}
                  disabled={backendSync.isPending(agent.id)}
                  onToggle={(next) => void handleToggle(agent, next)}
                />
              </div>
              <div className="agp-big-body">
                <FeatureChips agent={agent} />
                <div className="agp-big-stats">
                  <span>
                    <b>{accN}</b> 个账号
                  </span>
                  {agent.gateway ? (
                    <>
                      <span>
                        <b>{sectionN}</b> 个分区
                      </span>
                      <span>
                        <b>{agent.features.includes("config") ? 1 : 0}</b> 个页面
                      </span>
                    </>
                  ) : (
                    <>
                      <span>
                        <b>{agent.features.includes("checkin") ? "每日" : "—"}</b>
                        {agent.features.includes("checkin") ? "签到" : "无签到"}
                      </span>
                      <span>
                        <b className="mono">:{agent.port}</b> 2API 端口
                      </span>
                    </>
                  )}
                </div>
                <p className="agp-big-note">
                  {on ? agent.note : "已隐藏入口、账号与筛选；数据仍保留，重新打开即恢复。"}
                </p>
              </div>
              {on && agent.gateway ? (
                <div className="agp-big-foot">
                  <button
                    type="button"
                    className="btn sm ghost"
                    data-act={`open-platform-dest|config:${agent.id}`}
                    onClick={() => openConfig(agent)}
                  >
                    打开配置分区 ›
                  </button>
                </div>
              ) : null}
            </article>
          );
        })}
      </div>

      <div className="agp-group-head" data-role="agent-group-client" style={{ marginTop: 18 }}>
        <h3>接入与用量</h3>
        <span className="agp-group-n">{cliOn} / 14 已打开</span>
        <span className="agp-group-hint">
          客户端接入与用量统计：打开后才出现在网关绑定与统一 Token 账本（额度 › 用量总览）里
        </span>
      </div>
      <div className="agp-client-grid" data-role="agent-client-group">
        {clientAgentsList.map((agent) => {
          const on = enabled[agent.id] !== false;
          return (
            <article
              key={agent.id}
              className={`agp-client-card${on ? "" : " is-off"}`}
              data-plugin-group={agent.id}
              data-plugin-enabled={on}
            >
              <AgentLogo id={agent.id} size="compact" dimmed={!on} title={agent.name} />
              <div className="agp-client-main">
                <div className="agp-client-name">
                  {agent.name}
                  <span className="agp-client-role">{agent.role}</span>
                </div>
                <div className="agp-client-feats">
                  <FeatureChips agent={agent} />
                </div>
              </div>
              <span className={`agp-client-state${on ? " ok" : ""}`}>{on ? "已打开" : "已关闭"}</span>
              <Switch
                agent={agent}
                on={on}
                disabled={backendSync.isPending(agent.id)}
                onToggle={(next) => void handleToggle(agent, next)}
              />
            </article>
          );
        })}
      </div>

      <div className="tiny" style={{ marginTop: 10 }}>
        关闭只隐藏入口与数据，不删除账号、配置和历史；重新打开即恢复。额度页的 Agent
        筛选、账号计数、用量账本与模型目录随开关联动。
      </div>
    </>
  );
}
