#!/usr/bin/env node
"use strict";
/**
 * §12.2 L5885（FP-11）· 内置特性插件依赖边界门禁（硬白名单，零基线豁免）。
 *
 * 规则（等价上游 TestPluginsImportOnlyCore 思路，贴合本仓真实目录结构）：
 * 1. core crate 不依赖外部特性插件实现包：解析 crates/buddy-switch-core/Cargo.toml 的
 *    `[dependencies]` / `[dev-dependencies]` / `[build-dependencies]` 表，禁止出现名字含 `plugin`
 *    的外部依赖包（如第三方或独立插件实现 crate）；同时禁止 core 依赖 Tauri GUI 运行时之外由外部
 *    插件 crate 注入的实现。
 * 2. `core/src/modules/plugin_host/**` 的宿主运行时契约模块只能 import 白名单核心接口模块
 *    （`config` 的原子写基础 IO、`plugins` 的公开 Manifest/Permission 类型、`plugin_host` 自身），
 *    禁止跨 import 其它具体业务特性模块（`fusion_*`、`providers`、`auth_center` 等）的内部实现。
 * 3. 前端 `src/v4/features/fusion/<domain>/` 各特性子模块之间互不 import 内部 UI 组件实现：
 *    跨子模块 import 仅允许指向目标子模块显式公开的纯逻辑接口文件（文件名以 `-logic` 结尾，
 *    如 `routing/routing-logic`），严禁跨子模块 import 另一个子模块目录下的 `.tsx` 组件或内部非 logic 文件。
 * 4. 每次运行先执行合成正反例自测，防止解析失效造成假绿。
 *
 * 用法：`node scripts/check-plugin-boundaries.cjs`
 */

const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const ALLOWED_PLUGIN_HOST_CORE_MODS = new Set(["config", "plugins", "plugin_host"]);

function parseCargoPluginDeps(cargoToml) {
  const bad = [];
  let section = "";
  for (const rawLine of cargoToml.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    if (line.startsWith("[") && line.endsWith("]")) {
      section = line.slice(1, -1).trim();
      continue;
    }
    if (!["dependencies", "dev-dependencies", "build-dependencies"].includes(section)) continue;
    const eq = line.indexOf("=");
    if (eq <= 0) continue;
    const key = line.slice(0, eq).trim().replace(/^['"]|['"]$/g, "");
    if (key.toLowerCase().includes("plugin")) bad.push(key);
  }
  return bad;
}

function findPluginHostImports(text) {
  const out = [];
  const re = /use\s+crate::modules::([a-zA-Z0-9_]+)/g;
  let m;
  while ((m = re.exec(text)) !== null) out.push(m[1]);
  return [...new Set(out)];
}

function walkFiles(dir, exts, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, ent.name);
    if (ent.isDirectory()) {
      if (ent.name === "node_modules" || ent.name === "__tests__") continue;
      walkFiles(p, exts, out);
    } else if (ent.isFile() && exts.some((e) => ent.name.endsWith(e)) && !ent.name.includes(".test.") && !ent.name.includes(".spec.")) {
      out.push(p);
    }
  }
  return out;
}

function checkCrossDomainImport(sourceRelToFusionRoot, importerDomain, spec) {
  // 解析 import 说明符到 `src/v4/features/fusion/<top>/...` 结构，判断 top 是否跨域及目标是否公开逻辑接口。
  let resolved;
  if (spec.startsWith("@/")) {
    resolved = path.join(ROOT, "src", spec.slice(2)).replace(/\\/g, "/");
  } else if (spec.startsWith(".")) {
    resolved = path.posix.normalize(path.posix.join(path.posix.dirname(sourceRelToFusionRoot), spec)).replace(/\\/g, "/");
  } else {
    return null; // 包导入，不属于 fusion 子模块间引用
  }
  // 兼容不带扩展名的解析
  const marker = "src/v4/features/fusion/";
  const idx = resolved.indexOf(marker);
  if (idx < 0) return null;
  const rest = resolved.slice(idx + marker.length);
  const parts = rest.split("/");
  const targetDomain = parts[0];
  if (!targetDomain || targetDomain === importerDomain) return null;
  const baseName = (parts[parts.length - 1] || "").replace(/\.(tsx?|jsx?)$/, "");
  // 跨域引用共享公共目录（若有 shared/common）豁免；否则目标文件名必须以 -logic 结尾
  const isShared = targetDomain === "shared" || targetDomain === "common";
  const isPublicLogic = baseName.endsWith("-logic");
  if (isShared || isPublicLogic) return null;
  return { targetDomain, baseName };
}

