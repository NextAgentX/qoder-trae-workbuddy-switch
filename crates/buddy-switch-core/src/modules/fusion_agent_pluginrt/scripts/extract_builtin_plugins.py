#!/usr/bin/env python3
"""Extract the 15 built-in plugin manifests (MG-10-01 companion) from upstream.

Reads `plugins/all/all.go` for the real aggregate order, then each plugin's
`pluginrt.Manifest{...}` registration and its optional `Settings` struct.
Closure / call-result fields (Apply, InUse, Leave) are recorded as booleans
("has_apply" etc.) rather than fabricated bodies.

Modes: default writes `data/builtin_plugins_golden.json`; `--check` diffs it.
Python: standard library only.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys
from pathlib import Path

UPSTREAM_DEFAULT = (
    "/home/user/Doubao/chats/38412532716016421/work/"
    "fusion-w5-upstream/magpie-1161d7fa77716470b9113980abd2404f0cfa0b2b"
)
PLUGINS_REL = "plugins"
ALL_REL = "plugins/all/all.go"
UPSTREAM_SHA = "1161d7fa77716470b9113980abd2404f0cfa0b2b"

EXPECTED = {
    "budget", "gateway", "groups", "library", "middleware", "otel", "redact",
    "rotation", "routing", "search", "sessions", "skydive", "tools", "usage",
    "warmups",
}


def strip_go_string(s: str, i: int) -> tuple[str, int]:
    assert s[i] == '"'
    i += 1
    out: list[str] = []
    while i < len(s):
        ch = s[i]
        if ch == "\\" and i + 1 < len(s):
            nxt = s[i + 1]
            out.append({"n": "\n", "t": "\t", "r": "\r", '"': '"',
                        "\\": "\\", "0": "\0"}.get(nxt, nxt))
            i += 2
            continue
        if ch == '"':
            return "".join(out), i + 1
        out.append(ch)
        i += 1
    raise ValueError("unterminated string")


def match_braces(text: str, open_idx: int) -> tuple[int, int]:
    assert text[open_idx] == "{"
    depth = 0
    i = open_idx
    while i < len(text):
        ch = text[i]
        if ch == '"':
            _, i = strip_go_string(text, i)
            continue
        if ch == "/" and i + 1 < len(text) and text[i + 1] == "/":
            while i < len(text) and text[i] != "\n":
                i += 1
            continue
        if ch == "/" and i + 1 < len(text) and text[i + 1] == "*":
            i += 2
            while i < len(text) and not (text[i] == "*" and text[i + 1] == "/"):
                i += 1
            i += 2
            continue
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return open_idx + 1, i
        i += 1
    raise ValueError("unbalanced")


def strip_comments(text: str) -> str:
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        if ch == '"':
            prev = i
            _, i = strip_go_string(text, i)
            out.append(text[prev:i])
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            while i < n and text[i] != "\n":
                i += 1
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            i += 2
            while i < n and not (text[i] == "*" and text[i + 1] == "/"):
                i += 1
            i += 2
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def split_top(body: str) -> list[str]:
    parts: list[str] = []
    depth = 0
    i = 0
    start = 0
    while i < len(body):
        ch = body[i]
        if ch == '"':
            _, i = strip_go_string(body, i)
            continue
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(body[start:i].strip())
            start = i + 1
        i += 1
    tail = body[start:].strip()
    if tail:
        parts.append(tail)
    return parts


def quoted_list(raw: str) -> list[str]:
    m = re.search(r"\{([^{}]*)\}", raw)
    if not m:
        return []
    out: list[str] = []
    i = 0
    body = m.group(1)
    while i < len(body):
        if body[i] == '"':
            val, i = strip_go_string(body, i)
            out.append(val)
        else:
            i += 1
    return out


def parse_manifest(body: str) -> dict:
    rec: dict = {}
    parts: dict[str, str] = {}
    for entry in split_top(body):
        colon = entry.find(":")
        if colon < 0:
            continue
        key = entry[:colon].strip()
        raw = entry[colon + 1:].strip()
        parts[key] = raw
    for k in ("ID", "API", "Name", "Sub", "About", "One", "Many", "Opens", "SetAt"):
        if k in parts:
            raw = parts[k]
            if raw.startswith('"'):
                val, _ = strip_go_string(raw, raw.index('"'))
                rec[k.lower()] = val
            else:
                rec[k.lower()] = None
    for k in ("Requires", "Provides"):
        if k in parts:
            rec[k.lower()] = quoted_list(parts[k])
        else:
            rec[k.lower()] = []
    for k in ("Essential", "Optional"):
        if k in parts:
            rec[k.lower()] = parts[k] == "true"
        else:
            rec[k.lower()] = False
    rec["has_apply"] = "Apply" in parts
    rec["has_leave"] = "Leave" in parts
    rec["has_inuse"] = "InUse" in parts
    # Parts: []pluginrt.Part{{Slot: "nav.page", Key: "gateway"}, ...}
    parts_out: list[dict] = []
    if "Parts" in parts:
        block = parts["Parts"]
        for inner in re.findall(r"\{([^{}]*)\}", block):
            slot = key_val(inner, "Slot")
            keyv = key_val(inner, "Key")
            if slot or keyv:
                parts_out.append({"slot": slot, "key": keyv})
    rec["parts"] = parts_out
    # Client: []string{...}
    rec["client"] = quoted_list(parts.get("Client", "[]"))
    return rec


def key_val(entry: str, field: str) -> str:
    for e in split_top(entry):
        colon = e.find(":")
        if colon >= 0 and e[:colon].strip() == field:
            raw = e[colon + 1:].strip()
            if raw.startswith('"'):
                val, _ = strip_go_string(raw, raw.index('"'))
                return val
    return ""


def parse_settings(text: str) -> list[dict]:
    m = re.search(r"type Settings struct \{(.*?)\n\}", text, re.S)
    if not m:
        return []
    defaults = settings_defaults(text)
    fields: list[dict] = []
    for line in m.group(1).splitlines():
        line = line.strip()
        tag_m = re.search(r'`([^`]*)`', line)
        if not tag_m:
            continue
        tags = parse_tags(tag_m.group(1))
        json_name = tags.get("json", "")
        if not json_name or json_name == "-":
            continue
        # field line: <Name> <GoType> `tags`
        head = line[:tag_m.start()].strip().split()
        gotype = head[0] if head else ""
        gtype = head[1] if len(head) >= 2 else ""
        type_map = {"bool": "boolean", "int": "integer", "int32": "integer",
                    "int64": "integer", "float64": "number", "string": "string"}
        f: dict = {
            "key": json_name,
            "type": type_map.get(gtype, gtype),
            "title": tags.get("title", ""),
            "description": tags.get("description", ""),
            "enum": [e.strip() for e in tags.get("enum", "").split(",") if e.strip()],
        }
        if "min" in tags:
            f["min"] = float(tags["min"])
        if "max" in tags:
            f["max"] = float(tags["max"])
        if gotype in defaults:
            f["default"] = defaults[gotype]
        fields.append(f)
    return fields


def settings_defaults(text: str) -> dict[str, object]:
    """Read field values out of a `Settings{Key: value, ...}` registration literal."""
    m = re.search(r"Settings\{([^{}]*)\}", text)
    if not m:
        return {}
    out: dict[str, object] = {}
    for entry in split_top(m.group(1)):
        colon = entry.find(":")
        if colon < 0:
            continue
        key = entry[:colon].strip()
        raw = entry[colon + 1:].strip()
        if raw.startswith('"'):
            val, _ = strip_go_string(raw, raw.index('"'))
            out[key] = val
        elif raw == "true":
            out[key] = True
        elif raw == "false":
            out[key] = False
        elif re.fullmatch(r"-?\d+", raw):
            out[key] = int(raw)
        elif re.fullmatch(r"-?\d+\.\d+", raw):
            out[key] = float(raw)
    return out


def parse_tags(tag_str: str) -> dict[str, str]:
    out: dict[str, str] = {}
    for k, v in re.findall(r'(\w+):"([^"]*)"', tag_str):
        out[k] = v
    return out


def collect(upstream: str) -> dict:
    all_text = (Path(upstream) / ALL_REL).read_text(encoding="utf-8")
    order = re.findall(r'"github.com/yetone/magpie/plugins/([^"]+)"', all_text)
    plugins: list[dict] = []
    for name in order:
        pdir = Path(upstream) / PLUGINS_REL / name
        go_files = [f for f in pdir.glob("*.go") if not f.name.endswith("_test.go")]
        raw_text = "\n".join(f.read_text(encoding="utf-8", errors="replace")
                             for f in go_files)
        mm = re.search(r"Manifest\{", raw_text)
        brace = raw_text.find("{", mm.start())
        body_start, close = match_braces(raw_text, brace)
        rec = parse_manifest(strip_comments(raw_text[body_start:close]))
        rec["id"] = name
        rec["settings"] = parse_settings(raw_text)
        plugins.append(rec)
    ids = {p["id"] for p in plugins}
    missing = EXPECTED - ids
    extra = ids - EXPECTED
    manifest = {
        "upstream_sha": UPSTREAM_SHA,
        "generated_from": PLUGINS_REL,
        "order": order,
        "plugin_count": len(plugins),
        "missing": sorted(missing),
        "extra": sorted(extra),
    }
    body = {"manifest": manifest, "plugins": plugins}
    digest = hashlib.sha256(json.dumps(body, ensure_ascii=False,
                                       sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    manifest["manifest_sha256"] = digest
    return body


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--upstream", default=UPSTREAM_DEFAULT)
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--out", default=None)
    args = ap.parse_args()

    doc = collect(args.upstream)
    here = Path(__file__).resolve().parent
    out_path = Path(args.out) if args.out else here.parent / "data" / "builtin_plugins_golden.json"

    if args.check:
        if not out_path.exists():
            print(f"[check] golden missing: {out_path}", file=sys.stderr)
            return 1
        committed = json.loads(out_path.read_text(encoding="utf-8"))
        if committed != json.loads(json.dumps(doc, ensure_ascii=False)):
            print("[check] plugin golden mismatch", file=sys.stderr)
            return 1
        print(f"[check] OK: {len(doc['plugins'])} plugins, "
              f"sha256={doc['manifest']['manifest_sha256']}")
        return 0

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(doc, ensure_ascii=False, indent=2,
                                   sort_keys=True) + "\n", encoding="utf-8")
    print(f"[write] {out_path}")
    print(f"[write] plugins={len(doc['plugins'])} order={doc['manifest']['order']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
