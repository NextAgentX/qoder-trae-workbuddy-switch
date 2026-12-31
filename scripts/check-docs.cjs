#!/usr/bin/env node
"use strict";

// 文档索引与状态行门禁（P5）。
//
// 检查两件事（只覆盖 docs/README.md 实际索引到的文档，避免对历史/一次性文档误伤）：
// 1. README 里的相对 `.md` 链接必须存在；
// 2. `docs/specs/` 下被索引的文档，开头 60 行内必须有「状态」字样。
//    例外：`specs/DECISIONS.md` 是决策日志，本身没有状态行。
//
// 用法：node scripts/check-docs.cjs

const fs = require("node:fs");
const path = require("node:path");

const ROOT = path.resolve(__dirname, "..");
const DOCS = path.join(ROOT, "docs");
const README = path.join(DOCS, "README.md");

/** 不需要状态行的索引文档（决策日志 / 冻结清单）。 */
const STATUS_EXEMPT = new Set(["specs/DECISIONS.md", "specs/VOCABULARY.md"]);

function main() {
  if (!fs.existsSync(README)) {
    console.error("[docs] 找不到 docs/README.md");
    process.exit(1);
  }

  const text = fs.readFileSync(README, "utf8");
  const links = [...text.matchAll(/\]\(([^)]+\.md)\)/g)]
    .map((match) => match[1])
    .filter((link) => !/^[a-z]+:/i.test(link));

  const unique = [...new Set(links.map((link) => link.replace(/^\.\//, "")))];
  const missing = [];
  const missingStatus = [];

  for (const rel of unique) {
    const full = path.join(DOCS, rel);
    if (!fs.existsSync(full)) {
      missing.push(rel);
      continue;
    }
    if (rel.startsWith("specs/") && !STATUS_EXEMPT.has(rel)) {
      const head = fs.readFileSync(full, "utf8").split("\n").slice(0, 60).join("\n");
      if (!head.includes("状态")) missingStatus.push(rel);
    }
  }

  console.log(
    `[docs] README 相对链接 ${unique.length} 条；specs 状态行检查 ${unique.filter((rel) => rel.startsWith("specs/") && !STATUS_EXEMPT.has(rel)).length} 篇`,
  );

  if (missing.length === 0 && missingStatus.length === 0) return;

  if (missing.length > 0) {
    console.error("");
    console.error("✗ README 指向了不存在的文件：");
    for (const rel of missing) console.error(`  - ${rel}`);
  }
  if (missingStatus.length > 0) {
    console.error("");
    console.error("✗ 以下 docs/specs 文档开头 60 行内没有「状态」：");
    for (const rel of missingStatus) console.error(`  - ${rel}`);
  }
  console.error("");
  console.error("修复方式：补文件 / 修正链接 / 在文档首段加 `> 状态：…`；确属决策日志的加入 STATUS_EXEMPT。");
  process.exit(1);
}

main();
