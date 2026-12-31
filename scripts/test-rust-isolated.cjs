#!/usr/bin/env node
"use strict";

// Cargo 也在临时 HOME 编译（含 rustdoc）；每个实际测试二进制再取一份独立的空目录。
// 这是路径及环境隔离，不是 OS 沙箱。真机/钥匙串用例不在此入口运行。
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");

const system = ["SystemRoot", "WINDIR", "SystemDrive", "USERNAME", "USERDOMAIN", "COMPUTERNAME", "COMSPEC", "PATHEXT", "LANG", "LC_ALL", "TZ"];
const build = [
  "PATH", "OS", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432",
  "INCLUDE", "LIB", "LIBPATH", "VCToolsInstallDir", "WindowsSdkDir", "VCINSTALLDIR", "VSINSTALLDIR", "VSCMD_ARG_TGT_ARCH", "VSCMD_ARG_HOST_ARCH",
  "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN", "CARGO_TARGET_DIR", "CARGO_BUILD_JOBS", "CARGO_NET_OFFLINE", "CARGO_TERM_COLOR",
  "RUSTFLAGS", "RUSTDOCFLAGS", "CC", "CXX", "AR", "CFLAGS", "CXXFLAGS", "SDKROOT", "MACOSX_DEPLOYMENT_TARGET", "PKG_CONFIG_PATH",
  "OPENSSL_NO_VENDOR", "OPENSSL_STATIC", "OPENSSL_DIR", "OPENSSL_LIB_DIR", "OPENSSL_INCLUDE_DIR", "VCPKG_ROOT", "CI",
];

function environment(root, compiling) {
  const env = {};
  for (const key of compiling ? system.concat(build) : system) {
    if (process.env[key] !== undefined) env[key] = process.env[key];
  }
  if (compiling) {
    env.CARGO_HOME ||= path.join(os.homedir(), ".cargo");
    env.RUSTUP_HOME ||= path.join(os.homedir(), ".rustup");
  } else if (process.platform === "win32") {
    const bin = path.join(env.SystemRoot, "System32");
    env.PATH = [bin, env.SystemRoot, path.join(bin, "WindowsPowerShell", "v1.0")].join(path.delimiter);
  } else {
    env.PATH = "/usr/bin:/bin:/usr/sbin:/sbin";
  }
  // 夹具需要 Node，但不应为此把宿主 PATH（含真实客户端）带回测试进程。
  if (!compiling) env.BUDDY_SWITCH_TEST_NODE = process.execPath;
  for (const [key, dir] of Object.entries({
    HOME: ".", USERPROFILE: ".", BUDDY_SWITCH_HOME: ".", APPDATA: "AppData/Roaming", LOCALAPPDATA: "AppData/Local",
    XDG_CONFIG_HOME: ".config", XDG_DATA_HOME: ".local/share", XDG_CACHE_HOME: ".cache", XDG_STATE_HOME: ".local/state",
    TEMP: "tmp", TMP: "tmp", TMPDIR: "tmp",
  })) {
    env[key] = path.join(root, dir);
    fs.mkdirSync(env[key], { recursive: true, mode: 0o700 });
  }
  env.BUDDY_SWITCH_KEY_STORE = "file";
  env.RUST_TEST_THREADS = "1";
  return env;
}

function run(args) {
  const runner = args[0] === "--runner";
  if (args.some((arg, i) => /^(--ignored|--include-ignored|--test-threads)(=|$)/.test(arg) &&
      arg !== "--test-threads=1" && !(arg === "--test-threads" && args[i + 1] === "1"))) {
    throw new Error("隔离入口只运行非忽略用例，且必须使用单线程");
  }
  const base = fs.realpathSync(os.tmpdir());
  const root = fs.mkdtempSync(path.join(base, "bs-"));
  try {
    const env = environment(root, !runner);
    let command;
    if (runner) {
      command = args.slice(1);
    } else {
      if (args.some((arg) => /^(--target|--config)(=|$)/.test(arg))) {
        throw new Error("本脚本仅支持本机目标和内置 runner");
      }
      const version = spawnSync("rustc", ["-vV"], { env, encoding: "utf8" });
      const host = /^host: ([\w-]+)\s*$/m.exec(version.stdout || "")?.[1];
      if (version.status !== 0 || !host) throw version.error || new Error("无法确定 Rust 本机目标");
      const spec = JSON.stringify([process.execPath, __filename, "--runner"]);
      command = ["cargo", "--config", `target.${host}.runner=${spec}`, "test", ...args];
    }
    const result = spawnSync(command[0], command.slice(1), { env, stdio: "inherit" });
    if (result.error) throw result.error;
    return result.status ?? 1;
  } finally {
    // 只清理由本次 mkdtemp 创立、仍位于原父目录的实体目录。
    if (path.dirname(root) !== base || fs.realpathSync(root) !== root || fs.lstatSync(root).isSymbolicLink()) {
      throw new Error("临时测试根发生变化，已停止清理");
    }
    fs.rmSync(root, { recursive: true, maxRetries: 3 });
  }
}

if (require.main === module) process.exitCode = run(process.argv.slice(2));
module.exports = { run, environment };
