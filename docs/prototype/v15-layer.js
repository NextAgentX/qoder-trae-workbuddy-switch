/* ===== v15 层：v20 交互深化（模态栈 / 焦点管理 / 未保存确认 / 池三态 / Combobox / 嵌套表单 / 重试 / 删除抽屉 / 无障碍）=====
 *
 * v15 = v14（交互优化 C/G/P/A/U/S）之上追加的一层，不改 v14 及更早层已有代码：
 *   1) 模态栈：任意模态打开时禁 ⌘K 叠开、背景滚动锁、backdrop 阻断；统一焦点陷阱 / Esc 仅栈顶 / 关闭还焦。
 *   2) 未保存离开确认：供应商表单（pv step=2）与新建绑定草稿 dirty 时，取消 / backdrop / Esc 先弹「继续编辑 / 放弃修改」。
 *   3) 账号池三态：正常 / 加载中（aria-busy 骨架）/ 失败（role=alert + 重试）/ 无权限（无写操作）；
 *      正常态每行「禁用」打开确认抽屉（不删账号，只移出池），取消不记账、确认才写 poolExcluded。
 *   4) Agent 绑定目标可搜索 Combobox：14 个接入 / 用量型目标，名称 / ID / 配置路径 / 支持情况过滤，
 *      ↑↓ / Enter / Esc 完整键盘，无匹配空态 + 清除，不可写目标 aria-disabled 诚实标注。
 *   5) 绑定内「添加供应商」原地嵌套抽屉：保存后自动选中，绑定草稿（目标 / 模型 / 备注）不丢。
 *   6) 请求明细失败重试：失败请求抽屉内重试按钮，loading（disabled + aria-busy）→ 成功态，不丢已加载明细。
 *   7) Agent 会话删除确认抽屉：复用 v12 删除动作（Claude 附属目录说明保留），取消不删、确认才删。
 *   8) 表单错误摘要：可聚焦 role=alert 摘要 + 字段链接 + aria-invalid / aria-describedby + 提交失败聚焦首错；
 *      绑定保存按钮不预禁用（仅 submitting 禁用）。
 *   9) 全局无障碍：skip link、focus-visible、z-index 层级表、tabular-nums、长 token 换行、28px 热区、
 *      reduced-motion、toast aria-live、状态文字化、hover+focus 等价。
 *
 * 实现约定：全部通过包装既有全局函数 / render 后 DOM 增强 / body 级浮层完成，不复制整页；末尾 render() 并暴露 window.__v15。
 * 桌面控制台口径：不照搬移动端 safe-area / 44pt；指针目标按 WCAG 2.2 AA 24px 下限并取 28px 热区。
 */
