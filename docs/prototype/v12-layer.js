/* ===== v12 层：会话页两 tab（平台会话 | Agent 会话）+ 用量总览 / 供应商 / Agent 绑定 与真实 v4 口径对齐 =====
 *
 * v12 = v11（官方 Logo）之上追加的一层，不改 v11 已有代码：
 *   1) 会话页：页内两 tab「平台会话 | Agent 会话」。平台会话 = v11 原视图（只在其页头后插入 tab 条）；
 *      Agent 会话 = 新增双栏原型：左列表（搜索 / provider 过滤 / 刷新 + 按 provider 分组）+ 右阅读器
 *      （标题 / 元信息 chips / 复制续跑命令 / 删除二次确认 + 消息块：文本 / 思考过程 / 工具调用 / 工具结果）。
 *   2) 额度 › 用量总览：对齐真实 v4 实现（UsageStatsTab）口径 ——
 *      · 5 档时间范围：今日 / 近 7 天 / 近 14 天 / 近 30 天 / 全部（去掉「近 24 小时」）
 *      · 5 张 KPI 卡：请求数 / 总成本 / 真实 Tokens / 缓存命中率 / 成功率（不可点选，纯展示）
 *      · 趋势卡：指标切换按钮（成本 / 请求数 / Tokens / 缓存命中率）移到趋势卡头部；去掉「更多指标」
 *      · 「全部」范围改为按天趋势图（不再用 53 周热力图）
 *      · 工具栏：定价管理按钮 + 「同步会话日志」主按钮 + 「最近同步：YYYY-MM-DD HH:mm」tiny 行；去掉设置齿轮
 *      · 请求日志：固定 9 列（时间 / 应用 / 模型 / 输入 / 输出 / 缓存读 / 缓存写 / 成本 / 状态），每页 20 / 50 / 100，
 *        状态筛选：全部状态 / 成功（<400）/ 失败（≥400）
 *      · 供应商统计 / 模型统计：真实列口径（应用 / 成功率 / 平均延迟 / 缓存读 / 平均每请求）
 *      · 请求抽屉「请求明细」：状态 / 应用 / 模型 芯片 + 基本信息 + Token 拆分 + 成本拆分（USD）+ 错误信息
 *      · 定价抽屉「模型定价管理」：可编辑行（模型 ID / 显示名称 / 输入 / 输出 / 缓存读 / 缓存写）+ 保存定价
 *      · 空态：「当前范围暂无用量数据」+ 说明 + 立即同步
 *   3) 统一网关 › Agent 绑定：说明文案改为真实写入口径（写 provider baseUrl，按 apiFormat 拆 rootUrl / wire_api）；
 *      增补「校验全部」按钮（toast 汇总 已生效 / 漂移 / 未绑定）。
 */

/* ---------- 状态 ---------- */
if (!state.v12) {
  state.v12 = {
    sessionTab: "platform",   // platform | agent
    asProvider: "all",        // all | claude | codex
    asQuery: "",
    asSelected: "3f9a2c1e-7b64-4d0a-9f31-51c7e0a9b2d4",
    asDelete: null,
    pricing: null
  };
}

/* ==========================================================================
   A. 会话页 · Agent 会话
   ========================================================================== */
const V12_AS_PROVIDERS = [
  { providerId: "claude", label: "Claude Code" },
  { providerId: "codex", label: "Codex" }
];

const V12_AS_SESSIONS = [
  {
    providerId: "claude",
    sessionId: "3f9a2c1e-7b64-4d0a-9f31-51c7e0a9b2d4",
    title: "重构网关路由中间件并补齐单测",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch",
    sourcePath: "C:\\Users\\Jackey\\.claude\\projects\\D--workbuddy-switch\\3f9a2c1e-7b64-4d0a-9f31-51c7e0a9b2d4.jsonl",
    lastActiveAt: V9_NOW - 6 * 60 * 1000,
    messageCount: 5,
    sizeBytes: 48210,
    model: "claude-sonnet-4-5"
  },
  {
    providerId: "codex",
    sessionId: "0197c2d4-5a6b-7c8d-9e0f-1a2b3c4d5e6f",
    title: "排查 OpenCode 会话用量扫描漏记问题",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch",
    sourcePath: "C:\\Users\\Jackey\\.codex\\sessions\\2026\\12\\18\\rollout-2026-12-18T13-52-10-0197c2d4-5a6b-7c8d-9e0f-1a2b3c4d5e6f.jsonl",
    lastActiveAt: V9_NOW - 40 * 60 * 1000,
    messageCount: 4,
    sizeBytes: 31904,
    model: "gpt-5.2-codex"
  },
  {
    providerId: "claude",
    sessionId: "b1e0f3a2-8c47-4a15-b2d8-6f0a9c3e7d21",
    title: "修复 Windows 下 SQLite 文件锁导致的崩溃",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch",
    sourcePath: "C:\\Users\\Jackey\\.claude\\projects\\D--workbuddy-switch\\b1e0f3a2-8c47-4a15-b2d8-6f0a9c3e7d21.jsonl",
    lastActiveAt: V9_NOW - 2 * 3600 * 1000,
    messageCount: 3,
    sizeBytes: 22610,
    model: "claude-sonnet-4-5"
  },
  {
    providerId: "codex",
    sessionId: "0197a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b",
    title: "为 provider 预设添加本地模型条目",
    projectDir: "D:\\_02_Hermes\\AgentX\\reference\\magpie-main",
    sourcePath: "C:\\Users\\Jackey\\.codex\\sessions\\2026\\12\\17\\rollout-2026-12-17T21-08-44-0197a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.jsonl",
    lastActiveAt: V9_NOW - 18 * 3600 * 1000,
    messageCount: 2,
    sizeBytes: 15320,
    model: "gpt-5.2-codex"
  },
  {
    providerId: "claude",
    sessionId: "7d4c9e8b-2a10-4f63-9b7e-3c5d1a8f2e6c",
    title: "整理 README 与部署文档",
    projectDir: "D:\\_03_WorkBuddy\\workbuddy-switch\\docs",
    sourcePath: "C:\\Users\\Jackey\\.claude\\projects\\D--workbuddy-switch\\7d4c9e8b-2a10-4f63-9b7e-3c5d1a8f2e6c.jsonl",
    lastActiveAt: V9_NOW - 3 * V9_DAY,
    messageCount: 2,
    sizeBytes: 9880,
    model: "claude-haiku-4-5"
  }
];

