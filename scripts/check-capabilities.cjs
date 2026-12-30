#!/usr/bin/env node
/**
 * check-capabilities.cjs — 供应商能力域 manifest ↔ Rust/TS 源码 双向门禁（spec §6.3 + G0.1 强化）。
 *
 * 校验事项（零依赖，纯源码解析 + 门禁自检）：
 *   1. 每条 capability key 都能在 providers.rs 的 `ProviderRecord` 扩展结构体里找到真实字段；
 *   2. 扩展结构体字段全部有 manifest 条目（反向覆盖，漏登记即失败）；
 *   3. 每条都写明 `gateway_hook`（非空），且 **gateway_hook 指向的文件/模块/符号真实存在**，
 *      并通过 **生产消费可达性校验**（引用文件中真实读取对应字段，或命名函数被其他模块生产代码调用）；
 *   4. 每条 `test_name` 必须是 core 源码中**带 `#[test]` 或 `#[tokio::test]` 属性的测试函数**（普通 `fn` 不再能冒充测试）；
 *   5. 门禁自带可证伪自检（G0.1 修复前捕获的 9 条错误 hook 作为必须拒绝的负向夹具固化进自检）。
 *
 * 用法：node scripts/check-capabilities.cjs   （npm run check:capabilities）
 */
'use strict';

const fs = require('node:fs');
const path = require('node:path');

const ROOT = path.resolve(__dirname, '..');
const CORE_SRC = path.join(ROOT, 'crates', 'buddy-switch-core', 'src');
const GATEWAY_SRC = path.join(ROOT, 'crates', 'buddy-switch-gateway', 'src');
const PROVIDERS_RS = path.join(CORE_SRC, 'modules', 'providers.rs');
const CAPABILITIES_RS = path.join(CORE_SRC, 'modules', 'provider_capabilities.rs');

const errors = [];
const fail = (msg) => errors.push(msg);

const camelToSnake = (s) => s.replace(/([a-z0-9])([A-Z])/g, '$1_$2').replace(/([A-Z]+)([A-Z][a-z])/g, '$1_$2').toLowerCase();
const snakeToCamel = (s) => s.replace(/_([a-z0-9])/g, (_, c) => c.toUpperCase());
const escapeRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

function readAllRustFiles(dir, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) readAllRustFiles(full, out);
    else if (entry.name.endsWith('.rs')) out.push(full);
  }
  return out;
}

/** 行锚定函数/符号匹配（不受字符串内花括号影响，支持 `pub(crate) async fn` 与泛型参数）。 */
function hasSymbolText(text, sym) {
  if (/^[A-Z0-9_]+$/.test(sym) && sym === sym.toUpperCase() && /[A-Z]/.test(sym)) {
    return new RegExp(`\\b(?:const|static)\\s+${escapeRe(sym)}\\b`).test(text);
  }
  if (/^[A-Z]/.test(sym)) {
    return new RegExp(`\\b(?:struct|enum|trait|type)\\s+${escapeRe(sym)}\\b`).test(text);
  }
  return new RegExp(
    `(?:^|\\n)[ \\t]*(?:pub(?:\\([^)]*\\))?\\s+)?(?:async\\s+)?(?:unsafe\\s+)?(?:const\\s+)?fn\\s+${escapeRe(sym)}(?:\\s*<[^>\\n]*>)?\\s*\\(`,
    'm',
  ).test(text);
}

/**
 * 提取带 `#[test]` 或 `#[tokio::test]` 属性的测试函数名集合。
 * 只看紧贴 `fn` 上方的连续属性行，避免跨函数匹配属性或把普通 `fn` 当成测试。
 */
