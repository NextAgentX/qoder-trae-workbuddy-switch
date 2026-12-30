#!/usr/bin/env python3
"""Extract the Magpie CLI contract (command tree, flags, gateway-key section,
help/--json schema) from the fixed upstream Go source.

Only the Python standard library is used (no `re`, no `tempfile`): all source
scanning is hand-written string parsing. The output is a canonical JSON
manifest (`data/cli_contract_golden.json`) whose SHA-256 is recorded in the
manifest itself; `--check` recomputes the manifest and verifies the hash.

Upstream source anchor (read-only, fixed SHA):
  MG = .../magpie-1161d7fa77716470b9113980abd2404f0cfa0b2b
"""

from __future__ import annotations

import hashlib
import json
import os
import sys
from pathlib import Path

REPO_DEFAULT = Path(
    "/home/user/Doubao/chats/38412532716016421/work/"
    "fusion-w5-upstream/magpie-1161d7fa77716470b9113980abd2404f0cfa0b2b"
)

CLI_DIR = "internal/cli"
GATEWAY_KEY_FILE = "internal/cli/gateway_keys_cli.go"
MAIN_FILE = "internal/cli/main.go"
FLAGS_FILE = "internal/cli/flags_cli.go"
HELP_FILE = "internal/cli/help_cli.go"
ACCESS_DIR = "internal/access"

# helpFor dispatch mapping, transcribed from upstream help_cli.go switch:
# canonical command -> (usage constant name, subcommand -> usage constant name)
HELP_FOR_USAGE = {
    "model": ("modelUsage", {"spec": "specUsage", "specs": "specUsage"}),
    "group": ("groupUsage", {"rule": "ruleUsage", "rules": "ruleUsage"}),
    "groups": ("groupUsage", {"rule": "ruleUsage", "rules": "ruleUsage"}),
    "library": ("libraryUsage", {
        "project": "libraryProjectUsage", "projects": "libraryProjectUsage",
        "plugin": "libraryPluginUsage", "plugins": "libraryPluginUsage",
    }),
    "lib": ("libraryUsage", {
        "project": "libraryProjectUsage", "projects": "libraryProjectUsage",
        "plugin": "libraryPluginUsage", "plugins": "libraryPluginUsage",
    }),
    "plugin": ("pluginUsage", {}),
    "plugins": ("pluginUsage", {}),
    "provider": ("providerUsage", {}),
    "providers": ("providerUsage", {}),
    "agent": ("agentConfigUsage", {"uninstall": "agentUninstallUsage"}),
    "agents": ("agentUninstallUsage", {"config": "agentConfigUsage"}),
    "quota": ("quotaUsage", {}),
    "quotas": ("quotaUsage", {}),
    "route": ("routeUsage", {}),
    "doctor": ("doctorUsage", {}),
    "statusline": ("statuslineUsage", {}),
    "status": ("statusUsage", {}),
    "mtls": ("mtlsUsage", {}),
    "https": ("httpsUsage", {}),
    "lan": ("lanUsage", {}),
    "heap": ("heapUsage", {}),
    "cpu": ("cpuUsage", {}),
    "goroutines": ("goroutinesUsage", {}),
    "log": ("logUsage", {}),
    "logs": ("logUsage", {}),
    "sessions": ("sessionsUsage", {
        "search": "sessionsSearchUsage", "show": "sessionsShowUsage",
    }),
    "search": ("searchUsage", {}),
    "artifacts": ("artifactsUsage", {}),
    "artifact": ("artifactsUsage", {}),
    "tool": ("toolUsage", {}),
    "tools": ("toolUsage", {}),
    "visible": ("visibleUsage", {}),
    "webdav": ("webdavUsage", {}),
    "dav": ("webdavUsage", {}),
    "s3": ("s3Usage", {}),
    "github": ("githubUsage", {}),
    "azure": ("azureUsage", {}),
    "drive": ("driveUsage", {}),
    "gdrive": ("driveUsage", {}),
    "claude-code": ("claudeCodeUsage", {}),
    "settings": ("settingsUsage", {}),
}

# Commands passed through to another program's own flags (upstream passesWords).
PASSES_WORDS = {
    "mcp", "fast-tools", "claude-mcp-helper", "statusline", "tool", "tools",
}


