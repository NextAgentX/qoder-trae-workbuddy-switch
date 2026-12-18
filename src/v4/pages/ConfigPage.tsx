import { useShallow } from "zustand/react/shallow";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";

import { PlatformDestinationTabs, type GenericSection } from "../PlatformDestinationTabs";
import { Icon } from "../ui";
import { useV4Store } from "../store";

export function ConfigPage() {
  const navigate = useNavigate();
  const store = useV4Store(useShallow((s) => ({
    activeProject: s.activeProject, addAudit: s.addAudit, clients: s.clients, localProfile: s.localProfile,
    mcpServers: s.mcpServers, presets: s.presets, profile: s.profile, prompts: s.prompts,
    rules: s.rules, middleware: s.middleware, simApplied: s.simApplied, skills: s.skills,
    set: s.set, v4Tabs: s.v4Tabs, readonly: s.readonly, anno: s.anno,
  })));
  const p = store.profile;

  const guard = () => {
    if (store.readonly) { toast("只读模式下不可执行写操作"); return false; }
    return true;
  };
  const configTab = (id: string) => store.set({ v4Tabs: { ...store.v4Tabs, config: `gen:${id}` } });

  const mwOver = Object.fromEntries(store.middleware.map((m) => [m.id, m.on]));
  const draftPreview = store.rules.filter((r) => r.draft && !r.locked);
  const mcpWired = store.mcpServers.filter((m) => m.status === "wired").length;
  const mcpDrift = store.mcpServers.filter((m) => m.status === "drifted").length;
  const promptOn = store.prompts.filter((x) => x.installed).length;
  const effModel = p.model || "wb-cn/deepseek-chat";

  const projectNode = store.activeProject ? (() => {
    return (
      <>
        <div className="grid split-2">
          <section className="card">
            <div className="card-head">
              <h3>.buddy/profile.json</h3><span className="chip ok">已生效</span>
              <span className="card-sub">.buddy/profile.json</span><span className="grow" />
              <button type="button" className="btn sm ghost" data-act="pick-project|none" title="回到全局默认配置" onClick={() => { if (guard()) { store.set({ activeProject: null }); store.addAudit("配置", "解除项目 Profile 绑定", "成功"); toast("已解除绑定，回到全局默认配置"); } }}>解除绑定</button>
              {store.anno ? <span className="anno">X5 · WP-F</span> : null}
            </div>
            <div className="kv"><span className="k">当前项目</span><span className="v">{store.activeProject} <span className="chip info">仅影响配置</span></span></div>
            <div className="kv"><span className="k">个人覆写层</span><span className="v">{store.localProfile ? <><span className="chip ok">已创建</span> <span className="tiny mono">.buddy/profile.local.json</span></> : <> .buddy/profile.local.json <span className="chip">未创建</span></>}</span></div>
            <div className="kv"><span className="k">生效方式</span><span className="v">在项目目录用 <span className="code-inline">buddy-switch run</span> 启动客户端；运行时按请求 <span className="code-inline">cwdPrefix</span> / overlay 解析，不依赖界面选择</span></div>
            <div className="kv"><span className="k">覆盖项</span><span className="v">模型 {effModel} · MCP {store.mcpServers.length} · 提示词 {promptOn}/{store.prompts.length} · 中间件覆写</span></div>
            <div className="pre" style={{ marginTop: 10 }}>{`$ buddy-switch run -- claude\n`}<span className="muted"># 自动带出：默认模型 / MCP 服务器 / 提示词规则 / 中间件覆写</span></div>
            <div className="plugin-foot" style={{ marginTop: 10 }}>
              <button type="button" className="btn sm" data-act="open-profile" onClick={() => store.set({ drawer: { type: "profile" } })}><Icon name="file" size={12} /> 编辑 / 查看 JSON</button>
              <button type="button" className="btn sm" data-write="" data-act="copy-run" onClick={() => { try { void navigator.clipboard?.writeText("buddy-switch run -- claude").catch(() => {}); } catch { /* ignore */ } toast("已复制 run 命令"); }}><Icon name="copy" size={12} /> 复制 run 命令</button>
              {store.localProfile
                ? <><button type="button" className="btn sm" data-write="" data-act="open-profile-local" onClick={() => store.set({ drawer: { type: "profile-local" } })}>编辑个人覆写</button><button type="button" className="btn sm ghost" data-write="" data-act="profile-local-delete" onClick={() => { if (guard()) { store.set({ localProfile: null }); store.addAudit("配置", "删除个人覆写层 profile.local.json", "成功"); toast("已删除个人覆写层"); } }}>删除个人覆写</button></>
                : <button type="button" className="btn sm" data-write="" data-act="open-profile-local" onClick={() => store.set({ drawer: { type: "profile-local" } })}><Icon name="plus" size={12} /> 创建个人覆写层</button>}
            </div>
            <div className="notice" style={{ marginTop: 10 }}>建议把 <span className="code-inline">.buddy/profile.json</span> 提交到 Git（不含密钥）；个人差异写入 <span className="code-inline">.buddy/profile.local.json</span>（已加入 .gitignore，DP-11）。</div>
          </section>
          <section className="card">
            <div className="card-head"><h3>快捷入口</h3><span className="card-sub">项目配置只联动配置，不改账号数据</span></div>
            <div className="kv"><span className="k">路由规则组</span><span className="v">{draftPreview.length ? `${draftPreview[0].id} 草稿` : "全部已启用"} <Icon name="arrowRight" size={12} /></span></div>
            <div className="kv"><span className="k">MCP 服务器</span><span className="v">{store.mcpServers.length} 个{mcpDrift ? `（${mcpDrift} 个漂移）` : "（无漂移）"} <Icon name="arrowRight" size={12} /></span></div>
            <div className="kv"><span className="k">提示词 / 规则</span><span className="v">{store.prompts.length} 条（已启用 {promptOn}） <Icon name="arrowRight" size={12} /></span></div>
            <div className="kv"><span className="k">中间件覆写</span><span className="v">history-trim {mwOver["mw-history-trim"] ? "开" : "关"} <Icon name="arrowRight" size={12} /></span></div>
            <div className="plugin-foot" style={{ marginTop: 10 }}>
              <button type="button" className="btn sm" data-act="nav|routing" onClick={() => navigate("/v4/routing")}>去路由</button>
              <button type="button" className="btn sm" data-act="config-tab|wiring" onClick={() => configTab("wiring")}>看客户端接入</button>
              <button type="button" className="btn sm" data-act="config-tab|library" onClick={() => configTab("library")}>内容库</button>
            </div>
          </section>
        </div>
        <section className="card" style={{ marginTop: 12 }}>
          <div className="card-head"><h3>生效配置与继承链</h3><span className="card-sub">全局默认 → 数据作用域 · wb-cn → 项目覆盖（生效）；每一行都能回答「这个值从哪来」</span></div>
          <div className="inherit-row">
            <div className="inherit-k">默认模型<small>model</small></div>
            <div className="inherit-chain">
              <span className="layer none"><small>全局</small>—</span><span className="inherit-arrow">→</span>
              <span className="layer"><small>数据作用域 · wb-cn</small>wb-cn/deepseek-chat</span><span className="inherit-arrow">→</span>
              <span className="layer override"><small>项目覆盖 · 生效</small>{effModel}</span>
              <span className="grow" /><button type="button" className="btn sm ghost" data-act="open-profile" onClick={() => store.set({ drawer: { type: "profile" } })}>编辑</button>
            </div>
          </div>
          <div className="inherit-row">
            <div className="inherit-k">MCP 服务器<small>mcpServers</small></div>
            <div className="inherit-chain">
              <span className="layer none"><small>全局</small>—</span><span className="inherit-arrow">→</span>
              <span className="layer"><small>数据作用域 · wb-cn</small>filesystem · playwright</span><span className="inherit-arrow">→</span>
              <span className="layer override"><small>项目覆盖 · 生效</small>共 {store.mcpServers.length} 个（{mcpWired} wired{mcpDrift ? ` · ${mcpDrift} 漂移` : ""}）</span>
              <span className="grow" /><button type="button" className="btn sm ghost" data-act="open-diff" onClick={() => store.set({ drawer: { type: "diff" } })}>查看差异</button><button type="button" className="btn sm ghost" data-act="config-tab|library" onClick={() => configTab("library")}>管理 MCP</button>
            </div>
          </div>
          <div className="inherit-row">
            <div className="inherit-k">提示词 / 规则<small>prompts &amp; rules</small></div>
            <div className="inherit-chain">
              <span className="layer none"><small>全局</small>—</span><span className="inherit-arrow">→</span>
              <span className="layer"><small>数据作用域 · wb-cn</small>代码评审风格</span><span className="inherit-arrow">→</span>
              <span className="layer override"><small>项目覆盖 · 生效</small>共 {store.prompts.length} 条（已启用 {promptOn}）</span>
              <span className="grow" /><button type="button" className="btn sm ghost" data-act="config-tab|library" onClick={() => configTab("library")}>查看内容库</button>
            </div>
          </div>
          <div className="inherit-row">
            <div className="inherit-k">路由规则<small>route_rules</small></div>
            <div className="inherit-chain">
              <span className="layer none"><small>全局</small>—</span><span className="inherit-arrow">→</span>
              <span className="layer"><small>数据作用域 · wb-cn</small>{store.rules.filter((r) => !r.locked).map((r) => r.id).join(" · ")}</span><span className="inherit-arrow">→</span>
              <span className="layer override"><small>项目覆盖 · 生效</small>night-cheap（{store.simApplied ? "已启用" : "草稿"}）{draftPreview.length > 1 || (draftPreview.length === 1 && draftPreview[0].id !== "night-cheap") ? ` · 另有草稿 ${draftPreview.filter((d) => d.id !== "night-cheap").map((d) => d.id).join("、")}` : ""}</span>
              <span className="grow" /><button type="button" className="btn sm ghost" data-act="nav|routing" onClick={() => navigate("/v4/routing")}>去路由</button>
            </div>
          </div>
          <div className="inherit-row">
            <div className="inherit-k">中间件<small>middleware</small></div>
            <div className="inherit-chain">
              <span className="layer none"><small>全局</small>全部默认关</span><span className="inherit-arrow">→</span>
              <span className="layer"><small>数据作用域 · wb-cn</small>privacy-mask · {mwOver["mw-privacy-mask"] ? "开" : "关"}</span><span className="inherit-arrow">→</span>
              <span className="layer override"><small>项目覆盖 · 生效</small>history-trim · {mwOver["mw-history-trim"] ? "开" : "关"}</span>
              <span className="grow" /><button type="button" className="btn sm ghost" data-act="nav|routing" onClick={() => { store.set({ routeTab: "mw" }); navigate("/v4/routing"); }}>去中间件</button>
            </div>
          </div>
        </section>
      </>
    );
  })() : (
    <section className="card">
      <div className="empty">
        <div style={{ display: "inline-flex" }}><Icon name="file" size={22} /></div>
        <h3>未绑定项目</h3>
        <p>当前直接使用全局默认配置。项目配置来自仓库内的 <span className="code-inline">.buddy/profile.json</span>，只覆盖当前项目的模型 / MCP / 规则 / 中间件，不改变账号数据源；没有 profile 就不需要额外开关。</p>
        <button type="button" className="btn primary" data-act="pick-project|workbuddy-switch" onClick={() => { if (guard()) { store.set({ activeProject: "workbuddy-switch" }); store.addAudit("配置", "绑定项目 workbuddy-switch", "成功"); toast("已绑定项目 workbuddy-switch"); } }}>打开项目 workbuddy-switch</button>
      </div>
    </section>
  );

  const clients = [
    ["claude-code", "Claude Code", "~/.claude/settings.json"],
    ["codex", "Codex", "~/.codex/config.toml"],
    ["opencode", "OpenCode", "~/.config/opencode/opencode.jsonc"],
    ["dsh", "DSH", "（配置格式不固定）"],
  ];

  const wiringNode = (
    <>
      <div className="notice">Wiring 2.0（WP-F）：预检 → 备份 → 原子写 → 回读校验 → 还原；字节级保真，保留外部条目与注释。漂移会进入概览行动收件箱。<button type="button" className="btn sm" style={{ marginLeft: 8 }} data-act="open-diff" onClick={() => store.set({ drawer: { type: "diff" } })}>查看 Codex 配置差异</button></div>
      <div className="stack" style={{ marginTop: 12 }}>
        {clients.map(([id, label, path]) => {
          const st = store.clients[id];
          const statusLabel = st === "wired" ? "已接入 · 无漂移" : st === "drifted" ? "已接入 · 有漂移" : "未接入";
          const chip = st === "wired" ? "ok" : st === "drifted" ? "warn" : "";
          return (
            <div className="session-card" data-client-row={id} key={id}>
              <div className="session-main">
                <div className="session-title">{label} <span className={`chip ${chip}`} data-role="client-status" data-client={id}>{statusLabel}</span></div>
                <div className="session-meta"><span className="chip outline mono">{path}</span><span className="tiny">目标：模型 / MCP / 规则由项目 profile（如存在）下发，否则用全局默认</span></div>
              </div>
              <div className="plugin-foot">
                <button type="button" className="btn sm" data-write="" data-act={`client-plan|${id}`} onClick={() => { if (guard()) { store.addAudit("配置", `预检客户端 ${label}`, "成功"); toast(`${label} 预检通过：将写入 3 处托管块，保留外部条目`); } }}>预检</button>
                <button type="button" className="btn sm primary" data-write="" data-act={`client-apply|${id}`} onClick={() => { if (guard()) { store.set({ clients: { ...store.clients, [id]: "wired" } }); store.addAudit("配置", `应用客户端接入 ${label}`, "成功"); toast(`${label} 已应用并回读校验通过`); } }}>应用</button>
                <button type="button" className="btn sm" data-write="" data-act={`client-test|${id}`} onClick={() => { if (guard()) { store.addAudit("配置", `客户端 ${label} 测通`, "成功"); toast(`${label} 测通：HTTP 200`); } }}>测通</button>
                <button type="button" className="btn sm ghost" data-write="" data-act={`client-restore|${id}`} onClick={() => { if (guard()) { store.set({ clients: { ...store.clients, [id]: "not-wired" } }); store.addAudit("配置", `还原客户端 ${label} 到备份`, "成功"); toast(`${label} 已从备份还原`); } }}>还原</button>
              </div>
            </div>
          );
        })}
      </div>
    </>
  );

  const mcpChip = (s: string) => s === "wired" ? <span className="chip ok">wired</span> : s === "drifted" ? <span className="chip warn">drifted</span> : s === "testing" ? <span className="chip info">testing…</span> : <span className="chip">not-wired</span>;
  const libraryNode = (
    <div className="grid cols-3">
      <section className="card">
        <div className="card-head"><h3>MCP 服务器</h3><span className="chip ok">H 已落地</span><span className="grow" /><button type="button" className="btn sm" data-write="" data-act="open-mcp-add" onClick={() => { if (guard()) toast("添加 MCP 服务器：填写名称 / transport / target 后同步"); }}><Icon name="plus" size={12} /> 添加</button></div>
        {store.mcpServers.length ? store.mcpServers.map((m) => (
          <div className="kv" data-mcp={m.name} key={m.name} style={{ alignItems: "flex-start" }}>
            <span className="k mono">{m.name}<div className="tiny" style={{ fontWeight: 400 }}>{m.transport}</div></span>
            <span className="v" style={{ flexWrap: "wrap", justifyContent: "flex-end" }}>
              {mcpChip(m.status)}
              <button type="button" className="btn sm ghost" data-write="" data-act={`mcp-test|${m.name}`} onClick={() => { if (guard()) toast(`${m.name}：MCP initialize + tools/list 握手通过`); }}>测通</button>
              <button type="button" className="btn sm ghost" data-write="" data-act={`mcp-sync|${m.name}`} onClick={() => { if (guard()) { store.set({ mcpServers: store.mcpServers.map((x) => (x.name === m.name ? { ...x, status: "wired" } : x)) }); store.addAudit("配置", `同步 MCP ${m.name}`, "成功"); toast(`${m.name} 已对账同步到 Claude Code / Codex / OpenCode`); } }}>{m.status === "wired" ? "重新同步" : "同步"}</button>
            </span>
          </div>
        )) : <div className="empty" style={{ padding: 18 }}><p>还没有 MCP 服务器</p></div>}
        <div className="tiny" style={{ marginTop: 8 }}>对账式同步到 Claude Code / Codex / OpenCode；dsh 不支持。测通走 MCP initialize + tools/list 握手。</div>
      </section>
      <section className="card">
        <div className="card-head"><h3>提示词 / 规则</h3><span className="chip info">I 规划</span><span className="grow" /><button type="button" className="btn sm" data-write="" data-act="open-prompt-add" onClick={() => { if (guard()) toast("添加提示词 / 规则（备份 + 托管块 + 漂移检测）"); }}><Icon name="plus" size={12} /> 添加</button></div>
        {store.prompts.length ? store.prompts.map((x) => (
          <div className="kv" data-prompt={x.id} key={x.id}>
            <span className="k">{x.name}<div className="tiny" style={{ fontWeight: 400 }}>{x.desc || ""}</div></span>
            <span className="v">
              <span className="chip outline">{x.target}</span>
              <span className={`chip ${x.installed ? "ok" : ""}`}>{x.installed ? "已安装" : "未安装"}</span>
              <button type="button" className={`switch ${x.installed ? "on" : ""}`} data-write="" data-act={`prompt-toggle|${x.id}`} role="switch" aria-checked={x.installed} aria-label={`切换提示词 ${x.name}`} onClick={() => { if (guard()) store.set({ prompts: store.prompts.map((y) => (y.id === x.id ? { ...y, installed: !y.installed } : y)) }); }} />
            </span>
          </div>
        )) : <div className="empty" style={{ padding: 18 }}><p>暂无提示词 / 规则</p></div>}
        <div className="tiny" style={{ marginTop: 8 }}>沿用「备份 + 托管块 + 漂移检测 + 还原」范式，解析失败 0 写入。</div>
      </section>
      <section className="card">
        <div className="card-head"><h3>技能 Skills</h3><span className="chip">预设包可引用</span></div>
        {store.skills.map((x) => (
          <div className="kv" data-skill={x.id} key={x.id}>
            <span className="k">{x.name}<div className="tiny" style={{ fontWeight: 400 }}>{x.id} · {x.desc || ""}</div></span>
            <span className="v">
              <span className={`chip ${x.installed ? "ok" : ""}`}>{x.installed ? "已安装" : "未安装"}</span>
              <button type="button" className={`switch ${x.installed ? "on" : ""}`} data-write="" data-act={`skill-toggle|${x.id}`} role="switch" aria-checked={x.installed} aria-label={`切换技能 ${x.name}`} onClick={() => { if (guard()) store.set({ skills: store.skills.map((y) => (y.id === x.id ? { ...y, installed: !y.installed } : y)) }); }} />
            </span>
          </div>
        ))}
        <div className="tiny" style={{ marginTop: 8 }}>预设包（X10）走 declarative 插件形态；无在线市场 / 无自动更新（§6）。</div>
      </section>
    </div>
  );

  const presetsNode = (
    <>
      <div className="grid cols-3">
        {store.presets.map((preset) => (
          <section className="card" data-preset={preset.id} key={preset.id}>
            <div className="card-head"><h3>{preset.name}</h3><span className="chip">declarative · v1</span>{preset.applied ? <span className="chip ok">已导入</span> : null}</div>
            <div className="tiny" style={{ lineHeight: 1.65 }}><b>{preset.items.length} 项</b> · {preset.items.slice(0, 3).join("；")}{preset.items.length > 3 ? "…" : ""}</div>
            <div className="plugin-foot" style={{ marginTop: 10, flexWrap: "wrap" }}>
              {preset.items.slice(0, 4).map((it) => <span className="chip outline" key={it}>{it}</span>)}
            </div>
            <div className="plugin-foot" style={{ marginTop: 10 }}>
              <button type="button" className="btn sm" data-act={`preset-preview|${preset.id}`} onClick={() => { if (guard()) { store.addAudit("配置", `预览预设 ${preset.name}`, "成功"); toast(`将导入 ${preset.items.length} 项：${preset.items.join("；")}`); } }}>预览变更</button>
              <button type="button" className="btn sm primary" data-write="" data-act={`preset-import|${preset.id}`} onClick={() => { if (!guard()) return; store.set({ presets: store.presets.map((x) => (x.id === preset.id ? { ...x, applied: true } : x)) }); store.addAudit("配置", `导入预设 ${preset.name}`, "成功"); toast(`预设「${preset.name}」已导入`); }}>{preset.applied ? "重新导入" : "导入"}</button>
            </div>
          </section>
        ))}
      </div>
      <div className="notice" style={{ marginTop: 12 }}>预设包只是带清单的本地文件（可 git 分享）；导入前必须显示「将改动哪些配置」并走插件平台 v2 校验，<b>不做插件市场 / 在线预设市场 / 远程清单下载</b>（§6）。</div>
    </>
  );

  const generic: GenericSection[] = [
    { id: "project", label: "项目配置", node: projectNode },
    { id: "wiring", label: "客户端接入", node: wiringNode },
    { id: "library", label: "内容库", node: libraryNode },
    { id: "presets", label: "预设包", node: presetsNode },
  ];

  return (
    <PlatformDestinationTabs
      dest="config"
      eyebrow="配置 · 页内平台 tab + 通用能力"
      anno="X5 · WP-F · 第二波 H/I · X10 · 页内平台分类"
      title="配置与接入"
      subtitle="页内平台 tab 只列有配置能力的平台（WorkBuddy / Trae / Qoder），由各自插件贡献账号与登录、客户端、CLI、端口与网络等分区；项目配置（.buddy/profile.json）、客户端接入、内容库与预设包是内核通用能力，常驻可用且与平台无关。外部平台不产生配置占位。"
      actions={store.activeProject
        ? <><span className="chip info">当前项目：{store.activeProject}</span><button type="button" className="btn" data-act="open-profile" onClick={() => store.set({ drawer: { type: "profile" } })}><Icon name="file" size={14} /> Profile JSON</button></>
        : <span className="chip">全局默认配置</span>}
      generic={generic}
    />
  );
}
