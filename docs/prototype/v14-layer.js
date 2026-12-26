/* ===== v14 层：交互优化（C 命令面板 / G 网关账号池 / P 供应商添加 / A Agent 绑定 / U 用量日志 / S Agent 会话）=====
 *
 * v14 = v13（供应商 / Agent 绑定迁入侧栏）之上追加的一层，不改 v13 及更早层已有代码：
 *   1) C1 命令面板：底部信息条（结果数 + 键盘提示）、无结果「清空搜索」、Esc 有输入先清空、关闭还原焦点。
 *   2) C2 「添加供应商…」保持 v13 N3 语义（跳供应商独立页并打开预设抽屉），本层不回退。
 *   3) C3 本页说明抽屉补 data-role="page-help-drawer"（role="dialog" aria-modal 由既有抽屉模板提供）。
 *   4) C4 折叠侧栏：.nav-item 补 title / aria-label（含徽标计数）；toggle-sidebar 补 aria-expanded / aria-label。
 *   5) C5 版本行 v14 · 交互优化（构建期锚点替换完成，本层只负责运行时）。
 *   6) G 网关账号池：包装 v6PoolBody，池表上方加搜索 + 状态筛选 + 计数 + 清除 + 横向滑动提示，首列粘性。
 *   7) P 供应商：预设搜索实时计数「匹配 N / 76 条预设」、0 结果「改为自定义供应商」；表单底部必填进度 + 缺失字段，保存按钮 aria-disabled。
 *   8) A Agent 绑定：行内绑定表单补 aria-required / 缺失 / 阻断原因 / 保存 aria-disabled；空态三步 + 目标预览（__v14.previewBindingsEmpty 临时切换）。
 *   9) U 用量请求日志：筛选汇总条 + 清除；空态清除状态筛选；日志行 tabindex + Enter 详情沿用 v12。
 *  10) S Agent 会话：结果计数「N / M 条会话」、搜索清除（含 Esc）、空态「清除搜索与筛选」。
 *  11) 设计说明新增条目 27（置于条目 26 前）；V7_PAGE_HELP 追加 v14 交互说明（不删旧关键词）。
 *
 * 实现约定：全部通过包装既有全局函数 / render 后 DOM 增强完成，不复制整页；末尾 render() 并暴露 window.__v14。
 */

