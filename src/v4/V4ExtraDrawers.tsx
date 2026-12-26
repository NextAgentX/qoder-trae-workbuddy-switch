import { useShallow } from "zustand/react/shallow";
import { useEffect, useState } from "react";
import { toast } from "sonner";

import { isDemoMode } from "@/lib/api/client";
import { getLocalProfile, saveLocalProfile, type LocalProfileSnapshot } from "@/lib/api/policies";
import { V4Drawer } from "./ui";
import { useV4Store } from "./store";
import { DemoBadge } from "./features/shared/DemoBadge";

export function DesignNotesDrawer({ onClose }: { onClose: () => void }) {
  const items = [
    ["01 · 无全局切换器，页内聚合分类", "顶栏只保留侧栏折叠、网关运行状态、搜索 / 命令面板、悬浮窗、标注、设计说明、主题。账号页页内筛选平台并按平台 / 区域分组；额度页聚合全部平台并显示外部平台余额卡；会话页按平台 + 客户端筛选。"],
    ["02 · 平台插件进入页内平台 tab", "WorkBuddy（17 项）/ Trae（10 项）/ Qoder（6 项）向「配置与接入 / 自动化 / 隐私与安全」贡献页内平台 tab 与分区，并常驻「通用能力」区；只列有贡献的平台（Qoder 无隐私分区则不出现）。平台插件不再接管整个目的地。"],
    ["03 · 外部平台不再占位", "豆包等外部平台不注册配置 / 自动化 / 隐私 / 扩展页面，只在账号与额度等适用位置显示账号与余额；不产生整页占位或假开关。路由、网关保持全局统一。"],
    ["04 · 写操作作用域安全", "行内操作携带行所属 scope；「设为当前」只改该账号所属平台 / 区域的当前账号；批量跨平台操作先确认受影响平台列表；添加账号与新建 Key 必须显式选择平台 / 作用域，不猜上下文。"],
    ["05 · 工作台闭环", "概览行动收件箱每项带平台徽标；账号切号存活确认（WS-2）、额度处方、质量账本、会话连续性（X2 fail-closed）与终端续跑命令继续保留。"],
    ["06 · 连接与治理", "网关独立 / 统一模式、Key / 模型 / 池 / 日志平台筛选与解释、企业 CA（WS-28）与重定向限制（WS-4）；路由规则全局管理，平台差异用 platform / scope 条件与 What-if 样本平台筛选表达。"],
    ["07 · 配置与扩展", "页内平台 tab + 常驻通用能力；项目 Profile 继承链仍在「配置与接入 › 通用能力 › 项目配置」；扩展页为全局插件清单 + 平台插件分组卡片，外部扩展先审权限再加载。"],
    ["08 · 验收与边界", "verify-iteration-2026-12-v4.cjs 覆盖无顶栏切换器、账号 / 额度 / 会话页内筛选、配置 / 自动化 / 隐私页内平台 tab 与通用能力、Qoder 无隐私分区、外部平台无占位、写操作作用域约束；与 ITERATION-2026-12-FUNCTIONAL-LOGIC.md 逐条对应。"],
  ];
  return (
    <V4Drawer
      title="v4 设计说明 · 迭代功能逻辑与交互原型 · 2026-12-18"
      onClose={onClose}
      wide
      data-role="design-notes"
      footer={<button type="button" className="btn primary" data-act="close-drawer" onClick={onClose}>关闭说明</button>}
    >
      <div className="v3-hero">
        <b>Buddy Switch 迭代功能逻辑与交互原型 v4</b>
        <p>在 v3 上下文分离的基础上，彻底移除顶栏全局「账号空间」切换器：页面默认聚合所有平台，平台 / 区域以功能页内的筛选、tab 与分组呈现；后端作用域隔离与写操作显式作用域保持不变。工作区与账号空间都不再占用顶栏。</p>
      </div>
      <div className="v3-list">
        {items.map(([title, desc]) => (
          <div className="v3-item" key={title}><b>{title}</b><small>{desc}</small></div>
        ))}
      </div>
      <div className="notice" style={{ marginTop: 12 }}>设计标注：顶栏「标注」开启后，所有 S / WP / X / WS 编号会贴在对应卡片、按钮或行旁，便于对照 <span className="code-inline">docs/specs/INTERACTION-REDESIGN-2026-12.md</span> 与 <span className="code-inline">docs/specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md</span>。</div>
    </V4Drawer>
  );
}