const V12_AS_MESSAGES = {
  "3f9a2c1e-7b64-4d0a-9f31-51c7e0a9b2d4": [
    {
      role: "user", ts: V9_NOW - 21 * 60 * 1000,
      blocks: [{ kind: "text", text: "帮我把网关的路由中间件拆成独立模块，补上单测，跑 cargo check 确认没破。" }]
    },
    {
      role: "assistant", ts: V9_NOW - 20 * 60 * 1000, model: "claude-sonnet-4-5", inTok: 1840, outTok: 420,
      blocks: [
        { kind: "thinking", text: "先看 crates/buddy-switch-core/src/modules 下现有中间件注册方式，再决定拆到哪个文件；注意不要动 route 决策语义。" },
        { kind: "tool_call", toolName: "Read", title: "读 routing_middleware.rs", inputText: '{"file_path":"crates/buddy-switch-core/src/modules/routing_middleware.rs","limit":120}' }
      ]
    },
    {
      role: "assistant", ts: V9_NOW - 19 * 60 * 1000, model: "claude-sonnet-4-5", inTok: 3120, outTok: 760,
      blocks: [
        { kind: "tool_result", text: "ok · 120 lines read" },
        { kind: "text", text: "已把 `privacy_mask` / `route_rule` 两个中间件拆到 `routing_middleware/` 子模块，并补了 6 个单测。\n\n- 新增 `routing_middleware/mod.rs`（注册顺序不变）\n- `cargo check -p buddy-switch-core --lib` 通过" }
      ]
    },
    {
      role: "user", ts: V9_NOW - 18 * 60 * 1000,
      blocks: [{ kind: "text", text: "再确认一下 `wire_api` 的选择逻辑：openai-responses 的供应商绑到 codex 时要写 responses。" }]
    },
    {
      role: "assistant", ts: V9_NOW - 17 * 60 * 1000, model: "claude-sonnet-4-5", inTok: 2240, outTok: 510,
      blocks: [
        { kind: "tool_call", toolName: "Edit", title: "agent_wiring.rs", inputText: '{"file_path":"crates/buddy-switch-core/src/modules/agent_wiring.rs","old_string":"\\"wire_api\\": \\"chat\\"","new_string":"\\"wire_api\\": desired.wire_api"}' },
        { kind: "tool_result", text: "ok · 1 replacement", isError: false }
      ]
    }
  ],
  "0197c2d4-5a6b-7c8d-9e0f-1a2b3c4d5e6f": [
    {
      role: "user", ts: V9_NOW - 42 * 60 * 1000,
      blocks: [{ kind: "text", text: "OpenCode 的用量在总览里比本地 sqlite 里的数字少，帮我看看扫描器是不是漏了 V2 的表。" }]
    },
    {
      role: "assistant", ts: V9_NOW - 41 * 60 * 1000, model: "gpt-5.2-codex", inTok: 980, outTok: 240,
      blocks: [
        { kind: "tool_call", toolName: "shell", title: "ls ~/.local/share/opencode", inputText: '{"command":"ls ~/.local/share/opencode && sqlite3 opencode.db \\".tables\\""}' }
      ]
    },
    {
      role: "assistant", ts: V9_NOW - 40 * 60 * 1000, model: "gpt-5.2-codex", inTok: 1620, outTok: 380,
      blocks: [
        { kind: "tool_result", text: "opencode.db\nsession  session_message  session_v2  message" },
        { kind: "text", text: "有两套表：V1（`session` / `message`）和 V2（`session_v2` / `session_message`）。V2 里 `tokens.reasoning` 没并进 output，所以少算了一段。" }
      ]
    }
  ],
  "b1e0f3a2-8c47-4a15-b2d8-6f0a9c3e7d21": [
    {
      role: "user", ts: V9_NOW - 125 * 60 * 1000,
      blocks: [{ kind: "text", text: "Windows 上同时开两个实例时 sqlite 报 database is locked，帮我定位。" }]
    },
    {
      role: "assistant", ts: V9_NOW - 123 * 60 * 1000, model: "claude-sonnet-4-5", inTok: 1210, outTok: 360,
      blocks: [
        { kind: "thinking", text: "大概率是 busy_timeout 没设，或者连接持有写锁期间又开了第二个连接。" },
        { kind: "text", text: "根因：连接 A 在写事务里 block_on 了网络请求，连接 B 的 busy_timeout 只有 0。把 `busy_timeout` 提到 5s，并缩短持锁窗口。" }
      ]
    },
    {
      role: "assistant", ts: V9_NOW - 122 * 60 * 1000, model: "claude-sonnet-4-5", inTok: 540, outTok: 120,
      blocks: [{ kind: "tool_result", text: "error: permission denied while removing stale journal", isError: true }]
    }
  ],
  "0197a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b": [
    {
      role: "user", ts: V9_NOW - 18 * 3600 * 1000,
      blocks: [{ kind: "text", text: "本地部署的 ollama 和 lm studio 也加进 presets.go 的本地分类里。" }]
    },
    {
      role: "assistant", ts: V9_NOW - 18 * 3600 * 1000 + 45000, model: "gpt-5.2-codex", inTok: 740, outTok: 210,
      blocks: [{ kind: "text", text: "已在 `presets.go` 的 `local` 分类补上 Ollama（`http://127.0.0.1:11434/v1`）与 LM Studio（`http://127.0.0.1:1234/v1`），`go test ./internal/provider/...` 通过。" }]
    }
  ],
  "7d4c9e8b-2a10-4f63-9b7e-3c5d1a8f2e6c": [
    {
      role: "user", ts: V9_NOW - 3 * V9_DAY,
      blocks: [{ kind: "text", text: "README 里 Docker 部署那段和 docs/guides/DOCKER.md 对不上，同步一下。" }]
    },
    {
      role: "assistant", ts: V9_NOW - 3 * V9_DAY + 90000, model: "claude-haiku-4-5", inTok: 420, outTok: 96,
      blocks: [{ kind: "text", text: "已按 `docs/guides/DOCKER.md` 更新 README 的端口与卷挂载说明，并删掉了旧的 `docker-compose.yml` 片段。" }]
    }
  ]
};

function v12AsProviderLabel(pid) {
  for (const p of V12_AS_PROVIDERS) if (p.providerId === pid) return p.label;
  return String(pid);
}
function v12AsResumeCommand(s) {
  return s.providerId === "claude" ? "claude --resume " + s.sessionId : "codex resume " + s.sessionId;
}
function v12AsRelative(ms) {
  const diff = Math.max(0, V9_NOW - ms);
  const min = Math.floor(diff / 60000);
  if (min < 1) return "刚刚";
  if (min < 60) return min + " 分钟前";
  const hr = Math.floor(min / 60);
  if (hr < 24) return hr + " 小时前";
  const d = Math.floor(hr / 24);
  if (d < 30) return d + " 天前";
  return v9FmtFullTs(ms).slice(0, 10);
}
function v12AsClock(ms) {
  const d = new Date(ms);
  return String(d.getHours()).padStart(2, "0") + ":" + String(d.getMinutes()).padStart(2, "0") + ":" + String(d.getSeconds()).padStart(2, "0");
}
function v12AsDateTime(ms) { return v9FmtFullTs(ms).slice(0, 16); }
function v12AsBase(p) {
  const parts = String(p || "").replace(/[\\/]+$/, "").split(/[\\/]/);
  return parts[parts.length - 1] || "";
}
function v12AsKb(bytes) { return (Number(bytes || 0) / 1024).toFixed(1) + " KB"; }
function v12AsRoleLabel(role) { return role === "user" ? "用户" : role === "assistant" ? "助手" : role === "tool" ? "工具" : "系统"; }
function v12AsMsgMeta(m) {
  const parts = [];
  if (m.model) parts.push(m.model);
  if (m.inTok || m.outTok) parts.push("输入 " + v9Tok(m.inTok || 0) + " · 输出 " + v9Tok(m.outTok || 0));
  return parts.join(" · ");
}
function v12AsFindSession(id) {
  for (const s of V12_AS_SESSIONS) if (s.sessionId === id) return s;
  return null;
}
function v12AsFiltered() {
  const v = state.v12;
  const q = String(v.asQuery || "").trim().toLowerCase();
  return V12_AS_SESSIONS.filter((s) => {
    if (v.asProvider !== "all" && s.providerId !== v.asProvider) return false;
    if (!q) return true;
    return [s.title, s.projectDir, s.sourcePath, s.sessionId, v12AsProviderLabel(s.providerId)]
      .join(" ")
      .toLowerCase()
      .includes(q);
  });
}

/* ---------- 会话页 tab 条（插在页头之后） ---------- */
function v12SessionTabs() {
  const tab = state.v12.sessionTab;
  const mk = (id, label, count) =>
    `<button class="tab ${tab === id ? "on" : ""}" role="tab" aria-selected="${tab === id}" data-act="v12-session-tab|${id}" data-role="v12-session-tab-${id}">${esc(label)}<span class="tab-count">${count}</span></button>`;
  return `<div class="tabs v12-session-tabs" role="tablist" aria-label="会话来源" data-role="v12-session-tabs">
    ${mk("platform", "平台会话", 5)}
    ${mk("agent", "Agent 会话", V12_AS_SESSIONS.length)}
    <span class="v12-tabs-note">平台会话来自平台账号池；Agent 会话扫描本机 Claude Code / Codex 的 JSONL 记录（只读）</span>
  </div>`;
}

