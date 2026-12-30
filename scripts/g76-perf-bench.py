#!/usr/bin/env python3
"""G7.6 · 100 万行 SQLite 账本真实性能压测（纯标准库 sqlite3，隔离临时目录）。

数据形态贴合真实用量账本：**按时间戳单调递增顺序追加写入**（真实账本 append-only），
预生成确定性字段值表避免 Python 内层百万次 RNG 开销；含时间、日+供应商、账户+时间、会话 4 个索引。
输出各查询的 `EXPLAIN QUERY PLAN` 与 p50/p95 延迟、插入吞吐和文件体积；临时目录自动清理。
"""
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


def percentile(sorted_vals: list[float], p: float) -> float:
    if not sorted_vals:
        return 0.0
    idx = min(len(sorted_vals) - 1, max(0, math.ceil((p / 100.0) * len(sorted_vals)) - 1))
    return sorted_vals[idx]


def bench_query(conn: sqlite3.Connection, name: str, sql: str, params: tuple = (), reps: int = 5) -> dict:
    for _ in range(1):
        conn.execute(sql, params).fetchall()
    times = []
    row_count = 0
    for _ in range(reps):
        t0 = time.perf_counter()
        rows = conn.execute(sql, params).fetchall()
        dt = (time.perf_counter() - t0) * 1000.0
        times.append(dt)
        row_count = len(rows)
    times.sort()
    plan = [r[3] for r in conn.execute("EXPLAIN QUERY PLAN " + sql, params).fetchall()]
    return {
        "queryName": name,
        "repetitions": reps,
        "resultRows": row_count,
        "latencyMs": {
            "min": round(times[0], 3),
            "p50": round(percentile(times, 50), 3),
            "p95": round(percentile(times, 95), 3),
            "max": round(times[-1], 3),
        },
        "explainQueryPlan": plan,
    }


