/**
 * COMP-08 预设 golden 导出器（固定上游 SHA c4c6674d53fcbe511d9880bd089f2ee062ab169a）。
 *
 * 运行命令（仓库根目录）：
 *   $env:NODE_PATH='D:\_03_WorkBuddy\workbuddy-switch\node_modules'
 *   node crates/buddy-switch-core/src/modules/fusion_supply_auth/export_presets.cjs
 *
 * 可选第二参数覆盖上游快照根目录（默认指向会话分析目录里的固定 SHA 快照）。
 *
 * 模式：
 *   （默认） 真实加载上游 20 个主预设数组 + mcpPresets + workbuddyChatPresets，
 *            做内置断言（20 主数组 / 2235 跨 App 记录 / 183 去重 name / claude=153 /
 *            codex=151 / workbuddy=152 / mcp=5 / chat=73），规范化为 canonical JSON
 *            （对象键递归字典序、数组顺序保留、无空白紧凑 UTF-8），逐 App 计算 SHA-256，
 *            写出同目录 `presets_golden.json`。
 *   `--check` 重新计算并比对磁盘 `presets_golden.json` 的全部哈希与计数；不一致则非零退出。
 *
 * 实现方法复用 `analysis/count_presets3.cjs`：用本仓 node_modules 的 TypeScript 编译器把
 * 上游 TS 模块转 CommonJS 后求值；`zod` / `smol-toml` 用最小 stub 替换，避免外部依赖。
 *
 * 注意：上游快照里 `universalProviderPresets.ts`（NewAPI / 自定义网关）是跨应用共享数组，
 * 不属于任何单一 AppType；`agy`（Antigravity）在本快照里没有独立预设数组（型号选项在
 * `agyPresetModels.ts`），故 20 个数组 = 19 个规范 App + 1 个跨应用共享数组。
 */
'use strict';

const fs = require('fs');
const path = require('path');
const Module = require('module');
const crypto = require('crypto');

const REPO_ROOT = 'D:/_03_WorkBuddy/workbuddy-switch';
const DEFAULT_UPSTREAM =
  'C:/Users/Jackey/AppData/Local/Doubao/User Data/Default/.doubao/agent_mode/workspace/.sessions/38412532716016421/agents/m_0cLyf5Gptlm/analysis/upstream/cc-switch-c4c6674d';
const UPSTREAM_COMMIT = 'c4c6674d53fcbe511d9880bd089f2ee062ab169a';
const GOLDEN_NAME = 'presets_golden.json';

// 主数组描述：[源 TS 文件, 导出符号名, 规范 app_id, 说明]
const MAIN_ARRAYS = [
  ['claudeDesktopProviderPresets.ts', 'claudeDesktopProviderPresets', 'claude-desktop', 'Claude Desktop'],
  ['claudeProviderPresets.ts', 'providerPresets', 'claude', 'Claude Code'],
  ['codebuddyProviderPresets.ts', 'codebuddyProviderPresets', 'codebuddy', 'CodeBuddy'],
  ['codexProviderPresets.ts', 'codexProviderPresets', 'codex', 'Codex'],
  ['copilotProviderPresets.ts', 'copilotProviderPresets', 'copilot', 'Copilot CLI'],
  ['dshProviderPresets.ts', 'dshProviderPresets', 'dsh', 'DeepSeek Harness'],
  ['geminiProviderPresets.ts', 'geminiProviderPresets', 'gemini', 'Gemini CLI'],
  ['grokBuildProviderPresets.ts', 'grokBuildProviderPresets', 'grokbuild', 'Grok Build'],
  ['hermesProviderPresets.ts', 'hermesProviderPresets', 'hermes', 'Hermes'],
  ['kimiProviderPresets.ts', 'kimiProviderPresets', 'kimi', 'Kimi Code'],
  ['mcodeProviderPresets.ts', 'mcodeProviderPresets', 'mcode', 'MiniMax Code'],
  ['ompProviderPresets.ts', 'ompProviderPresets', 'omp', 'Oh My Pi'],
  ['openclawProviderPresets.ts', 'openclawProviderPresets', 'openclaw', 'OpenClaw'],
  ['opencodeProviderPresets.ts', 'opencodeProviderPresets', 'opencode', 'OpenCode'],
  ['piProviderPresets.ts', 'piProviderPresets', 'pi', 'Pi'],
  ['qoderProviderPresets.ts', 'qoderProviderPresets', 'qoder', 'Qoder'],
  ['stepcodeProviderPresets.ts', 'stepcodeProviderPresets', 'stepcode', 'StepCode'],
  ['universalProviderPresets.ts', 'universalProviderPresets', 'universal', '跨应用共享（NewAPI / 自定义网关）'],
  ['workbuddyProviderPresets.ts', 'workbuddyProviderPresets', 'workbuddy', 'WorkBuddy'],
  ['zcodeProviderPresets.ts', 'zcodeProviderPresets', 'zcode', 'ZCode'],
];

