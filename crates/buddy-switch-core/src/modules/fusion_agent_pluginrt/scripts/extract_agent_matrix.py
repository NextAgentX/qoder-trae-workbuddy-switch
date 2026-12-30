#!/usr/bin/env python3
"""Extract the Magpie agent client descriptor matrix (MG-10-01) from upstream Go source.

Scope: read-only scan of `<MG>/internal/agent/` non-test `.go` files. Every
composite literal of shape `Agent{...}` / `&Agent{...}` (and the VS Code
family's `vscodeKind{...}` records) that carries an `ID` is parsed for its
statically extractable descriptor fields. Go closure / function-call fields
cannot be statically evaluated: their raw source expression is preserved under
`sourceExpr` rather than replaced with a fabricated literal.

Modes:
  (default)  write canonical golden JSON next to this script's sibling `data/`.
  --check    regenerate in memory and compare against the committed golden;
             exit 0 when identical, 1 otherwise.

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
AGENT_DIR_REL = "internal/agent"
UPSTREAM_SHA = "1161d7fa77716470b9113980abd2404f0cfa0b2b"

# Descriptor fields extracted as plain static values.
STRING_FIELDS = [
    "ID", "Name", "Icon", "Bin", "Dir", "Path", "Plugin", "Website",
    "Description", "Spelled",
]
LIST_FIELDS = ["Aliases", "UA"]
BOOL_FIELDS = ["ListsModels", "MenuLive", "NoNames", "Nested", "ListOnly"]

LITERAL_TYPES = ("Agent", "vscodeKind")


def strip_go_string(s: str, i: int) -> tuple[str, int]:
    """Consume a Go double-quoted string starting at index i (opening quote)."""
    assert s[i] == '"'
    i += 1
    out = []
    while i < len(s):
        ch = s[i]
        if ch == "\\" and i + 1 < len(s):
            nxt = s[i + 1]
            escape = {
                "n": "\n", "t": "\t", "r": "\r", '"': '"', "\\": "\\",
                "0": "\0", "'": "'",
            }
            out.append(escape.get(nxt, nxt))
            i += 2
            continue
        if ch == '"':
            return "".join(out), i + 1
        out.append(ch)
        i += 1
    raise ValueError("unterminated Go string")


def parse_string_list(body: str) -> list[str]:
    """Parse quoted strings out of a `[]string{...}` / `[]any{...}` body."""
    out: list[str] = []
    i = 0
    while i < len(body):
        if body[i] == '"':
            val, i = strip_go_string(body, i)
            out.append(val)
        else:
            i += 1
    return out


def match_braces(text: str, open_idx: int) -> tuple[int, int]:
    """Return (content_start, close_idx) for the `{` at open_idx."""
    assert text[open_idx] == "{"
    depth = 0
    i = open_idx
    n = len(text)
    while i < n:
        ch = text[i]
        if ch == '"':
            _, i = strip_go_string(text, i)
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            # line comment: skip to EOL
            while i < n and text[i] != "\n":
                i += 1
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            i += 2
            while i < n and not (text[i] == "*" and text[i + 1] == "/"):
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
    raise ValueError("unbalanced braces")


def strip_comments(text: str) -> str:
    """Remove Go line/block comments, leaving string literals intact."""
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


def split_top_level(body: str) -> list[str]:
    """Split a struct body on top-level commas."""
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


def parse_field(entry: str) -> tuple[str, str]:
    colon = entry.find(":")
    if colon < 0:
        return "", entry.strip()
    return entry[:colon].strip(), entry[colon + 1:].strip()


def extract_literals(text: str, source_rel: str) -> list[dict]:
    """Find every descriptor literal in one file's text."""
    entries: list[dict] = []
    for lit_type in LITERAL_TYPES:
        for m in re.finditer(rf"&?\b{re.escape(lit_type)}\s*\{{", text):
            brace = text.find("{", m.start())
            try:
                body_start, close = match_braces(text, brace)
            except ValueError:
                continue
            body = strip_comments(text[body_start:close])
            fields = split_top_level(body)
            if len(fields) < 2:
                # skip bare `Agent{ID: "x"}` self-reference dummy literals
                continue
            key_alias = {}
            if lit_type == "vscodeKind":
                key_alias = {"id": "ID", "name": "Name", "bin": "Bin",
                              "aliases": "Aliases", "ua": "UA", "folder": "Folder"}
            rec: dict = {"_type": lit_type, "source": source_rel}
            exprs: dict[str, str] = {}
            for entry in fields:
                key, raw = parse_field(entry)
                if not key:
                    continue
                key = key_alias.get(key, key)
                if key == "Folder":
                    exprs[key] = raw
                    continue
                if key in STRING_FIELDS:
                    if raw.startswith('"'):
                        val, _ = strip_go_string(raw, raw.index('"'))
                        rec[key] = val
                    else:
                        exprs[key] = raw
                elif key in LIST_FIELDS:
                    list_m = re.search(r"\{([^{}]*)\}", raw)
                    if list_m:
                        rec[key] = parse_string_list(list_m.group(1))
                    else:
                        exprs[key] = raw
                elif key in BOOL_FIELDS:
                    if raw == "true":
                        rec[key] = True
                    elif raw == "false":
                        rec[key] = False
                    else:
                        exprs[key] = raw
                else:
                    # closure / call / unmodelled field: keep raw source.
                    if raw:
                        exprs[key] = raw
            if "ID" not in rec:
                continue
            if exprs:
                rec["sourceExpr"] = exprs
            entries.append(rec)
    return entries


