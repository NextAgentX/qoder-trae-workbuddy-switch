#!/usr/bin/env node
/**
 * 双上游融合 COMP-29：从 Magpie 固定 SHA 源码真实抽取全量 GUI 词典（主 i18n.js + 内置插件 i18n.js）。
 *
 * 设计依据（上游源码锚点，仓库相对路径见 docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md）：
 * - `internal/gui/onelang.go` `wordLangs = ["zh","zh-TW","ja","de","ko"]`（加默认英文 `en` 共 6 种界面语言）；
 * - `internal/gui/kernel.js` `strings(dict)`：写入 `I18N[lang]` 时若 `k in to` 则跳过（先到先得、插件不覆盖主词典）；
 * - `internal/gui/assets/i18n.js` `t(s, vars)`：`I18N[locale]?.[s] ?? s` + `{k}` 槽位替换。
 *
 * 用法：
 *   node export_upstream_i18n.cjs --upstream <magpie源码根目录>
 *   node export_upstream_i18n.cjs --upstream <magpie源码根目录> --check   # 逐字节校验已生成 golden 未漂移
 */
'use strict';

const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const vm = require('vm');

const UPSTREAM_SHA = '1161d7fa77716470b9113980abd2404f0cfa0b2b';
const UPSTREAM_REPO = 'https://github.com/yetone/magpie.git';
const WORD_LANGS = ['zh', 'zh-TW', 'ja', 'de', 'ko'];
const OUT_FILE = path.join(__dirname, 'upstream_i18n_golden.json');

function parseArgs(argv) {
  const out = { upstream: process.env.MAGPIE_UPSTREAM_DIR || '', check: false };
  for (let i = 2; i < argv.length; i++) {
    if (argv[i] === '--upstream') out.upstream = argv[++i] || '';
    else if (argv[i] === '--check') out.check = true;
    else if (!argv[i].startsWith('--') && !out.upstream) out.upstream = argv[i];
  }
  if (!out.upstream) throw new Error('必须传 --upstream <magpie源码根目录> 或设置 MAGPIE_UPSTREAM_DIR');
  return out;
}

