#!/usr/bin/env node
/**
 * check-capabilities.cjs — 供应商能力域 manifest ↔ Rust 源码 双向门禁（spec §6.3）。
 *
 * 校验 4 件事（零依赖，纯文本解析）：
 *   1. 每条 capability key 都能在 providers.rs 的 `ProviderRecord` 扩展结构体里找到真实字段
 *      （camelCase → snake_case；`keys.caps.*` 落到 `ProviderKeyCaps`；`quota.balanceProbe.*` 落到 `ProviderBalanceProbe`）；
 *   2. 9 个扩展结构体（Meta / Catalog / Failover / Limits / Quota / Pricing / Request / Transport / AccountPool）
 *      与 `ProviderKey` / `ProviderKeyCaps` 的**每个字段**都有 manifest 条目（漏登记即失败）；
 *   3. 每条都写明 `gateway_hook`（网关 / core 执行点）或 `phase = P3`（core 已立即消费）；
 *   4. 每条 `test_name` 都在 `crates/buddy-switch-core/src/**` 里存在同名 `fn`。
 *
 * 用法：node scripts/check-capabilities.cjs   （npm run check:capabilities）
 */
'use strict';

const fs = require('node:fs');
const path = require('node:path');

const ROOT = path.resolve(__dirname, '..');
const CORE_SRC = path.join(ROOT, 'crates', 'buddy-switch-core', 'src');
const PROVIDERS_RS = path.join(CORE_SRC, 'modules', 'providers.rs');
const CAPABILITIES_RS = path.join(CORE_SRC, 'modules', 'provider_capabilities.rs');

const errors = [];
const fail = (msg) => errors.push(msg);

const camelToSnake = (s) => s.replace(/([a-z0-9])([A-Z])/g, '$1_$2').replace(/([A-Z]+)([A-Z][a-z])/g, '$1_$2').toLowerCase();
const snakeToCamel = (s) => s.replace(/_([a-z0-9])/g, (_, c) => c.toUpperCase());

function readAllRustFiles(dir, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) readAllRustFiles(full, out);
    else if (entry.name.endsWith('.rs')) out.push(full);
  }
  return out;
}

/** 抽出 `pub struct <Name> { ... }` 的字段名列表（结构体体内无嵌套花括号）。 */
function parseStructFields(source, name) {
  const re = new RegExp(`pub struct ${name} \\{([\\s\\S]*?)\\n\\}`);
  const m = source.match(re);
  if (!m) return null;
  const fields = [];
  const fieldRe = /^\s*pub\s+([a-z_][a-z0-9_]*)\s*:/gm;
  let fm;
  while ((fm = fieldRe.exec(m[1]))) fields.push(fm[1]);
  return fields;
}