export function AxesDrawer({ onClose }: { onClose: () => void }) {
  return (
    <V4Drawer
      title="边界说明 · Agent / 配置 / 扩展"
      onClose={onClose}
      wide
      data-role="axes-drawer"
      footer={<button type="button" className="btn" data-act="close-drawer" onClick={onClose}>关闭</button>}
    >
      <div className="axes-grid">
        <div className="axis-card" data-axis="data">
          <div className="axis-head"><span className="chip info">数据</span><b>Agent 与数据作用域</b></div>
          <p>回答「数据属于谁」：scope = Agent × 区域（如 WorkBuddy 国内版 / 国际版、Trae 国内版、Qoder 国内版、豆包等外部 Agent），承载账号、凭据、额度账本与网关数据源。</p>
          <ul className="axis-list"><li>默认聚合展示所有 Agent，Agent 筛选 / 分组在功能页内完成</li><li>后端仍按 scope 隔离；行内写操作携带行所属 scope</li><li>不设顶栏全局账号空间切换器，也不作为插件</li></ul>
          <div className="axis-foot">功能页内筛选 · 写操作显式作用域 · 不是顶栏开关</div>
        </div>
        <div className="axis-card" data-axis="config">
          <div className="axis-head"><span className="chip info">配置</span><b>项目 Profile</b></div>
          <p>回答「当前项目的模型、MCP、规则在哪改」：仓库内的 <span className="code-inline">.buddy/profile.json</span>。</p>
          <ul className="axis-list"><li>只在「配置与接入 › 通用能力 › 项目配置」内打开和管理</li><li>没有 profile 就使用全局默认，不设顶栏开关</li><li>运行时按请求 cwdPrefix / overlay 解析；可提交 Git，不放密钥</li></ul>
          <div className="axis-foot">配置与接入页内 · 不是顶栏开关 · 不是插件</div>
        </div>
        <div className="axis-card" data-axis="cap">
          <div className="axis-head"><span className="chip info">能力</span><b>扩展</b></div>
          <p>回答「谁来做这件事」：Agent 适配、协议、入口、中间件、路由、导出、Wiring；Agent 插件的功能以页内 Agent tab / 分组呈现。</p>
          <ul className="axis-list"><li>内置随应用受信；外部默认不加载</li><li>最小权限逐项授权，可一键停用</li><li>卸载不丢账号与配置；未注册 Agent 不产生占位页</li></ul>
          <div className="axis-foot">侧栏「扩展」· 全局插件清单 + Agent 插件分组</div>
        </div>
      </div>
      <div className="axes-not-plugins" style={{ marginTop: 12 }}>
        <div className="notice"><b>不是插件：</b>Agent / 区域数据作用域、项目配置、界面偏好、凭据保险箱、审计 —— 它们是数据与配置边界，没有「安装 / 卸载」概念。</div>
        <div className="notice ok"><b>才是插件：</b>贡献「能力」的适配器与处理器；只能通过宿主与 CapabilityBroker 调用内核，不能直读账号库。</div>
      </div>
    </V4Drawer>
  );
}

export function ManifestDrawer({ onClose }: { onClose: () => void }) {
  return (
    <V4Drawer title="Manifest v2 · feishu-bridge" onClose={onClose} data-role="manifest-drawer"
      footer={<button type="button" className="btn" data-act="close-drawer" onClick={onClose}>关闭</button>}>
      <div className="pre">{`{
  "schemaVersion": 2,
  "id": "feishu-bridge",
  "kind": "entry",
  "version": "0.3.1",
  "runtime": "sidecar-jsonrpc",
  "capabilities": ["notify:send", "config:read"],
  "optionsSchema": { "webhookChannel": "string" }
}`}</div>
      <div className="notice" style={{ marginTop: 10 }}>外部插件不允许自带 UI（只能渲染 optionsSchema 表单，DP-8）；v1 不允许流式 on_event（DP-5）；sidecar 由 CapabilityBroker 代理一切。</div>
    </V4Drawer>
  );
}