# --------------------------------------------------------------------------- #
# Hand-written Go source helpers (no regex engine)
# --------------------------------------------------------------------------- #

def _strip_block_comments(src: str) -> str:
    out = []
    i, n = 0, len(src)
    while i < n:
        if src.startswith("//", i):
            j = src.find("\n", i)
            i = n if j < 0 else j
        elif src.startswith("/*", i):
            j = src.find("*/", i + 2)
            i = n if j < 0 else j + 2
        else:
            out.append(src[i])
            i += 1
    return "".join(out)


def _read_id(src: str, i: int) -> tuple[str, int]:
    j = i
    while j < len(src) and (src[j].isalnum() or src[j] == "_"):
        j += 1
    return src[i:j], j


def _skip_ws(src: str, i: int) -> int:
    while i < len(src) and src[i] in " \t\r\n":
        i += 1
    return i


def _brace_match(src: str, i: int) -> int:
    """Given src[i] == '{', return the index just past the matching '}'."""
    depth = 0
    while i < len(src):
        c = src[i]
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return i


def _read_lit(src: str, i: int):
    """Read a Go string literal starting at src[i]; return (text, next index)."""
    if src[i] == "`":
        j = src.find("`", i + 1)
        return src[i + 1:j], j + 1
    assert src[i] == '"'
    i += 1
    out = []
    while i < len(src):
        c = src[i]
        if c == '"':
            return "".join(out), i + 1
        if c == "\\":
            nxt = src[i + 1]
            esc = {"n": "\n", "t": "\t", "r": "\r", "\\": "\\",
                   '"': '"', "'": "'", "0": "\0"}
            out.append(esc.get(nxt, nxt))
            i += 2
        else:
            out.append(c)
            i += 1
    raise ValueError("unterminated string literal")


def _concat_lit(src: str, i: int) -> tuple[str, int]:
    """Read `<lit> [+ <lit>] ...` starting at i (whitespace/comments skipped)."""
    text, i = _read_lit(src, i)
    while True:
        j = i
        while j < len(src) and src[j] in " \t\r\n":
            j += 1
        if src.startswith("+", j):
            j += 1
            while j < len(src) and src[j] in " \t\r\n":
                j += 1
            if src[j] not in '`"':
                break
            part, j = _read_lit(src, j)
            text += part
            i = j
        else:
            break
    return text, i


def _quoted_strings(text: str) -> list[str]:
    """Every double-quoted literal in `text`, escape-aware."""
    out: list[str] = []
    i, n = 0, len(text)
    while i < n:
        if text[i] == '"':
            i += 1
            buf = []
            while i < n and text[i] != '"':
                if text[i] == "\\":
                    buf.append(text[i + 1])
                    i += 2
                else:
                    buf.append(text[i])
                    i += 1
            i += 1
            out.append("".join(buf))
        else:
            i += 1
    return out


def collect_usage_constants(src: str) -> dict[str, str]:
    """`const/var XUsage = <lit...>` declarations."""
    out: dict[str, str] = {}
    i, n = 0, len(src)
    while i < n:
        kw: str | None = None
        for k in ("const ", "var "):
            if src.startswith(k, i):
                kw = k
                break
        if kw is None:
            i += 1
            continue
        j = i + len(kw)
        ident, j = _read_id(src, j)
        if "Usage" not in ident:
            i = j
            continue
        j = _skip_ws(src, j)
        if src[j:j + 1] != "=":
            i = j
            continue
        j = _skip_ws(src, j + 1)
        if src[j:j + 1] not in '`"':
            i = j
            continue
        try:
            text, _ = _concat_lit(src, j)
        except ValueError:
            i = j
            continue
        out[ident] = text.strip("\n")
        i = j
    return out


def _func_body(src: str, fname: str) -> str | None:
    needle = "func " + fname + "("
    k = src.find(needle)
    if k < 0:
        return None
    b = src.find("{", k)
    if b < 0:
        return None
    e = _brace_match(src, b)
    return src[b + 1:e - 1]


def _case_clauses(body: str) -> list[str]:
    """The body of each `case ...:` clause in `body` (clause text up to ':')."""
    clauses: list[str] = []
    c = 0
    while True:
        ci = body.find("case ", c)
        if ci < 0:
            break
        colon = body.find(":", ci)
        if colon < 0:
            break
        clauses.append(body[ci:colon])
        c = colon + 1
    return clauses


