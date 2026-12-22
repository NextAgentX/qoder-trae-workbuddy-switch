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
// A3-12：平台 manifest 正式 JSON Schema 违规与手写断言同级，一律 fail（不再降级 warning）。

/** 与 `crates/buddy-switch-core/src/modules/plugin_host/audit.rs::CREDENTIAL_KEYS` 同源。 */
const CREDENTIAL_KEYS = [
  "access_token",
  "refresh_token",
  "accessToken",
  "refreshToken",
  "$wbEncrypted",
  "jwt",
  "password",
  "apiKey",
  "api_key",
  "secret",
  "token",
  "cookie",
  "authorization",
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
const PLUGIN_RUNTIMES = new Set(["builtin", "declarative", "sidecar"]);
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
/** kind → 允许声明的钩子矩阵（与 Rust `validate::hooks_for_kind` 双侧对齐）。 */
const KIND_HOOKS = {
  middleware: ["on_request", "on_event", "on_response"],
  routing: ["strategy.rank"],
  entry: ["entry.handle"],
  wiring: [
    "wiring.detect",
    "wiring.plan",
    "wiring.apply",
    "wiring.verify",
    "wiring.restore",
    "wiring.drift",
  ],
  protocol: [],
  platform: [],
  export: [],
  script: [],
};
/** 清单允许出现的全部键（v1 兼容键 + v2 键）；未列出的键一律视为未知字段。 */
const KNOWN_MANIFEST_KEYS = new Set([
  "id", "name", "kind", "level", "enabled", "permissions", "trust", "endpoints", "note",
  "schemaVersion", "runtime", "apiVersion", "version", "order", "hooks", "onError",
  "timeoutMs", "optionsSchema", "defaultOptions", "compat", "risk", "riskNote",
  "officialAlternative", "scopes", "capabilities",
]);
/** 宿主 API 版本（与 Rust `HOST_API_VERSION` 对齐）。 */
const HOST_API_VERSION = 1;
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
  "wb-cn",
  "wb-global",
  "trae-cn",
  "trae-global",
  "qoder-cn",
  "qoder-global",
  "minimax-code",
  "doubao-cn",
  "loomy-cn",
  "raccoon-cn",
]);
/** 隐私类中间件强制 fail-closed（onError=reject）。 */
const PRIVACY_MIDDLEWARE = new Set(["mw-privacy-mask"]);
/** 随仓 bundled 清单 id（编译期内嵌；与外部扫描区分，不参与内置 id 冲突拒绝）。 */
const BUNDLED_PLUGIN_IDS = new Set(["minimax-code"]);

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

/**
 * 凭据红线：清单原文不得出现凭据键名作为**独立标识符 / JSON 键**（0 命中）。
 *
 * A3-12：旧实现用 `raw.includes(key)` 子串匹配，会把 `tokenize` / `passwordless` /
 * `secretPath` 等描述性文本误判为凭据键。这里改用「前后均非标识符字符」的边界匹配
 * （等价词边界，但兼容 `$wbEncrypted` 这类 `$` 开头键与下划线）：
 *  - 命中：`"token": ...`、`"access_token"`、`apiKey: "x"`、字符串值里的独立 `token`；
 *  - 不命中：`tokenize`、`passwordless`、`secretPath`、`x_access_token`（相邻标识符字符）。
 * 合法 JSON 里凭据键要么是属性名、要么是字符串值中的独立词，边界匹配均可覆盖。
 */
function credentialKeyPattern(key) {
  const escaped = key.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`(?<![A-Za-z0-9_])${escaped}(?![A-Za-z0-9_])`);
}
function assertNoCredentialKeys(fileLabel, raw) {
  for (const key of CREDENTIAL_KEYS) {
    if (credentialKeyPattern(key).test(raw)) {
      fail(`${fileLabel}: 命中凭据键「${key}」—— 违反凭据红线（清单不得夹带凭据载体键名）`);
    }
  }
}

// ── 最小 JSON Schema 校验器（不引入新 npm 依赖；覆盖本仓 schema 用到的关键字）─────────

function jsType(value) {
  if (value === null) return "null";
  if (Array.isArray(value)) return "array";
  return typeof value;
}

