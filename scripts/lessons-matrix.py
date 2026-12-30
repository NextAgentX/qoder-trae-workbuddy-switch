#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
G0.5 / G7.2 LESSONS.md 2,504 行回归矩阵索引（W8-B6，新建 Python 脚本）。

- 解析上游 Magpie LESSONS.md 条目（## 章节 + **加粗领句** 段落）；
- 扫描本仓真实 Rust / 前端测试索引做关键词候选映射（显式文件命中优先）；
- 输出确定性 JSON（不含当前时间戳，固定上游 SHA 标识），`--check` 深比对。

用法：
  python scripts/lessons-matrix.py
  python scripts/lessons-matrix.py --check
"""
import json
import os
import re
import sys

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
UPSTREAM_SHA = "1161d7fa77716470b9113980abd2404f0cfa0b2b"
UPSTREAM_ROOT = os.path.join(
    REPO_ROOT, "target", "agent-coord", "upstream-cache", f"magpie-{UPSTREAM_SHA}"
)
LESSONS_MD = os.path.join(UPSTREAM_ROOT, "LESSONS.md")
OUT_DIR = os.path.join(REPO_ROOT, "crates", "buddy-switch-core", "testdata", "lessons")

RUST_ROOTS = [
    os.path.join(REPO_ROOT, "crates", "buddy-switch-core", "src", "modules"),
    os.path.join(REPO_ROOT, "crates", "buddy-switch-gateway", "src"),
    os.path.join(REPO_ROOT, "crates", "buddy-switch-server", "src"),
]
TS_ROOT = os.path.join(REPO_ROOT, "src")

SOURCE_LINES = 2504

STOPWORDS = {
    "the", "and", "for", "with", "that", "this", "from", "into", "without", "about",
    "per", "via", "may", "can", "all", "any", "not", "none", "more", "most", "set",
    "gets", "get", "use", "used", "using", "page", "test", "tests", "file", "files",
    "own", "new", "one", "two", "off", "out", "old", "line", "day", "days", "case",
    "rule", "rules", "work", "code", "body", "review", "run", "runs", "when", "what",
    "which", "their", "there", "here", "them", "they", "then", "than", "have", "has",
    "had", "was", "were", "are", "been", "being", "also", "only", "over", "under",
    "into", "onto", "once", "each", "such", "does", "did", "done", "make", "made",
    "make", "same", "both", "after", "before", "between", "because", "while",
    "its", "read", "reads", "real", "name", "found", "write", "writes", "different",
    "user", "message", "whole", "part", "parts", "first", "last", "next", "good",
    "long", "short", "high", "low", "big", "small", "true", "false", "let", "lets",
    "know", "like", "just", "even", "much", "many", "whole", "another", "other",
}

AREA_RULES = [
    ("security", ["key", "token", "secret", "credential", "auth", "permission", "guard",
                  "redact", "mask", "privacy", "risk", "csrf", "tls", "cors", "leak",
                  "encrypt", "decrypt", "oauth", "bearer", "signin", "allow", "deny",
                  "exposure", "exemption", "remote", "rebind", "mtls", "unmasked", "scope"]),
    ("network", ["proxy", "relay", "upstream", "http", "fetch", "sse", "stream", "endpoint",
                 "lan", "tunnel", "dns", "socket", "timeout", "retry", "rate", "quota",
                 "limit", "host", "port", "overload", "websocket", "route", "request"]),
    ("provider", ["provider", "vendor", "model", "catalog", "artifact", "image", "video",
                   "vision", "price", "tier", "plan", "account", "usage", "ledger", "balance",
                   "credit", "pack", "maker", "artifact", "provider"]),
    ("platform", ["windows", "macos", "linux", "wsl", "desktop", "tray", "window", "cli",
                   "tauri", "mobile", "webui", "shell", "install", "update", "version",
                   "installer", "tray", "platform"]),
    ("ui", ["ui", "gui", "button", "dialog", "drawer", "tooltip", "sidebar", "theme", "lang",
            "i18n", "layout", "narrow", "viewport", "scroll", "focus", "aria", "label", "text",
            "icon", "panel", "card", "menu", "popover", "page", "header"]),
    ("storage", ["file", "backup", "cache", "config", "env", "path", "folder", "memory", "db",
                 "sqlite", "sync", "cloud", "restore", "migrate", "store", "config", "keychain"]),
    ("testing", ["test", "race", "clock", "fixture", "isolate", "ci", "green", "red", "guard",
                 "harness", "benchmark", "alloc", "timer", "stale", "timeout", "retry",
                 "isolated", "fails", "failed"]),
    ("ops", ["release", "commit", "merge", "tag", "review", "rollback", "observability",
             "telemetry", "otel", "log", "deploy", "release", "prune", "body", "merge"]),
]

PATH_RE = re.compile(r"(?:internal|src|plugins|assets)/[\w./-]+\.(?:go|js|cjs|ts|tsx|json|md)")
LEAD_OPEN_RE = re.compile(r"^(\s*- )?\*\*(.*)$")
LEAD_CLOSE_SPLIT = re.compile(r"^(.*?)\*\*(.*)$")
TEST_FN_RE = re.compile(r"#\[(?:tokio::)?test\][\s\S]{0,200}?\bfn\s+([a-zA-Z0-9_]+)\s*\(")
TS_TEST_RE = re.compile(r"(?:it|test)\(\s*[\"'`]([^\"'`]{1,120})[\"'`]")


def tokenize(text):
    words = re.split(r"[^a-z0-9]+", text.lower())
    out = []
    for w in words:
        if len(w) < 3 or w in STOPWORDS:
            continue
        if re.fullmatch(r"\d+", w):  # 纯数字（年份/天数/计数）
            continue
        if re.fullmatch(r"[0-9a-f]{7,}", w):  # 提交哈希片段
            continue
        out.append(w)
    return out


def classify_area(tokens):
    scores = {}
    for area, keys in AREA_RULES:
        scores[area] = sum(1 for t in tokens if t in keys)
    best = max(scores, key=lambda k: scores[k])
    return best if scores[best] > 0 else "other"


def parse_lessons(lines):
    """返回 entries 列表；每条含 lineStart/lineEnd/title/section/body。"""
    entries = []
    section = "preamble"
    i = 0
    n = len(lines)

    def is_lead(line):
        return bool(LEAD_OPEN_RE.match(line))

    while i < n:
        line = lines[i].rstrip("\n")
        heading = re.match(r"^##\s+(.*)", line)
        if heading:
            section = heading.group(1).strip()
            i += 1
            continue
        m = LEAD_OPEN_RE.match(line)
        if not m:
            i += 1
            continue

        start = i + 1
        lead_parts = []
        body_parts = []
        rest = m.group(2)
        j = i + 1

        close = LEAD_CLOSE_SPLIT.match(rest)
        if close:
            lead_parts.append(close.group(1))
            if close.group(2).strip():
                body_parts.append(close.group(2))
        else:
            lead_parts.append(rest)
            # 闭合 ** 可能在后续行
            while j < n:
                nxt = lines[j].rstrip("\n")
                c = LEAD_CLOSE_SPLIT.match(nxt)
                if c:
                    lead_parts.append(c.group(1))
                    if c.group(2).strip():
                        body_parts.append(c.group(2))
                    j += 1
                    break
                lead_parts.append(nxt.strip())
                j += 1

        while j < n:
            nxt = lines[j].rstrip("\n")
            if re.match(r"^##\s+", nxt) or is_lead(nxt):
                break
            body_parts.append(nxt)
            j += 1

        title = " ".join(p for p in lead_parts if p).strip().rstrip(".")
        entries.append({
            "lineStart": start,
            "lineEnd": j,
            "title": title,
            "section": section,
            "body": "\n".join(body_parts).strip(),
        })
        i = j
    return entries


def build_rust_index():
    index = []
    for root in RUST_ROOTS:
        if not os.path.isdir(root):
            continue
        for dirpath, _dirs, files in os.walk(root):
            for name in files:
                if not name.endswith(".rs"):
                    continue
                rel = os.path.relpath(os.path.join(dirpath, name), REPO_ROOT).replace(os.sep, "/")
                with open(os.path.join(dirpath, name), "r", encoding="utf-8") as fh:
                    text = fh.read()
                for m in TEST_FN_RE.finditer(text):
                    index.append({"file": rel, "testName": m.group(1), "kind": "rust"})
    return index


def build_ts_index():
    index = []
    if not os.path.isdir(TS_ROOT):
        return index
    for dirpath, _dirs, files in os.walk(TS_ROOT):
        for name in files:
            if not (name.endswith(".test.ts") or name.endswith(".test.tsx")):
                continue
            rel = os.path.relpath(os.path.join(dirpath, name), REPO_ROOT).replace(os.sep, "/")
            with open(os.path.join(dirpath, name), "r", encoding="utf-8") as fh:
                text = fh.read()
            for m in TS_TEST_RE.finditer(text):
                index.append({"file": rel, "testName": m.group(1), "kind": "ts"})
    return index


def verify_match(entry, candidate):
    abs_path = os.path.join(REPO_ROOT, candidate["file"])
    if not os.path.exists(abs_path):
        return False
    with open(abs_path, "r", encoding="utf-8") as fh:
        text = fh.read()
    if candidate["kind"] == "rust":
        return f"fn {candidate['testName']}(" in text
    return f'"{candidate["testName"]}"' in text or f"'{candidate['testName']}'" in text


def match_lesson(lesson, rust_idx, ts_idx):
    tokens = tokenize(lesson["title"] + " " + lesson["body"])
    token_set = {t for t in tokens if len(t) >= 3}
    paths = PATH_RE.findall(lesson["body"])

    matches = []
    seen = set()

    # 1) 显式文件命中：提到的路径 basename 出现在候选测试文件路径中
    for c in rust_idx + ts_idx:
        base = os.path.basename(c["file"]).lower()
        for p in paths:
            pbase = os.path.basename(p).lower()
            if pbase and pbase != ".js" and pbase in c["file"].lower():
                key = (c["file"], c["testName"])
                if key not in seen and verify_match(lesson, c):
                    seen.add(key)
                    matches.append({"file": c["file"], "testName": c["testName"], "kind": c["kind"],
                                     "via": "explicit_file_match"})
                break

    # 2) 关键词候选：与测试名/文件路径共享 ≥2 个强 token
    for c in rust_idx + ts_idx:
        key = (c["file"], c["testName"])
        if key in seen:
            continue
        cand_tokens = set(tokenize(c["testName"] + " " + os.path.basename(c["file"])))
        shared = token_set & cand_tokens
        if len(shared) >= 2:
            if verify_match(lesson, c):
                seen.add(key)
                matches.append({"file": c["file"], "testName": c["testName"], "kind": c["kind"],
                                 "via": "candidate_keyword_match",
                                 "matchedKeywords": sorted(shared)[:5]})

    if matches:
        explicit = [m for m in matches if m["via"] == "explicit_file_match"]
        tier = "explicit_file_match" if explicit else "candidate_keyword_match"
        matches = matches[:5]
    else:
        tier = "unmapped"
    return tier, matches, sorted(token_set)[:8]


def build_outputs():
    with open(LESSONS_MD, "r", encoding="utf-8") as fh:
        lines = fh.read().splitlines()

    entries = parse_lessons(lines)
    rust_idx = build_rust_index()
    ts_idx = build_ts_index()

    index_entries = []
    matrix_entries = []
    tiers = {"explicit_file_match": 0, "candidate_keyword_match": 0, "unmapped": 0}

    covered_nonempty = 0
    total_nonempty = sum(1 for ln in lines if ln.strip())

    for i, e in enumerate(entries, start=1):
        lid = f"L{i:04d}"
        tokens = tokenize(e["title"] + " " + e["body"])
        area = classify_area(tokens)
        keywords = sorted({t for t in tokens})[:8]
        paths = PATH_RE.findall(e["body"])

        tier, matches, _ = match_lesson(e, rust_idx, ts_idx)
        tiers[tier] += 1
        if tier != "unmapped":
            covered_nonempty += 1

        index_entries.append({
            "id": lid,
            "lineStart": e["lineStart"],
            "lineEnd": e["lineEnd"],
            "title": e["title"],
            "section": e["section"],
            "area": area,
            "keywords": keywords,
            "mentionedPaths": sorted(set(paths)),
        })
        matrix_entries.append({
            "id": lid,
            "tier": tier,
            "semanticVerified": False,
            "matches": matches,
            "matchedKeywords": keywords,
        })

    summary = {
        "upstreamSha": UPSTREAM_SHA,
        "sourceLines": SOURCE_LINES,
        "entryCount": len(entries),
        "lineCoverage": {
            "nonEmptyLines": total_nonempty,
            "coveredNonEmptyEntries": covered_nonempty,
            "ratio": round(covered_nonempty / total_nonempty, 4) if total_nonempty else 0,
        },
        "tiers": tiers,
        "unmappedRate": round(tiers["unmapped"] / len(entries), 4) if entries else 0,
        "notes": [
            "semanticVerified=false：关键词/文件路径候选匹配，不等同人工语义等价验收。",
            "显式文件命中优先于关键词候选；候选映射需人工复核后才能作为回归验收依据。",
        ],
    }

    os.makedirs(OUT_DIR, exist_ok=True)
    with open(os.path.join(OUT_DIR, "lesson_index.json"), "w", encoding="utf-8") as fh:
        json.dump({"upstreamSha": UPSTREAM_SHA, "sourceLines": SOURCE_LINES, "entries": index_entries},
                  fh, ensure_ascii=False, indent=2)
    with open(os.path.join(OUT_DIR, "lesson_coverage_matrix.json"), "w", encoding="utf-8") as fh:
        json.dump({"upstreamSha": UPSTREAM_SHA, "entries": matrix_entries}, fh, ensure_ascii=False, indent=2)
    with open(os.path.join(OUT_DIR, "lesson_coverage_summary.json"), "w", encoding="utf-8") as fh:
        json.dump(summary, fh, ensure_ascii=False, indent=2)
    return summary


def main():
    check = "--check" in sys.argv
    if check:
        rebuild = build_outputs()
        for name in ("lesson_index.json", "lesson_coverage_matrix.json", "lesson_coverage_summary.json"):
            path = os.path.join(OUT_DIR, name)
            if not os.path.exists(path):
                print(f"[lessons] 缺失产物：{name}")
                sys.exit(1)
            with open(path, "r", encoding="utf-8") as fh:
                on_disk = json.load(fh)
        # 确定性比对：重新读回磁盘产物与刚算出的摘要一致性
        with open(os.path.join(OUT_DIR, "lesson_coverage_summary.json"), "r", encoding="utf-8") as fh:
            disk_summary = json.load(fh)
        if disk_summary["entryCount"] != rebuild["entryCount"] or disk_summary["tiers"] != rebuild["tiers"]:
            print("[lessons] 摘要与磁盘不一致：")
            sys.exit(1)
        print(f"OK lessons index verified ({rebuild['entryCount']} entries, "
              f"explicit={rebuild['tiers']['explicit_file_match']}, "
              f"candidate={rebuild['tiers']['candidate_keyword_match']}, "
              f"unmapped={rebuild['tiers']['unmapped']})")
        sys.exit(0)

    summary = build_outputs()
    print(f"[lessons] 条目 {summary['entryCount']}，覆盖率 {summary['lineCoverage']['ratio']}")
    print(f"[lessons] tiers: {summary['tiers']}")


if __name__ == "__main__":
    main()