const __v12PrevSessionsView = VIEWS.sessions;
VIEWS.sessions = function () {
  if (state.v12.sessionTab === "agent") return v12AgentSessionsView();
  let html = __v12PrevSessionsView.apply(this, arguments);
  // 平台会话 = v11 原视图：把 tab 条插在 pageHead（.page-actions 之后）与正文之间。
  const actionsIdx = html.indexOf('<div class="page-actions">');
  if (actionsIdx >= 0) {
    const endMark = "</div>\n  </div>";
    const end = html.indexOf(endMark, actionsIdx);
    if (end >= 0) {
      const cut = end + endMark.length;
      return html.slice(0, cut) + v12SessionTabs() + html.slice(cut);
    }
  }
  return v12SessionTabs() + html;
};

/* ---------- 会话页 · Agent 会话视图 ---------- */
function v12AsBlockHtml(block) {
  const kind = block.kind || "text";
  if (kind === "thinking") {
    return `<details class="v12-as-fold" data-block="thinking"><summary>思考过程<span class="tiny">${esc(String(block.text || "").slice(0, 80))}</span></summary><pre class="pre">${esc(block.text || "")}</pre></details>`;
  }
  if (kind === "tool_call") {
    return `<details class="v12-as-fold" data-block="tool_call" data-tool="${esc(block.toolName || "unknown")}"><summary>工具调用 · ${esc(block.toolName || "unknown")}<span class="tiny">${esc(block.title || String(block.inputText || "").slice(0, 80))}</span></summary><pre class="pre">${esc(block.inputText || block.title || block.text || "")}</pre></details>`;
  }
  if (kind === "tool_result") {
    const label = block.isError ? "工具结果（错误）" : "工具结果";
    return `<details class="v12-as-fold ${block.isError ? "err" : ""}" data-block="tool_result"><summary>${label}<span class="tiny">${esc(String(block.text || "").slice(0, 80))}</span></summary><pre class="pre">${esc(block.text || "（无输出）")}</pre></details>`;
  }
  return `<div class="v12-as-text">${esc(block.text || "（未知消息块）")}</div>`;
}

function v12AsMessageHtml(m) {
  const tone = m.role === "user" ? "info" : m.role === "assistant" ? "ok" : m.role === "tool" ? "warn" : "outline";
  const meta = v12AsMsgMeta(m);
  return `<div class="v12-as-msg" data-role="v12-as-msg" data-role-name="${esc(m.role)}">
    <div class="v12-as-msg-head"><span class="chip ${tone}">${esc(v12AsRoleLabel(m.role))}</span><span class="tiny">${esc(v12AsClock(m.ts))}</span>${meta ? `<span class="tiny">${esc(meta)}</span>` : ""}</div>
    ${(m.blocks || []).map(v12AsBlockHtml).join("")}
  </div>`;
}

function v12AgentSessionsView() {
  const v = state.v12;
  const all = V12_AS_SESSIONS;
  const counts = { all: all.length, claude: 0, codex: 0 };
  all.forEach((s) => { counts[s.providerId] = (counts[s.providerId] || 0) + 1; });
  const filtered = v12AsFiltered();
  const sel = v12AsFindSession(v.asSelected);
  const head = pageHead({
    eyebrow: "工作台",
    anno: "V12 · 会话",
    title: "会话",
    sub: "查看平台会话聚合，或浏览本机 Agent 会话记录。",
    actions: `<span class="chip outline">仅读取本机会话文件</span>`
  });

  const chips = `<button class="chip ${v.asProvider === "all" ? "info" : "outline"}" data-act="v12-as-provider|all" data-role="v12-as-provider-all" aria-pressed="${v.asProvider === "all"}">全部<span class="chip-count">${counts.all}</span></button>` +
    V12_AS_PROVIDERS.map((p) => `<button class="chip ${v.asProvider === p.providerId ? "info" : "outline"}" data-act="v12-as-provider|${p.providerId}" data-role="v12-as-provider-${p.providerId}" aria-pressed="${v.asProvider === p.providerId}">${esc(p.label)}<span class="chip-count">${counts[p.providerId] || 0}</span></button>`).join("");

  let itemsHtml = "";
  if (!filtered.length) {
    itemsHtml = `<div class="notice" data-role="v12-as-nomatch">没有匹配的会话：换个关键词，或把 provider 切回「全部」。</div>`;
  } else {
    const groups = V12_AS_PROVIDERS.map((p) => ({ label: p.label, list: filtered.filter((s) => s.providerId === p.providerId) })).filter((g) => g.list.length);
    itemsHtml = groups.map((g) => `${groups.length > 1 ? `<div class="tiny v12-as-group">${esc(g.label)} · ${g.list.length}</div>` : ""}` + g.list.map((s) => {
      const on = sel && sel.sessionId === s.sessionId;
      return `<button class="v12-as-item ${on ? "on" : ""}" data-act="v12-as-select|${esc(s.sessionId)}" data-session="${esc(s.sessionId)}" data-provider="${esc(s.providerId)}" aria-pressed="${on}">
        <span class="v12-as-item-top"><b>${esc(s.title || s.sessionId)}</b><span class="tiny">${esc(v12AsRelative(s.lastActiveAt))}</span></span>
        <span class="tiny v12-as-proj" title="${esc(s.projectDir || s.sourcePath)}">${esc(v12AsBase(s.projectDir) || v12AsBase(s.sourcePath))}</span>
        <span class="v12-as-item-meta"><span class="chip info">${esc(v12AsProviderLabel(s.providerId))}</span><span class="tiny">${s.messageCount} 条消息</span></span>
      </button>`;
    }).join("")).join("");
  }

  const listCard = `<section class="card v12-as-list" data-role="v12-as-list">
    <div class="card-head">
      <div><h3>本地 Agent 会话</h3><span class="card-sub">Claude Code 与 Codex 的 JSONL 会话记录</span></div>
      <span class="grow"></span>
      <button class="btn sm" data-act="v12-as-refresh" data-role="v12-as-refresh">${ICON.refresh} 刷新</button>
    </div>
    <div class="v12-as-listbody">
      <label class="v12-as-search">${ICON.search}<input id="v12-as-search" type="text" placeholder="搜索标题 / 项目 / 路径 / sessionId" value="${esc(v.asQuery)}" data-role="v12-as-search" aria-label="搜索 Agent 会话" autocomplete="off" /></label>
      <div class="v12-as-chips" role="group" aria-label="按 provider 筛选" data-role="v12-as-providers">${chips}</div>
      <div class="v12-as-items" data-role="v12-as-items">${itemsHtml}</div>
    </div>
  </section>`;

  let readerCard = "";
  if (!sel) {
    readerCard = `<section class="card v12-as-reader" data-role="v12-as-reader"><div class="empty" data-role="v12-as-reader-empty"><h3>选择左侧会话查看消息</h3><p>支持 Claude Code 与 Codex 的本机 JSONL 会话：消息块可折叠，删除会话前会二次确认。</p></div></section>`;
  } else {
    const msgs = V12_AS_MESSAGES[sel.sessionId] || [];
    const cmd = v12AsResumeCommand(sel);
    const confirming = v.asDelete === sel.sessionId;
    const deleting = sel.providerId === "claude";
    readerCard = `<section class="card v12-as-reader" data-role="v12-as-reader" data-session="${esc(sel.sessionId)}">
      <div class="v12-as-reader-head">
        <div class="v12-as-reader-title">
          <h3 data-role="v12-as-reader-title">${esc(sel.title || sel.sessionId)}</h3>
          <div class="v12-as-reader-actions">
            <button class="btn sm" data-act="v12-as-copy|${esc(sel.sessionId)}" data-role="v12-as-copy" title="${esc(cmd)}">${ICON.copy} 复制续跑命令</button>
            <button class="btn sm danger" data-act="v12-as-delete|${esc(sel.sessionId)}" data-role="v12-as-delete">删除</button>
          </div>
        </div>
        <div class="v12-as-metachips">
          <span class="chip info" data-role="v12-as-provider-chip">${esc(v12AsProviderLabel(sel.providerId))}</span>
          <span class="chip outline">${sel.messageCount} 条消息</span>
          <span class="chip outline">${esc(v12AsKb(sel.sizeBytes))}</span>
          ${sel.model ? `<span class="chip outline mono">${esc(sel.model)}</span>` : ""}
          <span class="tiny">最后更新 ${esc(v12AsDateTime(sel.lastActiveAt))}（${esc(v12AsRelative(sel.lastActiveAt))}）</span>
        </div>
        <div class="v12-as-path mono" data-role="v12-as-path">${esc(sel.sourcePath)}</div>
      </div>
      ${confirming ? `<div class="notice bad v12-as-confirm" data-role="v12-as-delete-confirm"><b>确认删除这个会话？</b> 将删除本机文件 <span class="mono">${esc(sel.sourcePath)}</span>${deleting ? `，并一并清理同目录下的附属目录 <span class="mono">&lt;sessionId&gt;/</span>（工具结果等落盘文件）` : ""}，删除后不可恢复。<div class="v12-as-confirm-actions"><button class="btn sm danger" data-act="v12-as-delete-confirm" data-role="v12-as-delete-confirm-btn">确认删除</button><button class="btn sm" data-act="v12-as-delete-cancel" data-role="v12-as-delete-cancel">取消</button></div></div>` : ""}
      <div class="v12-as-msgs" data-role="v12-as-msgs">${msgs.length ? msgs.map(v12AsMessageHtml).join("") : `<div class="empty" style="padding:18px"><p>这个会话没有可显示的消息。</p></div>`}</div>
    </section>`;
  }

  return `${head}${v12SessionTabs()}<div class="v12-as-grid" data-role="v12-as-grid">${listCard}${readerCard}</div>`;
}

