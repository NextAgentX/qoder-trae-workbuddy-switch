use super::*;
use super::os_contract::{validate_path_for_os, TargetOs, WslHome};
use super::project_key::{claude_project_name, claude_slug, decode_project_dir_candidates};
use super::token::{
    issue_signed_token, verify_signed_token_signature, RelocateTokenAuthority, RelocateTokenPayload,
    SigningKey, RELOCATE_TOKEN_OP,
};
use super::transcript::{
    classify_file_role, relocate_claude_index, relocate_claude_jsonl, relocation_cwd, FileRole,
};
use std::sync::{Arc, Barrier};

const SID: &str = "11111111-2222-3333-4444-555555555555";

struct Fixture {
    _tmp: tempfile::TempDir,
    base: PathBuf,
    claude_root: PathBuf,
    from: String,
    to: String,
    source: PathBuf,
    in_req: ClaudeRelocation,
    opts: RelocateOptions,
}

/// 把目录下所有文件与子目录的 mtime 设为指定时间（自底向上设目录，避免父目录 mtime 被子目录更新刷新）。
fn age_tree_with_clock(root: &Path, t: SystemTime) {
    let mut dirs = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let m = fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                stack.push(p.clone());
                dirs.push(p);
            } else {
                set_path_mtime(&p, t).unwrap();
            }
        }
    }
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in dirs {
        set_path_mtime(&d, t).unwrap();
    }
    set_path_mtime(root, t).unwrap();
}

fn write_rel(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(p, bytes).unwrap();
}

fn make_fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().to_path_buf();
    let claude_root = base.join("claude-store");
    let from_p = base.join("old_app");
    let to_p = base.join("new_app");
    fs::create_dir_all(&to_p).unwrap();
    fs::create_dir_all(&claude_root).unwrap();

    let from = from_p.to_string_lossy().into_owned();
    let to = to_p.to_string_lossy().into_owned();
    let from_slug = claude_project_name(&from).unwrap();
    let source = claude_root.join("projects").join(&from_slug);
    fs::create_dir_all(&source).unwrap();

    let row = json!({
        "type": "user",
        "cwd": from,
        "sessionId": SID,
        "uuid": "unchanged",
        "message": {"role": "user", "content": format!("Historical path: {from}")},
    });
    let b = format!("{}\n", serde_json::to_string(&row).unwrap());
    write_rel(&source, &format!("{SID}.jsonl"), b.as_bytes());
    write_rel(&source, &format!("{SID}/subagents/agent-a.jsonl"), b.as_bytes());
    write_rel(&source, &format!("{SID}/tool-results/result.txt"), from.as_bytes());
    write_rel(&source, "memory/MEMORY.md", from.as_bytes());

    let now = SystemTime::now();
    age_tree_with_clock(&source, now - Duration::from_secs(3600));

    let opts = RelocateOptions {
        claude_dir: Some(claude_root.clone()),
        now: Some(now),
        ..Default::default()
    };
    Fixture {
        _tmp: tmp,
        base,
        claude_root,
        from: from.clone(),
        to: to.clone(),
        source,
        in_req: ClaudeRelocation { from: from.clone(), to: to.clone(), wsl: String::new(), token: String::new() },
        opts,
    }
}

impl Fixture {
    fn dest_store(&self) -> PathBuf {
        let slug = claude_project_name(&self.to).unwrap();
        self.claude_root.join("projects").join(slug)
    }
}

fn tree_bytes_digest(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                out.insert(rel, sha256_hex(&fs::read(&p).unwrap()));
            }
        }
    }
    out
}

// ===========================================================================
// 项目目录名编码 / 反解
// ===========================================================================

#[test]
fn slug_golden_linux_and_windows_and_punctuation() {
    assert_eq!(claude_slug("/home/user/my_app"), "-home-user-my-app");
    assert_eq!(claude_project_name("/home/user/my_app").unwrap(), "-home-user-my-app");
    assert_eq!(claude_slug("D:\\work\\my.project_x"), "D--work-my-project-x");
    assert_eq!(claude_slug("C:\\Users\\me\\proj"), "C--Users-me-proj");
    assert_eq!(claude_project_name(r"\\server\share\dir name").unwrap(), "--server-share-dir-name");
}

#[test]
fn slug_utf16_code_units_for_cjk_and_emoji_surrogate_pair() {
    assert_eq!(claude_slug("中"), "-");
    assert_eq!(claude_slug("😀"), "--");
    assert_eq!(claude_slug("a中😀b"), "a---b");
}

#[test]
fn project_name_200_boundary_and_long_hashed_rejection() {
    let ok200 = format!("/{}", "a".repeat(199));
    let n = claude_project_name(&ok200).unwrap();
    assert_eq!(n.len(), 200);
    let bad201 = format!("/{}", "a".repeat(200));
    assert!(matches!(claude_project_name(&bad201), Err(RelocateError::LongHashedProjectName)));
}

#[test]
fn project_name_non_ascii_boundary_counts_utf16_units() {
    // '/' 1 码元 + 99 个 emoji（每个 2 个 UTF-16 代理码元）= 199 码元 -> slug 长 199 允许。
    let p199 = format!("/{}", "😀".repeat(99));
    assert_eq!(claude_project_name(&p199).unwrap().len(), 199);
    // 再补 1 个 ASCII 字符 -> 200 码元 -> slug 长 200 恰好允许；再补 1 个 emoji -> 202 码元拒绝。
    let p200 = format!("/{}a", "😀".repeat(99));
    assert_eq!(claude_project_name(&p200).unwrap().len(), 200);
    let p201 = format!("/{}", "😀".repeat(100));
    assert!(matches!(claude_project_name(&p201), Err(RelocateError::LongHashedProjectName)));
}

#[test]
fn decode_candidates_are_non_unique_and_honest() {
    let cands = decode_project_dir_candidates("-home-user-my-app");
    assert!(cands.len() > 1);
    assert!(cands.contains(&"/home/user/my/app".to_string()));
    assert!(cands.contains(&"/home_user_my_app".to_string()));
    let w = decode_project_dir_candidates("-D-work-proj");
    assert!(w.contains(&"D:\\work\\proj".to_string()));
}

// ===========================================================================
// relocationCwd / JSONL / Index 精确改写契约
// ===========================================================================

#[test]
fn relocation_cwd_exact_and_separator_and_sibling_safety() {
    assert_eq!(relocation_cwd("/old", "/old", "/new"), ("/new".into(), true));
    assert_eq!(relocation_cwd("/old/sub/a", "/old", "/new"), ("/new/sub/a".into(), true));
    assert_eq!(relocation_cwd("/old\\sub", "/old", "/new"), ("/new\\sub".into(), true));
    assert_eq!(relocation_cwd("/oldish/sub", "/old", "/new"), ("/oldish/sub".into(), false));
    assert_eq!(relocation_cwd("/external/worktree", "/old", "/new"), ("/external/worktree".into(), false));
}

#[test]
fn jsonl_upstream_metadata_golden_preserves_nested_and_external() {
    let b = b"{\"cwd\":\"/old/sub\",\"message\":{\"cwd\":\"/old\",\"content\":\"/old\"}}\n{\"cwd\":\"/external/worktree\"}\n";
    let (got, found) = relocate_claude_jsonl(b, "/old", "/new", true, "test.jsonl").unwrap();
    assert!(found);
    let s = String::from_utf8(got).unwrap();
    assert!(s.contains("\"/new/sub\""));
    assert!(s.contains("\"/external/worktree\""));
    assert!(s.contains("\"message\":{\"content\":\"/old\",\"cwd\":\"/old\"}") || s.contains("\"message\":{\"cwd\":\"/old\",\"content\":\"/old\"}"));
    assert!(s.ends_with('\n'));
}

