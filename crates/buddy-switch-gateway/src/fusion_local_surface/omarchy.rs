//! 上游 `internal/omarchy/omarchy.go` 与 `internal/gateway/omarchy.go` 忠实移植。
//!
//! 上游对齐点：
//! - `Theme` JSON 字段：`name`、`mode`（`dark`/`light`）、`stamp`、`vars`（CSS 变量 map）；
//! - `Parse` 精简 TOML 解析（节名 `section.key`、引号字符串、非引号行内 `#` 注释剥离）；
//! - `parseColor` 支持 `#rgb/#rrggbb/#rrggbbaa`、Hyprland `rgb(...)`/`rgba(...)`、CSS 逗号 `rgb(r,g,b)`/`rgba(...)`，
//!   渐变取第一个颜色，Hyprland shell token 间接引用最多解 3 层；
//! - `Detect`：`BUDDY_SWITCH_OMARCHY` > `MAGPIE_OMARCHY`（`1`/`0` 强制指定），否则要求 Linux + 主题目录存在
//!   +（`OMARCHY_PATH` 非空 或 `/usr/share/omarchy` / `~/.local/share/omarchy` 目录存在）；
//! - HTTP `/v1/magpie/omarchy`：`usemagpie.ai`/`www.usemagpie.ai`（或 `BUDDY_SWITCH_SITE_ORIGIN`/`MAGPIE_SITE_ORIGIN`）
//!   CORS + PNA 支持，`OPTIONS` → 204，非回环 403 `"magpie tells its Omarchy theme to this machine only"`，
//!   非 Omarchy 404 `"magpie isn't running on Omarchy"`，成功 200 `Cache-Control: no-store` + Theme JSON。

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use axum::extract::{ConnectInfo, Request};
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::fusion_diag_api::json_response_with_headers;

pub const LOCAL_ONLY_ERR: &str = "magpie tells its Omarchy theme to this machine only";
pub const NOT_OMARCHY_ERR: &str = "magpie isn't running on Omarchy";

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OmarchyTheme {
    pub name: String,
    pub mode: String,
    pub stamp: String,
    pub vars: BTreeMap<String, String>,
}

fn std_home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

// ---------------------------------------------------------------------------
// 上游 `Parse`
// ---------------------------------------------------------------------------

pub fn parse_theme_toml(input: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut section = String::new();
    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            section = line.trim_matches(|c| c == '[' || c == ']' || c == ' ').to_string();
            continue;
        }
        let Some((k_raw, v_raw)) = line.split_once('=') else {
            continue;
        };
        let mut k = k_raw.trim().to_string();
        let mut v = v_raw.trim().to_string();
        if let Some(after_quote) = v.strip_prefix('"') {
            if let Some(end_rel) = after_quote.find('"') {
                v = after_quote[..end_rel].to_string();
            }
        } else if let Some(hash_idx) = v.find('#') {
            v = v[..hash_idx].trim().to_string();
        }
        if !section.is_empty() {
            k = format!("{section}.{k}");
        }
        out.insert(k, v);
    }
    out
}

// ---------------------------------------------------------------------------
// 颜色与 CSS 变量映射
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

fn parse_hex_color(h: &str) -> Option<Rgba> {
    let full = match h.len() {
        3 => h.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 | 8 => h.to_string(),
        _ => return None,
    };
    let n = u32::from_str_radix(&full, 16).ok()?;
    let rgba = if full.len() == 6 { (n << 8) | 0xff } else { n };
    Some(Rgba {
        r: f64::from((rgba >> 24) & 0xff) / 255.0,
        g: f64::from((rgba >> 16) & 0xff) / 255.0,
        b: f64::from((rgba >> 8) & 0xff) / 255.0,
        a: f64::from(rgba & 0xff) / 255.0,
    })
}

pub fn parse_color(s: &str) -> Option<Rgba> {
    let mut s = s.trim().to_ascii_lowercase();
    let fields: Vec<&str> = s.split_whitespace().collect();
    if fields.len() > 1 && !s.contains(',') {
        s = fields[0].to_string();
    }
    if let Some(hex_part) = s.strip_prefix('#') {
        return parse_hex_color(hex_part);
    }
    if s.starts_with("rgb") {
        let open = s.find('(')?;
        let end = s.rfind(')')?;
        if end < open {
            return None;
        }
        let inner = s[open + 1..end].trim();
        if !inner.contains(',') {
            return parse_hex_color(inner);
        }
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() < 3 {
            return None;
        }
        let mut vals = [0.0_f64, 0.0, 0.0, 1.0];
        for (i, p) in parts.iter().take(4).enumerate() {
            let f: f64 = p.trim().parse().ok()?;
            vals[i] = if i < 3 { f / 255.0 } else { f };
        }
        return Some(Rgba { r: vals[0], g: vals[1], b: vals[2], a: vals[3] });
    }
    None
}

