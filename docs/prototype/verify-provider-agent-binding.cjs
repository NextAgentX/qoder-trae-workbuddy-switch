#!/usr/bin/env node
/* 原型验收：「供应商（Provider）+ Agent 绑定」v2（2026-12-19，照搬 magpie 版）
 *
 * 对应方案：docs/specs/PROVIDER-AND-AGENT-BINDING.md（v2 §7.5 / §13.6）
 * 覆盖：
 *   A. 壳层与初始数据：子导航 6 项、6 个供应商卡、7 个平台只读卡
 *   B. 预设选择：76 条 magpie 预设 + 2 条自定义、搜索、分类 tab 计数 44/25/6/1
 *   C. 预设添加：Kimi 预设 → 预填 → 保存并启用 → 自动拉模型
 *   D. 表单校验：保留字 / 已占用 / http 非回环 / user:pass@ / 至少一条 URL
 *   E. Regions 切换：智谱「按量 / Coding Plan」切套餐重填三地址
 *   F. endpoint 预设（Azure）未填资源地址被拒
 *   G. 本机预设 ollama：保存成功但自动拉模型失败不阻塞（保留空清单）
 *   H. 自定义 OAuth：Authorize/Token 必填 → 弹窗 pending → denied → retry → ok → 保存为 kind:"oauth"
 *   I. 种子 OAuth needs_reauth（Copilot）重新授权恢复
 *   J. 独立端口：编辑 OpenRouter 端口冲突（5790）被拒 → 改 5792 生效并展示复制
 *   K. 测试连接：DeepSeek 成功 / Ollama 失败 均回写 lastTest
 *   L. Agent 绑定：初始漂移差异展示 → Codex 重新应用恢复已生效
 *   M. Agent 绑定：OpenCode 选 deepseek → 应用 → 已生效 + 新建专用 Key
 *   N. 无模型供应商（ollama）：模型下拉禁用 + 应用禁用
 *   O. 解绑：默认勾选吊销专用 Key → 绑定与 Key 一并移除
 *   P. 平台账号池绑定：dsh 选 doubao → 自动启用平台命名空间 → 已生效；无账号平台选项禁用
 *   Q. 统一网关停用：banner + 所有「应用」禁用
 *   R. 从 Agent 行「＋ 添加供应商…」：保存后自动回选并自动选模型
 *   S. 删除级联：影响清单（解绑 / 吊销 Key / 移除命名空间）→ 确认 → 清理完成
 *   T. 无影响删除：单次确认即可
 *   U. 命名空间页开关与供应商 enabled 联动
 *   V. 重置演示数据恢复初始
 *
 * 运行：node docs/prototype/verify-provider-agent-binding.cjs
 * 退出码：0 全过 / 1 有 FAIL。
 */
const path = require("node:path");
const fs = require("node:fs");
const { JSDOM, VirtualConsole } = require("jsdom");

const FILE = "provider-agent-binding.html";
const results = [];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function expect(cond, message) {
  if (!cond) throw new Error(message);
}

async function boot() {
  const html = fs.readFileSync(path.join(__dirname, FILE), "utf8");
  const errors = [];
  const toastTimers = [];
  const vc = new VirtualConsole();
  vc.on("jsdomError", (e) => errors.push(String((e && e.message) || e)));
  const dom = new JSDOM(html, {
    runScripts: "dangerously",
    url: "https://proto.local/" + FILE,
    pretendToBeVisual: true,
    virtualConsole: vc,
    beforeParse(window) {
      const schedule = window.setTimeout.bind(window);
      window.setTimeout = (fn, ms, ...args) => {
        if (ms === 3600) return toastTimers.push(() => fn(...args));
        return schedule(fn, ms, ...args);
      };
    }
  });
  await sleep(80);
  dom.__errors = errors;
  dom.toastTimers = toastTimers;
  return dom;
}