/* ==========================================================================
   B. 额度 › 用量总览 —— 对齐真实 v4 实现口径
   ========================================================================== */
const V12_RANGES = [
  { id: "today", label: "今日" },
  { id: "7d", label: "近 7 天" },
  { id: "14d", label: "近 14 天" },
  { id: "30d", label: "近 30 天" },
  { id: "all", label: "全部" }
];
const V12_RANGE_IDS = V12_RANGES.map((r) => r.id);
function v12RangeLabel(id) {
  for (const r of V12_RANGES) if (r.id === id) return r.label;
  return V12_RANGES[0].label;
}
function v12SyncLine() {
  const at = state.v9.lastSyncAt;
  if (!at) return "尚未同步会话日志：点击「同步会话日志」导入本机 Claude Code / Codex 记录。";
  return "最近同步：" + v9FmtFullTs(at).slice(0, 16);
}

/* ---------- 工具栏 ---------- */
function v12UsageBar() {
  const V = state.v9;
  if (!V12_RANGE_IDS.includes(V.range)) V.range = "today";
  const rangeMenu = V.rangeOpen ? `<div class="v9-menu v9-range-menu" role="menu" data-role="v9-range-menu">
      ${V12_RANGES.map((r) => `<button class="v9-menu-item ${V.range === r.id ? "on" : ""}" role="menuitemradio" aria-checked="${V.range === r.id}" data-act="v9-range|${r.id}"><span>${esc(r.label)}</span>${V.range === r.id ? '<span class="v9-menu-check">✓</span>' : ""}</button>`).join("")}
      <div class="v9-menu-note">时区：本机 · 数据截至 14:32</div>
    </div>` : "";
  return `<div class="v9-usage-bar" data-role="v9-usage-bar">
    <div class="v9-ctl-wrap">
      <button class="btn v9-ctl-btn" data-act="v9-range-toggle" aria-haspopup="menu" aria-expanded="${V.rangeOpen}" data-role="v9-range-btn">${V9_IC.cal}<span data-role="v9-range-label">${esc(v12RangeLabel(V.range))}</span>${V9_IC.chev}</button>
      ${rangeMenu}
    </div>
    <div class="v9-ctl-wrap">
      <button class="btn v9-ctl-btn v9-pm-btn ${(V.provider !== "all" || V.model !== "all") ? "on" : ""}" data-act="v9-pm-toggle" aria-haspopup="menu" aria-expanded="${V.pmOpen}" data-role="v9-pm-btn">${V9_IC.funnel}<span class="v9-pm-label" data-role="v9-pm-label">${esc(v9PmLabel())}</span>${V9_IC.chev}</button>
      ${V.pmOpen ? v9PmMenu() : ""}
    </div>
    <div class="v9-ctl-wrap">
      <button class="btn v9-ctl-btn" data-act="v9-open-pricing" data-role="v9-pricing-btn">模型定价</button>
    </div>
    <span class="grow"></span>
    <span class="tiny v9-syncline" data-role="v9-sync-line">${esc(v12SyncLine())}</span>
    <button class="btn primary v9-sync-btn" data-act="v9-sync" title="扫描本机会话日志并汇总用量" data-role="v9-sync">${ICON.refresh}<span data-role="v9-sync-label">${V.syncing ? "同步中…" : "同步会话日志"}</span></button>
  </div>`;
}

/* ---------- 5 张 KPI 卡 ---------- */
function v12Hero(st) {
  const kpis = [
    { id: "requests", k: "请求数", v: v9Int(st.requests), s: "成功率 " + v9Pct(st.successRate, 1) },
    { id: "cost", k: "总成本", v: v9Money(st.cost), s: "真实 Tokens " + v9Tok(st.real) },
    { id: "tokens", k: "真实 Tokens", v: v9Tok(st.real), s: "新增输入 " + v9Tok(st.fresh) + " · 缓存写 " + v9Tok(st.cw) + " · 缓存读 " + v9Tok(st.cr) + " · 输出 " + v9Tok(st.out) },
    { id: "hitRate", k: "缓存命中率", v: v9Pct(st.hitRate), s: "缓存读 " + v9Tok(st.cr) + " / 可缓存输入 " + v9Tok(st.cacheable) },
    { id: "successRate", k: "成功率", v: v9Pct(st.successRate, 1), s: v9Int(st.requests) + " 条请求" }
  ];
  return `<section class="card v9-hero" data-role="v9-hero">
    <div class="v9-hero-top"><span class="v9-hero-cap">用量 KPI <span class="tiny">· 当前筛选范围 · 随范围与筛选联动</span></span></div>
    <div class="v12-kpis" role="group" aria-label="用量 KPI">
      ${kpis.map((x) => `<div class="v9-metric v12-kpi" data-kpi="${x.id}" data-role="v12-kpi-${x.id}">
        <span class="v9-metric-k">${esc(x.k)}</span>
        <b class="v9-metric-v">${esc(x.v)}</b>
        <small class="v9-metric-s">${esc(x.s)}</small>
      </div>`).join("")}
    </div>
  </section>`;
}

/* ---------- 趋势：全部范围 = 按天桶（369 天） ---------- */
const __v12PrevTrend = v9Trend;
v9Trend = function (rows, range) {
  if (range !== "all") return __v12PrevTrend(rows, range);
  const buckets = [];
  for (let i = 0; i < V9_HEAT_DAYS; i++) {
    const s = V9_HEAT_FIRST + i * V9_DAY;
    const d = new Date(s);
    buckets.push({ start: s, end: s + V9_DAY, label: (d.getMonth() + 1) + "-" + String(d.getDate()).padStart(2, "0") });
  }
  const sts = buckets.map(() => v9NewStats());
  for (let i = 0; i < rows.length; i++) {
    const idx = Math.floor((rows[i].t - V9_HEAT_FIRST) / V9_DAY);
    if (idx >= 0 && idx < sts.length) v9Acc(sts[idx], rows[i]);
  }
  return { gran: "day", buckets: buckets, stats: sts.map(v9Finalize) };
};