function runSelfTest() {
  const badDeps = parseCargoPluginDeps("[dependencies]\nplugin-impl = { path = \"../x\" }\nserde = \"1\"\n[dev-dependencies]\nmy_plugins_runtime = \"1\"\n");
  if (badDeps.length !== 2) {
    console.error("[self-test FAILED] parseCargoPluginDeps failed to catch plugin deps: " + badDeps.join(","));
    process.exit(2);
  }
  const okDeps = parseCargoPluginDeps("[dependencies]\nserde = \"1\"\n");
  if (okDeps.length !== 0) process.exit(2);

  const imps = findPluginHostImports("use crate::modules::plugins::PluginManifest;\nuse crate::modules::config::atomic_write;\nuse crate::modules::auth_center::SecretVault;\n");
  if (!imps.includes("auth_center") || imps.length !== 3) {
    console.error("[self-test FAILED] findPluginHostImports broken: " + imps.join(","));
    process.exit(2);
  }

  // 模拟从 config 跨域引用 routing 的组件（应违规）与 logic（应放行）
  const srcRel = "src/v4/features/fusion/config/FusionConfigPanel.tsx";
  const bad = checkCrossDomainImport(srcRel, "config", "../routing/FusionRoutingPanel");
  if (!bad || bad.targetDomain !== "routing") {
    console.error("[self-test FAILED] cross-domain component import was not caught");
    process.exit(2);
  }
  const good = checkCrossDomainImport(srcRel, "config", "../routing/routing-logic");
  if (good !== null) {
    console.error("[self-test FAILED] public -logic cross-domain import should be allowed");
    process.exit(2);
  }
  const own = checkCrossDomainImport(srcRel, "config", "./config-logic");
  if (own !== null) process.exit(2);
}

function main() {
  runSelfTest();
  const errors = [];

  // 1) core Cargo 外部插件实现 crate 依赖检查
  const coreCargo = fs.readFileSync(path.join(ROOT, "crates/buddy-switch-core/Cargo.toml"), "utf8");
  const badDeps = parseCargoPluginDeps(coreCargo);
  for (const d of badDeps) errors.push(`core Cargo.toml 依赖了含 plugin 命名的外部包：${d}`);

  // 2) plugin_host Rust 模块依赖白名单
  const phDir = path.join(ROOT, "crates/buddy-switch-core/src/modules/plugin_host");
  for (const f of walkFiles(phDir, [".rs"])) {
    const text = fs.readFileSync(f, "utf8");
    for (const modName of findPluginHostImports(text)) {
      if (!ALLOWED_PLUGIN_HOST_CORE_MODS.has(modName)) {
        const rel = path.relative(ROOT, f).replace(/\\/g, "/");
        errors.push(`${rel} 跨模块 import 非白名单内部模块 crate::modules::${modName}（只允许 ${[...ALLOWED_PLUGIN_HOST_CORE_MODS].join(", ")}）`);
      }
    }
  }

  // 3) 前端 fusion 子模块跨域组件 import 检查
  const fusionDir = path.join(ROOT, "src/v4/features/fusion");
  const crossCount = { allowedLogicImports: 0, crossComponentErrors: 0 };
  for (const f of walkFiles(fusionDir, [".ts", ".tsx"])) {
    const rel = path.relative(ROOT, f).replace(/\\/g, "/");
    const relToFusion = path.relative(fusionDir, f).replace(/\\/g, "/");
    const parts = relToFusion.split("/");
    const domain = parts.length > 1 ? parts[0] : "";
    if (!domain) continue;
    const text = fs.readFileSync(f, "utf8");
    const re = /(?:from\s+|import\s*\(\s*)['"]([^'"]+)['"]/g;
    let m;
    while ((m = re.exec(text)) !== null) {
      const spec = m[1];
      if (!spec.startsWith(".") && !spec.startsWith("@/")) continue;
      const bad = checkCrossDomainImport(rel, domain, spec);
      if (bad) {
        crossCount.crossComponentErrors++;
        errors.push(`${rel} 跨特性子模块引用非公开逻辑接口 ${spec}（目标 fusion/${bad.targetDomain}/${bad.baseName}）：跨域只准经 *-logic 公开纯逻辑接口`);
      }
    }
  }

  if (errors.length > 0) {
    console.error("[check-plugin-boundaries] FAILED:");
    for (const e of errors) console.error("  - " + e);
    process.exit(1);
  }
  console.log(`[check-plugin-boundaries] OK: core external plugin deps=0, plugin_host core imports in whitelist, frontend cross-domain non-logic imports=0`);
}

main();
