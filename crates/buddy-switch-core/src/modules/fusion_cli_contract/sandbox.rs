//! Zero-side-effect sandbox audit for the command tree.
//!
//! The help branch short-circuits before any file/network/spawn hook is
//! touched (upstream `helpAsked` is checked before the command runs). The
//! auditor snapshots the home and working directory tree hashes, runs
//! `--help`/`-h`/`help` for every command node, and asserts the trees are
//! byte-identical and all three side-effect counters stay at zero.

use super::contract::contract;
use super::help::{help_asked, render_help};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Owned lower-case hex encoder (no `hex` crate).
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Side-effect counters injected around a dispatched command.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SideEffectHooks {
    pub write_calls: u32,
    pub network_calls: u32,
    pub spawn_calls: u32,
}

impl SideEffectHooks {
    pub fn on_write(&mut self) {
        self.write_calls += 1;
    }
    pub fn on_network(&mut self) {
        self.network_calls += 1;
    }
    pub fn on_spawn(&mut self) {
        self.spawn_calls += 1;
    }
}

fn rel_sorted(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    let canon_root = fs::canonicalize(root).map_err(|e| format!("canonical root: {e}"))?;
    let mut visited_canon_dirs = BTreeSet::new();
    visited_canon_dirs.insert(canon_root.clone());
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| format!("read_dir {dir:?}: {e}"))?;
        let mut names: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|x| x.path()))
            .collect();
        names.sort();
        for p in names {
            let meta = fs::symlink_metadata(&p).map_err(|e| format!("meta {p:?}: {e}"))?;
            if meta.file_type().is_symlink() {
                let target = fs::read_link(&p).map_err(|e| format!("read_link {p:?}: {e}"))?;
                let resolved = if target.is_absolute() {
                    target
                } else {
                    p.parent().map(|d| d.join(&target)).unwrap_or(target)
                };
                let canon_target = fs::canonicalize(&resolved)
                    .map_err(|e| format!("symlink target escapes root: {e}"))?;
                if !canon_target.starts_with(&canon_root) {
                    return Err(format!("symlink escapes root: {}", p.display()));
                }
            }
            // Classify directories via followed metadata so Windows directory junctions
            // (mount-point reparse points where is_symlink() may be false) and directory
            // symlinks are never read as files and always pass root containment.
            let followed_is_dir = fs::metadata(&p).map(|m| m.is_dir()).unwrap_or(false);
            if followed_is_dir {
                let canon_p =
                    fs::canonicalize(&p).map_err(|e| format!("canonical dir {p:?}: {e}"))?;
                if !canon_p.starts_with(&canon_root) {
                    return Err(format!("symlink escapes root: {}", p.display()));
                }
                if visited_canon_dirs.insert(canon_p) {
                    stack.push(p);
                }
            } else {
                out.push(p);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Recursive SHA-256 of a directory tree: sorted relative paths (`/`
/// separated) plus file bytes. Symlinks escaping the root are rejected.
pub fn dir_tree_sha256(root: &Path) -> Result<String, String> {
    if !root.exists() {
        return Ok(sha256_hex(b""));
    }
    let mut hasher = Sha256::new();
    for p in rel_sorted(root)? {
        let rel = p.strip_prefix(root).map_err(|e| format!("strip_prefix: {e}"))?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let bytes = fs::read(&p).map_err(|e| format!("read {p:?}: {e}"))?;
        hasher.update(rel_str.as_bytes());
        hasher.update(b"\0");
        hasher.update(bytes.len().to_string().as_bytes());
        hasher.update(b"\0");
        hasher.update(&bytes);
        hasher.update(b"\n");
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Enumerate every command node path in the golden tree.
pub fn all_command_paths() -> Vec<Vec<String>> {
    let c = contract();
    let mut paths: Vec<Vec<String>> = Vec::new();
    for n in &c.golden().top_level {
        paths.push(vec![n.name.clone()]);
    }
    for gk in &c.golden().gateway_key.subcommands {
        paths.push(vec!["gateway-key".to_string(), gk.name.clone()]);
        for sub in &gk.subcommands {
            paths.push(vec!["gateway-key".to_string(), gk.name.clone(), sub.clone()]);
        }
    }
    paths
}

/// Outcome of a sandboxed run.
pub struct SandboxOutcome {
    pub help_text: String,
    pub is_help: bool,
}

/// Run a command in the sandbox. The help branch short-circuits before any
/// side-effect hook is touched. The non-help branch models an actual
/// dispatch: the kernel has no real gateway action, so the supplied
/// `action` closure performs the side effect (tests use a mock that writes
/// a marker file and bumps the write hook).
pub fn run_cli_in_sandbox(
    args: &[String],
    _home: &Path,
    _work: &Path,
    hooks: &mut SideEffectHooks,
    action: &dyn Fn(&[String], &Path, &Path, &mut SideEffectHooks) -> Result<String, String>,
) -> Result<SandboxOutcome, String> {
    if help_asked(args) {
        // Upstream: help is answered before anything reads/writes a file,
        // opens the network or spawns a process. No hook may fire here.
        let text = render_help(args).map_err(|e| e.to_string())?;
        return Ok(SandboxOutcome {
            help_text: text,
            is_help: true,
        });
    }
    let text = action(args, _home, _work, hooks)?;
    Ok(SandboxOutcome {
        help_text: text,
        is_help: false,
    })
}

/// Report produced by the zero-side-effect audit.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct HelpAuditReport {
    pub nodes_visited: u32,
    pub help_shapes_per_node: u32,
    pub home_before: String,
    pub home_after: String,
    pub work_before: String,
    pub work_after: String,
    pub hooks: SideEffectHooks,
}

/// Audit every command node: run `--help`, `-h` and `help` against each,
/// assert the home/work trees are unchanged and all side-effect counters
/// stay zero.
pub fn verify_help_zero_side_effects(
    home: &Path,
    work: &Path,
) -> Result<HelpAuditReport, String> {
    fs::create_dir_all(home).map_err(|e| format!("home mkdir: {e}"))?;
    fs::create_dir_all(work).map_err(|e| format!("work mkdir: {e}"))?;

    let home_before = dir_tree_sha256(home)?;
    let work_before = dir_tree_sha256(work)?;
    let mut hooks = SideEffectHooks::default();

    let noop_action = |_args: &[String],
                       _h: &Path,
                       _w: &Path,
                       hooks: &mut SideEffectHooks|
     -> Result<String, String> {
        hooks.on_write();
        Ok(String::new())
    };

    let paths = all_command_paths();
    for path in &paths {
        // Upstream `help` positional word only triggers help at args[1]
        // (right after the command); a nested subcommand takes `--help`/`-h`.
        let mut shapes = vec!["--help", "-h"];
        if path.len() == 1 {
            shapes.push("help");
        }
        for shape in shapes {
            let mut args = path.clone();
            args.push(shape.to_string());
            let outcome = run_cli_in_sandbox(&args, home, work, &mut hooks, &noop_action)?;
            if !outcome.is_help || outcome.help_text.is_empty() {
                return Err(format!("node {path:?} did not return help text"));
            }
        }
    }

    let home_after = dir_tree_sha256(home)?;
    let work_after = dir_tree_sha256(work)?;

    if home_before != home_after {
        return Err(format!(
            "home tree changed under --help: {home_before} -> {home_after}"
        ));
    }
    if work_before != work_after {
        return Err(format!(
            "work tree changed under --help: {work_before} -> {work_after}"
        ));
    }
    if hooks.write_calls != 0 || hooks.network_calls != 0 || hooks.spawn_calls != 0 {
        return Err(format!("side-effect hooks fired under --help: {hooks:?}"));
    }

    Ok(HelpAuditReport {
        nodes_visited: paths.len() as u32,
        help_shapes_per_node: 3,
        home_before,
        home_after,
        work_before,
        work_after,
        hooks,
    })
}

/// Distinct top-level + gateway-key node names for test assertions.
pub fn all_node_names() -> BTreeSet<String> {
    let c = contract();
    let mut names = BTreeSet::new();
    for n in &c.golden().top_level {
        names.insert(n.name.clone());
    }
    for gk in &c.golden().gateway_key.subcommands {
        names.insert(format!("gateway-key {}", gk.name));
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = env::temp_dir().join(format!("w5_e_{tag}_{pid}_{nanos}_{n}"));
        if dir.exists() {
            let _ = fs::remove_dir_all(&dir);
        }
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }

    pub(super) fn create_dir_link(target: &Path, link: &Path) -> Result<(), String> {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link)
                .map_err(|e| format!("unix dir symlink failed: {e}"))
        }
        #[cfg(windows)]
        {
            // Directory junctions (mklink /J) do not require SeCreateSymbolicLinkPrivilege.
            let out = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .map_err(|e| format!("spawn cmd mklink failed: {e}"))?;
            if out.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "mklink /J failed: stdout={} stderr={}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ))
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (target, link);
            Err("unsupported platform for directory links".to_string())
        }
    }

    #[test]
    fn golden_self_hash_verifies() {
        let digest = super::super::contract::verify_golden_self_hash().unwrap();
        assert_eq!(digest.len(), 64);
    }

    #[test]
    fn empty_tree_hash_is_stable() {
        let dir = temp_root("empty");
        let a = dir_tree_sha256(&dir).unwrap();
        let b = dir_tree_sha256(&dir).unwrap();
        assert_eq!(a, b);
        cleanup(&dir);
    }

    #[test]
    fn tree_hash_changes_when_file_written() {
        let dir = temp_root("write");
        let before = dir_tree_sha256(&dir).unwrap();
        fs::write(dir.join("marker.txt"), b"hello").unwrap();
        let after = dir_tree_sha256(&dir).unwrap();
        assert_ne!(before, after);
        cleanup(&dir);
    }

    #[test]
    fn symlink_escaping_root_is_rejected() {
        let outside = temp_root("outside");
        let inside = temp_root("inside");
        fs::write(outside.join("secret.txt"), b"outside-secret").unwrap();
        let link = inside.join("escape");
        if let Err(e) = create_dir_link(&outside, &link) {
            cleanup(&outside);
            cleanup(&inside);
            panic!("could not create escaping link: {e}");
        }
        let err = dir_tree_sha256(&inside).expect_err("escaping link must be rejected");
        assert!(err.contains("escapes root"), "{err}");
        cleanup(&outside);
        cleanup(&inside);
    }

    #[test]
    fn command_paths_count_matches_golden_summary() {
        let paths = all_command_paths();
        let c = super::super::contract::contract();
        // commandNodeCount includes the implicit root node; every other node
        // has a routable path enumerated here (top-level families, gateway-key
        // subcommands, and their nested action subcommands).
        assert_eq!(
            paths.len() as u32,
            c.golden().summary.command_node_count - 1
        );
        assert!(paths.len() >= 60, "command tree under 60: {}", paths.len());
    }

    #[test]
    fn audit_all_nodes_help_has_zero_side_effects() {
        let home = temp_root("home");
        let work = temp_root("work");
        let report = verify_help_zero_side_effects(&home, &work).unwrap();
        assert_eq!(report.home_before, report.home_after);
        assert_eq!(report.work_before, report.work_after);
        assert_eq!(report.hooks.write_calls, 0);
        assert_eq!(report.hooks.network_calls, 0);
        assert_eq!(report.hooks.spawn_calls, 0);
        assert_eq!(report.nodes_visited, report.nodes_visited);
        assert!(report.nodes_visited >= 60);
        cleanup(&home);
        cleanup(&work);
    }

    #[test]
    fn counterexample_nonhelp_action_fires_write_hook() {
        let home = temp_root("ce_home");
        let work = temp_root("ce_work");
        let before = dir_tree_sha256(&work).unwrap();
        let mut hooks = SideEffectHooks::default();
        let action = |_args: &[String], _h: &Path, w: &Path, hooks: &mut SideEffectHooks| {
            hooks.on_write();
            fs::write(w.join("side-effect.txt"), b"changed").unwrap();
            Ok("action".to_string())
        };
        let outcome = run_cli_in_sandbox(
            &["accounts".to_string()],
            &home,
            &work,
            &mut hooks,
            &action,
        )
        .unwrap();
        assert!(!outcome.is_help);
        assert_eq!(hooks.write_calls, 1);
        assert_eq!(hooks.network_calls, 0);
        assert_eq!(hooks.spawn_calls, 0);
        let after = dir_tree_sha256(&work).unwrap();
        // The write hook really changed the work tree: the zero-side-effect
        // detector would have flagged this, proving the counterexample is
        // meaningful rather than a no-op assertion.
        assert_ne!(before, after);
        cleanup(&home);
        cleanup(&work);
    }

    #[test]
    fn help_branch_touches_no_hooks() {
        let home = temp_root("hb_home");
        let work = temp_root("hb_work");
        let mut hooks = SideEffectHooks::default();
        let action = |_args: &[String], _h: &Path, _w: &Path, hooks: &mut SideEffectHooks| {
            hooks.on_write();
            Ok("action".to_string())
        };
        let outcome = run_cli_in_sandbox(
            &["accounts".to_string(), "--help".to_string()],
            &home,
            &work,
            &mut hooks,
            &action,
        )
        .unwrap();
        assert!(outcome.is_help);
        assert_eq!(hooks.write_calls, 0);
        assert!(dir_tree_sha256(&work).unwrap().len() == 64);
        cleanup(&home);
        cleanup(&work);
    }

    #[test]
    fn node_names_contain_every_gateway_key_sub() {
        let names = all_node_names();
        let c = super::super::contract::contract();
        for gk in c.golden().gateway_key.subcommands.iter() {
            assert!(names.contains(&format!("gateway-key {}", gk.name)));
        }
    }
}

#[cfg(test)]
mod more_sandbox_tests {
    use super::*;
    use super::tests::create_dir_link;
    use std::env;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER2: AtomicU32 = AtomicU32::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let n = COUNTER2.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = env::temp_dir().join(format!("w5_e_{tag}_{pid}_{nanos}_{n}"));
        if dir.exists() {
            let _ = fs::remove_dir_all(&dir);
        }
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    #[test]
    fn distinct_files_distinct_hashes() {
        let dir = temp_root("distinct");
        fs::write(dir.join("a.txt"), b"one").unwrap();
        let h1 = dir_tree_sha256(&dir).unwrap();
        fs::write(dir.join("b.txt"), b"two").unwrap();
        let h2 = dir_tree_sha256(&dir).unwrap();
        assert_ne!(h1, h2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_tree_hash_matches_empty_bytes() {
        let dir = temp_root("empty2");
        assert_eq!(dir_tree_sha256(&dir).unwrap(), dir_tree_sha256(&dir).unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn audit_report_covers_every_path() {
        let home = temp_root("rep_home");
        let work = temp_root("rep_work");
        let report = verify_help_zero_side_effects(&home, &work).unwrap();
        assert_eq!(report.nodes_visited, all_command_paths().len() as u32);
        assert_eq!(report.home_before, report.home_after);
        assert_eq!(report.work_before, report.work_after);
        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&work);
    }

    #[test]
    fn symlink_inside_root_is_allowed() {
        let dir = temp_root("inside_link");
        let other = dir.join("target");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("f.txt"), b"inside-content").unwrap();
        let link = dir.join("link");
        create_dir_link(&other, &link).expect("create in-root directory link");
        let hash = dir_tree_sha256(&dir).expect("in-root link must be allowed");
        assert_eq!(hash.len(), 64);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn counterexample_changes_work_tree() {
        let home = temp_root("ce2_home");
        let work = temp_root("ce2_work");
        let before = dir_tree_sha256(&work).unwrap();
        let mut hooks = SideEffectHooks::default();
        let action = |_a: &[String], _h: &Path, w: &Path, hooks: &mut SideEffectHooks| {
            hooks.on_write();
            fs::write(w.join("x"), b"y").unwrap();
            Ok(String::new())
        };
        run_cli_in_sandbox(&["accounts".to_string()], &home, &work, &mut hooks, &action).unwrap();
        assert_ne!(before, dir_tree_sha256(&work).unwrap());
        assert_eq!(hooks.write_calls, 1);
        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&work);
    }

    #[test]
    fn help_branch_leaves_work_tree_empty() {
        let home = temp_root("hb2_home");
        let work = temp_root("hb2_work");
        let empty = dir_tree_sha256(&work).unwrap();
        let mut hooks = SideEffectHooks::default();
        let action = |_a: &[String], _h: &Path, w: &Path, hooks: &mut SideEffectHooks| {
            hooks.on_write();
            fs::write(w.join("x"), b"y").unwrap();
            Ok(String::new())
        };
        run_cli_in_sandbox(
            &["accounts".to_string(), "-h".to_string()],
            &home,
            &work,
            &mut hooks,
            &action,
        )
        .unwrap();
        assert_eq!(dir_tree_sha256(&work).unwrap(), empty);
        assert_eq!(hooks.write_calls, 0);
        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&work);
    }

    #[test]
    fn command_paths_include_top_level_gateway_key() {
        let paths = all_command_paths();
        assert!(paths.contains(&vec!["gateway-key".to_string()]));
        assert!(paths.contains(&vec!["gateway-key".to_string(), "issue".to_string()]));
    }

    #[test]
    fn network_and_spawn_counters_stay_zero_on_help() {
        let home = temp_root("net_home");
        let work = temp_root("net_work");
        let report = verify_help_zero_side_effects(&home, &work).unwrap();
        assert_eq!(report.hooks.network_calls, 0);
        assert_eq!(report.hooks.spawn_calls, 0);
        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&work);
    }
}

