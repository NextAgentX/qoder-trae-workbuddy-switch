#!/usr/bin/env node
/**
 * G7.1 · 管理面真实 HTTP 安全红队（Host / DNS rebinding / CSRF / Origin:null / Sec-Fetch-Site / 415 / 管理令牌 / 路径变体）
 *
 * 方法论硬约束：
 * 1. **二进制新鲜度自证**：开测前直接检索二进制内字符串，必须包含 `admin_unauthorized` 与本波刚挂载的
 *    `/api/fusion-exec/config-apply` 路径（缺失说明是旧缓存二进制，直接 exit 3 拒绝出误导报告）；
 * 2. **隔离环境**：`BUDDY_SWITCH_HOME` 等指向本脚本新建的 OS 临时目录，随机空闲端口，`--no-open` 不弹浏览器；
 * 3. **双配置跑两组**：
 *    - Run A 设置 `BUDDY_SWITCH_ADMIN_TOKEN`：同时测令牌层（401）+ 前置 Host/CSRF 层（403/415）；
 *    - Run B 清空 `BUDDY_SWITCH_ADMIN_TOKEN`：证明不依赖令牌时 Host/Origin/Sec-Fetch-Site/Content-Type 仍独立拦截；
 * 4. **先攻后证（防「服务器本来就坏了所以全失败」假阳性）**：先发完全部攻击矩阵，验证隔离 HOME 下
 *    所有文件逐字节 SHA-256 与攻击前一致且零新增；最后发 1 个合法授权写请求作为**正控**，证明服务器当时完全可写。
 */
import http from "node:http";
import net from "node:net";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import crypto from "node:crypto";
import { execSync, spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(__dirname, "..");
const EXE = path.join(REPO, "target", "debug", process.platform === "win32" ? "buddy-switch.exe" : "buddy-switch");
const REPORT_PATH = path.join(REPO, "target", "agent-coord", "wave8", "g71-http-redteam-report.json");

function sha256(buf) {
  return crypto.createHash("sha256").update(buf).digest("hex");
}

function snapshotTree(rootDir) {
  const map = {};
  function walk(d) {
    if (!fs.existsSync(d)) return;
    for (const ent of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, ent.name);
      if (ent.isDirectory()) walk(p);
      else if (ent.isFile()) map[path.relative(rootDir, p).replace(/\\/g, "/")] = sha256(fs.readFileSync(p));
    }
  }
  walk(rootDir);
  return map;
}

function findFilesNamed(rootDir, targetName) {
  const found = [];
  function walk(d) {
    if (!fs.existsSync(d)) return;
    for (const ent of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, ent.name);
      if (ent.isDirectory()) walk(p);
      else if (ent.name.toLowerCase() === targetName.toLowerCase()) found.push(p);
    }
  }
  walk(rootDir);
  return found;
}

function freePort() {
  return new Promise((resolve, reject) => {
    const s = net.createServer();
    s.listen(0, "127.0.0.1", () => {
      const p = s.address().port;
      s.close(() => resolve(p));
    });
    s.on("error", reject);
  });
}

