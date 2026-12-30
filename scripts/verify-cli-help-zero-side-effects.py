#!/usr/bin/env python3
"""COMP-27 真实编译产物 `.exe` 的 `--help` / `--json` 零副作用子进程验收（替代仅闭包内存测试）。

验证项：
1. 通过全局 `cargo-locked.ps1` 加锁编译真实 workspace 二进制 `buddy-switch-cli.exe`（`-p buddy-switch-cli`）；
2. 从该 `.exe` 自身输出的 `cli-contract-manifest` 提取全部顶层/别名/`gateway-key` 子组与嵌套节点，
   在完全隔离的临时 HOME / USERPROFILE / APPDATA / XDG_CONFIG_HOME 下以**真实操作系统子进程**逐个运行
   `--help`、`-h`、顶层 `help` 前缀（及单字命令 `help` 后缀）：
   - 退出码严格 == 0、stdout 帮助文本非空、单次执行 < 8 秒（不启动常驻服务）；
   - **每执行完一个子进程**就重算临时 HOME 与工作目录的目录树 SHA-256，必须与初始值逐字节相等；
3. `gateway-key` 全部 **29 个规范子组 + 2 个别名（`group`/`masking`）= 31 个关键字**：
   - 每个关键字 `--help` 退出码 0 且文本非空；
   - 每个关键字 `--json` 退出码 0 且输出可解析 JSON，`ok == true` 且带 `jsonContract` schema；
4. 负向与安全测试：
   - 不存在的 `gateway-key` 子组 `--json` 返回非零退出码（fail-closed）；
   - 未接入宿主业务主程序的变更型子命令（如 `gateway-key add`）以非零退出码安全关闭、磁盘树哈希 0 变化、口令参数零回显；
5. 全部结束后：无残留 `buddy-switch-cli.exe` 进程、无新增 LISTENING 监听端口。
"""
from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def tree_sha256(root: Path) -> str:
    h = hashlib.sha256()
    entries = sorted(root.rglob("*"), key=lambda p: p.relative_to(root).as_posix())
    for p in entries:
        rel = p.relative_to(root).as_posix()
        h.update(rel.encode("utf-8"))
        h.update(b"\0")
        if p.is_symlink():
            h.update(b"symlink\0" + os.readlink(p).encode("utf-8"))
        elif p.is_dir():
            h.update(b"dir\0")
        else:
            b = p.read_bytes()
            h.update(b"file\0")
            h.update(str(len(b)).encode("ascii"))
            h.update(b"\0")
            h.update(b)
        h.update(b"\n")
    return h.hexdigest()


def listening_ports() -> set[str]:
    out = subprocess.run(["netstat", "-ano", "-p", "TCP"], capture_output=True, text=True, check=False).stdout
    ports: set[str] = set()
    for line in out.splitlines():
        if "LISTENING" in line:
            parts = line.split()
            if len(parts) >= 2:
                ports.add(parts[1])
    return ports


def lingering_cli_processes(exe_name: str) -> list[str]:
    out = subprocess.run(
        ["tasklist", "/FI", f"IMAGENAME eq {exe_name}", "/FO", "CSV", "/NH"],
        capture_output=True, text=True, check=False,
    ).stdout
    lines = []
    for line in out.splitlines():
        if exe_name.lower() in line.lower() and line.strip().startswith('"'):
            lines.append(line.strip())
    return lines


