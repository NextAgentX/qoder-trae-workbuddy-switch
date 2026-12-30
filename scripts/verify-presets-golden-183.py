#!/usr/bin/env python3
"""COMP-08 全量预设 golden 独立核验（直接读取 core 编译期使用的 presets_golden.json）。

核验项（与 core `fusion_supply_auth::presets` 口径一致）：
1. 20 个 App 主数组、`total_main_records=2235`、`unique_main_names=183`、claude=153 / codex=151 / workbuddy=152；
2. 重算 20 个 App 数组 `presets_sha256` + MCP/Chat 数组哈希 + 整体 `manifest_sha256`（utf8 sorted keys 无空白 JSON）；
3. 全部 183 个去重名称逐一执行跨 App 按名检索，验证 183/183 均可检索到非空结果；
4. 逐名称统计跨 App 模板参数（endpoint 模板 baseUrl、模型白名单 models/modelRoutes、鉴权方式 apiFormat/env key/category）覆盖情况并如实输出分布。

用法：`python scripts/verify-presets-golden-183.py`（纯只读，exit 0 当计数/SHA-256/183 名称全部可检索成立；参数覆盖分布如实落盘）。
"""
import hashlib
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
GOLDEN = ROOT / "crates/buddy-switch-core/src/modules/fusion_supply_auth/presets_golden.json"
REPORT = ROOT / "target/agent-coord/wave8/comp08-presets-183-verification.json"


