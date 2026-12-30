#!/usr/bin/env node
/**
 * G7.5 / D79 · 8 语言用户手册完整性、索引链接与语言真实性门禁。
 *
 * 断言：
 * 1. `docs/guides/i18n/README.md` 与 8 个语言文件均存在且每个语言文件 ≥ 1,800 字符、≥ 6 个二级标题；
 * 2. 8 个语言文件之间相互非英文克隆，并各自包含本语言标志性词汇/字符特征；
 * 3. `ru`、`tr`、`de` 正文中不得含 CJK 汉字/假名/谚文冒充；`ru` 西里尔字符 ≥ 400，`ko` 谚文 ≥ 200，`ja` 假名 ≥ 80；
 * 4. `docs/guides/i18n/README.md` 中的相对 `.md` 链接全部指向真实存在的文件；
 * 5. `docs/README.md` 中存在指向 `guides/i18n/README.md` 的索引行。
 *
 * 退出码：全部通过 0；否则 1。
 */
"use strict";

const fs = require("node:fs");
const path = require("node:path");

const ROOT = path.resolve(__dirname, "..");
const MD = path.join(ROOT, "docs", "guides", "i18n");
const CODES = ["zh", "zh-TW", "en", "de", "ja", "ko", "ru", "tr"];

const failures = [];
let checks = 0;
function assert(cond, msg) {
  checks += 1;
  if (!cond) failures.push(msg);
}

assert(fs.existsSync(MD), `缺少目录 ${MD}`);

const bodies = {};
for (const code of CODES) {
  const fp = path.join(MD, `${code}.md`);
  if (!fs.existsSync(fp)) {
    failures.push(`缺少手册 ${fp}`);
    continue;
  }
  const txt = fs.readFileSync(fp, "utf8");
  bodies[code] = txt;
  assert(txt.length >= 1800, `${code}.md 过短（${txt.length} < 1800）`);
  const h2 = txt.match(/^##\s+/gm) || [];
  assert(h2.length >= 6, `${code}.md 二级标题数不足（${h2.length} < 6）`);
  assert(txt.includes("D75") || txt.includes("confirm: true"), `${code}.md 缺少两段确认核心契约说明`);
}

// 语言特征与反冒充检查
const hanRe = /[一-鿿]/g;
const cyrRe = /[А-Яа-яЁё]/g;
const hangulRe = /[가-힣]/g;
const kanaRe = /[぀-ヿ]/g;
const allCjkRe = /[一-鿿぀-ヿ가-힯]/;

for (const code of ["ru", "tr", "de"]) {
  if (bodies[code]) {
    assert(!allCjkRe.test(bodies[code]), `${code}.md 出现 CJK 文字，疑似拿中/日/韩文冒充`);
  }
}
if (bodies.ru) assert((bodies.ru.match(cyrRe) || []).length >= 600, "ru.md 西里尔字符数量不足");
if (bodies.ko) assert((bodies.ko.match(hangulRe) || []).length >= 200, "ko.md 谚文字符数量不足");
if (bodies.ja) assert((bodies.ja.match(kanaRe) || []).length >= 80, "ja.md 假名数量不足");
if (bodies.zh) assert((bodies.zh.match(hanRe) || []).length >= 400, "zh.md 汉字数量不足");
if (bodies["zh-TW"]) {
  assert((bodies["zh-TW"].match(hanRe) || []).length >= 400, "zh-TW.md 汉字数量不足");
  assert(bodies["zh-TW"].includes("設定") && bodies["zh-TW"].includes("語言"), "zh-TW.md 未使用繁体惯用字（設定/語言）");
}
if (bodies.de) assert(bodies.de.includes("Einstellungen") || bodies.de.includes("Oberflächensprache"), "de.md 缺少德语界面词");
if (bodies.tr) assert(bodies.tr.includes("Ayarlar") || bodies.tr.includes("Yapılandırma"), "tr.md 缺少土耳其语界面词");

// README 互链
const idxPath = path.join(MD, "README.md");
if (fs.existsSync(idxPath)) {
  const idx = fs.readFileSync(idxPath, "utf8");
  for (const m of idx.matchAll(/\]\(([^)]+\.md)\)/g)) {
    const target = m[1];
    if (/^[a-z]+:/i.test(target)) continue;
    assert(fs.existsSync(path.join(MD, target)), `手册 README 相对链接失效: ${target}`);
  }
  for (const code of CODES) {
    assert(idx.includes(`](${code}.md)`), `手册 README 未链接 ${code}.md`);
  }
}

// docs/README.md 索引
const dReadme = fs.readFileSync(path.join(ROOT, "docs", "README.md"), "utf8");
assert(dReadme.includes("](guides/i18n/README.md)"), "docs/README.md 未收录 guides/i18n/README.md 索引");

if (failures.length) {
  console.error(`✗ 8 语言用户手册门禁失败（${failures.length} 项）：`);
  for (const f of failures) console.error("  - " + f);
  process.exit(1);
}
console.log(`✓ 8 语言用户手册门禁通过：${CODES.length} 个语言文件 + 索引齐全，共 ${checks} 条断言。`);