impl Rgba {
    pub fn css(&self) -> String {
        let to_byte = |f: f64| -> i64 { (f * 255.0 + 0.5).clamp(0.0, 255.0) as i64 };
        if self.a >= 0.999 {
            format!(
                "#{:02x}{:02x}{:02x}",
                to_byte(self.r),
                to_byte(self.g),
                to_byte(self.b)
            )
        } else {
            let alpha = self.a.clamp(0.0, 1.0);
            let mut s = format!("{alpha:.3}");
            while s.contains('.') && s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
            format!(
                "rgba({}, {}, {}, {s})",
                to_byte(self.r),
                to_byte(self.g),
                to_byte(self.b)
            )
        }
    }

    pub fn over(&self, bg: &Rgba, a: f64) -> Rgba {
        Rgba {
            r: bg.r + (self.r - bg.r) * a,
            g: bg.g + (self.g - bg.g) * a,
            b: bg.b + (self.b - bg.b) * a,
            a: 1.0,
        }
    }

    pub fn with_alpha(&self, a: f64) -> Rgba {
        Rgba { r: self.r, g: self.g, b: self.b, a }
    }

    pub fn luminance(&self) -> f64 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }
}

fn resolve_ref(v_in: &str, shell: &BTreeMap<String, String>) -> String {
    let mut v = v_in.to_string();
    for _ in 0..3 {
        if let Some(next) = shell.get(&v) {
            v = next.clone();
        } else {
            break;
        }
    }
    v
}

fn pick_color(
    m: &BTreeMap<String, String>,
    fallback: Rgba,
    keys: &[&str],
    shell: &BTreeMap<String, String>,
) -> Rgba {
    for k in keys {
        let Some(raw_v) = m.get(*k) else {
            continue;
        };
        let v = resolve_ref(raw_v, shell);
        if let Some(c) = parse_color(&v) {
            return c;
        }
    }
    fallback
}

fn num_shell(shell: &BTreeMap<String, String>, k: &str, fallback: f64) -> f64 {
    shell
        .get(k)
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(fallback)
}

