// 扩展页 · 功能插件 tab（v13 原型「功能插件」区，第 9396–9451 行 v8PluginsFunctionsBody）。
// 保留已安装 / 权限与授权 / 运行时与 Manifest 三个子视图；已安装视图按用途筛选。
// 平台类插件（platform kind）已由「Agent 插件」tab 的 6 张大卡承接，这里按原型过滤掉。

import { useState, type ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import { useShallow } from "zustand/react/shallow";
import { toast } from "sonner";

import { Icon, SegTabs } from "../../ui";
import { useV4Store } from "../../store";
import { PAGE_PLUGINS } from "./page-plugins";
import { usePagePluginStore } from "./usePagePluginStore";

const PLUGINS = [
  { id: "platform-workbuddy", name: "WorkBuddy 平台", kind: "platform", ver: "1.0", builtin: true, status: "on", desc: "平台声明与经宿主代理的签到 / 额度 / 切号适配；账号库与凭据归内核。" },
  { id: "entry-claude-code", name: "Claude Code 接入", kind: "entry", ver: "1.0", builtin: true, status: "on", desc: "wiring plan / apply / verify / restore，接入向导入口。" },
  { id: "protocol-openai", name: "OpenAI 协议", kind: "protocol", ver: "1.0", builtin: true, status: "on", desc: "Chat / Responses 入站与跨协议转换。" },
  { id: "protocol-anthropic", name: "Anthropic 协议", kind: "protocol", ver: "1.0", builtin: true, status: "on", desc: "Messages 入站、流式事件与 thinking 块处理。" },
  { id: "proto-gemini", name: "Gemini 协议（proto-gemini）", kind: "protocol", ver: "1.0", builtin: true, status: "planned", desc: "S3：/v1beta generateContent 与 streamGenerateContent 入站。" },
  { id: "export-markdown", name: "会话 Markdown 导出", kind: "export", ver: "1.0", builtin: true, status: "on", desc: "本地会话记录导出为可读 Markdown（含模型 / 时间 / 工具摘要）。" },
  // A2-06 诚实态：这两项仅控制面记录（与 RoutingPoliciesPanels 措辞一致），不被网关数据面执行。
  { id: "routing-rule-engine", name: "确定性规则引擎", kind: "routing", ver: "1.0", builtin: true, status: "control-only", desc: "route_rules.json 纯函数求值；首条命中，零模型调用。控制面已记录，数据面待后端接入。" },
  { id: "middleware-privacy-mask", name: "隐私遮罩中间件", kind: "middleware", ver: "1.0", builtin: true, status: "control-only", desc: "fail-closed；同值同占位 {{KIND_8位}}；原值 0 落盘。控制面已记录，数据面待后端接入。" },
  { id: "wiring-agent", name: "Agent Wiring 2.0", kind: "wiring", ver: "1.0", builtin: true, status: "on", desc: "字节保真 · overlay 启动器 · 漂移检测与还原。" },
  { id: "feishu-bridge", name: "feishu-bridge", kind: "entry", ver: "0.3.1", builtin: false, status: "external", desc: "外部 sidecar：把自动化结果桥接到飞书通知渠道，需要 CapabilityBroker 授权。" },
];

/** 页面插件卡片（「会话」「Agent 绑定」）：内置功能插件，默认打开，带独立开关。 */
const PAGE_PLUGIN_ROWS = PAGE_PLUGINS.map((p) => ({
  id: p.id,
  name: p.name,
  kind: "page" as const,
  ver: p.ver,
  builtin: true as const,
  status: "on" as const,
  desc: p.desc,
}));

/** 功能插件区全部条目（平台类由 Agent 插件 tab 承接，原型 v10ViewPlugins 中 funcs 过滤 platform）；页面插件排最前便于发现。 */
const FUNC_PLUGINS = [...PAGE_PLUGIN_ROWS, ...PLUGINS.filter((p) => p.kind !== "platform")];

/** 功能插件区条目数（含 2 个页面插件）。 */
export const FUNCTION_PLUGIN_COUNT = FUNC_PLUGINS.length;

const PLUGIN_GROUPS: Record<string, { label: string; kinds: string[] | null }> = {
  all: { label: "全部", kinds: null },
  pages: { label: "页面", kinds: ["page"] },
  accounts: { label: "账号与平台", kinds: ["platform"] },
  connect: { label: "接入与协议", kinds: ["entry", "protocol", "wiring"] },
  routing: { label: "路由与隐私", kinds: ["routing", "middleware"] },
  tools: { label: "工具与导出", kinds: ["export"] },
};

const KIND_LABEL: Record<string, string> = {
  platform: "平台适配",
  page: "页面",
  export: "导出",
  entry: "客户端接入",
  protocol: "协议",
  middleware: "中间件",
  routing: "路由引擎",
  wiring: "Wiring",
};

export function FunctionPluginsTab() {
  const store = useV4Store(
    useShallow((s) => ({
      pluginTab: s.pluginTab,
      pluginFilter: s.pluginFilter,
      pluginConsent: s.pluginConsent,
      pluginSnapshot: s.pluginSnapshot,
      addAudit: s.addAudit,
      set: s.set,
    })),
  );
  const [reloadedAt, setReloadedAt] = useState<string | null>(null);
  const navigate = useNavigate();
  const pageEnabled = usePagePluginStore((s) => s.enabled);
  const setPagePluginEnabled = usePagePluginStore((s) => s.setPagePluginEnabled);

  const funcs = FUNC_PLUGINS;
  const pagePluginOn = (id: string) => pageEnabled[id] !== false;
  const togglePagePlugin = (id: string, next: boolean) => {
    const def = PAGE_PLUGINS.find((p) => p.id === id);
    setPagePluginEnabled(id, next);
    if (!def) return;
    toast(
      next
        ? `已打开「${def.name}」插件，侧栏入口已恢复`
        : `已关闭「${def.name}」插件，侧栏入口已隐藏（数据不受影响）`,
    );
  };
  const statusLabel =
    store.pluginConsent === "once"
      ? { text: "已授权（仅本次）", cls: "ok" }
      : store.pluginConsent === "always"
        ? { text: "已授权（始终）", cls: "ok" }
        : store.pluginConsent === "denied"
          ? { text: "已拒绝", cls: "bad" }
          : { text: "未加载 · 待授权", cls: "warn" };

  const groupCount = (g: string) => {
    const grp = PLUGIN_GROUPS[g];
    return grp?.kinds ? funcs.filter((p) => grp.kinds!.includes(p.kind)).length : funcs.length;
  };
  const activeGroup = PLUGIN_GROUPS[store.pluginFilter] ? store.pluginFilter : "all";
  const grp = PLUGIN_GROUPS[activeGroup];
  const filtered =
    activeGroup === "all" ? funcs : funcs.filter((p) => grp.kinds!.includes(p.kind));

  let body: ReactNode = null;
  if (store.pluginTab === "installed") {
    body = (
      <>
        <div className="agp-func-toolbar">
          <span className="tiny" style={{ fontWeight: 600 }}>
            按用途
          </span>
          {Object.keys(PLUGIN_GROUPS)
            .filter((g) => groupCount(g) > 0)
            .map((g) => (
              <button
                key={g}
                type="button"
                className={`chip ${activeGroup === g ? "info" : "outline"}`}
                style={{ cursor: "pointer" }}
                data-act={`plugin-filter|${g}`}
                onClick={() => store.set({ pluginFilter: g })}
              >
                {PLUGIN_GROUPS[g].label}
                <span className="chip-count">{groupCount(g)}</span>
              </button>
            ))}
          <span className="grow" />
          <span className="tiny">技术类型收在详情里</span>
        </div>
        <div className="tiny" style={{ marginBottom: 10 }}>
          同一用途下可能包含不同技术扩展点；点「查看详情 → 技术信息」看 kind / runtime，不拿开发术语铺导航。「页面」插件控制侧栏入口，默认打开。
        </div>
        <div className="agp-func-grid">
          {filtered.map((p) => {
            if (p.kind === "page") {
              const on = pagePluginOn(p.id);
              const def = PAGE_PLUGINS.find((x) => x.id === p.id);
              return (
                <div
                  className={`agp-func-card${on ? "" : " is-off"}`}
                  data-plugin={p.id}
                  data-role="page-plugin-card"
                  key={p.id}
                >
                  <div className="agp-func-top">
                    <span className="kind">{KIND_LABEL[p.kind]}</span>
                    <span className="chip">内置</span>
                    <span className="grow" />
                    <span className={`chip ${on ? "ok" : ""}`} data-role="page-plugin-status">
                      {on ? "已打开" : "已关闭"}
                    </span>
                    <button
                      type="button"
                      role="switch"
                      aria-checked={on}
                      aria-label={`${on ? "关闭" : "打开"}「${p.name}」页面插件`}
                      title={on ? "关闭后隐藏侧栏入口" : "打开后显示侧栏入口"}
                      className={`agp-switch${on ? " on" : ""}`}
                      data-act={`page-plugin-toggle|${p.id}`}
                      onClick={() => togglePagePlugin(p.id, !on)}
                    />
                  </div>
                  <div>
                    <div className="agp-func-name">{p.name}</div>
                    <div className="agp-func-id">
                      {p.id} · v{p.ver}
                    </div>
                  </div>
                  <p className="agp-func-desc">{p.desc}</p>
                  <div className="tiny">
                    {on ? "内置页面插件 · 默认打开；关闭后隐藏侧栏入口" : "已关闭 · 侧栏入口已隐藏，数据不受影响"}
                  </div>
                  <div className="agp-func-foot">
                    <span className="grow" />
                    {on && def ? (
                      <button
                        type="button"
                        className="btn sm ghost"
                        data-act={`page-plugin-open|${p.id}`}
                        onClick={() => navigate(`/v4/${def.dest}`)}
                      >
                        打开页面
                      </button>
                    ) : null}
                    <button
                      type="button"
                      className="btn sm ghost"
                      data-act={`plugin-detail|${p.id}`}
                      onClick={() => store.set({ drawer: { type: "plugin-detail", payload: p.id } })}
                    >
                      查看详情
                    </button>
                  </div>
                </div>
              );
            }
            if (p.builtin) {
              const on = p.status === "on";
              const controlOnly = p.status === "control-only";
              return (
                <div className="agp-func-card" data-plugin={p.id} key={p.id}>
                  <div className="agp-func-top">
                    <span className="kind">{KIND_LABEL[p.kind] || p.kind}</span>
                    <span className="chip">内置</span>
                    <span className="grow" />
                    <span className={`chip ${on ? "ok" : controlOnly ? "warn" : ""}`}>
                      {on ? "可用" : controlOnly ? "仅控制面" : "即将支持"}
                    </span>
                  </div>
                  <div>
                    <div className="agp-func-name">{p.name}</div>
                    <div className="agp-func-id">
                      {p.id} · v{p.ver}
                    </div>
                  </div>
                  <p className="agp-func-desc">{p.desc}</p>
                  <div className="agp-func-foot">
                    <span className="tiny">随应用提供</span>
                    <span className="grow" />
                    <button
                      type="button"
                      className="btn sm ghost"
                      data-act={`plugin-detail|${p.id}`}
                      onClick={() => store.set({ drawer: { type: "plugin-detail", payload: p.id } })}
                    >
                      查看详情
                    </button>
                  </div>
                </div>
              );
            }
            return (
              <div className="agp-func-card external" data-plugin={p.id} key={p.id}>
                <div className="agp-func-top">
                  <span className="kind">{KIND_LABEL[p.kind] || p.kind}</span>
                  <span className="chip warn">外部 · sidecar</span>
                  <span className="grow" />
                  <span className={`chip ${statusLabel.cls}`} data-role="plugin-status">
                    {statusLabel.text}
                  </span>
                </div>
                <div>
                  <div className="agp-func-name">{p.name}</div>
                  <div className="agp-func-id">
                    {p.id} · v{p.ver}
                  </div>
                </div>
                <p className="agp-func-desc">{p.desc}</p>
                <div className="agp-func-foot">
                  <button
                    type="button"
                    className="btn sm primary"
                    data-act="open-consent"
                    onClick={() => store.set({ drawer: { type: "consent" } })}
                  >
                    审阅权限
                  </button>
                  <button
                    type="button"
                    className="btn sm"
                    data-act="open-manifest"
                    onClick={() => store.set({ drawer: { type: "open-manifest" } })}
                  >
                    查看 Manifest
                  </button>
                  <span className="anno">WP-I · CapabilityBroker</span>
                </div>
              </div>
            );
          })}
        </div>
      </>
    );
  } else if (store.pluginTab === "permissions") {
    body = (
      <>
        <section className="card">
          <div className="card-head">
            <h3>授权台账（CapabilityBroker）</h3>
            <span className="card-sub">每次授权 / 撤销都写入审计；外部扩展默认不加载</span>
            <span className="grow" />
            <span className="anno">WP-I</span>
          </div>
          <table className="tbl">
            <thead>
              <tr>
                <th>扩展 / 能力</th>
                <th>能力</th>
                <th>授权范围</th>
                <th>状态</th>
                <th />
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>
                  feishu-bridge <span className="chip">第三方</span>
                </td>
                <td className="mono tiny">notify:send · config:read</td>
                <td>{store.pluginConsent === "always" ? "始终允许" : store.pluginConsent === "once" ? "仅本次" : "—"}</td>
                <td>
                  <span className={`chip ${statusLabel.cls}`}>{statusLabel.text}</span>
                </td>
                <td>
                  {store.pluginConsent === "once" || store.pluginConsent === "always" ? (
                    <button
                      type="button"
                      className="btn sm danger"
                      data-write=""
                      data-act="revoke-plugin"
                      onClick={() => {
                        store.set({ pluginConsent: "pending" });
                        store.addAudit("权限", "撤销 feishu-bridge 的授权", "已撤销");
                        toast("已撤销 feishu-bridge 的授权");
                      }}
                    >
                      撤销
                    </button>
                  ) : (
                    <button type="button" className="btn sm" data-act="open-consent" onClick={() => store.set({ drawer: { type: "consent" } })}>
                      审阅
                    </button>
                  )}
                </td>
              </tr>
              <tr>
                <td>
                  mw-privacy-mask <span className="chip">内置</span>
                </td>
                <td className="mono tiny">local:mask</td>
                <td>始终（内置）</td>
                <td>
                  <span className="chip ok">内置 · 始终允许</span>
                </td>
                <td />
              </tr>
              <tr>
                <td>
                  routing-rule-engine <span className="chip">内置</span>
                </td>
                <td className="mono tiny">route:evaluate</td>
                <td>始终（内置）</td>
                <td>
                  <span className="chip ok">内置 · 始终允许</span>
                </td>
                <td />
              </tr>
            </tbody>
          </table>
        </section>
        <section className="card" style={{ marginTop: 12 }}>
          <div className="card-head">
            <h3>权限等级图例</h3>
          </div>
          <div className="kv">
            <span className="k">
              <span className="chip ok">低</span> 读取本地非凭据配置
            </span>
            <span className="v">可授予外部插件</span>
          </div>
          <div className="kv">
            <span className="k">
              <span className="chip warn">中</span> 发通知、读写项目文件
            </span>
            <span className="v">需逐项授权</span>
          </div>
          <div className="kv">
            <span className="k">
              <span className="chip bad">高</span> 读取凭据 / 改账号库 / 执行进程
            </span>
            <span className="v">永不向外部插件开放</span>
          </div>
        </section>
      </>
    );
  } else {
    body = (
      <div className="grid cols-2">
        <section className="card">
          <div className="card-head">
            <h3>插件宿主（PluginHost）</h3>
            <span className="chip ok" data-role="plugin-snapshot">
              快照 v{store.pluginSnapshot}
            </span>
            <span className="grow" />
            <span className="anno">S0</span>
            <button
              type="button"
              className="btn sm"
              data-write=""
              data-act="plugin-reload"
              onClick={() => {
                const next = store.pluginSnapshot + 1;
                store.set({ pluginSnapshot: next });
                store.addAudit("插件", `PluginHost 热重载 → 快照 v${next}`, "成功");
                setReloadedAt(new Date().toLocaleTimeString("zh-CN", { hour12: false }));
                toast(`插件宿主已热重载：快照 v${next}（进行中请求固定旧快照）`);
              }}
            >
              <Icon name="refresh" size={12} /> 热重载
            </button>
          </div>
          <div className="kv">
            <span className="k">加载闸门</span>
            <span className="v">外部插件默认不加载</span>
          </div>
          <div className="kv">
            <span className="k">热更新</span>
            <span className="v">原子替换快照 · 进行中请求固定旧快照</span>
          </div>
          <div className="kv">
            <span className="k">清单版本</span>
            <span className="v">manifest v2（兼容读 v1）</span>
          </div>
          <div className="tiny" style={{ marginTop: 6 }}>
            最近重载：{reloadedAt || "尚未重载"} · 失败自动保留上一快照
          </div>
        </section>
        <section className="card">
          <div className="card-head">
            <h3>外部运行时（S4）</h3>
            <span className="chip">未开放</span>
          </div>
          <div className="kv">
            <span className="k">运行时</span>
            <span className="v">sidecar JSON-RPC（DP-1）</span>
          </div>
          <div className="kv">
            <span className="k">钩子</span>
            <span className="v">onRequest / onResponse（非流式 · DP-5）</span>
          </div>
          <div className="kv">
            <span className="k">UI</span>
            <span className="v">只允许 optionsSchema 表单（DP-8）</span>
          </div>
          <div className="notice" style={{ marginTop: 10 }}>
            威胁模型拍板后才开放外部插件；当前原型仅演示授权交互。
          </div>
        </section>
      </div>
    );
  }

  return (
    <>
      <div style={{ marginBottom: 12 }}>
        <SegTabs
          tabs={[
            { id: "installed", label: "已安装" },
            { id: "permissions", label: "权限与授权" },
            { id: "runtime", label: "运行时与 Manifest" },
          ]}
          active={store.pluginTab}
          onSelect={(v) => store.set({ pluginTab: v as "installed" | "permissions" | "runtime" })}
          actPrefix="plugin-tab"
        />
      </div>
      {body}
    </>
  );
}
