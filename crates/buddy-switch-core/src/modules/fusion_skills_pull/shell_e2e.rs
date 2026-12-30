//! 上游 `pull.sh` 真 shell 端到端测试（`#[cfg(unix)]`，仅在 Linux/macOS 真实执行）。
//!
//! 在测试进程内起本地临时 HTTP server，用真实 `/bin/sh` 跑渲染后的上游脚本，验证：
//! 无 key 零写入、含引号/反斜杠的 key 经 stdin 配置原样到达、401/500 零改动、
//! 缺清单零改动、三步真机流（拉 A/B → 手放 C、改 A → 远端只剩 D：删 B、留 C、留 A、拉 D）。
//!
//! Windows 正式 core 编译时本模块整体跳过；`sh`/`curl`/`tar`/`cksum` 探测失败也明确跳过。

#![cfg(unix)]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use super::archive::{build_archive, SkillInput};
use super::template::render_pull_script;

// ---------------------------------------------------------------------------
// 临时目录 RAII
// ---------------------------------------------------------------------------

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let p = std::env::temp_dir().join(format!("w6-c-{tag}-{pid}-{nanos}"));
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn which(cmd: &str) -> Option<PathBuf> {
    let path = std::env::var("PATH").ok()?;
    for dir in path.split(':') {
        let p = PathBuf::from(dir).join(cmd);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn tools_available() -> bool {
    ["sh", "curl", "tar", "cksum"]
        .iter()
        .all(|c| which(c).is_some())
}

fn write_file(p: &Path, content: &str) {
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, content).unwrap();
}

fn read_file(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// 本地 HTTP server
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct SrvState {
    auth: Vec<String>,
    status: u16,
    archive: Option<Vec<u8>>,
    left: String,
    bare: bool,
}

impl Default for SrvState {
    fn default() -> Self {
        SrvState {
            auth: Vec::new(),
            status: 200,
            archive: None,
            left: String::new(),
            bare: false,
        }
    }
}

fn make_archive(skills: &[(&str, &[(&str, &str)])]) -> (Vec<u8>, String) {
    let inputs: Vec<SkillInput> = skills
        .iter()
        .map(|(name, files)| SkillInput {
            name: (*name).to_string(),
            files: files
                .iter()
                .map(|(f, v)| ((*f).to_string(), v.as_bytes().to_vec()))
                .collect(),
            exec: vec![],
            missing: false,
        })
        .collect();
    let built = build_archive(&inputs, None).unwrap();
    (built.archive_bytes, built.left_out.join(","))
}

fn start_server() -> (String, Arc<Mutex<SrvState>>, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let state = Arc::new(Mutex::new(SrvState::default()));
    let st = state.clone();
    let handle = std::thread::spawn(move || {
        for conn in listener.incoming() {
            let mut stream = match conn {
                Ok(s) => s,
                Err(_) => continue,
            };
            let st = st.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 16_384];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let mut auth = String::new();
                let mut path = String::new();
                for line in head.lines() {
                    let line = line.trim_end_matches('\r');
                    if let Some(rest) = line.strip_prefix("GET ") {
                        path = rest.split_whitespace().next().unwrap_or("").to_string();
                    } else if let Some(rest) = line.strip_prefix("Authorization: ") {
                        auth = rest.to_string();
                    }
                }
                let mut s = st.lock().unwrap();
                s.auth.push(auth);

                let mut respond = |status: u16, body: &[u8], extra: &str| {
                    let reason = match status {
                        200 => "OK",
                        401 => "Unauthorized",
                        403 => "Forbidden",
                        404 => "Not Found",
                        500 => "Internal Server Error",
                        503 => "Service Unavailable",
                        _ => "Error",
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/gzip\r\nConnection: close\r\nContent-Length: {}\r\n{extra}\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(body);
                };

                if path != super::archive::SKILLS_ARCHIVE_PATH {
                    respond(404, b"no", "");
                    return;
                }
                if s.status != 200 {
                    respond(s.status, b"no", "");
                    return;
                }
                if s.bare {
                    // 空 gzip 包：tar 内没有 .magpie-skills
                    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default())
                        .finish()
                        .unwrap();
                    respond(200, &gz, "");
                    return;
                }
                let left = s.left.clone();
                let body = s.archive.clone().unwrap_or_default();
                let extra = if left.is_empty() {
                    String::new()
                } else {
                    format!("X-Magpie-Skills-Left: {left}\r\n")
                };
                respond(200, &body, &extra);
            });
        }
    });
    (base, state, handle)
}