(async () => {
  console.log("\n供应商（Provider）+ Agent 绑定 · 原型 v2 行为验收（照搬 magpie 版）\n");
  const dom = await boot();
  const w = dom.window;
  const doc = w.document;

  const q = (tid) => doc.querySelector('[data-testid="' + tid + '"]');
  const need = (tid) => {
    const el = q(tid);
    if (!el) throw new Error("找不到 data-testid=" + tid);
    return el;
  };
  const clickT = (tid) => { need(tid).click(); };
  const setVal = (tid, val) => {
    const el = need(tid);
    el.value = val;
    el.dispatchEvent(new w.Event("input", { bubbles: true }));
  };
  const pick = (tid, val) => {
    const el = need(tid);
    el.value = val;
    el.dispatchEvent(new w.Event("change", { bubbles: true }));
  };
  const setCheck = (tid, val) => {
    const el = need(tid);
    el.checked = val;
    el.dispatchEvent(new w.Event("change", { bubbles: true }));
  };
  const S = () => w.__proto.getState();
  const prov = (id) => S().providers.find((p) => p.id === id);
  const plat = (id) => S().platforms.find((p) => p.id === id);
  const text = (el) => (el ? el.textContent.replace(/\s+/g, " ").trim() : "");
  const reset = async () => { w.__proto.reset(); await sleep(15); };

  let seq = 0;
  async function step(name, fn) {
    seq += 1;
    try {
      const detail = await fn();
      results.push({ ok: true, name });
      console.log(`  ok   ${String(seq).padStart(2, "0")} ${name}${detail ? "  → " + detail : ""}`);
    } catch (error) {
      results.push({ ok: false, name, error: error.message });
      console.log(` FAIL  ${String(seq).padStart(2, "0")} ${name}  → ${error.message}${process.env.DEBUG_VERIFY ? "\n" + error.stack : ""}`);
      try { w.__proto.reset(); } catch (e) {}
    }
  }

  /* ---------- A. 壳层与初始数据 ---------- */
  await step("A1 启动无脚本错误；子导航 6 项、版本钩子就绪", async () => {
    expect(dom.__errors.length === 0, "脚本错误：" + dom.__errors.join(" | "));
    expect(w.__proto && w.__proto.version === "provider-agent-binding-v2", "window.__proto 未就绪");
    const navs = Array.from(doc.querySelectorAll(".nav-item")).map((x) => x.textContent.replace(/\s+/g, " ").trim());
    expect(navs.length === 6, "子导航应为 6 项，实际 " + navs.length);
    expect(navs[1].indexOf("供应商") === 0 && navs[2].indexOf("Agent 绑定") === 0, "子导航顺序不对：" + navs.join(" / "));
    return navs.join(" | ");
  });

  await step("A2 供应商页：6 个供应商卡 + 7 个平台只读卡；初始 2/4 绑定", async () => {
    expect(doc.querySelectorAll('[data-testid^="provider-card-"]').length === 6, "供应商卡应 6 个");
    expect(doc.querySelectorAll('[data-testid^="platform-card-"]').length === 7, "平台只读卡应 7 个");
    expect(Object.keys(S().bindings).length === 2, "初始绑定应 2 个");
    const platCard = need("platform-card-doubao");
    expect(text(platCard).indexOf("只读投影") >= 0, "平台卡应标注只读投影");
    expect(text(platCard).indexOf("未启用") >= 0, "豆包平台应显示未启用");
    const copilot = need("provider-card-copilot");
    expect(text(copilot).indexOf("OAuth 授权已过期") >= 0, "Copilot 卡应显示授权过期");
    return "6 providers / 7 platforms";
  });

  /* ---------- B. 预设选择 ---------- */
  await step("B1 添加弹窗：76 条预设 + 2 条自定义 = 78 卡；分类计数 44/25/6/1", async () => {
    clickT("add-provider-btn");
    await sleep(10);
    expect(need("add-modal"), "未打开添加弹窗");
    expect(w.__proto.presetCount === 76, "预设数应为 76，实际 " + w.__proto.presetCount);
    expect(q("preset-list").children.length === 78, "全部 tab 应有 78 张卡（76+2），实际 " + q("preset-list").children.length);
    const tabsText = text(need("preset-tabs"));
    ["厂商 44", "聚合 25", "本机 6", "远程 1", "自定义 2"].forEach((s) => {
      expect(tabsText.indexOf(s) >= 0, "tab 计数缺失：" + s + "（实际：" + tabsText + "）");
    });
    clickT("preset-tab-custom");
    expect(q("preset-list").children.length === 2, "自定义 tab 应 2 张卡");
    expect(need("preset-card-custom-api") && need("preset-card-custom-oauth"), "自定义卡缺失");
    clickT("preset-tab-all");
    return "78 cards; 44/25/6/1";
  });

  await step("B2 预设搜索：'kimi' 仅留 Kimi 系；'ollama' 命中本机预置", async () => {
    setVal("preset-search", "kimi");
    expect(need("preset-card-moonshot-cn"), "搜索 kimi 应命中 moonshot-cn");
    expect(!q("preset-card-deepseek"), "搜索 kimi 不应再显示 deepseek");
    const cnt = q("preset-list").children.length;
    expect(cnt >= 1 && cnt < 78, "搜索后数量应减少，实际 " + cnt);
    setVal("preset-search", "ollama");
    expect(need("preset-card-ollama"), "搜索 ollama 应命中预设卡片");
    setVal("preset-search", "");
    return "kimi 命中 " + cnt + " 张";
  });
  clickT("modal-close");

  /* ---------- C. 预设添加 ---------- */
  await step("C1 选 Kimi 预设 → id 自动 slug、三地址预填 → 保存并启用 → 自动拉模型", async () => {
    await reset();
    clickT("add-provider-btn");
    setVal("preset-search", "kimi");
    clickT("preset-card-moonshot-cn");
    await sleep(10);
    expect(need("add-form-modal"), "未进入步骤 2 表单");
    expect(need("f-id").value === "moonshot-cn", "id 应自动填 moonshot-cn，实际 " + need("f-id").value);
    expect(String(need("f-chat").value).indexOf("moonshot") >= 0, "Chat URL 未按预设预填：" + need("f-chat").value);
    expect(need("f-enable-ns").checked === true, "「保存并启用」应默认勾选");
    const hadModels = String(need("f-models").value).trim().length > 0;
    setVal("f-key", "sk-kimi-test-123456");
    clickT("f-save");
    await sleep(30);
    const p = prov("moonshot-cn");
    expect(p, "保存后应出现 moonshot-cn 供应商");
    expect(p.enabled === true && p.kind === "api_key", "应启用且为 api_key");
    expect(p.apiKeyHint === "sk-••••3456", "Key 应掩码保存（sk-••••后四位），实际 " + p.apiKeyHint);
    expect(p.apiKeyPlain === "sk-kimi-test-123456", "明文应只存于内核字段 apiKeyPlain（运行时），不回显到卡片");
    expect(p.chatBaseUrl.indexOf("moonshot") >= 0, "chatBaseUrl 未保存");
    expect(need("provider-card-moonshot-cn"), "列表未出现新供应商卡");
    if (!hadModels) {
      expect(p.models.length === 0, "保存瞬间模型应为空（等待自动拉取）");
      await sleep(240);
      const p2 = prov("moonshot-cn");
      expect(p2.models.length > 0 && p2.modelsSource === "fetched", "自动拉模型应成功并回写，实际：" + JSON.stringify(p2.models));
    } else {
      expect(p.models.length > 0, "预设候选模型应保留");
    }
    return "id=moonshot-cn · models=" + prov("moonshot-cn").models.length;
  });

  /* ---------- D. 表单校验 ---------- */
  await step("D1 自定义 API 供应商校验链：保留字 → 已占用 → http 非回环 → user:pass@ → 成功", async () => {
    await reset();
    clickT("add-provider-btn");
    clickT("preset-tab-custom");
    clickT("preset-card-custom-api");
    await sleep(10);
    expect(need("add-form-modal"), "未进入自定义表单");
    expect(!q("f-key") === false, "自定义 API Key 应有 f-key 输入");
    setVal("f-name", "我的供应商");
    setVal("f-id", "api");
    setVal("f-chat", "https://api.example.com/v1");
    clickT("f-save");
    expect(text(need("f-error")).indexOf("保留字") >= 0, "保留字应被拒：" + text(need("f-error")));

    setVal("f-id", "deepseek");
    clickT("f-save");
    expect(text(need("f-error")).indexOf("占用") >= 0, "已占用 id 应被拒：" + text(need("f-error")));

    setVal("f-id", "my-test");
    setVal("f-chat", "http://example.com/v1");
    clickT("f-save");
    expect(text(need("f-error")).indexOf("https") >= 0, "http 非回环应被拒：" + text(need("f-error")));

    setVal("f-chat", "https://user:pass@example.com/v1");
    clickT("f-save");
    expect(text(need("f-error")).indexOf("用户名或密码") >= 0, "带凭据 URL 应被拒：" + text(need("f-error")));

    setVal("f-chat", "");
    clickT("f-save");
    expect(text(need("f-error")).indexOf("至少填写一条") >= 0, "无任何 URL 应被拒：" + text(need("f-error")));

    setVal("f-chat", "https://api.example.com/v1");
    clickT("f-save");
    await sleep(20);
    const p = prov("my-test");
    expect(p && p.name === "我的供应商" && p.enabled === true, "校验通过后应保存成功");
    expect(!q("add-form-modal"), "保存成功后弹窗应关闭");
    return "5 条校验 + 1 次成功保存";
  });

  /* ---------- E. Regions 切换 ---------- */
  await step("E1 Regions：智谱切换套餐（按量 → Coding Plan）重填 OpenAI / Responses 地址", async () => {
    await reset();
    clickT("add-provider-btn");
    setVal("preset-search", "zhipu");
    clickT("preset-card-zhipu");
    await sleep(10);
    expect(need("f-region"), "智谱表单应有 regions 下拉");
    const beforeChat = need("f-chat").value;
    const beforeResp = need("f-responses").value;
    expect(beforeChat.indexOf("bigmodel.cn") >= 0, "默认套餐 chat 应预填 bigmodel.cn：" + beforeChat);
    pick("f-region", "1");
    await sleep(10);
    const afterChat = need("f-chat").value;
    const afterResp = need("f-responses").value;
    expect(afterChat !== beforeChat || afterResp !== beforeResp, "切换套餐后地址应变化");
    expect(afterChat.indexOf("coding") >= 0, "Coding 套餐 chat 应含 /api/coding/：" + afterChat);
    clickT("modal-close");
    return beforeChat + "  →  " + afterChat;
  });

  /* ---------- F. endpoint 预设 ---------- */
  await step("F1 Azure 预设（endpoint 型）：不填资源地址保存被拒并提示", async () => {
    await reset();
    clickT("add-provider-btn");
    setVal("preset-search", "azure");
    clickT("preset-card-azure");
    await sleep(10);
    expect(need("add-form-modal"), "未进入 Azure 表单");
    expect(String(need("f-chat").value) === "", "Azure 预设不应预填固定地址");
    clickT("f-save");
    expect(text(need("f-error")).indexOf("资源地址") >= 0, "应提示填写资源地址：" + text(need("f-error")));
    clickT("modal-close");
    await sleep(10);
    expect(!q("add-form-modal") && !q("add-modal"), "关闭后弹窗应消失");
    return "endpoint 型空地址被拒";
  });

  /* ---------- G. 本机预设 ollama 拉取失败不阻塞 ---------- */
  await step("G1 Ollama 预设（已存在）：id 自动避让为 ollama-2；保存成功；自动拉模型失败仅 warning 不阻塞", async () => {
    await reset();
    clickT("add-provider-btn");
    setVal("preset-search", "ollama");
    const card = q('preset-card-ollama');
    expect(card, "未找到 ollama 预设卡");
    card.click();
    await sleep(10);
    expect(need("f-id").value === "ollama-2", "id 应自动避让为 ollama-2，实际 " + need("f-id").value);
    expect(need("f-key").value === "" && String(need("f-key").placeholder).indexOf("本机服务可留空") >= 0, "免 Key 预设 Key 可空并在 placeholder 提示");
    clickT("f-save");
    await sleep(30);
    const p = prov("ollama-2");
    expect(p && p.enabled === true, "ollama-2 应保存成功（未被拉取失败阻塞）");
    expect(!q("add-form-modal"), "弹窗应已关闭");
    await sleep(240);
    expect(prov("ollama-2").models.length === 0, "失败后应保留空清单");
    expect(text(doc.getElementById("toasts")).indexOf("未能拉取模型") >= 0, "应有 warning toast 提示未能拉取模型");
    return "ollama-2 saved; fetch fail → warning";
  });

  /* ---------- H. 自定义 OAuth ---------- */
  await step("H1 自定义 OAuth：必填校验 → 弹窗 pending → 模拟拒绝(provider_oauth_denied) → 重试 → 成功 → 保存 kind:oauth", async () => {
    await reset();
    clickT("add-provider-btn");
    clickT("preset-tab-custom");
    clickT("preset-card-custom-oauth");
    await sleep(10);
    expect(need("add-form-modal"), "未进入 OAuth 表单");
    expect(!q("f-key"), "OAuth 表单不应有 API Key 输入");
    setVal("f-name", "My OAuth");
    setVal("f-id", "myoauth");
    setVal("f-chat", "https://api.myoauth.dev/v1");
    clickT("f-oauth-start");
    expect(text(need("f-error")).indexOf("Authorize URL") >= 0, "未填 OAuth 地址应被拒：" + text(need("f-error")));
    setVal("f-oauth-authorize", "https://auth.example.com/oauth/authorize");
    setVal("f-oauth-token", "https://auth.example.com/oauth/token");
    clickT("f-oauth-start");
    await sleep(10);
    expect(need("oauth-modal"), "应打开 OAuth 授权弹窗");
    expect(text(need("oauth-status")).indexOf("等待浏览器授权") >= 0, "初始应为等待授权");
    clickT("oauth-simulate-deny");
    expect(need("oauth-status").getAttribute("data-state") === "denied", "拒绝后状态应为 denied");
    expect(text(need("oauth-status")).indexOf("provider_oauth_denied") >= 0, "拒绝应展示错误码 provider_oauth_denied");
    clickT("oauth-retry");
    expect(text(need("oauth-status")).indexOf("等待浏览器授权") >= 0, "重试后应回到等待授权");
    clickT("oauth-simulate-ok");
    expect(need("oauth-status").getAttribute("data-state") === "ok", "模拟成功后状态应为 ok");
    clickT("oauth-done");
    await sleep(10);
    expect(need("add-form-modal"), "完成后应回到添加表单");
    expect(text(need("f-oauth-account")).indexOf("已授权") >= 0, "表单应显示已授权账号");
    clickT("f-save");
    await sleep(30);
    const p = prov("myoauth");
    expect(p && p.kind === "oauth" && p.authType === "oauth" && p.enabled === true, "应保存为 kind:oauth 且启用");
    expect(p.oauth && p.oauth.account === "jackey@example.com" && p.oauth.state === "ok", "OAuth 账号应记录：" + JSON.stringify(p.oauth));
    const card = need("provider-card-myoauth");
    expect(text(card).indexOf("OAuth") >= 0, "列表应出现 OAuth 供应商卡");
    return "oauth saved; denied→retry→ok";
  });

  /* ---------- I. 种子 OAuth needs_reauth ---------- */
  await step("I1 Copilot 授权过期（needs_reauth）→ 重新授权（设备码弹窗）→ 恢复 ok", async () => {
    await reset();
    expect(need("provider-reauth-copilot"), "初始应有 Copilot 重新授权入口");
    clickT("provider-reauth-copilot");
    await sleep(10);
    expect(need("oauth-modal"), "应打开 OAuth 弹窗");
    expect(text(need("oauth-code")) === "WDJB-MJHT", "设备码流程应显示用户码：" + text(need("oauth-code")));
    expect(text(need("oauth-modal")).indexOf("设备码流程") >= 0, "应标明设备码流程");
    clickT("oauth-simulate-ok");
    clickT("oauth-done");
    await sleep(10);
    expect(prov("copilot").oauth.state === "ok", "Copilot oauth.state 应恢复 ok");
    expect(text(need("provider-card-copilot")).indexOf("授权过期") < 0, "恢复后卡片不应再显示过期");
    expect(!q("provider-reauth-copilot"), "恢复后重新授权入口应消失");
    return "needs_reauth → ok";
  });

  /* ---------- J. 独立端口 ---------- */
  await step("J1 编辑 OpenRouter：端口 5791 已开；改 5790 被拒（统一网关占用）；改 5792 生效并展示复制", async () => {
    await reset();
    clickT("provider-edit-openrouter");
    await sleep(10);
    expect(need("edit-modal"), "未打开编辑弹窗");
    expect(need("f-port-enabled").checked === true, "OpenRouter 应已勾选独立端口");
    expect(need("f-port").value === "5791", "端口应预填 5791，实际 " + need("f-port").value);
    setVal("f-port", "5790");
    clickT("f-save");
    expect(text(need("f-error")).indexOf("统一网关") >= 0, "5790 冲突应被拒：" + text(need("f-error")));
    setVal("f-port", "5792");
    clickT("f-save");
    await sleep(20);
    expect(prov("openrouter").dedicatedPort === 5792, "端口应更新为 5792，实际 " + prov("openrouter").dedicatedPort);
    expect(text(need("provider-card-openrouter")).indexOf("127.0.0.1:5792") >= 0, "卡片应展示独立端口 5792");
    clickT("provider-copy-port-openrouter");
    expect(text(doc.getElementById("toasts")).indexOf("已复制 Base URL") >= 0, "复制端口应 toast 提示");
    return "5791 → 5790 rejected → 5792 ok";
  });

  /* ---------- K. 测试连接 ---------- */
  await step("K1 测试连接：DeepSeek 成功回写 lastTest；Ollama 失败回写失败信息", async () => {
    await reset();
    clickT("provider-test-deepseek");
    expect(need("provider-test-deepseek").disabled === true, "测试中按钮应禁用（loading）");
    await sleep(200);
    const ds = prov("deepseek");
    expect(ds.lastTest && ds.lastTest.ok === true && ds.lastTest.latencyMs > 0, "DeepSeek 应测试成功");
    expect(text(need("provider-card-deepseek")).indexOf("可用 ·") >= 0, "卡片应展示可用");
    clickT("provider-test-ollama");
    await sleep(200);
    const ol = prov("ollama");
    expect(ol.lastTest && ol.lastTest.ok === false, "Ollama 应测试失败");
    expect(text(need("provider-card-ollama")).indexOf("失败 ·") >= 0, "卡片应展示失败");
    return "deepseek ok / ollama fail";
  });

  /* ---------- L. Agent 绑定：初始漂移与重新应用 ---------- */
  await step("L1 Agent 绑定页：4 行；claude-code 已生效、codex 已漂移（展示差异）；重新应用 codex → 已生效", async () => {
    await reset();
    clickT("subnav-agents");
    await sleep(10);
    expect(doc.querySelectorAll('[data-testid^="agent-row-"]').length === 4, "应有 4 个 Agent 行");
    expect(text(need("agent-state-claude-code")) === "已生效", "claude-code 初始应已生效：" + text(need("agent-state-claude-code")));
    expect(text(need("agent-state-codex")) === "已漂移", "codex 初始应已漂移：" + text(need("agent-state-codex")));
    const diff = need("agent-diff-codex");
    expect(text(diff).indexOf("openrouter/deepseek/deepseek-chat") >= 0, "漂移差异应展示期望值");
    expect(text(diff).indexOf("deepseek-chat") >= 0, "漂移差异应展示实际值");
    expect(text(need("agent-state-opencode")) === "未绑定", "opencode 初始应未绑定");
    clickT("agent-apply-codex");
    await sleep(20);
    expect(S().bindings.codex.state === "bound", "重新应用后 codex 应 bound");
    expect(text(need("agent-state-codex")) === "已生效", "重新应用后状态应显示已生效");
    expect(!q("agent-diff-codex"), "重新应用后漂移差异应消失");
    expect(S().bindings.codex.applied.fields.model === "openrouter/deepseek/deepseek-chat", "applied 期望值应回写正确模型");
    return "codex drifted → reapplied → bound";
  });

  /* ---------- M. Agent 绑定：Opencode 新建绑定与专用 Key ---------- */
  await step("M1 OpenCode 选 deepseek：模型下拉联动 deepseek-chat；应用 → 已生效 + 新建专用 Key（client/namespaces/models）", async () => {
    await reset();
    clickT("subnav-agents");
    expect(need("agent-apply-opencode").disabled === true, "未选供应商时应用应禁用");
    pick("agent-provider-opencode", "deepseek");
    await sleep(10);
    expect(need("agent-model-opencode").value === "deepseek-chat", "模型应默认选第一个 deepseek-chat");
    const opts = Array.from(need("agent-model-opencode").options).map((o) => o.value).filter(Boolean);
    expect(opts.indexOf("deepseek-reasoner") >= 0, "模型下拉应联动 provider.models");
    expect(need("agent-apply-opencode").disabled === false, "选好后应用应可用");
    const beforeKeys = S().keys.length;
    clickT("agent-apply-opencode");
    await sleep(20);
    const st = S();
    const b = st.bindings.opencode;
    expect(b && b.state === "bound" && b.modelId === "deepseek/deepseek-chat", "opencode 应已绑定 deepseek/deepseek-chat");
    expect(st.keys.length === beforeKeys + 1, "应新建 1 把专用 Key");
    const key = st.keys.find((k) => k.id === b.keyId);
    expect(key && key.client === "opencode" && key.namespaces.join() === "deepseek" && key.models.join() === "deepseek-chat", "专用 Key 作用域不对：" + JSON.stringify(key));
    expect(key.name === "OpenCode · DeepSeek", "专用 Key 命名应为「OpenCode · DeepSeek」：" + key.name);
    expect(text(need("agent-state-opencode")) === "已生效", "状态应显示已生效");
    expect(b.applied.fields["provider.buddy-switch.options.baseURL"] === "http://127.0.0.1:5790/v1", "applied.fields 应按目标格式写入");
    clickT("subnav-keys");
    await sleep(10);
    expect(text(need("keys-table")).indexOf("OpenCode · DeepSeek") >= 0, "密钥页应出现新专用 Key");
    clickT("subnav-agents");
    await sleep(10);
    return "bound opencode/deepseek-chat; new key " + key.id;
  });

  /* ---------- N. 无模型供应商 ---------- */
  await step("N1 切到 ollama（0 模型）：模型下拉禁用并提示（暂无模型），应用禁用", async () => {
    await reset();
    clickT("subnav-agents");
    pick("agent-provider-opencode", "ollama");
    await sleep(10);
    expect(need("agent-model-opencode").disabled === true, "无模型时模型下拉应禁用");
    expect(text(need("agent-model-opencode")).indexOf("暂无模型") >= 0, "应提示暂无模型");
    expect(need("agent-apply-opencode").disabled === true, "无模型时应用应禁用");
    return "model select disabled (暂无模型)";
  });

  /* ---------- O. 解绑 ---------- */
  await step("O1 解绑 claude-code：默认勾选吊销专用 Key → 绑定与 Key 一并移除，行回到未绑定", async () => {
    await reset();
    clickT("subnav-agents");
    clickT("agent-unbind-claude-code");
    await sleep(10);
    expect(need("unbind-modal"), "应打开解绑确认弹窗");
    expect(need("unbind-revoke").checked === true, "吊销专用 Key 应默认勾选");
    expect(text(need("unbind-modal")).indexOf("Claude Code · DeepSeek") >= 0, "应展示将吊销的 Key 名称");
    clickT("unbind-confirm");
    await sleep(20);
    expect(!S().bindings["claude-code"], "绑定应被移除");
    expect(!S().keys.some((k) => k.id === "k-uni-1"), "专用 Key k-uni-1 应被吊销");
    expect(text(need("agent-state-claude-code")) === "未绑定", "行状态应回到未绑定");
    expect(!q("agent-unbind-claude-code"), "解绑后不应再有解绑按钮");
    expect(S().keys.some((k) => k.id === "k-uni-2"), "其他 Key 不受影响");
    return "unbound + key revoked";
  });

  /* ---------- P. 平台账号池绑定 ---------- */
  await step("P1 平台绑定：dsh 选 doubao（未启用平台）→ 应用 → 自动启用命名空间 + 已生效；无账号平台选项禁用", async () => {
    await reset();
    clickT("subnav-agents");
    const optNoAcc = need("agent-provider-claude-code").querySelector('option[value="qoder-cn"]');
    expect(optNoAcc && optNoAcc.disabled === true && text(optNoAcc).indexOf("暂无账号") >= 0, "0 账号平台选项应禁用并标注");
    const optCopilot = need("agent-provider-claude-code").querySelector('option[value="copilot"]');
    expect(optCopilot && optCopilot.disabled === true && text(optCopilot).indexOf("授权过期") >= 0, "needs_reauth 供应商选项应禁用");
    const optSilicon = need("agent-provider-claude-code").querySelector('option[value="siliconflow"]');
    expect(optSilicon && optSilicon.disabled === true && text(optSilicon).indexOf("已停用") >= 0, "已停用供应商选项应禁用");
    pick("agent-provider-dsh", "doubao");
    await sleep(10);
    expect(need("agent-model-dsh").value === "doubao-seed-1.8", "平台模型应默认选第一个：" + need("agent-model-dsh").value);
    expect(text(need("agent-row-dsh")).indexOf("自动加入") >= 0 || text(need("agent-row-dsh")).indexOf("自动启用") >= 0, "应提示将自动启用平台命名空间");
    clickT("agent-apply-dsh");
    await sleep(20);
    const st = S();
    expect(plat("doubao").enabled === true, "doubao 平台命名空间应被自动启用");
    expect(st.bindings.dsh && st.bindings.dsh.modelId === "doubao/doubao-seed-1.8" && st.bindings.dsh.state === "bound", "dsh 应绑定 doubao/doubao-seed-1.8");
    const key = st.keys.find((k) => k.id === st.bindings.dsh.keyId);
    expect(key && key.namespaces.join() === "doubao" && key.client === "dsh", "平台绑定专用 Key 作用域不对");
    expect(text(need("agent-state-dsh")) === "已生效", "dsh 状态应为已生效");
    return "doubao auto-enabled; dsh bound";
  });

  /* ---------- Q. 网关停用 ---------- */
  await step("Q1 停用统一网关：Agent 页出现黄色 banner，所有「应用」禁用；重新启用后恢复", async () => {
    await reset();
    clickT("gateway-toggle");
    await sleep(10);
    expect(S().gateway.enabled === false, "顶栏点击后网关应停用");
    clickT("subnav-agents");
    await sleep(10);
    expect(need("gateway-disabled-banner"), "应显示网关未启用 banner");
    expect(text(need("gateway-disabled-banner")).indexOf("agent_binding_gateway_disabled") >= 0, "banner 应带错误码");
    ["claude-code", "codex", "opencode", "dsh"].forEach((t) => {
      expect(need("agent-apply-" + t).disabled === true, t + " 的应用按钮应禁用");
    });
    clickT("gateway-toggle");
    await sleep(10);
    expect(S().gateway.enabled === true && !q("gateway-disabled-banner"), "重新启用后 banner 应消失");
    expect(need("agent-apply-claude-code").disabled === false, "重新启用后已选好的行应用应恢复可用");
    return "banner + 4 disabled → re-enabled";
  });

  /* ---------- R. 从 Agent 行添加供应商 ---------- */
  await step("R1 Agent 行选「＋ 添加供应商…」→ 添加 Groq → 保存后回到 Agent 页并自动回选 groq + 拉取模型 → 可直接应用", async () => {
    await reset();
    clickT("subnav-agents");
    pick("agent-provider-opencode", "__add__");
    await sleep(10);
    expect(need("add-modal"), "应打开添加弹窗（步骤 1）");
    setVal("preset-search", "groq");
    clickT("preset-card-groq");
    await sleep(10);
    expect(need("add-form-modal"), "应进入步骤 2 表单");
    expect(need("f-id").value === "groq", "预设 groq id 应为 groq，实际 " + need("f-id").value);
    setVal("f-key", "gsk-test-abcdef");
    clickT("f-save");
    await sleep(30);
    expect(prov("groq") && prov("groq").enabled === true, "groq 应保存并启用");
    expect(w.__proto.getUi().section === "agents", "保存后应回到 Agent 绑定页");
    expect(need("agent-provider-opencode").value === "groq", "OpenCode 行应自动回选 groq，实际 " + need("agent-provider-opencode").value);
    await sleep(240);
    const groq = prov("groq");
    expect(groq.models.length > 0, "保存后应自动拉取模型");
    expect(need("agent-model-opencode").value === groq.models[0], "模型应自动回选第一个：" + need("agent-model-opencode").value);
    expect(need("agent-apply-opencode").disabled === false, "回选后应可直接应用");
    clickT("agent-apply-opencode");
    await sleep(20);
    expect(S().bindings.opencode && S().bindings.opencode.providerId === "groq" && S().bindings.opencode.state === "bound", "opencode 应已绑定 groq");
    return "groq added from agent row; bound " + S().bindings.opencode.modelId;
  });

  /* ---------- S. 删除级联 ---------- */
  await step("S1 删除 DeepSeek：影响清单（解绑 Claude Code / 吊销 Key / 移除命名空间）→ 确认 → 三项级联清理", async () => {
    await reset();
    clickT("subnav-providers");
    clickT("provider-delete-deepseek");
    await sleep(10);
    expect(need("delete-modal"), "应打开删除确认弹窗");
    const impact = need("delete-impact");
    expect(text(impact).indexOf("Claude Code") >= 0, "影响清单应列出将解绑的 Agent");
    expect(text(impact).indexOf("Claude Code · DeepSeek") >= 0, "影响清单应列出将吊销的专用 Key");
    expect(text(impact).indexOf("全量测试 Key") >= 0, "影响清单应列出引用 deepseek 命名空间的存量 Key");
    expect(text(impact).indexOf("将吊销 2 把 Key") >= 0, "应统计吊销数量（2 把引用 deepseek 的 Key）：" + text(impact));
    expect(text(impact).indexOf("deepseek") >= 0, "影响清单应列出将移除的命名空间");
    clickT("delete-confirm");
    await sleep(20);
    const st = S();
    expect(!st.providers.some((p) => p.id === "deepseek"), "deepseek 供应商应被删除");
    expect(!st.bindings["claude-code"], "claude-code 绑定应被级联解绑");
    expect(!st.keys.some((k) => k.id === "k-uni-1"), "Claude Code 专用 Key 应被吊销");
    expect(!st.keys.some((k) => k.id === "k-uni-2"), "引用 deepseek 命名空间的存量 Key k-uni-2 应一并吊销");
    expect(st.keys.some((k) => k.id === "k-uni-3"), "未引用 deepseek 的 Key（k-uni-3）不受影响");
    expect(!q("provider-card-deepseek"), "列表卡片应消失");
    clickT("subnav-agents");
    await sleep(10);
    expect(text(need("agent-state-claude-code")) === "未绑定", "Claude Code 行应回到未绑定");
    return "deleted + 1 binding + 1 key";
  });

  /* ---------- T. 无影响删除 ---------- */
  await step("T1 删除 SiliconFlow（无绑定 / 无 Key）：直接确认 → 删除", async () => {
    await reset();
    clickT("provider-delete-siliconflow");
    await sleep(10);
    expect(need("delete-modal") && !q("delete-impact"), "无影响时应直接进入单次确认");
    clickT("delete-confirm");
    await sleep(20);
    expect(!prov("siliconflow"), "siliconflow 应被删除");
    return "single-confirm delete ok";
  });

  /* ---------- U. 命名空间联动 ---------- */
  await step("U1 命名空间页：供应商开关与 provider.enabled 联动；平台开关可切", async () => {
    await reset();
    clickT("subnav-namespaces");
    await sleep(10);
    const rows = doc.querySelectorAll(".ns-row").length;
    expect(rows === 13, "命名空间应有 7 平台 + 6 供应商 = 13 行，实际 " + rows);
    setCheck("ns-toggle-siliconflow", true);
    await sleep(10);
    expect(prov("siliconflow").enabled === true, "命名空间开 SiliconFlow 后 provider.enabled 应为 true");
    setCheck("ns-toggle-trae-global", true);
    await sleep(10);
    expect(plat("trae-global").enabled === true, "平台命名空间开关应生效");
    clickT("subnav-providers");
    await sleep(10);
    expect(need("provider-toggle-siliconflow").checked === true, "供应商页开关应同步为勾选");
    return "ns toggle synced";
  });

  /* ---------- V. 重置演示数据 ---------- */
  await step("V1 重置演示数据：恢复 6 供应商 / 2 绑定 / 3 Key / 网关启用", async () => {
    clickT("reset-demo");
    const oldTimer = dom.toastTimers.at(-1);
    clickT("reset-demo");
    const currentTimer = dom.toastTimers.at(-1);
    expect(oldTimer && oldTimer !== currentTimer, "两次重置必须各自安排提示关闭");
    oldTimer();
    const st = S();
    expect(st.providers.length === 6 && st.bindings && Object.keys(st.bindings).length === 2 && st.keys.length === 3, "重置后状态未还原");
    expect(st.gateway.enabled === true, "重置后网关应启用");
    expect(text(doc.getElementById("toasts")).includes("演示数据已重置"), "旧回调不能清除新提示");
    currentTimer();
    expect(!text(doc.getElementById("toasts")), "本轮提示应按时消失");
    return "reset ok";
  });

  await sleep(30);
  const failed = results.filter((r) => !r.ok);
  console.log(`\n合计 ${results.length} 项：${results.length - failed.length} 通过，${failed.length} 失败\n`);
  try { w.close(); } catch (e) {}
  process.exit(failed.length ? 1 : 0);
})().catch((err) => {
  console.error("验收脚本异常：", err);
  process.exit(1);
});