function v12FirstDate() {
  let min = 0;
  const rows = v9Records();
  for (let i = 0; i < rows.length; i++) if (!min || rows[i].t < min) min = rows[i].t;
  return min ? v9DayKey(min) : "—";
}

function v12TrendCard(rows, st) {
  const V = state.v9;
  const m = ["cost", "requests", "tokens", "hitRate"].includes(V.metric) ? V.metric : "cost";
  const tr = v9Trend(rows, V.range);
  const vals = tr.stats.map((s) => v9MetricValue(s, m));
  const maxV = Math.max.apply(null, vals.concat([0]));
  const sum = vals.reduce((a, b) => a + b, 0);
  const summary = m === "hitRate" ? "平均 " + v9Pct(st.hitRate) : "合计 " + v9MetricFmt(m, sum);
  const metrics = [["cost", "成本"], ["requests", "请求数"], ["tokens", "Tokens"], ["hitRate", "缓存命中率"]];
  return `<section class="card v9-trend" data-role="v9-trend">
    <div class="card-head">
      <div><h3>使用趋势</h3><span class="card-sub">${esc(v12RangeLabel(V.range))} · ${tr.gran === "hour" ? "按小时" : "按天"} · 最早记录 ${esc(v12FirstDate())}</span></div>
      <span class="grow"></span>
      <div class="v12-trend-metrics" role="group" aria-label="趋势指标" data-role="v9-trend-metrics">
        ${metrics.map(([id, label]) => `<button class="btn sm ${m === id ? "primary" : "ghost"}" data-act="v9-metric|${id}" data-trend-metric="${id}" aria-pressed="${m === id}">${esc(label)}</button>`).join("")}
      </div>
      <span class="tiny" data-role="v9-trend-sum">${esc(summary)}</span>
    </div>
    ${maxV <= 0 ? `<div class="v9-chart-empty" data-role="v9-chart-empty">当前范围暂无用量数据，调整筛选后再看趋势。</div>` : v9TrendSvg(tr, vals, maxV, m)}
  </section>`;
}

/* ---------- 明细三页签 ---------- */
function v12EmptyState() {
  return `<div class="empty" data-role="v9-empty"><h3>当前范围暂无用量数据</h3><p>同步本机 Claude Code（~/.claude/projects）或 Codex（~/.codex/sessions）会话日志后，这里会展示请求数、成本与趋势。</p><button class="btn primary" data-act="v9-sync">同步会话日志</button></div>`;
}

function v12DetailCard(rows) {
  const V = state.v9;
  const provs = v9GroupStats(rows, "provider");
  const models = v9GroupStats(rows, "model");
  const agentMap = {};
  for (let i = 0; i < rows.length; i++) {
    const r = rows[i];
    (agentMap[r.provider] = agentMap[r.provider] || {});
    agentMap[r.provider][r.agent] = true;
  }
  const dtabs = `<div class="v9-dtabs" role="tablist" data-role="v9-dtabs">
    <button class="v9-dtab ${V.dtab === "logs" ? "on" : ""}" role="tab" aria-selected="${V.dtab === "logs"}" data-act="v9-dtab|logs">请求日志<span class="v9-dcnt">${v9Int(rows.length)}</span></button>
    <button class="v9-dtab ${V.dtab === "providers" ? "on" : ""}" role="tab" aria-selected="${V.dtab === "providers"}" data-act="v9-dtab|providers">供应商统计<span class="v9-dcnt">${provs.length}</span></button>
    <button class="v9-dtab ${V.dtab === "models" ? "on" : ""}" role="tab" aria-selected="${V.dtab === "models"}" data-act="v9-dtab|models">模型统计<span class="v9-dcnt">${models.length}</span></button>
    <span class="grow"></span>
    ${V.dtab === "logs" ? `<label class="v9-sf"><span>状态</span><select class="v9-select" data-v9-select="status" aria-label="状态筛选" data-role="v9-status-filter"><option value="all" ${V.statusFilter === "all" ? "selected" : ""}>全部状态</option><option value="ok" ${V.statusFilter === "ok" ? "selected" : ""}>成功（&lt;400）</option><option value="err" ${V.statusFilter === "err" ? "selected" : ""}>失败（≥400）</option></select></label>` : ""}
  </div>`;
  let inner = "";
  if (!rows.length) {
    inner = v12EmptyState();
  } else if (V.dtab === "logs") {
    inner = v12LogsTable(rows);
  } else if (V.dtab === "providers") {
    inner = v12ProviderTable(v9SortList(provs, V.sortP), agentMap);
  } else {
    inner = v12ModelTable(v9SortList(models, V.sortM));
  }
  return `<section class="card v9-detail" data-role="v9-detail">${dtabs}${inner}</section>`;
}

function v12LogsTable(rows) {
  const V = state.v9;
  let logs = rows;
  if (V.statusFilter === "ok") logs = logs.filter((r) => r.status < 400);
  else if (V.statusFilter === "err") logs = logs.filter((r) => r.status >= 400);
  const sorted = logs.slice().reverse();
  const total = sorted.length;
  const ps = [20, 50, 100].includes(V.logPageSize) ? V.logPageSize : 20;
  const pages = Math.max(1, Math.ceil(total / ps));
  if (V.logPage > pages) V.logPage = pages;
  if (V.logPage < 1) V.logPage = 1;
  const pageRows = sorted.slice((V.logPage - 1) * ps, V.logPage * ps);
  const th = "<th>时间</th><th>应用</th><th>模型</th><th class=\"r\" title=\"新增输入（不含缓存）\">输入</th><th class=\"r\">输出</th><th class=\"r\" title=\"缓存读取\">缓存读</th><th class=\"r\" title=\"缓存写入\">缓存写</th><th class=\"r\">成本</th><th>状态</th>";
  const body = pageRows.map((r) => {
    const a = v9Agent(r.agent);
    const ok = r.status < 400;
    return `<tr class="v9-log-row" data-act="v9-req-open|${r.id}" data-req="${r.id}" tabindex="0" title="点击查看请求明细">
      <td class="mono tiny" style="white-space:nowrap">${esc(v9FmtTs(r.t))}</td>
      <td><span class="v9-ag-inline"><span class="v9-glyph sm" style="--gc:${a.c}">${esc(a.g)}</span><span class="nowrap">${esc(a.name)}</span></span></td>
      <td class="mono" style="white-space:nowrap">${esc(r.model)}</td>
      <td class="r mono">${v9Tok(r.in)}</td>
      <td class="r mono">${v9Tok(r.out)}</td>
      <td class="r mono">${v9Tok(r.cr)}</td>
      <td class="r mono">${v9Tok(r.cw)}</td>
      <td class="r mono">${v9Money(r.cost)}</td>
      <td><span class="v9-code ${ok ? "ok" : "bad"}">${r.status}</span></td>
    </tr>`;
  }).join("");
  const table = `<div class="tbl-wrap"><table class="tbl v9-logs-tbl" data-role="v9-logs-table"><thead><tr>${th}</tr></thead><tbody>${body || `<tr><td colspan="9"><div class="empty" style="padding:18px">当前状态筛选下没有请求。</div></td></tr>`}</tbody></table></div>`;
  const pagin = `<div class="v9-pagin" data-role="v9-pagination">
    <span class="tiny">共 ${v9Int(total)} 条记录</span><span class="grow"></span>
    <label class="v9-ps">每页 <select class="v9-select" data-v9-select="pageSize" aria-label="每页条数">${[20, 50, 100].map((n) => `<option value="${n}" ${ps === n ? "selected" : ""}>${n}</option>`).join("")}</select> 条</label>
    <button class="btn sm ghost" data-act="v9-log-page|-1" ${V.logPage <= 1 ? "disabled" : ""} aria-label="上一页">‹</button>
    <span class="v9-pg-info" data-role="v9-page-info">第 ${V.logPage} / ${pages} 页</span>
    <button class="btn sm ghost" data-act="v9-log-page|1" ${V.logPage >= pages ? "disabled" : ""} aria-label="下一页">›</button>
  </div>`;
  return table + pagin;
}