def switch_cases(body: str, tag: str) -> list[str]:
    """Collect string literals from `switch <tag> { case "a", "b": ... }`."""
    cases: list[str] = []
    needle = "switch " + tag + " {"
    i = 0
    while True:
        s = body.find(needle, i)
        if s < 0:
            break
        b = body.find("{", s)
        e = _brace_match(body, b)
        sw = body[b + 1:e - 1]
        for clause in _case_clauses(sw):
            cases.extend(_quoted_strings(clause))
        i = s + 1
    return cases


def switch_arg_cases(body: str) -> list[str]:
    """Cases of any `switch args[N] { case "a", "b": ... }` switch."""
    cases: list[str] = []
    i = 0
    while True:
        s = body.find("switch args[", i)
        if s < 0:
            break
        b = body.find("{", s)
        e = _brace_match(body, b)
        sw = body[b + 1:e - 1]
        for clause in _case_clauses(sw):
            cases.extend(_quoted_strings(clause))
        i = s + 1
    return cases


def flag_cases(body: str) -> list[str]:
    """`case "--flag", "--alias":` entries inside a handler body."""
    out: list[str] = []
    for clause in _case_clauses(body):
        for lit in _quoted_strings(clause):
            if lit.startswith("--"):
                out.append(lit)
    seen = set()
    uniq = []
    for f in out:
        if f not in seen:
            seen.add(f)
            uniq.append(f)
    return uniq


def usage_literal(body: str) -> str:
    i = body.find("usage: magpie")
    if i < 0:
        return ""
    q = body.rfind('"', 0, i)
    if q < 0:
        return ""
    e = body.find('"', i)
    if e < 0:
        return ""
    return body[q + 1:e]


# --------------------------------------------------------------------------- #
# Main extraction
# --------------------------------------------------------------------------- #

def parse_known_flags(flags_src: str) -> list[dict]:
    b = flags_src.find("strings.Fields(")
    if b < 0:
        return []
    q = flags_src.find("`", b)
    if q < 0:
        return []
    e = flags_src.find("`", q + 1)
    block = flags_src[q + 1:e]
    tokens = [t for t in block.split() if t]
    flags = []
    for tok in tokens:
        short = tok.startswith("-") and not tok.startswith("--") and len(tok) == 2
        flags.append({
            "name": tok,
            "kind": "short" if short else "long",
            "valueType": "bool-or-value",
            "default": None,
        })
    return flags


def parse_top_level(main_src: str) -> list[dict]:
    body = _func_body(main_src, "run") or ""
    cases = switch_cases(body, "args[0]")
    # Upstream help test appends commands dispatched in dedicated handlers
    # (help_cli_test.go runCommands): healthcheck, heap, cpu, goroutines,
    # mtls, https, lan.
    cases += ["healthcheck", "heap", "cpu", "goroutines", "mtls", "https", "lan"]
    seen: dict[str, list[str]] = {}
    order: list[str] = []
    for c in cases:
        if c not in seen:
            seen[c] = []
            order.append(c)
    # helpFor normalisation aliases observed in main.go / help_cli.go
    alias_groups = [
        ("account", ["accounts"]),
        ("artifact", ["artifacts"]),
        ("group", ["groups"]),
        ("library", ["lib"]),
        ("plugin", ["plugins"]),
        ("log", ["logs"]),
        ("webdav", ["dav"]),
        ("drive", ["gdrive"]),
    ]
    nodes: list[dict] = []
    for name in order:
        aliases: list[str] = []
        for canon, al in alias_groups:
            if name == canon:
                aliases = al
            elif name in al:
                aliases = [canon]
        nodes.append({"name": name, "aliases": aliases, "subcommands": []})
    return nodes


def _func_map(src: str) -> dict[str, str]:
    out: dict[str, str] = {}
    i, n = 0, len(src)
    while True:
        k = src.find("func ", i)
        if k < 0:
            break
        j = k + 5
        j = _skip_ws(src, j)
        if src[j:j + 1] == "(":
            # Receiver method: skip `(Receiver Type)` to the method name.
            rp = src.find(")", j)
            j = rp + 1
        ident, j = _read_id(src, j)
        body = _func_body(src, ident)
        out[ident] = body or ""
        i = j
    return out