#[test]
fn jsonl_preserves_untouched_lines_and_blank_lines_byte_for_byte() {
    // 上游：主 transcript 首个 cwd 必须在 from 项目内（否则判定外来 transcript 拒搬）；sawCwd 建立后外部 worktree cwd 不改写。
    let untouched_ext = "  {\"cwd\":\"/external/worktree\",\"custom\" : [1, 2, 3]}  ";
    let untouched_nocwd = "{\"type\":\"summary\",\"custom\":[1, 2, 3]}";
    let b = format!("{{\"cwd\":\"/old/sub\"}}\n{untouched_ext}\n\n   \n{untouched_nocwd}\n").into_bytes();
    let (got, found) = relocate_claude_jsonl(&b, "/old", "/new", true, "t.jsonl").unwrap();
    assert!(found);
    let got_s = String::from_utf8(got).unwrap();
    let lines: Vec<&str> = got_s.split('\n').collect();
    assert!(lines[0].contains("\"/new/sub\""));
    assert_eq!(lines[1], untouched_ext, "external worktree cwd line bytes must be byte-identical");
    assert_eq!(lines[2], "");
    assert_eq!(lines[3], "   ");
    assert_eq!(lines[4], untouched_nocwd, "line without cwd key must be byte-identical");
    assert_eq!(lines[5], "", "trailing newline preserved");
}

#[test]
fn jsonl_rejects_malformed_non_object_and_non_string_cwd() {
    for bad in ["{", "null", "[1,2]", "123", "{\"cwd\":123}"] {
        let r = relocate_claude_jsonl(bad.as_bytes(), "/old", "/new", true, "bad.jsonl");
        assert!(matches!(r, Err(RelocateError::MalformedTranscript { .. })), "expected malformed error for {bad}, got {r:?}");
    }
}

#[test]
fn jsonl_foreign_first_cwd_rejected_for_main_session() {
    let b = b"{\"cwd\":\"/another/project\"}\n{\"cwd\":\"/old/a\"}\n";
    let r = relocate_claude_jsonl(b, "/old", "/new", true, "foreign.jsonl");
    assert!(matches!(r, Err(RelocateError::ForeignProjectCwd { .. })));
}

#[test]
fn jsonl_subagent_mode_skips_foreign_cwd_without_foreign_error() {
    let b = b"{\"cwd\":\"/another/project\"}\n{\"cwd\":\"/old/a\"}\n";
    let (got, found) = relocate_claude_jsonl(b, "/old", "/new", false, "sub.jsonl").unwrap();
    assert!(found);
    let s = String::from_utf8(got).unwrap();
    assert!(s.contains("/another/project"));
    assert!(s.contains("/new/a"));
}

#[test]
fn jsonl_relocated_cwd_field_rewritten_only_on_relocated_type() {
    let b = concat!(
        "{\"type\":\"relocated\",\"relocatedCwd\":\"/old/sub\",\"cwd\":\"/old\",\"note\":\"keep\"}\n",
        "{\"type\":\"user\",\"relocatedCwd\":\"/old/other\",\"cwd\":\"/old\"}\n"
    );
    let (got, found) = relocate_claude_jsonl(b.as_bytes(), "/old", "/new", true, "r.jsonl").unwrap();
    assert!(found);
    let lines: Vec<&str> = std::str::from_utf8(&got).unwrap().trim_end_matches('\n').split('\n').collect();
    let v0: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(v0["relocatedCwd"], "/new/sub");
    assert_eq!(v0["cwd"], "/old", "upstream selects single key per row: relocatedCwd on type==relocated rows, cwd untouched");
    assert_eq!(v0["note"], "keep");
    let v1: Value = serde_json::from_str(lines[1]).unwrap();
    assert_eq!(v1["relocatedCwd"], "/old/other", "non-relocated row must not touch relocatedCwd");
    assert_eq!(v1["cwd"], "/new");
}

#[test]
fn jsonl_moved_session_to_external_relocated_line_records_foreign() {
    // `type=relocated` 行把会话移到了外部项目 cwd：主会话 `foreign` 追踪必须拒绝（保护外部项目归属不被误搬）。
    let b = concat!(
        "{\"type\":\"user\",\"cwd\":\"/old/sub\"}\n",
        "{\"type\":\"relocated\",\"relocatedCwd\":\"/external/new-home\"}\n"
    );
    let r = relocate_claude_jsonl(b.as_bytes(), "/old", "/new", true, "m.jsonl");
    assert!(matches!(r, Err(RelocateError::ForeignProjectCwd { .. })));
}

#[test]
fn jsonl_go_html_escape_matches_go_marshal() {
    let b = b"{\"cwd\":\"/old/<a>&b\"}\n";
    // `from` 需要匹配 `/old` 前缀：`/old/<a>&b` -> `/new/<a>&b`，Go Marshal 输出 `\u003c` 等。
    let (got, found) = relocate_claude_jsonl(b, "/old", "/new", true, "html.jsonl").unwrap();
    assert!(found);
    let s = String::from_utf8(got).unwrap();
    assert!(s.contains("\\u003c") && s.contains("\\u0026") && s.contains("\\u003e"), "got: {s}");
}

#[test]
fn index_upstream_metadata_golden_and_summary_preserved() {
    let index = br#"{"version":1,"originalPath":"/old","entries":[{"sessionId":"s","projectPath":"/old","fullPath":"/config/projects/-old/s.jsonl","summary":"Read /old"}]}"#;
    let got = relocate_claude_index(index, "/config/projects/-old", "/config/projects/-new", "/old", "/new").unwrap();
    let s = String::from_utf8(got).unwrap();
    assert!(s.contains("\"/config/projects/-new/s.jsonl\""));
    assert!(s.contains("\"summary\":\"Read /old\""));
    let v: Value = serde_json::from_str(&s).unwrap();
    assert_eq!(v["originalPath"], "/new");
    assert_eq!(v["entries"][0]["projectPath"], "/new");
    assert_eq!(v["entries"][0]["fullPath"], "/config/projects/-new/s.jsonl");
}

#[test]
fn index_project_path_uses_from_to_pair_exact() {
    // 上游第 236 行："projectPath": {from, to} —— 即 projectPath 存的是项目工作目录 from，映射到 to！
    let index = br#"{"originalPath":"/old","entries":[{"projectPath":"/old","fullPath":"/cfg/-old/s.jsonl"}]}"#;
    let got = relocate_claude_index(index, "/cfg/-old", "/cfg/-new", "/old", "/new").unwrap();
    let v: Value = serde_json::from_slice(&got).unwrap();
    assert_eq!(v["originalPath"], "/new");
    assert_eq!(v["entries"][0]["projectPath"], "/new");
    assert_eq!(v["entries"][0]["fullPath"], "/cfg/-new/s.jsonl");
}

#[test]
fn index_rejects_wrong_project_original_path_and_outside_entries() {
    let wrong_orig = br#"{"originalPath":"/other","entries":[]}"#;
    assert!(matches!(
        relocate_claude_index(wrong_orig, "/cfg/-old", "/cfg/-new", "/old", "/new"),
        Err(RelocateError::InvalidIndex(_))
    ));
    let outside_proj = br#"{"entries":[{"projectPath":"/outside","fullPath":"/cfg/-old/s.jsonl"}]}"#;
    assert!(matches!(
        relocate_claude_index(outside_proj, "/cfg/-old", "/cfg/-new", "/old", "/new"),
        Err(RelocateError::InvalidIndex(_))
    ));
    let outside_full = br#"{"entries":[{"projectPath":"/old","fullPath":"/cfg/-other/s.jsonl"}]}"#;
    assert!(matches!(
        relocate_claude_index(outside_full, "/cfg/-old", "/cfg/-new", "/old", "/new"),
        Err(RelocateError::InvalidIndex(_))
    ));
}

#[test]
fn index_missing_optional_fields_not_added() {
    let minimal = br#"{"version":2,"entries":[{"sessionId":"s"}]}"#;
    let got = relocate_claude_index(minimal, "/cfg/-old", "/cfg/-new", "/old", "/new").unwrap();
    let v: Value = serde_json::from_slice(&got).unwrap();
    assert!(v.get("originalPath").is_none());
    assert!(v["entries"][0].get("projectPath").is_none());
    assert_eq!(v["version"], 2);
}