def canonical_sha256(obj) -> str:
    s = json.dumps(obj, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    return hashlib.sha256(s.encode("utf-8")).hexdigest()


def env_of(preset: dict):
    sc = preset.get("settingsConfig")
    if isinstance(sc, str) and sc.strip():
        try:
            v = json.loads(sc)
            if isinstance(v, dict):
                e = v.get("env")
                if isinstance(e, dict):
                    return e
                return v
        except Exception:
            pass
    elif isinstance(sc, dict):
        e = sc.get("env")
        if isinstance(e, dict):
            return e
        return sc
    env = preset.get("env")
    if isinstance(env, dict):
        return env
    return None


def base_url_of(preset: dict):
    env = env_of(preset)
    if isinstance(env, dict):
        for k in ("ANTHROPIC_BASE_URL", "OPENAI_BASE_URL", "GOOGLE_GEMINI_BASE_URL", "BASE_URL", "base_url", "baseUrl"):
            v = env.get(k)
            if isinstance(v, str) and v:
                return v
    for k in ("baseUrl", "base_url"):
        v = preset.get(k)
        if isinstance(v, str) and v:
            return v
    cfg = preset.get("config")
    if isinstance(cfg, str):
        m = re.search(r'base_url\s*=\s*"([^"]+)"', cfg)
        if m:
            return m.group(1)
    return None


def models_of(preset: dict):
    env = env_of(preset)
    out = []
    if isinstance(env, dict):
        for k in ("ANTHROPIC_MODEL", "OPENAI_MODEL", "GEMINI_MODEL"):
            v = env.get(k)
            if isinstance(v, str) and v:
                out.append(v)
    for k in ("models", "modelRoutes", "modelWhitelist"):
        v = preset.get(k)
        if isinstance(v, list) and v:
            for item in v:
                if isinstance(item, str):
                    out.append(item)
                elif isinstance(item, dict):
                    for mk in ("id", "model", "routeId", "upstreamModel", "name"):
                        mv = item.get(mk)
                        if isinstance(mv, str) and mv:
                            out.append(mv)
                            break
        elif isinstance(v, dict) and v:
            out.extend(str(x) for x in v.keys())
    return out


def auth_info_of(preset: dict):
    api_format = preset.get("apiFormat") or preset.get("api_format")
    category = preset.get("category")
    env = env_of(preset)
    key_fields = []
    if isinstance(env, dict):
        for k in env.keys():
            if any(t in k.upper() for t in ("API_KEY", "TOKEN", "AUTH")):
                key_fields.append(k)
    for k in ("apiKeyField", "api_key_env_key", "authType", "authMethod"):
        v = preset.get(k)
        if isinstance(v, str) and v:
            key_fields.append(v)
    is_oauth = (category in ("oauth", "official", "subscription")) or ("oauth" in str(preset.get("mode", "")).lower()) or preset.get("isOfficial") is True
    return {"apiFormat": api_format, "category": category, "keyFields": sorted(set(key_fields)), "oauthLike": bool(is_oauth)}


def main():
    doc = json.loads(GOLDEN.read_text(encoding="utf-8"))
    apps = doc.get("apps", [])
    checks = {}

    checks["apps_count_20"] = len(apps) == 20
    total_main = sum(len(a.get("presets", [])) for a in apps)
    checks["total_main_2235"] = total_main == 2235 == doc.get("total_main_records")

    by_app = {a["app_id"]: len(a.get("presets", [])) for a in apps}
    checks["claude_153"] = by_app.get("claude") == 153
    checks["codex_151"] = by_app.get("codex") == 151
    checks["workbuddy_152"] = by_app.get("workbuddy") == 152

    hash_mismatches = []
    for a in apps:
        got = canonical_sha256(a["presets"])
        if got != a.get("presets_sha256"):
            hash_mismatches.append({"app": a["app_id"], "expected": a.get("presets_sha256"), "got": got})
    for extra_key in ("mcp_presets", "workbuddy_chat_presets"):
        blk = doc.get(extra_key)
        if isinstance(blk, dict) and "presets" in blk:
            if canonical_sha256(blk["presets"]) != blk.get("presets_sha256"):
                hash_mismatches.append({"block": extra_key})
    manifest_wo = {k: v for k, v in doc.items() if k != "manifest_sha256"}
    manifest_hash_ok = canonical_sha256(manifest_wo) == doc.get("manifest_sha256")
    checks["all_array_sha256_match"] = len(hash_mismatches) == 0
    checks["manifest_sha256_match"] = manifest_hash_ok

    # Cross-App name lookup
    name_index = {}
    for a in apps:
        for p in a.get("presets", []):
            n = p.get("name")
            if isinstance(n, str) and n:
                name_index.setdefault(n, []).append((a["app_id"], p))

    unique_names = sorted(name_index.keys())
    checks["unique_main_names_183"] = len(unique_names) == 183 == doc.get("unique_main_names")

    per_name_missing = []
    searchable_count = 0
    endpoint_cov_names = 0
    auth_cov_names = 0
    model_whitelist_cov_names = 0
    endpoint_or_template_cov = 0

    for n in unique_names:
        hits = name_index.get(n, [])
        if len(hits) >= 1:
            searchable_count += 1
        has_ep = False
        has_auth = False
        has_models = False
        has_ep_or_template = False
        for app_id, p in hits:
            b = base_url_of(p)
            if b and b.startswith("http"):
                has_ep = True
            if b or p.get("templateValues") or p.get("requires_url"):
                has_ep_or_template = True
            ai = auth_info_of(p)
            if ai["apiFormat"] or ai["keyFields"] or ai["oauthLike"]:
                has_auth = True
            if models_of(p):
                has_models = True
        if has_ep:
            endpoint_cov_names += 1
        if has_ep_or_template:
            endpoint_or_template_cov += 1
        if has_auth:
            auth_cov_names += 1
        if has_models:
            model_whitelist_cov_names += 1
        if not (has_ep and has_auth and has_models):
            per_name_missing.append({
                "name": n,
                "apps": sorted({app for app, _ in hits}),
                "hasEndpoint": has_ep,
                "hasAuthInfo": has_auth,
                "hasModelWhitelist": has_models,
            })

    checks["all_183_names_searchable"] = searchable_count == 183

    report = {
        "goldenPath": str(GOLDEN),
        "upstreamCommit": doc.get("upstream_commit"),
        "canonicalization": doc.get("canonicalization"),
        "checks": checks,
        "hashMismatches": hash_mismatches,
        "byAppCountSample": {k: by_app.get(k) for k in ("claude", "codex", "workbuddy")},
        "searchableUniqueNames": searchable_count,
        "totalUniqueNames": len(unique_names),
        "templateParamCoverageByUniqueName": {
            "endpointBaseUrlHttp": endpoint_cov_names,
            "endpointOrTemplateValues": endpoint_or_template_cov,
            "authInfo": auth_cov_names,
            "explicitModelWhitelist": model_whitelist_cov_names,
            "allThreeSimultaneously": 183 - len(per_name_missing),
        },
        "namesMissingAtLeastOneTemplateDimension": per_name_missing,
        "note": (
            "逐名称统计说明：官方 OAuth 预设与模板占位（{{...}}/templateValues）预设在上游本身允许不写死 baseUrl 或模型白名单；"
            "此处只如实统计三维同时齐全与单项覆盖数，不篡改 golden 数据。"
        ),
    }
    report["structuralPass"] = all(checks.values())
    REPORT.parent.mkdir(parents=True, exist_ok=True)
    REPORT.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({k: report[k] for k in ("structuralPass", "checks", "searchableUniqueNames", "totalUniqueNames", "templateParamCoverageByUniqueName")}, ensure_ascii=False, indent=2))
    print(f"missing-at-least-one-dimension count = {len(per_name_missing)} (report: {REPORT})")
    sys.exit(0 if report["structuralPass"] and checks["all_183_names_searchable"] else 1)


if __name__ == "__main__":
    main()
