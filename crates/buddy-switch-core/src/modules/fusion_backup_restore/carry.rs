//! 跨 OS MCP command/args/env/路径变量转换纯函数（移植自上游
//! `internal/library/cmdvars.go`、`envref.go`、`mcp_os.go`、`mcp_here.go`、
//! `mcp_local.go`、`carry_parts.go`）。
//!
//! 本模块不触碰真实文件系统：`homeHere` 按规则替换其它机器的 home 前缀，
//! 上游 `os.Stat` 存在性检查在纯逻辑层跳过（见 HANDOFF 边界说明）。
//! 不使用正则 crate：变量与路径判定按上游规则手写扫描。

use super::bundle::{Server, Start};
use std::collections::{BTreeMap, HashMap};

// ---------------------------------------------------------------------------
// 引用语法（上游 refSyntax）
// ---------------------------------------------------------------------------

/// 一个 agent 读取命令/参数里环境变量引用的写法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefSyntax {
    /// 不读引用（refNone）：值原样保留。
    None,
    /// `$NAME` / `${NAME}`（refDollar）：库写法原样。
    Dollar,
    /// `{env:NAME}`（refOpenCode）。
    OpenCode,
    /// `${env:NAME}`（refCursor）。
    Cursor,
}

/// `toAgent`：把 `${NAME}` 形式的引用换成 agent 的写法。
pub fn to_agent(syntax: RefSyntax, v: &str) -> String {
    match syntax {
        RefSyntax::OpenCode => brace_refs(v, "{env:$1}"),
        RefSyntax::Cursor => brace_refs(v, "${env:$1}"),
        RefSyntax::None | RefSyntax::Dollar => v.to_string(),
    }
}