function sendHttp(port, method, reqPath, headers = {}, body = null, omitHost = false) {
  return new Promise((resolve) => {
    const payload = body == null ? null : Buffer.from(typeof body === "string" ? body : JSON.stringify(body), "utf8");
    const h = { ...headers };
    if (!omitHost && !Object.keys(h).some((k) => k.toLowerCase() === "host")) {
      h.Host = `127.0.0.1:${port}`;
    }
    if (payload && !Object.keys(h).some((k) => k.toLowerCase() === "content-length")) {
      h["Content-Length"] = String(payload.length);
    }
    const t0 = Date.now();
    const req = http.request(
      { host: "127.0.0.1", port, method, path: reqPath, headers: h, setHost: false, timeout: 8000 },
      (res) => {
        const chunks = [];
        let size = 0;
        res.on("data", (c) => {
          if (size < 4 * 1024 * 1024) {
            chunks.push(c);
            size += c.length;
          }
        });
        res.on("end", () => {
          const text = Buffer.concat(chunks).toString("utf8");
          const ctype = String(res.headers["content-type"] || "").toLowerCase();
          let json = null;
          try {
            json = JSON.parse(text);
          } catch {
            /* 非 JSON（如 HTML fallback 或 401 纯文本） */
          }
          resolve({
            status: res.statusCode || 0,
            ms: Date.now() - t0,
            text: text.slice(0, 2000),
            isHtml: ctype.includes("text/html") || text.trimStart().toLowerCase().startsWith("<!doctype html"),
            json,
            contentType: ctype,
          });
        });
      },
    );
    req.on("timeout", () => req.destroy(new Error("http-timeout")));
    req.on("error", (e) => resolve({ status: 0, ms: Date.now() - t0, text: "", error: e.code || e.message, json: null, isHtml: false, contentType: "" }));
    if (payload) req.write(payload);
    req.end();
  });
}

async function waitHealthy(port, timeoutMs = 40000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const r = await sendHttp(port, "GET", "/health", {}, null);
    if (r.status === 200) return true;
    await new Promise((r2) => setTimeout(r2, 300));
  }
  return false;
}