fn format_f64_go(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// 上游 `Vars(colors, shell, font, rounding, border)` 等价实现。
pub fn theme_vars(
    colors: &BTreeMap<String, String>,
    shell: &BTreeMap<String, String>,
    font: &str,
    rounding: i64,
    border: i64,
) -> (BTreeMap<String, String>, String) {
    let black = Rgba { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    let bg_default = Rgba { r: 0.102, g: 0.106, b: 0.149, a: 1.0 };
    let mut bg = pick_color(
        shell,
        pick_color(colors, bg_default, &["background"], shell),
        &["popups.background"],
        shell,
    );
    bg.a = 1.0;
    let fg_default = Rgba { r: 0.663, g: 0.694, b: 0.839, a: 1.0 };
    let fg = pick_color(
        shell,
        pick_color(colors, fg_default, &["foreground"], shell),
        &["popups.text"],
        shell,
    );

    let raw_mode = colors.get("mode").map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    let mode = if raw_mode == "light" || raw_mode == "dark" {
        raw_mode
    } else if bg.luminance() > 0.5 {
        "light".to_string()
    } else {
        "dark".to_string()
    };

    let dim = if mode == "light" {
        pick_color(colors, fg.over(&bg, 0.6), &["muted", "dark_foreground"], shell)
    } else {
        pick_color(colors, fg.over(&bg, 0.55), &["dark_foreground"], shell)
    };
    let accent = pick_color(
        shell,
        pick_color(
            colors,
            Rgba { r: 0.478, g: 0.635, b: 0.969, a: 1.0 },
            &["accent", "blue"],
            shell,
        ),
        &["menu.selected-text"],
        shell,
    );
    let bright = pick_color(colors, fg, &["bright_foreground"], shell);
    let red = pick_color(colors, Rgba { r: 0.969, g: 0.463, b: 0.557, a: 1.0 }, &["red"], shell);
    let green = pick_color(colors, Rgba { r: 0.62, g: 0.808, b: 0.416, a: 1.0 }, &["green"], shell);
    let yellow = pick_color(colors, Rgba { r: 0.878, g: 0.686, b: 0.408, a: 1.0 }, &["yellow"], shell);
    let orange = pick_color(colors, yellow, &["orange"], shell);
    let cyan = pick_color(colors, Rgba { r: 0.267, g: 0.616, b: 0.671, a: 1.0 }, &["cyan"], shell);
    let blue = pick_color(colors, accent, &["blue"], shell);
    let magenta = pick_color(colors, Rgba { r: 0.678, g: 0.557, b: 0.902, a: 1.0 }, &["magenta"], shell);
    let edge = pick_color(shell, accent, &["popups.border", "hyprland.active-border"], shell);
    let sel_fg = pick_color(shell, fg, &["menu.selected-background"], shell);
    let sel_a = num_shell(shell, "menu.selected-background-alpha", 0.08);
    let fill_a = num_shell(shell, "controls.normal-fill-alpha", 0.04);
    let hover_a = num_shell(shell, "controls.hover-cursor-fill-alpha", 0.08);
    let ctl_border_a = num_shell(shell, "controls.normal-border-alpha", 0.4);
    let press_a = num_shell(shell, "controls.pressed-fill-alpha", 0.22);
    let selected_a = num_shell(shell, "controls.selected-fill-alpha", 0.18);
    let size = num_shell(shell, "font.base-size", 12.0);
    let soft = |c: &Rgba| c.over(&bg, 0.16).css();
    let shadow = if mode == "light" { black.with_alpha(0.12) } else { black.with_alpha(0.35) };
    let invert = if mode == "light" { "0" } else { "1" };
    let font_name = if font.is_empty() { "JetBrainsMono Nerd Font" } else { font };
    let family = format!(
        "\"{font_name}\", \"JetBrainsMono Nerd Font\", \"JetBrains Mono\", ui-monospace, monospace"
    );

    let entries: Vec<(&str, String)> = vec![
        ("--bg", bg.css()),
        ("--card", fg.over(&bg, fill_a).css()),
        ("--card-2", fg.over(&bg, fill_a / 2.0).css()),
        ("--pill", fg.over(&bg, fill_a).css()),
        ("--pill-hover", fg.over(&bg, hover_a).css()),
        ("--pill-line", fg.with_alpha(ctl_border_a).css()),
        ("--pill-shadow", "none".into()),
        ("--card-edge", "none".into()),
        ("--seg-track", "transparent".into()),
        ("--seg-thumb", fg.over(&bg, selected_a).css()),
        ("--seg-edge", "none".into()),
        ("--line", fg.over(&bg, 0.16).css()),
        ("--line-2", fg.over(&bg, 0.1).css()),
        ("--fg", fg.css()),
        ("--fg-2", fg.css()),
        ("--fg-hi", bright.css()),
        ("--muted", dim.css()),
        ("--faint", fg.over(&bg, 0.38).css()),
        ("--accent", accent.css()),
        ("--accent-soft", accent.over(&bg, 0.14).css()),
        ("--accent-fg", bg.css()),
        ("--sel", sel_fg.over(&bg, sel_a).css()),
        ("--press", fg.over(&bg, press_a).css()),
        ("--green", green.css()),
        ("--green-soft", soft(&green)),
        ("--red", red.css()),
        ("--red-soft", soft(&red)),
        ("--amber", yellow.css()),
        ("--amber-soft", soft(&yellow)),
        ("--drift", red.css()),
        ("--drift-soft", soft(&red)),
        ("--pop-bg", bg.css()),
        ("--shadow", format!("0 8px 24px {}", shadow.css())),
        ("--skel", fg.over(&bg, 0.06).css()),
        ("--skel-hi", fg.over(&bg, 0.12).css()),
        ("--font", family.clone()),
        ("--code", family),
        ("--logo-invert", invert.to_string()),
        ("--tk-s", green.css()),
        ("--tk-k", magenta.css()),
        ("--tk-f", blue.css()),
        ("--tk-n", orange.css()),
        ("--tk-v", cyan.css()),
        ("--tk-o", magenta.css()),
        ("--tk-c", dim.css()),
        ("--om-edge", edge.css()),
        ("--om-border", format!("{}px", border.max(1))),
        ("--om-radius", format!("{}px", rounding.max(0))),
        ("--om-size", format!("{}px", format_f64_go(size))),
        ("--om-hover", fg.with_alpha(hover_a).css()),
        ("--om-hover-line", fg.with_alpha(num_shell(shell, "controls.hover-cursor-border-alpha", 0.25)).css()),
        ("--om-sel", sel_fg.with_alpha(sel_a).css()),
        (
            "--om-sel-line",
            pick_color(shell, fg, &["menu.selected-border"], shell)
                .with_alpha(num_shell(shell, "menu.selected-border-alpha", 0.25))
                .css(),
        ),
        ("--om-cyan", cyan.css()),
        ("--om-magenta", magenta.css()),
        ("--om-orange", orange.css()),
    ];
    let mut out = BTreeMap::new();
    for (k, val) in entries {
        out.insert(k.to_string(), val);
    }
    (out, mode)
}

fn fnv_hex(s: &str) -> String {
    let mut h: u64 = 14_695_981_039_346_656_037;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(1_099_511_628_211);
    }
    format!("{h:x}")
}

pub fn theme_dir_with<F: Fn(&str) -> Option<String>>(env: &F) -> Option<PathBuf> {
    if let Some(d) = env("BUDDY_SWITCH_OMARCHY_THEME").or_else(|| env("MAGPIE_OMARCHY_THEME")) {
        if !d.is_empty() {
            return Some(PathBuf::from(d));
        }
    }
    let home = env("HOME")
        .map(PathBuf::from)
        .or_else(|| env("USERPROFILE").map(PathBuf::from))
        .or_else(std_home_dir)?;
    let state = env("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local").join("state"));
    let candidates = [
        state.join("omarchy").join("current").join("theme"),
        home.join(".config").join("omarchy").join("current").join("theme"),
    ];
    candidates.into_iter().find(|d| d.join("colors.toml").is_file())
}

