#!/usr/bin/env node
/**
 * 门禁：平台 manifest / 插件清单的自洽性（E1 / A3 / A4 / E2 / E4 / G）。
 *
 * ## 为什么需要它
 *
 * E1 把平台差异从硬编码表收敛到 `platforms/<id>/manifest.json`。这份声明被前后端共享，
 * 一旦手滑写错（作用域漂移、能力名拼错、compat 段缺字段、夹带凭据键名），旧的文本扫描
 * 门禁守不住，所以交给本脚本在 `npm run build` 阶段断言。
 *
 * ## 判据
 *
 * 1. 每份 `platforms/<id>/manifest.json` 可解析、必填字段齐全、枚举取值合法；
 * 2. 内置三平台 manifest 的作用域 / 能力与前端 `registry.ts` 描述符逐字对齐（对拍）；
 * 3. 既有 6 个核心作用域 id 冻结不变；外部三作用域与 `scope.ts` 一致；
 * 4. compat 段必须含 `versions` / `fingerprints` / `refreshWindow`；
 * 5. 红线：manifest / 插件清单原文对凭据键集 0 命中；
 * 6. `plugins/<id>/manifest.json`：分级枚举合法、外部默认 `enabled: false`、未信任。
 *
 * 用法：`node scripts/check-platforms.cjs`
 * 退出码：0 = 一致；1 = 有漂移（逐条打印差异）。
 */

const fs = require("node:fs");
const path = require("node:path");
const ts = require("typescript");

const ROOT = path.resolve(__dirname, "..");
const PLATFORMS_DIR = path.join(ROOT, "platforms");
const PLUGINS_DIR = path.join(ROOT, "plugins");

const problems = [];
const fail = (msg) => problems.push(msg);

/** 与 `crates/buddy-switch-core/src/modules/backup.rs::CREDENTIAL_KEYS` 同源。 */
const CREDENTIAL_KEYS = [
  "access_token",
  "refresh_token",
  "accessToken",
  "refreshToken",
  "$wbEncrypted",
  "jwt",
];

const KNOWN_CAPABILITIES = new Set([
  "checkin",
  "travel",
  "credits",
  "oauth",
  "gateway",
  "autoRotate",
  "sessionCopy",
]);

const RISK_LEVELS = new Set(["low", "medium", "high"]);
const PLUGIN_LEVELS = new Set(["official", "community", "experimental"]);

// ── v2 清单规则（§2.2 / §2.4 / §2.6）─────────────────────────────────────
const PLUGIN_KINDS = new Set([
  "platform",
  "export",
  "entry",
  "protocol",
  "middleware",
  "routing",
  "wiring",
  "script",
]);
const PLUGIN_RUNTIMES = new Set(["builtin", "declarative", "sidecar", "wasm"]);
/** kind × runtime 合法性矩阵（wasm 为预留枚举，任何 kind 一律拒绝）。 */
const RUNTIME_ALLOWED = {
  platform: ["builtin", "sidecar"],
  export: ["builtin", "sidecar"],
  entry: ["builtin", "declarative"],
  protocol: ["builtin"],
  middleware: ["builtin"],
  routing: ["builtin", "declarative"],
  wiring: ["builtin", "declarative"],
  script: ["sidecar"],
};
const ON_ERROR_VALUES = new Set(["keep", "reject"]);
const MIDDLEWARE_HOOKS = new Set(["on_request", "on_event", "on_response"]);
/** 内置影子插件 id（与 core `plugin_host::builtin` 同源；外部清单不得复用）。 */
const BUILTIN_SHADOW_IDS = new Set([
  "proto-openai-chat",
  "proto-anthropic-messages",
  "proto-openai-responses",
  "strategy-current",
  "strategy-pinned",
  "strategy-max-credits",
  "strategy-random",
  "strategy-sequential",
  "mw-model-map",
  "mw-privacy-mask",
  "mw-system-prompt",
  "mw-param-override",
  "mw-history-trim",
  "mw-codex-history",
  "mw-think-tags",
  "mw-empty-reply",
  "wiring-claude-code",
  "wiring-codex",
  "wiring-opencode",
  "wiring-dsh",
  "entry-unified",
  "entry-workbuddy",
  "entry-trae",
  "entry-qoder",
]);
/** 隐私类中间件强制 fail-closed（onError=reject）。 */
const PRIVACY_MIDDLEWARE = new Set(["mw-privacy-mask"]);