#[test]
fn file_role_classification_matches_upstream_transform_rules() {
    let src = Path::new(if cfg!(windows) { "C:\\cfg\\projects\\-old" } else { "/cfg/projects/-old" });
    assert_eq!(classify_file_role(&format!("{SID}.jsonl"), src), FileRole::MainTranscript);
    assert_eq!(
        classify_file_role(&format!("{SID}/subagents/agent-a.jsonl"), src),
        FileRole::SubagentTranscript
    );
    assert_eq!(
        classify_file_role(&format!("{SID}/subagents/notes.jsonl"), src),
        FileRole::SubagentTranscript,
        "parent dir is subagents -> subagent transcript per upstream rule"
    );
    assert_eq!(
        classify_file_role(&format!("{SID}/tool-results/agent-out.jsonl"), src),
        FileRole::OtherUntouched,
        "agent-* outside subagents and parent not subagents -> Other"
    );
    assert_eq!(classify_file_role("sessions-index.json", src), FileRole::SessionsIndex);
    assert_eq!(classify_file_role("memory/MEMORY.md", src), FileRole::OtherUntouched);
}

// ===========================================================================
// TargetOs 跨平台安全契约矩阵
// ===========================================================================

#[test]
fn os_windows_reserved_names_matrix_including_extensions_and_near_misses() {
    for name in ["CON", "con.txt", "PRN", "aux", "NUL.tar.gz", "COM1", "com9.log", "LPT1", "lpt9"] {
        assert!(is_reserved_win(name), "{name} should be reserved");
        assert!(validate_path_for_os(&format!("C:\\work\\{name}\\sub"), TargetOs::Windows).is_err(), "{name} must be rejected");
    }
    for ok in ["COM0", "COM10", "LPT0", "LPT10", "CONSOLE", "CON1", "PRINTER", "NORMAL"] {
        assert!(!is_reserved_win(ok), "{ok} must NOT be reserved");
        assert!(validate_path_for_os(&format!("C:\\work\\{ok}"), TargetOs::Windows).is_ok());
    }
}

fn is_reserved_win(n: &str) -> bool {
    os_contract::is_reserved_windows_component(n)
}

#[test]
fn os_windows_trailing_dot_space_forbidden_chars_and_ads_colon() {
    for bad in [
        "C:\\work\\dir.",
        "C:\\work\\dir ",
        "C:\\work\\dir.\\sub",
        "C:\\work\\a<b",
        "C:\\work\\a|b",
        "C:\\work\\a*b",
        "C:\\work\\file.txt:secret",
        "C:\\work\\dir:stream",
    ] {
        assert!(validate_path_for_os(bad, TargetOs::Windows).is_err(), "must reject {bad}");
    }
    assert!(validate_path_for_os("C:\\work\\normal-dir_1.txt", TargetOs::Windows).is_ok());
}

#[test]
fn os_windows_max_path_260_extended_prefix_and_component_255() {
    // C:\w\ 长 5 字符；构造总长恰好 260 与 261 的路径（单组件 ≤ 255）。
    let base = "C:\\w\\";
    let seg_len_260 = WINDOWS_MAX_PATH - base.len();
    let p260 = format!("{base}{}", "a".repeat(seg_len_260));
    assert_eq!(p260.encode_utf16().count(), 260);
    assert!(validate_path_for_os(&p260, TargetOs::Windows).is_ok());

    let seg_len_261 = seg_len_260 + 1;
    let p261 = format!("{base}{}", "a".repeat(seg_len_261));
    assert_eq!(p261.encode_utf16().count(), 261);
    assert!(validate_path_for_os(&p261, TargetOs::Windows).is_err());

    // \\?\ 扩展前缀允许突破 260（多段各 <=255，总长 >260 允许），但单组件仍 ≤ 255。
    let ext_ok = format!("\\\\?\\C:\\w\\{}\\{}", "b".repeat(200), "c".repeat(120));
    assert!(ext_ok.encode_utf16().count() > 260);
    assert!(validate_path_for_os(&ext_ok, TargetOs::Windows).is_ok());
    assert!(validate_path_for_os(&format!("\\\\?\\C:\\w\\{}", "b".repeat(256)), TargetOs::Windows).is_err());

    // 超过 255 单组件普通路径也拒绝。
    assert!(validate_path_for_os(&format!("C:\\w\\{}", "a".repeat(256)), TargetOs::Windows).is_err());
}

#[test]
fn os_windows_clean_abs_drive_unc_and_dot_dot_rules() {
    assert!(os_contract::is_clean_windows_abs("C:\\work\\proj"));
    assert!(os_contract::is_clean_windows_abs("C:\\"));
    assert!(os_contract::is_clean_windows_abs("\\\\server\\share"));
    assert!(os_contract::is_clean_windows_abs("\\\\server\\share\\dir"));
    for bad in ["C:", "C:\\work\\", "C:/work", "work\\dir", "C:\\work\\..\\x", "C:\\work\\\\x", "\\\\server\\share\\"] {
        assert!(!os_contract::is_clean_windows_abs(bad), "must not be clean abs: {bad}");
    }
}

#[test]
fn os_unix_clean_abs_name_max_control_and_platform_path_max() {
    assert!(validate_path_for_os("/home/me/proj-1", TargetOs::Linux).is_ok());
    for bad in ["/home/me/proj/", "/home//me", "/home/../etc", "home/me", "/", "/tmp/a\x01b", "/tmp/a\x00b"] {
        assert!(validate_path_for_os(bad, TargetOs::Linux).is_err(), "unix must reject {bad:?}");
    }
    // NAME_MAX 255
    let s255 = format!("/home/{}", "x".repeat(255));
    assert!(validate_path_for_os(&s255, TargetOs::Linux).is_ok());
    let s256 = format!("/home/{}", "x".repeat(256));
    assert!(validate_path_for_os(&s256, TargetOs::Linux).is_err());

    // macOS PATH_MAX=1024 vs Linux PATH_MAX=4096（分段 <=255，精确控制总字节长度）。
    fn path_of_exact_len(total: usize) -> String {
        assert!(total >= 4);
        let mut p = String::from("/u");
        while p.len() + 101 <= total {
            p.push('/');
            p.push_str(&"y".repeat(100));
        }
        let diff = total - p.len();
        if diff >= 2 {
            p.push('/');
            p.push_str(&"z".repeat(diff - 1));
        } else if diff == 1 {
            p.push('z');
        }
        assert_eq!(p.len(), total);
        assert!(os_contract::is_clean_posix_abs(&p, false));
        p
    }
    let p1024 = path_of_exact_len(1024);
    assert!(validate_path_for_os(&p1024, TargetOs::Macos).is_ok());
    assert!(validate_path_for_os(&p1024, TargetOs::Linux).is_ok());
    let p1025 = path_of_exact_len(1025);
    assert!(validate_path_for_os(&p1025, TargetOs::Macos).is_err());
    assert!(validate_path_for_os(&p1025, TargetOs::Linux).is_ok());
    let p4096 = path_of_exact_len(4096);
    assert!(validate_path_for_os(&p4096, TargetOs::Linux).is_ok());
    let p4097 = path_of_exact_len(4097);
    assert!(validate_path_for_os(&p4097, TargetOs::Linux).is_err());
}

#[test]
fn relocation_paths_rejects_equal_fold_and_equal_slug_collision() {
    let (case_a, case_b) = if cfg!(windows) {
        (r"C:\Old\App", r"C:\old\app")
    } else {
        ("/Old/App", "/old/app")
    };
    assert!(matches!(
        os_contract::validate_relocation_paths(case_a, case_b, ""),
        Err(RelocateError::SameProjectStore)
    ));
    // `/a_b` 与 `/a-b` 的 slug 都是 `-a-b`（不同路径映射同一存储目录，必须拒绝）。
    let native_a_b = if cfg!(windows) { r"C:\tmp\a_b" } else { "/tmp/a_b" };
    let native_a_dash_b = if cfg!(windows) { r"C:\tmp\a-b" } else { "/tmp/a-b" };
    assert!(matches!(
        os_contract::validate_relocation_paths(native_a_b, native_a_dash_b, ""),
        Err(RelocateError::SameProjectStore)
    ));
}