function v12ProviderTable(list, agentMap) {
  const V = state.v9;
  const head = `<th>供应商</th><th>应用</th>${v9SortHead("p", "requests", "请求数", V.sortP)}${v9SortHead("p", "real", "总 Tokens", V.sortP)}${v9SortHead("p", "cost", "成本", V.sortP)}${v9SortHead("p", "successRate", "成功率", V.sortP)}${v9SortHead("p", "avgMs", "平均延迟", V.sortP)}${v9SortHead("p", "cr", "缓存读", V.sortP)}`;
  const body = list.map((r) => {
    const agents = Object.keys(agentMap[r.key] || {});
    return `<tr data-provider="${esc(r.key)}">
      <td><b>${esc(v9ProviderLabel(r.key))}</b><div class="tiny mono">${esc(r.key)}</div></td>
      <td class="tiny" style="white-space:nowrap">${esc(agents.length ? agents.map((id) => v9Agent(id).name).join("、") : "—")}</td>
      <td class="r mono">${v9Int(r.requests)}</td>
      <td class="r mono">${v9Tok(r.real)}</td>
      <td class="r mono">${v9Money(r.cost)}</td>
      <td class="r mono">${v9Pct(r.successRate, 1)}</td>
      <td class="r mono">${r.avgMs > 0 ? (r.avgMs / 1000).toFixed(2) + " s" : "—"}</td>
      <td class="r mono">${v9Tok(r.cr)}</td>
    </tr>`;
  }).join("");
  return `<div class="tbl-wrap"><table class="tbl v9-stats-tbl" data-role="v9-provider-table"><thead><tr>${head}</tr></thead><tbody>${body}</tbody></table></div>`;
}

function v12ModelTable(list) {
  const V = state.v9;
  const head = `<th>模型</th>${v9SortHead("m", "requests", "请求数", V.sortM)}${v9SortHead("m", "real", "总 Tokens", V.sortM)}${v9SortHead("m", "cost", "成本", V.sortM)}${v9SortHead("m", "avgCost", "平均每请求", V.sortM, "总成本 ÷ 请求数")}${v9SortHead("m", "successRate", "成功率", V.sortM)}${v9SortHead("m", "cr", "缓存读", V.sortM)}`;
  const body = list.map((r) => `<tr data-model="${esc(r.key)}">
    <td class="mono">${esc(r.key)}</td>
    <td class="r mono">${v9Int(r.requests)}</td>
    <td class="r mono">${v9Tok(r.real)}</td>
    <td class="r mono">${v9Money(r.cost)}</td>
    <td class="r mono">${v9Money(r.requests ? r.cost / r.requests : 0)}</td>
    <td class="r mono">${v9Pct(r.successRate, 1)}</td>
    <td class="r mono">${v9Tok(r.cr)}</td>
  </tr>`).join("");
  return `<div class="tbl-wrap"><table class="tbl v9-stats-tbl" data-role="v9-model-table"><thead><tr>${head}</tr></thead><tbody>${body}</tbody></table></div>`;
}

/* ---------- 请求明细抽屉（真实字段口径） ---------- */
function v12ReqDrawer(d) {
  const rec = v9FindReq(d.payload);
  if (!rec) {
    return v9DrawerShell("请求明细", `<div class="empty"><h3>请求未找到</h3><p>这条记录可能已被清理。</p></div>`, `<button class="btn" data-act="close-drawer">关闭</button>`);
  }
  const a = v9Agent(rec.agent), pv = V9_PROVIDERS[rec.provider] || { name: rec.provider, models: {} };
  const price = pv.models[rec.model] || [0, 0, 0, 0];
  const cIn = rec.in * price[0] / 1e6, cOut = rec.out * price[1] / 1e6, cCr = rec.cr * price[2] / 1e6, cCw = rec.cw * price[3] / 1e6;
  const cTotal = cIn + cOut + cCr + cCw;
  const ok = rec.status < 400;
  const kv = (k, v, cls) => `<div class="kv"><span class="k">${k}</span><span class="v ${cls || ""}">${v}</span></div>`;
  const body = `
    <div class="v9-dr-head"><span class="v9-glyph" style="--gc:${a.c}">${esc(a.g)}</span><div><b>${esc(a.name)}</b><div class="tiny mono">${esc(rec.model)}</div></div><span class="grow"></span><span class="v9-code ${ok ? "ok" : "bad"}">${rec.status}</span></div>
    <div class="v12-req-chips"><span class="chip ${ok ? "ok" : "bad"}">${ok ? "成功" : "失败"} ${rec.status}</span><span class="chip info">${esc(a.name)}</span><span class="chip outline mono">${esc(rec.model)}</span></div>
    <div class="v9-dsec"><h4>基本信息</h4>
      ${kv("请求 ID", `<span class="mono" data-role="v9-req-id">${esc(rec.id)}</span><button class="btn sm ghost" data-act="v9-copy-req|${esc(rec.id)}" aria-label="复制请求 ID" title="复制请求 ID">${ICON.copy}</button>`)}
      ${kv("时间", esc(v9FmtFullTs(rec.t)), "mono")}
      ${kv("供应商", esc(v9ProviderLabel(rec.provider)))}
      ${kv("应用", esc(a.name))}
      ${kv("模型", esc(rec.model), "mono")}
      ${kv("请求模型", esc(rec.model), "mono")}
      ${kv("延迟", ok ? v9Sec(rec.ms) : "—", "mono")}
      ${kv("数据来源", rec.stream ? "会话 / 路由账本 · 流式" : "会话 / 路由账本")}
    </div>
    <div class="v9-dsec"><h4>Token 拆分</h4>
      ${kv("输入 Tokens", v9Int(rec.in) + " tokens")}
      ${kv("新增输入 Tokens", v9Int(rec.in) + " tokens")}
      ${kv("输出 Tokens", v9Int(rec.out) + " tokens")}
      ${kv("缓存读取", v9Int(rec.cr) + " tokens")}
      ${kv("缓存写入", v9Int(rec.cw) + " tokens")}
      ${kv("真实 Tokens 合计", v9Int(rec.real) + " tokens", "v9-strong")}
    </div>
    <div class="v9-dsec"><h4>成本拆分（USD）</h4>
      ${kv("输入成本", v9Usd(cIn))}
      ${kv("输出成本", v9Usd(cOut))}
      ${kv("缓存读成本", v9Usd(cCr))}
      ${kv("缓存写成本", v9Usd(cCw))}
      ${kv("合计成本", v9Usd(cTotal), "v9-strong")}
    </div>
    <div class="v9-dsec"><h4>错误信息</h4>
      ${ok ? `<div class="tiny">无错误（状态码 ${rec.status}）。</div>` : `<div class="notice bad" data-role="v9-req-error"><b>${rec.status}</b> · ${esc(rec.err || "上游返回错误")}</div>`}
    </div>`;
  return v9DrawerShell("请求明细", body, `<button class="btn" data-act="close-drawer">关闭</button>`);
}