/** 解析 provider_capabilities.rs 里的 `cap!(...)` 条目（test_name 形如 `"fn_name"` 或常量 `T_XXX`）。 */
function parseManifest(source) {
  const consts = {};
  const constRe = /const\s+(T_[A-Z0-9_]+)\s*:\s*&str\s*=\s*"([^"]+)"\s*;/g;
  let cm;
  while ((cm = constRe.exec(source))) consts[cm[1]] = cm[2];

  const entries = [];
  const re = /cap!\(\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*(None|Some\("([^"]*)"\))\s*,\s*"([^"]+)"\s*,\s*(?:"([^"]+)"|([A-Z][A-Z0-9_]*))\s*,?\s*\)/g;
  let m;
  while ((m = re.exec(source))) {
    const rawTest = m[10] || m[11];
    const testName = m[10] ? m[10] : consts[m[11]] || `<!未定义常量 ${m[11]}>`;
    entries.push({
      key: m[1],
      group: m[2],
      domain: m[3],
      label: m[4],
      control: m[5],
      scope: m[6],
      gatewayHook: m[8] || null,
      phase: m[9],
      testName: rawTest ? testName : '',
    });
  }
  return entries;
}

// ── 读取 ────────────────────────────────────────────────────────────────────
for (const file of [PROVIDERS_RS, CAPABILITIES_RS]) {
  if (!fs.existsSync(file)) {
    console.error(`[check-capabilities] 缺少文件：${path.relative(ROOT, file)}`);
    process.exit(1);
  }
}
const providersSrc = fs.readFileSync(PROVIDERS_RS, 'utf8');
const capabilitiesSrc = fs.readFileSync(CAPABILITIES_RS, 'utf8');
const entries = parseManifest(capabilitiesSrc);

if (entries.length === 0) {
  console.error('[check-capabilities] 未从 provider_capabilities.rs 解析到任何 cap! 条目');
  process.exit(1);
}

// ── 结构体字段表 ─────────────────────────────────────────────────────────────
const STRUCTS = {};
for (const name of [
  'ProviderRecord',
  'ProviderKey',
  'ProviderKeyCaps',
  'ProviderMeta',
  'ProviderCatalog',
  'ProviderFailover',
  'ProviderLimits',
  'ProviderQuota',
  'ProviderBalanceProbe',
  'ProviderPricing',
  'ProviderRequest',
  'ProviderTransport',
  'ProviderAccountPool',
]) {
  const fields = parseStructFields(providersSrc, name);
  if (!fields) fail(`providers.rs 里找不到 pub struct ${name} { ... }`);
  else STRUCTS[name] = new Set(fields);
}

/** capability domain → 结构体（root 段在 ProviderRecord 里的字段名 = camelToSnake(domain)）。 */
const DOMAIN_STRUCT = {
  meta: 'ProviderMeta',
  catalog: 'ProviderCatalog',
  failover: 'ProviderFailover',
  limits: 'ProviderLimits',
  quota: 'ProviderQuota',
  pricing: 'ProviderPricing',
  request: 'ProviderRequest',
  transport: 'ProviderTransport',
  accountPool: 'ProviderAccountPool',
  keys: 'ProviderKey',
};
/** 数组字段（元素结构体字段不逐项登记，由父字段一条覆盖）。 */
const ARRAY_FIELD_STRUCT = {
  'pricing.rateWindows': 'ProviderRateWindow',
  'quota.alerts': 'ProviderQuotaAlert',
};
/** ProviderKey 旧三字段（v1 既有，不在 P3 扩展登记范围）。 */
const LEGACY_KEY_FIELDS = new Set(['api_key', 'weight', 'enabled']);
const ALLOWED_GROUPS = new Set(['identity', 'catalog', 'keys', 'accountPool', 'routing']);
const ALLOWED_CONTROLS = new Set(['switch', 'number', 'text', 'url', 'tags', 'keyValue', 'select']);
const ALLOWED_PHASES = new Set(['P3', 'P4', 'P5', 'P6']);

// ── 测试函数名索引 ───────────────────────────────────────────────────────────
const testFns = new Set();
if (fs.existsSync(CORE_SRC)) {
  for (const file of readAllRustFiles(CORE_SRC)) {
    const src = fs.readFileSync(file, 'utf8');
    const fnRe = /(?:pub\s+)?(?:async\s+)?fn\s+([a-z0-9_]+)\s*\(/g;
    let fm;
    while ((fm = fnRe.exec(src))) testFns.add(fm[1]);
  }
}

// ── 逐条校验 ─────────────────────────────────────────────────────────────────
const seenKeys = new Set();
const coveredFields = new Map(); // structName → Set<fieldName>
const markCovered = (structName, fieldName) => {
  if (!coveredFields.has(structName)) coveredFields.set(structName, new Set());
  coveredFields.get(structName).add(fieldName);
};

for (const e of entries) {
  const where = `manifest 条目 ${e.key}`;
  // 1. key 形态 & 去重
  if (!/^[a-zA-Z][a-zA-Z0-9]*(\.[a-zA-Z][a-zA-Z0-9]*)+$/.test(e.key)) fail(`${where}：key 必须是点路径（如 limits.maxConcurrency）`);
  if (seenKeys.has(e.key)) fail(`${where}：重复登记`);
  seenKeys.add(e.key);

  // 2. 字段存在性
  const segs = e.key.split('.');
  const domain = segs[0];
  const structName = DOMAIN_STRUCT[domain];
  if (!structName) {
    fail(`${where}：未知能力域 ${domain}（允许：${Object.keys(DOMAIN_STRUCT).join(' / ')}）`);
  } else if (STRUCTS.ProviderRecord) {
    const recordField = camelToSnake(domain);
    if (!STRUCTS.ProviderRecord.has(recordField)) fail(`${where}：ProviderRecord 缺字段 ${recordField}`);
    let cursor = structName;
    for (let i = 1; i < segs.length; i += 1) {
      const seg = segs[i];
      const isLast = i === segs.length - 1;
      // 子对象跳转：quota.balanceProbe.* / keys.caps.*
      if (cursor === 'ProviderQuota' && seg === 'balanceProbe') {
        if (!STRUCTS.ProviderQuota.has('balance_probe')) fail(`${where}：ProviderQuota 缺字段 balance_probe`);
        markCovered('ProviderQuota', 'balance_probe');
        cursor = 'ProviderBalanceProbe';
        if (isLast) fail(`${where}：balanceProbe 是子对象，key 必须落到叶子字段（如 quota.balanceProbe.url）`);
        continue;
      }
      if (cursor === 'ProviderKey' && seg === 'caps') {
        if (!STRUCTS.ProviderKey.has('caps')) fail(`${where}：ProviderKey 缺字段 caps`);
        markCovered('ProviderKey', 'caps');
        cursor = 'ProviderKeyCaps';
        if (isLast) fail(`${where}：caps 是子对象，key 必须落到叶子字段（如 keys.caps.maxRpm）`);
        continue;
      }
      const snake = camelToSnake(seg);
      const fields = STRUCTS[cursor];
      if (!fields) continue;
      if (!fields.has(snake)) {
        fail(`${where}：${cursor} 里找不到字段 ${snake}（由 ${seg} 推导）`);
      } else if (isLast) {
        markCovered(cursor, snake);
        const arrayKey = `${domain}.${seg}`;
        if (ARRAY_FIELD_STRUCT[arrayKey]) markCovered(ARRAY_FIELD_STRUCT[arrayKey], '*array*');
      } else {
        fail(`${where}：${seg} 不是可下钻的子对象`);
      }
    }
  }

  // 3. 元数据 & 执行点
  if (e.domain !== domain) fail(`${where}：domain=${e.domain} 与 key 根 ${domain} 不一致`);
  if (!ALLOWED_GROUPS.has(e.group)) fail(`${where}：group=${e.group} 非法`);
  if (!ALLOWED_CONTROLS.has(e.control)) fail(`${where}：control=${e.control} 非法`);
  if (!ALLOWED_PHASES.has(e.phase)) fail(`${where}：phase=${e.phase} 非法`);
  if (!e.gatewayHook && e.phase !== 'P3') fail(`${where}：phase=${e.phase} 必须写 gateway_hook（只有 P3 可省略）`);
  if (e.phase === 'P3' && !e.gatewayHook) fail(`${where}：P3 条目也应写明 core 内的立即消费点`);
  if (!e.label || !e.scope) fail(`${where}：缺 label / scope`);

  // 4. 测试名
  if (!testFns.has(e.testName)) fail(`${where}：test_name=${e.testName} 在 core 源码里不存在`);
}

// ── 反向覆盖：每个结构体字段都必须被 manifest 登记 ────────────────────────────
function checkStructCoverage(structName, { skip = [] } = {}) {
  const fields = STRUCTS[structName];
  if (!fields) return;
  const covered = coveredFields.get(structName) || new Set();
  if (covered.has('*array*') && skip.length === 0 && structName.endsWith('Alert')) return;
  for (const field of fields) {
    if (skip.includes(field)) continue;
    if (covered.has(field)) continue;
    errors.push(`结构体 ${structName}.${field} 未被 capability manifest 登记（camel: ${snakeToCamel(field)}）`);
  }
}
checkStructCoverage('ProviderMeta');
checkStructCoverage('ProviderCatalog');
checkStructCoverage('ProviderFailover');
checkStructCoverage('ProviderLimits');
checkStructCoverage('ProviderQuota');
checkStructCoverage('ProviderBalanceProbe');
checkStructCoverage('ProviderPricing');
checkStructCoverage('ProviderRequest');
checkStructCoverage('ProviderTransport');
checkStructCoverage('ProviderAccountPool');
checkStructCoverage('ProviderKey', { skip: [...LEGACY_KEY_FIELDS] });
checkStructCoverage('ProviderKeyCaps');

// ── 前端镜像：capability manifest → src/v4/features/providers/capabilities.generated.ts ──
const TS_TARGET = path.join(ROOT, 'src', 'v4', 'features', 'providers', 'capabilities.generated.ts');
function renderTsMirror() {
  const rows = entries
    .map(
      (e) =>
        `  { key: ${JSON.stringify(e.key)}, group: ${JSON.stringify(e.group)}, domain: ${JSON.stringify(e.domain)}, ` +
        `label: ${JSON.stringify(e.label)}, control: ${JSON.stringify(e.control)}, scope: ${JSON.stringify(e.scope)}, ` +
        `gatewayHook: ${e.gatewayHook ? JSON.stringify(e.gatewayHook) : 'null'}, phase: ${JSON.stringify(e.phase)}, ` +
        `testName: ${JSON.stringify(e.testName)} },`,
    )
    .join('\n');
  return [
    '// ⚠️ 自动生成，请勿手改。',
    '// 来源：crates/buddy-switch-core/src/modules/provider_capabilities.rs :: manifest()',
    '// 重新生成：node scripts/check-capabilities.cjs --emit-ts（`npm run check:capabilities` 会校验本文件与 Rust 同步）',
    '',
    'export type CapabilityGroup = "identity" | "catalog" | "keys" | "accountPool" | "routing";',
    'export type CapabilityControl = "switch" | "number" | "text" | "url" | "tags" | "keyValue" | "select";',
    'export type CapabilityPhase = "P3" | "P4" | "P5" | "P6";',
    '',
    'export interface ProviderCapabilityField {',
    '  key: string;',
    '  group: CapabilityGroup;',
    '  domain: string;',
    '  label: string;',
    '  control: CapabilityControl;',
    '  scope: string;',
    '  gatewayHook: string | null;',
    '  phase: CapabilityPhase;',
    '  testName: string;',
    '}',
    '',
    `export const PROVIDER_CAPABILITY_MANIFEST: readonly ProviderCapabilityField[] = [`,
    rows,
    '];',
    '',
  ].join('\n');
}

const emitTs = process.argv.includes('--emit-ts');
if (emitTs) {
  fs.mkdirSync(path.dirname(TS_TARGET), { recursive: true });
  fs.writeFileSync(TS_TARGET, renderTsMirror(), 'utf8');
  console.log(`[check-capabilities] 已写入前端镜像：${path.relative(ROOT, TS_TARGET)}`);
} else {
  const expected = renderTsMirror();
  const actual = fs.existsSync(TS_TARGET) ? fs.readFileSync(TS_TARGET, 'utf8') : '';
  if (actual !== expected) {
    errors.push(
      '前端镜像 capabilities.generated.ts 与 Rust manifest() 不同步：运行 `node scripts/check-capabilities.cjs --emit-ts` 重新生成',
    );
  }
}

// ── 输出 ─────────────────────────────────────────────────────────────────────
const domains = [...new Set(entries.map((e) => e.domain))];
const byPhase = entries.reduce((acc, e) => {
  acc[e.phase] = (acc[e.phase] || 0) + 1;
  return acc;
}, {});
const testNames = [...new Set(entries.map((e) => e.testName))];

if (errors.length > 0) {
  console.error(`[check-capabilities] 失败：${errors.length} 项`);
  for (const err of errors) console.error(`  - ${err}`);
  process.exit(1);
}

console.log(
  `[check-capabilities] 通过：已登记 ${entries.length} 字段 / 覆盖 ${domains.length} 个能力域（${domains.join('、')}）/ 阶段分布 ${JSON.stringify(byPhase)} / 引用测试 ${testNames.length} 个 / 缺项 ${errors.length}`,
);
process.exit(0);