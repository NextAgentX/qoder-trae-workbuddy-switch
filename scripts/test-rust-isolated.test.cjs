"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const { spawnSync } = require("node:child_process");
const test = require("node:test");
const { run } = require("./test-rust-isolated.cjs");

test("test binaries get disposable profiles, not inherited client paths", () => {
  const host = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), "bs-fake-host-"));
  const sentinel = path.join(host, "sentinel");
  fs.writeFileSync(sentinel, "unchanged");
  try {
    const keys = ["DSH_HOME", "KIMI_CODE_HOME", "CLAUDE_CONFIG_DIR", "WORKBUDDY_CONFIG_DIR", "CC_SWITCH_CODEBUDDY_AUTH_DIR", "WSL_DISTRO_NAME", "UNKNOWN_SECRET"];
    const probe = `
      const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict');
      const env = process.env;
      for (const key of ${JSON.stringify(keys)}) assert.equal(env[key], undefined);
      assert.equal(env.BUDDY_SWITCH_KEY_STORE, 'file');
      assert.equal(env.RUST_TEST_THREADS, '1');
      assert.equal(env.BUDDY_SWITCH_TEST_NODE, process.execPath);
      for (const key of ['HOME', 'USERPROFILE', 'APPDATA', 'LOCALAPPDATA', 'XDG_DATA_HOME', 'TMPDIR']) {
        assert(fs.statSync(env[key]).isDirectory());
        assert(!path.relative(env.BUDDY_SWITCH_HOME, env[key]).startsWith('..'));
      }
      fs.writeFileSync(path.join(env.HOME, 'sentinel'), 'test');
      process.stdout.write(env.HOME);
      process.exitCode = 17;`;
    const env = { ...process.env, ...Object.fromEntries(keys.map(key => [key, host])), HOME: host, USERPROFILE: host, BUDDY_SWITCH_TEST_NODE: host };
    const result = spawnSync(process.execPath, [require.resolve("./test-rust-isolated.cjs"), "--runner", process.execPath, "-e", probe], { env, encoding: "utf8" });
    assert.equal(result.status, 17, result.stderr);
    assert.ok(result.stdout && result.stdout !== host);
    assert.equal(fs.existsSync(result.stdout), false);
    assert.equal(fs.readFileSync(sentinel, "utf8"), "unchanged");
  } finally {
    assert.equal(fs.realpathSync(host), host);
    fs.rmSync(host, { recursive: true });
  }
});

test("do not opt in to real fixtures, parallel libtest or a different runner", () => {
  for (const flag of ["--ignored", "--include-ignored", "--test-threads=2", "--config", "--target=x"]) {
    assert.throws(() => run([flag]), /隔离入口|本机目标/);
  }
});