/** 递归收集 schema 违反项；支持 type/enum/const/pattern/minLength/minimum/maximum/required/properties/additionalProperties/items/allOf/if-then-else。 */
function collectSchemaErrors(instance, schema, path, errors) {
  const typeNames = Array.isArray(schema.type) ? schema.type : schema.type ? [schema.type] : [];
  const actualType = jsType(instance);
  const typeOk = typeNames.includes(actualType) || (typeNames.includes("integer") && actualType === "number");
  if (typeNames.length && !typeOk) {
    errors.push(`${path}: 类型应为 ${typeNames.join("/")}（实际 ${actualType}）`);
    return;
  }
  if (schema.enum && !schema.enum.includes(instance)) {
    errors.push(`${path}: 取值「${JSON.stringify(instance)}」不在枚举内`);
  }
  if (schema.const !== undefined && instance !== schema.const) {
    errors.push(`${path}: 必须等于 ${JSON.stringify(schema.const)}`);
  }
  if (schema.pattern && typeof instance === "string" && !new RegExp(schema.pattern).test(instance)) {
    errors.push(`${path}: 「${instance}」不匹配 ${schema.pattern}`);
  }
  if (typeof instance === "string" && typeof schema.minLength === "number" && instance.length < schema.minLength) {
    errors.push(`${path}: 长度不得小于 ${schema.minLength}`);
  }
  if (typeof instance === "number") {
    if (typeof schema.minimum === "number" && instance < schema.minimum) errors.push(`${path}: 不得小于 ${schema.minimum}`);
    if (typeof schema.maximum === "number" && instance > schema.maximum) errors.push(`${path}: 不得大于 ${schema.maximum}`);
  }
  if (schema.required && typeof instance === "object" && !Array.isArray(instance)) {
    for (const key of schema.required) {
      if (!(key in instance)) errors.push(`${path}: 缺必填字段 \`${key}\``);
    }
  }
  if (schema.properties && typeof instance === "object" && !Array.isArray(instance)) {
    for (const key of Object.keys(instance)) {
      if (schema.additionalProperties === false && !(key in schema.properties)) {
        errors.push(`${path}: 未知字段 \`${key}\``);
      }
      if (key in schema.properties) {
        collectSchemaErrors(instance[key], schema.properties[key], `${path}.${key}`, errors);
      }
    }
  }
  if (schema.items && Array.isArray(instance)) {
    instance.forEach((item, i) => collectSchemaErrors(item, schema.items, `${path}[${i}]`, errors));
  }
  if (schema.allOf) {
    for (const sub of schema.allOf) collectSchemaErrors(instance, sub, path, errors);
  }
  if (schema.if) {
    const cond = matchesSchema(instance, schema.if);
    if (cond && schema.then) collectSchemaErrors(instance, schema.then, path, errors);
    if (!cond && schema.else) collectSchemaErrors(instance, schema.else, path, errors);
  }
}

/** 仅做布尔匹配（自检夹具用）。 */
function matchesSchema(instance, schema) {
  const errors = [];
  collectSchemaErrors(instance, schema, "$", errors);
  return errors.length === 0;
}