/** 冻结的 6 个核心作用域 id（不得增删改）。 */
const FROZEN_CORE_SCOPES = [
  "wb-cn",
  "wb-global",
  "trae-cn",
  "trae-global",
  "qoder-cn",
  "qoder-global",
];
const EXTERNAL_SCOPES = ["doubao-cn", "loomy-cn", "raccoon-cn"];

function readJson(p) {
  let raw;
  try {
    raw = fs.readFileSync(p, "utf8");
  } catch (e) {
    fail(`${path.relative(ROOT, p)}: 读取失败（${e.message}）`);
    return null;
  }
  try {
    return { raw, json: JSON.parse(raw) };
  } catch (e) {
    fail(`${path.relative(ROOT, p)}: JSON 解析失败（${e.message}）`);
    return null;
  }
}

/** 凭据红线：清单原文不得出现凭据键名字面量（0 命中）。 */
function assertNoCredentialKeys(fileLabel, raw) {
  for (const key of CREDENTIAL_KEYS) {
    if (raw.includes(key)) {
      fail(`${fileLabel}: 命中凭据键「${key}」—— 违反凭据红线（清单不得夹带凭据载体键名）`);
    }
  }
}

/** 转译加载 `registry.ts`（与 check-scope-registry.cjs 同一套最小 require）。 */
function loadRegistryModule() {
  const abs = path.join(ROOT, "src/lib/platforms/registry.ts");
  const source = fs.readFileSync(abs, "utf8").replace(/import\.meta\.env/g, "__SCOPE_ENV__");
  const js = ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
      esModuleInterop: true,
    },
  }).outputText;
  const mod = { exports: {} };
  const req = (spec) => {
    const aliased = spec.startsWith("@/") ? path.join(ROOT, "src", spec.slice(2)) : spec;
    const base = path.isAbsolute(aliased) ? aliased : path.resolve(path.dirname(abs), aliased);
    for (const cand of [base, `${base}.ts`, `${base}.tsx`, `${base}.json`, path.join(base, "index.ts")]) {
      if (fs.existsSync(cand)) {
        if (cand.endsWith(".json")) return JSON.parse(fs.readFileSync(cand, "utf8"));
        throw new Error(`registry.ts 依赖 ${spec} 需转译加载（check:platforms 未实现）`);
      }
    }
    return require(spec);
  };
  new Function("module", "exports", "require", "__SCOPE_ENV__", js)(mod, mod.exports, req, {});
  return mod.exports;
}

function validatePlatformManifest(id, entry) {
  const { raw, json } = entry;
  const label = `platforms/${id}/manifest.json`;

  assertNoCredentialKeys(label, raw);

  for (const required of ["id", "displayName", "scopes", "regions", "capabilities", "compat", "riskLevel", "level"]) {
    if (!(required in json)) {
      fail(`${label}: 缺必填字段 \`${required}\``);
    }
  }
  if (json.id !== id) fail(`${label}: id 与目录名不一致（${json.id}）`);

  if (!Array.isArray(json.scopes) || json.scopes.length === 0) {
    fail(`${label}: scopes 必须是非空数组`);
  }
  if (!Array.isArray(json.regions)) fail(`${label}: regions 必须是数组`);
  if (!Array.isArray(json.capabilities)) fail(`${label}: capabilities 必须是数组`);

  for (const cap of json.capabilities ?? []) {
    if (!KNOWN_CAPABILITIES.has(cap)) {
      fail(`${label}: 未知能力「${cap}」`);
    }
  }
  if (json.riskLevel && !RISK_LEVELS.has(json.riskLevel)) {
    fail(`${label}: riskLevel「${json.riskLevel}」不在 low/medium/high 内`);
  }
  if (json.level && !PLUGIN_LEVELS.has(json.level)) {
    fail(`${label}: level「${json.level}」不在 official/community/experimental 内`);
  }

  // compat 段（A3 / A4）。
  const compat = json.compat;
  if (!compat || typeof compat !== "object") {
    fail(`${label}: 缺 compat 段`);
    return;
  }
  for (const field of ["versions", "fingerprints", "refreshWindow"]) {
    if (!(field in compat)) fail(`${label}: compat 段缺 \`${field}\``);
  }
  if (!compat.versions || typeof compat.versions !== "object") {
    fail(`${label}: compat.versions 必须是对象`);
  }
  if (!Array.isArray(compat.fingerprints)) {
    fail(`${label}: compat.fingerprints 必须是数组`);
  }
  if (!compat.refreshWindow || typeof compat.refreshWindow !== "object") {
    fail(`${label}: compat.refreshWindow 必须是对象`);
  } else if (!["preset", "sliding"].includes(compat.refreshWindow.kind)) {
    fail(`${label}: compat.refreshWindow.kind「${compat.refreshWindow.kind}」非法`);
  }
}