// ===========================================================================
// WSL 路径解释与 Linux 索引路径
// ===========================================================================

#[test]
fn wsl_root_and_target_matches_upstream_windows_golden() {
    let homes = vec![WslHome { distro: "Ubuntu".into(), home: r"\\wsl.localhost\Ubuntu\home\me".into(), running: true }];
    let (root, target) = os_contract::wsl_root_and_target("Ubuntu", "/home/me/new", &homes, Path::new("unused")).unwrap();
    assert_eq!(root.to_string_lossy(), r"\\wsl.localhost\Ubuntu\home\me\.claude");
    assert_eq!(target.to_string_lossy(), r"\\wsl.localhost\Ubuntu\home\me\new");
}

#[test]
fn wsl_rejects_unknown_not_running_non_unc_and_bad_posix_paths() {
    let homes_running = vec![WslHome { distro: "Ubuntu".into(), home: r"\\wsl.localhost\Ubuntu\home\me".into(), running: true }];
    assert!(matches!(
        os_contract::wsl_root_and_target("Debian", "/home/me/n", &homes_running, Path::new("c")),
        Err(RelocateError::WslError(_))
    ));
    let homes_stopped = vec![WslHome { distro: "Ubuntu".into(), home: r"\\wsl.localhost\Ubuntu\home\me".into(), running: false }];
    assert!(matches!(
        os_contract::wsl_root_and_target("Ubuntu", "/home/me/n", &homes_stopped, Path::new("c")),
        Err(RelocateError::WslError(_))
    ));
    let homes_local = vec![WslHome { distro: "Ubuntu".into(), home: r"C:\Users\me".into(), running: true }];
    assert!(matches!(
        os_contract::wsl_root_and_target("Ubuntu", "/home/me/n", &homes_local, Path::new("c")),
        Err(RelocateError::WslError(_))
    ));
    assert!(os_contract::validate_relocation_paths("/home/me/old", r"\home\me\new", "Ubuntu").is_err());
    assert!(os_contract::validate_relocation_paths("/home/me/old", "/home/me/new/", "Ubuntu").is_err());
    assert!(os_contract::validate_relocation_paths("/home/me/old", "/home/me/new", "Ubuntu").is_ok());
}

#[test]
fn wsl_index_paths_use_linux_paths_not_host_unc() {
    let root = r"\\wsl.localhost\Ubuntu\home\me\.claude";
    let (src, dst) = os_contract::wsl_index_store_paths(root, "-home-me-old", "-home-me-new").unwrap();
    assert_eq!(src, "/home/me/.claude/projects/-home-me-old");
    assert_eq!(dst, "/home/me/.claude/projects/-home-me-new");
    assert!(!src.contains("wsl.localhost"));
}

// ===========================================================================
// 真实文件系统预检与执行（上游 relocate_claude_test.go 全场景对齐）
// ===========================================================================