// 校验点（来自已校验事实库，禁止篡改凑数）。
const EXPECT = {
  main_arrays: 20,
  total_main_records: 2235,
  unique_main_names: 183,
  per_app: { claude: 153, codex: 151, workbuddy: 152 },
  mcp_presets: 5,
  workbuddy_chat_presets: 73,
};

// ---------------------------------------------------------------------------
// 最小 stub：zod / smol-toml 在上游预设求值里只被调用构造/解析，返回占位即可。
// ---------------------------------------------------------------------------
const zodStub = new Proxy(function () { return zodStub; }, {
  get: (t, k) => {
    if (k === 'object' || k === 'string' || k === 'number' || k === 'boolean' ||
      k === 'array' || k === 'enum' || k === 'union' || k === 'literal' || k ===
      'record' || k === 'optional' || k === 'any' || k === 'unknown') {
      return (...args) => zodStub;
    }
    return (...args) => zodStub;
  },
  apply: () => zodStub,
});
const zodObj = new Proxy({}, { get: (t, k) => (...args) => zodStub });

function installLoaders(upstream) {
  const origLoad = Module._load;
  Module._load = function (request, parent, isMain) {
    if (request === 'zod') return { z: zodObj };
    if (request === 'smol-toml') return { parse: () => ({}), stringify: () => '' };
    return origLoad.call(this, request, parent, isMain);
  };

  const origResolve = Module._resolveFilename;
  Module._resolveFilename = function (request, parent, isMain, options) {
    if (request.startsWith('@/')) {
      const mapped = path.join(upstream, 'src', request.slice(2));
      try { return origResolve.call(this, mapped, parent, isMain, options); }
      catch (e) { return origResolve.call(this, mapped + '.ts', parent, isMain, options); }
    }
    if (!request.startsWith('.') && !path.isAbsolute(request)) {
      try { return origResolve.call(this, request, parent, isMain, options); }
      catch (e) {
        const fakeParent = { ...parent, paths: [REPO_ROOT + '/node_modules', ...Module._nodeModulePaths(REPO_ROOT)] };
        return origResolve.call(this, request, fakeParent, isMain, options);
      }
    }
    return origResolve.call(this, request, parent, isMain, options);
  };

  const ts = require('typescript');
  require.extensions['.ts'] = function (mod, filename) {
    const src = fs.readFileSync(filename, 'utf8');
    const out = ts.transpileModule(src, {
      compilerOptions: {
        module: ts.ModuleKind.CommonJS,
        target: ts.ScriptTarget.ES2022,
        esModuleInterop: true,
        jsx: ts.JsxEmit.ReactJSX,
      },
    });
    mod._compile(out.outputText, filename);
  };
  require.extensions['.tsx'] = require.extensions['.ts'];
  for (const ext of ['.svg', '.png', '.webp', '.jpg', '.ico']) {
    require.extensions[ext] = (mod, filename) => { mod.exports = path.basename(filename); };
  }
}

// ---------------------------------------------------------------------------
// 规范化：递归深拷贝为纯 JSON（剔除函数 / undefined / Symbol），并产出 canonical 字符串。
// ---------------------------------------------------------------------------
function plainClone(value) {
  if (value === null || value === undefined) return null;
  if (typeof value === 'function' || typeof value === 'symbol') return null;
  if (Array.isArray(value)) return value.map(plainClone);
  if (typeof value === 'object') {
    const out = {};
    for (const k of Object.keys(value)) {
      const v = plainClone(value[k]);
      if (v !== undefined) out[k] = v;
    }
    return out;
  }
  return value;
}