def parse_gateway_key(gk_src: str, access_dir: Path) -> dict:
    body = _func_body(gk_src, "gatewayKeysTo") or ""
    funcs = _func_map(gk_src)
    # `if action == "x" {` and `if action == "a" || action == "b" {`
    actions: list[str] = []
    action_aliases: dict[str, list[str]] = {}
    handlers: dict[str, str] = {}
    i = 0
    while True:
        k = body.find("if action ==", i)
        if k < 0:
            break
        b = body.find("{", k)
        e = _brace_match(body, b)
        cond = body[k:b]
        qs = _quoted_strings(cond)
        if qs:
            primary = qs[0]
            actions.append(primary)
            for extra in qs[1:]:
                action_aliases.setdefault(primary, []).append(extra)
                actions.append(extra)
            block = body[b:e]
            ret = block.find("return ")
            if ret >= 0:
                rp = _skip_ws(block, ret + len("return "))
                h, _ = _read_id(block, rp)
                if h:
                    handlers[primary] = h
        i = e
    # tail `switch action { case "list", "add", ... }`
    actions += switch_cases(body, "action")
    # de-duplicate preserving order
    seen_a: set[str] = set()
    actions = [a for a in actions if not (a in seen_a or seen_a.add(a))]
    combined_usage = usage_literal(body)
    # canonical mapping: upstream groups/group and redact/masking
    canonical = {
        "group": "groups",
        "masking": "redact",
    }

    def _calls(body_text: str) -> list[str]:
        out: list[str] = []
        i2 = 0
        while i2 < len(body_text):
            c = body_text[i2]
            if c.isalpha() or c == "_":
                j2 = i2
                while j2 < len(body_text) and (body_text[j2].isalnum() or body_text[j2] == "_"):
                    j2 += 1
                name = body_text[i2:j2]
                if body_text[j2:j2 + 1] == "(":
                    out.append(name)
                i2 = j2
            else:
                i2 += 1
        return out

    def _flags_with_helpers(hbody: str) -> list[str]:
        flags = flag_cases(hbody)
        # union flags from directly referenced helper functions (e.g. parseKeyLimit)
        for cal in _calls(hbody):
            if cal.startswith("parse"):
                cal_body = funcs.get(cal, "")
                if cal_body:
                    flags += flag_cases(cal_body)
        seen = set()
        uniq = []
        for f in flags:
            if f not in seen:
                seen.add(f)
                uniq.append(f)
        return uniq

    # Source-derived flag types/defaults for the gateway-key parsers
    # (internal/cli/gateway_keys_cli.go: issue / oidc / parseKeyLimit).
    gk_flag_types: dict[str, tuple[str, object]] = {
        "--read-only": ("bool", False),
        "--json": ("bool", False),
        "--ttl": ("duration", 0),
        "--name": ("string", ""),
        "--models": ("string-list", []),
        "--accounts": ("string-list", []),
        "--tokens": ("int", 0),
        "--cost": ("float", 0.0),
        "--from": ("string", ""),
        "--key": ("string", ""),
        "--repo": ("string", ""),
        "--owner": ("string", ""),
        "--ref": ("string", ""),
        "--environment": ("string", ""),
        "--claim": ("string-list", []),
        "--issuer": ("string", ""),
        "--audience": ("string", ""),
        "--cache-reads": ("bool", False),
        "--stop-at": ("int", 0),
        "--account": ("string", ""),
        "--window": ("string", ""),
        "--reset-day": ("int", 0),
        "--reset-at": ("string", ""),
        "--zone": ("string", ""),
        "--model": ("string-list", []),
    }

    def flag_def(name: str) -> dict:
        vt, default = gk_flag_types.get(name, ("bool-or-value", None))
        kind = "short" if name.startswith("-") and not name.startswith("--") and len(name) == 2 else "long"
        return {"name": name, "kind": kind, "valueType": vt, "default": default}

    # raw action -> details; canonicalise after
    sub_by_name: dict[str, dict] = {}
    for action in actions:
        h = handlers.get(action, "")
        hbody = funcs.get(h, "") if h else ""
        flags = _flags_with_helpers(hbody)
        subs = switch_arg_cases(hbody) if hbody else []
        usage = usage_literal(hbody) if hbody else ""
        key = canonical.get(action, action)
        is_new = key not in sub_by_name
        entry = sub_by_name.setdefault(key, {
            "name": key, "aliases": [], "subcommands": [],
            "flags": [], "usage": "", "json": {"kind": "none", "fields": [], "note": ""},
        })
        if action != key and action not in entry["aliases"]:
            entry["aliases"].append(action)
        if not is_new:
            # Alias repeat: do not overwrite the canonical entry's contract.
            continue
        if usage:
            entry["usage"] = usage
        elif combined_usage:
            entry["usage"] = combined_usage
        for f in flags:
            if not any(x["name"] == f for x in entry["flags"]):
                entry["flags"].append(flag_def(f))
        for s in subs:
            if s not in entry["subcommands"]:
                entry["subcommands"].append(s)

    # issue --json is a business output: schema from access/issue.go Issued struct
    issued_fields = parse_struct_fields(access_dir / "issue.go", "Issued")
    limit_fields = parse_struct_fields(access_dir / "limit.go", "Limit")
    for f in issued_fields:
        if f["name"] == "limit":
            f["nested"] = limit_fields
    issue = sub_by_name.get("issue")
    if issue is not None:
        issue["json"] = {
            "kind": "business",
            "fields": issued_fields,
            "note": ("`gateway-key issue --json` marshals the issued `access.Issued` "
                     "value (access/issue.go); upstream has no help JSON contract "
                     "under gateway-key. Plain text prints the secret once; the JSON "
                     "carries the same secret in `key`."),
        }

    ordered = [sub_by_name[a if a not in canonical else canonical[a]] for a in actions]
    # de-dup preserving canonical order
    seen = set()
    ordered_uniq = []
    for e in ordered:
        if e["name"] not in seen:
            seen.add(e["name"])
            ordered_uniq.append(e)

    return {
        "count": len(ordered_uniq),
        "acceptedKeywordCount": len(actions),
        "aliases": action_aliases,
        "subcommands": ordered_uniq,
    }