function extractTestAttrFns(sourceText) {
  const out = new Set();
  const re = /((?:[ \t]*#\[[^\]]+\][ \t]*(?:\r?\n|$))+)[ \t]*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+([A-Za-z0-9_]+)\s*\(/g;
  let m;
  while ((m = re.exec(sourceText))) {
    if (/#\s*\[\s*(?:tokio::)?test(?:\s*\(|\s*\])/.test(m[1])) out.add(m[2]);
  }
  return out;
}

/** 去掉中文括号注释（hook 的人类可读说明段）以便解析其中的符号引用。 */
function stripHookAnnotations(hook) {
  return hook.replace(/（[^）]*）/g, ' ').replace(/`([^`]+)`/g, '$1');
}

// ── 预构建 Rust 源码索引（只建一次） ──────────────────────────────────────────
const allRustAbs = [...readAllRustFiles(CORE_SRC), ...readAllRustFiles(GATEWAY_SRC)];
const rustIndex = allRustAbs.map((abs) => ({
  abs,
  rel: path.relative(ROOT, abs).replace(/\\/g, '/'),
  text: fs.readFileSync(abs, 'utf8'),
}));
const textByRel = new Map(rustIndex.map((r) => [r.rel, r.text]));

const globalProdFns = new Set();
for (const r of rustIndex) {
  for (const m of r.text.matchAll(/(?:^|\n)[ \t]*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+([a-z][a-z0-9_]*)\b\s*[(<]/gm)) {
    globalProdFns.add(m[1]);
  }
}

function resolveRsToken(tok) {
  const t = tok.replace(/^\.\//, '');
  if (t.endsWith('/*')) {
    const prefix = t.slice(0, -1);
    return rustIndex.filter((r) => r.rel.includes('/' + prefix)).map((r) => r.rel);
  }
  return rustIndex.filter((r) => r.rel.endsWith('/' + t)).map((r) => r.rel);
}

function resolveModFiles(mod) {
  return rustIndex
    .filter((r) => r.rel.endsWith('/' + mod + '.rs') || r.rel.endsWith('/' + mod + '/mod.rs'))
    .map((r) => r.rel);
}

function submoduleRels(baseRel) {
  const dir = baseRel.endsWith('/mod.rs') ? baseRel.slice(0, -7) : baseRel.slice(0, -3);
  return rustIndex.filter((r) => r.rel.startsWith(dir + '/')).map((r) => r.rel);
}

function hasSymInFileOrSub(rel, sym) {
  const txt = textByRel.get(rel);
  if (txt && hasSymbolText(txt, sym)) return true;
  for (const sub of submoduleRels(rel)) {
    if (hasSymbolText(textByRel.get(sub) || '', sym)) return true;
  }
  return false;
}

/** 过滤掉纯结构体字段声明行（`pub field: Option<...>`），避免把字段定义本身算作消费。 */
function stripStructFieldDeclLines(text) {
  return text
    .split('\n')
    .filter(
      (l) =>
        !/^\s*(?:pub(?:\([^)]*\))?\s+)?[a-z_][a-z0-9_]*\s*:\s*(?:Option<|bool\b|u32\b|u64\b|i64\b|f64\b|String\b|Vec<|BTreeMap<|HashMap<)/.test(
          l,
        ),
    )
    .join('\n');
}

const EXTERNAL_MOD_SKIP = new Set([
  'rs', 'reqwest', 'dns', 'std', 'tokio', 'serde', 'serde_json', 'tracing', 'axum', 'regex', 'chrono', 'url', 'base64', 'bytes', 'http',
]);

/**
 * 校验一条 gatewayHook 字符串：① 引用文件/模块/符号真实存在；② 生产消费可达性。
 * 返回错误描述数组（空数组表示通过）。纯函数，便于自检直接调用。
 */
function validateHookDetailed(entry) {
  const errs = [];
  const hook = entry.hook || '';
  const where = `manifest 条目 ${entry.key}`;
  if (!hook || !hook.trim()) {
    errs.push(`${where}：gateway_hook 为空`);
    return errs;
  }
  const h = stripHookAnnotations(hook);

  const candidateRustFiles = new Set();
  const candidateTsTexts = [];
  const namedFns = new Set();

  // A. TS 文件（展示类字段 hook 可指向真实 TS 消费函数）
  for (const m of h.matchAll(/(src\/[A-Za-z0-9_/.-]+\.ts)::([A-Za-z_][A-Za-z0-9_]*)/g)) {
    const tsAbs = path.join(ROOT, m[1]);
    if (!fs.existsSync(tsAbs)) {
      errs.push(`${where}：gateway_hook 引用的 TS 文件不存在 ${m[1]}`);
    } else {
      const ttxt = fs.readFileSync(tsAbs, 'utf8');
      candidateTsTexts.push(ttxt);
      const fnOk =
        new RegExp(`\\b(?:export\\s+)?(?:async\\s+)?function\\s+${escapeRe(m[2])}\\b`).test(ttxt) ||
        new RegExp(`\\b(?:export\\s+)?const\\s+${escapeRe(m[2])}\\b`).test(ttxt);
      if (!fnOk) errs.push(`${where}：TS 文件 ${m[1]} 中找不到导出函数/常量 ${m[2]}`);
    }
  }

  // B. 显式 .rs::sym 与裸 .rs 路径
  for (const m of h.matchAll(/[A-Za-z0-9_/.]+\.rs::[A-Za-z_][A-Za-z0-9_]*/g)) {
    const [filePart, sym] = m[0].split('::');
    const files = resolveRsToken(filePart);
    if (!files.length) {
      errs.push(`${where}：gateway_hook 引用的 Rust 文件不存在 ${filePart}`);
    } else {
      files.forEach((f) => candidateRustFiles.add(f));
      if (!files.some((f) => hasSymInFileOrSub(f, sym))) {
        errs.push(`${where}：gateway_hook 引用的符号在 ${filePart}（含子模块）不存在：${sym}`);
      }
      if (/^[a-z_]/.test(sym)) namedFns.add(sym);
    }
  }
  // 裸 .rs（不带 ::sym，如单独文件路径）
  for (const m of h.matchAll(/[A-Za-z0-9_/.-]+\.rs/g)) {
    const filePart = m[0];
    const after = h.slice(m.index + m[0].length, m.index + m[0].length + 2);
    if (after === '::') continue;
    const files = resolveRsToken(filePart);
    if (!files.length) {
      errs.push(`${where}：gateway_hook 引用的 Rust 文件不存在 ${filePart}`);
    } else {
      files.forEach((f) => candidateRustFiles.add(f));
    }
  }

  // C. module::symbol（排除模块路径内部的 :: 第二段）
  for (const m of h.matchAll(/(?<![.:/])\b([a-z][a-z0-9_]*)::([A-Za-z_][A-Za-z0-9_]*)/g)) {
    const mod = m[1];
    const sym = m[2];
    if (EXTERNAL_MOD_SKIP.has(mod)) continue;
    // 若它是 xxx.rs:: 中的 rs 已被前面规则处理
    if (mod === 'rs') continue;
    const files = resolveModFiles(mod);
    if (!files.length) {
      errs.push(`${where}：gateway_hook 引用的模块 ${mod} 不存在`);
    } else {
      files.forEach((f) => candidateRustFiles.add(f));
      if (!files.some((f) => hasSymInFileOrSub(f, sym))) {
        errs.push(`${where}：模块 ${mod} 中不存在符号 ${sym}`);
      }
      if (/^[a-z_]/.test(sym)) namedFns.add(sym);
    }
  }

  // D. 以 + 或 → 连接的裸 snake_case 函数引用
  for (const seg of h.split(/[+→]/).map((s) => s.trim())) {
    if (/^[a-z_][a-z0-9_]*$/.test(seg) && seg.includes('_')) {
      if (!globalProdFns.has(seg)) {
        errs.push(`${where}：gateway_hook 中引用的函数 ${seg} 在 core/gateway 生产代码中不存在`);
      } else {
        namedFns.add(seg);
      }
    }
  }

  // E. 生产消费可达性（不能仅指向一个不读该字段、也没有相关函数调用的文件）
  if (candidateRustFiles.size > 0 || candidateTsTexts.length > 0) {
    const leafCamel = entry.key.split('.').pop();
    const leafSnake = camelToSnake(leafCamel);
    const poolParts = [];
    for (const rel of candidateRustFiles) {
      poolParts.push(stripStructFieldDeclLines(textByRel.get(rel) || ''));
    }
    poolParts.push(...candidateTsTexts);
    const pool = poolParts.join('\n');

    const fieldFound =
      new RegExp(`\\b${escapeRe(leafSnake)}\\b`).test(pool) ||
      new RegExp(`\\b${escapeRe(leafCamel)}\\b`).test(pool) ||
      pool.includes(entry.key);

    let crossCallFound = false;
    if (!fieldFound) {
      // 任一命名 hook 函数被「非定义它所在的候选文件」的其他生产文件调用
      for (const fn of namedFns) {
        const callRe = new RegExp(`\\b${escapeRe(fn)}\\s*\\(`);
        const defFiles = rustIndex.filter((r) => hasSymbolText(r.text, fn)).map((r) => r.rel);
        const callers = rustIndex.filter((r) => !defFiles.includes(r.rel) && !candidateRustFiles.has(r.rel));
        // 若 hook 指向多个模块且其中一个候选文件调用另一候选文件里的函数也算跨模块接通
        for (const cf of candidateRustFiles) {
          const txt = textByRel.get(cf) || '';
          if (callRe.test(txt) && !hasSymbolText(txt, fn)) {
            crossCallFound = true;
            break;
          }
        }
        if (!crossCallFound && callers.some((r) => callRe.test(r.text))) crossCallFound = true;
        if (crossCallFound) break;
      }
    }

    if (!fieldFound && !crossCallFound) {
      errs.push(
        `${where}：gateway_hook 指向的文件（${[...candidateRustFiles].join(', ') || '无 .rs'}）未消费字段 ${leafSnake}，也未调用 hook 中声明的函数（疑似未挂载的占位路径）`,
      );
    }
  } else {
    errs.push(`${where}：gateway_hook 未解析出任何具体的 Rust/TS 文件引用（禁止仅写目录通配符或空泛描述）`);
  }

  return errs;
}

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

// ── 门禁自证自检（每次运行先跑，防止门禁被改弱后仍报绿） ──────────────────────
function runGateSelfTest() {
  const se = [];
  const fixture = [
    'fn ordinary_helper_fn() {}',
    '#[test]',
    'fn real_unit_test_ok() {}',
    '#[tokio::test]',
    'async fn real_tokio_test_ok() {}',
    '#[test]',
    'fn real_test_after_other_attr() {}',
    'fn trailing_helper() {}',
  ].join('\n');
  // 加上 #[test]\n#[ignore] 等多行属性测试夹具
  const fixture2 = '#[test]\n#[ignore]\nfn ignored_test_fn() {}\nfn plain_unmarked() {}\n';
  const s1 = extractTestAttrFns(fixture);
  const s2 = extractTestAttrFns(fixture2);
  if (s1.has('ordinary_helper_fn') || s1.has('trailing_helper')) se.push('自检失败：普通未标 #[test] 的 fn 被误判为测试');
  if (!s1.has('real_unit_test_ok') || !s1.has('real_tokio_test_ok')) se.push('自检失败：带 #[test]/#[tokio::test] 的函数未被识别为测试');
  if (!s2.has('ignored_test_fn') || s2.has('plain_unmarked')) se.push('自检失败：多属性 #[test] 识别有误');

  // 负向 hook 夹具：G0.1 审计时真实捕获的 9 条坏 hook（原门禁全部放行）
  const badFixtures = [
    { key: 'request.extraBody', hook: 'outbound/mod.rs' },
    { key: 'request.passHeaders', hook: 'outbound/sanitize.rs' },
    { key: 'transport.insecureTls', hook: 'upstream_tls.rs' },
    { key: 'request.streamOff', hook: 'protocol/*' },
    { key: 'meta.website', hook: 'providers::resolve_catalog' },
    { key: 'meta.keysUrl', hook: 'providers::resolve' },
    { key: 'accountPool.accountModels', hook: 'account_strategy.rs::pool_model_pattern_matches + pool_account_eligible' },
    { key: 'fake.demo', hook: 'nonexistent_mod_zz999::nonexistent_fn_zz999' },
    { key: 'fake.demo2', hook: 'sources/http_client.rs::nonexistent_fn_zz999' },
  ];
  for (const bf of badFixtures) {
    const be = validateHookDetailed(bf);
    if (!be.length) se.push(`自检失败：坏 hook 负向夹具未被拦截（${bf.key} -> ${bf.hook}）`);
  }
  // 正向夹具：真实存在的带字段消费的 hook
  const good = validateHookDetailed({ key: 'request.extraBody', hook: 'provider_policy::apply_extra_body + sources/provider.rs::relay_runtime' });
  if (good.length) se.push(`自检失败：已知真实有效 hook 被误判失败：${good.join('; ')}`);
  return se;
}

const selfTestErrors = runGateSelfTest();
if (selfTestErrors.length) {
  for (const e of selfTestErrors) console.error('[check-capabilities][self-test] ' + e);
  process.exit(2);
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
const ARRAY_FIELD_STRUCT = {
  'pricing.rateWindows': 'ProviderRateWindow',
  'quota.alerts': 'ProviderQuotaAlert',
};
const LEGACY_KEY_FIELDS = new Set(['api_key', 'weight', 'enabled']);
const ALLOWED_GROUPS = new Set(['identity', 'catalog', 'keys', 'accountPool', 'routing']);
const ALLOWED_CONTROLS = new Set(['switch', 'number', 'text', 'url', 'tags', 'keyValue', 'select']);
const ALLOWED_PHASES = new Set(['P3', 'P4', 'P5', 'P6']);

// G0.1 强化：只收带 #[test]/#[tokio::test] 属性的 core 测试函数
const testAttrFns = new Set();
for (const file of readAllRustFiles(CORE_SRC)) {
  for (const fnName of extractTestAttrFns(fs.readFileSync(file, 'utf8'))) testAttrFns.add(fnName);
}

const seenKeys = new Set();
const coveredFields = new Map();
const markCovered = (structName, fieldName) => {
  if (!coveredFields.has(structName)) coveredFields.set(structName, new Set());
  coveredFields.get(structName).add(fieldName);
};

for (const e of entries) {
  const where = `manifest 条目 ${e.key}`;
  if (!/^[a-zA-Z][a-zA-Z0-9]*(\.[a-zA-Z][a-zA-Z0-9]*)+$/.test(e.key)) fail(`${where}：key 必须是点路径（如 limits.maxConcurrency）`);
  if (seenKeys.has(e.key)) fail(`${where}：重复登记`);
  seenKeys.add(e.key);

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

  if (e.domain !== domain) fail(`${where}：domain=${e.domain} 与 key 根 ${domain} 不一致`);
  if (!ALLOWED_GROUPS.has(e.group)) fail(`${where}：group=${e.group} 非法`);
  if (!ALLOWED_CONTROLS.has(e.control)) fail(`${where}：control=${e.control} 非法`);
  if (!ALLOWED_PHASES.has(e.phase)) fail(`${where}：phase=${e.phase} 非法`);
  if (!e.gatewayHook && e.phase !== 'P3') fail(`${where}：phase=${e.phase} 必须写 gateway_hook（只有 P3 可省略）`);
  if (e.phase === 'P3' && !e.gatewayHook) fail(`${where}：P3 条目也应写明 core 内的立即消费点`);
  if (!e.label || !e.scope) fail(`${where}：缺 label / scope`);

  // G0.1 强化 1：test_name 必须带 #[test]/#[tokio::test] 属性
  if (!testAttrFns.has(e.testName)) {
    fail(`${where}：test_name=${e.testName} 不是 core 源码中带 #[test]/#[tokio::test] 属性的测试函数（普通 fn 或不存在函数不可冒充）`);
  }
  // G0.1 强化 2：gatewayHook 文件/模块/符号存在 + 生产消费可达性
  if (e.gatewayHook) {
    for (const msg of validateHookDetailed({ key: e.key, hook: e.gatewayHook })) fail(msg);
  }
}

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
  `[check-capabilities] 通过（含 G0.1 属性测试门禁 + gatewayHook 符号/消费可达校验 + 自检通过）：已登记 ${entries.length} 字段 / 覆盖 ${domains.length} 个能力域（${domains.join('、')}）/ 阶段分布 ${JSON.stringify(byPhase)} / 引用带属性测试 ${testNames.length} 个（core 属性测试库 ${testAttrFns.size} 个）/ 缺项 ${errors.length}`,
);
process.exit(0);