function canon(value) {
  if (Array.isArray(value)) return '[' + value.map(canon).join(',') + ']';
  if (value !== null && typeof value === 'object') {
    const keys = Object.keys(value).sort();
    return '{' + keys.map(k => JSON.stringify(k) + ':' + canon(value[k])).join(',') + '}';
  }
  if (value === null) return 'null';
  if (typeof value === 'string') return JSON.stringify(value);
  return String(value);
}

function sha256Hex(bytes) {
  return crypto.createHash('sha256').update(bytes).digest('hex');
}

function sha256Json(value) {
  return sha256Hex(Buffer.from(canon(value), 'utf8'));
}

function fail(msg) {
  console.error('FAIL: ' + msg);
  process.exit(1);
}

function loadArrays(upstream) {
  installLoaders(upstream);
  const cfgDir = path.join(upstream, 'src', 'config');
  const apps = [];
  const errors = {};

  for (const [file, exportName, appId, label] of MAIN_ARRAYS) {
    try {
      const m = require(path.join(cfgDir, file));
      const arr = m[exportName];
      if (!Array.isArray(arr)) {
        errors[file] = 'export ' + exportName + ' 不是数组';
        continue;
      }
      const presets = arr.map(plainClone);
      apps.push({
        app_id: appId,
        export_name: exportName,
        source_file: 'src/config/' + file,
        label,
        count: presets.length,
        presets_sha256: sha256Json(presets),
        presets,
      });
    } catch (e) {
      errors[file] = String(e && e.message ? e.message : e).slice(0, 300);
    }
  }

  let mcp = { count: 0, presets: [], presets_sha256: '', source_file: 'src/config/mcpPresets.ts' };
  let chat = { count: 0, presets: [], presets_sha256: '', source_file: 'src/config/workbuddyChatPresets.ts' };
  try {
    const m = require(path.join(cfgDir, 'mcpPresets.ts'));
    mcp.presets = (m.mcpPresets || []).map(plainClone);
    mcp.count = mcp.presets.length;
    mcp.presets_sha256 = sha256Json(mcp.presets);
  } catch (e) { errors.mcp = String(e && e.message ? e.message : e).slice(0, 200); }
  try {
    const m = require(path.join(cfgDir, 'workbuddyChatPresets.ts'));
    chat.presets = (m.workbuddyChatPresets || []).map(plainClone);
    chat.count = chat.presets.length;
    chat.presets_sha256 = sha256Json(chat.presets);
  } catch (e) { errors.chat = String(e && e.message ? e.message : e).slice(0, 200); }

  if (Object.keys(errors).length) {
    fail('上游模块加载失败：' + JSON.stringify(errors, null, 2));
  }
  return { apps, mcp, chat };
}

function buildManifest(data) {
  const total = data.apps.reduce((s, a) => s + a.count, 0);
  const nameSet = new Set();
  for (const a of data.apps) {
    for (const p of a.presets) {
      const nm = p.name || p.id || '?';
      nameSet.add(nm);
    }
  }

  const apps = data.apps.map(a => ({
    app_id: a.app_id,
    export_name: a.export_name,
    source_file: a.source_file,
    label: a.label,
    count: a.count,
    presets_sha256: a.presets_sha256,
    presets: a.presets,
  }));

  const manifest = {
    schema_version: 1,
    upstream_repo: 'cc-switch',
    upstream_commit: UPSTREAM_COMMIT,
    canonicalization: 'utf8-sorted-keys-no-ws',
    total_main_records: total,
    unique_main_names: nameSet.size,
    apps,
    mcp_presets: {
      source_file: data.mcp.source_file,
      count: data.mcp.count,
      presets_sha256: data.mcp.presets_sha256,
      presets: data.mcp.presets,
    },
    workbuddy_chat_presets: {
      source_file: data.chat.source_file,
      count: data.chat.count,
      presets_sha256: data.chat.presets_sha256,
      presets: data.chat.presets,
    },
  };
  manifest.manifest_sha256 = sha256Json(withoutManifestHash(manifest));
  return manifest;
}

function withoutManifestHash(manifest) {
  const { manifest_sha256: _omit, ...rest } = manifest;
  return rest;
}