// ── 1. 平台 manifest ──────────────────────────────────────────────────────

const platformDirs = fs
  .readdirSync(PLATFORMS_DIR, { withFileTypes: true })
  .filter((d) => d.isDirectory())
  .map((d) => d.name);

const manifests = {};
for (const id of platformDirs) {
  const manifestPath = path.join(PLATFORMS_DIR, id, "manifest.json");
  if (!fs.existsSync(manifestPath)) {
    fail(`platforms/${id}/ 缺 manifest.json`);
    continue;
  }
  const entry = readJson(manifestPath);
  if (!entry) continue;
  manifests[id] = entry.json;
  validatePlatformManifest(id, entry);
}

// ── 2. 与前端 registry.ts 对拍（内置 + 外部共 6 个描述符）──────────────────

const registry = loadRegistryModule();
const REGISTRY_PRODUCTS = ["workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon"];
for (const product of REGISTRY_PRODUCTS) {
  const manifest = manifests[product];
  if (!manifest) {
    fail(`registry.ts 声明了平台 ${product}，但 platforms/${product}/manifest.json 缺失`);
    continue;
  }
  const descriptor = registry.PLATFORM_DESCRIPTORS[product];
  if (!descriptor) {
    fail(`registry.ts 缺 ${product} 描述符`);
    continue;
  }
  const regionsMatch = JSON.stringify([...manifest.regions].sort()) === JSON.stringify([...descriptor.regions].sort());
  const capsMatch = JSON.stringify([...manifest.capabilities].sort()) === JSON.stringify([...descriptor.capabilities].sort());
  const slugMatch = manifest.slug === registry.PLATFORM_SLUG[product];
  if (!regionsMatch) {
    fail(`${product}: manifest regions ${JSON.stringify(manifest.regions)} 与 registry.ts ${JSON.stringify(descriptor.regions)} 漂移`);
  }
  if (!capsMatch) {
    fail(`${product}: manifest capabilities ${JSON.stringify(manifest.capabilities)} 与 registry.ts ${JSON.stringify(descriptor.capabilities)} 漂移`);
  }
  if (!slugMatch) {
    fail(`${product}: manifest slug ${JSON.stringify(manifest.slug)} 与 registry.ts ${JSON.stringify(registry.PLATFORM_SLUG[product])} 漂移`);
  }
}

// registry 平台集合必须与 manifest 目录一一对应（不多不少）。
const registryProducts = Object.keys(registry.PLATFORM_DESCRIPTORS).sort();
const manifestProducts = Object.keys(manifests).sort();
if (JSON.stringify(registryProducts) !== JSON.stringify(manifestProducts)) {
  fail(`registry.ts 平台集合 ${JSON.stringify(registryProducts)} 与 manifest 目录 ${JSON.stringify(manifestProducts)} 不一致`);
}

// ── 3. 冻结作用域核对 ────────────────────────────────────────────────────

const builtinScopes = ["workbuddy", "trae", "qoder"].flatMap((id) => manifests[id]?.scopes ?? []);
if (JSON.stringify(builtinScopes) !== JSON.stringify(FROZEN_CORE_SCOPES)) {
  fail(`核心作用域被改动：${JSON.stringify(builtinScopes)} ≠ 冻结集合 ${JSON.stringify(FROZEN_CORE_SCOPES)}`);
}
const externalScopes = ["doubao", "loomy", "raccoon"].flatMap((id) => manifests[id]?.scopes ?? []);
if (JSON.stringify(externalScopes) !== JSON.stringify(EXTERNAL_SCOPES)) {
  fail(`外部作用域漂移：${JSON.stringify(externalScopes)} ≠ ${JSON.stringify(EXTERNAL_SCOPES)}`);
}

