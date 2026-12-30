#!/usr/bin/env python3
"""一次性生成器：从预计算事实库 `comp_facts.json` 机械生成 `env_table_generated.rs`。

用途：保证 99 个 `MAGPIE_*` 名称与 26 个 CC 测试专用名称与事实库逐字一致，
避免手工抄表漏项。映射规则严格依据 `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md`
附录 G：`MAGPIE_<SUFFIX>` → `BUDDY_SWITCH_<SUFFIX>`；CC 变量 → `BUDDY_SWITCH_<NAME>`。

用法（仓库根目录，离线）：
    python crates/buddy-switch-core/src/modules/fusion_cfg_env/gen_env_table.py
"""

import json
import os
import sys

FACTS = os.environ.get(
    "WB_FACTS_JSON",
    r"C:\Users\Jackey\AppData\Local\Doubao\User Data\Default\.doubao\agent_mode\workspace"
    r"\.sessions\38412532716016421\agents\m_0cLyf5Gptlm\analysis\comp_facts.json",
)

# 附录 G 特殊说明：目标 AI 客户端自身识别的环境变量，写入客户端配置/拉起子进程时
# 必须按原名写入（客户端二进制只认原名），本仓读取时兼容规范变量来源。
NATIVE_PRESERVED = {
    "CLAUDE_CODE_GIT_BASH_PATH",
    "KIMI_DISABLE_OAUTH_LOCK",
    "OPENCODE_DB",
    "PI_CODING_AGENT_DIR",
}

# 操作系统通用变量：不纳入“本仓规范变量覆盖上游名”的默认优先级覆盖，仅备查透传。
OS_GENERIC = {
    "APPDATA", "HOME", "LOCALAPPDATA", "PATH", "LANG", "LC_ALL", "LC_MESSAGES",
    "NO_PROXY", "SHELL", "USER", "HOSTNAME", "COMPUTERNAME", "XDG_CONFIG_HOME",
    "XDG_DATA_HOME", "XDG_DATA_DIRS", "XDG_BIN_DIR", "PATHEXT", "GOPATH",
    "FNM_DIR", "NVM_DIR", "PNPM_HOME", "VOLTA_HOME", "RUNNER_TEMP", "RUSTC",
    "RUST_BACKTRACE", "SCOOP", "SCOOP_GLOBAL", "APPDIR", "APPIMAGE",
}

# 遥测硬禁开关：环境置位即强制关闭统计，优先级高于 settings（附录 G 例外不变量）。
HARD_DISABLE = {"MAGPIE_NO_STATS"}


def rust_str(s: str) -> str:
    return json.dumps(s, ensure_ascii=False)