def main() -> int:
    total_rows = 1_000_000
    repo_root = Path(__file__).resolve().parents[1]
    out_path = repo_root / "target" / "agent-coord" / "wave8" / "g76-sqlite-1m-bench-report.json"
    out_path.parent.mkdir(parents=True, exist_ok=True)

    tmpdir = Path(tempfile.mkdtemp(prefix="g76-sqlite-bench-"))
    db_path = tmpdir / "ledger_1m.db"

    report = {
        "pythonVersion": sys.version.split()[0],
        "sqliteVersion": sqlite3.sqlite_version,
        "logicalCpus": os.cpu_count(),
        "targetRows": total_rows,
        "dataGenerationModel": "append-ordered by ts_unix_ms (realistic ledger write order), deterministic value pools",
        "environmentNote": "本机并行多轨 cargo 编译与沙箱文件系统叠加层并发环境下的实测值（非独占裸机基准，数值随机器负载波动，如实记录）",
        "journalMode": "WAL",
        "pageCacheMiB": 64,
    }

    try:
        conn = sqlite3.connect(str(db_path), isolation_level=None)
        conn.execute("PRAGMA journal_mode = WAL;")
        conn.execute("PRAGMA synchronous = NORMAL;")
        conn.execute("PRAGMA temp_store = MEMORY;")
        conn.execute("PRAGMA cache_size = -65536;")
        conn.execute(
            """
            CREATE TABLE usage_ledger (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ts_unix_ms INTEGER NOT NULL,
                day TEXT NOT NULL,
                provider TEXT NOT NULL,
                model TEXT NOT NULL,
                account_id TEXT NOT NULL,
                session_id TEXT NOT NULL,
                input_tokens INTEGER NOT NULL,
                output_tokens INTEGER NOT NULL,
                cache_tokens INTEGER NOT NULL,
                cost_usd REAL NOT NULL
            );
            """
        )
        conn.execute("CREATE INDEX idx_ledger_ts ON usage_ledger(ts_unix_ms);")
        conn.execute("CREATE INDEX idx_ledger_day_provider ON usage_ledger(day, provider);")
        conn.execute("CREATE INDEX idx_ledger_account_ts ON usage_ledger(account_id, ts_unix_ms);")
        conn.execute("CREATE INDEX idx_ledger_session ON usage_ledger(session_id);")
        conn.commit()

        # 预生成小值池（确定性伪随机分布，但索引键随时间单调追加，B-tree 叶尾顺序写不抖页）
        base_ts = 1_767_052_800_000  # 2026-12-30T00:00:00Z (ms)
        days = [f"2026-{m:02d}-{d:02d}" for m in (10, 11, 12) for d in range(1, 31)][:90]
        providers = [f"prov-{i:02d}" for i in range(12)]
        models = [f"model-{i:02d}" for i in range(40)]
        # 1000 个预组合的非时间行模板：(day 用覆盖值占位后覆写, prov, model, acct, sess, in, out, cache, cost)
        templates = []
        state = 987654321
        for i in range(4096):
            state = (1103515245 * state + 12345) & 0x7FFFFFFF
            prov_i = state % 12
            model_i = (state >> 5) % 40
            acct_i = (state >> 3) % 200
            sess_i = (state >> 7) % 200000
            in_tok = 20 + (state % 3980)
            out_tok = 10 + ((state >> 2) % 1990)
            cache_tok = (state >> 9) % 2000
            cost = round((in_tok + out_tok) * 0.0000015, 8)
            templates.append((providers[prov_i], models[model_i], f"acct-{acct_i:04d}", f"sess-{sess_i:06d}", in_tok, out_tok, cache_tok, cost))

        batch_size = 10_000
        batches = total_rows // batch_size
        t_all0 = time.perf_counter()
        batch_times = []
        for b in range(batches):
            t_b0 = time.perf_counter()
            start_k = b * batch_size
            rows = []
            for off in range(batch_size):
                k = start_k + off
                # 每天 11,520 条，跨 90 天分布，且严格按时间递增（从最早往最新追加）
                day_idx = k // 11112
                day_str = days[day_idx % len(days)]
                ts = base_ts - 30 * 86_400_000 + k * 2_592  # 每行 +2.592s，1M 行跨 30 天单调递增
                tpl = templates[k % len(templates)]
                rows.append((ts, day_str, *tpl))
            conn.execute("BEGIN;")
            conn.executemany(
                "INSERT INTO usage_ledger (ts_unix_ms, day, provider, model, account_id, session_id, input_tokens, output_tokens, cache_tokens, cost_usd) "
                "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                rows,
            )
            conn.execute("COMMIT;")
            batch_times.append((time.perf_counter() - t_b0) * 1000.0)
            if (b + 1) % 20 == 0 or b == batches - 1:
                print(f"[g76] inserted {(b + 1) * batch_size:,} rows in {time.perf_counter() - t_all0:.2f}s", flush=True)

        total_insert_sec = time.perf_counter() - t_all0
        conn.execute("PRAGMA wal_checkpoint(TRUNCATE);")
        db_size_bytes = db_path.stat().st_size

        cnt = conn.execute("SELECT COUNT(*) FROM usage_ledger").fetchone()[0]
        sum_tokens = conn.execute("SELECT SUM(input_tokens + output_tokens) FROM usage_ledger").fetchone()[0]
        print("[g76] insert done, running query benchmarks...", flush=True)

        queries = [
            bench_query(
                conn, "recent_1h_time_window_rollup",
                "SELECT COUNT(*), SUM(input_tokens), SUM(output_tokens), ROUND(SUM(cost_usd), 6) FROM usage_ledger WHERE ts_unix_ms >= ?",
                (base_ts - 3600_000,),
            ),
            bench_query(
                conn, "group_by_day_provider_360",
                "SELECT day, provider, COUNT(*) AS n, SUM(input_tokens) AS it, SUM(output_tokens) AS ot, ROUND(SUM(cost_usd), 4) AS cost FROM usage_ledger GROUP BY day, provider ORDER BY day, provider LIMIT 360",
                (),
            ),
            bench_query(
                conn, "primary_key_cursor_page_500",
                "SELECT id, ts_unix_ms, provider, model, input_tokens, cost_usd FROM usage_ledger WHERE id > ? ORDER BY id LIMIT 500",
                (500_000,),
            ),
            bench_query(
                conn, "session_lookup_indexed",
                "SELECT id, ts_unix_ms, cost_usd FROM usage_ledger WHERE session_id = ? LIMIT 200",
                ("sess-001234",),
            ),
            bench_query(
                conn, "account_time_filter_rollup_indexed",
                "SELECT provider, SUM(input_tokens), SUM(output_tokens), ROUND(SUM(cost_usd), 4) FROM usage_ledger WHERE account_id = ? AND ts_unix_ms >= ? GROUP BY provider",
                ("acct-0123", base_ts - 24 * 3600_000),
            ),
        ]

        report.update({
            "actualRowCount": cnt,
            "totalTokensSum": sum_tokens,
            "insert": {
                "batchSize": batch_size,
                "batchCount": batches,
                "totalSeconds": round(total_insert_sec, 3),
                "rowsPerSecond": round(total_rows / total_insert_sec, 1),
                "avgBatchMs": round(sum(batch_times) / len(batch_times), 2),
                "p95BatchMs": round(percentile(sorted(batch_times), 95), 2),
            },
            "databaseFileBytesAfterCheckpoint": db_size_bytes,
            "databaseFileMiB": round(db_size_bytes / (1024 * 1024), 2),
            "queries": queries,
            "allP95Under2000ms": all(q["latencyMs"]["p95"] < 2000.0 for q in queries),
        })
        conn.close()
        report["overallPass"] = cnt == total_rows and report["allP95Under2000ms"]
    finally:
        shutil.rmtree(tmpdir, ignore_errors=True)

    report["tempDirCleanedUp"] = not tmpdir.exists()
    out_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({
        "overallPass": report["overallPass"],
        "actualRowCount": report.get("actualRowCount"),
        "insertRowsPerSecond": report["insert"]["rowsPerSecond"],
        "insertTotalSeconds": report["insert"]["totalSeconds"],
        "databaseFileMiB": report.get("databaseFileMiB"),
        "queriesP50P95Ms": {q["queryName"]: (q["latencyMs"]["p50"], q["latencyMs"]["p95"]) for q in report.get("queries", [])},
        "tempDirCleanedUp": report["tempDirCleanedUp"],
    }, ensure_ascii=False, indent=2))
    return 0 if report["overallPass"] else 1


if __name__ == "__main__":
    sys.exit(main())