// ── 4. 插件清单（plugins/ 目录，E4 / G）───────────────────────────────────

if (fs.existsSync(PLUGINS_DIR)) {
  const pluginDirs = fs.readdirSync(PLUGINS_DIR, { withFileTypes: true }).filter((d) => d.isDirectory());
  for (const dir of pluginDirs) {
    const manifestPath = path.join(PLUGINS_DIR, dir.name, "manifest.json");
    if (!fs.existsSync(manifestPath)) {
      fail(`plugins/${dir.name}/ 缺 manifest.json`);
      continue;
    }
    const entry = readJson(manifestPath);
    if (!entry) continue;
    const json = entry.json;
    const label = `plugins/${dir.name}/manifest.json`;
    assertNoCredentialKeys(label, entry.raw);

    for (const required of ["id", "name", "kind", "level", "permissions", "trust"]) {
      if (!(required in json)) fail(`${label}: 缺必填字段 \`${required}\``);
    }
    if (json.id !== dir.name) fail(`${label}: id 与目录名不一致（${json.id}）`);
    if (!PLUGIN_LEVELS.has(json.level)) fail(`${label}: level「${json.level}」非法`);
    // 默认保守：外部 / 实验插件默认不启用。
    if (json.enabled !== false) {
      fail(`${label}: 新插件默认必须 enabled=false（默认保守；需用户显式启用）`);
    }
    if (json.trust && json.trust.trusted !== false) {
      fail(`${label}: 清单出厂默认 trust.trusted=false；显式信任属运行期决策，不写死在清单里`);
    }

    // ── v2：kind / runtime / kind×runtime 合法性 ──────────────────────
    if (!PLUGIN_KINDS.has(json.kind)) {
      fail(`${label}: kind「${json.kind}」不在 ${[...PLUGIN_KINDS].join("/")} 内`);
    }
    const runtime = json.runtime ?? "builtin";
    if (!PLUGIN_RUNTIMES.has(runtime)) {
      fail(`${label}: runtime「${runtime}」不在 builtin/declarative/sidecar/wasm 内`);
    }
    if (runtime === "wasm") {
      fail(`${label}: runtime=wasm 为预留枚举，加载器一律拒绝（未评估，不排期）`);
    }
    const allowed = RUNTIME_ALLOWED[json.kind] ?? [];
    if (PLUGIN_KINDS.has(json.kind) && !allowed.includes(runtime)) {
      fail(`${label}: kind「${json.kind}」× runtime「${runtime}」组合非法（允许：${allowed.join("/")}）`);
    }

    // ── v2：权限字段（旧四项 + 新三项 + network 数组）──────────────────
    const perms = json.permissions ?? {};
    for (const key of ["readConfig", "writeConfig", "switchAccount", "checkin"]) {
      if (typeof perms[key] !== "boolean") fail(`${label}: permissions.${key} 必须是布尔值`);
    }
    for (const key of ["gatewayBody", "gatewayStream", "settings"]) {
      if (key in perms && typeof perms[key] !== "boolean") {
        fail(`${label}: permissions.${key} 必须是布尔值`);
      }
    }
    if ("network" in perms && !Array.isArray(perms.network)) {
      fail(`${label}: permissions.network 必须是端点 id 数组`);
    }

    // ── v2：中间件必填项 + 隐私 fail-closed ────────────────────────────
    if (json.kind === "middleware") {
      if (!Number.isInteger(json.order)) fail(`${label}: 中间件必填整数 order`);
      if (!Array.isArray(json.hooks) || json.hooks.length === 0) {
        fail(`${label}: 中间件必填非空 hooks 数组（on_request/on_event/on_response）`);
      } else {
        for (const hook of json.hooks) {
          if (!MIDDLEWARE_HOOKS.has(hook)) {
            fail(`${label}: 中间件钩子「${hook}」非法（${[...MIDDLEWARE_HOOKS].join("/")}）`);
          }
        }
      }
      if (!ON_ERROR_VALUES.has(json.onError)) {
        fail(`${label}: 中间件必填 onError（keep/reject）`);
      }
      if (!Number.isInteger(json.timeoutMs) || json.timeoutMs < 1 || json.timeoutMs > 2000) {
        fail(`${label}: 中间件必填 timeoutMs（1–2000 毫秒）`);
      }
      if (PRIVACY_MIDDLEWARE.has(json.id) && json.onError !== "reject") {
        fail(`${label}: 隐私中间件 ${json.id} 必须 onError=reject（fail-closed，异常不得按原文发出）`);
      }
    }

    // ── v2：风险标签 / 内置 id 冲突 ────────────────────────────────────
    if ("risk" in json && !RISK_LEVELS.has(json.risk)) {
      fail(`${label}: risk「${json.risk}」不在 low/medium/high 内`);
    }
    if (BUILTIN_SHADOW_IDS.has(json.id)) {
      fail(`${label}: id「${json.id}」与内置影子插件冲突；内置优先，外部清单不得复用内置 id`);
    }
  }
}