def main() -> int:
    with open(FACTS, encoding="utf-8") as f:
        facts = json.load(f)

    mg = facts["mg_env"]
    cc_all = facts["cc_env"]
    cc_runtime = [x for x in cc_all if not x["is_test_only"]]
    cc_test = [x["name"] for x in cc_all if x["is_test_only"]]

    lines = []
    lines.append("//! 由 `gen_env_table.py` 从 `comp_facts.json` 机械生成，请勿手工编辑。")
    lines.append("//! 映射规则见 `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md` 附录 G。")
    lines.append("")
    lines.append("use super::env_compat::EnvMapping;")
    lines.append("")
    lines.append("/// 一个 `MAGPIE_*` 上游环境变量的登记条目。")
    lines.append("#[derive(Debug, Clone, PartialEq, Eq)]")
    lines.append("pub struct MagpieEnvSpec {")
    lines.append("    /// 上游原始环境变量名。")
    lines.append("    pub name: &'static str,")
    lines.append("    /// 本仓规范主变量名（`BUDDY_SWITCH_<后缀>`）。")
    lines.append("    pub canonical: &'static str,")
    lines.append("    /// 事实库分类口径。")
    lines.append("    pub kind: &'static str,")
    lines.append("    /// 上游引用文件（相对仓库根，便于追溯）。")
    lines.append("    pub source_files: &'static [&'static str],")
    lines.append("    /// 兼容映射类别。")
    lines.append("    pub mapping: EnvMapping,")
    lines.append("}")
    lines.append("")

    lines.append("/// 全部 99 个完整 `MAGPIE_*` 环境变量（事实库 `mg_env`，顺序与之一致）。")
    lines.append("pub static MAGPIE_ENV_REGISTRY: &[MagpieEnvSpec] = &[")
    for item in mg:
        name = item["name"]
        suffix = name[len("MAGPIE_"):]
        canonical = "BUDDY_SWITCH_" + suffix
        kind = item["kind"]
        files = item["files"]
        mapping = "EnvMapping::HardDisableStats" if name in HARD_DISABLE else "EnvMapping::BuddySwitchAlias"
        files_rust = " &[" + ", ".join(rust_str(x) for x in files) + "]"
        lines.append(
            "    MagpieEnvSpec { name: %s, canonical: %s, kind: %s, source_files: %s, mapping: %s },"
            % (rust_str(name), rust_str(canonical), rust_str(kind), files_rust, mapping)
        )
    lines.append("];")
    lines.append("")

    lines.append("/// 一个 CC 上游运行期环境变量的兼容别名条目。")
    lines.append("#[derive(Debug, Clone, PartialEq, Eq)]")
    lines.append("pub struct CcEnvAlias {")
    lines.append("    /// 上游原始环境变量名。")
    lines.append("    pub name: &'static str,")
    lines.append("    /// 本仓规范主变量名（`BUDDY_SWITCH_<NAME>`）。")
    lines.append("    pub canonical: &'static str,")
    lines.append("    /// 上游引用文件（相对仓库根）。")
    lines.append("    pub source_files: &'static [&'static str],")
    lines.append("    /// 是否操作系统通用变量（默认不纳入规范变量覆盖）。")
    lines.append("    pub os_generic: bool,")
    lines.append("    /// 目标客户端原生识别变量：写回客户端配置时按原名写入。")
    lines.append("    pub native_preserved: bool,")
    lines.append("}")
    lines.append("")

    lines.append("/// CC 非测试专用运行期环境变量别名表（事实库 `cc_env` 中 `is_test_only == false`）。")
    lines.append("pub static CC_RUNTIME_ENV_ALIASES: &[CcEnvAlias] = &[")
    for item in cc_runtime:
        name = item["name"]
        canonical = "BUDDY_SWITCH_" + name
        files = item["files"]
        os_generic = name in OS_GENERIC
        native = name in NATIVE_PRESERVED
        files_rust = " &[" + ", ".join(rust_str(x) for x in files) + "]"
        lines.append(
            "    CcEnvAlias { name: %s, canonical: %s, source_files: %s, os_generic: %s, native_preserved: %s },"
            % (rust_str(name), rust_str(canonical), files_rust, str(os_generic).lower(), str(native).lower())
        )
    lines.append("];")
    lines.append("")

    lines.append("/// 26 个 CC 测试沙箱/云测试专用环境变量：仅测试夹具使用，不进入生产优先级解析。")
    lines.append("pub static CC_TEST_ONLY_ENV_NAMES: &[&'static str] = &[")
    for name in cc_test:
        lines.append("    %s," % rust_str(name))
    lines.append("];")
    lines.append("")

    lines.append("/// 动态拼接前缀族（附录 G G.2）：`MAGPIE_OTEL_<后缀>` 与插件 `MAGPIE_<KEY>` 动态透传。")
    lines.append("pub static ENV_CONCAT_PREFIXES: &[&'static str] = &[")
    lines.append("    \"MAGPIE_\",")
    lines.append("    \"MAGPIE_OTEL_\",")
    lines.append("];")
    lines.append("")

    out = os.path.join(os.path.dirname(__file__), "env_table_generated.rs")
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines))

    print("wrote", out, "mg=", len(mg), "cc_runtime=", len(cc_runtime), "cc_test=", len(cc_test))
    return 0


if __name__ == "__main__":
    sys.exit(main())
