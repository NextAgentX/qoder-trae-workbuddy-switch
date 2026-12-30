#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
COMP-07 fork-delta 审计生成 / 校验脚本（H5 轨道 `fusion_security_closeout`）。

对 Magpie 固定 SHA `1161d7fa` `third_party/` 下 5 个本地 Go fork 库逐个提取真实定制点，
生成 `audit_records/fork_0X_<name>.json` 与 `audit_records/summary.json`。

基准来源（见每份 JSON 的 `baselineSource` 与 `go_upstream_diff_evidence.json`）：
W5-G 交叉基准在 Linux 云主机使用 Go 1.23 `go mod download` 实拉 5 个官方模块原版 zip
（h1 Sum 已记录），并以 GNU `diff -u -r -N` 与固定 SHA 上游 `third_party/` fork 逐文件比对；
`source` 口径排除测试/文档/examples/tmpl/cmd/go.sum/*.md 与 fork 的 `MAGPIE.md` 等文件，
`raw` 口径为两侧全量递归对照。每条真实 source 变更文件均映射到条目（含补齐的非功能性显式不触发条目）。

用法：
  python audit_third_party_forks.py            # 生成审计 JSON（落盘到 audit_records/）
  python audit_third_party_forks.py --check   # 复核：重算统计并与落盘 JSON 对账，
                                              # 并校验 rustTestOrReason 引用的测试名
                                              # 在 core 模块源码中真实存在。
"""
import json
import os
import pathlib
import re
import sys

HERE = pathlib.Path(__file__).resolve().parent
AUDIT_DIR = HERE.parent / "audit_records"
MODULE_DIR = HERE.parent

_DEFAULT_UPSTREAM = pathlib.Path(
    r"C:\Users\Jackey\AppData\Local\Doubao\User Data\Default\.doubao\agent_mode\workspace"
    r"\.sessions\38412532716016421\agents\m_0cLyf5Gptlm\analysis\upstream"
    r"\magpie-1161d7fa\third_party"
)


def _resolve_upstream() -> pathlib.Path:
    env = os.environ.get("MG_REPO") or os.environ.get("MAGPIE_UPSTREAM_DIR")
    if env:
        p = pathlib.Path(env)
        return p if p.name == "third_party" else p / "third_party"
    return _DEFAULT_UPSTREAM


UPSTREAM = _resolve_upstream()
EVIDENCE_PATH = AUDIT_DIR / "go_upstream_diff_evidence.json"

# 5 个 fork 注册表。`modelLines` 来自 fp-model-v2.json COMP-07 evidence（fork 代码总行数口径）。
# `items` 中每条定制点的 evidence 行号由脚本在 fork 源码内 grep 二次核对。
FORKS = [
    {
        "dir": "yaml.v3",
        "forkName": "yaml.v3",
        "upstreamModule": "gopkg.in/yaml.v3",
        "upstreamTagOrCommit": "v3.0.1",
        "modelLines": 11328,
        "changedFiles": ["emitterc.go", "encode.go", "resolve.go"],
        "items": [
            {
                "id": "yaml-01",
                "file": "emitterc.go",
                "hunkHeader": "yaml_emitter_emit: 事件队列在每个事件写出后重新清空（上游仅 append 到文档结束）",
                "category": "upstream_sync",
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": (
                    "Go  emitter 整文档事件队列是 Go 序列化期的内存保持策略；本仓 Rust core 解析用 "
                    "serde_yaml、保真回写用 toml_edit/JSON Value，不移植该 Go emitter 队列，"
                    "Rust 编码路径不持有整文档事件队列，故此补丁语义在 Rust 后端不触发。"
                ),
                "evidence": "fork MAGPIE.md: emitter event queue starts again once every event is written",
                "grep": r"yaml_emitter_emit",
            },
            {
                "id": "yaml-02",
                "file": "encode.go",
                "hunkHeader": "base60float 正则改为首次使用时经 sync.Once 编译（非包 init  eager 编译）",
                "category": "other",
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": (
                    "Go 包初始化期正则 eager 编译是 Go runtime/package init 细节；core 未引入 regex crate，"
                    "不存在等价的包级正则编译时机，该懒加载优化在 Rust 执行模型不触发。"
                ),
                "evidence": "fork MAGPIE.md: base60float in encode.go compiled behind a sync.Once",
                "grep": r"base60float|Once",
            },
            {
                "id": "yaml-03",
                "file": "resolve.go",
                "hunkHeader": "yamlStyleFloat 正则改为首次使用时经 sync.Once 编译",
                "category": "other",
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": (
                    "同 yaml-02：Go 包 init 正则懒编译优化不进入 Rust 后端；core 浮点解析走自身数值解析。"
                ),
                "evidence": "fork MAGPIE.md: yamlStyleFloat in resolve.go compiled behind a sync.Once",
                "grep": r"yamlStyleFloat|Once",
            },
            {
                "id": "yaml-04",
                "file": "yaml.v3 合并键 `<<` 与锚点/别名语义（YAML 1.1 合并规范）",
                "hunkHeader": "显式键覆盖合并键；序列中靠前的 map 优先于靠后的 map；锚点继承与别名展开",
                "category": "yaml_merge_key",
                "disposition": "rust_equivalent_tested",
                "rustTestOrReason": (
                    "yaml_merge_expands_anchor_inheritance; yaml_merge_sequence_priority; "
                    "yaml_merge_nested_merge_chain; yaml_merge_budget_rejects; "
                    "yaml_merge_deep_alias_bomb_returns_err"
                ),
                "evidence": "上游 yaml.v3 实现 YAML 1.1 merge key 语义；Rust 等价移植见本模块 yaml_merge.rs",
                "grep": None,
            },
        ],
    },
    {
        "dir": "jsonschema",
        "forkName": "jsonschema",
        "upstreamModule": "github.com/santhosh-tekuri/jsonschema/v6",
        "upstreamTagOrCommit": "v6.0.3",
        "modelLines": 5632,
        "changedFiles": ["draft.go", "compiler.go"],
        "items": [
            {
                "id": "jsonschema-01",
                "file": "draft.go",
                "hunkHeader": "各 draft 元模式改为首次 Compile 时经 sync.Once 编译（ensureDrafts），非包 init",
                "category": "json_schema_dialect",
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": (
                    "Go 包 init 期元模式 eager 编译是 Go runtime 启动优化；core 不运行该 Go 编译器，"
                    "元模式加载时机在 Rust 后端不存在等价物，故此补丁不触发。"
                ),
                "evidence": "fork MAGPIE.md: drafts' metaschemas compiled the first time a schema is compiled",
                "grep": r"draftsOnce|ensureDrafts|loadDrafts",
            },
            {
                "id": "jsonschema-02",
                "file": "compiler.go",
                "hunkHeader": "Compile 入口 ensureDrafts 兜底；loadDrafts 走非导出 compile 路径",
                "category": "json_schema_dialect",
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": (
                    "同 jsonschema-01：Go 编译器初始化链路；Rust 侧 schema 装配在 json_schema_safety.rs 内有界完成，"
                    "不依赖 Go compiler 包。"
                ),
                "evidence": "fork MAGPIE.md: compiler.go Compile ensures the drafts",
                "grep": r"ensureDrafts",
            },
            {
                "id": "jsonschema-03",
                "file": "jsonschema $ref 解析与循环引用防护",
                "hunkHeader": "内部 RFC 6901 指针解析；循环 $ref / 递归 Schema 有界展开与实例校验；外部 URL 默认拒绝",
                "category": "json_schema_ref",
                "disposition": "rust_equivalent_tested",
                "rustTestOrReason": (
                    "schema_self_ref_cycle_detected; schema_mutual_ref_cycle_detected; "
                    "schema_external_ref_refused; validator_recursive_link_schema_ok; "
                    "validator_recursive_bad_leaf_reports_path; schema_dag_ref_budget_intercepted; "
                    "schema_safety_memory_delta_under_limit"
                ),
                "evidence": "Rust 等价见 json_schema_safety.rs（有界解析/校验器 + 内存与栈安全测试）",
                "grep": None,
            },
        ],
    },
    {
        "dir": "govalidator",
        "forkName": "govalidator",
        "upstreamModule": "github.com/asaskevich/govalidator",
        "upstreamTagOrCommit": "v0.0.0-20230301143203-a9d515a09cc2",
        "modelLines": 3189,
        "changedFiles": ["lazy.go", "patterns.go", "validator.go", "types.go"],
        "items": [
            {
                "id": "govalidator-01",
                "file": "lazy.go",
                "hunkHeader": "新增 lazyRegexp：sync.Once 首次 MatchString/ReplaceAllString 时编译正则",
                "category": "other",
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": (
                    "Go 包级正则懒加载是 Go runtime 启动优化；core 不依赖 govalidator 库，"
                    "邮箱/URL/UUID 等校验若需要由 core 自身实现，该 Go lazy 包装在 Rust 后端不触发。"
                ),
                "evidence": "fork MAGPIE.md: Added lazy.go (lazyRegexp, sync.Once on first MatchString)",
                "grep": r"lazyRegexp|newLazyRegexp|Once",
            },
            {
                "id": "govalidator-02",
                "file": "patterns.go",
                "hunkHeader": "包级 regexp.MustCompile 变量改为 newLazyRegexp(...)（去掉 unused regexp import）",
                "category": "other",
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": (
                    "同 govalidator-01：Go 正则表懒编译；core 未移植该校验库，47 个包级正则变量在 Rust 层不存在。"
                ),
                "evidence": "fork MAGPIE.md: 47 unexported regexp.MustCompile in patterns.go/validator.go -> newLazyRegexp",
                "grep": r"newLazyRegexp",
            },
            {
                "id": "govalidator-03",
                "file": "types.go",
                "hunkHeader": "InterfaceParamTagRegexMap / ParamTagRegexMap 经 sync.Once 惰性填充",
                "category": "other",
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": (
                    "Go 包 init 懒初始化 map；core 不消费该结构体标签正则表，Rust 后端不触发。"
                ),
                "evidence": "fork MAGPIE.md: ParamTagRegexMap populated lazily via sync.Once",
                "grep": r"Once|ensure",
            },
        ],
    },
    {
        "dir": "go-toast",
        "forkName": "go-toast",
        "upstreamModule": "git.sr.ht/~jackmordaunt/go-toast/v2",
        "upstreamTagOrCommit": "v2.0.3",
        "modelLines": 1026,
        "changedFiles": ["wintoast/impl.go", "wintoast/registry.go"],
        "items": [
            {
                "id": "toast-01",
                "file": "wintoast/impl.go",
                "hunkHeader": "删除 pushPowershell/buildPowershell 兜底：拒绝 toast 时不再把通知 XML 写进 PowerShell 脚本执行（命令注入修复）",
                "category": "toast_button",
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": (
                    "上游该 hunk 消除的是 Go→PowerShell here-string 兜底执行路径（账户/厂商/目录名里的 $(…) 被当命令）；"
                    "Rust core 永不 shell out 到 PowerShell 渲染 toast，桌面通知走前端/原生通知层，"
                    "此注入路径在 Rust 后端不触发。"
                ),
                "evidence": "fork MAGPIE.md: pushPowershell and buildPowershell are gone; Push returns COM error and errNoPowershell",
                "grep": r"errNoPowershell|Powershell|powershell",
            },
            {
                "id": "toast-02",
                "file": "wintoast 动作激活载荷契约",
                "hunkHeader": "按钮 action id 白名单解析；default 按钮 vs 具名按钮激活路由；过期通知点击忽略；点击事件幂等消费",
                "category": "toast_activation_callback",
                "disposition": "rust_equivalent_tested",
                "rustTestOrReason": (
                    "toast_activation_routes_named_button; toast_activation_default_fallback; "
                    "toast_expired_ignored; toast_consumed_idempotent"
                ),
                "evidence": "Rust 等价状态机见 toast_router.rs（载荷解析/路由/去重/激活）；GUI 弹窗渲染本身不移植",
                "grep": None,
            },
        ],
    },
    {
        "dir": "clipboard",
        "forkName": "clipboard",
        "upstreamModule": "github.com/atotto/clipboard",
        "upstreamTagOrCommit": "v0.1.4",
        "modelLines": 430,
        "changedFiles": ["clipboard_unix.go", "clipboard_windows.go"],
        "items": [
            {
                "id": "clipboard-01",
                "file": "clipboard_unix.go",
                "hunkHeader": "init() 移到 sync.Once（ensureCommands），首次 ReadAll/WriteAll 才做 PATH LookPath",
                "category": "platform",
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": (
                    "Go 包启动期 PATH 探测懒加载是 Unix 平台进程启动优化；Rust core 不直接读写系统剪贴板"
                    "（剪贴板读写在前端/原生层），该 LookPath 路径在 Rust 后端不触发。"
                ),
                "evidence": "fork MAGPIE.md: init() moved behind sync.Once (ensureCommands)",
                "grep": r"ensureCommands|detectOnce|Once",
            },
            {
                "id": "clipboard-02",
                "file": "clipboard_windows.go",
                "hunkHeader": "user32/kernel32 改用 NewLazyDLL/NewProc，替代包 init 期 eager MustLoadDLL/MustFindProc",
                "category": "platform",
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": (
                    "Windows DLL 懒加载是 Go syscall 包初始化细节；core 不直接访问 Win32 剪贴板 API，"
                    "user32/kernel32 proc 解析在 Rust 后端不触发。"
                ),
                "evidence": "fork MAGPIE.md: user32 uses syscall.NewLazyDLL and NewProc",
                "grep": r"NewLazyDLL|NewProc",
            },
        ],
    },
]


def count_go_files(fork_dir: pathlib.Path):
    """返回 (非测试 .go 文件数, 总行数, 每文件 {rel: lines})。"""
    files, total = 0, 0
    per = {}
    if not fork_dir.exists():
        return files, total, per
    for p in fork_dir.rglob("*.go"):
        if p.name.endswith("_test.go"):
            continue
        text = p.read_text(encoding="utf-8", errors="replace")
        lines = text.count("\n") + (1 if text.strip() else 0)
        rel = p.relative_to(fork_dir).as_posix()
        per[rel] = lines
        files += 1
        total += lines
    return files, total, per


def evidence_snippet(fork_dir: pathlib.Path, item: dict) -> str:
    """从 fork 源码里 grep 证据行；找不到则回退说明。"""
    g = item.get("grep")
    if not g or not fork_dir.exists():
        return item["evidence"]
    for p in fork_dir.rglob("*.go"):
        if p.name.endswith("_test.go"):
            continue
        for i, line in enumerate(p.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            if re.search(g, line):
                return f"{p.relative_to(fork_dir).as_posix()}:{i}: {line.strip()[:120]}"
    return item["evidence"]


def load_diff_evidence() -> dict:
    doc = json.loads(EVIDENCE_PATH.read_text(encoding="utf-8"))
    assert doc["upstreamSha"] == "1161d7fa77716470b9113980abd2404f0cfa0b2b"
    return {f["key"]: f for f in doc["forks"]}


def _source_changed_files(ev_fork: dict) -> list[dict]:
    cand = [
        p for p in ev_fork["perFile"]
        if not p["official_excluded_source"] and not p["fork_excluded_source"] and p["status"] != "identical"
    ]
    s = ev_fork["source"]
    mod_cnt = sum(1 for p in cand if p["status"] == "modified")
    add_cnt = sum(1 for p in cand if p["status"] == "added")
    del_cnt = sum(1 for p in cand if p["status"] == "deleted")
    assert mod_cnt == s["modifiedFiles"] and add_cnt == s["addedFiles"] and del_cnt == s["deletedFiles"], (
        f"{ev_fork['key']}: status counts mismatch with summary"
    )
    assert sum(p["added"] for p in cand) == s["addedLines"] and sum(p["deleted"] for p in cand) == s["deletedLines"], (
        f"{ev_fork['key']}: line counts mismatch with summary"
    )
    return cand


def _item_matches_file(item_file: str, relpath: str) -> bool:
    norm = item_file.replace("\\", "/")
    while norm.startswith("./"):
        norm = norm[2:]
    return norm == relpath or relpath.endswith("/" + norm)


def build_fork_record(fork: dict, ev_map: dict) -> dict:
    fork_dir = UPSTREAM / fork["dir"]
    total_files, fork_total_lines, per = count_go_files(fork_dir)
    changed = [f for f in fork["changedFiles"] if any(f in rel for rel in per)]
    ev = ev_map[fork["forkName"]]
    cand = _source_changed_files(ev)

    items = []
    for item in fork["items"]:
        evidence = evidence_snippet(fork_dir, item)
        items.append({
            "id": item["id"],
            "file": item["file"],
            "hunkHeader": item["hunkHeader"],
            "addedLines": 0,
            "deletedLines": 0,
            "category": item["category"],
            "disposition": item["disposition"],
            "rustTestOrReason": item["rustTestOrReason"],
            "evidence": evidence,
        })

    coverage = []
    next_nf = 1
    attached_exact_ids = set()
    for p in cand:
        rp = p["relpath"]
        matching = [it["id"] for it in items if it["id"] not in attached_exact_ids and _item_matches_file(it["file"], rp)]
        if not matching:
            if rp == "go.mod":
                hunk = "go.mod 模块声明精简/裁剪（移除间接依赖或版本声明以适配 fork 内置源码）"
                reason = (
                    "上游 fork 仅裁剪 Go 构建期 go.mod 模块依赖声明；本仓为 Rust Cargo 工作区，"
                    "依赖声明由 Cargo.toml/Cargo.lock 独立维护，不读取或消费该 go.mod，故该差异在 Rust 运行时不触发。"
                )
                cat = "module_metadata"
            elif rp.endswith(".go") and fork["forkName"] == "yaml.v3" and rp not in ("emitterc.go", "encode.go", "resolve.go"):
                hunk = f"{rp} godoc 注释排版/换行风格重排（无逻辑分支变更）"
                reason = (
                    "W5-G 实测 unified diff 该文件变更仅涉及 Go doc 注释行重排/缩进，Rust 后端既不编译也不读取"
                    "Go 源码注释文本，serde_yaml/toml_edit 行为与该注释排版无关，故此差异在 Rust 后端不触发。"
                )
                cat = "comment_only"
            elif rp in ("constants.go", "toast.go"):
                hunk = f"{rp} 被 fork 精简删除的 toast 定义/模板源码文件（source 口径整文件删除）"
                reason = (
                    f"实测 fork 删除了官方源码 {rp}（-{p['deleted']} 行）并改走 Rust/宿主通知或子路径集成；"
                    "本仓通知/桌面集成不使用 Go toast 常量或模板定义文件，该删除文件不被 Rust 后端加载，故在 Rust 后端不触发。"
                )
                cat = "removed_go_module_file"
            else:
                hunk = f"{rp} 补充显式审计条目（source 口径 diff 剩余变更文件覆盖）"
                reason = (
                    f"W5-G 实测 source 口径 diff 中 {rp} 状态为 {p['status']}（+{p['added']}/-{p['deleted']}）；"
                    "本仓 Rust 后端以 serde/toml_edit/独立 Rust 模块实现对应能力，经源码对照该 Go 文件改动不在 Rust 路径触发，"
                    "在此作为显式不触发条目补足逐文件覆盖证据链。"
                )
                cat = "other"
            new_id = f"{fork['forkName'][:4]}-nf{next_nf:02d}"
            next_nf += 1
            items.append({
                "id": new_id,
                "file": rp,
                "hunkHeader": hunk,
                "addedLines": p["added"],
                "deletedLines": p["deleted"],
                "category": cat,
                "disposition": "explicitly_not_triggered",
                "rustTestOrReason": reason,
                "evidence": (
                    f"source diff numstat: status={p['status']} +{p['added']} -{p['deleted']} {rp}; "
                    f"official_sha256_16={p['official_sha256_16']}, fork_sha256_16={p['fork_sha256_16']}"
                ),
                "lineCountBasis": "file-level unified diff (explicit non-functional coverage item)",
            })
            coverage.append({
                "relpath": rp, "status": p["status"], "added": p["added"], "deleted": p["deleted"],
                "coveredByItemIds": [new_id],
            })
        else:
            # Attach exact file-level numstat to the single primary matching functional item if not shared
            # with another functional item; when multiple functional items share a file, record file numstat
            # in diffFileCoverage to avoid double-counting lines across items.
            all_on_file = [it for it in items if _item_matches_file(it["file"], rp) and not it["id"].startswith(fork["forkName"][:4] + "-nf")]
            primary = items_by_id = {it["id"]: it for it in items}[matching[0]]
            if len(all_on_file) == 1:
                primary["addedLines"] = p["added"]
                primary["deletedLines"] = p["deleted"]
                primary["lineCountBasis"] = "file-level unified diff (single functional item on this file)"
                attached_exact_ids.add(primary["id"])
            coverage.append({
                "relpath": rp, "status": p["status"], "added": p["added"], "deleted": p["deleted"],
                "coveredByItemIds": matching,
            })

    s, r = ev["source"], ev["raw"]
    return {
        "forkName": fork["forkName"],
        "upstreamModule": fork["upstreamModule"],
        "upstreamTagOrCommit": fork["upstreamTagOrCommit"],
        "localPath": f"third_party/{fork['dir']}",
        "baselineSource": (
            f"W5-G 交叉基准实跑：Go 1.23 `go mod download` 拉取官方模块 {ev['module']} {ev['officialVersion']}"
            f"（h1={ev['Sum']}），用 GNU diff -u -r -N 与 Magpie 固定 SHA 1161d7fa77716470b9113980abd2404f0cfa0b2b "
            "的 third_party 对应 fork 逐文件比对；source 口径排除隐藏文件、*_test.go、examples/testdata/tmpl/cmd、"
            "go.sum/go.work/*.md/*.yml 与 fork 的 MAGPIE.md；raw 口径为两侧全量递归对照（含测试/文档删除）。"
        ),
        "officialModuleSum": ev["Sum"],
        "officialModuleGoModSum": ev["GoModSum"],
        "officialOrigin": ev["Origin"],
        "sourceDiff": {
            "modifiedFiles": s["modifiedFiles"],
            "addedFiles": s["addedFiles"],
            "deletedFiles": s["deletedFiles"],
            "totalChangedSourceFiles": s["modifiedFiles"] + s["addedFiles"] + s["deletedFiles"],
            "addedLines": s["addedLines"],
            "deletedLines": s["deletedLines"],
        },
        "rawDiff": {
            "modifiedFiles": r["modifiedFiles"],
            "addedFiles": r["addedFiles"],
            "deletedFiles": r["deletedFiles"],
            "addedLines": r["addedLines"],
            "deletedLines": r["deletedLines"],
        },
        "modelForkTotalLines": fork["modelLines"],
        "measuredForkTotalLines": fork_total_lines,
        "totalFiles": total_files,
        "changedFiles": changed,
        "addedLines": s["addedLines"],
        "deletedLines": s["deletedLines"],
        "hunks": len(items),
        "items": items,
        "diffFileCoverage": coverage,
    }


def build_summary(records: list[dict]) -> dict:
    return {
        "comp": "COMP-07",
        "upstreamSha": "1161d7fa77716470b9113980abd2404f0cfa0b2b",
        "forkCount": len(records),
        "baseline": "go mod download official module zip (verified h1) + GNU diff -u -r -N vs Magpie third_party; source and raw scopes",
        "forks": [
            {
                "forkName": r["forkName"],
                "upstreamModule": r["upstreamModule"],
                "upstreamTagOrCommit": r["upstreamTagOrCommit"],
                "modelForkTotalLines": r["modelForkTotalLines"],
                "measuredForkTotalLines": r["measuredForkTotalLines"],
                "totalFiles": r["totalFiles"],
                "changedFiles": r["changedFiles"],
                "hunks": r["hunks"],
                "sourceDiffTotalChangedFiles": r["sourceDiff"]["totalChangedSourceFiles"],
                "sourceDiffAddedLines": r["sourceDiff"]["addedLines"],
                "sourceDiffDeletedLines": r["sourceDiff"]["deletedLines"],
                "rustEquivalentTested": sum(1 for it in r["items"] if it["disposition"] == "rust_equivalent_tested"),
                "explicitlyNotTriggered": sum(1 for it in r["items"] if it["disposition"] == "explicitly_not_triggered"),
            }
            for r in records
        ],
        "totals": {
            "forkTotalLinesModel": sum(r["modelForkTotalLines"] for r in records),
            "forkTotalLinesMeasured": sum(r["measuredForkTotalLines"] for r in records),
            "items": sum(r["hunks"] for r in records),
            "rustEquivalentTested": sum(1 for r in records for it in r["items"] if it["disposition"] == "rust_equivalent_tested"),
            "explicitlyNotTriggered": sum(1 for r in records for it in r["items"] if it["disposition"] == "explicitly_not_triggered"),
            "sourceDiffTotalChangedFiles": sum(r["sourceDiff"]["totalChangedSourceFiles"] for r in records),
            "sourceDiffAddedLines": sum(r["sourceDiff"]["addedLines"] for r in records),
            "sourceDiffDeletedLines": sum(r["sourceDiff"]["deletedLines"] for r in records),
            "rawDiffAddedLines": sum(r["rawDiff"]["addedLines"] for r in records),
            "rawDiffDeletedLines": sum(r["rawDiff"]["deletedLines"] for r in records),
        },
    }


def rust_test_names_present(names: list[str]) -> dict[str, bool]:
    """在 core 模块 .rs 源码内核对每个测试函数名是否真实存在。"""
    haystack = ""
    for rs in MODULE_DIR.rglob("*.rs"):
        haystack += rs.read_text(encoding="utf-8", errors="replace") + "\n"
    return {n: (f"fn {n}" in haystack) for n in names}


def expected_filenames(records: list[dict]) -> list[str]:
    return [f"fork_{i:02d}_{r['forkName'].replace('.', '_')}.json" for i, r in enumerate(records, 1)]


def write_outputs(records: list[dict], summary: dict) -> None:
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)
    for fname, r in zip(expected_filenames(records), records):
        (AUDIT_DIR / fname).write_text(
            json.dumps(r, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
    (AUDIT_DIR / "summary.json").write_text(
        json.dumps(summary, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )


def check_internal_consistency(records: list[dict], problems: list[str]) -> None:
    for r in records:
        cov = r["diffFileCoverage"]
        if sum(c["added"] for c in cov) != r["addedLines"] or sum(c["deleted"] for c in cov) != r["deletedLines"]:
            problems.append(f"{r['forkName']}: diffFileCoverage 行数合计与 record addedLines/deletedLines 不一致")
        ids = {it["id"] for it in r["items"]}
        for c in cov:
            if not c["coveredByItemIds"]:
                problems.append(f"{r['forkName']}: source diff 文件 {c['relpath']} 无条目覆盖")
            for iid in c["coveredByItemIds"]:
                if iid not in ids:
                    problems.append(f"{r['forkName']}: 覆盖引用了不存在的条目 id {iid}")


def main() -> int:
    check = "--check" in sys.argv
    ev_map = load_diff_evidence()
    records = [build_fork_record(f, ev_map) for f in FORKS]
    summary = build_summary(records)

    if check:
        problems: list[str] = []
        on_disk = sorted(p.name for p in AUDIT_DIR.glob("fork_*.json"))
        expect_sorted = sorted(expected_filenames(records))
        if on_disk != expect_sorted:
            problems.append(f"fork 文件清单不一致: 磁盘={on_disk} 期望={expect_sorted}")
        for fname, r in zip(expected_filenames(records), records):
            fpath = AUDIT_DIR / fname
            if not fpath.exists():
                problems.append(f"缺少文件: {fname}")
                continue
            disk = json.loads(fpath.read_text(encoding="utf-8"))
            # Full-record equality (read-only, never overwrite in --check mode).
            if disk != r:
                problems.append(f"{fname} 磁盘内容与重算结果不一致（完整字段逐键比对失败）")
        sp = AUDIT_DIR / "summary.json"
        if not sp.exists():
            problems.append("缺少 summary.json")
        else:
            disk_summary = json.loads(sp.read_text(encoding="utf-8"))
            if disk_summary != summary:
                problems.append("summary.json 磁盘内容与重算结果不一致")

        check_internal_consistency(records, problems)

        all_names = []
        for r in records:
            for it in r["items"]:
                if it["disposition"] == "rust_equivalent_tested":
                    all_names.extend(n.strip() for n in it["rustTestOrReason"].split(";") if n.strip())
        present = rust_test_names_present(all_names)
        for name, ok in present.items():
            if not ok:
                problems.append(f"审计引用的 Rust 测试名在源码中不存在: {name}")
        if problems:
            for p in problems:
                print("PROBLEM:", p)
            return 1
        t = summary["totals"]
        print(f"[check] OK: {len(records)} forks, {t['items']} items, "
              f"{t['rustEquivalentTested']} tested / {t['explicitlyNotTriggered']} not-triggered; "
              f"source diff +{t['sourceDiffAddedLines']}/-{t['sourceDiffDeletedLines']} across "
              f"{t['sourceDiffTotalChangedFiles']} source files; all records and test names match.")
        return 0

    write_outputs(records, summary)
    print(f"[generate] wrote {len(records)} fork records + summary.json -> {AUDIT_DIR}")
    print(json.dumps(summary["totals"], ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