def main() -> int:
    repo_root = Path(__file__).resolve().parents[1]
    work_root = repo_root / "target" / "agent-coord" / "wave8"
    work_root.mkdir(parents=True, exist_ok=True)
    lock_script = repo_root / "target" / "agent-coord" / "cargo-locked.ps1"

    # 1) 加锁构建真实二进制
    build_out = work_root / "cli-build-runner.out"
    build_err = work_root / "cli-build-runner.err"
    with build_out.open("wb") as of, build_err.open("wb") as ef:
        proc = subprocess.run(
            [
                "pwsh", "-NoProfile", "-File", str(lock_script),
                "-CargoArgs", "build --offline -p buddy-switch-cli",
                "-LockTimeoutSec", "2400", "-MinFreeMemMB", "1100",
            ],
            cwd=str(repo_root), stdout=of, stderr=ef,
        )
    build_info = {
        "exitCode": proc.returncode,
        "runnerOutTail": build_out.read_text(encoding="utf-8", errors="replace")[-800:],
    }
    if proc.returncode != 0:
        err_txt = build_err.read_text(encoding="utf-8", errors="replace")
        print("CLI build failed:", build_info, err_txt[-3000:], sep="\n")
        (work_root / "cli-help-zero-side-effects-report.json").write_text(
            json.dumps({"overallPass": False, "build": build_info}, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
        )
        return 1

    exe = repo_root / "target" / "debug" / ("buddy-switch-cli.exe" if os.name == "nt" else "buddy-switch-cli")
    assert exe.is_file(), f"built binary missing: {exe}"
    exe_sha = hashlib.sha256(exe.read_bytes()).hexdigest()

    sandbox = Path(tempfile.mkdtemp(prefix="cli-help-audit-", dir=str(work_root)))
    home = sandbox / "home"
    cwd = sandbox / "cwd"
    for sub in ("appdata", "localappdata", "xdg"):
        (home / sub).mkdir(parents=True, exist_ok=True)
    cwd.mkdir(parents=True, exist_ok=True)

    env = dict(os.environ)
    for k in ("BUDDY_SWITCH_HOME", "HOME", "USERPROFILE"):
        env[k] = str(home)
    env["APPDATA"] = str(home / "appdata")
    env["LOCALAPPDATA"] = str(home / "localappdata")
    env["XDG_CONFIG_HOME"] = str(home / "xdg")
    # 隔离真实用户环境密钥代理 socket 变量
    env.pop("SSH_AUTH_SOCK", None)

    report = {
        "binaryPath": str(exe),
        "binarySha256": exe_sha,
        "binaryBytes": exe.stat().st_size,
        "build": build_info,
        "sandboxHome": str(home),
    }

    try:
        home_before = tree_sha256(home)
        cwd_before = tree_sha256(cwd)
        ports_before = listening_ports()

        # 运行 .exe 自身的 manifest 输出拿到真实契约树节点列表
        p_manifest = subprocess.run(
            [str(exe), "cli-contract-manifest"],
            cwd=str(cwd), env=env, capture_output=True, text=True, timeout=10,
        )
        assert p_manifest.returncode == 0, f"manifest failed: {p_manifest.returncode} {p_manifest.stderr[:300]}"
        manifest = json.loads(p_manifest.stdout)
        report["manifestSummary"] = manifest.get("summary")
        report["gatewayKeyCountFromManifest"] = manifest.get("gatewayKey", {}).get("count")
        report["gatewayKeyAcceptedKeywordsFromManifest"] = manifest.get("gatewayKey", {}).get("acceptedKeywordCount")
        assert tree_sha256(home) == home_before and tree_sha256(cwd) == cwd_before

        # 收集全部节点路径
        paths: set[tuple[str, ...]] = set()
        for c in manifest.get("commands", []):
            args = c.get("args", [])
            if args:
                paths.add(tuple(args))
            for alias in c.get("aliases", []) or []:
                if args and args[0] != "gateway-key":
                    paths.add((alias, *args[1:]))
        for gk in manifest.get("gatewayKey", {}).get("subcommands", []):
            name = gk["name"]
            paths.add(("gateway-key", name))
            for a in gk.get("aliases", []) or []:
                paths.add(("gateway-key", a))
            for sub in gk.get("subcommands", []) or []:
                paths.add(("gateway-key", name, sub))
        for extra in manifest.get("gatewayKey", {}).get("aliases", []) or []:
            if isinstance(extra, dict) and "alias" in extra:
                paths.add(("gateway-key", extra["alias"]))

        paths_sorted = sorted(paths)
        total_runs = 0
        exit0_runs = 0
        max_duration_ms = 0.0
        failures: list[dict] = []

        for p in paths_sorted:
            shapes = [
                list(p) + ["--help"],
                list(p) + ["-h"],
                ["help"] + list(p),
            ]
            if len(p) == 1:
                shapes.append(list(p) + ["help"])
            for sargs in shapes:
                total_runs += 1
                t0 = time.perf_counter()
                r = subprocess.run(
                    [str(exe)] + sargs,
                    cwd=str(cwd), env=env, capture_output=True, text=True, timeout=8,
                )
                dur_ms = (time.perf_counter() - t0) * 1000.0
                if dur_ms > max_duration_ms:
                    max_duration_ms = dur_ms
                ok = (r.returncode == 0 and len(r.stdout.strip()) > 0)
                if ok:
                    exit0_runs += 1
                else:
                    failures.append({"args": sargs, "returnCode": r.returncode, "stdoutHead": r.stdout[:160], "stderrHead": r.stderr[:160]})
            # 每个节点跑完 3~4 个真实子进程后立即校验目录树 SHA 零变化
            if tree_sha256(home) != home_before or tree_sha256(cwd) != cwd_before:
                raise AssertionError(f"isolated home/cwd tree SHA-256 changed after testing node {p!r}!")

        # gateway-key 31 个关键字的 --help + --json 专项验收
        gw_keywords: list[str] = []
        for gk in manifest.get("gatewayKey", {}).get("subcommands", []):
            if gk["name"] not in gw_keywords:
                gw_keywords.append(gk["name"])
        for extra in manifest.get("gatewayKey", {}).get("aliases", []) or []:
            if isinstance(extra, dict) and extra.get("alias") not in gw_keywords:
                gw_keywords.append(extra["alias"])
        for gk in manifest.get("gatewayKey", {}).get("subcommands", []):
            for a in gk.get("aliases", []) or []:
                if a not in gw_keywords:
                    gw_keywords.append(a)

        gw_help_pass = 0
        gw_json_pass = 0
        gw_failures: list[str] = []
        for kw in gw_keywords:
            r_help = subprocess.run([str(exe), "gateway-key", kw, "--help"], cwd=str(cwd), env=env, capture_output=True, text=True, timeout=8)
            if r_help.returncode == 0 and r_help.stdout.strip():
                gw_help_pass += 1
            else:
                gw_failures.append(f"{kw} --help rc={r_help.returncode}")
            r_json = subprocess.run([str(exe), "gateway-key", kw, "--json"], cwd=str(cwd), env=env, capture_output=True, text=True, timeout=8)
            ok_json = False
            if r_json.returncode == 0:
                try:
                    v = json.loads(r_json.stdout)
                    jc = v.get("jsonContract", {}) if isinstance(v, dict) else {}
                    if v.get("ok") is True and isinstance(jc, dict) and isinstance(jc.get("kind"), str) and jc.get("kind") and isinstance(jc.get("fields"), list):
                        ok_json = True
                except Exception:
                    pass
            if ok_json:
                gw_json_pass += 1
            else:
                gw_failures.append(f"{kw} --json failed rc={r_json.returncode} out={r_json.stdout[:120]} err={r_json.stderr[:120]}")
        assert tree_sha256(home) == home_before and tree_sha256(cwd) == cwd_before

        # 负向 1：不存在的 gateway-key 子组 --json 返回非零
        r_neg_json = subprocess.run([str(exe), "gateway-key", "definitely-not-a-real-sub", "--json"], cwd=str(cwd), env=env, capture_output=True, text=True, timeout=8)
        neg_unknown_json_nonzero = r_neg_json.returncode != 0

        # 负向 2：未接管变更型命令安全关闭、磁盘 0 写、口令参数不回显
        fake_key = "sk-NEGATIVE-FAKE-KEY-MUST-NOT-APPEAR"
        r_neg_mut = subprocess.run([str(exe), "gateway-key", "add", "probe-key", "--key", fake_key], cwd=str(cwd), env=env, capture_output=True, text=True, timeout=8)
        neg_mut_fail_closed = (
            r_neg_mut.returncode != 0
            and fake_key not in r_neg_mut.stdout
            and fake_key not in r_neg_mut.stderr
            and tree_sha256(home) == home_before
            and tree_sha256(cwd) == cwd_before
        )

        # 全局残留检查
        ports_after = listening_ports()
        new_listening_ports = sorted(ports_after - ports_before)
        lingering = lingering_cli_processes(exe.name)
        home_after = tree_sha256(home)
        cwd_after = tree_sha256(cwd)

        report.update({
            "nodesTestedCount": len(paths_sorted),
            "totalSubprocessInvocations": total_runs,
            "exit0NonEmptyStdoutCount": exit0_runs,
            "maxSingleInvocationMs": round(max_duration_ms, 2),
            "shapeFailures": failures[:20],
            "gatewayKeyKeywordsCount": len(gw_keywords),
            "gatewayKeyHelpPassCount": gw_help_pass,
            "gatewayKeyJsonPassCount": gw_json_pass,
            "gatewayKeyFailures": gw_failures,
            "negativeUnknownJsonNonZero": neg_unknown_json_nonzero,
            "negativeMutatingFailClosedNoWriteNoEcho": neg_mut_fail_closed,
            "homeTreeSha256Before": home_before,
            "homeTreeSha256After": home_after,
            "cwdTreeSha256Before": cwd_before,
            "cwdTreeSha256After": cwd_after,
            "homeAndCwdUnchanged": home_before == home_after and cwd_before == cwd_after,
            "newListeningPortsCount": len(new_listening_ports),
            "newListeningPorts": new_listening_ports[:20],
            "lingeringProcessCount": len(lingering),
            "lingeringProcesses": lingering,
        })
        report["overallPass"] = (
            not failures
            and exit0_runs == total_runs
            and len(gw_keywords) == 31
            and gw_help_pass == 31
            and gw_json_pass == 31
            and neg_unknown_json_nonzero
            and neg_mut_fail_closed
            and report["homeAndCwdUnchanged"]
            and len(new_listening_ports) == 0
            and len(lingering) == 0
        )
    finally:
        shutil.rmtree(sandbox, ignore_errors=True)

    report["sandboxCleanedUp"] = not sandbox.exists()
    rp = work_root / "cli-help-zero-side-effects-report.json"
    rp.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    summary_keys = (
        "overallPass", "nodesTestedCount", "totalSubprocessInvocations", "exit0NonEmptyStdoutCount",
        "gatewayKeyKeywordsCount", "gatewayKeyHelpPassCount", "gatewayKeyJsonPassCount",
        "homeAndCwdUnchanged", "newListeningPortsCount", "lingeringProcessCount", "manifestSummary",
    )
    print(json.dumps({k: report.get(k) for k in summary_keys}, ensure_ascii=False, indent=2))
    if report.get("shapeFailures"):
        print("First shape failures:", json.dumps(report["shapeFailures"][:3], ensure_ascii=False))
    if report.get("gatewayKeyFailures"):
        print("GW failures:", json.dumps(report["gatewayKeyFailures"][:5], ensure_ascii=False))
    return 0 if report["overallPass"] else 1


if __name__ == "__main__":
    sys.exit(main())