pub fn detect_with<F: Fn(&str) -> Option<String>>(
    is_linux: bool,
    env: &F,
    dir_exists: &dyn Fn(&Path) -> bool,
) -> bool {
    let flag = env("BUDDY_SWITCH_OMARCHY").or_else(|| env("MAGPIE_OMARCHY"));
    match flag.as_deref() {
        Some("1") => return true,
        Some("0") => return false,
        _ => {}
    }
    if !is_linux || theme_dir_with(env).is_none() {
        return false;
    }
    if env("OMARCHY_PATH").map(|s| !s.is_empty()).unwrap_or(false) {
        return true;
    }
    let mut candidates = vec![PathBuf::from("/usr/share/omarchy")];
    if let Some(home) = env("HOME") {
        candidates.push(PathBuf::from(home).join(".local").join("share").join("omarchy"));
    }
    candidates.iter().any(|p| dir_exists(p))
}

pub fn detect() -> bool {
    detect_with(cfg!(target_os = "linux"), &|k| std::env::var(k).ok(), &|p: &Path| p.is_dir())
}

pub fn current_from_dir(dir: &Path, font: &str, rounding: i64, border: i64) -> OmarchyTheme {
    let colors_txt = std::fs::read_to_string(dir.join("colors.toml")).unwrap_or_default();
    let shell_txt = std::fs::read_to_string(dir.join("shell.toml")).unwrap_or_default();
    let theme_name = dir
        .parent()
        .map(|p| p.join("theme.name"))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default()
        .trim()
        .to_string();
    let (vars, mode) = theme_vars(
        &parse_theme_toml(&colors_txt),
        &parse_theme_toml(&shell_txt),
        font,
        rounding,
        border,
    );
    let mut stamp_src = format!("{colors_txt}\n{shell_txt}\n{theme_name}\n{font}\n{rounding}\n{border}");
    if let Ok(meta) = std::fs::metadata(dir.join("colors.toml")) {
        if let Ok(mtime) = meta
            .modified()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).map_err(std::io::Error::other))
        {
            stamp_src.push_str(&format!(":{}", mtime.as_nanos()));
        }
    }
    OmarchyTheme {
        name: theme_name,
        mode,
        stamp: fnv_hex(&stamp_src),
        vars,
    }
}

