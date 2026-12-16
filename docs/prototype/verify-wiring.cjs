#!/usr/bin/env node
/* 原型验收：方向 D · Agent 客户端接入向导（claude-code / codex / opencode / dsh）
 *
 * 验的是**行为**，不是文案自述：直接用 jsdom 打开 `agent-wiring-wizard.html`，断言
 *   ① 首批 4 个冻结目标 id 各一行；
 *   ② 三步向导（选择客户端 / 核对端点·Key·模型 / 测通与状态）在位；
 *   ③ 每行四个动作（预检 / 一键接入 / 还原 / 测通）齐全；
 *   ④ 测通四类错误 + 成功结论的分类标签齐全；
 *   ⑤ 行为：点「一键接入」状态变 wired，点「还原」回到 not-wired；步骤可切换。
 *
 * 依赖 jsdom（与其余 verify-*.cjs 同一套隔离工作区）。
 * 退出码：0 全过 / 1 有 FAIL。
 */
const path = require("node:path");
const fs = require("node:fs");
const { JSDOM } = require("jsdom");

const BASE = __dirname;
const results = [];

function check(name, fn) {
  try {
    const detail = fn();
    results.push({ ok: true, name });
    console.log(`  ok   ${name}${detail ? "  → " + detail : ""}`);
  } catch (error) {
    results.push({ ok: false, name, error: error.message });
    console.log(` FAIL  ${name}  → ${error.message}`);
  }
}

function expect(cond, message) {
  if (!cond) throw new Error(message);
}

const FROZEN_IDS = ["claude-code", "codex", "opencode", "dsh"];
const PROBE_CLASSES = ["ok", "auth_failed", "quota_exceeded", "model_not_found", "unreachable"];

async function boot() {
  const html = fs.readFileSync(path.join(BASE, "agent-wiring-wizard.html"), "utf8");
  const dom = new JSDOM(html, {
    runScripts: "dangerously",
    url: "https://proto.local/agent-wiring-wizard.html",
    pretendToBeVisual: true,
  });
  await new Promise((resolve) => setTimeout(resolve, 60));
  return dom;
}

(async () => {
  console.log("\n方向 D · 客户端接入向导 · 原型验收\n");
  const dom = await boot();
  const doc = dom.window.document;

  check("首批 4 个冻结目标 id 各占一行", () => {
    const rows = FROZEN_IDS.map((id) => doc.querySelector(`[data-target="${id}"]`));
    rows.forEach((row, index) => {
      expect(row, `缺少目标行 ${FROZEN_IDS[index]}`);
    });
    expect(doc.querySelectorAll("[data-role='rows'] .row[data-target]").length === 4, "目标行应为 4 行");
    return `${rows.length} rows`;
  });

  check("三步向导步骤齐全", () => {
    const steps = doc.querySelectorAll("[data-act='step']");
    expect(steps.length === 3, `应有 3 个步骤，实际 ${steps.length}`);
    const labels = [...steps].map((s) => s.textContent.trim());
    expect(labels.some((label) => label.includes("选择")), "缺「选择客户端」步");
    expect(labels.some((label) => label.includes("核对")), "缺「核对端点 / Key / 模型」步");
    expect(labels.some((label) => label.includes("测通")), "缺「测通与状态」步");
  });

  check("每行四个动作：预检 / 一键接入 / 还原 / 测通", () => {
    FROZEN_IDS.forEach((id) => {
      ["plan", "apply", "restore", "test"].forEach((act) => {
        const btn = doc.querySelector(`[data-target="${id}"][data-act="${act}"]`);
        expect(btn, `${id} 缺动作 ${act}`);
      });
    });
  });

  check("测通四类错误 + 成功结论分类标签齐全", () => {
    PROBE_CLASSES.forEach((cls) => {
      const el = doc.querySelector(`[data-class="${cls}"]`);
      expect(el, `缺测通分类 ${cls}`);
    });
  });

  check("行为：一键接入 → wired；还原 → not-wired", () => {
    const target = "codex";
    const applyBtn = doc.querySelector(`[data-target="${target}"][data-act="apply"]`);
    const restoreBtn = doc.querySelector(`[data-target="${target}"][data-act="restore"]`);
    applyBtn.click();
    const afterApply = doc.querySelector(`[data-target="${target}"] [data-role='status']`);
    expect(afterApply.textContent.trim() === "wired", "接入后状态应为 wired");
    restoreBtn.click();
    const afterRestore = doc.querySelector(`[data-target="${target}"] [data-role='status']`);
    expect(afterRestore.textContent.trim() === "not-wired", "还原后状态应为 not-wired");
  });

  check("行为：步骤可切换激活态", () => {
    const steps = [...doc.querySelectorAll("[data-act='step']")];
    steps[2].click();
    expect(steps[2].classList.contains("active"), "点第三步后应激活");
    expect(!steps[0].classList.contains("active"), "第一步应取消激活");
  });

  const failed = results.filter((r) => !r.ok);
  console.log(`\n${results.length - failed.length} passed / ${failed.length} failed`);
  process.exit(failed.length ? 1 : 0);
})().catch((error) => {
  console.error(error);
  process.exit(1);
});