const PLUGINS_META: Record<string, { name: string; kind: string; ver: string; builtin: boolean; status?: string; desc: string; group: string }> = {
  "platform-workbuddy": { name: "WorkBuddy 平台", kind: "platform", ver: "1.0", builtin: true, status: "on", desc: "平台声明与经宿主代理的签到 / 额度 / 切号适配；账号库与凭据归内核。", group: "账号与平台" },
  "entry-claude-code": { name: "Claude Code 接入", kind: "entry", ver: "1.0", builtin: true, status: "on", desc: "wiring plan / apply / verify / restore，接入向导入口。", group: "接入与协议" },
  "protocol-openai": { name: "OpenAI 协议", kind: "protocol", ver: "1.0", builtin: true, status: "on", desc: "Chat / Responses 入站与跨协议转换。", group: "接入与协议" },
  "protocol-anthropic": { name: "Anthropic 协议", kind: "protocol", ver: "1.0", builtin: true, status: "on", desc: "Messages 入站、流式事件与 thinking 块处理。", group: "接入与协议" },
  "proto-gemini": { name: "Gemini 协议（proto-gemini）", kind: "protocol", ver: "1.0", builtin: true, status: "planned", desc: "S3：/v1beta generateContent 与 streamGenerateContent 入站。", group: "接入与协议" },
  "export-markdown": { name: "会话 Markdown 导出", kind: "export", ver: "1.0", builtin: true, status: "on", desc: "本地会话记录导出为可读 Markdown（含模型 / 时间 / 工具摘要）。", group: "工具与导出" },
  "routing-rule-engine": { name: "确定性规则引擎", kind: "routing", ver: "1.0", builtin: true, status: "on", desc: "route_rules.json 纯函数求值；首条命中，零模型调用。", group: "路由与隐私" },
  "middleware-privacy-mask": { name: "隐私遮罩中间件", kind: "middleware", ver: "1.0", builtin: true, status: "on", desc: "fail-closed；同值同占位 {{KIND_8位}}；原值 0 落盘。", group: "路由与隐私" },
  "wiring-agent": { name: "Agent Wiring 2.0", kind: "wiring", ver: "1.0", builtin: true, status: "on", desc: "字节保真 · overlay 启动器 · 漂移检测与还原。", group: "接入与协议" },
  "page-sessions": { name: "会话", kind: "page", ver: "1.0", builtin: true, status: "on", desc: "侧栏「会话」页面入口（页面插件）：默认打开，关闭后隐藏侧栏入口与命令面板项，数据不受影响。", group: "页面" },
  "page-agent-binding": { name: "Agent 绑定", kind: "page", ver: "1.0", builtin: true, status: "on", desc: "侧栏「Agent」页面入口（页面插件）：默认打开，关闭后隐藏侧栏入口与命令面板项，数据不受影响。", group: "页面" },
  "feishu-bridge": { name: "feishu-bridge", kind: "entry", ver: "0.3.1", builtin: false, status: "external", desc: "外部 sidecar：把自动化结果桥接到飞书通知渠道，需要 CapabilityBroker 授权。", group: "接入与协议" },
};