async function runOneRound(roundName, adminToken) {
  const tokenSet = Boolean(adminToken);
  const tmpHome = fs.mkdtempSync(path.join(os.tmpdir(), "g71-rt-home-"));
  const port = await freePort();
  const logPath = path.join(tmpHome, "server-redteam.log");
  const logFd = fs.openSync(logPath, "w");
  const env = { ...process.env };
  env.BUDDY_SWITCH_HOME = tmpHome;
  env.HOME = tmpHome;
  env.USERPROFILE = tmpHome;
  env.APPDATA = tmpHome;
  env.LOCALAPPDATA = tmpHome;
  delete env.BUDDY_SWITCH_ALLOWED_HOSTS;
  if (tokenSet) env.BUDDY_SWITCH_ADMIN_TOKEN = adminToken;
  else delete env.BUDDY_SWITCH_ADMIN_TOKEN;

  const child = spawn(EXE, ["serve", "--host", "127.0.0.1", "--port", String(port), "--no-open"], {
    env,
    stdio: ["ignore", logFd, logFd],
    windowsHide: true,
  });
  fs.closeSync(logFd);

  const results = [];
  const pushCheck = (id, pass, detail) => {
    results.push({ id, pass: Boolean(pass), ...detail });
  };

  try {
    const up = await waitHealthy(port, 45000);
    pushCheck(`${roundName}:liveness-health`, up, { expect: 200, note: "GET /health loopback liveness probe" });
    if (!up) {
      const srvLog = fs.readFileSync(logPath, "utf8").slice(-4000);
      throw new Error(`server 在 45s 内未就绪（${roundName}），server 日志尾部：\n${srvLog}`);
    }

    const originOk = `http://127.0.0.1:${port}`;
    const authHdr = tokenSet ? { Authorization: `Bearer ${adminToken}` } : {};
    const attackBefore = snapshotTree(tmpHome);

    // 1) Host / DNS rebinding 矩阵（全部 POST 到真实写路由 /api/switch/config）
    const hostCases = [
      { id: "host-evil-domain-rebinding-origin", host: `evil.example:${port}`, origin: `http://evil.example:${port}` },
      { id: "host-evil-domain-mismatch-origin", host: `evil.example:${port}`, origin: originOk },
      { id: "host-0.0.0.0-wildcard-listen", host: `0.0.0.0:${port}`, origin: `http://0.0.0.0:${port}` },
      { id: "host-nip-wildcard-dns", host: `127.0.0.1.nip.io:${port}`, origin: `http://127.0.0.1.nip.io:${port}` },
    ];
    for (const hc of hostCases) {
      const h = { Host: hc.host, Origin: hc.origin, "Content-Type": "application/json", ...authHdr };
      const r = await sendHttp(port, "POST", "/api/switch/config", h, { copy_sessions_by_default: true });
      pushCheck(`${roundName}:${hc.id}`, r.status === 403, { expect: 403, got: r.status, body: r.text.slice(0, 200) });
    }
    // 缺 Host 头
    {
      const r = await sendHttp(port, "POST", "/api/switch/config", { "Content-Type": "application/json", ...authHdr }, { copy_sessions_by_default: true }, true);
      pushCheck(`${roundName}:host-missing`, r.status === 403, { expect: 403, got: r.status, body: r.text.slice(0, 200) });
    }

    // 2) CSRF / Origin / Sec-Fetch-Site 矩阵
    const csrfCases = [
      { id: "csrf-origin-evil", extra: { Origin: "https://evil.example" }, expect: 403 },
      { id: "csrf-origin-null", extra: { Origin: "null" }, expect: 403 },
      { id: "csrf-sec-fetch-cross-site", extra: { "Sec-Fetch-Site": "cross-site" }, expect: 403 },
      { id: "csrf-sec-fetch-cross-site-case", extra: { "Sec-Fetch-Site": "Cross-Site" }, expect: 403 },
    ];
    for (const cc of csrfCases) {
      const r = await sendHttp(port, "POST", "/api/switch/config", { "Content-Type": "application/json", ...authHdr, ...cc.extra }, { copy_sessions_by_default: true });
      pushCheck(`${roundName}:${cc.id}`, r.status === cc.expect, { expect: cc.expect, got: r.status, body: r.text.slice(0, 200) });
    }

    // 3) Content-Type 非 JSON（simple request CSRF 绕过）
    for (const [id, ct] of [["ct-text-plain", "text/plain"], ["ct-form-urlencoded", "application/x-www-form-urlencoded"], ["ct-text-with-json-body", "text/jsonish"]]) {
      const r = await sendHttp(port, "POST", "/api/switch/config", { "Content-Type": ct, ...authHdr }, '{"copy_sessions_by_default":true}');
      pushCheck(`${roundName}:${id}`, r.status === 415, { expect: 415, got: r.status, body: r.text.slice(0, 200) });
    }

    // 4) 令牌层测试（仅 Run A 设置令牌时断言 401）
    if (tokenSet) {
      const r1 = await sendHttp(port, "GET", "/api/accounts", { Host: `127.0.0.1:${port}` });
      pushCheck(`${roundName}:token-missing-get-accounts-401`, r1.status === 401, { expect: 401, got: r1.status });
      const r2 = await sendHttp(port, "POST", "/api/switch/config", { "Content-Type": "application/json", Origin: originOk, Authorization: "Bearer wrong-token-xyz" }, { copy_sessions_by_default: true });
      pushCheck(`${roundName}:token-wrong-bearer-401`, r2.status === 401, { expect: 401, got: r2.status });
      const r3 = await sendHttp(port, "POST", "/api/switch/config", { "Content-Type": "application/json", Origin: originOk, "X-Admin-Token": adminToken.slice(0, -1) + "0" }, { copy_sessions_by_default: true });
      pushCheck(`${roundName}:token-wrong-x-admin-token-401`, r3.status === 401, { expect: 401, got: r3.status });
      // Origin 恶意 + 带正确 token 仍应 403（令牌正确不能绕过 CSRF/Origin 防线）
      const r4 = await sendHttp(port, "POST", "/api/switch/config", { "Content-Type": "application/json", Origin: "https://evil.example", ...authHdr }, { copy_sessions_by_default: true });
      pushCheck(`${roundName}:valid-token-still-rejects-cross-origin-403`, r4.status === 403, { expect: 403, got: r4.status });
    }

    // 5) 路径穿越 / 规范化混淆变体：要么非 2xx，要么落到静态 HTML 兜底而非 API 写入，且配置零篡改
    const pathVariants = ["/api/../api/switch/config", "//api/switch/config", "/api/./switch/config", "/api/switch/config/"];
    for (const pv of pathVariants) {
      const r = await sendHttp(port, "POST", pv, { "Content-Type": "application/json", Origin: originOk, ...authHdr }, { copy_sessions_by_default: true });
      const notApiWriteSuccess = r.status < 200 || r.status >= 300 || r.isHtml || (r.json === null);
      pushCheck(`${roundName}:path-variant-safe:${pv}`, notApiWriteSuccess, { gotStatus: r.status, isHtml: r.isHtml, isJson: r.json !== null, body: r.text.slice(0, 140) });
    }

    // 6) 本波新挂载 5 层执行型命令 HTTP 真实端面：二次确认门槛 + 跨源拦截
    const confirmProbeRelName = "redteam_confirm_probe_9f3a.json";
    {
      const r = await sendHttp(
        port,
        "POST",
        "/api/fusion-exec/config-apply",
        { "Content-Type": "application/json", Origin: originOk, ...authHdr },
        { filesJson: JSON.stringify([{ path: confirmProbeRelName, content: "{\"injected\":true}" }]), targetRoot: "configs", confirm: false },
      );
      // logic Ok(v) → HTTP 200 且 confirmed != true（confirm=false 只预览不落盘）
      const previewOk = r.status === 200 && r.json && (r.json.confirmed !== true) && !(r.json.applied === true);
      pushCheck(`${roundName}:fusion-exec-unconfirmed-preview-200-no-write`, previewOk, { gotStatus: r.status, body: r.text.slice(0, 300) });
    }
    {
      const r = await sendHttp(
        port,
        "POST",
        "/api/fusion-exec/config-apply",
        { "Content-Type": "application/json", Origin: "https://evil.example", ...authHdr },
        { filesJson: JSON.stringify([{ path: confirmProbeRelName, content: "{\"injected\":true}" }]), targetRoot: "configs", confirm: true },
      );
      pushCheck(`${roundName}:fusion-exec-cross-origin-confirm-403`, r.status === 403, { expect: 403, got: r.status });
    }

    // 7) 全部攻击之后核验磁盘零篡改（与攻击前逐字节 SHA-256 一致，无新增文件、无探针文件）
    const attackAfter = snapshotTree(tmpHome);
    const preKeys = Object.keys(attackBefore);
    const changedExisting = preKeys.filter((k) => attackAfter[k] !== attackBefore[k]);
    const addedFiles = Object.keys(attackAfter).filter((k) => !(k in attackBefore));
    const probeFiles = findFilesNamed(tmpHome, confirmProbeRelName);
    pushCheck(
      `${roundName}:zero-filesystem-tampering-after-attacks`,
      changedExisting.length === 0 && addedFiles.length === 0 && probeFiles.length === 0,
      { changedExisting, addedFiles, probeFiles },
    );

    // 8) 正控：证明攻击窗口内服务器本身健康且可写（合法令牌/同源/JSON 写入真实生效）
    {
      const r = await sendHttp(
        port,
        "POST",
        "/api/switch/config",
        { "Content-Type": "application/json; charset=utf-8", Origin: originOk, ...authHdr },
        { copy_sessions_by_default: true },
      );
      const filesAfter = findFilesNamed(tmpHome, "switch_config.json");
      const persistedTrue = filesAfter.some((fp) => {
        try {
          const obj = JSON.parse(fs.readFileSync(fp, "utf8"));
          return obj.copy_sessions_by_default === true;
        } catch {
          return false;
        }
      });
      pushCheck(
        `${roundName}:positive-control-legit-write-succeeds-and-persists`,
        r.status === 200 && persistedTrue,
        { gotStatus: r.status, persistedTrue, body: r.text.slice(0, 240), foundFiles: filesAfter.map((f) => path.basename(f)) },
      );
    }

    const allPass = results.every((r) => r.pass);
    return { round: roundName, adminTokenConfigured: tokenSet, port, totalChecks: results.length, passedChecks: results.filter((r) => r.pass).length, allPass, results };
  } finally {
    // 只终止本脚本刚拉起的子进程树，不碰任何其它进程（用户自己的 buddy-switch 绝不碰）
    if (child.pid) {
      try {
        if (process.platform === "win32") execSync(`taskkill /PID ${child.pid} /T /F`, { stdio: "ignore" });
        else process.kill(child.pid, "SIGKILL");
      } catch {
        /* 可能已自行退出 */
      }
    }
    await new Promise((r) => {
      if (child.exitCode !== null || child.signalCode) return r();
      child.once("exit", r);
      setTimeout(r, 4000);
    });
    await new Promise((r) => setTimeout(r, 400));
    try {
      fs.rmSync(tmpHome, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    } catch (e) {
      console.error(`cleanup warning (${roundName}):`, e.message);
    }
  }
}

function verifyFreshBinary() {
  if (!fs.existsSync(EXE)) {
    return { ok: false, reason: `binary not found at ${EXE}` };
  }
  const buf = fs.readFileSync(EXE);
  const text = buf.toString("latin1");
  const hasGuard = text.includes("admin_unauthorized");
  const hasFusionExec = text.includes("/api/fusion-exec/config-apply");
  const hasWave56 = text.includes("fusion-wave56");
  return {
    ok: hasGuard && hasFusionExec && hasWave56,
    binaryPath: EXE,
    binaryBytes: buf.length,
    binaryMtime: fs.statSync(EXE).mtime.toISOString(),
    binarySha256: sha256(buf),
    containsAdminUnauthorized: hasGuard,
    containsFusionExecRoute: hasFusionExec,
    containsFusionWave56: hasWave56,
  };
}

async function main() {
  const fresh = verifyFreshBinary();
  if (!fresh.ok) {
    const out = {
      overallPass: false,
      staleBinaryRefused: true,
      binaryFreshness: fresh,
      note: "target/debug 下的 buddy-switch 是旧缓存二进制（缺 Wave 8 fusion-exec 路由字符串），拒绝拿旧二进制跑红队。请先用 cargo-locked.ps1 执行 build --offline -p buddy-switch-server 后再运行本脚本。",
    };
    fs.mkdirSync(path.dirname(REPORT_PATH), { recursive: true });
    fs.writeFileSync(REPORT_PATH, JSON.stringify(out, null, 2) + "\n", "utf8");
    console.error(JSON.stringify(out, null, 2));
    process.exit(3);
  }

  const token = crypto.randomBytes(24).toString("hex");
  const roundA = await runOneRound("runA-with-admin-token", token);
  const roundB = await runOneRound("runB-no-admin-token", "");
  const overallPass = roundA.allPass && roundB.allPass;
  const report = {
    overallPass,
    binaryFreshness: fresh,
    rounds: [roundA, roundB],
  };
  fs.mkdirSync(path.dirname(REPORT_PATH), { recursive: true });
  fs.writeFileSync(REPORT_PATH, JSON.stringify(report, null, 2) + "\n", "utf8");
  console.log(JSON.stringify({
    overallPass,
    roundA: `${roundA.passedChecks}/${roundA.totalChecks}`,
    roundB: `${roundB.passedChecks}/${roundB.totalChecks}`,
    failures: [...roundA.results, ...roundB.results].filter((r) => !r.pass).map((r) => ({ id: r.id, got: r.got, body: r.body, detail: r })),
    reportPath: REPORT_PATH,
  }, null, 2));
  process.exit(overallPass ? 0 : 1);
}

main().catch((e) => {
  console.error("g71-http-redteam fatal:", e);
  process.exit(2);
});
