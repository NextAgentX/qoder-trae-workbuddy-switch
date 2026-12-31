#!/usr/bin/env node
"use strict";

// 融合交互原型的行为校验（JSDOM）。
//
// 对象：docs/prototype/fusion-interaction-2026-12.html
// 目的：在不打开浏览器的前提下，逐条验证 13 个目的地、深链、关键抽屉与融合新交互。
//
// 用法：node docs/prototype/verify-fusion-interaction-2026-12.cjs

const fs = require("node:fs");
const path = require("node:path");
const { JSDOM, VirtualConsole } = require("jsdom");

const FILE = path.join(__dirname, "fusion-interaction-2026-12.html");
const html = fs.readFileSync(FILE, "utf8");

const failures = [];
let checks = 0;

function ok(name, condition, detail = "") {
  checks += 1;
  if (!condition) failures.push(`${name}${detail ? " · " + detail : ""}`);
}

function textOf(el) {
  return (el?.textContent || "").replace(/\s+/g, " ").trim();
}

function main() {
  const errors = [];
  const virtualConsole = new VirtualConsole();
  virtualConsole.on("jsdomError", (error) => errors.push(error.message));

  const dom = new JSDOM(html, {
    runScripts: "dangerously",
    pretendToBeVisual: true,
    url: "file://" + FILE.replace(/\\/g, "/") + "#/v4/overview",
    virtualConsole,
    beforeParse(window) {
      window.addEventListener("error", (event) => errors.push(String(event.message || event.error)));
    },
  });

  const { window } = dom;
  const doc = window.document;
  const q = (selector) => doc.querySelector(selector);
  const qa = (selector) => Array.from(doc.querySelectorAll(selector));
  const byText = (selector, text) => qa(selector).find((el) => textOf(el).includes(text));
  const click = (el) => {
    if (!el) throw new Error("目标元素不存在");
    el.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
  };
  const input = (el, value) => {
    el.value = value;
    el.dispatchEvent(new window.Event("input", { bubbles: true }));
  };
  const toastText = () => qa("#toasts .toast").map(textOf).join(" | ");

  // 1) 壳层与 13 个目的地（12 个分组导航 + 底部设置）
  const navCount = qa("#nav .nav-item").length + qa('.side-foot [data-act="nav"][data-route="settings"]').length;
  ok("13 个侧栏目的地", navCount === 13, `实际 ${navCount}`);
  ok("默认落在概览", textOf(q("#view .title")) === "概览", textOf(q("#view .title")));
  ok("四宿主 Registry 可见", Boolean(byText("#view .card-title", "四宿主 Registry")));

  // 2) 账号页：筛选、搜索、详情抽屉、多选
  click(byText("#nav .nav-item", "账号"));
  ok("账号页标题", textOf(q("#view .title")) === "账号");
  ok("账号卡片渲染", qa("#view .card").length >= 6, `卡片 ${qa("#view .card").length}`);
  const search = q('[data-focus="acct-q"]');
  input(search, "Trae");
  ok("账号搜索生效", qa("#view .card").length <= 2, `搜索后 ${qa("#view .card").length}`);
  click(byText("#view .btn", "详情"));
  ok("账号详情抽屉打开", q("#drawer").classList.contains("show") && textOf(q("#drawer-title")).includes("账号详情"));
  click(q('#drawer [data-act="close-layer"]'));
  ok("抽屉可关闭", !q("#drawer").classList.contains("show"));
  ok("多选模式可开启", Boolean(byText("#view .btn", "多选")));
  click(byText("#view .btn", "多选"));
  ok("多选后出现 checkbox", qa('#view input[type="checkbox"]').length > 0);

  // 3) 额度页：三 tab、Key 多窗口限额
  click(byText("#nav .nav-item", "额度"));
  ok("额度页三 tab", qa("#view .tab").length >= 3);
  click(byText("#view .tab", "用量"));
  ok("额度 tab 可切换", Boolean(byText("#view .tab.on", "用量")));
  click(byText("#view .btn", "编辑 Key 限额"));
  ok("Key 限额抽屉打开", textOf(q("#drawer-title")).includes("Key 限额"));
  const before = qa("#drawer [data-limit-row]").length;
  click(byText("#drawer .btn", "添加限额"));
  const after = qa("#drawer [data-limit-row]").length;
  ok("添加限额生效（≤3）", after === Math.min(3, before + 1), `${before} → ${after}`);
  click(byText("#drawer .btn", "保存限额"));
  ok("保存限额有回执", toastText().includes("限额已保存"), toastText());

  // 4) 会话页：列表用量、阅读器、继续、网关对话
  click(byText("#nav .nav-item", "会话"));
  ok("会话列表有数据", qa("#view table tbody tr").length >= 5);
  click(byText("#view td .btn", "打开"));
  ok("会话阅读器打开", textOf(q("#view .title")).includes("重构网关调度器"));
  ok("每会话用量可见", Boolean(byText("#view .usage-cell", "总 tokens")));
  click(byText("#view .tab", "网关对话"));
  ok("网关对话默认关提示", textOf(q("#view")).includes("网关对话记录默认关闭"));
  click(byText("#view .btn", "继续会话"));
  ok("继续会话有回执", toastText().includes("恢复命令"), toastText());
  click(byText("#view .btn", "返回列表"));

  // 5) 网关页：六 tab、密钥、日志、trace
  click(byText("#nav .nav-item", "网关"));
  ok("网关六 tab", qa("#view .tab").length >= 6, `实际 ${qa("#view .tab").length}`);
  click(byText("#view .tab", "密钥"));
  ok("密钥表可见", textOf(q("#view")).includes("CI 流水线"));
  click(byText("#view .tab", "请求日志"));
  click(byText("#view td .btn", "解释"));
  ok("trace 抽屉打开", textOf(q("#drawer-title")).includes("路由决策"));
  click(q('#drawer [data-act="close-layer"]'));

  // 6) 隐私页：分区与默认关开关
  click(byText("#nav .nav-item", "隐私与安全"));
  ok("隐私页默认遮罩分区", Boolean(byText("#view .tab.on", "隐私遮罩")));
  click(byText("#view .tab", "同步与远程"));
  ok("对话记录默认关", textOf(q("#view")).includes("网关对话记录") && textOf(q("#view")).includes("OTLP"));
  const recSwitch = q('[data-act="trust-recording"]');
  click(recSwitch);
  ok("对话记录可开启", toastText().includes("已开启"), toastText());

  // 7) 扩展页：插件开关
  click(byText("#nav .nav-item", "扩展"));
  ok("插件卡渲染", qa("#view .card").length >= 6);
  const pluginSwitch = q('#view .switch');
  click(pluginSwitch);
  ok("插件开关有回执", toastText().includes("已关闭") || toastText().includes("已打开"), toastText());

  // 8) 命令面板
  doc.body.dispatchEvent(new window.KeyboardEvent("keydown", { key: "k", ctrlKey: true, bubbles: true }));
  ok("Ctrl+K 打开命令面板", q("#palette").classList.contains("show"));
  input(q("#palette-input"), "账号");
  ok("命令面板可搜索", qa("#palette .palette-item").length > 0);
  doc.body.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  ok("Esc 关闭命令面板", !q("#palette").classList.contains("show"));

  // 9) 深链：quota?tab=cost
  window.location.hash = "#/v4/quota?tab=cost";
  window.dispatchEvent(new window.HashChangeEvent("hashchange"));
  ok("深链落到额度页", textOf(q("#view .title")) === "额度");
  ok("深链切到成本 tab", Boolean(byText("#view .tab.on", "成本")), textOf(q("#view .tab.on")));

  // 10) 只读模式：写操作被拒绝
  click(q('[data-act="toggle-readonly"]'));
  click(byText("#view .btn", "编辑 Key 限额"));
  click(byText("#drawer .btn", "保存限额"));
  ok("只读模式写操作被拒绝", toastText().includes("只读预览中"), toastText());
  click(q('[data-act="toggle-readonly"]'));
  click(q('#drawer [data-act="close-layer"]'));

  // 11) 无运行时错误
  ok("无页面脚本错误", errors.length === 0, errors.join(" | "));

  const passed = checks - failures.length;
  console.log(`[proto] 检查 ${checks} 条，通过 ${passed}，失败 ${failures.length}`);
  if (failures.length) {
    console.error("");
    for (const failure of failures) console.error("✗ " + failure);
    process.exit(1);
  }
}

try {
  main();
} catch (error) {
  console.error("[proto] 校验异常：" + (error && error.stack ? error.stack : error));
  process.exit(1);
}