export function PluginDetailDrawer({ id, onClose }: { id: string; onClose: () => void }) {
  const store = useV4Store(useShallow((s) => ({ consent: s.pluginConsent, set: s.set })));
  const p = PLUGINS_META[id] ?? PLUGINS_META["platform-workbuddy"];
  const status = p.builtin ? (p.status === "on" ? "已注册" : "规划中") : store.consent === "always" ? "已授权（始终）" : store.consent === "once" ? "已授权（仅本次）" : store.consent === "denied" ? "已拒绝" : "未加载 · 待授权";
  const ext = p.kind === "page" ? "page route" : p.kind === "protocol" ? "ProtocolAdapter" : p.kind === "middleware" ? "middleware chain" : p.kind === "routing" ? "routing rule engine" : p.kind === "wiring" ? "wiring target" : p.kind === "export" ? "export handler" : p.kind === "platform" ? "platform adapter" : "entry";
  return (
    <V4Drawer title={`扩展详情 · ${p.name}`} onClose={onClose} data-role="plugin-detail"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>关闭</button>{!p.builtin ? <button type="button" className="btn primary" data-act="open-consent" onClick={() => store.set({ drawer: { type: "consent" } })}>审阅权限</button> : null}</>}>
      <div className="plugin-foot" style={{ marginBottom: 10 }}><span className="kind">{p.kind === "page" ? "页面" : p.kind === "platform" ? "平台适配" : p.kind === "entry" ? "客户端接入" : p.kind === "protocol" ? "协议" : p.kind === "middleware" ? "中间件" : p.kind === "routing" ? "路由引擎" : p.kind === "wiring" ? "Wiring" : "导出"}</span><span className={`chip ${p.builtin ? "" : "warn"}`}>{p.builtin ? "内置" : "外部 · sidecar"}</span><span className="chip">v{p.ver}</span></div>
      <div className="kv"><span className="k">扩展 id</span><span className="v mono">{id}</span></div>
      <div className="kv"><span className="k">状态</span><span className="v">{status}</span></div>
      <div className="kv"><span className="k">描述</span><span className="v">{p.desc}</span></div>
      <div className="kv"><span className="k">能力权限</span><span className="v">{p.builtin ? "内置（受信任）" : "notify:send · config:read（需授权）"}</span></div>
      <div className="card" style={{ marginTop: 10, padding: 10 }} data-role="plugin-tech">
        <div className="tiny" style={{ fontWeight: 650, marginBottom: 4 }}>技术信息（开发用，不铺到主界面）</div>
        <div className="kv"><span className="k">kind</span><span className="v mono">{p.kind}</span></div>
        <div className="kv"><span className="k">runtime</span><span className="v mono">{p.builtin ? "builtin" : "sidecar-jsonrpc"}</span></div>
        <div className="kv"><span className="k">用途分组</span><span className="v">{p.group}</span></div>
        <div className="kv"><span className="k">提供扩展点</span><span className="v mono tiny">{ext}</span></div>
      </div>
      <div className="notice" style={{ marginTop: 10 }}>内置扩展随构建发布；外部扩展由 CapabilityBroker 代理，默认不加载。账号库、凭据与事务仍归内核。</div>
    </V4Drawer>
  );
}

export function MaskRuleAddDrawer({ onClose }: { onClose: () => void }) {
  const store = useV4Store(useShallow((s) => ({ maskCustom: s.maskCustom, addAudit: s.addAudit, set: s.set })));
  const [label, setLabel] = useState("");
  const [pattern, setPattern] = useState("");
  const [mode, setMode] = useState<"mask" | "block">("mask");
  const [error, setError] = useState("");
  return (
    <V4Drawer title="添加自定义遮罩规则" onClose={onClose} data-role="mask-rule-drawer"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button><button type="button" className="btn primary" data-write="" data-act="save-mask-rule" onClick={() => {
        if (!pattern.trim()) { setError("请填写匹配模式"); return; }
        if (pattern.length > 256) { setError("匹配模式限长 256"); return; }
        store.set({ maskCustom: [...store.maskCustom, { label: label.trim() || "CUSTOM", pattern: pattern.trim(), mode }] });
        store.addAudit("遮罩", `添加自定义遮罩规则 ${label.trim() || "CUSTOM"}（${mode}）`, "成功");
        toast("已添加自定义遮罩规则");
        onClose();
      }}>添加规则</button></>}>
      <label className="field"><span>规则标签</span><input id="mask-label" value={label} onChange={(e) => setLabel(e.target.value)} placeholder="例如 内部项目代号" /></label>
      <label className="field"><span>匹配模式（字面量 / RE2 正则，限长 256）</span><input id="mask-pattern" value={pattern} onChange={(e) => { setPattern(e.target.value); setError(""); }} placeholder="例如 Project-X" /></label>
      <label className="field"><span>命中动作</span><select id="mask-rule-mode" value={mode} onChange={(e) => setMode(e.target.value as "mask" | "block")}><option value="mask">mask · 替换为占位符</option><option value="block">block · 命中即阻断请求</option></select></label>
      {error ? <div className="notice bad" role="alert">{error}</div> : null}
      <div className="notice">同值同占位；规则只保存在本地配置。</div>
    </V4Drawer>
  );
}