def collect(upstream: str) -> list[dict]:
    agent_dir = Path(upstream) / AGENT_DIR_REL
    all_entries: list[dict] = []
    for go_file in sorted(agent_dir.glob("*.go")):
        if go_file.name.endswith("_test.go"):
            continue
        text = go_file.read_text(encoding="utf-8", errors="replace")
        rel = f"{AGENT_DIR_REL}/{go_file.name}"
        all_entries.extend(extract_literals(text, rel))

    # Deduplicate by ID; first occurrence wins.
    by_id: dict[str, dict] = {}
    for rec in all_entries:
        rid = rec["ID"]
        if not rec.get("Name"):
            # bare method-call dummy like `(&Agent{ID: "x"}).InstalledVersion()`
            continue
        if rid not in by_id:
            by_id[rid] = rec
    merged = list(by_id.values())

    # Normalise: ensure list fields exist as lists, sort aliases deterministically.
    out: list[dict] = []
    for rec in merged:
        kind = rec.pop("_type")
        icon = rec.pop("Icon", "")
        if kind == "vscodeKind" and not icon:
            icon = "vscode"  # vscodeOf sets Icon: "vscode" for the whole family
        norm: dict = {
            "id": rec.pop("ID"),
            "name": rec.pop("Name", ""),
            "icon": icon,
            "bin": rec.pop("Bin", ""),
            "dir": rec.pop("Dir", ""),
            "path": rec.pop("Path", ""),
            "plugin": rec.pop("Plugin", ""),
            "website": rec.pop("Website", ""),
            "description": rec.pop("Description", ""),
            "spelled": rec.pop("Spelled", ""),
            "aliases": sorted(rec.pop("Aliases", [])),
            "ua": sorted(rec.pop("UA", [])),
            "lists_models": rec.pop("ListsModels", False),
            "menu_live": rec.pop("MenuLive", False),
            "no_names": rec.pop("NoNames", False),
            "nested": rec.pop("Nested", False),
            "list_only": rec.pop("ListOnly", False),
            "source_file": rec.pop("source"),
            "literal_type": kind,
        }
        exprs = rec.pop("sourceExpr", None)
        if exprs:
            norm["sourceExpr"] = exprs
        # drop any stray keys that slipped through
        out.append(norm)
    out.sort(key=lambda r: r["id"])
    return out


def canonical(agents: list[dict]) -> str:
    return json.dumps(agents, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def build_document(agents: list[dict]) -> dict:
    alias_total = sum(len(a["aliases"]) for a in agents)
    manifest = {
        "upstream_sha": UPSTREAM_SHA,
        "generated_from": AGENT_DIR_REL,
        "entry_count": len(agents),
        "unique_ids": len({a["id"] for a in agents}),
        "alias_total": alias_total,
        "note": (
            "Static descriptor set extracted from Go source literals; closure "
            "and call-result fields are preserved under sourceExpr, not fabricated."
        ),
    }
    body = {"manifest": manifest, "agents": agents}
    digest = hashlib.sha256(canonical(body).encode("utf-8")).hexdigest()
    manifest["manifest_sha256"] = digest
    return body


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--upstream", default=UPSTREAM_DEFAULT)
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--out", default=None)
    args = ap.parse_args()

    agents = collect(args.upstream)
    doc = build_document(agents)

    here = Path(__file__).resolve().parent
    data_dir = here.parent / "data"
    out_path = Path(args.out) if args.out else data_dir / "agent_matrix_golden.json"

    if args.check:
        if not out_path.exists():
            print(f"[check] golden missing: {out_path}", file=sys.stderr)
            return 1
        committed = json.loads(out_path.read_text(encoding="utf-8"))
        current = json.loads(json.dumps(doc, ensure_ascii=False))
        if committed != current:
            print("[check] golden mismatch: regenerate extract_agent_matrix.py output",
                  file=sys.stderr)
            old_ids = {a["id"] for a in committed.get("agents", [])}
            new_ids = {a["id"] for a in current.get("agents", [])}
            print(f"[check] missing={sorted(old_ids - new_ids)}", file=sys.stderr)
            print(f"[check] added={sorted(new_ids - old_ids)}", file=sys.stderr)
            return 1
        print(f"[check] OK: {len(agents)} entries, sha256={doc['manifest']['manifest_sha256']}")
        return 0

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(
        json.dumps(doc, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    print(f"[write] {out_path}")
    print(f"[write] entries={len(agents)} unique_ids={len({a['id'] for a in agents})} "
          f"aliases={sum(len(a['aliases']) for a in agents)} "
          f"sha256={doc['manifest']['manifest_sha256']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