function sha256Hex(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function main() {
  const args = parseArgs(process.argv);
  const guiDir = path.join(args.upstream, 'internal', 'gui', 'assets');
  const mainPath = path.join(guiDir, 'i18n.js');
  const mainBuf = fs.readFileSync(mainPath);

  const sourceFiles = [];
  const pluginPacks = [];
  const sandbox = {
    console: { log() {}, warn() {}, error() {} },
    window: { bootPrefs: { lang: 'en' } },
    navigator: { language: 'en' },
    location: { search: '', href: 'http://127.0.0.1/' },
    localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
    document: {
      readyState: 'complete',
      write() {},
      addEventListener() {},
      createElement: () => ({ remove() {} }),
      head: { append() {} },
      documentElement: { lang: 'en' },
    },
    magpie: {
      strings(obj) { pluginPacks.push(JSON.parse(JSON.stringify(obj))); },
    },
  };
  vm.createContext(sandbox);

  vm.runInContext(mainBuf.toString('utf8'), sandbox, { filename: 'i18n.js', timeout: 30000 });
  const coreI18N = vm.runInContext('JSON.parse(JSON.stringify(I18N))', sandbox);
  const langTags = vm.runInContext('typeof LANG_TAGS !== "undefined" ? JSON.parse(JSON.stringify(LANG_TAGS)) : {}', sandbox);

  sourceFiles.push({
    path: 'internal/gui/assets/i18n.js',
    bytes: mainBuf.length,
    sha256: sha256Hex(mainBuf),
  });

  const pluginsDir = path.join(guiDir, 'plugins');
  const pluginNames = fs.readdirSync(pluginsDir, { withFileTypes: true })
    .filter((d) => d.isDirectory())
    .map((d) => d.name)
    .sort();
  for (const name of pluginNames) {
    const f = path.join(pluginsDir, name, 'i18n.js');
    if (!fs.existsSync(f)) continue;
    const buf = fs.readFileSync(f);
    vm.runInContext(buf.toString('utf8'), sandbox, { filename: `plugins/${name}/i18n.js`, timeout: 30000 });
    sourceFiles.push({
      path: `internal/gui/assets/plugins/${name}/i18n.js`,
      bytes: buf.length,
      sha256: sha256Hex(buf),
    });
  }

  // core_counts：主词典（未混入插件前）各语言键数
  const coreCounts = {};
  const merged = JSON.parse(JSON.stringify(coreI18N));
  for (const l of WORD_LANGS) {
    if (!merged[l]) throw new Error(`上游 I18N 缺少语言 ${l}`);
    coreCounts[l] = Object.keys(merged[l]).length;
  }

  // kernel.js `strings(dict)` 精确语义：if (k in to) 跳过（先到先得），否则 to[k] = v
  const duplicatesSkipped = {};
  for (const l of WORD_LANGS) duplicatesSkipped[l] = 0;
  let nonStringValues = 0;
  for (const pack of pluginPacks) {
    for (const [lang, words] of Object.entries(pack)) {
      if (!words || typeof words !== 'object') continue;
      const to = (merged[lang] || (merged[lang] = {}));
      for (const [k, v] of Object.entries(words)) {
        if (k in to) {
          if (duplicatesSkipped[lang] !== undefined) duplicatesSkipped[lang] += 1;
        } else {
          if (typeof v !== 'string') nonStringValues += 1;
          to[k] = v;
        }
      }
    }
  }

  // 规范化键序输出（默认 UTF-16 字典序，跨次运行逐字节一致）
  const strings = {};
  const mergedCounts = {};
  for (const l of WORD_LANGS) {
    const keys = Object.keys(merged[l]).sort();
    const obj = {};
    for (const k of keys) obj[k] = String(merged[l][k]);
    strings[l] = obj;
    mergedCounts[l] = keys.length;
  }

  const payload = {
    upstream_repo: UPSTREAM_REPO,
    upstream_sha: UPSTREAM_SHA,
    word_langs: WORD_LANGS,
    lang_tags: langTags,
    source_files: sourceFiles,
    core_counts: coreCounts,
    merged_counts: mergedCounts,
    duplicates_skipped: duplicatesSkipped,
    non_string_values: nonStringValues,
    strings,
  };

  const outBytes = Buffer.from(JSON.stringify(payload) + '\n', 'utf8');
  if (args.check) {
    const existing = fs.readFileSync(OUT_FILE);
    if (Buffer.compare(existing, outBytes) !== 0) {
      console.error(`FAIL: ${OUT_FILE} 与上游实时抽取结果不一致（existing=${existing.length}B, fresh=${outBytes.length}B）`);
      process.exit(1);
    }
    console.log(`OK: 上游全量 i18n golden 字节级对拍一致（${outBytes.length} bytes，${sourceFiles.length} 个源文件，每语言 merged=${JSON.stringify(mergedCounts)}，重复跳过=${JSON.stringify(duplicatesSkipped)}，非字符串值=${nonStringValues}）`);
    return;
  }

  fs.writeFileSync(OUT_FILE, outBytes);
  // 找一个真实的短 `{name}` 槽位样例供 Rust 单测断言
  let sampleKey = null;
  for (const k of Object.keys(strings.zh).sort((a, b) => a.length - b.length)) {
    const v = strings.zh[k];
    if (k.includes('{name}') && v.includes('{name}') && k.length >= 12 && k.length <= 60) {
      sampleKey = { key: k, zh: v, ja: strings.ja[k] || null };
      break;
    }
  }
  console.log(JSON.stringify({
    out: OUT_FILE,
    bytes: outBytes.length,
    source_files: sourceFiles.length,
    core_counts: coreCounts,
    merged_counts: mergedCounts,
    duplicates_skipped: duplicatesSkipped,
    non_string_values: nonStringValues,
    sample_key_with_name: sampleKey,
  }, null, 2));
}

main();