pub fn current_theme() -> Option<OmarchyTheme> {
    if !detect() {
        return None;
    }
    let dir = theme_dir_with(&|k| std::env::var(k).ok())?;
    let font = std::env::var("BUDDY_SWITCH_OMARCHY_FONT")
        .ok()
        .or_else(|| std::env::var("MAGPIE_OMARCHY_FONT").ok())
        .unwrap_or_default();
    Some(current_from_dir(&dir, &font, 0, 2))
}

// ---------------------------------------------------------------------------
// HTTP 处理
// ---------------------------------------------------------------------------

pub fn site_origin_allowed(origin: &str) -> bool {
    if origin == "https://usemagpie.ai" || origin == "https://www.usemagpie.ai" {
        return true;
    }
    if origin.is_empty() {
        return false;
    }
    for key in ["BUDDY_SWITCH_SITE_ORIGIN", "MAGPIE_SITE_ORIGIN"] {
        if let Ok(v) = std::env::var(key) {
            if !v.is_empty() && v == origin {
                return true;
            }
        }
    }
    false
}

fn req_is_loopback(req: &Request) -> bool {
    let peer: Option<SocketAddr> = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0)
        .or_else(crate::socket_stats::current_peer_addr);
    match peer {
        Some(p) => p.ip().is_loopback(),
        None => true,
    }
}

fn header_pairs(
    origin: &str,
    extra_cors_private_network: bool,
    extra_allow_methods: Option<&str>,
) -> Vec<(String, String)> {
    let mut out = vec![("cache-control".to_string(), "no-store".to_string())];
    if site_origin_allowed(origin) {
        out.push(("access-control-allow-origin".to_string(), origin.to_string()));
        out.push(("vary".to_string(), "Origin".to_string()));
        if extra_cors_private_network {
            out.push((
                "access-control-allow-private-network".to_string(),
                "true".to_string(),
            ));
        }
        if let Some(m) = extra_allow_methods {
            out.push(("access-control-allow-methods".to_string(), m.to_string()));
        }
    }
    out
}

pub async fn omarchy_options(req: Request) -> Response {
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let pna = req
        .headers()
        .get("access-control-request-private-network")
        .and_then(|v| v.to_str().ok())
        == Some("true");
    let mut resp = Response::builder()
        .status(StatusCode::NO_CONTENT)
        .body(axum::body::Body::empty())
        .unwrap_or_else(|_| StatusCode::NO_CONTENT.into_response());
    for (k, v) in header_pairs(&origin, pna, Some("GET")) {
        if let (Ok(n), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(&v),
        ) {
            resp.headers_mut().insert(n, val);
        }
    }
    // 上游 OPTIONS 始终带 Access-Control-Allow-Methods: GET
    resp.headers_mut()
        .insert("access-control-allow-methods", HeaderValue::from_static("GET"));
    resp
}

pub async fn omarchy_get(req: Request) -> Response {
    omarchy_get_with(req, detect(), current_theme())
}