function assertFacts(manifest) {
  if (manifest.apps.length !== EXPECT.main_arrays) {
    fail(`主数组个数 ${manifest.apps.length} != ${EXPECT.main_arrays}`);
  }
  if (manifest.total_main_records !== EXPECT.total_main_records) {
    fail(`跨 App 记录数 ${manifest.total_main_records} != ${EXPECT.total_main_records}`);
  }
  if (manifest.unique_main_names !== EXPECT.unique_main_names) {
    fail(`去重 name 数 ${manifest.unique_main_names} != ${EXPECT.unique_main_names}`);
  }
  for (const [app, want] of Object.entries(EXPECT.per_app)) {
    const got = manifest.apps.find(a => a.app_id === app);
    if (!got) fail(`缺少 app 数组 ${app}`);
    if (got.count !== want) fail(`app ${app} 记录 ${got.count} != ${want}`);
  }
  if (manifest.mcp_presets.count !== EXPECT.mcp_presets) {
    fail(`mcpPresets ${manifest.mcp_presets.count} != ${EXPECT.mcp_presets}`);
  }
  if (manifest.workbuddy_chat_presets.count !== EXPECT.workbuddy_chat_presets) {
    fail(`workbuddyChatPresets ${manifest.workbuddy_chat_presets.count} != ${EXPECT.workbuddy_chat_presets}`);
  }
}

function main() {
  const args = process.argv.slice(2);
  const checkOnly = args.includes('--check');
  const upstream = args.find(a => !a.startsWith('--')) || DEFAULT_UPSTREAM;

  const data = loadArrays(upstream);
  const manifest = buildManifest(data);
  assertFacts(manifest);

  const goldenPath = path.join(__dirname, GOLDEN_NAME);

  if (checkOnly) {
    if (!fs.existsSync(goldenPath)) fail('golden 文件不存在：' + goldenPath);
    const disk = JSON.parse(fs.readFileSync(goldenPath, 'utf8'));
    let problems = [];
    if (disk.total_main_records !== manifest.total_main_records) problems.push(`total ${disk.total_main_records} != ${manifest.total_main_records}`);
    if (disk.unique_main_names !== manifest.unique_main_names) problems.push(`unique ${disk.unique_main_names} != ${manifest.unique_main_names}`);
    if (disk.mcp_presets.count !== manifest.mcp_presets.count) problems.push(`mcp ${disk.mcp_presets.count} != ${manifest.mcp_presets.count}`);
    if (disk.workbuddy_chat_presets.count !== manifest.workbuddy_chat_presets.count) problems.push(`chat ${disk.workbuddy_chat_presets.count} != ${manifest.workbuddy_chat_presets.count}`);
    if (disk.manifest_sha256 !== manifest.manifest_sha256) problems.push(`manifest_sha256 不一致`);
    const diskApps = new Map(disk.apps.map(a => [a.app_id, a]));
    for (const a of manifest.apps) {
      const d = diskApps.get(a.app_id);
      if (!d) { problems.push(`磁盘缺少 app ${a.app_id}`); continue; }
      if (d.count !== a.count) problems.push(`${a.app_id} count ${d.count} != ${a.count}`);
      if (d.presets_sha256 !== a.presets_sha256) problems.push(`${a.app_id} presets_sha256 不一致`);
    }
    if (disk.mcp_presets.presets_sha256 !== manifest.mcp_presets.presets_sha256) problems.push('mcp presets_sha256 不一致');
    if (disk.workbuddy_chat_presets.presets_sha256 !== manifest.workbuddy_chat_presets.presets_sha256) problems.push('chat presets_sha256 不一致');
    if (problems.length) {
      fail('对拍失败：' + problems.join('; '));
    }
    console.log('OK: golden 对拍一致（' + manifest.total_main_records + ' 条主记录 / ' + manifest.unique_main_names + ' 去重 / mcp=' + manifest.mcp_presets.count + ' / chat=' + manifest.workbuddy_chat_presets.count + '）');
    return;
  }

  const canonical = canon(manifest);
  fs.writeFileSync(goldenPath, canonical, 'utf8');
  console.log(`OK: 写出 ${goldenPath}`);
  console.log(`  主记录 ${manifest.total_main_records} / 去重 ${manifest.unique_main_names} / mcp ${manifest.mcp_presets.count} / chat ${manifest.workbuddy_chat_presets.count}`);
  console.log(`  manifest_sha256=${manifest.manifest_sha256}`);
}

main();