export function SyncConfigDrawer({ onClose }: { onClose: () => void }) {
  const store = useV4Store(useShallow((s) => ({ sync: s.sync, addAudit: s.addAudit, set: s.set })));
  const [provider, setProvider] = useState(store.sync.provider || "WebDAV");
  const [endpoint, setEndpoint] = useState(store.sync.endpoint || "");
  const [pass, setPass] = useState("");
  const [error, setError] = useState("");
  return (
    <V4Drawer title="E2EE 同步配置" onClose={onClose} data-role="sync-config-drawer"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button><button type="button" className="btn primary" data-write="" data-act="save-sync" onClick={() => {
        if (!endpoint.trim()) { setError("请填写远端地址"); return; }
        store.set({ sync: { ...store.sync, configured: true, provider, endpoint: endpoint.trim() } });
        store.addAudit("同步", `配置 E2EE 同步（${provider}）`, "成功");
        toast("同步配置已保存（默认不自动同步，需手动点「立即同步」）");
        onClose();
      }}>保存配置</button></>}>
      <div style={{ marginBottom: 10 }}><DemoBadge /></div>
      <label className="field"><span>远端类型</span><select id="sync-provider" value={provider} onChange={(e) => setProvider(e.target.value)}><option>WebDAV</option><option>S3</option><option>网盘目录</option></select></label>
      <label className="field"><span>远端地址</span><input id="sync-endpoint" value={endpoint} onChange={(e) => { setEndpoint(e.target.value); setError(""); }} placeholder="https://dav.example.com/buddy" /></label>
      <label className="field"><span>同步口令（仅本机 keychain）</span><input id="sync-pass" type="password" value={pass} onChange={(e) => setPass(e.target.value)} placeholder="留空保持不变" /></label>
      {error ? <div className="notice bad" role="alert">{error}</div> : null}
      <div className="notice">客户端加密后再上传；不同步账号库与凭据；配置保存后仍默认关闭自动同步，需手动点「立即同步」。</div>
    </V4Drawer>
  );
}

export function MwConfigDrawer({ id, onClose }: { id: string; onClose: () => void }) {
  const store = useV4Store(useShallow((s) => ({ middleware: s.middleware, middlewareTimeout: s.middlewareTimeout, addAudit: s.addAudit, set: s.set })));
  const m = store.middleware.find((x) => x.id === id) ?? store.middleware[0];
  const [timeout, setTimeout] = useState(String(store.middlewareTimeout[m.id] ?? 50));
  return (
    <V4Drawer title={`中间件配置 · ${m.name}`} onClose={onClose} data-role="mw-config-drawer"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button><button type="button" className="btn primary" data-write="" data-act="save-mw-config" onClick={() => {
        const n = Math.max(1, Math.min(2000, Number(timeout) || 50));
        store.set({ middlewareTimeout: { ...store.middlewareTimeout, [m.id]: n } });
        store.addAudit("中间件", `保存 ${m.id} 超时 ${n} ms`, "成功");
        toast(`已保存 ${m.name} 超时配置：${n} ms`);
        onClose();
      }}>保存配置</button></>}>
      <div className="kv"><span className="k">中间件</span><span className="v mono">{m.id}</span></div>
      <div className="kv"><span className="k">挂点</span><span className="v">{m.hook}</span></div>
      <div className="kv"><span className="k">失败策略</span><span className="v">{m.id.includes("privacy") || m.id.includes("trim") ? <><span className="chip warn">fail-closed</span> 检测器异常即拒绝请求</> : <span className="chip">fail-open / 记录告警</span>}</span></div>
      <label className="field" style={{ marginTop: 12 }}><span>超时 timeoutMs（1–2000）</span><input id="mw-timeout-input" value={timeout} onChange={(e) => setTimeout(e.target.value)} inputMode="numeric" /></label>
      <div className="notice">超时超过整链 150 ms 预算时会被裁剪；保存写入 profile 覆写层。</div>
    </V4Drawer>
  );
}