/** 清单跨字段约束校验（与 Rust `validate_manifest` / `LoadGate` 并行）；返回错误字符串数组。 */
function validatePluginManifest(json, label, schema) {
  const errors = [];
  if (schema) collectSchemaErrors(json, schema, label, errors);

  const schemaVersion = typeof json.schemaVersion === "number" ? json.schemaVersion : 1;
  if (![1, 2].includes(schemaVersion)) {
    errors.push(`${label}: schemaVersion=${schemaVersion} 非法（仅允许 1 / 2）`);
  }

  if (!json.id || typeof json.id !== "string" || !/^[a-z][a-z0-9-]*$/.test(json.id)) {
    errors.push(`${label}: id 非法（必填，符合 ^[a-z][a-z0-9-]*$）`);
  }
  if (!json.name || typeof json.name !== "string" || !json.name.trim()) {
    errors.push(`${label}: name 不能为空`);
  }
  for (const key of Object.keys(json)) {
    if (!KNOWN_MANIFEST_KEYS.has(key)) errors.push(`${label}: 未知清单字段「${key}」`);
  }

  if (!PLUGIN_KINDS.has(json.kind)) {
    errors.push(`${label}: kind「${json.kind}」不在 ${[...PLUGIN_KINDS].join("/")} 内`);
  }

  const runtime = json.runtime ?? "builtin";
  if (runtime === "wasm") {
    errors.push(`${label}: runtime=wasm 为预留枚举，加载器一律拒绝（未评估，不排期）`);
  } else if (!PLUGIN_RUNTIMES.has(runtime)) {
    errors.push(`${label}: runtime「${runtime}」不在 builtin/declarative/sidecar 内`);
  } else {
    const allowed = RUNTIME_ALLOWED[json.kind] ?? [];
    if (PLUGIN_KINDS.has(json.kind) && !allowed.includes(runtime)) {
      errors.push(`${label}: kind「${json.kind}」× runtime「${runtime}」组合非法（允许：${allowed.join("/")}）`);
    }
  }

  // v2 必填与 apiVersion 兼容（缺省回落仅 v1 允许）。
  if (schemaVersion === 2) {
    for (const required of ["runtime", "apiVersion", "version", "compat", "permissions"]) {
      if (!(required in json)) errors.push(`${label}: v2 清单缺必填字段 \`${required}\``);
    }
    if (json.apiVersion !== undefined && json.apiVersion !== HOST_API_VERSION) {
      errors.push(`${label}: apiVersion=${json.apiVersion} 与宿主 HOST_API_VERSION=${HOST_API_VERSION} 不兼容`);
    }
  }

  // kind × hooks 矩阵：未知或不属于该 kind 的钩子一律拒绝。
  if (Array.isArray(json.hooks)) {
    const allowedHooks = KIND_HOOKS[json.kind] ?? [];
    for (const hook of json.hooks) {
      if (!allowedHooks.includes(hook)) {
        errors.push(`${label}: kind「${json.kind}」不允许钩子「${hook}」`);
      }
    }
  }

  // 中间件必填 + 隐私 fail-closed。
  if (json.kind === "middleware") {
    if (!Number.isInteger(json.order)) errors.push(`${label}: 中间件必填整数 order`);
    if (!Array.isArray(json.hooks) || json.hooks.length === 0) {
      errors.push(`${label}: 中间件必填非空 hooks 数组`);
    }
    if (!ON_ERROR_VALUES.has(json.onError)) errors.push(`${label}: 中间件必填 onError（keep/reject）`);
    if (!Number.isInteger(json.timeoutMs) || json.timeoutMs < 1 || json.timeoutMs > 2000) {
      errors.push(`${label}: 中间件必填 timeoutMs（1–2000 毫秒）`);
    }
    if (PRIVACY_MIDDLEWARE.has(json.id) && json.onError !== "reject") {
      errors.push(`${label}: 隐私中间件 ${json.id} 必须 onError=reject（fail-closed）`);
    }
  }

  // 权限字段类型。
  const perms = json.permissions ?? {};
  for (const key of ["readConfig", "writeConfig", "switchAccount", "checkin"]) {
    // 缺省按 false 接受（与 Rust `serde(default)` 一致）；仅字段存在时校验布尔类型。
    if (key in perms && typeof perms[key] !== "boolean") errors.push(`${label}: permissions.${key} 必须是布尔值`);
  }
  for (const key of ["gatewayBody", "gatewayStream", "settings"]) {
    if (key in perms && typeof perms[key] !== "boolean") errors.push(`${label}: permissions.${key} 必须是布尔值`);
  }
  if ("network" in perms && !Array.isArray(perms.network)) {
    errors.push(`${label}: permissions.network 必须是端点 id 数组`);
  }

  if ("risk" in json && !RISK_LEVELS.has(json.risk)) {
    errors.push(`${label}: risk「${json.risk}」不在 low/medium/high 内`);
  }

  return errors;
}

/**
 * 转译加载 `registry.ts`（与 check-scope-registry.cjs 同一套最小 require）。
 * A3-12：本地相对依赖（.ts/.tsx/.json）递归转译加载，不再遇本地 .ts 直接抛错；
 * 第三方包走原生 require，react 等仅类型 / 桩依赖给最小空桩。
 */