(function () {
  "use strict";

  /* ---------- 0. 小工具 + 状态 ---------- */
  const v14$ = (sel, root) => (root || document).querySelector(sel);
  const v14$$ = (sel, root) => Array.from((root || document).querySelectorAll(sel));
  if (!state.v14) state.v14 = { pool: { q: "", status: "all" }, agEmpty: false };

  /* ======================================================================
     C1 命令面板：底部信息条 / 空态清空 / Esc 先清输入 / 焦点还原
     ====================================================================== */
  let __v14PalOpener = null;

  const __v14PrevRenderPaletteList = renderPaletteList;
  renderPaletteList = function () {
    __v14PrevRenderPaletteList.apply(this, arguments);
    try {
      const pal = v14$("#palette");
      const list = v14$("#palette-list");
      if (!pal || !list) return;
      const q = (state.paletteQuery || "").trim().toLowerCase();
      const n = paletteEntries().filter((e) => !q || (e.title + " " + e.sub + " " + e.group).toLowerCase().includes(q)).length;
      let foot = v14$('[data-role="palette-foot"]', pal);
      if (!foot) {
        foot = document.createElement("div");
        foot.className = "v14-pal-foot";
        foot.setAttribute("data-role", "palette-foot");
        foot.innerHTML =
          '<span data-role="palette-count">0 项结果</span>' +
          '<span class="v14-pal-hint"><kbd>↑↓</kbd> 选择 · <kbd>Enter</kbd> 运行 · <kbd>Esc</kbd> 关闭</span>';
        pal.appendChild(foot);
      }
      const count = v14$('[data-role="palette-count"]', foot);
      if (count) count.textContent = n + " 项结果";
      // 无结果空态：追加「清空搜索」按钮（保留既有「没有匹配」文案，v13 旧断言依赖）
      const empty = v14$(".pal-empty", list);
      if (empty && !v14$('[data-role="palette-clear"]', empty)) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "btn sm primary";
        btn.setAttribute("data-role", "palette-clear");
        btn.textContent = "清空搜索";
        empty.appendChild(btn);
      }
    } catch (e) { /* 面板增强失败不影响主流程 */ }
  };

  const __v14PrevOpenPalette = openPalette;
  openPalette = function () {
    try { __v14PalOpener = document.activeElement; } catch (e) { __v14PalOpener = null; }
    return __v14PrevOpenPalette.apply(this, arguments);
  };

  const __v14PrevClosePalette = closePalette;
  closePalette = function () {
    const opener = __v14PalOpener;
    const r = __v14PrevClosePalette.apply(this, arguments);
    try {
      if (opener && opener !== document.body && document.contains(opener) && typeof opener.focus === "function") {
        opener.focus();
      }
    } catch (e) { /* 焦点还原失败可忽略 */ }
    return r;
  };

  // Esc：输入框有值时先清空（捕获阶段拦截，避免触发既有「直接关闭」监听）；无值时放行关闭。
  document.addEventListener("keydown", function (e) {
    if (e.key === "Escape" && e.target && e.target.id === "palette-input") {
      const inp = e.target;
      if (inp.value) {
        e.stopPropagation();
        e.preventDefault();
        state.paletteQuery = "";
        inp.value = "";
        renderPaletteList();
        try { inp.focus(); } catch (err) {}
      }
    }
  }, true);

  // 空态「清空搜索」
  document.addEventListener("click", function (e) {
    const btn = e.target && e.target.closest ? e.target.closest('[data-role="palette-clear"]') : null;
    if (!btn) return;
    e.preventDefault();
    state.paletteQuery = "";
    const inp = v14$("#palette-input");
    if (inp) { inp.value = ""; }
    renderPaletteList();
    if (inp) { try { inp.focus(); } catch (err) {} }
  });

  /* ======================================================================
     C3 本页说明抽屉：data-role 标记（role/aria-modal 由既有抽屉模板提供）
     + 设计说明条目 27（置于 26 前）
     ====================================================================== */
  const V14_DESIGN_ENTRY =
    '<div class="v3-item"><b>27 · v14 交互优化（2026-12-22）</b><small><b>可点原型交互补齐</b> ' +
    '命令面板底部结果数与键盘提示、空态一键清空、Esc 先清输入再关闭、关闭还原焦点；折叠侧栏导航项补 title / aria-label（含徽标计数）与折叠按钮 aria-expanded；' +
    '网关账号池支持名称 / UID 搜索与状态筛选（可选用 / 指定中 / 已排除 / 不可用）、计数、清除与横向滑动提示，首列粘性；' +
    '供应商预设搜索实时显示「匹配 N / 76 条预设」、无结果可改为自定义供应商，添加表单显示必填进度与缺失字段并以 aria-disabled 标示保存按钮；' +
    'Agent 绑定表单补 aria-required 与缺失 / 阻断原因，列表空态提供三步引导与目标预览（__v14.previewBindingsEmpty 验收句柄）；' +
    '用量请求日志筛选汇总与清除、空态清除状态筛选，日志行键盘 Enter 打开详情；Agent 会话列表显示 N / M 计数、搜索清除与 Esc 清空、空态清除搜索与筛选。' +
    '全部为包装既有函数 + render 后增强，不复制整页，v13 全部 88 项行为断言保留。</small></div>';

  const __v14PrevDrawerHtml = drawerHtml;
  drawerHtml = function () {
    let html = __v14PrevDrawerHtml.apply(this, arguments);
    const d = state.drawer;
    if (typeof html !== "string") return html;
    if (d && d.type === "page-help") {
      // 不依赖 class 属性闭合引号（既有模板可能是 class="drawer wide" 或带空格）
      html = html.replace('<aside class="drawer', '<aside data-role="page-help-drawer" class="drawer');
    }
    if (d && d.type === "design-notes" && html.indexOf("27 · v14") < 0) {
      const anchor = '<div class="v3-item"><b>26 · v13 供应商 / Agent 绑定迁入左侧功能栏（2026-12-19）</b>';
      if (html.indexOf(anchor) >= 0) html = html.replace(anchor, V14_DESIGN_ENTRY + anchor);
    }
    return html;
  };

  /* ======================================================================
     C4 折叠侧栏：nav-item title/aria-label（含徽标）+ toggle aria-expanded/label
     ====================================================================== */
  function v14EnhanceSidebar() {
    const collapsed = !!state.sidebarCollapsed;
    v14$$('[data-act="toggle-sidebar"]').forEach((btn) => {
      btn.setAttribute("aria-expanded", collapsed ? "false" : "true");
      btn.setAttribute("aria-label", collapsed ? "展开侧栏" : "折叠侧栏");
    });
    const side = v14$("#sidebar");
    if (!side || !collapsed) return;
    v14$$("#sidebar .nav-item").forEach((item) => {
      const labelEl = item.querySelector(".nav-label");
      const badge = item.querySelector(".nav-badge");
      let label = (labelEl ? labelEl.textContent : item.textContent).replace(/\s+/g, " ").trim();
      if (badge) {
        const bt = badge.textContent.replace(/\s+/g, " ").trim();
        if (bt) label += "（" + bt + "）";
      }
      item.setAttribute("title", label);
      item.setAttribute("aria-label", label);
    });
  }

  /* ======================================================================
     G 网关账号池：筛选条 + 滑动提示 + 首列粘性（包装 v6PoolBody）
     状态映射严格基于既有字段：poolExcluded / current / tone / cooling。
     ====================================================================== */
  function v14PoolCategory(a) {
    const excluded = state.poolExcluded && state.poolExcluded.has(a.id);
    if (excluded) return "excluded";
    if (a.current) return "designated";
    if (a.tone === "bad" || a.cooling) return "unavailable";
    return "available";
  }

  const __v14PrevPoolBody = v6PoolBody;
  v6PoolBody = function (scopes) {
    let html = __v14PrevPoolBody.apply(this, arguments);
    if (typeof html !== "string" || html.indexOf('data-role="pool-card"') < 0) return html;
    const pf = state.v14.pool;
    const sel = (val, label) => '<option value="' + val + '"' + (pf.status === val ? " selected" : "") + ">" + label + "</option>";
    const bar =
      '<div class="v14-pool-filter" data-role="v14-pool-filter" role="group" aria-label="账号池筛选">' +
      '<input type="search" class="v14-pool-filter-input" data-role="v14-pool-filter-input" placeholder="搜索账号名 / UID" aria-label="搜索账号名或 UID" value="' + esc(pf.q || "") + '" />' +
      '<select class="v14-pool-filter-status" data-role="v14-pool-filter-status" aria-label="按状态筛选">' +
      sel("all", "全部") + sel("available", "可选用") + sel("designated", "指定中") +
      sel("excluded", "已排除") + sel("unavailable", "不可用") +
      "</select>" +
      '<span class="v14-pool-filter-count" data-role="v14-pool-filter-count">显示 0 / 0 个账号</span>' +
      '<button type="button" class="btn sm ghost" data-role="v14-pool-filter-clear">清除</button>' +
      "</div>";
    const hint = '<div class="v14-pool-scroll-hint" data-role="v14-pool-scroll-hint">← 左右滑动查看全部列 →</div>';
    html = html.replace('<section class="card" data-role="pool-card">', '<section class="card v14-pool-card" data-role="pool-card">');
    html = html.replace(
      '<div class="tbl-wrap"><table class="tbl"><thead><tr><th>平台 / 区域</th>',
      bar + hint + '<div class="tbl-wrap"><table class="tbl"><thead><tr><th>平台 / 区域</th>'
    );
    return html;
  };

  function v14ApplyPoolFilter() {
    const card = v14$('[data-role="pool-card"]');
    if (!card) return;
    const pf = state.v14.pool;
    const q = (pf.q || "").trim().toLowerCase();
    const rows = v14$$("[data-pool]", card);
    let visible = 0;
    rows.forEach((tr) => {
      const id = tr.getAttribute("data-pool");
      const a = accts().find((x) => x.id === id);
      let show = true;
      if (q) {
        const hay = ((a && a.name) || id + " " + id).toLowerCase();
        if (hay.indexOf(q) < 0) show = false;
      }
      if (show && pf.status !== "all") {
        if (!a || v14PoolCategory(a) !== pf.status) show = false;
      }
      tr.style.display = show ? "" : "none";
      if (show) visible++;
    });
    const countEl = v14$('[data-role="v14-pool-filter-count"]', card);
    if (countEl) countEl.textContent = "显示 " + visible + " / " + rows.length + " 个账号";
    let empty = v14$('[data-role="v14-pool-filter-empty"]', card);
    if (visible === 0) {
      if (!empty) {
        empty = document.createElement("div");
        empty.className = "v14-pool-empty";
        empty.setAttribute("data-role", "v14-pool-filter-empty");
        empty.textContent = "当前筛选下没有匹配账号";
        const tw = card.querySelector(".tbl-wrap");
        if (tw && tw.parentNode) tw.parentNode.insertBefore(empty, tw.nextSibling);
        else card.appendChild(empty);
      }
      empty.hidden = false;
    } else if (empty) {
      empty.hidden = true;
    }
  }

  document.addEventListener("input", function (e) {
    const t = e.target;
    if (t && t.getAttribute && t.getAttribute("data-role") === "v14-pool-filter-input") {
      state.v14.pool.q = t.value || "";
      v14ApplyPoolFilter();
    }
  });
  document.addEventListener("change", function (e) {
    const t = e.target;
    if (t && t.getAttribute && t.getAttribute("data-role") === "v14-pool-filter-status") {
      state.v14.pool.status = t.value || "all";
      v14ApplyPoolFilter();
    }
  });
  document.addEventListener("click", function (e) {
    const btn = e.target && e.target.closest ? e.target.closest('[data-role="v14-pool-filter-clear"]') : null;
    if (!btn) return;
    e.preventDefault();
    state.v14.pool.q = "";
    state.v14.pool.status = "all";
    const input = v14$('[data-role="v14-pool-filter-input"]');
    const sel = v14$('[data-role="v14-pool-filter-status"]');
    if (input) input.value = "";
    if (sel) sel.value = "all";
    v14ApplyPoolFilter();
    if (input) { try { input.focus(); } catch (err) {} }
  });

  /* ======================================================================
     P 供应商添加抽屉：预设计数 / 空态自定义 / 表单进度与阻断
     ====================================================================== */
  const __v14PrevPvPicker = pvPickerHtml;
  pvPickerHtml = function (pv) {
    const r = __v14PrevPvPicker.apply(this, arguments);
    if (!r || typeof r.body !== "string") return r;
    const q = (pv.presetQuery || "").trim().toLowerCase();
    const kind = pv.presetKind || "all";
    const match = (p) => (kind === "all" || p.kind === kind) &&
      (!q || (p.name + " " + p.id + " " + (p.kind || "") + " " + (p.note || "")).toLowerCase().includes(q));
    const n = PROVIDER_PRESETS.filter(match).length;
    const countHtml = '<span class="chip outline v14-pv-count" data-role="v14-pv-preset-count">匹配 ' + n + " / " + PROVIDER_PRESETS.length + " 条预设</span>";
    r.body = r.body.replace(/(<span class="chip outline" data-role="pv-preset-count">[^<]*<\/span>)/, "$1" + countHtml);
    const emptyAnchor = '<p>换个关键词，或改用「自定义 API Key 兼容端点」/「自定义 OAuth 供应商」。</p></div>';
    if (r.body.indexOf(emptyAnchor) >= 0) {
      r.body = r.body.replace(
        emptyAnchor,
        '<p>换个关键词，或改用「自定义 API Key 兼容端点」/「自定义 OAuth 供应商」。</p>' +
        '<button type="button" class="btn sm primary v14-pv-empty-custom" data-act="v14-pv-preset-custom" data-role="v14-pv-preset-custom">改为自定义供应商</button></div>'
      );
    }
    return r;
  };

  // 必填进度：严格对齐 pvSaveProvider 的真实硬校验（显示名 / 标识 / Base URL / OAuth 授权 / 独立端口）。
  // API Key 与模型清单在现有保存逻辑中不硬阻断（允许空 Key / 空模型后异步拉取），故不计入必填。
  function v14PvProgress(pv) {
    const form = (pv && pv.form) || {};
    const editing = !!(pv && pv.mode === "edit");
    const missing = [];
    const name = String(form.name || "").trim();
    if (!name) missing.push("显示名");
    const id = String(form.id || "").trim();
    if (!id || pvValidateId(id, editing ? pv.editingId : null)) missing.push("标识");
    const urls = [form.chatBaseUrl, form.responsesBaseUrl, form.anthropicBaseUrl].map((u) => String(u || "").trim());
    const anyUrl = urls.some(Boolean);
    let urlValid = anyUrl;
    if (anyUrl) {
      for (let i = 0; i < urls.length; i++) {
        if (urls[i] && pvValidateUrl(urls[i])) { urlValid = false; break; }
      }
    }
    if (!urlValid) missing.push("Base URL");
    const isOAuth = form.authType === "oauth" || form.kind === "oauth";
    if (isOAuth && !editing && !form.oauthAuthorized) missing.push("OAuth 授权");
    if (form.dedicatedEnabled) {
      const raw = String(form.dedicatedPort == null ? "" : form.dedicatedPort).trim();
      const num = Number(raw);
      let portOk = /^[0-9]+$/.test(raw) && num >= 1024 && num <= 65535 && num !== GATEWAY_PORT;
      if (portOk) {
        const selfId = editing ? pv.editingId : form.id;
        if (state.providers.some((p) => p.id !== selfId && p.dedicatedPort === num)) portOk = false;
      }
      if (!portOk) missing.push("独立端口");
    }
    const total = 3 + (isOAuth && !editing ? 1 : 0) + (form.dedicatedEnabled ? 1 : 0);
    return { done: total - missing.length, total: total, missing: missing };
  }

  function v14UpdatePvProgressDom() {
    if (!state.pv || !state.pv.form) return;
    const prog = v14PvProgress(state.pv);
    const p = v14$('[data-role="v14-pv-form-progress"]');
    const b = v14$('[data-role="v14-pv-form-block-reason"]');
    if (p) p.textContent = "必填项 " + prog.done + " / " + prog.total + " 已填完";
    if (b) {
      b.textContent = prog.missing.length ? "还需完成：" + prog.missing.join("、") : "必填项已填完，可保存";
      b.className = "v14-pv-block " + (prog.missing.length ? "warn" : "ok");
    }
    const save = v14$('.drawer [data-act="pv-save"]');
    if (save) save.setAttribute("aria-disabled", prog.missing.length ? "true" : "false");
  }

  const __v14PrevPvForm = pvFormHtml;
  pvFormHtml = function (pv) {
    const r = __v14PrevPvForm.apply(this, arguments);
    if (!r || typeof r.body !== "string") return r;
    const prog = v14PvProgress(pv);
    r.body +=
      '<div class="v14-pv-progress" data-role="v14-pv-form-progress">必填项 ' + prog.done + " / " + prog.total + " 已填完</div>" +
      '<div class="v14-pv-block ' + (prog.missing.length ? "warn" : "ok") + '" data-role="v14-pv-form-block-reason">' +
      (prog.missing.length ? "还需完成：" + prog.missing.join("、") : "必填项已填完，可保存") + "</div>";
    r.foot = (r.foot || "").replace(
      /(<button class="btn primary" data-write data-act="pv-save")/,
      '$1 aria-disabled="' + (prog.missing.length ? "true" : "false") + '"'
    );
    return r;
  };

  // 文本输入不触发整抽屉重渲染（既有逻辑仅同步 state），这里就地更新进度。
  document.addEventListener("input", function (e) {
    const t = e.target;
    if (t && t.dataset && t.dataset.pvField && state.pv && state.pv.form) {
      try { v14UpdatePvProgressDom(); } catch (err) {}
    }
  });

  /* ======================================================================
     A Agent 绑定：空态三步 + 目标预览（previewBindingsEmpty）+ 行内表单增强
     ====================================================================== */
  const __v14PrevViewAg = viewAgentBindings;
  viewAgentBindings = function () {
    const html = __v14PrevViewAg.apply(this, arguments);
    if (!state.v14.agEmpty || typeof html !== "string") return html;
    const steps =
      '<div class="v14-ag-empty" data-role="v14-ag-empty-steps">' +
      "<ol>" +
      "<li>选择目标 Agent（Claude Code / Codex / OpenCode / DSH）</li>" +
      "<li>选择供应商命名空间与模型</li>" +
      "<li>应用绑定并写入托管配置</li>" +
      "</ol>" +
      '<button type="button" class="btn primary" data-act="v14-ag-empty-add-btn" data-role="v14-ag-empty-add-btn">添加 Agent 绑定</button>' +
      '<button type="button" class="btn sm ghost" data-act="v14-ag-target-preview-toggle" data-role="v14-ag-target-preview-toggle" aria-expanded="false">预览目标 Agent</button>' +
      '<div class="v14-ag-target-preview" data-role="v14-ag-target-preview" hidden>' +
      AGENT_TARGETS.map((t) =>
        '<div class="v14-ag-target-row"><b>' + esc(t.name) + '</b>' +
        '<span class="tiny mono">' + esc(t.configPath) + "</span>" +
        '<span class="chip ' + (t.detected ? "ok" : "warn") + '">' + (t.detected ? "已检测到配置文件" : "未检测到配置文件") + "</span></div>"
      ).join("") +
      "</div></div>";
    const re = /<div class="ag-list">[\s\S]*?<\/div>\s*(?=<div class="notice" style="margin-top:10px">)/;
    if (re.test(html)) return html.replace(re, '<div class="ag-list">' + steps + "</div>\n      ");
    return html;
  };

  // A1 空态：VIEWS["agent-binding"] 可能在加载时已持有原函数引用，包装全局 viewAgentBindings 不一定生效，
  // 因此在 render 后直接对 .ag-list 做 DOM 增强（previewBindingsEmpty(true) 时替换为三步引导 + 目标预览）。
  function v14EnhanceAgEmpty() {
    if (state.dest !== "agent-binding" || !state.v14.agEmpty) return;
    const list = v14$(".ag-list");
    if (!list || list.querySelector('[data-role="v14-ag-empty-steps"]')) return;
    list.innerHTML =
      '<div class="v14-ag-empty" data-role="v14-ag-empty-steps">' +
      "<ol>" +
      "<li>选择目标 Agent（Claude Code / Codex / OpenCode / DSH）</li>" +
      "<li>选择供应商命名空间与模型</li>" +
      "<li>应用绑定并写入托管配置</li>" +
      "</ol>" +
      '<button type="button" class="btn primary" data-act="v14-ag-empty-add-btn" data-role="v14-ag-empty-add-btn">添加 Agent 绑定</button>' +
      '<button type="button" class="btn sm ghost" data-act="v14-ag-target-preview-toggle" data-role="v14-ag-target-preview-toggle" aria-expanded="false">预览目标 Agent</button>' +
      '<div class="v14-ag-target-preview" data-role="v14-ag-target-preview" hidden>' +
      AGENT_TARGETS.map((t) =>
        '<div class="v14-ag-target-row"><b>' + esc(t.name) + '</b>' +
        '<span class="tiny mono">' + esc(t.configPath) + "</span>" +
        '<span class="chip ' + (t.detected ? "ok" : "warn") + '">' + (t.detected ? "已检测到配置文件" : "未检测到配置文件") + "</span></div>"
      ).join("") +
      "</div></div>";
  }

  function v14EnhanceAgRows() {
    v14$$('[data-role="ag-row"]').forEach((row) => {
      const target = row.getAttribute("data-agent");
      const prov = row.querySelector("[data-agent-provider]");
      const model = row.querySelector("[data-agent-model]");
      if (prov) prov.setAttribute("aria-required", "true");
      if (model) model.setAttribute("aria-required", "true");

      let marker = row.querySelector('[data-role="v14-ag-form-target"]');
      if (!marker) {
        marker = document.createElement("span");
        marker.className = "v14-ag-target";
        marker.setAttribute("data-role", "v14-ag-form-target");
        marker.setAttribute("aria-required", "true");
        const body = row.querySelector(".ag-body");
        if (body) body.insertBefore(marker, body.firstChild);
      }
      const t = AGENT_TARGETS.find((x) => x.id === target);
      if (marker) marker.textContent = "目标 Agent：" + (t ? t.name : target);

      // 以 DOM 下拉实际值为准：供应商切换后模型下拉可能由模板自动选中首项，
      // 但 state.agDrafts[target].model 未必回填，不能只看 draft.model。
      const provVal = prov ? prov.value : "";
      const modelVal = model ? model.value : "";
      const missing = [];
      if (!provVal) missing.push("供应商");
      else if (!modelVal) missing.push("模型");

      let miss = row.querySelector('[data-role="v14-ag-form-missing"]');
      if (!miss) {
        miss = document.createElement("div");
        miss.className = "v14-ag-missing";
        miss.setAttribute("data-role", "v14-ag-form-missing");
        const actions = row.querySelector(".ag-actions");
        if (actions && actions.parentNode) actions.parentNode.insertBefore(miss, actions);
      }
      miss.textContent = missing.length ? "缺少：" + missing.join("、") : "";
      miss.hidden = missing.length === 0;

      let block = row.querySelector('[data-role="v14-ag-form-block-reason"]');
      if (!block) {
        block = document.createElement("div");
        block.className = "v14-ag-block-reason";
        block.setAttribute("data-role", "v14-ag-form-block-reason");
        const actions = row.querySelector(".ag-actions");
        if (actions && actions.parentNode) actions.parentNode.insertBefore(block, actions.nextSibling);
      }
      const origBlock = row.querySelector('[data-role^="ag-block-"]');
      let reason = "";
      if (origBlock) reason = origBlock.textContent.replace(/\s+/g, " ").trim();
      else if (missing.length) reason = "还需完成：" + missing.join("、");
      else reason = "表单已就绪，可应用绑定";
      block.textContent = reason;
      block.hidden = false;

      const apply = row.querySelector('[data-act^="ag-apply"]');
      if (apply) apply.setAttribute("aria-disabled", apply.disabled ? "true" : "false");
    });
  }

  /* ======================================================================
     U 用量请求日志：筛选汇总 + 清除；空态清除状态筛选
     （日志行 tabindex=0 与 Enter 打开详情由 v12 层实现，本层保留并验证）
     ====================================================================== */
  function v14EnhanceUsage() {
    if (state.dest !== "quota" || state.quotaTab !== "overview") return;
    const detail = v14$('[data-role="v9-detail"]');
    if (!detail || !state.v9) return;
    const V = state.v9;
    const active = [];
    if (V.statusFilter && V.statusFilter !== "all") active.push("状态");
    if (V.agent && V.agent !== "all") active.push("应用");
    if (V.provider && V.provider !== "all") active.push("供应商");
    if (V.model && V.model !== "all") active.push("模型");

    let sum = v14$('[data-role="v14-usage-log-filter-summary"]', detail);
    if (active.length && V.dtab === "logs") {
      if (!sum) {
        sum = document.createElement("div");
        sum.className = "v14-usage-summary";
        sum.setAttribute("data-role", "v14-usage-log-filter-summary");
        const dt = detail.querySelector(".v9-dtabs");
        if (dt && dt.parentNode) dt.parentNode.insertBefore(sum, dt.nextSibling);
        else detail.insertBefore(sum, detail.firstChild);
      }
      sum.hidden = false;
      sum.innerHTML = "已筛选：" + active.join(" / ") +
        '<button type="button" class="btn sm ghost" data-act="v14-usage-log-clear-filter" data-role="v14-usage-log-clear-filter">清除筛选</button>';
    } else if (sum) {
      sum.hidden = true;
    }

    const tbl = v14$('[data-role="v9-logs-table"]', detail);
    if (tbl && V.statusFilter !== "all" && !tbl.querySelector(".v9-log-row")) {
      const empty = tbl.querySelector(".empty");
      if (empty && !empty.querySelector('[data-role="v14-usage-log-clear-status"]')) {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "btn sm primary v14-usage-log-clear-status";
        b.setAttribute("data-act", "v14-usage-log-clear-status");
        b.setAttribute("data-role", "v14-usage-log-clear-status");
        b.textContent = "清除状态筛选";
        empty.appendChild(b);
      }
    }
  }

  /* ======================================================================
     S Agent 会话：结果计数 + 搜索清除（含 Esc）+ 空态清除
     ====================================================================== */
  function v14EnhanceSessions() {
    if (state.dest !== "sessions" || !state.v12 || state.v12.sessionTab !== "agent") return;
    const list = v14$('[data-role="v12-as-list"]');
    if (!list) return;
    const filtered = v12AsFiltered();
    const total = V12_AS_SESSIONS.length;

    let cnt = v14$('[data-role="v14-sessions-result-count"]', list);
    if (!cnt) {
      cnt = document.createElement("span");
      cnt.className = "chip outline v14-sessions-count";
      cnt.setAttribute("data-role", "v14-sessions-result-count");
      const grow = list.querySelector(".card-head .grow");
      if (grow && grow.parentNode) grow.parentNode.insertBefore(cnt, grow);
      else list.querySelector(".card-head").appendChild(cnt);
    }
    cnt.textContent = filtered.length + " / " + total + " 条会话";

    const search = v14$("#v12-as-search");
    const label = search ? search.closest("label") : null;
    if (search && label) {
      let cl = label.querySelector('[data-role="v14-sessions-search-clear"]');
      if ((state.v12.asQuery || "") && !cl) {
        cl = document.createElement("button");
        cl.type = "button";
        cl.className = "v14-sessions-search-clear";
        cl.setAttribute("data-act", "v14-sessions-search-clear");
        cl.setAttribute("data-role", "v14-sessions-search-clear");
        cl.setAttribute("aria-label", "清除会话搜索");
        cl.textContent = "×";
        label.appendChild(cl);
      } else if (cl && !(state.v12.asQuery || "")) {
        cl.remove();
      }
    }

    const nomatch = v14$('[data-role="v12-as-nomatch"]');
    if (nomatch && !nomatch.querySelector('[data-role="v14-sessions-empty-clear"]')) {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "btn sm primary";
      b.setAttribute("data-act", "v14-sessions-empty-clear");
      b.setAttribute("data-role", "v14-sessions-empty-clear");
      b.textContent = "清除搜索与筛选";
      nomatch.appendChild(b);
    }
  }

  document.addEventListener("keydown", function (e) {
    if (e.key === "Escape" && e.target && e.target.id === "v12-as-search") {
      if (e.target.value) {
        e.stopPropagation();
        e.preventDefault();
        state.v12.asQuery = "";
        render();
        const el = v14$("#v12-as-search");
        if (el) { try { el.focus(); } catch (err) {} }
      }
    }
  }, true);

  /* ======================================================================
     动作包装：v14 新增 data-act
     ====================================================================== */
  const __v14PrevHandleAction = handleAction;
  handleAction = function (act, arg) {
    if (act === "v14-pv-preset-custom") {
      if (state.pv) {
        const preset = presetById("custom-api");
        state.pv.presetId = "custom-api";
        state.pv.form = pvNewForm(preset);
        state.pv.step = 2;
        state.pv.error = "";
        state.pv.oauth = null;
        render();
      }
      return;
    }
    if (act === "v14-ag-empty-add-btn") {
      state.v14.agEmpty = false;
      render();
      return;
    }
    if (act === "v14-ag-target-preview-toggle") {
      const box = v14$('[data-role="v14-ag-target-preview"]');
      const btn = v14$('[data-role="v14-ag-target-preview-toggle"]');
      if (box) {
        box.hidden = !box.hidden;
        if (btn) btn.setAttribute("aria-expanded", String(!box.hidden));
      }
      return;
    }
    if (act === "v14-usage-log-clear-filter") {
      if (state.v9) {
        state.v9.statusFilter = "all";
        state.v9.agent = "all";
        state.v9.provider = "all";
        state.v9.model = "all";
        state.v9.logPage = 1;
      }
      render();
      return;
    }
    if (act === "v14-usage-log-clear-status") {
      if (state.v9) { state.v9.statusFilter = "all"; state.v9.logPage = 1; }
      render();
      return;
    }
    if (act === "v14-sessions-search-clear") {
      state.v12.asQuery = "";
      render();
      const el = v14$("#v12-as-search");
      if (el) { try { el.focus(); } catch (err) {} }
      return;
    }
    if (act === "v14-sessions-empty-clear") {
      state.v12.asQuery = "";
      state.v12.asProvider = "all";
      render();
      const el = v14$("#v12-as-search");
      if (el) { try { el.focus(); } catch (err) {} }
      return;
    }
    return __v14PrevHandleAction.apply(this, arguments);
  };

  /* ======================================================================
     V7_PAGE_HELP 追加 v14 交互说明（只增不删，保留 v13 N4 关键词）
     ====================================================================== */
  try {
    if (V7_PAGE_HELP.providers) {
      V7_PAGE_HELP.providers.how.push("v14：预设搜索实时显示「匹配 N / 76 条预设」，无结果可一键改为自定义供应商；添加表单底部显示必填进度与缺失字段，保存按钮以 aria-disabled 标示未完成状态。");
    }
    if (V7_PAGE_HELP["agent-binding"]) {
      V7_PAGE_HELP["agent-binding"].how.push("v14：绑定表单的目标 Agent / 供应商 / 模型均带 aria-required，底部列出缺失字段与阻断原因；列表为空时提供三步引导与目标预览（验收句柄 __v14.previewBindingsEmpty）。");
    }
    if (V7_PAGE_HELP.gateway) {
      V7_PAGE_HELP.gateway.how.push("v14：账号池支持按账号名 / UID 搜索与状态筛选（可选用 / 指定中 / 已排除 / 不可用），池表首列粘性、可左右滑动；请求日志行可聚焦并按 Enter 打开详情，筛选激活时工具栏显示汇总与清除。");
    }
    if (V7_PAGE_HELP.sessions) {
      V7_PAGE_HELP.sessions.how.push("v14：Agent 会话列表显示「N / M 条会话」，搜索框可一键清除、Esc 清空，空态提供「清除搜索与筛选」。");
    }
  } catch (e) { /* 说明追加失败不影响功能 */ }

  /* ======================================================================
     render 包装：每次渲染后做 DOM 增强（各域独立 try/catch）
     ====================================================================== */
  function v14Enhance() {
    try { v14EnhanceSidebar(); } catch (e) {}
    try { v14ApplyPoolFilter(); } catch (e) {}
    try { v14EnhanceAgEmpty(); } catch (e) {}
    try { v14EnhanceAgRows(); } catch (e) {}
    try { v14EnhanceUsage(); } catch (e) {}
    try { v14EnhanceSessions(); } catch (e) {}
  }
  const __v14PrevRender = render;
  render = function () {
    const r = __v14PrevRender.apply(this, arguments);
    try { v14Enhance(); } catch (e) {}
    return r;
  };

  /* ======================================================================
     调试 / 验收句柄
     ====================================================================== */
  window.__v14 = {
    version: "v14",
    previewBindingsEmpty: function (on) {
      state.v14.agEmpty = !!on;
      render();
      return state.v14.agEmpty;
    },
    poolFilter: function () { return Object.assign({}, state.v14.pool); },
    pvProgress: function () { return state.pv ? v14PvProgress(state.pv) : null; },
    usageFilters: function () {
      const V = state.v9 || {};
      return { status: V.statusFilter, agent: V.agent, provider: V.provider, model: V.model };
    },
    sessionsCount: function () { return { filtered: v12AsFiltered().length, total: V12_AS_SESSIONS.length }; }
  };

  /* ---------- 首屏重渲染（层加载前已用 v13 渲染过一次） ---------- */
  render();
})();
