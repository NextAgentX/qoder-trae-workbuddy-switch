import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const cwd = fileURLToPath(new URL('../', import.meta.url));
const read = (name) => JSON.parse(readFileSync(resolve(cwd, name), 'utf8'));
const version = read('package.json').version;
const bundled = 'src/data/release-notes.json';
const check = (name) => {
  const notes = read(name);
  const text = (s) => typeof s === 'string' && s.trim() && [...s].length <= 400;
  if (notes.version !== version || !(notes.breaking?.some(b => text(b.title)) ||
      notes.sections?.some(s => text(s.title) && s.items?.some(text)))) {
    throw new Error(`版本说明未匹配 ${version} 或缺少正文`);
  }
};

if (process.argv.includes('--check')) {
  check(bundled);
} else {
  if (execFileSync('git', ['rev-parse', '--is-shallow-repository'], { cwd, encoding: 'utf8' }).trim() !== 'false') {
    throw new Error('生成版本说明需要完整历史与标签');
  }
  // 生成器允许降级且退出码仍是 0，必须从空目录验证新产物，避免复用旧说明。
  const dir = mkdtempSync(join(cwd, 'release-notes-'));
  try {
    const json = join(dir, 'release-notes.json');
    const md = join(dir, 'release-notes.md');
    execFileSync(process.execPath, ['scripts/gen-release-notes.mjs', '--tag', `v${version}`, '--json', json, '--out', md],
      { cwd, stdio: 'inherit' });
    check(json);
    if (!readFileSync(md, 'utf8').trim()) throw new Error('版本正文为空');
    copyFileSync(json, join(cwd, bundled));
    if (process.argv.includes('--markdown')) copyFileSync(md, join(cwd, 'release-notes.md'));
  } finally {
    rmSync(dir, { recursive: true });
  }
}