const REGISTRY_STUBS = {
  react: {
    useCallback: (fn) => fn,
    useMemo: (fn) => fn(),
    useState: (init) => [typeof init === "function" ? init() : init, () => {}],
    useSyncExternalStore: (_subscribe, getSnapshot) => getSnapshot(),
  },
  "react-router-dom": { useSearchParams: () => [new URLSearchParams(), () => {}] },
};
function loadRegistryModule() {
  const abs = path.join(ROOT, "src/lib/platforms/registry.ts");
  const cache = new Map();
  function loadTsFile(file, seen) {
    const resolved = path.resolve(file);
    if (seen.has(resolved)) return seen.get(resolved);
    const source = fs.readFileSync(resolved, "utf8").replace(/import\.meta\.env/g, "__SCOPE_ENV__");
    const js = ts.transpileModule(source, {
      compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, esModuleInterop: true },
    }).outputText;
    const mod = { exports: {} };
    seen.set(resolved, mod.exports);
    const req = (spec) => {
      const aliased = spec.startsWith("@/") ? path.join(ROOT, "src", spec.slice(2)) : spec;
      if (!spec.startsWith(".") && !path.isAbsolute(aliased)) {
        if (Object.prototype.hasOwnProperty.call(REGISTRY_STUBS, spec)) return REGISTRY_STUBS[spec];
        return require(spec);
      }
      const base = path.isAbsolute(aliased) ? aliased : path.resolve(path.dirname(resolved), aliased);
      for (const cand of [base, `${base}.ts`, `${base}.tsx`, `${base}.js`, `${base}.json`, path.join(base, "index.ts")]) {
        if (fs.existsSync(cand)) {
          if (cand.endsWith(".json")) return JSON.parse(fs.readFileSync(cand, "utf8"));
          if (cand.endsWith(".ts") || cand.endsWith(".tsx")) return loadTsFile(cand, seen);
          return require(cand);
        }
      }
      throw new Error(`registry.ts 依赖 ${spec} 无法解析（check:platforms shim）`);
    };
    new Function("module", "exports", "require", "__SCOPE_ENV__", js)(mod, mod.exports, req, {});
    return mod.exports;
  }
  return loadTsFile(abs, cache);
}

function validatePlatformManifest(id, entry, platformSchema) {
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

  // A3-12：平台 manifest 除手写断言外，再走 platforms/schema.json 正式 JSON Schema；
  // schema 违规与手写断言同级 fail（现状 0 违规；若新增漂移直接红，由数据 owner 对齐）。
  if (platformSchema) {
    const schemaErrors = [];
    collectSchemaErrors(json, platformSchema, label, schemaErrors);
    for (const err of schemaErrors) fail(`${label}: [schema] ${err}`);
  }
}

// ── 自检：正例 / 负例夹具（`node scripts/check-platforms.cjs --selftest`）─────────