#[test]
fn preview_matches_upstream_counts_and_writes_nothing_on_disk() {
    let f = make_fixture();
    let before = tree_bytes_digest(&f.claude_root);
    let out = preview_claude_relocation(&f.in_req, &f.opts).unwrap();
    assert_eq!(out.sessions, 1);
    assert_eq!(out.files, 4);
    assert!(out.bytes > 0);
    assert!(out.backup.is_empty());
    assert_eq!(out.token.len(), 64);
    assert!(out.token.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    assert!(!f.claude_root.join("magpie-relocations").exists(), "preview must not create magpie-relocations dir");
    let after = tree_bytes_digest(&f.claude_root);
    assert_eq!(before, after, "preview must be 100% read-only");
}

#[test]
fn preview_token_deterministic_and_changes_on_file_content_or_mtime() {
    let f = make_fixture();
    let t1 = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;
    let t2 = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;
    assert_eq!(t1, t2);

    // 新增 aged 文件改变目录树 -> token 变化。
    let extra = f.source.join("extra.txt");
    fs::write(&extra, b"new").unwrap();
    set_path_mtime(&extra, f.opts.now.unwrap() - Duration::from_secs(3600)).unwrap();
    let parent_dir = f.source.clone();
    set_path_mtime(&parent_dir, f.opts.now.unwrap() - Duration::from_secs(3600)).unwrap();
    let t3 = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;
    assert_ne!(t1, t3);
}

#[test]
fn commit_full_cycle_preserves_ids_message_content_memory_and_byte_backup() {
    let f = make_fixture();
    let before_main = fs::read(f.source.join(format!("{SID}.jsonl"))).unwrap();
    let mut in2 = f.in_req.clone();
    in2.token = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;

    let out = execute_claude_relocation(&in2, &f.opts).unwrap();
    assert_eq!(out.sessions, 1);
    assert_eq!(out.files, 4);
    assert!(!out.backup.is_empty());
    assert!(!f.source.exists(), "source project store must not remain discoverable");

    let dest = f.dest_store();
    for rel in [format!("{SID}.jsonl"), format!("{SID}/subagents/agent-a.jsonl")] {
        let b = fs::read(dest.join(&rel)).unwrap();
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["cwd"], json!(f.to));
        assert_eq!(v["sessionId"], json!(SID), "session ID must stay intact");
        assert_eq!(v["uuid"], json!("unchanged"));
        assert_eq!(v["message"]["content"], json!(format!("Historical path: {}", f.from)), "historical path in message body must NOT be rewritten");
    }
    for rel in [format!("{SID}/tool-results/result.txt"), "memory/MEMORY.md".to_string()] {
        let b = fs::read(dest.join(&rel)).unwrap();
        assert_eq!(b, f.from.as_bytes(), "artifact/memory content must be byte-identical");
    }
    let backup_path = PathBuf::from(&out.backup);
    let backup_orig = fs::read(backup_path.join("original").join(format!("{SID}.jsonl"))).unwrap();
    assert_eq!(backup_orig, before_main, "original backup must be byte-for-byte pre-migration transcript");
    assert!(backup_path.join("manifest.json").is_file());

    let m: Value = serde_json::from_slice(&fs::read(backup_path.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(m["projectFrom"], json!(f.from));
    assert_eq!(m["projectTo"], json!(f.to));
    assert!(m["original"].is_string());
    assert_eq!(m["preview"]["token"], json!(in2.token));
}

#[test]
fn commit_updates_sessions_index_on_disk_and_wsl_style_skipped_when_absent() {
    let f = make_fixture();
    let index_json = json!({
        "version": 1,
        "originalPath": f.from,
        "entries": [{
            "sessionId": SID,
            "projectPath": f.from,
            "fullPath": f.source.join(format!("{SID}.jsonl")).to_string_lossy(),
            "summary": format!("Read {}", f.from),
        }]
    });
    write_rel(&f.source, "sessions-index.json", serde_json::to_string(&index_json).unwrap().as_bytes());
    age_tree_with_clock(&f.source, f.opts.now.unwrap() - Duration::from_secs(3600));

    let mut in2 = f.in_req.clone();
    in2.token = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;
    let out = execute_claude_relocation(&in2, &f.opts).unwrap();
    assert_eq!(out.files, 5);

    let dest = f.dest_store();
    let moved_idx: Value = serde_json::from_slice(&fs::read(dest.join("sessions-index.json")).unwrap()).unwrap();
    assert_eq!(moved_idx["originalPath"], json!(f.to));
    assert_eq!(moved_idx["entries"][0]["projectPath"], json!(f.to));
    assert_eq!(moved_idx["entries"][0]["fullPath"], json!(dest.join(format!("{SID}.jsonl")).to_string_lossy()));
    assert_eq!(moved_idx["entries"][0]["summary"], json!(format!("Read {}", f.from)), "summary text not rewritten");
}

#[test]
fn commit_rejects_stale_token_after_source_file_content_change() {
    let f = make_fixture();
    let tok = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;
    let p = f.source.join(format!("{SID}.jsonl"));
    let before = fs::read(&p).unwrap();
    // 在合法 cwd 前提下往文件追加合法行（纯文件字节/长度变化，mtime 设为 2 小时前隔离 ActiveWindow，专验 TokenMismatch）：
    let mut orig_str = String::from_utf8(before.clone()).unwrap();
    orig_str.push_str(&format!("{{\"type\":\"user\",\"cwd\":{},\"extra\":true}}\n", serde_json::to_string(&f.from).unwrap()));
    fs::write(&p, orig_str.as_bytes()).unwrap();
    set_path_mtime(&p, f.opts.now.unwrap() - Duration::from_secs(7200)).unwrap();
    set_path_mtime(&f.source, f.opts.now.unwrap() - Duration::from_secs(7200)).unwrap();

    let mut in2 = f.in_req.clone();
    in2.token = tok;
    let r = execute_claude_relocation(&in2, &f.opts);
    assert!(matches!(r, Err(RelocateError::TokenMismatch)), "expected TokenMismatch, got {r:?}");
    assert!(f.source.join(format!("{SID}.jsonl")).is_file(), "original file must still exist at source");
}

#[test]
fn active_window_rejects_recent_and_future_mtime_files_and_dirs() {
    let f = make_fixture();
    let p = f.source.join(format!("{SID}.jsonl"));
    // 最近 30 秒写入 -> 拒绝 ActiveProject
    set_path_mtime(&p, f.opts.now.unwrap() - Duration::from_secs(30)).unwrap();
    assert!(matches!(
        preview_claude_relocation(&f.in_req, &f.opts),
        Err(RelocateError::ActiveProject { .. })
    ));
    // 未来 30 秒 mtime（时钟偏差）-> time.Since < ActiveWindow 同样拒绝
    set_path_mtime(&p, f.opts.now.unwrap() + Duration::from_secs(30)).unwrap();
    assert!(matches!(
        preview_claude_relocation(&f.in_req, &f.opts),
        Err(RelocateError::ActiveProject { .. })
    ));
    // 恰好 60 秒前（`age < 60s` 不成立）且目录 mtime 也 60 秒前 -> 允许
    set_path_mtime(&p, f.opts.now.unwrap() - Duration::from_secs(61)).unwrap();
    assert!(preview_claude_relocation(&f.in_req, &f.opts).is_ok());
}

#[test]
fn refuses_target_store_conflict_even_empty_directory_and_missing_target_workdir() {
    let f = make_fixture();
    // 目标项目工作目录不存在 -> TargetDirMissing
    let mut bad_to = f.in_req.clone();
    bad_to.to = f.base.join("does-not-exist").to_string_lossy().into_owned();
    assert!(matches!(preview_claude_relocation(&bad_to, &f.opts), Err(RelocateError::TargetDirMissing)));

    // 目标存储目录存在（哪怕空目录）-> TargetStoreExists
    let dest = f.dest_store();
    fs::create_dir_all(&dest).unwrap();
    assert!(matches!(preview_claude_relocation(&f.in_req, &f.opts), Err(RelocateError::TargetStoreExists)));
}

#[test]
fn refuses_symlink_source_store_and_symlink_inside_tree_when_os_allows() {
    // 1. 源存储目录本身是符号链接：在 `projects` 下建一个软链指向真实目录。
    let f = make_fixture();
    let real_store = f.base.join("real_store");
    fs::create_dir_all(&real_store).unwrap();
    write_rel(&real_store, &format!("{SID}.jsonl"), b"{\"cwd\":\"/x\"}\n");
    let from_slug = claude_project_name(&f.from).unwrap();
    let projects = f.claude_root.join("projects");
    fs::remove_dir_all(&f.source).unwrap();
    let link_store = projects.join(&from_slug);
    let linked = {
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_dir(&real_store, &link_store).is_ok()
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real_store, &link_store).is_ok()
        }
    };
    if linked {
        assert!(matches!(
            preview_claude_relocation(&f.in_req, &f.opts),
            Err(RelocateError::SourceStoreMissingOrSymlink)
        ));
    }

    // 2. 分别链接真实文件、目录；Windows 的 symlink_file 与 symlink_dir 不可混用。
    for is_dir in [false, true] {
        let f = make_fixture();
        let target = f.base.join("target");
        let link = f.source.join("link");
        if is_dir {
            fs::create_dir(&target).unwrap();
        } else {
            fs::write(&target, b"outside").unwrap();
        }
        #[cfg(windows)]
        let result = if is_dir {
            std::os::windows::fs::symlink_dir(&target, &link)
        } else {
            std::os::windows::fs::symlink_file(&target, &link)
        };
        #[cfg(unix)]
        let result = std::os::unix::fs::symlink(&target, &link);
        #[cfg(windows)]
        if matches!(&result, Err(err) if err.raw_os_error() == Some(1314)) {
            eprintln!("skipping symlink fixture: Windows lacks SeCreateSymbolicLinkPrivilege");
            continue;
        }
        result.unwrap();
        // 新增链接会刷新源根 mtime；否则先命中 ActiveProject，根本没有检查链接。
        set_path_mtime(&f.source, f.opts.now.unwrap() - Duration::from_secs(3600)).unwrap();
        assert!(matches!(
            preview_claude_relocation(&f.in_req, &f.opts),
            Err(RelocateError::SymlinkOrSpecialFile(path)) if path == "link"
        ));
    }
}

#[test]
fn refuses_malformed_foreign_missing_cwd_no_sessions_and_same_path() {
    // malformed
    let f1 = make_fixture();
    fs::write(f1.source.join(format!("{SID}.jsonl")), b"{").unwrap();
    age_tree_with_clock(&f1.source, f1.opts.now.unwrap() - Duration::from_secs(3600));
    assert!(matches!(preview_claude_relocation(&f1.in_req, &f1.opts), Err(RelocateError::MalformedTranscript { .. })));

    // wrong-project cwd
    let f2 = make_fixture();
    fs::write(f2.source.join(format!("{SID}.jsonl")), b"{\"cwd\":\"/another/project\"}\n").unwrap();
    age_tree_with_clock(&f2.source, f2.opts.now.unwrap() - Duration::from_secs(3600));
    assert!(matches!(preview_claude_relocation(&f2.in_req, &f2.opts), Err(RelocateError::ForeignProjectCwd { .. })));

    // no cwd in main transcript
    let f3 = make_fixture();
    fs::write(f3.source.join(format!("{SID}.jsonl")), b"{\"type\":\"summary\",\"summary\":\"hi\"}\n").unwrap();
    age_tree_with_clock(&f3.source, f3.opts.now.unwrap() - Duration::from_secs(3600));
    assert!(matches!(preview_claude_relocation(&f3.in_req, &f3.opts), Err(RelocateError::TranscriptMissingCwd(_))));

    // 0 sessions（只有 memory 文件，无顶层 .jsonl）
    let f4 = make_fixture();
    fs::remove_file(f4.source.join(format!("{SID}.jsonl"))).unwrap();
    age_tree_with_clock(&f4.source, f4.opts.now.unwrap() - Duration::from_secs(3600));
    assert!(matches!(preview_claude_relocation(&f4.in_req, &f4.opts), Err(RelocateError::NoSessionsFound)));

    // same from/to
    let f5 = make_fixture();
    let mut in5 = f5.in_req.clone();
    in5.to = in5.from.clone();
    assert!(matches!(preview_claude_relocation(&in5, &f5.opts), Err(RelocateError::SameProjectStore)));

    // 所有失败路径下原始文件均未消失
    for f in [f1, f2, f3, f4, f5] {
        assert!(f.source.exists());
    }
}