fn brace_refs(v: &str, template: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut i = 0;
    let bytes = v.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            if let Some((name, n)) = read_name(&v[i + 2..]) {
                let after = i + 2 + n;
                if after < v.len() && bytes[after] == b'}' {
                    out.push_str(&template.replace("$1", name));
                    i = after + 1;
                    continue;
                }
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// 命令变量（cmdVar / homeVar / tildeRest / homeOf / expandCmd / hasCmdVars）
// ---------------------------------------------------------------------------

fn is_name_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_name_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn read_name(s: &str) -> Option<(&str, usize)> {
    let b = s.as_bytes();
    if b.is_empty() || !is_name_start(b[0]) {
        return None;
    }
    let mut n = 1;
    while n < b.len() && is_name_char(b[n]) {
        n += 1;
    }
    Some((&s[..n], n))
}

fn read_pct_name(s: &str) -> Option<(&str, usize)> {
    let b = s.as_bytes();
    if b.is_empty() || !is_name_start(b[0]) {
        return None;
    }
    let mut n = 1;
    while n < b.len() && (b[n].is_ascii_alphanumeric() || b[n] == b'_' || b[n] == b'(' || b[n] == b')') {
        n += 1;
    }
    Some((&s[..n], n))
}

struct VarMatch {
    start: usize,
    end: usize,
    name: String,
    pct: bool,
}

fn find_vars(s: &str) -> Vec<VarMatch> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'$' => {
                if i + 1 < b.len() && b[i + 1] == b'{' {
                    if let Some((name, n)) = read_name(&s[i + 2..]) {
                        let after = i + 2 + n;
                        if after < s.len() && b[after] == b'}' {
                            out.push(VarMatch {
                                start: i,
                                end: after + 1,
                                name: name.to_string(),
                                pct: false,
                            });
                            i = after + 1;
                            continue;
                        }
                    }
                } else if let Some((name, n)) = read_name(&s[i + 1..]) {
                    out.push(VarMatch {
                        start: i,
                        end: i + 1 + n,
                        name: name.to_string(),
                        pct: false,
                    });
                    i += 1 + n;
                    continue;
                }
                i += 1;
            }
            b'%' => {
                if let Some((name, n)) = read_pct_name(&s[i + 1..]) {
                    let after = i + 1 + n;
                    if after < s.len() && b[after] == b'%' {
                        out.push(VarMatch {
                            start: i,
                            end: after + 1,
                            name: name.to_string(),
                            pct: true,
                        });
                        i = after + 1;
                        continue;
                    }
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

/// `homeVar`：变量名是 HOME 或 USERPROFILE（pct 时大小写不敏感）。
pub fn home_var(name: &str, pct: bool) -> bool {
    if pct {
        name.eq_ignore_ascii_case("HOME") || name.eq_ignore_ascii_case("USERPROFILE")
    } else {
        name == "HOME" || name == "USERPROFILE"
    }
}

/// `tildeRest`：`~/` 或 `~\` 之后的部分（含斜杠）；没有则为空。
pub fn tilde_rest(v: &str) -> &str {
    let b = v.as_bytes();
    if b.len() > 1 && b[0] == b'~' && (b[1] == b'/' || b[1] == b'\\') {
        &v[1..]
    } else {
        ""
    }
}

/// `homeOf`：前导 `~` 换成 home；没有 home 或没有 `~` 原样。
pub fn home_of(home: &str, v: &str) -> String {
    if home.is_empty() {
        return v.to_string();
    }
    if v == "~" {
        return home.to_string();
    }
    if !tilde_rest(v).is_empty() {
        let trimmed = home.trim_end_matches(&['/', '\\'][..]);
        return format!("{}{}", trimmed, tilde_rest(v));
    }
    v.to_string()
}

/// `expandCmd`：把前导 `~` 和每个变量替换进去；HOME/USERPROFILE 换 home，
/// 其它变量由 `look` 提供值，查不到、或非 Windows 上的 `%NAME%` 原样保留。
pub fn expand_cmd<F>(v: &str, home: &str, win: bool, look: F) -> String
where
    F: Fn(&str) -> Option<String>,
{
    let mut cur = home_of(home, v);
    for m in find_vars(&cur).iter().rev() {
        let replacement: String;
        if home_var(&m.name, m.pct) && !home.is_empty() {
            replacement = home.to_string();
        } else if m.pct && !win {
            replacement = cur[m.start..m.end].to_string();
        } else if let Some(x) = look(&m.name) {
            replacement = x;
        } else {
            replacement = cur[m.start..m.end].to_string();
        }
        cur.replace_range(m.start..m.end, &replacement);
    }
    cur
}

/// `hasHomeEnv`：env 里有没有以 home 形式（`~` / `%USERPROFILE%` / `%HOME%`）出现的值。
pub fn has_home_env(env: &HashMap<String, String>) -> bool {
    env.values().any(|v| {
        v == "~" || !tilde_rest(v).is_empty() || pct_home(v)
    })
}

fn pct_home(v: &str) -> bool {
    find_vars(v).iter().any(|m| m.pct && home_var(&m.name, true))
}

/// `homeEnv`：env 里的前导 `~` 和 `%USERPROFILE%`/`%HOME%` 换成 home；没有 home 或没有则原样。
pub fn home_env(env: &HashMap<String, String>, home: &str) -> HashMap<String, String> {
    if home.is_empty() || !has_home_env(env) {
        return env.clone();
    }
    env.iter()
        .map(|(k, v)| {
            let mut out = home_of(home, v);
            for m in find_vars(&out).iter().rev() {
                if m.pct && home_var(&m.name, true) {
                    out.replace_range(m.start..m.end, home);
                }
            }
            (k.clone(), out)
        })
        .collect()
}

/// `hasCmdVars`：命令、参数或 env 里有没有待替换的变量或 `~`。
pub fn has_cmd_vars(server: &Server) -> bool {
    let mut vals: Vec<&str> = Vec::new();
    vals.push(&server.command);
    vals.extend(server.args.iter().map(|s| s.as_str()));
    if vals.iter().any(|v| !find_vars(v).is_empty() || !tilde_rest(v).is_empty() || *v == "~") {
        return true;
    }
    has_home_env(&server.env)
}

// ---------------------------------------------------------------------------
// 系统判定（pathOS / cmdOSOf / startOS）
// ---------------------------------------------------------------------------

/// 一个启动方式写在哪个系统上。上游 `startOS` 把 macOS 与 Linux 归为 `unix`；
/// 这里单列 `Darwin`，比较时按 Unix 处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum TargetOs {
    #[default]
    #[serde(rename = "unix")]
    Linux,
    #[serde(rename = "darwin")]
    Darwin,
    #[serde(rename = "windows")]
    Windows,
}

impl TargetOs {
    pub fn as_str(self) -> &'static str {
        match self {
            TargetOs::Windows => "windows",
            TargetOs::Linux => "unix",
            TargetOs::Darwin => "unix",
        }
    }

    /// 是否属于类 Unix（Linux / macOS）。
    pub fn is_unix(self) -> bool {
        matches!(self, TargetOs::Linux | TargetOs::Darwin)
    }
}

fn is_letter(c: u8) -> bool {
    c.is_ascii_alphabetic()
}

/// `pathOS`：值是哪台系统上的路径。
pub fn path_os(v: &str) -> Option<TargetOs> {
    let b: Vec<char> = v.chars().collect();
    if b.len() >= 3 && is_letter(b[0] as u8) && b[1] == ':' && (b[2] == '\\' || b[2] == '/') {
        return Some(TargetOs::Windows);
    }
    if v.starts_with("\\\\") || v.starts_with("~\\") {
        return Some(TargetOs::Windows);
    }
    if b.len() > 1 && b[0] == '/' && b[1] != '/' {
        let rest: String = b[1..].iter().collect();
        if rest.contains('/') {
            return Some(TargetOs::Linux);
        }
    }
    // `%NAME%` 里除 home 变量外，只有 cmd.exe 读得到 → Windows。
    for m in find_vars(v).into_iter() {
        if m.pct && !home_var(&m.name, true) {
            return Some(TargetOs::Windows);
        }
    }
    None
}

fn win_exe(cmd: &str) -> bool {
    let lower = cmd.to_lowercase();
    lower.ends_with(".exe")
        || lower.ends_with(".cmd")
        || lower.ends_with(".bat")
        || lower.ends_with(".ps1")
}

/// `cmdOSOf`：命令是哪台系统的（路径所属系统，或只有 Windows 有的程序）。
pub fn cmd_os_of(cmd: &str) -> Option<TargetOs> {
    if let Some(os) = path_os(cmd) {
        return Some(os);
    }
    let base = cmd.to_lowercase();
    if win_exe(cmd) || base == "cmd" || base == "powershell" {
        return Some(TargetOs::Windows);
    }
    None
}

/// `startOS`：一个启动方式写在哪个系统上；读写一致或混在一起返回 `None`。
pub fn start_os(st: &Start) -> Option<TargetOs> {
    if let Some(os) = cmd_os_of(&st.command) {
        return Some(os);
    }
    let mut found: Option<TargetOs> = None;
    for v in &st.args {
        let mut os = path_os(v);
        if os.is_none() {
            if let Some(eq) = v.find('=') {
                os = path_os(&v[eq + 1..]);
            }
        }
        match os {
            None => continue,
            Some(x) => match found {
                None => found = Some(x),
                Some(y) if y != x => return None,
                Some(_) => {}
            },
        }
    }
    found
}

/// `foreignStart`：st 是写给另一台系统的。
pub fn foreign_start(st: &Start, here: TargetOs) -> bool {
    match start_os(st) {
        Some(os) => os.as_str() != here.as_str(),
        None => false,
    }
}

/// `unwrapped`：Mac/Linux 上跑 `cmd /c x …` 记作 `x …`；`x.cmd/.exe/.bat` 去掉后缀。
pub fn unwrapped(st: &Start) -> Start {
    let mut c = Start {
        command: st.command.clone(),
        args: st.args.clone(),
        env: st.env.clone(),
    };
    let b = c.command.to_lowercase();
    if (b == "cmd" || b == "cmd.exe") && c.args.len() >= 2 && c.args[0].eq_ignore_ascii_case("/c") {
        c.command = c.args[1].clone();
        c.args = c.args[2..].to_vec();
    }
    if win_exe(&c.command)
        && path_os(&c.command).is_none()
        && !c.command.contains('/')
        && !c.command.contains('\\')
    {
        let lower = c.command.to_lowercase();
        let suffix = [".exe", ".cmd", ".bat", ".ps1"]
            .into_iter()
            .find(|s| lower.ends_with(s))
            .unwrap();
        let cut = c.command.len() - suffix.len();
        c.command.truncate(cut);
    }
    if c.args.is_empty() {
        c.args = Vec::new();
    }
    c
}

/// `sameStart`：两个启动方式以同样的方式启动同一个程序。
pub fn same_start(a: &Start, b: &Start) -> bool {
    a.command == b.command && a.args == b.args && a.env == b.env
}

/// `sameWritten`：两个启动方式是同一启动方式、各自按系统写法写出。
pub fn same_written(a: &Start, b: &Start) -> bool {
    let ua = unwrapped(a);
    let ub = unwrapped(b);
    same_start(&ua, &ub)
}

// ---------------------------------------------------------------------------
// home 替换（homeHere / startHere）
// ---------------------------------------------------------------------------

fn unix_home_prefix(p: &str) -> Option<&str> {
    let starts: [&str; 3] = ["/Users/", "/home/", "/root"];
    for pre in starts {
        if p.starts_with(pre) {
            let after = &p[pre.len()..];
            let end = after.find('/').unwrap_or(after.len());
            let other = &after[..end];
            if !other.is_empty() || pre == "/root" {
                return Some(&p[..pre.len() + end]);
            }
        }
    }
    None
}

fn win_home_prefix(p: &str) -> Option<&str> {
    let b: Vec<char> = p.chars().collect();
    if b.len() >= 3 && is_letter(b[0] as u8) && b[1] == ':' && (b[2] == '\\' || b[2] == '/') {
        let rest: String = b[3..].iter().collect();
        let lower = rest.to_lowercase();
        if lower.starts_with("users\\") || lower.starts_with("users/") {
            let after = &rest[6..];
            let end = after.find('\\').or_else(|| after.find('/')).unwrap_or(after.len());
            return Some(&p[..3 + 6 + end]);
        }
    }
    None
}



/// `homeHere`：把另一台机器 home 下的路径读到本机 home 下。纯规则替换，
/// 不做上游的 `os.Stat` 存在性检查。返回 `(新路径, 是否替换过)`。
pub fn home_here(p: &str, home: &str) -> (String, bool) {
    if home.is_empty() {
        return (p.to_string(), false);
    }
    let other = unix_home_prefix(p).or_else(|| win_home_prefix(p));
    let Some(other) = other else {
        return (p.to_string(), false);
    };
    if other == home || other.eq_ignore_ascii_case(home) {
        return (p.to_string(), false);
    }
    let rest = p[other.len()..].replace('\\', "/");
    let here = home.trim_end_matches(&['/', '\\'][..]).to_string() + &rest;
    (here, true)
}

fn fit_value(v: &str, home: &str) -> String {
    if let (h, true) = home_here(v, home) {
        return h;
    }
    if let Some(eq) = v.find('=') {
        let after = &v[eq + 1..];
        if let (h, true) = home_here(after, home) {
            return format!("{}={}", &v[..eq], h);
        }
    }
    v.to_string()
}

/// `startHere`：把启动方式适配到本机：另一台 home 下的路径换成本机 home；
/// Mac/Linux 上 `cmd.exe` 写法解包成内部命令。
pub fn start_here(st: &Start, home: &str, target: TargetOs) -> Start {
    let mut c = Start {
        command: fit_value(&st.command, home),
        args: st.args.iter().map(|a| fit_value(a, home)).collect(),
        env: st.env.iter().map(|(k, v)| (k.clone(), fit_value(v, home))).collect(),
    };
    if target.is_unix() && start_os(st) == Some(TargetOs::Windows) {
        let u = unwrapped(st);
        if start_os(&u) != Some(TargetOs::Windows) {
            c.command = u.command;
            c.args = u.args;
            c.env = u.env;
        }
    }
    c
}

// ---------------------------------------------------------------------------
// keepStart / join（本机启动方式保留，外部启动进 Shared）
// ---------------------------------------------------------------------------

fn start_of(s: &Server) -> Start {
    Start {
        command: s.command.clone(),
        args: s.args.clone(),
        env: s.env.clone(),
    }
}

/// `keepStart`：进来的服务器保留本机自己的启动方式；进来的启动方式记进
/// `Shared`。`c` 就地修改。
pub fn keep_start(c: &mut Server, here: Option<&Server>, home: &str, target: TargetOs) {
    c.shared = None;
    if c.transport != "stdio" {
        return;
    }
    let inp = start_of(c);
    let keep_here = match here {
        Some(h) if h.shared.is_some() => true,
        Some(h)
            if h.transport == "stdio"
                && !foreign_start(&start_of(h), target)
                && (foreign_start(&inp, target)
                    || (!same_start(&inp, &start_of(h)) && same_written(&inp, &start_of(h)))) =>
        {
            true
        }
        _ => false,
    };
    if keep_here {
        let h = here.expect("keep_here matched here branch");
        c.shared = Some(Box::new(inp));
        c.command = h.command.clone();
        c.args = h.args.clone();
        c.env = h.env.clone();
        return;
    }
    let fit = start_here(&inp, home, target);
    if !same_start(&fit, &inp) {
        c.shared = Some(Box::new(inp));
        c.command = fit.command;
        c.args = fit.args;
        c.env = fit.env;
    }
}

/// `putServers` 的纯函数版：把进来的服务器合并到本机清单里；本机标记
/// `local` 的服务器留在原地，同名外部服务器记为 Away（不进公开清单）。
pub fn join(here: &[Server], incoming: &[Server], home: &str, target: TargetOs) -> Vec<Server> {
    let here_map: BTreeMap<&str, &Server> = here.iter().map(|s| (s.name.as_str(), s)).collect();
    let mut out: Vec<Server> = Vec::new();
    for s in here {
        if s.local.unwrap_or(false) {
            out.push(s.clone());
        }
    }
    for s in incoming {
        let mut c = s.clone();
        c.local = Some(false);
        c.agents.sort();
        let name = c.name.clone();
        keep_start(&mut c, here_map.get(name.as_str()).copied(), home, target);
        out.push(c);
    }
    out
}

// ---------------------------------------------------------------------------
// Parts 级别的携带/留空（carry_parts.go）
// ---------------------------------------------------------------------------

/// `Leaves`：本包是否刻意不带某个部分。
pub fn leaves(without: &[String], part: &str) -> bool {
    without.iter().any(|x| x == part)
}

/// `Leaving`：从不带清单里去掉若干部分（恢复携带）。
pub fn leaving(without: &[String], parts: &[&str]) -> Vec<String> {
    without
        .iter()
        .filter(|x| !parts.contains(&x.as_str()))
        .cloned()
        .collect()
}

/// `With`：把若干部分加入不带清单（不重复）。
pub fn with(without: &[String], parts: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = without.to_vec();
    for p in parts {
        if !out.iter().any(|x| x == p) {
            out.push((*p).to_string());
        }
    }
    out
}

/// `Joined`（MCP 部分）：mine 的服务器全保留，theirs 里 mine 没有名字的追加；
/// 图标 theirs 打底、mine 覆盖。任一方把 mcp 留空（`Leaves`）返回 `None`。
pub fn joined_mcp(
    mine: &[Server],
    theirs: &[Server],
    mine_leaves: bool,
    theirs_leaves: bool,
    mine_icons: &HashMap<String, String>,
    their_icons: &HashMap<String, String>,
) -> Option<(Vec<Server>, HashMap<String, String>)> {
    if mine_leaves || theirs_leaves {
        return None;
    }
    let mut out: Vec<Server> = mine.to_vec();
    for s in theirs {
        if !out.iter().any(|m| m.name == s.name) {
            out.push(s.clone());
        }
    }
    let mut icons: HashMap<String, String> = their_icons.clone();
    for (k, v) in mine_icons {
        icons.insert(k.clone(), v.clone());
    }
    Some((out, icons))
}

// ---------------------------------------------------------------------------
// 跨 OS 测试用例镜像（上游 carry_os_test.go 前 5 个用例的数据结构）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn server(name: &str, cmd: &str, args: &[&str], shared: Option<(&str, &[&str])>) -> Server {
        let shared = shared.map(|(c, a)| {
            Box::new(Start {
                command: c.to_string(),
                args: a.iter().map(|x| x.to_string()).collect(),
                env: HashMap::new(),
            })
        });
        Server {
            name: name.to_string(),
            transport: "stdio".to_string(),
            command: cmd.to_string(),
            args: args.iter().map(|x| x.to_string()).collect(),
            env: HashMap::new(),
            url: String::new(),
            agents: Vec::new(),
            local: None,
            shared,
        }
    }

    #[test]
    fn path_os_windows_drive() {
        assert_eq!(path_os("C:\\Tools\\paint-mcp.exe"), Some(TargetOs::Windows));
        assert_eq!(path_os("C:/Users/g"), Some(TargetOs::Windows));
    }

    #[test]
    fn path_os_unix_root() {
        assert_eq!(path_os("/home/g/.local/bin/notes-mcp"), Some(TargetOs::Linux));
        assert_eq!(path_os("/usr/local/bin/x"), Some(TargetOs::Linux));
    }

    #[test]
    fn path_os_none_plain() {
        assert_eq!(path_os("npx"), None);
        assert_eq!(path_os("mcp-server-git"), None);
    }

    #[test]
    fn cmd_os_of_win_program() {
        assert_eq!(cmd_os_of("paint-mcp.exe"), Some(TargetOs::Windows));
        assert_eq!(cmd_os_of("cmd"), Some(TargetOs::Windows));
        assert_eq!(cmd_os_of("powershell"), Some(TargetOs::Windows));
        assert_eq!(cmd_os_of("npx"), None);
    }

    #[test]
    fn unwrap_cmd_c_on_linux() {
        let st = Start {
            command: "cmd".to_string(),
            args: vec!["/c".to_string(), "npx".to_string(), "-y".to_string(), "@mcp/search".to_string()],
            env: HashMap::new(),
        };
        let u = unwrapped(&st);
        assert_eq!(u.command, "npx");
        assert_eq!(u.args, vec!["-y", "@mcp/search"]);
    }

    #[test]
    fn unwrap_npx_cmd_to_npx() {
        let st = Start {
            command: "npx.cmd".to_string(),
            args: vec![],
            env: HashMap::new(),
        };
        let u = unwrapped(&st);
        assert_eq!(u.command, "npx");
    }

    #[test]
    fn same_written_cmd_wrapper() {
        let a = Start {
            command: "cmd".to_string(),
            args: vec!["/c".to_string(), "npx".to_string(), "x".to_string()],
            env: HashMap::new(),
        };
        let b = Start {
            command: "npx".to_string(),
            args: vec!["x".to_string()],
            env: HashMap::new(),
        };
        assert!(same_written(&a, &b));
    }

    #[test]
    fn home_here_replaces_other_home() {
        let (p, ok) = home_here("/home/g/.notes.db", "/home/t");
        assert!(ok);
        assert_eq!(p, "/home/t/.notes.db");
    }

    #[test]
    fn home_here_keeps_same_home() {
        let (p, ok) = home_here("/home/g/.notes.db", "/home/g");
        assert!(!ok);
        assert_eq!(p, "/home/g/.notes.db");
    }

    #[test]
    fn home_here_windows_prefix() {
        let (p, ok) = home_here("C:\\Users\\g\\notes.db", "C:\\Users\\t");
        assert!(ok);
        assert_eq!(p, "C:\\Users\\t/notes.db");
    }

    #[test]
    fn start_os_mixed_returns_none() {
        let st = Start {
            command: "npx".to_string(),
            args: vec!["--db".to_string(), "C:\\Users\\g\\x".to_string(), "/home/g/y".to_string()],
            env: HashMap::new(),
        };
        assert_eq!(start_os(&st), None);
    }

    // ---- 上游 carry_os_test.go 镜像：Linux 本机 / Windows 本机 ----

    #[test]
    fn join_linux_bundle_into_windows_keeps_windows_start() {
        // 上游 TestServersLinuxIntoWindows：Linux 备份带到 Windows 本机，
        // Windows 保留自己能跑的启动方式，Linux 的进 Shared。
        let here = vec![
            server("notes", "C:\\Users\\g\\notes\\notes-mcp.exe", &["--db", "C:\\Users\\g\\notes.db"], None),
            server("fetch", "cmd", &["/c", "npx", "-y", "@mcp/fetch"], None),
            server("git", "uvx", &["mcp-server-git", "--old"], None),
        ];
        let incoming = vec![
            server("notes", "/home/g/.local/bin/notes-mcp", &["--db", "/home/g/notes.db"], None),
            server("fetch", "npx", &["-y", "@mcp/fetch"], None),
            server("git", "uvx", &["mcp-server-git"], None),
        ];
        let out = join(&here, &incoming, "C:\\Users\\g", TargetOs::Windows);

        let notes = out.iter().find(|s| s.name == "notes").unwrap();
        assert_eq!(notes.command, "C:\\Users\\g\\notes\\notes-mcp.exe");
        assert_eq!(notes.args, vec!["--db", "C:\\Users\\g\\notes.db"]);
        assert_eq!(notes.shared.as_ref().unwrap().command, "/home/g/.local/bin/notes-mcp");

        let fetch = out.iter().find(|s| s.name == "fetch").unwrap();
        assert_eq!(fetch.command, "cmd");
        assert_eq!(fetch.shared.as_ref().unwrap().command, "npx");

        let git = out.iter().find(|s| s.name == "git").unwrap();
        assert_eq!(git.command, "uvx");
        assert_eq!(git.args, vec!["mcp-server-git"]);
        assert!(git.shared.is_none());
    }

    #[test]
    fn join_windows_bundle_into_linux_unwraps_cmd() {
        // 上游 TestServersWindowsIntoLinux：Windows 备份带到 Linux 本机，
        // Windows 路径不顶替本机命令；新进来的 `cmd /c npx` 解包成 npx。
        let here = vec![
            server("notes", "/home/g/.local/bin/notes-mcp", &[], None),
            server("fetch", "npx", &["-y", "@mcp/fetch"], None),
        ];
        let incoming = vec![
            server("notes", "C:\\Users\\g\\notes\\notes-mcp.exe", &[], None),
            server("fetch", "npx.cmd", &["-y", "@mcp/fetch"], None),
            // 新服务器：Linux 上 `cmd /c npx -y @mcp/search` 解包成内部命令
            server("search", "cmd", &["/c", "npx", "-y", "@mcp/search"], None),
            // 纯 Windows exe，本机无从启动：原样保留
            server("paint", "C:\\Tools\\paint-mcp.exe", &[], None),
        ];
        let out = join(&here, &incoming, "/home/g", TargetOs::Linux);

        let notes = out.iter().find(|s| s.name == "notes").unwrap();
        assert_eq!(notes.command, "/home/g/.local/bin/notes-mcp");
        assert_eq!(notes.shared.as_ref().unwrap().command, "C:\\Users\\g\\notes\\notes-mcp.exe");

        let fetch = out.iter().find(|s| s.name == "fetch").unwrap();
        assert_eq!(fetch.command, "npx");
        assert_eq!(fetch.shared.as_ref().unwrap().command, "npx.cmd");

        let search = out.iter().find(|s| s.name == "search").unwrap();
        assert_eq!(search.command, "npx");
        assert_eq!(search.args, vec!["-y", "@mcp/search"]);
        assert_eq!(search.shared.as_ref().unwrap().command, "cmd");

        let paint = out.iter().find(|s| s.name == "paint").unwrap();
        assert_eq!(paint.command, "C:\\Tools\\paint-mcp.exe");
        assert!(paint.shared.is_none());
    }

    // ---- cmdvars ----

    #[test]
    fn expand_cmd_home_var() {
        let v = "$HOME/bin/x";
        let out = expand_cmd(v, "/home/g", false, |_| None);
        assert_eq!(out, "/home/g/bin/x");
    }

    #[test]
    fn expand_cmd_tilde() {
        assert_eq!(expand_cmd("~/bin/x", "/home/g", false, |_| None), "/home/g/bin/x");
        assert_eq!(expand_cmd("~", "/home/g", false, |_| None), "/home/g");
    }

    #[test]
    fn expand_cmd_pct_only_windows() {
        let v = "%ProgramFiles%\\x";
        let out_linux = expand_cmd(v, "/home/g", false, |_| None);
        assert_eq!(out_linux, v);
        let out_win = expand_cmd(v, "C:\\Users\\g", true, |_| None);
        assert_eq!(out_win, v);
    }

    #[test]
    fn expand_cmd_lookup_var() {
        let out = expand_cmd("${PORT}", "/home/g", false, |n| {
            if n == "PORT" { Some("8080".to_string()) } else { None }
        });
        assert_eq!(out, "8080");
    }

    #[test]
    fn home_env_replaces_pct_home() {
        let mut env = HashMap::new();
        env.insert("PATH".to_string(), "%USERPROFILE%\\bin".to_string());
        let out = home_env(&env, "/home/g");
        assert_eq!(out["PATH"], "/home/g\\bin");
    }

    #[test]
    fn to_agent_opencode_and_cursor() {
        assert_eq!(to_agent(RefSyntax::OpenCode, "${HOME}"), "{env:HOME}");
        assert_eq!(to_agent(RefSyntax::Cursor, "${HOME}"), "${env:HOME}");
        assert_eq!(to_agent(RefSyntax::Dollar, "${HOME}"), "${HOME}");
        assert_eq!(to_agent(RefSyntax::None, "${HOME}"), "${HOME}");
    }

    #[test]
    fn parts_with_leaving() {
        let without = vec!["skills".to_string(), "mcp".to_string()];
        assert!(leaves(&without, "skills"));
        let after = leaving(&without, &["skills"]);
        assert_eq!(after, vec!["mcp"]);
        let again = with(&after, &["skills", "usage"]);
        assert_eq!(again, vec!["mcp", "skills", "usage"]);
    }

    #[test]
    fn joined_mcp_keeps_mine_and_adds_theirs_new() {
        let mine = vec![
            server("a", "mine", &[], None),
            server("b", "b", &[], None),
        ];
        let theirs = vec![
            server("a", "theirs", &[], None),
            server("c", "c", &[], None),
        ];
        let mut mi = HashMap::new();
        mi.insert("a".to_string(), "mine".to_string());
        let mut ti = HashMap::new();
        ti.insert("a".to_string(), "theirs".to_string());
        ti.insert("c".to_string(), "c".to_string());
        let (out, icons) = joined_mcp(&mine, &theirs, false, false, &mi, &ti).unwrap();
        let names: Vec<String> = out.iter().map(|s| format!("{}={}", s.name, s.command)).collect();
        assert_eq!(names, vec!["a=mine", "b=b", "c=c"]);
        assert_eq!(icons["a"], "mine");
        assert_eq!(icons["c"], "c");
    }

    #[test]
    fn joined_mcp_none_when_a_side_leaves() {
        assert!(joined_mcp(&[], &[], true, false, &HashMap::new(), &HashMap::new()).is_none());
        assert!(joined_mcp(&[], &[], false, true, &HashMap::new(), &HashMap::new()).is_none());
    }

    #[test]
    fn path_in_other_home_prefix_swapped() {
        // 上游 TestServerPathInOtherHome：另一台 /Users/other 下的路径读到本机 home。
        let st = Start {
            command: "node".to_string(),
            args: vec!["/Users/magpie-test-other/mcp/tasks.js".to_string()],
            env: HashMap::new(),
        };
        let fit = start_here(&st, "/home/g", TargetOs::Linux);
        assert_eq!(fit.args[0], "/home/g/mcp/tasks.js");
    }
}