function runSelfTest() {
  const schemaEntry = readJson(path.join(PLATFORMS_DIR, "manifest.v2.schema.json"));
  const schema = schemaEntry ? schemaEntry.json : null;
  let failures = 0;

  function expectPass(label, json) {
    const errs = validatePluginManifest(json, label, schema);
    if (errs.length) {
      failures += 1;
      console.error(`✗ ${label} 应通过，却报错：${errs.join("; ")}`);
    }
  }
  function expectReject(label, json) {
    const errs = validatePluginManifest(json, label, schema);
    if (!errs.length) {
      failures += 1;
      console.error(`✗ ${label} 应被拒绝，却通过`);
    }
  }

  // 正例 1：随仓 v1 清单（含 legacy scopes / capabilities）。
  expectPass("v1 合法清单", {
    id: "minimax-code",
    name: "MiniMax Code（实验级占位）",
    kind: "platform",
    level: "experimental",
    enabled: false,
    permissions: { readConfig: false, writeConfig: false, switchAccount: false, checkin: false },
    trust: { trusted: false, sha256: null },
    endpoints: [],
    scopes: [],
    capabilities: [],
    compat: { versions: { min: null, max: null }, fingerprints: [], refreshWindow: { kind: "preset", minutes: 30 } },
  });

  // 正例 2：合法 v2 中间件。
  expectPass("v2 合法清单", {
    schemaVersion: 2,
    id: "mw-test",
    name: "测试中间件",
    kind: "middleware",
    runtime: "builtin",
    apiVersion: 1,
    version: "1.0.0",
    level: "official",
    permissions: { readConfig: false, writeConfig: false, switchAccount: false, checkin: false, gatewayBody: true },
    compat: { protocols: ["chat"] },
    order: 10,
    hooks: ["on_request"],
    onError: "keep",
    timeoutMs: 50,
    trust: { trusted: false },
  });

  // 正例 3：缺 trust 段、旧 4 权限布尔缺省按 false 接受（与 Rust `serde(default)` 一致）。
  expectPass("缺 trust / 权限缺省 false", {
    id: "legacy-minimal",
    name: "最小旧清单",
    kind: "platform",
    level: "community",
    enabled: false,
    permissions: {},
    endpoints: [],
  });

  // 负例：缺 v2 必填。
  expectReject("v2 缺 runtime/apiVersion/version/compat", {
    schemaVersion: 2,
    id: "mw-x",
    name: "X",
    kind: "middleware",
    permissions: { readConfig: false },
    trust: { trusted: false },
  });

  // 负例：schemaVersion 99。
  expectReject("schemaVersion 99", {
    schemaVersion: 99, id: "mw-x", name: "X", kind: "middleware",
    permissions: { readConfig: false }, trust: { trusted: false },
  });

  // 负例：空 / 非法 id。
  expectReject("空 id", { id: "", name: "X", kind: "platform", permissions: { readConfig: false }, trust: { trusted: false } });
  expectReject("非法 id（大写/下划线）", { id: "Bad_ID", name: "X", kind: "platform", permissions: { readConfig: false }, trust: { trusted: false } });
  expectReject("id 连字符开头", { id: "-mw", name: "X", kind: "platform", permissions: { readConfig: false }, trust: { trusted: false } });

  // 负例：未知字段。
  expectReject("未知字段", {
    id: "mw-x", name: "X", kind: "middleware", bogusField: 1,
    permissions: { readConfig: false }, trust: { trusted: false },
  });

  // 负例：apiVersion 不匹配。
  expectReject("apiVersion 不兼容", {
    schemaVersion: 2, id: "mw-x", name: "X", kind: "middleware", runtime: "builtin",
    apiVersion: 99, version: "1.0.0", permissions: { readConfig: false },
    compat: {}, trust: { trusted: false },
  });

  // 负例：wasm 一律拒绝。
  expectReject("wasm runtime", {
    id: "x", name: "X", kind: "platform", runtime: "wasm",
    permissions: { readConfig: false }, trust: { trusted: false },
  });

  // 负例：隐私中间件未 fail-closed。
  expectReject("隐私中间件 keep", {
    id: "mw-privacy-mask", name: "隐私遮罩", kind: "middleware", order: 10,
    hooks: ["on_request"], onError: "keep", timeoutMs: 50,
    permissions: { readConfig: false }, trust: { trusted: false },
  });

  // 负例：kind×runtime 非法。
  expectReject("protocol × sidecar", {
    id: "p", name: "P", kind: "protocol", runtime: "sidecar",
    permissions: { readConfig: false }, trust: { trusted: false },
  });

  // 负例：timeoutMs 越界。
  expectReject("timeoutMs 越界", {
    id: "mw-x", name: "X", kind: "middleware", order: 1, hooks: ["on_request"],
    onError: "keep", timeoutMs: 5000, permissions: { readConfig: false }, trust: { trusted: false },
  });

  // 负例：未知 hook。
  expectReject("未知 hook", {
    id: "mw-x", name: "X", kind: "middleware", order: 1, hooks: ["on_shutdown"],
    onError: "keep", timeoutMs: 50, permissions: { readConfig: false }, trust: { trusted: false },
  });

  // 负例：kind×hook 错配。
  expectReject("platform 声明 on_request", {
    id: "p", name: "P", kind: "platform", hooks: ["on_request"],
    permissions: { readConfig: false }, trust: { trusted: false },
  });

  // 负例：level=archived 不在枚举内（与 Rust `PluginLevel` 一致）。
  expectReject("level=archived", {
    id: "x", name: "X", kind: "platform", level: "archived",
    permissions: { readConfig: false }, trust: { trusted: false },
  });

  // A3-12 反向断言：平台 schema（platforms/schema.json）违规必须被 collectSchemaErrors 捕获，
  // 主链 validatePlatformManifest 据此 fail（schema warning 已升 error）。
  const platformSchemaEntry = readJson(path.join(PLATFORMS_DIR, "schema.json"));
  const platformSchema = platformSchemaEntry ? platformSchemaEntry.json : null;
  if (!platformSchema) {
    failures += 1;
    console.error("✗ 自检缺 platforms/schema.json，无法验证 schema 硬红线");
  } else {
    const validPlatform = {
      schemaVersion: 1, id: "selftest-platform", displayName: "自检平台",
      scopes: ["a"], regions: ["cn"], capabilities: [],
      compat: { versions: { min: null, max: null }, fingerprints: [], refreshWindow: { kind: "preset" } },
      riskLevel: "low", level: "community",
    };
    const validErrors = [];
    collectSchemaErrors(validPlatform, platformSchema, "selftest-valid-platform", validErrors);
    if (validErrors.length) {
      failures += 1;
      console.error(`✗ 合法平台夹具不应有 schema 错误：${validErrors.join("; ")}`);
    }
    const badPlatform = {
      ...validPlatform,
      id: "Bad_ID",        // 违反 ^[a-z][a-z0-9-]*$
      schemaVersion: 2,    // 违反 const 1
      regions: ["mars"],   // 违反 enum cn/global
      bogusField: 1,       // 违反 additionalProperties:false
    };
    const badErrors = [];
    collectSchemaErrors(badPlatform, platformSchema, "selftest-bad-platform", badErrors);
    if (badErrors.length === 0) {
      failures += 1;
      console.error("✗ 平台 schema 违规夹具未被捕获（warning→error 反向断言失败）");
    }
  }

  if (failures > 0) {
    console.error(`✗ 自检发现 ${failures} 条夹具不符合预期`);
    process.exit(1);
  }
  console.log("✓ check:manifests 自检通过：正例 / 负例夹具全部符合预期。");
  process.exit(0);
}