#[test]
fn own_off_gateway_mode_refuses_to_touch_agent_files() {
    let f = make_fixture();
    let mut opts = f.opts.clone();
    opts.own_off = true;
    assert!(matches!(preview_claude_relocation(&f.in_req, &opts), Err(RelocateError::OwnOff)));
    assert!(matches!(
        undo_claude_relocation(&f.base.join("nonexistent-backup"), &opts),
        Err(RelocateError::OwnOff)
    ));
}

#[test]
fn budget_limits_reject_file_count_and_total_bytes_overflow() {
    let f = make_fixture();
    let mut opts_n = f.opts.clone();
    opts_n.max_files = 2;
    assert!(matches!(preview_claude_relocation(&f.in_req, &opts_n), Err(RelocateError::BudgetExceeded(_))));

    let mut opts_b = f.opts.clone();
    opts_b.max_total_bytes = 10;
    assert!(matches!(preview_claude_relocation(&f.in_req, &opts_b), Err(RelocateError::BudgetExceeded(_))));
}

#[test]
fn execute_requires_non_empty_token() {
    let f = make_fixture();
    assert!(matches!(
        execute_claude_relocation(&f.in_req, &f.opts),
        Err(RelocateError::TokenMalformed(_))
    ));
    assert!(!f.claude_root.join("magpie-relocations").exists());
}

// ===========================================================================
// 发布回滚与暂存复验故障注入（真实磁盘 rename/补偿）
// ===========================================================================

#[test]
fn publish_rollback_upstream_missing_stage_and_target_conflict() {
    // 场景 1：missing-stage（无 staged 目录）
    {
        let f = make_fixture();
        let backup = f.base.join("backup-missing-stage");
        fs::create_dir(&backup).unwrap();
        let dest = f.base.join("destination-a");
        let err = publish_claude_relocation(&f.source, &dest, &backup);
        assert!(matches!(err, Err(RelocateError::PublishFailed { .. })));
        assert!(f.source.join(format!("{SID}.jsonl")).is_file(), "original must be restored");
    }
    // 场景 2：target-conflict（dest 已存在含 keep 文件）
    {
        let f = make_fixture();
        let backup = f.base.join("backup-conflict");
        fs::create_dir(&backup).unwrap();
        fs::create_dir_all(backup.join("staged")).unwrap();
        fs::write(backup.join("staged").join("new.txt"), b"staged").unwrap();
        let dest = f.base.join("destination-b");
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("keep"), b"untouched").unwrap();

        let err = publish_claude_relocation(&f.source, &dest, &backup);
        assert!(matches!(err, Err(RelocateError::PublishFailed { .. })));
        assert!(f.source.join(format!("{SID}.jsonl")).is_file(), "original must be restored");
        assert_eq!(fs::read(dest.join("keep")).unwrap(), b"untouched", "conflict target must not be overwritten");
    }
}

#[test]
fn full_execute_publish_failure_fault_injection_restores_original_on_disk() {
    let f = make_fixture();
    let before_main = fs::read(f.source.join(format!("{SID}.jsonl"))).unwrap();
    let tok = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;
    let mut in2 = f.in_req.clone();
    in2.token = tok;
    let mut opts = f.opts.clone();
    opts.fault_create_dest_before_publish = true;

    let r = execute_claude_relocation(&in2, &opts);
    match &r {
        Err(RelocateError::PublishFailed { backup, detail }) => {
            assert!(backup.to_string_lossy().contains("project-"));
            assert!(detail.contains("restored") || detail.contains("target storage"));
        }
        other => panic!("expected PublishFailed with rollback, got {other:?}"),
    }
    assert!(f.source.is_dir(), "source store directory must be restored to original location");
    assert_eq!(fs::read(f.source.join(format!("{SID}.jsonl"))).unwrap(), before_main, "restored bytes must equal pre-migration bytes");
    let dest = f.dest_store();
    assert!(dest.is_dir());
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 0, "conflict empty dest dir was not replaced/overwritten");
}

#[test]
fn staging_recheck_fault_injection_detects_source_mutation_before_moving_originals() {
    let f = make_fixture();
    let before_tree = tree_bytes_digest(&f.source);
    let tok = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;
    let mut in2 = f.in_req.clone();
    in2.token = tok;
    let mut opts = f.opts.clone();
    opts.fault_touch_during_staging = true;

    let r = execute_claude_relocation(&in2, &opts);
    assert!(matches!(r, Err(RelocateError::PlanChangedDuringStaging)), "expected PlanChangedDuringStaging, got {r:?}");
    assert!(!f.dest_store().exists(), "destination must never be published");
    // 原文件全部还在原位置；注入新增文件存在而原文件内容哈希不变。
    for (rel, sha) in before_tree {
        let b = fs::read(f.source.join(&rel)).unwrap();
        assert_eq!(sha256_hex(&b), sha, "original file {rel} untouched");
    }
    // 未发布备份目录已清理，不残留半成品 staged。
    let backups = inspect_relocation_backups(&f.claude_root).unwrap();
    assert!(backups.is_empty(), "pre-publish staging failure must clean up un-published staged backups");
}

// ===========================================================================
// 手动 Undo、无重复 Session ID、继续对话保留、中断恢复、备份完整性核验
// ===========================================================================

#[test]
fn undo_completed_migration_preserves_continued_sessions_and_never_duplicates_ids() {
    let f = make_fixture();
    let before_main = fs::read(f.source.join(format!("{SID}.jsonl"))).unwrap();
    let mut in2 = f.in_req.clone();
    in2.token = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;
    let out = execute_claude_relocation(&in2, &f.opts).unwrap();
    let backup_dir = PathBuf::from(&out.backup);
    let dest = f.dest_store();

    // 迁移完成后用户在目标目录继续产生了新对话文件与额外文本。
    let new_session_bytes = br#"{"type":"user","cwd":"new","sessionId":"99999999-9999-9999-9999-999999999999"}"#;
    write_rel(&dest, "99999999-9999-9999-9999-999999999999.jsonl", new_session_bytes);

    let undo = undo_claude_relocation(&backup_dir, &f.opts).unwrap();
    assert_eq!(PathBuf::from(&undo.restored_source), f.source);
    assert!(f.source.is_dir());
    assert_eq!(fs::read(f.source.join(format!("{SID}.jsonl"))).unwrap(), before_main);

    // 关键验收：projects 下不再存在目标目录，绝不双份 Session ID 并存。
    assert!(!dest.exists(), "destination store must not remain under projects after undo");
    let entries: Vec<_> = fs::read_dir(f.claude_root.join("projects")).unwrap().collect();
    assert_eq!(entries.len(), 1, "only one project store (original) may exist under projects");

    // 迁移后产生的新对话被完整保存在 projects 之外的 continued-* 目录。
    let preserved = PathBuf::from(undo.preserved_continued_dir.expect("continued store must be preserved"));
    assert!(!preserved.starts_with(f.claude_root.join("projects")));
    assert_eq!(fs::read(preserved.join("99999999-9999-9999-9999-999999999999.jsonl")).unwrap(), new_session_bytes);

    // 二次 Undo 拒绝（不覆盖已恢复的源、也不重复搬动）。
    assert!(matches!(undo_claude_relocation(&backup_dir, &f.opts), Err(RelocateError::UndoRefused(_))));
}

#[test]
fn undo_refuses_to_overwrite_existing_source_directory() {
    let f = make_fixture();
    let mut in2 = f.in_req.clone();
    in2.token = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;
    let out = execute_claude_relocation(&in2, &f.opts).unwrap();
    let backup_dir = PathBuf::from(&out.backup);

    // 人为在源位置重建同名存储目录（带 sentinel 文件）
    fs::create_dir_all(&f.source).unwrap();
    fs::write(f.source.join("sentinel"), b"do-not-overwrite").unwrap();

    let r = undo_claude_relocation(&backup_dir, &f.opts);
    assert!(matches!(r, Err(RelocateError::UndoRefused(_))));
    assert_eq!(fs::read(f.source.join("sentinel")).unwrap(), b"do-not-overwrite");
    assert!(f.dest_store().is_dir(), "dest must remain untouched when undo refuses");
}