/* ---------- 模型定价管理抽屉（可编辑） ---------- */
function v12PricingRows() {
  if (!state.v12.pricing) {
    const rows = [];
    V9_PROVIDER_ORDER.forEach((pid) => {
      const p = V9_PROVIDERS[pid];
      Object.keys(p.models).forEach((m) => {
        const pr = p.models[m];
        rows.push({ modelId: m, provider: p.name, displayName: m, input: pr[0], output: pr[1], cacheRead: pr[2], cacheWrite: pr[3] });
      });
    });
    state.v12.pricing = rows;
  }
  return state.v12.pricing;
}
function v12PricingDrawer() {
  const rows = v12PricingRows();
  const body = `<div class="notice" style="margin-bottom:10px">单价单位为 USD / 百万 tokens；内置价表可直接修改，保存后覆盖对应 modelId，未保存的修改不会生效。</div>
    <div class="v12-price-list" data-role="v9-price-list">
      ${rows.map((r, i) => `<div class="v12-price-card" data-price-model="${esc(r.modelId)}">
        <div class="v12-price-grid">
          <label>模型 ID<input type="text" value="${esc(r.modelId)}" readonly data-role="v12-price-id" /></label>
          <label>显示名称<input type="text" value="${esc(r.displayName)}" data-v12-price="${i}|displayName" aria-label="显示名称" /></label>
          <label>输入<input type="number" step="0.001" value="${r.input}" data-v12-price="${i}|input" aria-label="输入单价" /></label>
          <label>输出<input type="number" step="0.001" value="${r.output}" data-v12-price="${i}|output" aria-label="输出单价" /></label>
          <label>缓存读<input type="number" step="0.001" value="${r.cacheRead}" data-v12-price="${i}|cacheRead" aria-label="缓存读单价" /></label>
          <label>缓存写<input type="number" step="0.001" value="${r.cacheWrite}" data-v12-price="${i}|cacheWrite" aria-label="缓存写单价" /></label>
        </div>
      </div>`).join("")}
    </div>`;
  const foot = `<span class="tiny" data-role="v12-price-count">共 ${rows.length} 个模型</span><span class="grow"></span><button class="btn" data-act="close-drawer">关闭</button><button class="btn primary" data-act="v12-pricing-save" data-role="v12-pricing-save">保存定价</button>`;
  return v9DrawerShell("模型定价管理", body, foot, true);
}

/* ---------- 用量总览整体 ---------- */
function v12UsageOverview(agent) {
  const V = state.v9;
  if (agent !== "all" && V10_EXT_IDS.includes(agent)) {
    const a = V10_AGENTS[agent];
    return `<div class="card v10-ext-note" data-role="v10-usage-ext">
      <div class="v10-ext-note-body">
        <span class="v9-glyph v10-lg" style="--gc:${a.c}">${a.g}</span>
        <div class="v10-ext-note-txt">
          <h3>${esc(a.name)} 的用量记在独立账本</h3>
          <p>${esc(a.name)} 是账号型 Agent 插件：提供账号池与 2API（<span class="mono">127.0.0.1:${V10_EXT_PORT[agent]}</span>），但它的余额 / Token 不进入统一 Token 账本。下方「${esc(a.name)} · 余额与用量」卡就是它的趋势、模型、请求、密钥与积分。</p>
        </div>
        <button class="btn" data-act="v10-agent|all">看全部 Agent</button>
      </div>
    </div>`;
  }
  v10SanitizeFilters();
  const rows = v10Query();
  const st = v9Stats(rows);
  return `<div class="v9-usage" data-role="v9-usage" data-range="${esc(V.range)}" data-agent="${esc(V.agent)}" data-dtab="${esc(V.dtab)}" data-metric="${esc(V.metric)}" data-chart-style="${esc(V.settings.chart)}">
    ${v12UsageBar()}
    ${v10ActiveChips()}
    ${v12Hero(st)}
    ${v12TrendCard(rows, st)}
    ${v12DetailCard(rows)}
  </div>`;
}

/* 覆盖 v11 生效的函数绑定 */
v10UsageOverview = v12UsageOverview;
v9Hero = v12Hero;
v9TrendCard = v12TrendCard;
v9DetailCard = v12DetailCard;
v9LogsTable = v12LogsTable;
v9ProviderTable = v12ProviderTable;
v9ModelTable = v12ModelTable;
v9ReqDrawer = v12ReqDrawer;
v9PricingDrawer = v12PricingDrawer;
v9RangeLabel = v12RangeLabel;

/* ==========================================================================
   C. 统一网关 › 供应商 / Agent 绑定：v4 真实口径微调
   ========================================================================== */
const __v12PrevProvidersView = viewProviders;
viewProviders = function () {
  let html = __v12PrevProvidersView.apply(this, arguments);
  // 预设文案动态取数（展示用 76 条；真实后端 providers_presets.rs 落地 75 条顶层预设，差异见 spec）。
  html = html.replace(/从 76 条预设里挑一个/g, "从 " + PROVIDER_PRESETS.length + " 条预设里挑一个");
  return html;
};

const __v12PrevAgentBindingsView = viewAgentBindings;
viewAgentBindings = function () {
  let html = __v12PrevAgentBindingsView.apply(this, arguments);
  // 1) 写入口径说明：真实 v4 实现写的是「供应商 baseUrl + 供应商 API Key」，按 apiFormat 拆 baseUrl / rootUrl / wire_api。
  const noticeStart = html.indexOf('<div class="notice" style="margin-top:10px">');
  if (noticeStart >= 0) {
    const noticeEnd = html.indexOf("</div>", noticeStart);
    if (noticeEnd >= 0) {
      const notice = `<div class="notice" style="margin-top:10px" data-role="v12-ag-notice"><b>绑定时会发生什么（v4 真实口径）：</b> ① 把所选供应商的 <span class="mono">baseUrl</span> 与 API Key 写入该 Agent 配置的托管块；<span class="mono">baseUrl</span> 按 <span class="mono">apiFormat</span> 归一化 —— <span class="mono">anthropic</span> 不补 <span class="mono">/v1</span>（rootUrl 直接写 <span class="mono">ANTHROPIC_BASE_URL</span>），<span class="mono">openai-chat</span> / <span class="mono">openai-responses</span> 已带版本路径（/v1、/v4、/compatible-mode/v1）原样保留、裸主机才补 <span class="mono">/v1</span>；② Codex 托管块的 <span class="mono">wire_api</span> 随供应商 apiFormat：<span class="mono">openai-responses</span> → responses，其余 → chat；③ 写入字段：Claude Code <span class="mono">ANTHROPIC_BASE_URL / ANTHROPIC_AUTH_TOKEN / ANTHROPIC_MODEL</span>，Codex config 托管块，OpenCode <span class="mono">baseURL / model</span>，DSH <span class="mono">base_url / api_key / model</span>；其余用户配置原样保留；④ 写入后下次新会话生效，漂移可「重新应用」或「校验」。</div>`;
      html = html.slice(0, noticeStart) + notice + html.slice(noticeEnd + "</div>".length);
    }
  }
  // 2) 增补「校验全部」按钮（对齐真实 v4 AgentBindingTab 的 verify 入口）。
  const btn = `<button class="btn sm" data-act="v12-ag-verify" data-role="v12-ag-verify" title="对 4 个 Agent 重新校验托管块">校验全部</button>`;
  const marker = 'data-role="ag-list"';
  const idx = html.indexOf(marker);
  if (idx >= 0) {
    const headEnd = html.indexOf(">", idx);
    if (headEnd >= 0) html = html.slice(0, headEnd + 1) + btn + html.slice(headEnd + 1);
  } else {
    html = html.replace('<span class="anno">AG-1</span>', '<span class="anno">AG-1</span>' + btn);
  }
  return html;
};