if (process.argv.includes("--selftest")) {
  runSelfTest();
}

// ── 1. 平台 manifest ──────────────────────────────────────────────────────

const platformSchemaEntry = readJson(path.join(PLATFORMS_DIR, "schema.json"));
const platformSchema = platformSchemaEntry ? platformSchemaEntry.json : null;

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
  validatePlatformManifest(id, entry, platformSchema);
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

const v2SchemaEntry = readJson(path.join(PLATFORMS_DIR, "manifest.v2.schema.json"));
const pluginSchema = v2SchemaEntry ? v2SchemaEntry.json : null;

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

    for (const required of ["id", "name", "kind", "level", "permissions"]) {
      if (!(required in json)) fail(`${label}: 缺必填字段 \`${required}\``);
    }
    if (json.id !== dir.name) fail(`${label}: id 与目录名不一致（${json.id}）`);
    if (json.level && !PLUGIN_LEVELS.has(json.level)) {
      fail(`${label}: level「${json.level}」非法`);
    }
    // 默认保守：外部 / 实验插件默认不启用。
    if (json.enabled !== false) {
      fail(`${label}: 新插件默认必须 enabled=false（默认保守；需用户显式启用）`);
    }
    if (json.trust && json.trust.trusted !== false) {
      fail(`${label}: 清单出厂默认 trust.trusted=false；显式信任属运行期决策，不写死在清单里`);
    }

    for (const problem of validatePluginManifest(json, label, pluginSchema)) {
      fail(problem);
    }

    if (BUILTIN_SHADOW_IDS.has(json.id) && !BUNDLED_PLUGIN_IDS.has(json.id)) {
      fail(`${label}: id「${json.id}」与内置影子插件冲突；内置优先，外部清单不得复用内置 id`);
    }
  }
}

// ── 5. schema.json / manifest.v2.schema.json 自身可解析 ──────────────────

const schemaEntry = readJson(path.join(PLATFORMS_DIR, "schema.json"));
if (schemaEntry && schemaEntry.json.type !== "object") {
  fail("platforms/schema.json: 根类型必须是 object");
}
if (!pluginSchema) {
  fail("platforms/manifest.v2.schema.json: 缺失或无法解析");
} else if (pluginSchema.type !== "object") {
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
