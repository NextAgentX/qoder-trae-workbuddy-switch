#!/usr/bin/env python3
"""G7.6 · 100 万行 SQLite FTS5 全文索引写入与检索延迟压测（隔离临时目录）。"""
from __future__ import annotations

import json
import math
import os
import shutil
import sqlite3
import sys
import tempfile
import time
from pathlib import Path


def pct(sorted_vals: list[float], p: float) -> float:
    if not sorted_vals:
        return 0.0
    idx = min(len(sorted_vals) - 1, max(0, math.ceil((p / 100.0) * len(sorted_vals)) - 1))
    return sorted_vals[idx]


def bench(conn: sqlite3.Connection, name: str, match_q: str, expected_min: int = 20, expected_max: int = 20, reps: int = 5) -> dict:
    sql = "SELECT doc_id, snippet(usage_fts, 1, '[', ']', '…', 10) FROM usage_fts WHERE usage_fts MATCH ? ORDER BY rank LIMIT 20"
    conn.execute(sql, (match_q,)).fetchall()
    times = []
    last_n = 0
    for _ in range(reps):
        t0 = time.perf_counter()
        rows = conn.execute(sql, (match_q,)).fetchall()
        times.append((time.perf_counter() - t0) * 1000.0)
        last_n = len(rows)
    times.sort()
    return {
        "queryName": name,
        "matchQuery": match_q,
        "repetitions": reps,
        "topKReturned": last_n,
        "expectedRange": [expected_min, expected_max],
        "countMatchesExpectation": expected_min <= last_n <= expected_max,
        "latencyMs": {
            "min": round(times[0], 3),
            "p50": round(pct(times, 50), 3),
            "p95": round(pct(times, 95), 3),
            "max": round(times[-1], 3),
        },
    }


def main() -> int:
    total = 1_000_000
    out_path = Path(__file__).resolve().parents[1] / "target" / "agent-coord" / "wave8" / "g76-fts5-1m-bench-report.json"
    tmpdir = Path(tempfile.mkdtemp(prefix="g76-fts5-bench-"))
    db_path = tmpdir / "fts5_1m.db"

    report = {
        "sqliteVersion": sqlite3.sqlite_version,
        "targetRows": total,
        "tokenizer": "unicode61 remove_diacritics 2",
        "environmentNote": "本机并行编译负载与沙箱文件系统叠加层环境下实测（非独占裸机基准）",
        "overallPass": False,
    }

    try:
        conn = sqlite3.connect(str(db_path), isolation_level=None)
        conn.execute("PRAGMA journal_mode = WAL;")
        conn.execute("PRAGMA synchronous = NORMAL;")
        conn.execute("PRAGMA cache_size = -65536;")
        conn.execute("CREATE VIRTUAL TABLE usage_fts USING fts5(doc_id UNINDEXED, body, tokenize='unicode61 remove_diacritics 2');")

        topics = [
            "codex responses stream chunk latency timeout",
            "claude permission model review retry",
            "key budget limit quota exhausted failover",
            "gateway route cache hit ratio tokens",
            "mcp server skill install approve sandbox",
            "加密 备份 恢复 配置 事务 快照 软链接",
            "路由 策略 账号 额度 续期 权重 冷却",
            "websocket http2 proxy mtls certificate handshake",
            "invoice billing cost pricing peak discount",
            "sqlite ledger cursor pagination commit rollback",
        ]
        templates = []
        for i in range(2048):
            t1 = topics[i % len(topics)]
            t2 = topics[(i * 7) % len(topics)]
            templates.append(f"{t1} {t2} reqid-{i * 37} idx-{i % 511} 批次 batch-{i % 97}")

        batch_size = 10_000
        t0 = time.perf_counter()
        for b in range(total // batch_size):
            base = b * batch_size
            rows = [(str(base + off), f"docid-{base + off} " + templates[(base + off) % len(templates)]) for off in range(batch_size)]
            conn.execute("BEGIN;")
            conn.executemany("INSERT INTO usage_fts (doc_id, body) VALUES (?, ?)", rows)
            conn.execute("COMMIT;")
            if (b + 1) % 25 == 0:
                print(f"[fts5] indexed {(b + 1) * batch_size:,} rows in {time.perf_counter() - t0:.1f}s", flush=True)
        ins_sec = time.perf_counter() - t0
        conn.execute("PRAGMA wal_checkpoint(TRUNCATE);")
        conn.execute("INSERT INTO usage_fts(usage_fts) VALUES('optimize');")

        cnt = conn.execute("SELECT COUNT(*) FROM usage_fts").fetchone()[0]
        size_bytes = db_path.stat().st_size

        queries = [
            bench(conn, "rare_token_exact", '"docid-765432"', 1, 5),
            bench(conn, "mid_frequency_keyword", "handshake", 20, 20),
            bench(conn, "two_term_and", "codex AND latency", 20, 20),
            bench(conn, "boolean_or_and_cjk", '("配置" AND "事务") OR (backup AND recovery)', 20, 20),
            bench(conn, "prefix_query", "fail*", 20, 20),
            bench(conn, "zero_hit_query", '"nonexistenttokenxyz987654321"', 0, 0),
        ]
        conn.close()

        report.update({
            "actualRowCount": cnt,
            "indexFileMiB": round(size_bytes / (1024 * 1024), 2),
            "insert": {
                "totalSeconds": round(ins_sec, 2),
                "rowsPerSecond": round(total / ins_sec, 1),
            },
            "queries": queries,
            "overallPass": cnt == total and all(q["countMatchesExpectation"] for q in queries),
        })
    finally:
        shutil.rmtree(tmpdir, ignore_errors=True)

    report["tempDirCleanedUp"] = not tmpdir.exists()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({
        "overallPass": report["overallPass"],
        "actualRowCount": report.get("actualRowCount"),
        "indexFileMiB": report.get("indexFileMiB"),
        "insertSeconds": report.get("insert", {}).get("totalSeconds"),
        "queriesP50P95Ms": {q["queryName"]: (q["latencyMs"]["p50"], q["latencyMs"]["p95"]) for q in report.get("queries", [])},
        "tempDirCleanedUp": report["tempDirCleanedUp"],
    }, ensure_ascii=False, indent=2), flush=True)
    return 0 if report["overallPass"] else 1


if __name__ == "__main__":
    sys.exit(main())