/* 设计说明抽屉：补一条 v12 条目（放在 24 号之前，编号 25 置顶） */
const V12_DESIGN_ENTRY = `<div class="v3-item"><b>25 · v12 四 tab 真实口径 + Agent 会话（2026-12-19）</b><small><b>对齐本仓 v4 真实实现</b> ① 额度 › 用量总览：时间范围收为 5 档（今日 / 近 7 / 14 / 30 天 / 全部，去掉近 24 小时）；指标条改为 5 张只读 KPI 卡（请求数 / 总成本 / 真实 Tokens / 缓存命中率 / 成功率）；趋势卡头部给 4 个指标切换按钮（成本 / 请求数 / Tokens / 缓存命中率），去掉「更多指标」；「全部」范围改为按天趋势（不再是 53 周热力图）；工具栏去掉设置齿轮，改为「模型定价」按钮 + 「同步会话日志」主按钮 + 「最近同步」行；请求日志固定 9 列（时间 / 应用 / 模型 / 输入 / 输出 / 缓存读 / 缓存写 / 成本 / 状态），每页 20 / 50 / 100，状态筛选 全部状态 / 成功（&lt;400）/ 失败（≥400），分页显示「第 X / Y 页」；供应商统计 / 模型统计按真实列口径（应用 / 成功率 / 平均延迟 / 缓存读 / 平均每请求）；请求抽屉改为「请求明细」（状态 · 应用 · 模型 芯片 + 基本信息 / Token 拆分 / 成本拆分（USD）/ 错误信息）；定价抽屉改为「模型定价管理」，每个模型可编辑模型 ID（只读）/ 显示名称 / 输入 / 输出 / 缓存读 / 缓存写并「保存定价」。② 会话页两 tab：「平台会话 | Agent 会话」。Agent 会话 = 左列表（搜索保焦点 / Claude Code·Codex provider 过滤 / 刷新 / 按 provider 分组，项含标题 · 相对时间 · 项目 / 消息数 · 大小）+ 右阅读器（标题 / 元信息 chips / 路径 / 复制续跑命令 / 删除二次确认，Claude 会话同时清理 &lt;sessionId&gt;/ 附属目录；消息块：文本 / 折叠的思考过程 / 工具调用 · 名称 / 工具结果（错误））。③ 统一网关 › Agent 绑定：说明改为真实写入口径（baseUrl 按 apiFormat 归一化，anthropic 不补 /v1，openai-chat / openai-responses 已带版本路径原样保留、裸主机才补 /v1；codex 的 wire_api 随 apiFormat：openai-responses → responses，其余 → chat），并增补「校验全部」按钮。注：供应商预设沿用 v11 的 76 条展示数据，真实后端已落 75 条顶层预设（厂商 43 / 聚合 25 / 本机 7）。</small></div>`;
const __v12PrevDrawerHtml = drawerHtml;
drawerHtml = function () {
  let html = __v12PrevDrawerHtml.apply(this, arguments);
  const d = state.drawer;
  if (d && d.type === "design-notes") {
    const anchor = '<div class="v3-item"><b>24 · v11 官方 Logo（2026-12-19）</b>';
    if (html.indexOf(anchor) >= 0 && html.indexOf("25 · v12 四 tab 真实口径") < 0) {
      html = html.replace(anchor, V12_DESIGN_ENTRY + anchor);
    }
  }
  return html;
};

/* ==========================================================================
   D. 动作包装（在 v11 包装之后追加）
   ========================================================================== */
const __v12PrevHandleAction = handleAction;
handleAction = function (act, arg) {
  const v = state.v12;
  switch (act) {
    case "v12-session-tab":
      v.sessionTab = arg === "agent" ? "agent" : "platform";
      if (v.sessionTab === "agent" && !v.asSelected) v.asSelected = V12_AS_SESSIONS.length ? V12_AS_SESSIONS[0].sessionId : null;
      render();
      return;
    case "v12-as-provider":
      v.asProvider = ["all", "claude", "codex"].includes(arg) ? arg : "all";
      render();
      return;
    case "v12-as-select":
      v.asSelected = arg;
      v.asDelete = null;
      render();
      return;
    case "v12-as-refresh": {
      const nc = V12_AS_SESSIONS.filter((s) => s.providerId === "claude").length;
      const nx = V12_AS_SESSIONS.filter((s) => s.providerId === "codex").length;
      toast("已重新扫描本机会话：Claude Code " + nc + " 个 / Codex " + nx + " 个", "ok");
      render();
      return;
    }
    case "v12-as-copy": {
      const s = v12AsFindSession(arg);
      if (!s) return;
      const cmd = v12AsResumeCommand(s);
      try { if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(cmd); } catch (e) {}
      toast("已复制续跑命令：" + cmd, "ok");
      return;
    }
    case "v12-as-delete":
      v.asDelete = arg;
      render();
      return;
    case "v12-as-delete-cancel":
      v.asDelete = null;
      render();
      return;
    case "v12-as-delete-confirm": {
      const id = v.asDelete || v.asSelected;
      const idx = V12_AS_SESSIONS.findIndex((s) => s.sessionId === id);
      if (idx < 0) { v.asDelete = null; render(); return; }
      const removed = V12_AS_SESSIONS.splice(idx, 1)[0];
      delete V12_AS_MESSAGES[removed.sessionId];
      v.asDelete = null;
      if (v.asSelected === id) v.asSelected = V12_AS_SESSIONS.length ? V12_AS_SESSIONS[Math.min(idx, V12_AS_SESSIONS.length - 1)].sessionId : null;
      toast("已删除会话：" + (removed.title || removed.sessionId), "ok");
      render();
      return;
    }
    case "v9-sync": {
      const V = state.v9;
      V.lastSyncAt = V9_NOW;
      V.syncing = false;
      toast("同步完成：新增 12 条，扫描 17 个文件，错误 0 个", "ok");
      render();
      return;
    }
    case "v9-open-settings":
      // v12：用量设置抽屉已下线（真实 v4 无此入口）—— 该动作直接打开「模型定价管理」抽屉。
      state.drawer = { type: "v9-pricing", payload: null };
      render();
      return;
    case "v9-back-settings":
      state.drawer = { type: "v9-pricing", payload: null };
      render();
      return;
    case "v12-pricing-save": {
      const rows = v12PricingRows();
      toast("定价已保存：更新 " + rows.length + " 个模型", "ok");
      render();
      return;
    }
    case "v12-ag-verify": {
      let bound = 0, drift = 0, unbound = 0;
      AGENT_TARGETS.forEach((t) => {
        const st = agentState(t.id);
        if (st === "bound") bound += 1;
        else if (st === "drifted" || st === "drift") drift += 1;
        else unbound += 1;
      });
      toast("校验完成：" + bound + " 个已生效 · " + drift + " 个漂移 · " + unbound + " 个未绑定", "ok");
      render();
      return;
    }
    default:
      break;
  }
  return __v12PrevHandleAction(act, arg);
};

/* ---------- 输入 / 选择事件：Agent 会话搜索（保焦点）+ 定价输入 ---------- */
function v12RerenderKeepSearch() {
  const prev = document.activeElement;
  const keep = prev && prev.id === "v12-as-search";
  const pos = keep && typeof prev.selectionStart === "number" ? prev.selectionStart : null;
  render();
  if (keep) {
    const el = document.getElementById("v12-as-search");
    if (el) {
      el.focus();
      if (pos != null) { try { el.setSelectionRange(pos, pos); } catch (e) {} }
    }
  }
}
document.addEventListener("input", function (e) {
  const t = e.target;
  if (!t) return;
  if (t.id === "v12-as-search") {
    state.v12.asQuery = t.value;
    v12RerenderKeepSearch();
    return;
  }
  if (t.dataset && t.dataset.v12Price) {
    const parts = t.dataset.v12Price.split("|");
    const row = v12PricingRows()[Number(parts[0])];
    if (!row) return;
    const field = parts[1];
    if (field === "displayName") row.displayName = t.value;
    else row[field] = Number(t.value) || 0;
  }
});

/* ---------- 调试 / 校验句柄 ---------- */
window.__v12 = {
  version: "v12",
  sessions: V12_AS_SESSIONS,
  messages: V12_AS_MESSAGES,
  providers: V12_AS_PROVIDERS,
  ranges: V12_RANGES,
  resumeCommand: v12AsResumeCommand,
  syncLine: v12SyncLine,
  syncTimeText: () => v9FmtFullTs(V9_NOW).slice(0, 16),
  getTab: () => state.v12.sessionTab
};