(function () {
  "use strict";

  const $ = (sel, root) => (root || document).querySelector(sel);
  const $$ = (sel, root) => Array.from((root || document).querySelectorAll(sel));

  if (!state.v15) {
    state.v15 = {
      poolState: "ready",          // ready | loading | error | forbidden
      reqFail: false,
      reqRetry: {},               // reqId -> idle | loading | ok
      agDraft: { target: "", providerId: "", model: "", note: "" },
      agDraftSnap: "",
      agErrors: {},
      agSubmitting: false,
      agQuery: "",
      agActiveId: null,
      agListOpen: false,
      nestedPv: null,              // { name, id, url, error }
      nestedOpener: null,
      discard: null,              // "pv" | "ag"
      discardOpener: null,
      poolDisableCalls: [],
      poolDisableTarget: null,
      sessionDrawerId: null,
      pvSnapKey: "",
      pvSnap: "",
      overlayRoot: null,
      focusReturn: null            // 抽屉关闭后需后置还焦的入口选择器（v15 注入按钮在 renderView 后才重建）
    };
  }
  const V = state.v15;

  /* ======================================================================
     0. 14 个 Agent 绑定目标（V10_AGENTS 的 14 个 client 型：4 个可绑定 + 10 个仅用量）
     ====================================================================== */
  const V15_BIND_TARGETS = (function () {
    const out = [];
    try {
      Object.keys(V10_AGENTS).forEach(function (id) {
        const a = V10_AGENTS[id];
        if (!a || a.kind !== "client") return;
        const base = (typeof AGENT_TARGETS !== "undefined" && AGENT_TARGETS.find(function (t) { return t.id === id; })) || null;
        const bindable = !!(a.features && a.features.indexOf("bind") >= 0);
        out.push({
          id: id,
          name: a.name,
          short: a.g,
          configPath: base ? base.configPath : "（仅用量接入 · 无本地配置写入）",
          bindable: bindable,
          hint: base ? base.hint : "用量型 Agent：原型仅展示，不可写入绑定"
        });
      });
    } catch (e) { /* 数据缺失时保持空列表，verify 会暴露 */ }
    return out;
  })();

  /* ======================================================================
     1. 模态栈：顶层识别 / 焦点陷阱 / ⌘K 守卫 / Esc 栈顶 / 滚动锁
     ====================================================================== */
  function v15TopLayer() {
    const overs = $$("[data-v15-overlay]").filter(function (n) { return !n.hidden; });
    if (overs.length) return overs[overs.length - 1];
    const pal = $("#palette");
    if (pal && !pal.hidden) return pal;
    const dr = $("#drawer-root .drawer");
    if (dr) return dr;
    return null;
  }

  function v15Focusables(container) {
    return $$('button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])', container)
      .filter(function (n) { return !n.hasAttribute("hidden") && n.getAttribute("aria-hidden") !== "true"; });
  }

  function v15SyncScrollLock() {
    const open = !!v15TopLayer() || !!V.discard || !!V.nestedPv;
    document.body.classList.toggle("v15-modal-open", open);
  }

  // Tab / Shift+Tab 焦点陷阱（捕获阶段，阻止 v7 旧陷阱重复处理）
  document.addEventListener("keydown", function (e) {
    if (e.key !== "Tab") return;
    const top = v15TopLayer();
    if (!top) return;
    const list = v15Focusables(top);
    if (!list.length) { e.preventDefault(); e.stopImmediatePropagation(); return; }
    const first = list[0], last = list[list.length - 1];
    const ae = document.activeElement;
    const inside = list.indexOf(ae) >= 0;
    if (e.shiftKey) {
      if (!inside || ae === first) { e.preventDefault(); last.focus(); e.stopImmediatePropagation(); }
    } else {
      if (!inside || ae === last) { e.preventDefault(); first.focus(); e.stopImmediatePropagation(); }
    }
  }, true);

  // 模态打开时禁 ⌘K / ⌘B 叠开命令面板（v7 已有抽屉守卫，这里统一覆盖 palette / v15 浮层）
  document.addEventListener("keydown", function (e) {
    if ((e.metaKey || e.ctrlKey) && (e.key || "").toLowerCase() === "k") {
      if (v15TopLayer()) { e.preventDefault(); e.stopImmediatePropagation(); }
    }
  }, true);

  // Esc 收起 Combobox / 外部点击关闭后，v7 局部更新会把焦点还回 input，
  // 需抑制 focusin 自动展开，避免「刚关闭又被还焦打开」。
  let agSuppressFocusOpen = false;

  // Esc：Combobox 先收列表 → v15 浮层栈顶 → dirty 抽屉先弹确认；其余放行给既有处理器
  document.addEventListener("keydown", function (e) {
    if (e.key !== "Escape") return;
    const list = $("#v15-ag-target-listbox");
    if (list && !list.hidden && e.target && e.target.id === "v15-ag-target-input") {
      e.preventDefault(); e.stopImmediatePropagation();
      V.agListOpen = false;
      agSuppressFocusOpen = true;
      render();
      agSuppressFocusOpen = false;
      return;
    }
    const top = v15TopLayer();
    if (!top) return;
    const ov = top.closest ? top.closest("[data-v15-overlay]") : null;
    if (ov && ov.getAttribute("data-v15-esc") === "close") {
      e.preventDefault(); e.stopImmediatePropagation();
      const kind = ov.getAttribute("data-v15-overlay");
      if (kind === "nested-pv") v15CloseNestedPv();
      else if (kind === "discard") v15DiscardKeep();
      return;
    }
    const dr = $("#drawer-root .drawer");
    if (dr && top === dr) {
      const ctx = v15DirtyContext();
      if (ctx) { e.preventDefault(); e.stopImmediatePropagation(); v15OpenDiscard(ctx); }
    }
  }, true);

  /* ======================================================================
     2. 未保存改动离开确认（pv 供应商表单 / v15 绑定草稿）
     ====================================================================== */
  function v15DirtyContext() {
    if (state.pv && (state.pv.mode === "add" || state.pv.mode === "edit") && state.pv.step !== 1) {
      try { pvSyncFromDom(); } catch (e) {}
      if (V.pvSnap && JSON.stringify(state.pv.form) !== V.pvSnap) return "pv";
    }
    if (state.drawer && state.drawer.type === "v15-ag-binding") {
      if (JSON.stringify(V.agDraft) !== V.agDraftSnap) return "ag";
    }
    return null;
  }

  function v15OpenDiscard(ctx) {
    V.discard = ctx;
    try { V.discardOpener = document.activeElement; } catch (e) { V.discardOpener = null; }
    v15SyncOverlays();
  }
  function v15DiscardKeep() {
    V.discard = null;
    v15SyncOverlays();
    const op = V.discardOpener;
    if (op && document.contains(op) && typeof op.focus === "function") { try { op.focus(); } catch (e) {} }
  }
  function v15DiscardDiscard() {
    const ctx = V.discard;
    V.discard = null;
    if (ctx === "pv") {
      state.drawer = null;
      state.pv = null;
      V.pvSnap = ""; V.pvSnapKey = "";
    } else if (ctx === "ag") {
      state.drawer = null;
      V.agDraft = { target: "", providerId: "", model: "", note: "" };
      V.agDraftSnap = ""; V.agErrors = {}; V.agListOpen = false; V.agQuery = ""; V.agActiveId = null;
    }
    render();
  }

  // 捕获阶段拦截 dirty 抽屉的关闭按钮 / backdrop
  document.addEventListener("click", function (e) {
    if (!e.target || !e.target.closest) return;
    const closeBtn = e.target.closest('[data-act="close-drawer"]');
    const backdrop = e.target.classList && e.target.classList.contains("drawer-backdrop");
    if (!closeBtn && !backdrop) return;
    const top = v15TopLayer();
    const dr = $("#drawer-root .drawer");
    if (!dr || top !== dr) return;
    const ctx = v15DirtyContext();
    if (ctx) { e.preventDefault(); e.stopImmediatePropagation(); v15OpenDiscard(ctx); }
  }, true);

  // 记录 v15 抽屉入口按钮，供关闭后后置还焦（这些按钮由 v15Enhance 在 renderView 之后注入，
  // v7 自带的还焦发生在 renderDrawer 阶段，此时新按钮尚未重建）。
  document.addEventListener("click", function (e) {
    if (!e.target || !e.target.closest) return;
    const t = e.target.closest("[data-act]");
    if (!t) return;
    const act = t.getAttribute("data-act") || "";
    const role = t.getAttribute("data-role");
    if (act === "v15-ag-new" || act === "v15-pool-disable" || act === "v15-as-delete-drawer") {
      V.focusReturn = role ? '[data-role="' + role + '"]' : '[data-act="' + act + '"]';
    }
  }, true);

  /* ======================================================================
     3. body 级浮层根（丢弃确认 / 嵌套供应商），render 后按需同步
     ====================================================================== */
  function v15EnsureOverlayRoot() {
    if (V.overlayRoot && document.contains(V.overlayRoot)) return V.overlayRoot;
    const root = document.createElement("div");
    root.className = "v15-overlay-root";
    root.id = "v15-overlay-root";
    document.body.appendChild(root);
    V.overlayRoot = root;
    return root;
  }

  function v15DiscardHtml() {
    const isPv = V.discard === "pv";
    const title = isPv ? "放弃未保存的供应商修改？" : "放弃未保存的绑定草稿？";
    const body = isPv
      ? "供应商表单还有未保存的修改。放弃后这些修改不会写入，已保存的供应商与配置不受影响。"
      : "新建绑定表单还有未保存的内容（目标 / 供应商 / 模型 / 备注）。放弃后草稿将被清空。";
    return '<div class="v15-confirm-overlay" data-v15-overlay="discard" data-v15-esc="close" role="alertdialog" aria-modal="true" aria-labelledby="v15-discard-title">' +
      '<div class="v15-confirm-backdrop" data-role="v15-discard-backdrop"></div>' +
      '<div class="v15-confirm-dialog" tabindex="-1">' +
        '<h3 id="v15-discard-title">' + title + "</h3>" +
        "<p>" + body + "</p>" +
        '<div class="v15-confirm-actions">' +
          '<button type="button" class="btn" data-role="v15-discard-keep" data-act="v15-discard-keep">继续编辑</button>' +
          '<button type="button" class="btn danger" data-role="v15-discard-discard" data-act="v15-discard-discard">放弃修改</button>' +
        "</div>" +
      "</div></div>";
  }

  function v15NestedPvHtml() {
    const n = V.nestedPv || {};
    return '<div class="v15-overlay" data-v15-overlay="nested-pv" data-v15-esc="close" role="dialog" aria-modal="true" aria-labelledby="v15-np-title">' +
      '<div class="v15-overlay-backdrop" data-act="v15-np-cancel"></div>' +
      '<div class="v15-overlay-panel" role="document">' +
        '<div class="v15-overlay-head"><div class="v15-overlay-title" id="v15-np-title">在绑定内添加供应商（原地嵌套）</div>' +
        '<button type="button" class="icon-btn" data-act="v15-np-cancel" aria-label="关闭嵌套表单">✕</button></div>' +
        '<div class="v15-overlay-body">' +
          '<p class="v15-nested-pv-note">嵌套表单不会关闭下方绑定草稿；保存后自动选中新供应商，目标 / 模型 / 备注保持不变。</p>' +
          (n.error ? '<div class="v15-error-summary" role="alert" tabindex="-1" data-role="v15-np-error">' + esc(n.error) + "</div>" : "") +
          '<div class="field"><label for="v15-np-name">显示名 <span class="v15-field-required" aria-hidden="true">*</span></label>' +
            '<input id="v15-np-name" value="' + esc(n.name || "") + '" placeholder="例如 我的中转" /></div>' +
          '<div class="field"><label for="v15-np-id">标识（命名空间前缀） <span class="v15-field-required" aria-hidden="true">*</span></label>' +
            '<input id="v15-np-id" value="' + esc(n.id || "") + '" placeholder="小写字母 / 数字 / 连字符" /></div>' +
          '<div class="field"><label for="v15-np-url">Chat Base URL <span class="v15-field-required" aria-hidden="true">*</span></label>' +
            '<input id="v15-np-url" value="' + esc(n.url || "") + '" placeholder="https://api.example.com/v1" /></div>' +
        "</div>" +
        '<div class="v15-overlay-foot">' +
          '<button type="button" class="btn" data-act="v15-np-cancel">取消</button>' +
          '<button type="button" class="btn primary" data-act="v15-np-save">保存并选中</button>' +
        "</div>" +
      "</div></div>";
  }

  function v15SyncOverlays() {
    const root = v15EnsureOverlayRoot();
    const sig = (V.discard ? "d:" + V.discard : "") + "|" + (V.nestedPv ? "n:" + (V.nestedPv.error || "") : "");
    if (root.dataset.sig === sig && root.children.length) { v15SyncScrollLock(); return; }
    root.dataset.sig = sig;
    let html = "";
    if (V.discard) html += v15DiscardHtml();
    if (V.nestedPv) html += v15NestedPvHtml();
    root.innerHTML = html;
    if (V.discard) {
      const keep = $('[data-role="v15-discard-keep"]', root);
      if (keep) { try { keep.focus(); } catch (e) {} }
    }
    if (V.nestedPv) {
      const name = $("#v15-np-name", root);
      if (name) { try { name.focus(); } catch (e) {} }
    }
    v15SyncScrollLock();
  }

  /* ======================================================================
     4. 绑定抽屉：Combobox + 校验摘要 + 嵌套供应商
     ====================================================================== */
  function v15AgTargetFiltered() {
    const q = (V.agQuery || "").trim().toLowerCase();
    return V15_BIND_TARGETS.filter(function (t) {
      return !q || (t.name + " " + t.id + " " + t.configPath + " " + t.hint).toLowerCase().indexOf(q) >= 0;
    });
  }

  function v15AgTargetListHtml() {
    const items = v15AgTargetFiltered();
    if (!items.length) {
      return '<div class="v15-combobox-empty" data-role="v15-ag-target-empty">没有匹配的 Agent 目标' +
        '<button type="button" class="btn sm" data-act="v15-ag-target-clear">清除搜索</button></div>';
    }
    return '<ul role="listbox" id="v15-ag-target-listbox" data-role="v15-ag-target-listbox">' +
      items.map(function (t) {
        const active = V.agActiveId === t.id;
        const selected = V.agDraft.target === t.id;
        return '<li role="option" id="v15-ag-opt-' + esc(t.id) + '" data-v15-opt="' + esc(t.id) + '" ' +
          'aria-selected="' + (selected ? "true" : "false") + '" aria-disabled="' + (t.bindable ? "false" : "true") + '" ' +
          'class="v15-combobox-opt' + (active ? " active" : "") + (t.bindable ? "" : " is-disabled") + '">' +
          '<span class="v15-opt-mark" aria-hidden="true">' + esc(t.short) + "</span>" +
          '<span style="min-width:0"><span class="v15-opt-name">' + esc(t.name) + '</span>' +
          '<span class="v15-opt-meta mono">' + esc(t.id) + " · " + esc(t.configPath) + "</span></span>" +
          '<span class="v15-opt-tag">' + (t.bindable ? "可绑定" : "仅用量 · 不可选") + "</span></li>";
      }).join("") + "</ul>";
  }

  function v15SelectTarget(id) {
    const t = V15_BIND_TARGETS.find(function (x) { return x.id === id; });
    if (!t || !t.bindable) return;
    V.agDraft.target = id;
    V.agQuery = "";
    V.agActiveId = id;
    V.agListOpen = false;
    V.agErrors.target = "";
    render();
  }

  function v15OpenAgBinding() {
    V.agDraft = { target: "", providerId: "", model: "", note: "" };
    V.agDraftSnap = JSON.stringify(V.agDraft);
    V.agErrors = {};
    V.agSubmitting = false;
    V.agQuery = "";
    V.agActiveId = null;
    V.agListOpen = false;
    state.drawer = { type: "v15-ag-binding" };
    render();
  }

  function v15AgSave() {
    const d = V.agDraft;
    const errs = {};
    if (!d.target) errs.target = "请选择 Agent 目标（可搜索 14 个目标）";
    else {
      const t = V15_BIND_TARGETS.find(function (x) { return x.id === d.target; });
      if (!t || !t.bindable) errs.target = "该目标仅支持用量接入，不能写入绑定";
    }
    if (!d.providerId) errs.provider = "请选择供应商 / 命名空间";
    if (!d.model) errs.model = "请选择模型";
    V.agErrors = errs;
    if (Object.keys(errs).length) {
      render();
      setTimeout(function () { const s = $("#v15-ag-error-summary"); if (s) { try { s.focus(); } catch (e) {} } }, 0);
      return;
    }
    V.agSubmitting = true;
    render();
    setTimeout(function () {
      V.agSubmitting = false;
      V.agDraft = { target: "", providerId: "", model: "", note: "" };
      V.agDraftSnap = "";
      V.agErrors = {};
      V.agListOpen = false; V.agQuery = ""; V.agActiveId = null;
      state.drawer = null;
      render();
      toast("绑定草稿已保存（原型演示：未写入本机配置）", "ok");
    }, 450);
  }

  function v15OpenNestedPv() {
    V.nestedPv = { name: "", id: "", url: "", error: "" };
    try { V.nestedOpener = document.activeElement; } catch (e) { V.nestedOpener = null; }
    v15SyncOverlays();
  }
  function v15CloseNestedPv() {
    V.nestedPv = null;
    v15SyncOverlays();
    const op = V.nestedOpener;
    if (op && document.contains(op) && typeof op.focus === "function") { try { op.focus(); } catch (e) {} }
    render();
  }
  function v15NestedPvSave() {
    const nameEl = $("#v15-np-name");
    const idEl = $("#v15-np-id");
    const urlEl = $("#v15-np-url");
    const name = (nameEl ? nameEl.value : "").trim();
    const id = (idEl ? idEl.value : "").trim().toLowerCase();
    const url = (urlEl ? urlEl.value : "").trim();
    if (!name || !id || !url) {
      V.nestedPv = { name: name, id: id, url: url, error: "显示名、标识与 Chat Base URL 均为必填。" };
      v15SyncOverlays();
      return;
    }
    if (!/^[a-z0-9][a-z0-9-]{1,23}$/.test(id)) {
      V.nestedPv = { name: name, id: id, url: url, error: "标识需为 2–24 位小写字母 / 数字 / 连字符，且以字母或数字开头。" };
      v15SyncOverlays();
      return;
    }
    if (state.providers.some(function (p) { return p.id === id; })) {
      V.nestedPv = { name: name, id: id, url: url, error: "标识「" + id + "」已存在，请换一个。" };
      v15SyncOverlays();
      return;
    }
    state.providers.push({
      id: id, name: name, preset: "custom-api", kind: "api_key", authType: "api_key", enabled: true,
      chatBaseUrl: url, responsesBaseUrl: "", anthropicBaseUrl: "",
      apiKeySet: false, apiKeyHint: "", apiKeyPlain: "", oauth: null,
      dedicatedPort: null, dedicatedStatus: { running: false },
      models: [], modelsSource: "manual", lastTest: null, createdAt: "2026-12-22", noKey: false
    });
    V.agDraft.providerId = id;
    V.agDraft.model = "";
    V.nestedPv = null;
    v15SyncOverlays();
    render();
    toast("已在绑定内添加供应商「" + name + "」并自动选中", "ok");
  }

  function v15AgBindingDrawerHtml() {
    const d = V.agDraft;
    const errs = V.agErrors || {};
    const target = V15_BIND_TARGETS.find(function (t) { return t.id === d.target; });
    const meta = d.providerId ? providerMeta(d.providerId) : null;
    const modelOpts = (meta && meta.models && meta.models.length)
      ? meta.models.map(function (m) { return '<option value="' + esc(m) + '"' + (d.model === m ? " selected" : "") + ">" + esc(m) + "</option>"; }).join("")
      : '<option value="">（先选择供应商 / 模型）</option>';
    const errSummary = Object.keys(errs).length ?
      '<div class="v15-error-summary" data-role="v15-ag-error-summary" id="v15-ag-error-summary" role="alert" tabindex="-1" aria-labelledby="v15-ag-error-title">' +
        '<h4 id="v15-ag-error-title">提交前还有 ' + Object.keys(errs).length + " 项需要修正</h4><ul>" +
        Object.keys(errs).map(function (k) { return '<li><a href="#v15-ag-field-' + k + '" data-v15-error-link="' + k + '">' + esc(errs[k]) + "</a></li>"; }).join("") +
        "</ul></div>" : "";
    const fieldErr = function (k, id) { return errs[k] ? '<div class="v15-field-error" id="' + id + '" role="alert">' + esc(errs[k]) + "</div>" : ""; };
    const targetInputValue = d.target ? (target ? target.name : d.target) : (V.agQuery || "");
    const listWrap = V.agListOpen ? '<div class="v15-combobox-list" id="v15-ag-target-listbox-wrap">' + v15AgTargetListHtml() + "</div>" : "";
    const body =
      errSummary +
      '<div class="field"><label for="v15-ag-target-input">Agent 目标 <span class="v15-field-required" aria-hidden="true">*</span></label>' +
        '<div class="v15-combobox" data-role="v15-ag-combobox">' +
          '<input id="v15-ag-target-input" class="v15-combobox-input" type="text" role="combobox" ' +
            'aria-expanded="' + (V.agListOpen ? "true" : "false") + '" aria-controls="v15-ag-target-listbox" ' +
            'aria-autocomplete="list" aria-activedescendant="' + (V.agActiveId ? "v15-ag-opt-" + V.agActiveId : "") + '" ' +
            'aria-invalid="' + (errs.target ? "true" : "false") + '" aria-describedby="' + (errs.target ? "v15-ag-err-target" : "") + '" ' +
            'autocomplete="off" placeholder="搜索 14 个 Agent 目标（名称 / ID / 支持情况）" value="' + esc(targetInputValue) + '" />' +
          ((d.target || V.agQuery) ? '<button type="button" class="v15-combobox-clear" data-act="v15-ag-target-clear" aria-label="清除目标搜索">✕</button>' : "") +
          listWrap +
        "</div>" +
        '<div class="v15-field-hint">↑↓ 选择 · Enter 确认 · Esc 收起；仅「可绑定」目标可写入，用量型目标诚实标注为不可选。</div>' +
        fieldErr("target", "v15-ag-err-target") +
      "</div>" +
      '<div class="field"><label for="v15-ag-provider">供应商 / 命名空间 <span class="v15-field-required" aria-hidden="true">*</span></label>' +
        '<select id="v15-ag-provider" data-role="v15-ag-provider" aria-invalid="' + (errs.provider ? "true" : "false") + '" ' +
          'aria-describedby="' + (errs.provider ? "v15-ag-err-provider" : "") + '">' +
          agentProviderOptions({ providerId: d.providerId }) +
        "</select>" +
        fieldErr("provider", "v15-ag-err-provider") +
      "</div>" +
      '<div class="field"><label for="v15-ag-model">模型 <span class="v15-field-required" aria-hidden="true">*</span></label>' +
        '<select id="v15-ag-model" data-role="v15-ag-model" ' + (meta && meta.models && meta.models.length ? "" : "disabled") +
          ' aria-invalid="' + (errs.model ? "true" : "false") + '" aria-describedby="' + (errs.model ? "v15-ag-err-model" : "") + '">' + modelOpts + "</select>" +
        fieldErr("model", "v15-ag-err-model") +
      "</div>" +
      '<div class="field"><label for="v15-ag-note">备注（可选）</label>' +
        '<textarea id="v15-ag-note" rows="2" placeholder="例如：生产环境绑定 / 仅用于 CodeBuddy 试用">' + esc(d.note || "") + "</textarea></div>" +
      '<button type="button" class="btn sm" data-act="v15-ag-add-provider" data-role="v15-ag-add-provider-btn">＋ 在绑定内添加供应商（原地嵌套，不丢表单）</button>' +
      '<div class="v15-field-hint" style="margin-top:8px">嵌套添加的供应商会保存到供应商列表并自动选中；当前绑定草稿（目标 / 模型 / 备注）保留。</div>';
    const foot =
      '<button type="button" class="btn" data-act="close-drawer">取消</button>' +
      '<button type="button" class="btn primary" data-act="v15-ag-save" data-role="v15-ag-save" ' +
        (V.agSubmitting ? "disabled" : "") + ' aria-busy="' + (V.agSubmitting ? "true" : "false") + '">' +
        (V.agSubmitting ? "保存中…" : "保存绑定") + "</button>";
    return v15DrawerShell("新建 Agent 绑定 · 可搜索目标", body, foot, true, "ag-binding");
  }

  /* ======================================================================
     5. 账号池三态 + 禁用确认抽屉
     ====================================================================== */
  function v15EnhancePool() {
    const card = $('[data-role="pool-card"]');
    if (!card) return;
    let bar = $('[data-role="v15-pool-state-bar"]', card);
    if (!bar) {
      bar = document.createElement("div");
      bar.className = "v15-pool-state-bar";
      bar.setAttribute("data-role", "v15-pool-state-bar");
      const labels = { ready: "正常", loading: "加载中", error: "加载失败", forbidden: "无权限" };
      bar.innerHTML = '<span class="v15-pool-state-label">演示状态</span>' +
        ["ready", "loading", "error", "forbidden"].map(function (s) {
          return '<button type="button" class="v15-pool-state-btn" data-role="v15-pool-state-btn" data-act="v15-pool-state|' + s + '" data-state="' + s + '" aria-pressed="false">' + labels[s] + "</button>";
        }).join("") +
        '<span class="v15-pool-state-text" data-role="v15-pool-state-text"></span>';
      const head = card.querySelector(".card-head");
      if (head) head.after(bar); else card.prepend(bar);
    }
    $$(".v15-pool-state-btn", bar).forEach(function (b) {
      b.setAttribute("aria-pressed", String(b.getAttribute("data-state") === V.poolState));
    });
    const stateText = $('[data-role="v15-pool-state-text"]', bar);
    if (stateText) {
      const map = { ready: "正常", loading: "加载中…", error: "加载失败", forbidden: "无访问权限" };
      stateText.textContent = map[V.poolState] || "";
      stateText.className = "v15-pool-state-text is-" + V.poolState;
    }
    const panel = $('[data-role="v15-pool-state-panel"]', card);
    const tableWrap = $(".tbl-wrap", card);
    const filter = $('[data-role="v14-pool-filter"]', card);
    const grid = $(".grid.cols-3", card);
    const toolbar = $(".toolbar", card);
    if (V.poolState === "ready") {
      if (panel) panel.remove();
      [tableWrap, filter, grid, toolbar].forEach(function (n) { if (n) n.hidden = false; });
      $$("tr[data-pool]", card).forEach(function (tr) {
        const id = tr.getAttribute("data-pool");
        if (state.poolExcluded && state.poolExcluded.has(id)) return;
        if ($('[data-role="v15-pool-disable-btn"]', tr)) return;
        const td = tr.querySelector("td.nowrap") || tr.lastElementChild;
        if (!td) return;
        const b = document.createElement("button");
        b.type = "button";
        b.className = "btn sm ghost";
        b.setAttribute("data-write", "");
        b.setAttribute("data-act", "v15-pool-disable|" + id);
        b.setAttribute("data-role", "v15-pool-disable-btn");
        b.textContent = "禁用";
        td.appendChild(b);
      });
    } else {
      [tableWrap, filter, grid, toolbar].forEach(function (n) { if (n) n.hidden = true; });
      let p = panel;
      if (!p) {
        p = document.createElement("div");
        p.className = "v15-pool-state-panel";
        p.setAttribute("data-role", "v15-pool-state-panel");
        if (tableWrap) tableWrap.after(p); else card.appendChild(p);
      }
      if (V.poolState === "loading") {
        p.innerHTML = '<div class="v15-pool-loading" data-role="v15-pool-loading" aria-busy="true" role="status">' +
          [0, 1, 2, 3].map(function () {
            return '<div class="v15-skeleton-row"><div class="v15-skeleton" style="width:18%"></div>' +
              '<div class="v15-skeleton" style="width:30%"></div><div class="v15-skeleton" style="width:14%"></div>' +
              '<div class="v15-skeleton" style="width:10%"></div></div>';
          }).join("") + '<span class="tiny">正在加载账号池…</span></div>';
      } else if (V.poolState === "error") {
        p.innerHTML = '<div class="v15-pool-error" data-role="v15-pool-error" role="alert">' +
          "<h4>账号池加载失败</h4><p>无法读取账号池数据（演示：上游接口 500）。已加载的本地配置不受影响，可重试。</p>" +
          '<button type="button" class="btn sm primary" data-act="v15-pool-retry" data-role="v15-pool-retry">重试</button></div>';
      } else {
        p.innerHTML = '<div class="v15-pool-forbidden" data-role="v15-pool-forbidden" role="status">' +
          '<h4>无权限查看账号池</h4><p>当前账号缺少「账号池读取」权限（演示：403）。请联系管理员开通，或切换到有权限的账号；此状态下不提供任何写操作。</p></div>';
      }
    }
  }

  function v15OpenPoolDisable(id) {
    const a = accts().find(function (x) { return x.id === id; });
    V.poolDisableTarget = id;
    state.drawer = { type: "v15-pool-disable", payload: { id: id, name: a ? a.name : id } };
    render();
  }

  function v15PoolDisableConfirm(id) {
    const a = accts().find(function (x) { return x.id === id; });
    if (state.poolExcluded) state.poolExcluded.add(id);
    V.poolDisableCalls.push(id);
    toast("已将账号移出账号池：" + (a ? a.name : id), "ok");
    state.drawer = null;
    render();
  }

  function v15PoolDisableDrawerHtml(p) {
    const a = accts().find(function (x) { return x.id === p.id; });
    const name = a ? a.name : (p.name || p.id);
    const scope = a ? (a.scope || "") : "";
    const body =
      '<div class="kv"><span class="k">账号</span><span class="v"><b>' + esc(name) + '</b> <span class="mono tiny">' + esc(p.id) + "</span></span></div>" +
      '<div class="kv"><span class="k">平台 / 区域</span><span class="v">' + esc(scope) + "</span></div>" +
      '<div class="notice warn" style="margin-top:10px"><b>禁用影响：</b>该账号将被移出账号池，不再参与自动选号与 429 换号；<b>不会删除账号、不会退出已登录会话</b>。可随时在池表点「加入」恢复。</div>' +
      '<div class="v15-field-hint" style="margin-top:8px">确认前请核对账号身份，避免误禁用当前正在使用的账号。</div>';
    const foot = '<button type="button" class="btn" data-act="close-drawer">取消</button>' +
      '<button type="button" class="btn danger" data-act="v15-pool-disable-confirm|' + esc(p.id) + '" data-role="v15-pool-disable-confirm-btn">确认禁用</button>';
    return v15DrawerShell("禁用账号 · 移出账号池", body, foot, false, "pool-disable");
  }

  /* ======================================================================
     6. 请求明细失败重试
     ====================================================================== */
  function v15ReqRetry(id) {
    V.reqRetry[id] = "loading";
    render();
    setTimeout(function () {
      V.reqRetry[id] = "ok";
      render();
      toast("请求已重试成功（原型演示）", "ok");
    }, 500);
  }

  /* 请求失败重试条：render 后 DOM 增强（v7 局部更新会重写 .drawer-body，故不做字符串注入） */
  function v15EnhanceReqRetry() {
    if (!V.reqFail) return;
    const d = state.drawer;
    if (!d || d.type !== "v9-req") return;
    const id = d.payload;
    const body = document.querySelector("#drawer-root .drawer-body");
    if (!body) return;
    const rec = (typeof v9FindReq === "function") ? v9FindReq(id) : null;
    if (!rec || rec.status === 200) return;
    const old = body.querySelector('[data-role="v15-req-retry-box"]');
    if (old && old.parentNode) old.parentNode.removeChild(old);
    const st = V.reqRetry[id] || "idle";
    const box = document.createElement("div");
    box.className = "v15-req-retry";
    box.setAttribute("data-role", "v15-req-retry-box");
    box.setAttribute("data-req", id);
    if (st === "loading") {
      box.innerHTML = '<button type="button" class="btn sm" disabled aria-busy="true">重试中…</button>' +
        '<span class="v15-req-retry-state" data-role="v15-req-retry-state" role="status">正在重新请求上游…</span>';
    } else if (st === "ok") {
      box.innerHTML = '<span class="chip ok">已重试成功（演示）</span>' +
        '<span class="v15-req-retry-state" data-role="v15-req-retry-state" role="status">重试成功，请求已恢复；原始错误信息保留在下方。</span>';
    } else {
      box.innerHTML = '<button type="button" class="btn sm primary" data-act="v15-req-retry|' + esc(id) + '" data-role="v15-req-retry">重试请求</button>' +
        '<span class="v15-req-retry-state" data-role="v15-req-retry-state">上游失败，可重试；已加载的明细不会丢失。</span>';
    }
    const err = body.querySelector('[data-role="v9-req-error"]');
    let tokens = null;
    const secs = body.querySelectorAll(".v9-dsec");
    for (let i = 0; i < secs.length; i++) {
      const h = secs[i].querySelector("h4");
      if (h && /Tokens 用量/.test(h.textContent || "")) { tokens = secs[i]; break; }
    }
    if (err && err.parentNode === body) body.insertBefore(box, err.nextSibling);
    else if (tokens && tokens.parentNode === body) body.insertBefore(box, tokens);
    else body.insertBefore(box, body.firstChild);
  }

  /* ======================================================================
     7. Agent 会话删除确认抽屉（复用 v12 删除动作）
     ====================================================================== */
  function v15EnhanceSessionDelete() {
    if (state.dest !== "sessions") return;
    if (!state.v12 || state.v12.sessionTab !== "agent") return;
    const reader = $('[data-role="v12-as-reader"]');
    const oldBtn = $('[data-role="v12-as-delete"]');
    if (!reader || !oldBtn) return;
    if ($('[data-role="v15-as-delete-drawer-btn"]', reader)) return;
    const b = document.createElement("button");
    b.type = "button";
    b.className = "btn sm danger";
    b.setAttribute("data-act", "v15-as-delete-drawer");
    b.setAttribute("data-role", "v15-as-delete-drawer-btn");
    b.textContent = "抽屉确认删除";
    oldBtn.after(b);
  }

  function v15OpenSessionDelete() {
    const id = state.v12 && state.v12.asSelected;
    if (!id) return;
    V.sessionDrawerId = id;
    state.drawer = { type: "v15-session-delete", payload: id };
    render();
  }

  function v15SessionDeleteConfirm(id) {
    if (!state.v12) return;
    state.v12.asDelete = id;
    handleAction("v12-as-delete-confirm");
    state.drawer = null;
    V.sessionDrawerId = null;
    render();
  }

  function v15SessionDeleteDrawerHtml(id) {
    const s = V12_AS_SESSIONS.find(function (x) { return x.sessionId === id; });
    if (!s) {
      return v15DrawerShell("删除会话", '<div class="empty">会话不存在或已被删除。</div>',
        '<button type="button" class="btn" data-act="close-drawer">关闭</button>', false, "session-delete");
    }
    const isClaude = s.providerId === "claude";
    const body =
      '<div class="v15-session-delete-meta">' +
        '<div class="kv"><span class="k">会话标题</span><span class="v"><b>' + esc(s.title || s.sessionId) + "</b></span></div>" +
        '<div class="kv"><span class="k">源文件</span><span class="v mono">' + esc(s.sourcePath || (s.sessionId + ".jsonl")) + "</span></div>" +
        '<div class="kv"><span class="k">Provider</span><span class="v">' + esc(s.providerId || "") + "</span></div>" +
      "</div>" +
      '<div class="notice bad"><b>删除后不可恢复。</b>' +
        (isClaude ? "将一并清理同目录下的 <span class='mono'>&lt;sessionId&gt;/</span> 附属目录（工具结果等落盘文件）。" : "该会话的本地消息记录将被删除。") +
      "</div>";
    const foot = '<button type="button" class="btn" data-act="close-drawer">取消</button>' +
      '<button type="button" class="btn danger" data-act="v15-as-delete-confirm|' + esc(id) + '" data-role="v15-as-delete-confirm-btn">确认删除</button>';
    return v15DrawerShell("删除会话 · 确认", body, foot, false, "session-delete");
  }

  /* ======================================================================
     8. 抽屉外壳 + drawerHtml 包装（含设计说明条目 28）
     ====================================================================== */
  function v15DrawerShell(title, body, foot, wide, label) {
    return '<div class="overlay v15-drawer-overlay">' +
      '<div class="drawer-backdrop" data-act="close-drawer"></div>' +
      '<aside class="drawer ' + (wide ? "wide" : "") + '" role="dialog" aria-modal="true" aria-labelledby="v15-drawer-title" tabindex="-1" data-v15-drawer="' + esc(label || "") + '">' +
        '<div class="drawer-head"><div class="drawer-title" id="v15-drawer-title">' + title + "</div>" +
        '<button type="button" class="icon-btn" data-act="close-drawer" aria-label="关闭抽屉">✕</button></div>' +
        '<div class="drawer-body">' + body + "</div>" +
        (foot ? '<div class="drawer-foot">' + foot + "</div>" : "") +
      "</aside></div>";
  }

  const V15_DESIGN_ENTRY =
    '<div class="v3-item"><b>28 · v15 v20 交互深化（2026-12-22）</b><small>' +
    "模态栈统一（⌘K 叠开守卫 / 背景滚动锁 / backdrop 阻断 / 焦点陷阱 / Esc 仅栈顶 / 关闭还焦）；" +
    "供应商与绑定表单未保存离开确认；账号池加载 / 失败 / 无权限三态 + 禁用账号确认抽屉；" +
    "Agent 绑定目标可搜索 Combobox（14 目标键盘 / 过滤 / 空态 / 不可选标注）；绑定内原地嵌套添加供应商不丢草稿；" +
    "请求明细失败重试；Agent 会话删除确认抽屉；错误摘要可聚焦 + aria-describedby + 提交失败聚焦首错；绑定保存不预禁用；" +
    "skip link / focus-visible / z-index 层级表 / tabular-nums / 长 token 换行 / 28px 热区 / reduced-motion / toast aria-live / 状态文字化 / hover+focus 等价。" +
    "全部为包装既有函数 + render 后增强 + body 级浮层，v14 全部 95 项行为断言保留。</small></div>";

  const __v15PrevDrawerHtml = drawerHtml;
  drawerHtml = function () {
    let html = __v15PrevDrawerHtml.apply(this, arguments);
    const d = state.drawer;
    if (typeof html !== "string" || !d) return html;
    try {
      if (d.type === "v15-ag-binding") return v15AgBindingDrawerHtml();
      if (d.type === "v15-pool-disable") return v15PoolDisableDrawerHtml(d.payload || {});
      if (d.type === "v15-session-delete") return v15SessionDeleteDrawerHtml(d.payload);
      if (d.type === "design-notes" && html.indexOf("28 · v15") < 0) {
        const anchor = '<div class="v3-item"><b>27 · v14 交互优化';
        if (html.indexOf(anchor) >= 0) html = html.replace(anchor, V15_DESIGN_ENTRY + anchor);
      }
      // pv 表单 dirty 快照（仅表单步；预设选择步不追踪）
      if (state.pv && (state.pv.mode === "add" || state.pv.mode === "edit") && state.pv.step !== 1) {
        const key = state.pv.mode + "|" + (state.pv.editingId || "") + "|" + (state.pv.form && state.pv.form.presetId || "");
        if (V.pvSnapKey !== key) { V.pvSnapKey = key; V.pvSnap = JSON.stringify(state.pv.form); }
      } else if (!state.pv) {
        V.pvSnapKey = ""; V.pvSnap = "";
      }
    } catch (e) { /* 单层增强失败不影响主流程 */ }
    return html;
  };

  /* ======================================================================
     9. 动作包装
     ====================================================================== */
  const __v15PrevHandleAction = handleAction;
  handleAction = function (act, arg) {
    try {
      if (act === "v15-ag-new") { v15OpenAgBinding(); return; }
      if (act === "v15-ag-save") { v15AgSave(); return; }
      if (act === "v15-ag-target-clear") {
        V.agQuery = ""; V.agDraft.target = ""; V.agActiveId = null; V.agListOpen = true;
        render();
        const inp = $("#v15-ag-target-input"); if (inp) { try { inp.focus(); } catch (e) {} }
        return;
      }
      if (act === "v15-ag-add-provider") { v15OpenNestedPv(); return; }
      if (act === "v15-np-cancel") { v15CloseNestedPv(); return; }
      if (act === "v15-np-save") { v15NestedPvSave(); return; }
      if (act === "v15-discard-keep") { v15DiscardKeep(); return; }
      if (act === "v15-discard-discard") { v15DiscardDiscard(); return; }
      if (act === "v15-pool-state") {
        if (["ready", "loading", "error", "forbidden"].indexOf(arg) >= 0) { V.poolState = arg; render(); }
        return;
      }
      if (act === "v15-pool-retry") {
        V.poolState = "loading";
        render();
        setTimeout(function () { V.poolState = "ready"; render(); toast("账号池已重新加载（演示）", "ok"); }, 500);
        return;
      }
      if (act === "v15-pool-disable") { v15OpenPoolDisable(arg); return; }
      if (act === "v15-pool-disable-confirm") { v15PoolDisableConfirm(arg); return; }
      if (act === "v15-req-retry") { v15ReqRetry(arg); return; }
      if (act === "v15-as-delete-drawer") { v15OpenSessionDelete(); return; }
      if (act === "v15-as-delete-confirm") { v15SessionDeleteConfirm(arg); return; }
    } catch (e) { /* v15 动作异常不阻断既有动作链 */ }
    return __v15PrevHandleAction.apply(this, arguments);
  };

  /* ======================================================================
     10. 事件委托：Combobox 键盘 / 输入 / 选项 / 错误链接 / 外部点击
     ====================================================================== */
  document.addEventListener("keydown", function (e) {
    const inp = e.target && e.target.id === "v15-ag-target-input" ? e.target : null;
    if (!inp) return;
    const filtered = v15AgTargetFiltered();
    const enabled = filtered.filter(function (t) { return t.bindable; });
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!V.agListOpen) {
        V.agListOpen = true;
        V.agActiveId = V.agDraft.target || (e.key === "ArrowDown" ? (enabled[0] && enabled[0].id) : (enabled[enabled.length - 1] && enabled[enabled.length - 1].id));
        render();
        return;
      }
      if (!enabled.length) return;
      let idx = enabled.findIndex(function (t) { return t.id === V.agActiveId; });
      if (e.key === "ArrowDown") idx = idx < 0 ? 0 : (idx + 1) % enabled.length;
      else idx = idx < 0 ? enabled.length - 1 : (idx - 1 + enabled.length) % enabled.length;
      V.agActiveId = enabled[idx].id;
      render();
    } else if (e.key === "Enter") {
      if (V.agListOpen && V.agActiveId) { e.preventDefault(); v15SelectTarget(V.agActiveId); }
    }
  });

  document.addEventListener("input", function (e) {
    if (e.target && e.target.id === "v15-ag-target-input") {
      V.agQuery = e.target.value;
      V.agDraft.target = "";
      V.agActiveId = null;
      V.agListOpen = true;
      render();
    } else if (e.target && e.target.id === "v15-ag-note") {
      V.agDraft.note = e.target.value;
    }
  });

  document.addEventListener("focusin", function (e) {
    if (e.target && e.target.id === "v15-ag-target-input" && !V.agDraft.target && !V.agListOpen) {
      if (agSuppressFocusOpen) { agSuppressFocusOpen = false; return; }
      V.agListOpen = true;
      render();
    }
  });

  document.addEventListener("change", function (e) {
    const el = e.target;
    if (!el) return;
    if (el.id === "v15-ag-provider") {
      if (el.value === "__add__") { v15OpenNestedPv(); return; }
      V.agDraft.providerId = el.value;
      const m = providerMeta(el.value);
      V.agDraft.model = (m && m.models && m.models[0]) || "";
      V.agErrors.provider = ""; V.agErrors.model = "";
      render();
    } else if (el.id === "v15-ag-model") {
      V.agDraft.model = el.value;
      V.agErrors.model = "";
    }
  });

  document.addEventListener("click", function (e) {
    if (!e.target || !e.target.closest) return;
    const opt = e.target.closest("[data-v15-opt]");
    if (opt) {
      const id = opt.getAttribute("data-v15-opt");
      const t = V15_BIND_TARGETS.find(function (x) { return x.id === id; });
      if (t && t.bindable) v15SelectTarget(id);
      return;
    }
    const link = e.target.closest("[data-v15-error-link]");
    if (link) {
      e.preventDefault();
      const k = link.getAttribute("data-v15-error-link");
      const map = { target: "v15-ag-target-input", provider: "v15-ag-provider", model: "v15-ag-model" };
      const el = document.getElementById(map[k]);
      if (el) { try { el.focus(); } catch (err) {} }
      return;
    }
    if (V.agListOpen && !e.target.closest(".v15-combobox")) {
      V.agListOpen = false;
      agSuppressFocusOpen = true;
      render();
      agSuppressFocusOpen = false;
    }
  });

  /* ======================================================================
     11. render 后 DOM 增强
     ====================================================================== */
  function v15EnhanceGlobal() {
    if (!$(".v15-skip-link")) {
      const a = document.createElement("a");
      a.className = "v15-skip-link";
      a.href = "#main-content";
      a.textContent = "跳到主内容";
      document.body.insertBefore(a, document.body.firstChild);
    }
    const main = $(".main");
    if (main && !main.id) { main.id = "main-content"; main.setAttribute("tabindex", "-1"); }
    const toasts = $("#toasts");
    if (toasts) { toasts.setAttribute("aria-live", "polite"); toasts.setAttribute("role", "status"); }
    $$(".tbl td.r, .v12-kpi b, .sim-tile b, .v9-kpi b").forEach(function (n) { n.classList.add("v15-tnum"); });
    $$(".mono, .token-mono, .ag-path").forEach(function (n) { n.classList.add("v15-wrap"); });
  }

  function v15EnhanceAgEntry() {
    if (state.dest !== "agent-binding") return;
    const list = $('[data-role="ag-list"]');
    if (!list) return;
    const head = list.querySelector(".card-head");
    if (!head || $('[data-role="v15-ag-new-btn"]', head)) return;
    const b = document.createElement("button");
    b.type = "button";
    b.className = "btn sm primary";
    b.setAttribute("data-act", "v15-ag-new");
    b.setAttribute("data-role", "v15-ag-new-btn");
    b.textContent = "＋ 新建绑定（可搜索目标）";
    const grow = head.querySelector(".grow");
    if (grow) head.insertBefore(b, grow); else head.appendChild(b);
  }

  function v15Enhance() {
    try { v15EnhanceGlobal(); } catch (e) {}
    try { v15EnhancePool(); } catch (e) {}
    try { v15EnhanceAgEntry(); } catch (e) {}
    try { v15EnhanceSessionDelete(); } catch (e) {}
    try { v15EnhanceReqRetry(); } catch (e) {}
    // discard 浮层在底层抽屉切换后自动撤销
    if (V.discard) {
      const still = (V.discard === "pv" && state.drawer && state.drawer.type === "pv" && state.pv &&
        (state.pv.mode === "add" || state.pv.mode === "edit") && state.pv.step !== 1) ||
        (V.discard === "ag" && state.drawer && state.drawer.type === "v15-ag-binding");
      if (!still) V.discard = null;
    }
    try { v15SyncOverlays(); } catch (e) {}
    try { v15SyncScrollLock(); } catch (e) {}
    // 抽屉关闭后的后置还焦（入口按钮在本次 render 的 enhance 阶段才重建）
    if (!state.drawer && V.focusReturn) {
      const sel = V.focusReturn;
      V.focusReturn = null;
      const el = document.querySelector(sel);
      if (el && typeof el.focus === "function") { try { el.focus(); } catch (e) {} }
    }
  }

  const __v15PrevRender = render;
  render = function () {
    const r = __v15PrevRender.apply(this, arguments);
    try { v15Enhance(); } catch (e) {}
    return r;
  };

  /* ======================================================================
     12. 调试 / 验收句柄
     ====================================================================== */
  window.__v15 = {
    version: "v15",
    reset: function () {
      V.poolState = "ready"; V.reqFail = false; V.reqRetry = {};
      V.agDraft = { target: "", providerId: "", model: "", note: "" }; V.agDraftSnap = "";
      V.agErrors = {}; V.agSubmitting = false; V.agQuery = ""; V.agActiveId = null; V.agListOpen = false;
      V.nestedPv = null; V.discard = null; V.poolDisableCalls = []; V.sessionDrawerId = null;
      V.pvSnapKey = ""; V.pvSnap = ""; V.focusReturn = null;
      state.drawer = null; state.pv = null;
      render();
      return true;
    },
    poolState: function (s) {
      if (["ready", "loading", "error", "forbidden"].indexOf(s) >= 0) { V.poolState = s; render(); }
      return V.poolState;
    },
    setReqFail: function (b) { V.reqFail = !!b; render(); return V.reqFail; },
    openFailedReq: function () {
      const r = (typeof v9Records === "function") ? v9Records().find(function (x) { return x.status >= 400; }) : null;
      if (!r) return null;
      V.reqFail = true;
      V.reqRetry[r.id] = "idle";
      state.drawer = { type: "v9-req", payload: r.id };
      render();
      return r.id;
    },
    openAgBinding: v15OpenAgBinding,
    openPoolDisable: function (id) { v15OpenPoolDisable(id); },
    openSessionDelete: v15OpenSessionDelete,
    agDraft: function () { return JSON.parse(JSON.stringify(V.agDraft)); },
    agTargetCount: function () { return V15_BIND_TARGETS.length; },
    poolDisableCalls: function () { return V.poolDisableCalls.slice(); },
    reqRetryState: function (id) { return V.reqRetry[id] || "idle"; },
    modalOpen: function () { return !!v15TopLayer(); },
    topLayerKind: function () {
      const t = v15TopLayer();
      if (!t) return null;
      if (t.id === "palette") return "palette";
      if (t.hasAttribute && t.hasAttribute("data-v15-overlay")) return t.getAttribute("data-v15-overlay");
      if (t.classList && t.classList.contains("drawer")) return "drawer";
      return "other";
    },
    discardOpen: function () { return !!V.discard; },
    nestedOpen: function () { return !!V.nestedPv; },
    comboboxOpen: function () { return !!V.agListOpen; },
    selectTarget: function (id) { v15SelectTarget(id); },
    setAgDraft: function (patch) { Object.assign(V.agDraft, patch || {}); render(); }
  };

  /* ---------- 首屏重渲染 ---------- */
  render();
})();