pub(crate) fn omarchy_get_with(req: Request, is_omarchy: bool, theme: Option<OmarchyTheme>) -> Response {
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let mut resp = if !req_is_loopback(&req) {
        json_response_with_headers(
            StatusCode::FORBIDDEN,
            &json!({"error": {"message": LOCAL_ONLY_ERR, "type": "permission_error"}}),
            &[],
        )
    } else if !is_omarchy || theme.is_none() {
        json_response_with_headers(
            StatusCode::NOT_FOUND,
            &json!({"error": {"message": NOT_OMARCHY_ERR, "type": "not_found"}}),
            &[],
        )
    } else {
        let th = theme.unwrap_or_default();
        match serde_json::to_string(&th) {
            Ok(body) => {
                let mut r = (StatusCode::OK, body).into_response();
                r.headers_mut()
                    .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
                r
            }
            Err(e) => json_response_with_headers(
                StatusCode::INTERNAL_SERVER_ERROR,
                &json!({"error": {"message": e.to_string(), "type": "server_error"}}),
                &[],
            ),
        }
    };
    for (k, v) in header_pairs(&origin, false, None) {
        if let (Ok(n), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(&v),
        ) {
            resp.headers_mut().insert(n, val);
        }
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn toml_parse_section_quotes_comments_and_alias_keys() {
        let txt = "# comment\nbackground = \"#112233\" # trailing comment\n[popups]\nbackground = \"#202020\"\nnum = 12.5\nbadline\n";
        let m = parse_theme_toml(txt);
        assert_eq!(m.get("background").map(String::as_str), Some("#112233"));
        assert_eq!(m.get("popups.background").map(String::as_str), Some("#202020"));
        assert_eq!(m.get("popups.num").map(String::as_str), Some("12.5"));
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn parse_color_formats_and_gradients() {
        let c1 = parse_color("#abc").unwrap();
        assert_eq!(c1.css(), "#aabbcc");
        let c2 = parse_color("#11223380").unwrap();
        assert!(c2.css().starts_with("rgba(17, 34, 51,"));
        let c3 = parse_color("rgb(255, 0, 128)").unwrap();
        assert_eq!(c3.css(), "#ff0080");
        let c4 = parse_color("rgba(10,20,30,0.5)").unwrap();
        assert_eq!(c4.css(), "rgba(10, 20, 30, 0.5)");
        let grad = parse_color("rgba(aa11bbff) rgba(00ffffff) 45deg").unwrap();
        assert_eq!(grad.css(), "#aa11bb");
        assert!(parse_color("not-a-color").is_none());
        assert!(parse_color("#12").is_none());
    }

    #[test]
    fn vars_shell_token_reference_and_light_dark_mode() {
        let mut colors = BTreeMap::new();
        colors.insert("background".to_string(), "#ffffff".to_string());
        colors.insert("foreground".to_string(), "#111111".to_string());
        colors.insert("accent".to_string(), "#3366ff".to_string());
        let mut shell = BTreeMap::new();
        shell.insert("menu.selected-text".to_string(), "accent".to_string());
        // shell 中 `accent` 未定义颜色值，但 shell 键把颜色指向 `accent` 再回查 colors 是 3 层 shell 引用；
        // 上游 Vars 只解 shell[v] 不回查 colors——这里直接测真正的 shell 链式引用：
        shell.insert("menu.selected-text".to_string(), "tok.accent".to_string());
        shell.insert("tok.accent".to_string(), "#3366ff".to_string());
        let (vars, mode) = theme_vars(&colors, &shell, "", 4, 2);
        assert_eq!(mode, "light", "白色背景无 mode 声明时按 luminance>0.5 判 light");
        assert_eq!(vars.get("--accent").map(String::as_str), Some("#3366ff"));
        assert_eq!(vars.get("--om-radius").map(String::as_str), Some("4px"));
        assert_eq!(vars.get("--om-border").map(String::as_str), Some("2px"));
        assert!(vars.get("--font").unwrap().contains("JetBrainsMono Nerd Font"));

        // 深色判定 + mode 显式优先
        colors.insert("mode".to_string(), "dark".to_string());
        let (_, m2) = theme_vars(&colors, &BTreeMap::new(), "FiraCode", 0, 0);
        assert_eq!(m2, "dark");
    }

    #[test]
    fn detect_and_theme_dir_rules() {
        let dir = std::env::temp_dir().join(format!("bs-omarchy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("colors.toml"), "background=\"#000000\"\n").unwrap();

        // 1. 强制 BUDDY_SWITCH_OMARCHY=0 优先级最高
        let mut env_map = HashMap::new();
        env_map.insert("BUDDY_SWITCH_OMARCHY".to_string(), "0".to_string());
        env_map.insert("MAGPIE_OMARCHY".to_string(), "1".to_string());
        env_map.insert("MAGPIE_OMARCHY_THEME".to_string(), dir.to_string_lossy().to_string());
        assert!(!detect_with(true, &|k| env_map.get(k).cloned(), &|_| true));

        // 2. 强制 1
        env_map.insert("BUDDY_SWITCH_OMARCHY".to_string(), "1".to_string());
        assert!(detect_with(false, &|k| env_map.get(k).cloned(), &|_| false));

        // 3. Linux + theme_dir 存在 + OMARCHY_PATH 非空 → true；Windows 非强制 → false
        env_map.remove("BUDDY_SWITCH_OMARCHY");
        env_map.remove("MAGPIE_OMARCHY");
        env_map.insert("OMARCHY_PATH".to_string(), "/usr/share/omarchy".to_string());
        assert!(detect_with(true, &|k| env_map.get(k).cloned(), &|_| false));
        assert!(!detect_with(false, &|k| env_map.get(k).cloned(), &|_| true));

        // 4. 默认路径查找（XDG_STATE_HOME）
        let home = dir.parent().unwrap().join("fake-home");
        let theme_xdg = home.join("xdgstate").join("omarchy").join("current").join("theme");
        std::fs::create_dir_all(&theme_xdg).unwrap();
        std::fs::write(theme_xdg.join("colors.toml"), "background=\"#101010\"\n").unwrap();
        let mut env2 = HashMap::new();
        env2.insert("HOME".to_string(), home.to_string_lossy().to_string());
        env2.insert("XDG_STATE_HOME".to_string(), home.join("xdgstate").to_string_lossy().to_string());
        assert_eq!(theme_dir_with(&|k| env2.get(k).cloned()).unwrap(), theme_xdg);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn current_from_dir_reads_theme_json_contract() {
        let dir = std::env::temp_dir().join(format!("bs-omarchy-theme-{}", uuid::Uuid::new_v4()));
        let tdir = dir.join("theme");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join("colors.toml"), "mode = \"dark\"\nbackground = \"#101010\"\nforeground = \"#eeeeee\"\naccent = \"#10b981\"\n").unwrap();
        std::fs::write(tdir.join("shell.toml"), "font.base-size = 13\n").unwrap();
        std::fs::write(dir.join("theme.name"), "tokyo-night\n").unwrap();

        let th = current_from_dir(&tdir, "JetBrainsMono Nerd Font", 6, 2);
        assert_eq!(th.name, "tokyo-night");
        assert_eq!(th.mode, "dark");
        assert_eq!(th.stamp.len(), 16, "FNV-1a 64 位 hex 长度 16");
        assert!(th.vars.get("--bg").is_some());
        let j = serde_json::to_value(&th).unwrap();
        assert!(j.get("name").is_some() && j.get("mode").is_some() && j.get("stamp").is_some() && j.get("vars").is_some());
        assert_eq!(j["mode"], "dark");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_guards_cors_options_and_responses() {
        let lan: SocketAddr = "192.168.1.8:5555".parse().unwrap();
        let mut r_lan = Request::builder()
            .method("GET")
            .uri("/v1/magpie/omarchy")
            .header("host", "127.0.0.1:3425")
            .header("origin", "https://usemagpie.ai")
            .body(axum::body::Body::empty())
            .unwrap();
        r_lan.extensions_mut().insert(ConnectInfo(lan));
        let resp = omarchy_get_with(r_lan, true, Some(OmarchyTheme::default()));
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            resp.headers().get("access-control-allow-origin").unwrap(),
            "https://usemagpie.ai"
        );
    }

    #[tokio::test]
    async fn http_get_404_and_200_and_options() {
        use axum::body::to_bytes;
        let loop_addr: SocketAddr = "127.0.0.1:4444".parse().unwrap();
        let mk_req = |origin: &str| {
            let mut r = Request::builder()
                .method("GET")
                .uri("/v1/magpie/omarchy")
                .header("host", "127.0.0.1:3425")
                .body(axum::body::Body::empty())
                .unwrap();
            r.extensions_mut().insert(ConnectInfo(loop_addr));
            if !origin.is_empty() {
                r.headers_mut().insert(header::ORIGIN, HeaderValue::from_str(origin).unwrap());
            }
            r
        };

        let r404 = omarchy_get_with(mk_req("https://usemagpie.ai"), false, None);
        assert_eq!(r404.status(), StatusCode::NOT_FOUND);
        assert_eq!(r404.headers().get(header::CACHE_CONTROL).unwrap(), "no-store");
        assert_eq!(
            r404.headers().get("access-control-allow-origin").unwrap(),
            "https://usemagpie.ai"
        );

        let th = OmarchyTheme {
            name: "catppuccin".into(),
            mode: "dark".into(),
            stamp: "abc123".into(),
            vars: BTreeMap::from([("--bg".to_string(), "#11111b".to_string())]),
        };
        let r200 = omarchy_get_with(mk_req("https://www.usemagpie.ai"), true, Some(th));
        assert_eq!(r200.status(), StatusCode::OK);
        let bytes = to_bytes(r200.into_body(), 64 * 1024).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["name"], "catppuccin");
        assert_eq!(v["vars"]["--bg"], "#11111b");

        let r_opt = omarchy_options(mk_req("https://evil.example")).await;
        assert_eq!(r_opt.status(), StatusCode::NO_CONTENT);
        assert!(r_opt.headers().get("access-control-allow-origin").is_none());
        assert_eq!(
            r_opt.headers().get("access-control-allow-methods").unwrap(),
            "GET"
        );
    }
}
