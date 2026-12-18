import { useShallow } from "zustand/react/shallow";
import { useState, type ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";

import { Icon, PageHead, SegTabs } from "../ui";
import { useV4Store } from "../store";

const PLUGINS = [
  { id: "platform-workbuddy", name: "WorkBuddy 平台", kind: "platform", ver: "1.0", builtin: true, status: "on", desc: "平台声明与经宿主代理的签到 / 额度 / 切号适配；账号库与凭据归内核。" },
  { id: "entry-claude-code", name: "Claude Code 接入", kind: "entry", ver: "1.0", builtin: true, status: "on", desc: "wiring plan / apply / verify / restore，接入向导入口。" },
  { id: "protocol-openai", name: "OpenAI 协议", kind: "protocol", ver: "1.0", builtin: true, status: "on", desc: "Chat / Responses 入站与跨协议转换。" },
  { id: "protocol-anthropic", name: "Anthropic 协议", kind: "protocol", ver: "1.0", builtin: true, status: "on", desc: "Messages 入站、流式事件与 thinking 块处理。" },
  { id: "proto-gemini", name: "Gemini 协议（proto-gemini）", kind: "protocol", ver: "1.0", builtin: true, status: "planned", desc: "S3：/v1beta generateContent 与 streamGenerateContent 入站。" },
  { id: "export-markdown", name: "会话 Markdown 导出", kind: "export", ver: "1.0", builtin: true, status: "on", desc: "本地会话记录导出为可读 Markdown（含模型 / 时间 / 工具摘要）。" },
  { id: "routing-rule-engine", name: "确定性规则引擎", kind: "routing", ver: "1.0", builtin: true, status: "on", desc: "route_rules.json 纯函数求值；首条命中，零模型调用。" },
  { id: "middleware-privacy-mask", name: "隐私遮罩中间件", kind: "middleware", ver: "1.0", builtin: true, status: "on", desc: "fail-closed；同值同占位 {{KIND_8位}}；原值 0 落盘。" },
  { id: "wiring-agent", name: "Agent Wiring 2.0", kind: "wiring", ver: "1.0", builtin: true, status: "on", desc: "字节保真 · overlay 启动器 · 漂移检测与还原。" },
  { id: "feishu-bridge", name: "feishu-bridge", kind: "entry", ver: "0.3.1", builtin: false, status: "external", desc: "外部 sidecar：把自动化结果桥接到飞书通知渠道，需要 CapabilityBroker 授权。" },
];

const PLUGIN_GROUPS: Record<string, { label: string; kinds: string[] | null }> = {
  all: { label: "全部", kinds: null },
  accounts: { label: "账号与平台", kinds: ["platform"] },
  connect: { label: "接入与协议", kinds: ["entry", "protocol", "wiring"] },
  routing: { label: "路由与隐私", kinds: ["routing", "middleware"] },
  tools: { label: "工具与导出", kinds: ["export"] },
};
const KIND_LABEL: Record<string, string> = { platform: "平台适配", export: "导出", entry: "客户端接入", protocol: "协议", middleware: "中间件", routing: "路由引擎", wiring: "Wiring" };

const PLATFORM_PLUGINS = [
  { pid: "workbuddy", id: "platform-workbuddy", name: "WorkBuddy 平台", featureCount: 17, dests: ["config", "automation", "trust"], missing: [] as string[] },
  { pid: "trae", id: "platform-trae", name: "Trae 平台", featureCount: 10, dests: ["config", "automation", "trust"], missing: [] as string[] },
  { pid: "qoder", id: "platform-qoder", name: "Qoder 平台", featureCount: 6, dests: ["config", "automation"], missing: ["trust"] },
];
const DEST_LABEL: Record<string, string> = { config: "配置与接入", automation: "自动化", trust: "隐私与安全" };

export function PluginsPage() {
  const navigate = useNavigate();
  const store = useV4Store(useShallow((s) => ({
    pluginTab: s.pluginTab, pluginFilter: s.pluginFilter, pluginConsent: s.pluginConsent,
    pluginSnapshot: s.pluginSnapshot, addAudit: s.addAudit, set: s.set, v4Tabs: s.v4Tabs, anno: s.anno,
  })));
  const [reloadedAt, setReloadedAt] = useState<string | null>(null);

  const pending = store.pluginConsent === "pending" ? 1 : 0;
  const statusLabel = store.pluginConsent === "once" ? { text: "已授权（仅本次）", cls: "ok" }
    : store.pluginConsent === "always" ? { text: "已授权（始终）", cls: "ok" }
    : store.pluginConsent === "denied" ? { text: "已拒绝", cls: "bad" }
    : { text: "未加载 · 待授权", cls: "warn" };
  const groupCount = (g: string) => {
    const grp = PLUGIN_GROUPS[g];
    return grp?.kinds ? PLUGINS.filter((p) => grp.kinds!.includes(p.kind)).length : PLUGINS.length;
  };
  const activeGroup = PLUGIN_GROUPS[store.pluginFilter] ? store.pluginFilter : "all";
  const grp = PLUGIN_GROUPS[activeGroup];
  const filtered = activeGroup === "all" ? PLUGINS : PLUGINS.filter((p) => grp.kinds!.includes(p.kind));

  let body: ReactNode = null;
  if (store.pluginTab === "installed") {
    body = (
      <>
        <div className="toolbar" style={{ marginBottom: 4 }}>
          <span className="tiny" style={{ fontWeight: 600 }}>按用途</span>
          {Object.keys(PLUGIN_GROUPS).map((g) => (
            <button key={g} type="button" className={`chip ${activeGroup === g ? "info" : "outline"}`} style={{ cursor: "pointer" }} data-act={`plugin-filter|${g}`} onClick={() => store.set({ pluginFilter: g })}>{PLUGIN_GROUPS[g].label}<span className="chip-count">{groupCount(g)}</span></button>
          ))}
          <span className="grow" />
          <span className="tiny">技术类型收在详情里</span>
        </div>
        <div className="tiny" style={{ marginBottom: 10 }}>同一用途下可能包含不同技术扩展点；点「查看详情 → 技术信息」看 kind / runtime，不拿开发术语铺导航。</div>
        <div className="grid cols-3">
          {filtered.map((p) => {
            if (p.builtin) {
              const on = p.status === "on";
              return (
                <div className="plugin-card" data-plugin={p.id} key={p.id}>
                  <div className="plugin-top"><span className="kind">{KIND_LABEL[p.kind] || p.kind}</span><span className="chip">内置</span><span className="grow" /><span className={`chip ${on ? "ok" : ""}`}>{on ? "已注册" : "规划中"}</span></div>
                  <div><div className="plugin-name">{p.name}</div><div className="tiny mono">{p.id} · v{p.ver}</div></div>
                  <div className="plugin-desc">{p.desc}</div>
                  <div className="plugin-foot"><span className="tiny">{KIND_LABEL[p.kind] || "扩展点"}</span><span className="grow" /><button type="button" className="btn sm ghost" data-act={`plugin-detail|${p.id}`} onClick={() => store.set({ drawer: { type: "plugin-detail", payload: p.id } })}>查看详情</button></div>
                </div>
              );
            }
            return (
              <div className="plugin-card external" data-plugin={p.id} key={p.id}>
                <div className="plugin-top"><span className="kind">{KIND_LABEL[p.kind] || p.kind}</span><span className="chip warn">外部 · sidecar</span><span className="grow" /><span className={`chip ${statusLabel.cls}`} data-role="plugin-status">{statusLabel.text}</span></div>
                <div><div className="plugin-name">{p.name}</div><div className="tiny mono">{p.id} · v{p.ver}</div></div>
                <div className="plugin-desc">{p.desc}</div>
                <div className="plugin-foot">
                  <button type="button" className="btn sm primary" data-act="open-consent" onClick={() => store.set({ drawer: { type: "consent" } })}>审阅权限</button>
                  <button type="button" className="btn sm" data-act="open-manifest" onClick={() => store.set({ drawer: { type: "open-manifest" } })}>查看 Manifest</button>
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
          <div className="card-head"><h3>授权台账（CapabilityBroker）</h3><span className="card-sub">每次授权 / 撤销都写入审计；外部扩展默认不加载</span><span className="grow" /><span className="anno">WP-I</span></div>
          <table className="tbl"><thead><tr><th>扩展 / 能力</th><th>能力</th><th>授权范围</th><th>状态</th><th /></tr></thead><tbody>
            <tr><td>feishu-bridge <span className="chip">外部</span></td><td className="mono tiny">notify:send · config:read</td><td>{store.pluginConsent === "always" ? "始终允许" : store.pluginConsent === "once" ? "仅本次" : "—"}</td><td><span className={`chip ${statusLabel.cls}`}>{statusLabel.text}</span></td><td>{store.pluginConsent === "once" || store.pluginConsent === "always" ? <button type="button" className="btn sm danger" data-write="" data-act="revoke-plugin" onClick={() => { store.set({ pluginConsent: "pending" }); store.addAudit("权限", "撤销 feishu-bridge 的授权", "已撤销"); toast("已撤销 feishu-bridge 的授权"); }}>撤销</button> : <button type="button" className="btn sm" data-act="open-consent" onClick={() => store.set({ drawer: { type: "consent" } })}>审阅</button>}</td></tr>
            <tr><td>mw-privacy-mask <span className="chip">内置</span></td><td className="mono tiny">local:mask</td><td>始终（内置）</td><td><span className="chip ok">已注册</span></td><td /></tr>
            <tr><td>routing-rule-engine <span className="chip">内置</span></td><td className="mono tiny">route:evaluate</td><td>始终（内置）</td><td><span className="chip ok">已注册</span></td><td /></tr>
          </tbody></table>
        </section>
        <section className="card" style={{ marginTop: 12 }}>
          <div className="card-head"><h3>权限等级图例</h3></div>
          <div className="kv"><span className="k"><span className="chip ok">低</span> 读取本地非凭据配置</span><span className="v">可授予外部插件</span></div>
          <div className="kv"><span className="k"><span className="chip warn">中</span> 发通知、读写项目文件</span><span className="v">需逐项授权</span></div>
          <div className="kv"><span className="k"><span className="chip bad">高</span> 读取凭据 / 改账号库 / 执行进程</span><span className="v">永不向外部插件开放</span></div>
        </section>
      </>
    );
  } else {
    body = (
      <div className="grid cols-2">
        <section className="card">
          <div className="card-head"><h3>PluginHost</h3><span className="chip ok" data-role="plugin-snapshot">快照 v{store.pluginSnapshot}</span><span className="grow" /><span className="anno">S0</span>
            <button type="button" className="btn sm" data-write="" data-act="plugin-reload" onClick={() => { const next = store.pluginSnapshot + 1; store.set({ pluginSnapshot: next }); store.addAudit("插件", `PluginHost 热重载 → 快照 v${next}`, "成功"); setReloadedAt(new Date().toLocaleTimeString("zh-CN", { hour12: false })); toast(`插件宿主已热重载：快照 v${next}（进行中请求固定旧快照）`); }}><Icon name="refresh" size={12} /> 热重载</button></div>
          <div className="kv"><span className="k">LoadGate</span><span className="v">外部插件默认不加载</span></div>
          <div className="kv"><span className="k">热更新</span><span className="v">原子替换快照 · 进行中请求固定旧快照</span></div>
          <div className="kv"><span className="k">清单版本</span><span className="v">manifest v2（兼容读 v1）</span></div>
          <div className="tiny" style={{ marginTop: 6 }}>最近重载：{reloadedAt || "尚未重载"} · 失败自动保留上一快照</div>
        </section>
        <section className="card">
          <div className="card-head"><h3>外部运行时（S4）</h3><span className="chip">未开放</span></div>
          <div className="kv"><span className="k">运行时</span><span className="v">sidecar JSON-RPC（DP-1）</span></div>
          <div className="kv"><span className="k">钩子</span><span className="v">onRequest / onResponse（非流式 · DP-5）</span></div>
          <div className="kv"><span className="k">UI</span><span className="v">只允许 optionsSchema 表单（DP-8）</span></div>
          <div className="notice" style={{ marginTop: 10 }}>威胁模型拍板后才开放外部插件；当前原型仅演示授权交互。</div>
        </section>
      </div>
    );
  }

  return (
    <>
      <PageHead
        eyebrow="安全与扩展 · 全局插件清单"
        anno="WP-I · 第二期·上 §1.4 / §2 · 页内平台分类"
        title="扩展"
        subtitle="全局插件清单与运行时管理，不再按账号空间切换；平台插件以分组卡片展示，并向配置与接入 / 自动化 / 隐私与安全贡献页内平台分类。内置扩展随应用受信运行；外部扩展默认不加载，先审权限再授权。数据与配置永远不属于插件。"
        actions={<><span className="chip outline">9 内置</span><span className={`chip ${pending ? "warn" : "ok"}`}>外部 1 · {pending ? "待授权" : statusLabel.text}</span></>}
      />
      <section className="card" data-role="platform-plugin-group" style={{ marginBottom: 12 }}>
        <div className="card-head"><h3>平台功能插件分组</h3><span className="card-sub">全局插件清单；平台插件只向功能页内贡献自己的平台 tab / 分组</span><span className="grow" /><span className="chip outline">3 已注册 · 1 外部未注册</span></div>
        <div className="grid cols-3">
          {PLATFORM_PLUGINS.map((p) => (
            <div className="plugin-card" data-plugin-group={p.pid} key={p.pid}>
              <div className="plugin-top"><span className="kind">平台适配</span><span className="chip ok">已注册</span><span className="grow" /><span className="chip outline">{p.featureCount} 项 ready</span></div>
              <div><div className="plugin-name">{p.name}</div><div className="tiny mono">{p.id} · features[]</div></div>
              <div className="plugin-desc">页内平台 tab：{p.dests.map((d) => DEST_LABEL[d]).join(" / ")}{p.missing.length ? "；隐私与安全无平台分区（不出现占位）" : ""}。</div>
              <div className="plugin-foot"><span className="tiny">不接管整个目的地</span><span className="grow" /><button type="button" className="btn sm ghost" data-act={`open-platform-dest|config:${p.pid}`} onClick={() => { store.set({ v4Tabs: { ...store.v4Tabs, config: `p:${p.pid}:account` } }); navigate("/v4/config"); }}>去配置与接入查看</button></div>
            </div>
          ))}
        </div>
        <div className="v4-note" style={{ marginTop: 10 }}><b>豆包（外部平台）：</b>未注册平台功能插件，不进入配置 / 自动化 / 隐私的平台 tab；只在账号与额度等适用位置显示余额与账号，不产生整页占位。</div>
      </section>
      <div style={{ marginBottom: 12 }}>
        <SegTabs
          tabs={[{ id: "installed", label: "已安装" }, { id: "permissions", label: "权限与授权" }, { id: "runtime", label: "运行时与 Manifest" }]}
          active={store.pluginTab}
          onSelect={(v) => store.set({ pluginTab: v as "installed" | "permissions" | "runtime" })}
          actPrefix="plugin-tab"
        />
      </div>
      {body}
    </>
  );
}