def parse_struct_fields(path: Path, struct_name: str) -> list[dict]:
    if not path.exists():
        return []
    src = _strip_block_comments(path.read_text(encoding="utf-8"))
    needle = "type " + struct_name + " struct {"
    k = src.find(needle)
    if k < 0:
        return []
    b = src.find("{", k)
    e = _brace_match(src, b)
    block = src[b + 1:e - 1]
    fields: list[dict] = []
    for line in block.splitlines():
        line = line.strip()
        if not line or line.startswith("//"):
            continue
        bt = line.find("`")
        if bt < 0:
            continue
        be = line.find("`", bt + 1)
        if be < 0:
            continue
        tag = line[bt + 1:be]
        head = line[:bt].split()
        if len(head) < 2:
            continue
        go_type = head[1]
        jq = tag.find('json:"')
        if jq >= 0:
            after = tag[jq + len('json:"'):]
            json_name = after.split('"')[0].split(",")[0]
        else:
            json_name = tag.split(",")[0]
        fields.append({
            "name": json_name,
            "goType": go_type,
            "omitempty": "omitempty" in tag or "omitzero" in tag,
        })
    return fields


def main() -> int:
    here = Path(__file__).resolve().parent
    repo = Path(os.environ.get("MG_REPO", str(REPO_DEFAULT)))
    cli = repo / CLI_DIR
    main_src = (repo / MAIN_FILE).read_text(encoding="utf-8")
    gk_src = (repo / GATEWAY_KEY_FILE).read_text(encoding="utf-8")
    flags_src = (repo / FLAGS_FILE).read_text(encoding="utf-8")

    usage_consts: dict[str, str] = {}
    for f in cli.glob("*.go"):
        if f.name.endswith("_test.go"):
            continue
        usage_consts.update(collect_usage_constants(_strip_block_comments(f.read_text(encoding="utf-8"))))

    top_level = parse_top_level(main_src)
    # attach usage text from helpFor mapping
    for node in top_level:
        name = node["name"]
        usage_name, subs = HELP_FOR_USAGE.get(name, ("", {}))
        if usage_name and usage_name in usage_consts:
            node["usage"] = usage_consts[usage_name]
        else:
            node["usage"] = ""
        node["usageBySubcommand"] = {
            sub: usage_consts[const] for sub, const in subs.items() if const in usage_consts
        }

    gateway_key = parse_gateway_key(gk_src, repo / ACCESS_DIR)

    # Attach the combined gateway-key usage to its top-level node.
    combined = next(
        (s["usage"] for s in gateway_key["subcommands"] if s["usage"].startswith("usage: magpie gateway-key list")),
        "",
    )
    for node in top_level:
        if node["name"] == "gateway-key":
            node["usage"] = combined

    global_flags = parse_known_flags(flags_src)

    # Root `const usage = \`...\`` in main.go (the whole-app help text).
    root_usage = ""
    k = main_src.find("const usage = `")
    if k >= 0:
        q = k + len("const usage = `")
        e = main_src.find("`", q)
        root_usage = main_src[q:e]

    # count nodes: root + top-level + gateway-key subcommands + their subcommands
    node_count = 1 + len(top_level)
    for gk in gateway_key["subcommands"]:
        node_count += 1 + len(gk["subcommands"])

    manifest = {
        "schemaVersion": 1,
        "upstream": {
            "repo": "github.com/yetone/magpie",
            "commit": "1161d7fa77716470b9113980abd2404f0cfa0b2b",
            "sourceFiles": [MAIN_FILE, HELP_FILE, FLAGS_FILE, GATEWAY_KEY_FILE],
        },
        "helpAsked": {
            "note": ("helpAsked scans args for `-h`/`--help` anywhere, and treats "
                     "`args[1] == \"help\"` as help; it does not stop at `--`."),
            "helpWordIndex": 1,
        },
        "passesWords": sorted(PASSES_WORDS),
        "rootUsage": root_usage,
        "globalFlags": global_flags,
        "topLevel": top_level,
        "gatewayKey": gateway_key,
        "summary": {
            "commandNodeCount": node_count,
            "topLevelFamilyCount": len(top_level),
            "gatewayKeySubcommandCount": gateway_key["count"],
        },
    }

    payload = canonical_json(manifest)
    digest = hashlib.sha256(payload.encode("utf-8")).hexdigest()
    manifest["manifestSha256"] = digest

    out_path = here.parent / "data" / "cli_contract_golden.json"

    if "--check" in sys.argv:
        if not out_path.exists():
            print(f"CHECK FAILED: missing golden file {out_path}", file=sys.stderr)
            return 1
        # Read-only check: never overwrite out_path in --check mode.
        existing = json.loads(out_path.read_text(encoding="utf-8"))
        old_hash = existing.get("manifestSha256")
        fresh_body = dict(manifest)
        fresh_body.pop("manifestSha256", None)
        existing_body = dict(existing)
        existing_body.pop("manifestSha256", None)
        if old_hash != digest or canonical_json(existing_body) != canonical_json(fresh_body):
            print("CHECK FAILED: golden file does not match freshly extracted upstream contract", file=sys.stderr)
            print(f"  stored hash:  {old_hash}", file=sys.stderr)
            print(f"  fresh hash:   {digest}", file=sys.stderr)
            return 1
        print(f"[check] OK: {out_path}")
        print(f"  commandNodeCount={manifest['summary']['commandNodeCount']} "
              f"topLevelFamilyCount={manifest['summary']['topLevelFamilyCount']} "
              f"gatewayKeySubcommandCount={manifest['summary']['gatewayKeySubcommandCount']}")
        print(f"  sha256={digest}")
        return 0

    out_path.write_text(canonical_json(manifest) + "\n", encoding="utf-8", newline="\n")
    print(f"Wrote {out_path}")
    print(f"  commandNodeCount={manifest['summary']['commandNodeCount']} "
          f"topLevelFamilyCount={manifest['summary']['topLevelFamilyCount']} "
          f"gatewayKeySubcommandCount={manifest['summary']['gatewayKeySubcommandCount']}")
    print(f"  sha256={digest}")
    return 0


def canonical_json(obj) -> str:
    return json.dumps(obj, ensure_ascii=False, sort_keys=True, indent=2)


if __name__ == "__main__":
    raise SystemExit(main())