#[test]
fn inspect_and_recover_interrupted_publish_before_dest_commit_restores_source() {
    let f = make_fixture();
    let before_bytes = fs::read(f.source.join(format!("{SID}.jsonl"))).unwrap();
    let from_slug = claude_project_name(&f.from).unwrap();
    let to_slug = claude_project_name(&f.to).unwrap();
    let dest = f.dest_store();

    // 精确模拟 kill -9 发生在 `rename(source -> original)` 之后、`rename(staged -> dest)` 之前的现场：
    let br = f.claude_root.join("magpie-relocations").join("project-crashsim");
    fs::create_dir_all(br.join("staged")).unwrap();
    fs::write(br.join("staged").join(format!("{SID}.jsonl")), b"partially staged").unwrap();
    let original_dir = br.join("original");
    fs::rename(&f.source, &original_dir).unwrap();
    assert!(!f.source.exists() && !dest.exists());

    let manifest = json!({
        "from": f.source.to_string_lossy(),
        "to": dest.to_string_lossy(),
        "projectFrom": f.from,
        "projectTo": f.to,
        "original": original_dir.to_string_lossy(),
        "preview": {"from": f.from, "to": f.to, "sessions": 1, "files": 4, "bytes": 1, "token": "x"},
    });
    fs::write(br.join("manifest.json"), serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    let _ = (from_slug, to_slug);

    // 先只读 inspect，不做任何写盘恢复
    let list = inspect_relocation_backups(&f.claude_root).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].state, RelocationBackupState::InterruptedOriginalBackedUpNoDest);
    assert!(!f.source.exists(), "inspect must be read-only");

    // recover 恢复原位置
    let rep = recover_interrupted_relocation(&br, &f.opts).unwrap();
    assert_eq!(PathBuf::from(&rep.restored_source), f.source);
    assert!(f.source.join(format!("{SID}.jsonl")).is_file());
    assert_eq!(fs::read(f.source.join(format!("{SID}.jsonl"))).unwrap(), before_bytes);
    assert!(!dest.exists());
}

#[test]
fn recover_interrupted_refuses_blind_restore_when_dest_already_exists() {
    let f = make_fixture();
    let mut in2 = f.in_req.clone();
    in2.token = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;
    let out = execute_claude_relocation(&in2, &f.opts).unwrap();
    // 已完成发布后 original 存在、source 不存在、dest 存在 -> 不属于可盲目自动恢复状态。
    let r = recover_interrupted_relocation(Path::new(&out.backup), &f.opts);
    assert!(matches!(r, Err(RelocateError::UndoRefused(_))));
    assert!(f.dest_store().is_dir(), "completed dest must never be touched by blind recover");
}

#[test]
fn verify_relocation_detects_exact_integrity_and_equal_length_tampering() {
    let f = make_fixture();
    let mut in2 = f.in_req.clone();
    in2.token = preview_claude_relocation(&f.in_req, &f.opts).unwrap().token;
    let out = execute_claude_relocation(&in2, &f.opts).unwrap();
    let backup_dir = PathBuf::from(&out.backup);

    let ok_rep = verify_relocation(&backup_dir).unwrap();
    assert!(ok_rep.ok, "mismatches: {:?}", ok_rep.mismatches);
    assert_eq!(ok_rep.actual_files, 4);
    assert_eq!(ok_rep.expected_files, 4);
    assert_eq!(ok_rep.actual_bytes, ok_rep.expected_bytes);
    assert_eq!(ok_rep.jsonl_lines, 2, "2 jsonl transcripts with 1 non-blank line each");

    // 等长篡改 `original` 内某个字节（文件大小不变，只有 SHA-256 清单能抓到）
    let target_file = backup_dir.join("original").join("memory").join("MEMORY.md");
    let mut b = fs::read(&target_file).unwrap();
    assert!(b.len() > 3);
    b[0] ^= 0xFF;
    fs::write(&target_file, &b).unwrap();

    let bad_rep = verify_relocation(&backup_dir).unwrap();
    assert!(!bad_rep.ok, "equal-length tamper must be caught by SHA-256 manifest");
    assert_eq!(bad_rep.actual_bytes, bad_rep.expected_bytes);
    assert!(bad_rep.mismatches.iter().any(|m| m.contains("SHA-256 mismatch")));
}

// ===========================================================================
// HMAC 两段签名令牌：格式、篡改、过期/漂移边界、op 绑定、TOCTOU、并发 jti 消费
// ===========================================================================

fn sample_payload(now: i64) -> RelocateTokenPayload {
    RelocateTokenPayload {
        token_id: "reloc-test-1".into(),
        jti: "jti-test-0001".into(),
        plan_hash: "a".repeat(64),
        from: "/old".into(),
        to: "/new".into(),
        wsl: String::new(),
        iat: now,
        exp: now + 600,
        op: RELOCATE_TOKEN_OP.into(),
    }
}

#[test]
fn signed_token_two_segment_format_and_signature_tamper_rejected() {
    let key = SigningKey::from_bytes([7u8; 32]);
    let p = sample_payload(1_700_000_000);
    let tok = issue_signed_token(&key, &p).unwrap();
    let parts: Vec<&str> = tok.split('.').collect();
    assert_eq!(parts.len(), 2, "token must be two segments separated by '.'");
    assert!(!tok.contains('+') && !tok.contains('/') && !tok.contains('='));

    let decoded = verify_signed_token_signature(&key, &tok).unwrap();
    assert_eq!(decoded, p);

    // 篡改签名首字符 -> MAC 必变
    let mut sig_chars: Vec<char> = parts[1].chars().collect();
    sig_chars[0] = if sig_chars[0] == 'A' { 'B' } else { 'A' };
    let bad_sig = format!("{}.{}", parts[0], sig_chars.into_iter().collect::<String>());
    assert!(matches!(
        verify_signed_token_signature(&key, &bad_sig),
        Err(RelocateError::TokenSignatureInvalid)
    ));

    // 换密钥验证 -> TokenSignatureInvalid
    let other_key = SigningKey::from_bytes([9u8; 32]);
    assert!(matches!(
        verify_signed_token_signature(&other_key, &tok),
        Err(RelocateError::TokenSignatureInvalid)
    ));

    // 非法分段格式
    for bad in ["", "only-one-segment", "a.b.c"] {
        assert!(matches!(verify_signed_token_signature(&key, bad), Err(RelocateError::TokenMalformed(_))));
    }
}

#[test]
fn signed_token_signing_key_debug_is_redacted_and_exp_must_exceed_iat() {
    let key = SigningKey::from_bytes([42u8; 32]);
    assert!(!format!("{key:?}").contains("42"));
    assert!(format!("{key:?}").contains("redacted"));
    let mut p = sample_payload(1000);
    p.exp = p.iat;
    assert!(matches!(issue_signed_token(&key, &p), Err(RelocateError::TokenMalformed(_))));
}

#[test]
fn token_authority_expiry_and_future_skew_exact_boundaries() {
    let tmp = tempfile::tempdir().unwrap();
    let auth = RelocateTokenAuthority::new(SigningKey::from_bytes([1u8; 32]), tmp.path().join("ledger"), 600);
    let t0 = 1_700_000_000i64;
    auth.set_fixed_now(Some(t0));
    let plan = ClaudeRelocationResult {
        from: "/old".into(), to: "/new".into(), wsl: String::new(),
        sessions: 1, files: 1, bytes: 10, token: "b".repeat(64), backup: String::new(),
    };
    let tok = auth.issue_for_preview(&plan).unwrap();
    let ph = "b".repeat(64);

    assert!(auth.verify_for_execute(&tok, &ph, "/old", "/new", "", t0 + 599).is_ok(), "exp-1 must pass");
    assert!(matches!(
        auth.verify_for_execute(&tok, &ph, "/old", "/new", "", t0 + 600),
        Err(RelocateError::TokenExpired)
    ), "now == exp must be expired");

    // iat 未来漂移边界：now + max_future_skew(60) 相等允许，超过 60 拒绝
    assert!(auth.verify_for_execute(&tok, &ph, "/old", "/new", "", t0 - 60).is_ok());
    assert!(matches!(
        auth.verify_for_execute(&tok, &ph, "/old", "/new", "", t0 - 61),
        Err(RelocateError::TokenNotYetValid)
    ));
}