// ── 5. schema.json / manifest.v2.schema.json 自身可解析 ──────────────────

const schemaEntry = readJson(path.join(PLATFORMS_DIR, "schema.json"));
if (schemaEntry && schemaEntry.json.type !== "object") {
  fail("platforms/schema.json: 根类型必须是 object");
}
const v2SchemaEntry = readJson(path.join(PLATFORMS_DIR, "manifest.v2.schema.json"));
if (!v2SchemaEntry) {
  fail("platforms/manifest.v2.schema.json: 缺失或无法解析");
} else if (v2SchemaEntry.json.type !== "object") {
  fail("platforms/manifest.v2.schema.json: 根类型必须是 object");
}

// ── 5.1 内置影子 id 双侧镜像一致性（Rust builtin.rs ↔ 本门禁）─────────────
// 内置 id 目前在 Rust 与 JS 双写；这里交叉校验两侧集合一致，漂移即门禁失败。
const BUILTIN_RS = path.join(
  ROOT,
  "crates/buddy-switch-core/src/modules/plugin_host/builtin.rs",
);
if (!fs.existsSync(BUILTIN_RS)) {
  fail("crates/buddy-switch-core/src/modules/plugin_host/builtin.rs 缺失，无法核对内置影子 id 镜像");
} else {
  const rsRaw = fs.readFileSync(BUILTIN_RS, "utf8");
  const block = rsRaw.match(/pub const BUILTIN_SHADOW_IDS[^=]*=\s*&\[(.*?)\]/s);
  const rsIds = block
    ? [...block[1].matchAll(/"([a-z0-9-]+)"/g)].map((m) => m[1])
    : [];
  const rsSet = new Set(rsIds);
  const missingInRs = [...BUILTIN_SHADOW_IDS].filter((id) => !rsSet.has(id));
  const extraInRs = rsIds.filter((id) => !BUILTIN_SHADOW_IDS.has(id));
  if (missingInRs.length) {
    fail(`builtin.rs 缺少门禁侧内置 id：${missingInRs.join(", ")}`);
  }
  if (extraInRs.length) {
    fail(`builtin.rs 多出门禁侧未登记的内置 id：${extraInRs.join(", ")}`);
  }
  if (rsIds.length !== BUILTIN_SHADOW_IDS.size) {
    fail(`内置影子 id 数量不一致：门禁 ${BUILTIN_SHADOW_IDS.size} ≠ Rust ${rsIds.length}`);
  }
}

// ── 汇总 ──────────────────────────────────────────────────────────────────

if (problems.length > 0) {
  console.error(`✗ check:manifests（check:platforms）发现 ${problems.length} 条漂移：`);
  for (const p of problems) console.error(`  - ${p}`);
  process.exit(1);
}
console.log(`✓ check:manifests 通过：${Object.keys(manifests).length} 份平台 manifest，插件清单 v1/v2 解析、kind×runtime、中间件必填项、权限字段、内置 id 冲突与凭据红线核对一致。`);