export function GroupNewDrawer({ onClose }: { onClose: () => void }) {
  const store = useV4Store(useShallow((s) => ({ routeGroups: s.routeGroups, addAudit: s.addAudit, set: s.set })));
  const [id, setId] = useState("");
  const [name, setName] = useState("");
  const [strategy, setStrategy] = useState("按顺序故障转移");
  const [members, setMembers] = useState("");
  const [error, setError] = useState("");
  return (
    <V4Drawer title="新建路由组（虚模型）" onClose={onClose} data-role="group-new-drawer"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button><button type="button" className="btn primary" data-write="" data-act="save-group" onClick={() => {
        if (!id.trim() || !name.trim()) { setError("请填写虚拟模型 id 与显示名称"); return; }
        const list = members.split(/[,，]/).map((x) => x.trim()).filter(Boolean);
        if (!list.length) { setError("至少填写一个成员模型"); return; }
        store.set({ routeGroups: [...store.routeGroups, { id: id.trim(), name: name.trim(), enabled: true, strategy, members: list }] });
        store.addAudit("路由", `新建路由组 ${id.trim()}（${list.length} 个成员）`, "成功");
        toast(`路由组 ${name.trim()} 已创建`);
        onClose();
      }}>创建路由组</button></>}>
      <label className="field"><span>虚拟模型 id</span><input id="group-id" value={id} onChange={(e) => { setId(e.target.value); setError(""); }} placeholder="例如 fast" /></label>
      <label className="field"><span>显示名称</span><input id="group-name" value={name} onChange={(e) => setName(e.target.value)} placeholder="例如 fast（低延迟）" /></label>
      <label className="field"><span>策略</span><select id="group-strategy" value={strategy} onChange={(e) => setStrategy(e.target.value)}><option>按顺序故障转移</option><option>按健康度 + 缓存粘性</option><option>加权轮询</option></select></label>
      <label className="field"><span>成员模型（逗号分隔）</span><input id="group-members" value={members} onChange={(e) => setMembers(e.target.value)} placeholder="wb-cn/deepseek-chat, trae-global/kimi-k2" /></label>
      {error ? <div className="notice bad" role="alert">{error}</div> : null}
      <div className="notice">路由组解析为真实模型 id 后再进入规则与选号；v1 不做表达式脚本。</div>
    </V4Drawer>
  );
}

const PROFILE_LOCAL_TEMPLATE = JSON.stringify(
  { model: "wb-cn/deepseek-chat", mcpServers: ["filesystem"], middleware: { "history-trim": { enabled: true } } },
  null,
  2,
);