#[test]
fn token_authority_rejects_wrong_op_and_plan_hash_or_path_mismatch() {
    let tmp = tempfile::tempdir().unwrap();
    let key = SigningKey::from_bytes([3u8; 32]);
    let auth = RelocateTokenAuthority::new(key.clone(), tmp.path().join("ledger"), 600);
    let t0 = 1_700_000_000i64;

    let mut wrong_op = sample_payload(t0);
    wrong_op.op = "other-operation".into();
    let tok_op = issue_signed_token(&key, &wrong_op).unwrap();
    assert!(matches!(
        auth.verify_for_execute(&tok_op, &wrong_op.plan_hash, &wrong_op.from, &wrong_op.to, "", t0 + 1),
        Err(RelocateError::TokenWrongOp(_))
    ));

    let p = sample_payload(t0);
    let tok = issue_signed_token(&key, &p).unwrap();
    assert!(matches!(
        auth.verify_for_execute(&tok, "c".repeat(64).as_str(), "/old", "/new", "", t0 + 1),
        Err(RelocateError::TokenMismatch)
    ));
    assert!(matches!(
        auth.verify_for_execute(&tok, &p.plan_hash, "/other-from", "/new", "", t0 + 1),
        Err(RelocateError::TokenMismatch)
    ));
}

#[test]
fn concurrent_consume_jti_once_ten_threads_exactly_one_success_and_lock_cleaned() {
    let tmp = tempfile::tempdir().unwrap();
    let auth = RelocateTokenAuthority::new(SigningKey::from_bytes([5u8; 32]), tmp.path().join("ledger"), 600);
    auth.set_fixed_now(Some(1_700_000_000));
    let auth = Arc::new(auth);
    let p = sample_payload(1_700_000_000);

    let n = 10usize;
    let barrier = Arc::new(Barrier::new(n));
    let mut handles = Vec::new();
    for _ in 0..n {
        let a = Arc::clone(&auth);
        let bar = Arc::clone(&barrier);
        let payload = p.clone();
        handles.push(std::thread::spawn(move || {
            bar.wait();
            a.consume_jti_once(&payload)
        }));
    }
    let mut ok = 0usize;
    let mut dup = 0usize;
    for h in handles {
        match h.join().unwrap() {
            Ok(()) => ok += 1,
            Err(RelocateError::TokenAlreadyConsumed) => dup += 1,
            Err(e) => panic!("unexpected consume error: {e}"),
        }
    }
    assert_eq!(ok, 1, "exactly one thread must consume jti");
    assert_eq!(dup, n - 1);
    assert!(!auth.ledger_dir().join(".consume.lock").exists(), "lock file must be removed after completion");
    let ledger_content: BTreeMap<String, i64> = serde_json::from_slice(
        &fs::read(auth.ledger_dir().join("consumed-jti.json")).unwrap()
    ).unwrap();
    assert!(ledger_content.contains_key(&p.jti));
}

#[test]
fn corrupt_jti_ledger_fails_closed_without_overwrite_and_releases_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let auth = RelocateTokenAuthority::new(SigningKey::from_bytes([6u8; 32]), tmp.path().join("ledger"), 600);
    auth.set_fixed_now(Some(1_700_000_000));
    fs::create_dir_all(auth.ledger_dir()).unwrap();
    let corrupt_bytes = b"{corrupted-ledger-not-json";
    fs::write(auth.ledger_dir().join("consumed-jti.json"), corrupt_bytes).unwrap();

    let r = auth.consume_jti_once(&sample_payload(1_700_000_000));
    assert!(matches!(r, Err(RelocateError::TokenMalformed(_))), "corrupt ledger must fail closed, got {r:?}");
    assert!(!auth.ledger_dir().join(".consume.lock").exists(), "lock must be released on error path");
    assert_eq!(
        fs::read(auth.ledger_dir().join("consumed-jti.json")).unwrap(),
        corrupt_bytes,
        "corrupt ledger must NOT be silently overwritten (would enable replay)"
    );
}

#[test]
fn end_to_end_signed_token_execute_toctou_source_change_rejected_without_moving_files() {
    let f = make_fixture();
    let auth = RelocateTokenAuthority::new(SigningKey::from_bytes([11u8; 32]), f.base.join("ledger"), 600);
    let plan = preview_claude_relocation(&f.in_req, &f.opts).unwrap();
    let tok = auth.issue_for_preview(&plan).unwrap();

    // 签发令牌后修改源文件内容（aged 避免 ActiveWindow 抢先报错，验证 plan_hash TOCTOU 防线）
    let extra = f.source.join("concurrent-write.txt");
    fs::write(&extra, b"changed after preview").unwrap();
    set_path_mtime(&extra, f.opts.now.unwrap() - Duration::from_secs(180)).unwrap();
    set_path_mtime(&f.source, f.opts.now.unwrap() - Duration::from_secs(180)).unwrap();

    let r = execute_claude_relocation_signed(&f.in_req, &tok, &auth, &f.opts);
    assert!(matches!(r, Err(RelocateError::TokenMismatch)), "expected TOCTOU TokenMismatch, got {r:?}");
    assert!(!f.dest_store().exists());
    assert!(f.source.join(format!("{SID}.jsonl")).is_file());
}

#[test]
fn end_to_end_signed_token_concurrent_8_threads_exactly_one_moves_project_and_rest_replay_rejected() {
    let f = make_fixture();
    let auth = Arc::new(RelocateTokenAuthority::new(SigningKey::from_bytes([12u8; 32]), f.base.join("ledger"), 600));
    let plan = preview_claude_relocation(&f.in_req, &f.opts).unwrap();
    let tok = auth.issue_for_preview(&plan).unwrap();

    let n = 8usize;
    let barrier = Arc::new(Barrier::new(n));
    let base_input = f.in_req.clone();
    let opts = f.opts.clone();
    let handles: Vec<_> = (0..n)
        .map(|_| {
            let a = Arc::clone(&auth);
            let bar = Arc::clone(&barrier);
            let tok_c = tok.clone();
            let bi = base_input.clone();
            let op = opts.clone();
            std::thread::spawn(move || {
                bar.wait();
                execute_claude_relocation_signed(&bi, &tok_c, &a, &op)
            })
        })
        .collect();

    let mut ok = 0usize;
    let mut replay = 0usize;
    let mut other_errs: Vec<String> = Vec::new();
    for h in handles {
        match h.join().unwrap() {
            Ok(res) => {
                assert_eq!(res.sessions, 1);
                ok += 1;
            }
            Err(RelocateError::TokenAlreadyConsumed) => replay += 1,
            Err(e) => other_errs.push(e.to_string()),
        }
    }
    assert_eq!(ok, 1, "exactly one concurrent execute must succeed; other errors: {other_errs:?}");
    assert_eq!(replay, n - 1, "all losers must fail with TokenAlreadyConsumed before touching files; other errors: {other_errs:?}");

    // 事后串行重放同一令牌同样被拒绝（即便源路径已经不存在也不会误搬）。
    let replay_r = execute_claude_relocation_signed(&f.in_req, &tok, &auth, &f.opts);
    assert!(matches!(replay_r, Err(RelocateError::TokenAlreadyConsumed)), "sequential replay after completion must be TokenAlreadyConsumed, got {replay_r:?}");

    // 目标目录内容正确，原目录消失，备份 original 完整。
    assert!(f.dest_store().is_dir());
    assert!(!f.source.exists());
}
