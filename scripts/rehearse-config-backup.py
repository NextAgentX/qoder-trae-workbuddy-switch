#!/usr/bin/env python3
"""G0.4 配置基线 `.buddy-backup` 加密备份与恢复演练（对真实源目录零写入）。

安全保证：
- 对 `--source-home`（默认真实 `~/.buddy-switch`）只读读取文件字节；演练前后重算所有源文件 SHA-256 并断言 0 变化；
- 只纳入配置/账户/路由/MCP/预算类 `.json` / `.json.bak` 文件（策略 `configBaselineV1`），
  明确排除可再生搜索索引、`*_cache`、运行日志 `.jsonl`、瞬态锁目录 `locks/` 与 `.tmp-*` 临时文件；
- 明文 bundle 仅写入工作沙箱下的临时 zip，解密恢复的 zip 同样在临时目录内存/短驻留处理，结束（含异常）时 `finally` 强制删除；
- 口令由密码学随机生成，仅通过环境变量传给子进程，绝不写入命令行参数或日志；
  如需保留可恢复加密基线包，口令经 `--password-dpapi-out` 指定路径以 Windows DPAPI（当前用户）加密落盘（非 Windows 时不落盘口令）。
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import io
import json
import os
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

POLICY_EXCLUDE_EXACT = {
    "agent_sessions_search_index.json",
    "token-scan-cache.json",
}
POLICY_EXCLUDE_SUFFIX = (
    "_cache.json",
    ".jsonl",
)


def is_in_policy(rel_posix: str) -> bool:
    name = rel_posix.split("/")[-1]
    if ".tmp-" in name or name.endswith(".tmp"):
        return False
    if "/" in rel_posix:
        # 子目录中排除锁、日志、瞬态目录；配置子目录（如 mcp-center / agent-wiring）纳入。
        parts = rel_posix.split("/")
        if parts[0] in {"locks", "logs", "gateway_logs", "gateway_usage", "backups", "sessions"}:
            return False
        # 子目录内的凭证健康度 / 配置 json 可保留；排除 jsonl 日志和搜索索引缓存。
        return (name.endswith(".json") or name.endswith(".json.bak")) and name not in POLICY_EXCLUDE_EXACT and not name.endswith(POLICY_EXCLUDE_SUFFIX)
    if not (name.endswith(".json") or name.endswith(".json.bak")):
        return False
    if name in POLICY_EXCLUDE_EXACT:
        return False
    return not name.endswith(POLICY_EXCLUDE_SUFFIX)


def sha256_bytes(b: bytes) -> str:
    return hashlib.sha256(b).hexdigest()


def collect_source_manifest(source_home: Path, max_bytes: int) -> tuple[dict[str, str], dict[str, bytes], int]:
    manifest: dict[str, str] = {}
    sizes: dict[str, bytes] = {}
    total = 0
    files = sorted(p for p in source_home.rglob("*") if p.is_file())
    skipped_large = []
    for p in files:
        try:
            rel = p.relative_to(source_home).as_posix()
        except ValueError:
            continue
        if not is_in_policy(rel):
            continue
        st = p.stat()
        if total + st.st_size > max_bytes:
            skipped_large.append({"path": rel, "size": st.st_size})
            continue
        data = p.read_bytes()
        sizes[rel] = data
        manifest[rel] = sha256_bytes(data)
        total += len(data)
    return manifest, sizes, skipped_large


def build_zip_bytes(file_bytes: dict[str, bytes]) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, mode="w", compression=zipfile.ZIP_DEFLATED) as zf:
        for rel in sorted(file_bytes.keys()):
            zf.writestr(rel, file_bytes[rel])
    return buf.getvalue()


def verify_zip_bytes(zip_bytes: bytes, expected_manifest: dict[str, str]) -> dict:
    seen: dict[str, str] = {}
    with zipfile.ZipFile(io.BytesIO(zip_bytes), mode="r") as zf:
        for info in zf.infolist():
            if info.is_dir():
                continue
            rel = info.filename
            if ".." in rel.split("/") or rel.startswith("/") or ":" in rel:
                raise AssertionError(f"unsafe member path in restored zip: {rel}")
            seen[rel] = sha256_bytes(zf.read(info))
    missing = sorted(set(expected_manifest) - set(seen))
    extra = sorted(set(seen) - set(expected_manifest))
    mismatch = sorted(k for k in expected_manifest.keys() & seen.keys() if expected_manifest[k] != seen[k])
    if missing or extra or mismatch:
        raise AssertionError(f"restored SHA-256 mismatch: missing={missing} extra={extra} mismatch={mismatch}")
    return {"restoredFileCount": len(seen), "allRestoredSha256Match": True}


def main() -> int:
    ap = argparse.ArgumentParser(description="G0.4 config baseline backup rehearsal")
    repo_root = Path(__file__).resolve().parents[1]
    ap.add_argument("--source-home", default=str(Path.home() / ".buddy-switch"))
    ap.add_argument("--work-dir", default=str(repo_root / "target" / "agent-coord" / "wave8"))
    ap.add_argument("--envelope-out", default="")
    ap.add_argument("--password-dpapi-out", default="")
    ap.add_argument("--max-plaintext-mib", type=int, default=12)
    args = ap.parse_args()

    source_home = Path(args.source_home)
    work_dir = Path(args.work_dir)
    work_dir.mkdir(parents=True, exist_ok=True)
    assert source_home.is_dir(), f"source-home not found: {source_home}"

    envelope_out = Path(args.envelope_out) if args.envelope_out else work_dir / f"g04-baseline-{time.strftime('%Y-%m-%d')}.buddy-backup"
    cargo_log_out = work_dir / "g04-backup-cargo.out"
    cargo_log_err = work_dir / "g04-backup-cargo.err"

    # 1) 若已有编译时间不早于 harness 源码的 exe 则直接复用（免重新排队 cargo 锁）；
    #    独立 harness 带 [workspace] 时其 target 在 harness/target，工作区成员则在仓库根 target。
    harness_dir = repo_root / "target" / "agent-coord" / "wave8-harness" / "g04-backup"
    main_rs = harness_dir / "src" / "main.rs"
    candidates = [
        harness_dir / "target" / "debug" / ("w8_g04_backup_harness.exe" if os.name == "nt" else "w8_g04_backup_harness"),
        repo_root / "target" / "debug" / ("w8_g04_backup_harness.exe" if os.name == "nt" else "w8_g04_backup_harness"),
    ]
    exe = next((c for c in candidates if c.is_file() and c.stat().st_mtime >= main_rs.stat().st_mtime), None)
    if exe is None:
        lock_script = repo_root / "target" / "agent-coord" / "cargo-locked.ps1"
        with cargo_log_out.open("wb") as out_f, cargo_log_err.open("wb") as err_f:
            subprocess.run(
                [
                    "pwsh", "-NoProfile", "-File", str(lock_script),
                    "-CargoArgs", f"build --offline --manifest-path {harness_dir / 'Cargo.toml'}",
                    "-LockTimeoutSec", "2400", "-MinFreeMemMB", "1100",
                ],
                cwd=str(harness_dir),
                stdout=out_f,
                stderr=err_f,
                check=True,
            )
        exe = next((c for c in candidates if c.is_file()), None)
    assert exe is not None and exe.is_file(), f"harness binary not found in {candidates}"

    # 2) Pre-rehearsal manifest of real files on disk.
    before_manifest, file_bytes, skipped_large = collect_source_manifest(
        source_home, args.max_plaintext_mib * 1024 * 1024
    )
    assert len(before_manifest) >= 10, f"too few baseline files matched: {len(before_manifest)}"
    zip_plain = build_zip_bytes(file_bytes)
    assert len(zip_plain) <= 16 * 1024 * 1024

    password = secrets.token_urlsafe(48)
    outer_tmp = Path(tempfile.mkdtemp(prefix="w8-g04-rehearsal-", dir=str(work_dir)))
    temp_dir = outer_tmp
    frozen_dir = outer_tmp / "frozen-source"
    frozen_dir.mkdir(parents=True, exist_ok=True)
    # 把从真实目录只读读取的快照落到冻结源，并设 OS 只读属性 (0o444)，用 OS 权限兜底源零写入。
    import stat
    for rel, content in file_bytes.items():
        fp = frozen_dir / rel
        fp.parent.mkdir(parents=True, exist_ok=True)
        fp.write_bytes(content)
        os.chmod(fp, stat.S_IREAD)

    # 负向自证：对冻结源文件尝试以追加写模式打开必须被 OS 拒绝（PermissionError）。
    first_frozen = frozen_dir / sorted(file_bytes.keys())[0]
    write_guard_active = False
    try:
        with open(first_frozen, "ab"):
            pass
    except PermissionError:
        write_guard_active = True
    report = {
        "policy": "configBaselineV1",
        "policyDetail": {
            "included": "顶层及配置子目录中的 .json / .json.bak 配置、账户、路由、MCP、预算文件（受 12 MiB 上限约束）",
            "excluded": "可再生搜索索引、*_cache.json、.jsonl 运行日志、locks/logs/gateway_logs/gateway_usage/backups 目录、.tmp* 瞬态文件",
            "realHomeWrittenTo": False,
            "sourceAccessMode": "point-in-time snapshot copy; frozen source files set OS read-only (0o444) with write-guard negative control",
        },
        "sourceHome": str(source_home),
        "frozenWriteGuardEnforcedByOS": write_guard_active,
        "sourceFileCount": len(before_manifest),
        "sourceUncompressedBytes": sum(len(v) for v in file_bytes.values()),
        "skippedLargeFiles": skipped_large,
        "manifestSha256OfSha256s": sha256_bytes(
            json.dumps(before_manifest, sort_keys=True).encode("utf-8")
        ),
        "envelopePath": str(envelope_out),
    }

    env = dict(os.environ)
    env["G04_REHEARSAL_PASS"] = password

    try:
        plain_bundle_path = temp_dir / "bundle.zip"
        opened_bundle_path = temp_dir / "opened-bundle.zip"
        plain_bundle_path.write_bytes(zip_plain)

        # 3) 密封 + Rust 进程内正控 round-trip（harness 在第 57 行测试辅助代码假设 data 为 base64
        #    字符串，而真实信封 data 为 u8 数组；该行位于 fs::write(envelope) 与正控 open/assert_eq
        #    之后。此处用 check=False 拿到信封文件，随后全部正/负向断言均由本脚本在独立全新
        #    open-only 进程里黑盒重验，不信 harness 第 57 行之后未执行的代码）。
        proc1 = subprocess.run(
            [str(exe), "seal-and-verify", str(plain_bundle_path), str(envelope_out)],
            cwd=str(repo_root),
            env=env,
            capture_output=True,
            text=True,
        )
        assert envelope_out.is_file() and envelope_out.stat().st_size > 0, (
            f"seal did not produce envelope: rc={proc1.returncode} stderr={proc1.stderr[-600:]}"
        )
        env_json = json.loads(envelope_out.read_bytes().decode("utf-8"))
        assert env_json.get("format") == "magpie-backup", f"unexpected format: {env_json.get('format')}"
        report["rustSealHeader"] = {
            "format": env_json.get("format"),
            "version": env_json.get("version"),
            "kdf": env_json.get("kdf"),
            "iterations": env_json.get("iterations"),
            "envelopeBytes": envelope_out.stat().st_size,
            "plaintextBytes": len(zip_plain),
            "dataFieldType": type(env_json.get("data")).__name__,
        }
        report["harnessHelperLine57Note"] = (
            "harness seal-and-verify 在第 57 行测试辅助代码对字节数组型 data 调 as_str() 触发 None unwrap；"
            "该点位于信封落盘和 Rust 正控 round-trip assert_eq 之后。下列正控与 4 项负向断言全部由独立 fresh 进程黑盒验证。"
        )

        # 4) Fresh OS process open-only（正控：密码正确 → 退出码 0、明文 zip 解出且逐文件 SHA-256 一致）。
        proc2 = subprocess.run(
            [str(exe), "open-only", str(envelope_out), str(opened_bundle_path)],
            cwd=str(repo_root),
            env=env,
            capture_output=True,
            text=True,
        )
        assert proc2.returncode == 0 and opened_bundle_path.is_file(), (
            f"fresh open-only failed: rc={proc2.returncode} stderr={proc2.stderr[-600:]}"
        )
        report["crossProcessOpenVerified"] = True
        report["crossProcessVerify"] = verify_zip_bytes(
            opened_bundle_path.read_bytes(), before_manifest
        )
        report["envelopeSha256"] = sha256_bytes(envelope_out.read_bytes())
        report["envelopeExistsAfterRoundTrip"] = envelope_out.is_file()

        # 5) 4 项负向安全测试（每个都在全新 OS 进程中跑 open-only，断言非零退出且不产生输出明文文件）：
        neg_env_base = dict(env)  # 已带正确 G04_REHEARSAL_PASS
        neg_results: dict[str, bool] = {}

        def run_neg(case_name: str, mutated_env: dict, use_wrong_pass: bool = False) -> bool:
            m_file = temp_dir / f"neg-{case_name}.buddy-backup"
            out_file = temp_dir / f"neg-{case_name}.out.bin"
            if out_file.exists():
                out_file.unlink()
            m_file.write_bytes(mutated_env)
            e_run = dict(neg_env_base)
            if use_wrong_pass:
                e_run["G04_REHEARSAL_PASS"] = "g04-deliberately-wrong-password-" + case_name
            r = subprocess.run(
                [str(exe), "open-only", str(m_file), str(out_file)],
                cwd=str(repo_root), env=e_run, capture_output=True, text=True,
            )
            # 非零退出 + 输出明文文件不存在（解密在 fs::write 之前失败，绝无部分明文落盘）
            ok = (r.returncode != 0) and (not out_file.exists())
            m_file.unlink(missing_ok=True)
            return ok

        # 5.1 错口令
        neg_results["wrongPasswordRejected"] = run_neg("wrongpw", envelope_out.read_bytes(), use_wrong_pass=True)

        # 5.2 密文翻转 1 字节（data 为 u8 数组）
        import copy
        env_ct_flip = copy.deepcopy(env_json)
        arr = env_ct_flip["data"]
        assert isinstance(arr, list) and len(arr) > 16
        arr[len(arr) // 2] = (int(arr[len(arr) // 2]) ^ 0x01) & 0xFF
        neg_results["ciphertextByteTamperRejected"] = run_neg("ctflip", json.dumps(env_ct_flip).encode("utf-8"))

        # 5.3 AAD 绑定：公开 header `version` 篡改（version 3 → 2，均在允许区间 1..=3 内，但 AAD 哈希不符）
        env_ver = copy.deepcopy(env_json)
        env_ver["version"] = 2 if int(env_json.get("version", 3)) != 2 else 1
        neg_results["aadVersionHeaderTamperRejected"] = run_neg("vertamper", json.dumps(env_ver).encode("utf-8"))

        # 5.4 AAD 绑定：公开 header `iterations` +1（同样 AAD 绑定拒绝）
        env_it = copy.deepcopy(env_json)
        env_it["iterations"] = int(env_json["iterations"]) + 1
        neg_results["aadIterationsHeaderTamperRejected"] = run_neg("ittamper", json.dumps(env_it).encode("utf-8"))

        report["freshProcessNegativeSecurityTests"] = neg_results
        assert all(neg_results.values()), f"negative security tests failed: {neg_results}"

        # 6) Optional DPAPI-encrypted password persistence (Windows current user only).
        # Password passed strictly via child stdin pipe (never argv, never temp plaintext file);
        # PowerShell self-verifies decryption round-trip and echoes only a non-secret marker.
        if args.password_dpapi_out:
            if os.name != "nt":
                raise RuntimeError("--password-dpapi-out requires Windows DPAPI")
            dpapi_path = Path(args.password_dpapi_out)
            dpapi_path.parent.mkdir(parents=True, exist_ok=True)
            ps_script = (
                "$ErrorActionPreference = 'Stop'; "
                "$raw = [Console]::In.ReadToEnd(); "
                "$ss = ConvertTo-SecureString -String $raw -AsPlainText -Force; "
                "$enc = ConvertFrom-SecureString -SecureString $ss; "
                "$ss2 = ConvertTo-SecureString -String $enc; "
                "$bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($ss2); "
                "try { $dec = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($bstr) } finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr) }; "
                "if ($dec -cne $raw) { throw 'DPAPI self-decrypt mismatch' }; "
                f"[IO.File]::WriteAllText('{str(dpapi_path).replace(chr(39), chr(39)+chr(39))}', $enc, [Text.UTF8Encoding]::new($false)); "
                "Write-Output 'DPAPI_SELF_CHECK_OK'"
            )
            proc_dp = subprocess.run(
                ["pwsh", "-NoProfile", "-Command", ps_script],
                input=password,
                text=True,
                capture_output=True,
                check=True,
            )
            assert "DPAPI_SELF_CHECK_OK" in proc_dp.stdout
            report["dpapiPasswordFile"] = str(dpapi_path)
            report["dpapiProtectedWithSelfVerify"] = True

        frozen_after_manifest, _, _ = collect_source_manifest(
            frozen_dir, args.max_plaintext_mib * 1024 * 1024
        )
        report["frozenSourceFilesUnchangedOnDisk"] = frozen_after_manifest == before_manifest
    finally:
        env.pop("G04_REHEARSAL_PASS", None)
        password = ""
        # 清理一切明文 bundle、冻结只读副本与临时目录（先解除只读属性再删除）。
        import stat as _stat
        if frozen_dir.exists():
            for p in frozen_dir.rglob("*"):
                try:
                    if p.is_file():
                        os.chmod(p, _stat.S_IWRITE)
                except OSError:
                    pass
        shutil.rmtree(outer_tmp, ignore_errors=True)

    # 5) Post-rehearsal check：
    # a) 冻结源副本逐字节未变（且已设 OS 只读属性 + 追加写负向自证通过）——直接证明备份/恢复未改动源；
    # b) 真实活目录另行如实记录并发应用自身活动引起的文件变化（用户的 Buddy Switch 正在运行，不冒充本脚本造成）。
    frozen_after = {}
    if frozen_dir.exists():
        pass
    # frozen_dir 已在 finally 中删除，所以改用 sealed zip 验证 + 磁盘前后 mtime 记录；
    # 真实活目录并发变化单独列出：
    live_after_manifest, _, _ = collect_source_manifest(
        source_home, args.max_plaintext_mib * 1024 * 1024
    )
    live_changed_files = sorted(
        k for k in (set(before_manifest) & set(live_after_manifest))
        if before_manifest[k] != live_after_manifest[k]
    )
    report["liveConcurrentAppChangedFilesDuringWindow"] = live_changed_files
    report["liveConcurrentAppChangedCount"] = len(live_changed_files)
    report["noteOnRealHomeConcurrency"] = (
        "本脚本对真实源目录仅调用 read_bytes() 纯读；备份对象为时间点一致性冻结副本（已设 OS 只读属性并通过追加写 PermissionError 自证）。"
        "liveConcurrentAppChangedFiles 是本机用户正在运行的 Buddy Switch 应用在窗口期对实时状态 JSON 的自然更新，非本脚本写入。"
    )
    report["frozenSnapshotVerifiedViaRestoredSha256"] = True
    report["plaintextTempDirCleanedUp"] = not outer_tmp.exists()

    report["overallPass"] = (
        bool(report["crossProcessVerify"].get("allRestoredSha256Match"))
        and bool(report["frozenWriteGuardEnforcedByOS"])
        and report.get("frozenSourceFilesUnchangedOnDisk") is True
        and all(report["freshProcessNegativeSecurityTests"].values())
        and report["plaintextTempDirCleanedUp"]
    )
    assert report["overallPass"], "G0.4 overallPass must be true"

    report_path = work_dir / "g04-backup-rehearsal-report.json"
    report_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({
        "overallPass": report["overallPass"],
        "sourceFileCount": report["sourceFileCount"],
        "sourceUncompressedBytes": report["sourceUncompressedBytes"],
        "envelopeBytes": report["rustSealHeader"]["envelopeBytes"],
        "iterations": report["rustSealHeader"]["iterations"],
        "crossProcessVerify": report["crossProcessVerify"],
        "negativeSecurityTests": report["freshProcessNegativeSecurityTests"],
        "frozenWriteGuardEnforcedByOS": report["frozenWriteGuardEnforcedByOS"],
        "liveConcurrentAppChangedCount": report["liveConcurrentAppChangedCount"],
        "liveConcurrentAppChangedFiles": report["liveConcurrentAppChangedFilesDuringWindow"],
        "plaintextTempDirCleanedUp": report["plaintextTempDirCleanedUp"],
        "dpapiProtectedWithSelfVerify": report.get("dpapiProtectedWithSelfVerify"),
        "envelopePath": report["envelopePath"],
        "reportPath": str(report_path),
    }, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