export function ProfileLocalDrawer({ onClose }: { onClose: () => void }) {
  const store = useV4Store(useShallow((s) => ({ addAudit: s.addAudit, set: s.set })));
  const [snapshot, setSnapshot] = useState<LocalProfileSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [text, setText] = useState(PROFILE_LOCAL_TEMPLATE);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [forceAvailable, setForceAvailable] = useState(false);

  async function load() {
    setLoading(true);
    setLoadError(null);
    try {
      const snap = await getLocalProfile();
      setSnapshot(snap);
      // 合法且非空才回填原文；不存在 / 损坏时给可编辑模板，避免把坏文本直接放进编辑器。
      setText(snap.valid && snap.content.trim() ? snap.content : PROFILE_LOCAL_TEMPLATE);
    } catch (e) {
      setLoadError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void load();
  }, []);

  /** 前端先校验必须是 JSON 对象；语法错 / 数组 / 标量都不调后端。 */
  function validateObject(raw: string): string | null {
    let parsed: unknown;
    try {
      parsed = JSON.parse(raw);
    } catch (e) {
      return `JSON 语法错误：${e instanceof Error ? e.message : String(e)}`;
    }
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
      return "内容必须是 JSON 对象（{ ... }），不能是数组或标量。";
    }
    return null;
  }

  async function handleSave(force: boolean) {
    const invalid = validateObject(text);
    if (invalid) {
      setSaveError(invalid);
      setForceAvailable(false);
      return;
    }
    setSaving(true);
    setSaveError(null);
    try {
      const snap = await saveLocalProfile(text, { force });
      setSnapshot(snap);
      setText(snap.content);
      // 保留 store.localProfile 内存字段与持久化（其它引用未删），但权威来源是后端落盘。
      store.set({ localProfile: { content: snap.content } });
      store.addAudit("配置", "保存个人覆写层 store_dir/profile.local.json", "成功");
      toast("个人覆写层已保存到本机 store_dir/profile.local.json");
      onClose();
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setSaveError(msg);
      // 后端在「已有文件损坏且未 force」时拒绝覆盖；展示强制覆盖入口。
      setForceAvailable(true);
      toast.error(`保存失败：${msg}`);
    } finally {
      setSaving(false);
    }
  }

  const corrupt = Boolean(snapshot && snapshot.exists && !snapshot.valid);
  const absent = Boolean(snapshot && !snapshot.exists);

  return (
    <V4Drawer title="个人覆写层 · profile.local.json（store_dir）" onClose={onClose} wide data-role="profile-local"
      footer={<><button type="button" className="btn" data-act="close-drawer" onClick={onClose}>取消</button>
        {forceAvailable ? (
          <button type="button" className="btn" data-write="" data-act="profile-local-force-save" disabled={saving || loading} onClick={() => void handleSave(true)}>
            {saving ? "强制保存中…" : "强制覆盖保存"}
          </button>
        ) : null}
        <button type="button" className="btn primary" data-write="" data-act="profile-local-save" disabled={saving || loading} onClick={() => void handleSave(false)}>
          {saving ? "保存中…" : "保存个人覆写"}
        </button>
      </>}>
      {isDemoMode() ? <div style={{ marginBottom: 10 }}><DemoBadge /></div> : null}
      {loading ? <div className="notice" role="status">正在读取 store_dir/profile.local.json…</div> : null}
      {loadError ? (
        <div className="notice bad" role="alert" data-role="profile-local-load-error" style={{ marginBottom: 10 }}>
          读取失败：{loadError}
          <button type="button" className="btn sm" style={{ marginLeft: 8 }} onClick={() => void load()}>重试</button>
        </div>
      ) : null}
      {snapshot ? <div className="tiny mono" data-role="profile-local-path" style={{ marginBottom: 8 }}>路径：{snapshot.path}</div> : null}
      {corrupt ? (
        <div className="notice bad" role="alert" data-role="profile-local-corrupt" style={{ marginBottom: 10 }}>
          已存在但无法解析为 JSON 对象，保存将被拒绝；可点「强制覆盖保存」用当前文本覆盖。
        </div>
      ) : null}
      {absent ? (
        <div className="notice" data-role="profile-local-absent" style={{ marginBottom: 10 }}>
          尚未创建 profile.local.json；以下为模板，保存后落盘到 store_dir（不进入 Git）。
        </div>
      ) : null}
      {saveError ? <div className="notice bad" role="alert" data-role="profile-local-save-error" style={{ marginBottom: 10 }}>{saveError}</div> : null}
      <div className="notice">只影响当前机器 / 当前用户，不进入 Git；与项目 profile 合并时个人层优先（不改变账号数据源）。</div>
      <label className="field" style={{ marginTop: 10 }}><span>profile.local.json（后端落盘到 store_dir，已加入 .gitignore）</span>
        <textarea rows={12} spellCheck={false} value={text} disabled={loading} onChange={(e) => { setText(e.target.value); setSaveError(null); }} />
      </label>
    </V4Drawer>
  );
}