fn run_script(
    script: &str,
    home: &Path,
    key: Option<&str>,
    extra_env: &[(&str, &str)],
    tmpdir: &Path,
) -> (bool, String) {
    let mut cmd = Command::new("sh");
    cmd.arg("-s");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    cmd.env("PATH", std::env::var("PATH").unwrap_or_default());
    cmd.env("HOME", home);
    cmd.env("TMPDIR", tmpdir);
    if let Some(k) = key {
        cmd.env("MAGPIE_KEY", k);
    } else {
        cmd.env_remove("MAGPIE_KEY");
    }
    for (k, v) in extra_env {
        cmd.env(*k, *v);
    }
    let mut child = cmd.spawn().unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(script.as_bytes()).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout)
        .into_owned()
        + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_script_syntax_checks() {
        if !tools_available() {
            eprintln!("skip: sh/curl/tar/cksum 不全");
            return;
        }
        let script = render_pull_script("http://127.0.0.1:8080").unwrap();
        let out = Command::new("sh")
            .arg("-n")
            .arg("-c")
            .arg(&script)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "sh -n 失败: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn no_key_writes_nothing() {
        if !tools_available() {
            eprintln!("skip: tools 不全");
            return;
        }
        let (base, state, _handle) = start_server();
        let (archive, _left) = make_archive(&[("A", &[("SKILL.md", "a1\n")])]);
        {
            let mut s = state.lock().unwrap();
            s.archive = Some(archive);
        }
        let home = TempDir::new("nokey");
        let tmp = TempDir::new("nokey-tmp");
        let dir = home.0.join("skills");
        let script = render_pull_script(&base).unwrap();

        let (ok, out) = run_script(&script, &home.0, None, &[("MAGPIE_SKILLS_DIRS", dir.to_str().unwrap())], &tmp.0);
        assert!(!ok, "无 key 必须非零退出: {out}");
        assert!(out.contains("set MAGPIE_KEY"));
        assert!(!dir.exists() || std::fs::read_dir(&dir).unwrap().next().is_none());
    }

    #[test]
    fn special_char_key_arrives_exactly_via_stdin() {
        if !tools_available() {
            eprintln!("skip: tools 不全");
            return;
        }
        let (base, state, _handle) = start_server();
        let (archive, _) = make_archive(&[("A", &[("SKILL.md", "a1\n")])]);
        {
            let mut s = state.lock().unwrap();
            s.archive = Some(archive);
        }
        let key = "key\"with\\slash";
        let home = TempDir::new("key");
        let tmp = TempDir::new("key-tmp");
        let dir = home.0.join("skills");
        let script = render_pull_script(&base).unwrap();

        let (ok, out) = run_script(&script, &home.0, Some(key), &[("MAGPIE_SKILLS_DIRS", dir.to_str().unwrap())], &tmp.0);
        assert!(ok, "脚本失败: {out}");
        let s = state.lock().unwrap();
        assert_eq!(s.auth.first().map(String::as_str), Some("Bearer key\"with\\slash"));
        // key 不出现在 stdout/stderr
        assert!(!out.contains(key));
    }

    #[test]
    fn http_errors_change_nothing() {
        if !tools_available() {
            eprintln!("skip: tools 不全");
            return;
        }
        let (base, state, _handle) = start_server();
        let (archive, _) = make_archive(&[("A", &[("SKILL.md", "a1\n")])]);
        let home = TempDir::new("err");
        let tmp = TempDir::new("err-tmp");
        let dir = home.0.join("skills");
        let script = render_pull_script(&base).unwrap();

        for status in [401u16, 500] {
            {
                let mut s = state.lock().unwrap();
                s.status = status;
                s.archive = Some(archive.clone());
            }
            let (ok, out) = run_script(&script, &home.0, Some("sk-test"), &[("MAGPIE_SKILLS_DIRS", dir.to_str().unwrap())], &tmp.0);
            assert!(!ok, "状态 {status} 必须非零退出: {out}");
            assert!(out.contains("nothing was changed"));
            assert!(!dir.exists() || std::fs::read_dir(&dir).unwrap().next().is_none());
        }
    }

    #[test]
    fn bare_archive_without_list_changes_nothing() {
        if !tools_available() {
            eprintln!("skip: tools 不全");
            return;
        }
        let (base, state, _handle) = start_server();
        {
            let mut s = state.lock().unwrap();
            s.bare = true;
        }
        let home = TempDir::new("bare");
        let tmp = TempDir::new("bare-tmp");
        let dir = home.0.join("skills");
        let script = render_pull_script(&base).unwrap();

        let (ok, out) = run_script(&script, &home.0, Some("sk-test"), &[("MAGPIE_SKILLS_DIRS", dir.to_str().unwrap())], &tmp.0);
        assert!(!ok, "缺清单必须非零退出: {out}");
        assert!(out.contains("sent no list"));
        assert!(!dir.exists() || std::fs::read_dir(&dir).unwrap().next().is_none());
    }

    #[test]
    fn three_step_real_flow() {
        if !tools_available() {
            eprintln!("skip: tools 不全");
            return;
        }
        let (base, state, _handle) = start_server();
        let home = TempDir::new("flow");
        let tmp = TempDir::new("flow-tmp");
        let dir = home.0.join("skills");
        let script = render_pull_script(&base).unwrap();
        let env = [("MAGPIE_SKILLS_DIRS", dir.to_str().unwrap())];

        // 第一步：远端 A、B
        let (ab, _) = make_archive(&[
            ("A", &[("SKILL.md", "a1\n")]),
            ("B", &[("SKILL.md", "b1\n")]),
        ]);
        {
            let mut s = state.lock().unwrap();
            s.archive = Some(ab);
        }
        let (ok, out) = run_script(&script, &home.0, Some("sk-test"), &env, &tmp.0);
        assert!(ok, "第一步失败: {out}");
        assert!(dir.join("A/SKILL.md").exists());
        assert!(dir.join("B/SKILL.md").exists());
        assert!(read_file(&dir.join("A/.magpie-pulled")).contains(&format!("from={base}")));

        // 手放 C；本地改 A
        write_file(&dir.join("C/SKILL.md"), "mine\n");
        write_file(&dir.join("A/SKILL.md"), "local edit\n");

        // 第二步：远端只剩 D（B、A 消失；A 本地改过）
        let (d, _) = make_archive(&[("D", &[("SKILL.md", "d1\n")])]);
        {
            let mut s = state.lock().unwrap();
            s.archive = Some(d);
        }
        let (ok2, out2) = run_script(&script, &home.0, Some("sk-test"), &env, &tmp.0);
        assert!(ok2, "第二步失败: {out2}");

        // B 被删
        assert!(!dir.join("B").exists(), "B 应被删除: {out2}");
        // C 完好
        assert_eq!(read_file(&dir.join("C/SKILL.md")), "mine\n");
        // A 因本地改过保留
        assert_eq!(read_file(&dir.join("A/SKILL.md")), "local edit\n");
        // D 拉取成功
        assert!(dir.join("D/SKILL.md").exists());
        assert!(out2.contains("gone from magpie's Library"));
        assert!(out2.contains("changed here"));
    }

    #[test]
    fn oversize_listed_skill_kept_by_real_script() {
        if !tools_available() {
            eprintln!("skip: tools 不全");
            return;
        }
        let (base, state, _handle) = start_server();
        let home = TempDir::new("big");
        let tmp = TempDir::new("big-tmp");
        let dir = home.0.join("skills");
        let script = render_pull_script(&base).unwrap();
        let env = [("MAGPIE_SKILLS_DIRS", dir.to_str().unwrap())];

        // 先正常拉 A
        let (a, _) = make_archive(&[("A", &[("SKILL.md", "a1\n")])]);
        {
            let mut s = state.lock().unwrap();
            s.archive = Some(a);
        }
        let (ok, out) = run_script(&script, &home.0, Some("sk-test"), &env, &tmp.0);
        assert!(ok, "首拉失败: {out}");

        // 第二次：A 体积超小预算未进 tar，但仍在 .magpie-skills 清单（对齐上游超限剔除）
        let mut big_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        big_files.insert("SKILL.md".to_string(), vec![b'x'; 5_000]);
        let inputs = vec![SkillInput {
            name: "A".to_string(),
            files: big_files,
            exec: vec![],
            missing: false,
        }];
        let built = build_archive(&inputs, Some(1_000)).unwrap();
        assert_eq!(built.left_out, vec!["A".to_string()]);
        {
            let mut s = state.lock().unwrap();
            s.archive = Some(built.archive_bytes);
            s.left = built.left_out.join(",");
        }
        let (ok2, out2) = run_script(&script, &home.0, Some("sk-test"), &env, &tmp.0);
        assert!(ok2, "第二次失败: {out2}");
        assert!(dir.join("A/SKILL.md").exists(), "清单内技能不应被误删: {out2}");
        assert!(out2.contains("too big to pull: A"));
    }
}
