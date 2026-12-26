//! dsh（DeepSeek Harness）三件联动处理器。
//!
//! 对齐 cc-switch `dsh_config.rs` 与 magpie `internal/agent/dsh.go`：
//! - **多 profile 补丁序列**：`~/.dsh/profiles/{web,desktop,headless,acp}/cordis.patch.yml`，
//!   web/desktop 首次创建，其余仅在目录已存在时写入；补丁为顶层 YAML 序列
//!   `[{id, name?, config.providers.<route>}]`，本工具路由挂在 `llm-pi-ai` 条目下。
//! - **凭据文件**：`~/.dsh/.credentials.yaml` 只动顶层 `refs` 映射（`apiKeyEnv 引用 → Key`），
//!   `records`（dsh 自有 grant store，含 OAuth access/refresh）逐行原样保留；另写
//!   `~/.dsh/.env` 同名引用（magpie `dsh.go:1431-1718` 的 `.env` + refs 双写口径）。
//! - **遮蔽校验**：home 级 `~/.dsh/cordis.patch.yml` 若已带非 null `llm-pi-ai` config，
//!   会遮蔽 profile 补丁里的 providers，拒绝接入（cc-switch `dsh_config.rs:681-697`）。
//!
//! 参考证据：cc-switch `dsh_config.rs:33-39,100-112,128-129,185-248,387-439,514-538,681-697,1305-1416`；
//! magpie `dsh.go:386-428,537-561,1431-1718,2053-2213,2552-2595`。
//!
//! 已知边界（见 `.tmp/v16-handoff/V4-DSH-FOLLOWUP.md`）：
//! - 补丁采用「子集解析 → 结构重排」而非字节级 splice：用户条目的键值/嵌套结构保留，
//!   但注释与原始缩进会被规范化（写入前整文件备份，可回滚）。
//! - 路由引用名沿用本工具自有 `BUDDY_SWITCH_DSH_KEY`（cc-switch 为 `CC_SWITCH_DSH_<ID>`、
//!   magpie 为 `MAGPIE_GATEWAY_KEY`），patch `apiKeyEnv` / `.credentials.yaml` refs / `.env` 三处同名。

use super::*;

use std::path::{Path, PathBuf};

const DSH_PI_ROW: &str = "llm-pi-ai";
const DSH_PROFILES: [&str; 4] = ["web", "desktop", "headless", "acp"];
/// 本网关在 dsh 凭据文件里的引用名（`apiKeyEnv` 指向它）。
/// cc-switch 口径为 `CC_SWITCH_DSH_<ID>`，magpie 为 `MAGPIE_GATEWAY_KEY`；本工具沿用自有
/// `BUDDY_SWITCH_*` 命名，verify 与落盘同口径。
const DSH_REF_KEY: &str = "BUDDY_SWITCH_DSH_KEY";
/// v17 前旧版桌面命令写入的路由名（现名 `buddy-switch`，见父模块 `MANAGED_ID`）。
const DSH_LEGACY_ROUTE: &str = "buddy";
/// v17 前旧版凭据 refs / `.env` 引用名（现名 `BUDDY_SWITCH_DSH_KEY`）。
const DSH_LEGACY_REF_KEY: &str = "BUDDY_SWITCH_API_KEY";
/// 旧 `buddy` 路由节点里的 `apiKeyEnv` 名（本机实测 web/headless/acp/multica 均为此值）。
/// 仅在检测到旧 `buddy` 路由时才把它的 refs/env 视为旧条目，避免误删用户同名自有 Key。
const DSH_LEGACY_ROUTE_APIKEY_ENV: &str = "BUDDY_API_KEY";

// ---------------------------------------------------------------------------
// 路径解析
// ---------------------------------------------------------------------------

/// dsh home 解析顺序：测试注入的 `base`（临时 home，最高优先，保证隔离）→
/// `DSH_HOME` 环境变量（cc-switch `dsh_config.rs:33-39`）→ `~/.dsh`。
pub(crate) fn dsh_home(base: Option<&Path>) -> PathBuf {
    if let Some(base) = base {
        return base.to_path_buf();
    }
    if let Some(v) = std::env::var_os("DSH_HOME") {
        if !v.is_empty() {
            return PathBuf::from(v);
        }
    }
    home_dir().join(".dsh")
}

fn home_patch(home: &Path) -> PathBuf {
    home.join("cordis.patch.yml")
}

fn credentials_path(home: &Path) -> PathBuf {
    home.join(".credentials.yaml")
}

fn env_path(home: &Path) -> PathBuf {
    home.join(".env")
}

pub(crate) fn profile_patch(home: &Path, profile: &str) -> PathBuf {
    home.join("profiles").join(profile).join("cordis.patch.yml")
}

/// 可写 profile：web/desktop 首次创建；headless/acp 仅在目录已存在时写。
///
/// 白名单**刻意不含 `multica` / `sdk` / `superagent` 等其它 dsh profile**：
/// 本机 2026-12-22 只读取证（`.tmp/v16-handoff/V4-DSH-FOLLOWUP.md` §profile 边界、
/// `docs/specs/AGENT-WIRING.md`「dsh 旧名迁移（v17）」）显示 `multica` 目录下同样存在
/// 旧 `buddy` 路由（`apiKeyEnv: BUDDY_API_KEY`），但它不属于本工具托管的四 profile 集合。
/// v17.2 产品裁决：**multica 不纳入旧条目清理白名单**——不代改、不删除，留给用户手动
/// 处理或后续产品轮；`cleanup_legacy_dsh` 只遍历本函数返回的 profile，multica 文件
/// 字节级不动（由 `agent_wiring.rs` 的 `dsh_cleanup_legacy_keeps_multica_profile_byte_unchanged`
/// 单测固化）。
pub(crate) fn writable_profiles(home: &Path) -> Vec<String> {
    DSH_PROFILES
        .iter()
        .copied()
        .filter(|name| {
            matches!(*name, "web" | "desktop") || home.join("profiles").join(name).is_dir()
        })
        .map(String::from)
        .collect()
}

// ---------------------------------------------------------------------------
// YAML 子集解析 / 渲染
//
// 仅覆盖 dsh 补丁实际形态：顶层序列 / 嵌套 map / 块序列（标量或 map）/ 行内 flow
// 集合 / 引号标量 / bool / null / 数字。dsh 自身会写出多行 plain / 引号标量（如长
// `descriptionEn` 折行）、行内 `#` 注释、浮点数（`creditMultiplier: 0.72`）和引号键
// （`"off": none`），解析时分别做折叠 / 剥离 / 浮点化 / 解包。不支持锚点、别名、YAML
// 标签（见 reject_complex）。
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct YLine {
    /// 行首空格数。
    indent: usize,
    /// 是否为 `- ` 序列项。
    item: bool,
    /// trim 后的整行（序列项保留 `- ` 前缀，解析时再剥）。
    text: String,
}

/// 拒绝锚点 / 别名 / 标签等复杂手改（对齐 cc-switch `dsh_config.rs:185-248`）。
/// 扫描时跳过引号内字符，避免把普通字符串里的 `*` / `&` 误判为 YAML 符号。
fn reject_complex(text: &str) -> Result<(), String> {
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut in_single = false;
        let mut in_double = false;
        for ch in trimmed.chars() {
            match ch {
                '\'' if !in_double => in_single = !in_single,
                '"' if !in_single => in_double = !in_double,
                '!' if !in_single && !in_double && trimmed.contains("!!") => {
                    return Err(format!("dsh 补丁第 {} 行含 YAML 标签，拒绝手改", idx + 1));
                }
                '&' if !in_single && !in_double => {
                    return Err(format!("dsh 补丁第 {} 行含 YAML 锚点，拒绝手改", idx + 1));
                }
                '*' if !in_single && !in_double => {
                    return Err(format!("dsh 补丁第 {} 行含 YAML 别名，拒绝手改", idx + 1));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn preprocess(text: &str) -> Vec<YLine> {
    text.lines()
        .filter_map(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return None;
            }
            let indent = raw.len() - raw.trim_start().len();
            let item = trimmed == "-" || trimmed.starts_with("- ");
            Some(YLine {
                indent,
                item,
                text: trimmed.to_string(),
            })
        })
        .collect()
}

/// 去掉行尾注释：引号外的 `#` 且位于行首或紧跟在空白之后才算注释（YAML 规则）。
/// 例：`name: 'dsh-connect-doubao' # dsh-market` → `name: 'dsh-connect-doubao' `。
fn strip_inline_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut prev_ws = true;
    for (idx, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            prev_ws = ch.is_whitespace();
            continue;
        }
        if in_single {
            // 单引号里的 `''` 转义会连续翻转两次，净状态不变，不影响注释判定。
            if ch == '\'' {
                in_single = false;
            }
            prev_ws = ch.is_whitespace();
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' if prev_ws => return &line[..idx],
            _ => {}
        }
        prev_ws = ch.is_whitespace();
    }
    line
}

/// 从 `trimmed` 首字符的引号开始找配对的闭合引号，返回闭合引号的字节下标。
fn find_closing_quote(trimmed: &str, quote: char) -> Option<usize> {
    let mut iter = trimmed.char_indices();
    let (_, first) = iter.next()?;
    if first != quote {
        return None;
    }
    let mut chars = iter.peekable();
    while let Some((idx, ch)) = chars.next() {
        if quote == '"' {
            if ch == '\\' {
                chars.next();
                continue;
            }
            if ch == '"' {
                return Some(idx);
            }
        } else if ch == '\'' {
            if chars.peek().map(|(_, c)| *c) == Some('\'') {
                chars.next();
                continue;
            }
            return Some(idx);
        }
    }
    None
}

/// 标量以引号起始且到末尾仍未闭合时返回该引号；已闭合或非引号标量返回 `None`。
fn scalar_quote_open(s: &str) -> Option<char> {
    let quote = s.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    find_closing_quote(s, quote).is_none().then_some(quote)
}

/// 整段恰为一个引号标量时解包：双引号反转义 `\\ \" \n \r \t \0 \/`，单引号 `'' → '`。
/// 不是完整引号标量（未闭合 / 尾部还有内容）时返回 `None`，调用方按 plain 标量处理。
fn unquote_scalar(trimmed: &str) -> Option<String> {
    let quote = trimmed.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let end = find_closing_quote(trimmed, quote)?;
    if end + quote.len_utf8() != trimmed.len() {
        return None;
    }
    let inner = &trimmed[quote.len_utf8()..end];
    if quote == '\'' {
        return Some(inner.replace("''", "'"));
    }
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    Some(out)
}

/// map 键解包：`"off"` → `off`。dsh 补丁里确有引号键（`reasoningEfforts."off": none`），
/// 不去引号会让 `entry.get("off")` 之类的读取对不上，写回时也会带引号重排。
fn parse_key(raw: &str) -> String {
    let trimmed = raw.trim();
    unquote_scalar(trimmed).unwrap_or_else(|| trimmed.to_string())
}

/// 拆分 `key: value`（冒号后须为空白或行尾；引号内冒号忽略）。
fn split_kv(line: &str) -> Result<(String, String), String> {
    let chars: Vec<char> = line.chars().collect();
    let mut in_single = false;
    let mut in_double = false;
    for (i, ch) in chars.iter().enumerate() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            ':' if !in_single && !in_double => {
                let next = chars.get(i + 1).copied();
                if next.is_none() || next == Some(' ') || next == Some('\t') {
                    let key = parse_key(line[..i].trim());
                    let value = line[i + 1..].trim().to_string();
                    if key.is_empty() {
                        return Err("YAML 键为空".to_string());
                    }
                    return Ok((key, value));
                }
            }
            _ => {}
        }
    }
    Err(format!("无法解析 YAML 键值行：{line}"))
}

/// 仅接受十进制浮点写法（`0.72` / `1.2e-3` / `.5`），不把 `inf` / `nan` / 十六进制等
/// Rust `f64::from_str` 额外接受的文本误转成数字。
fn parse_yaml_float(s: &str) -> Option<f64> {
    if !s.contains(['.', 'e', 'E']) {
        return None;
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E'))
    {
        return None;
    }
    s.parse::<f64>().ok().filter(|f| f.is_finite())
}

fn parse_scalar(raw: &str) -> Value {
    let trimmed = raw.trim();
    if let Some(text) = unquote_scalar(trimmed) {
        // 引号标量一律按字符串（不做 bool/数字转换）。
        return Value::String(text);
    }
    match trimmed {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        "null" | "~" => Value::Null,
        _ => {
            if let Ok(n) = trimmed.parse::<i64>() {
                return Value::Number(n.into());
            }
            if let Ok(n) = trimmed.parse::<u64>() {
                return Value::Number(n.into());
            }
            if let Some(f) = parse_yaml_float(trimmed) {
                if let Some(n) = serde_json::Number::from_f64(f) {
                    return Value::Number(n);
                }
            }
            Value::String(trimmed.to_string())
        }
    }
}

fn parse_scalar_or_flow(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        parse_flow(trimmed)
    } else {
        Ok(parse_scalar(trimmed))
    }
}

/// 行内 flow 集合解析（`{a: b, c: [1, 2]}` / `['x', 'y']`），仅用于用户既有文件的结构保留。
fn parse_flow(input: &str) -> Result<Value, String> {
    let mut parser = FlowParser {
        chars: input.chars().collect(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos != parser.chars.len() {
        return Err("flow 集合尾部存在多余字符".to_string());
    }
    Ok(value)
}

struct FlowParser {
    chars: Vec<char>,
    pos: usize,
}

impl FlowParser {
    fn skip_ws(&mut self) {
        while self.pos < self.chars.len() && matches!(self.chars[self.pos], ' ' | '\t' | '\n' | '\r') {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<Value, String> {
        self.skip_ws();
        match self.peek() {
            Some('{') => self.parse_map(),
            Some('[') => self.parse_seq(),
            Some('"') | Some('\'') => Ok(Value::String(self.parse_quoted()?)),
            Some(_) => Ok(Value::String(self.parse_bare())),
            None => Err("flow 值为空".to_string()),
        }
    }

    fn parse_map(&mut self) -> Result<Value, String> {
        self.pos += 1; // '{'
        let mut map = Map::new();
        self.skip_ws();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Ok(Value::Object(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_bare_or_quoted()?;
            self.skip_ws();
            if self.peek() != Some(':') {
                return Err("flow map 缺少 ':'".to_string());
            }
            self.pos += 1;
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.pos += 1;
                    continue;
                }
                Some('}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err("flow map 缺少 ',' 或 '}'".to_string()),
            }
        }
        Ok(Value::Object(map))
    }

    fn parse_seq(&mut self) -> Result<Value, String> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            let value = self.parse_value()?;
            items.push(value);
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.pos += 1;
                    continue;
                }
                Some(']') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err("flow seq 缺少 ',' 或 ']'".to_string()),
            }
        }
        Ok(Value::Array(items))
    }

    fn parse_bare_or_quoted(&mut self) -> Result<String, String> {
        self.skip_ws();
        match self.peek() {
            Some('"') | Some('\'') => self.parse_quoted(),
            _ => Ok(self.parse_bare()),
        }
    }

    fn parse_quoted(&mut self) -> Result<String, String> {
        let quote = self.peek().ok_or_else(|| "引号字符串为空".to_string())?;
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.chars.len() {
            let ch = self.chars[self.pos];
            if ch == quote {
                self.pos += 1;
                return Ok(out);
            }
            if ch == '\\' && self.pos + 1 < self.chars.len() {
                let next = self.chars[self.pos + 1];
                out.push(match next {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    '"' => '"',
                    '\'' => '\'',
                    '\\' => '\\',
                    other => other,
                });
                self.pos += 2;
            } else {
                out.push(ch);
                self.pos += 1;
            }
        }
        Err("引号字符串未闭合".to_string())
    }

    fn parse_bare(&mut self) -> String {
        let start = self.pos;
        while self.pos < self.chars.len() {
            match self.chars[self.pos] {
                ',' | '}' | ']' | ':' | ' ' | '\t' | '\n' | '\r' => break,
                _ => self.pos += 1,
            }
        }
        self.chars[start..self.pos].iter().collect()
    }
}

struct YParser<'a> {
    lines: &'a [YLine],
    pos: usize,
}

impl<'a> YParser<'a> {
    fn parse_root(&mut self) -> Result<Value, String> {
        if self.lines.is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        let first = &self.lines[0];
        if first.item {
            return self.parse_seq(first.indent);
        }
        let t = first.text.as_str();
        if t.starts_with('[') || t.starts_with('{') {
            return parse_flow(t);
        }
        self.parse_map(first.indent)
    }

    /// 空值键的下一行是否构成其子块（map 子项缩进更深；块序列允许与键同列，
    /// 例如 `models:` 与 `- id:` 同缩进，YAML 合法）。
    fn child_block_present(next: &YLine, key_indent: usize) -> bool {
        next.indent > key_indent || (next.item && next.indent >= key_indent)
    }

    fn parse_block(&mut self, indent: usize) -> Result<Value, String> {
        if self.pos >= self.lines.len() {
            return Ok(Value::Null);
        }
        let line = &self.lines[self.pos];
        if line.indent < indent {
            return Ok(Value::Null);
        }
        if line.item && line.indent == indent {
            return self.parse_seq(indent);
        }
        if !line.item && line.indent == indent {
            return self.parse_map(indent);
        }
        if line.indent > indent {
            return self.parse_map(line.indent);
        }
        Ok(Value::Null)
    }

    /// 折叠多行标量续行（YAML 折叠规则：行间换行 → 单个空格，续行首尾空白去掉）。
    /// `base_indent` 为键所在列（`- key:` 取 `- ` 之后的内容列）。
    /// - 引号标量：读到配对的闭合引号为止，引号内的 `#` 不是注释；
    /// - plain 标量：非空值之后缩进更深的行都算续行，逐行剥离行尾注释；
    /// - flow 集合（`[...]` / `{...}`）不做跨行折叠，原样交给 `parse_flow`。
    fn fold_continuations(&mut self, raw: String, base_indent: usize) -> String {
        if raw.starts_with('{') || raw.starts_with('[') {
            return raw;
        }
        let quoted = raw.starts_with('"') || raw.starts_with('\'');
        if quoted && scalar_quote_open(&raw).is_none() {
            return raw; // 同一行已闭合
        }
        let mut out = raw;
        while let Some(line) = self.lines.get(self.pos) {
            if line.indent <= base_indent {
                break;
            }
            if quoted {
                out.push(' ');
                out.push_str(&line.text);
                self.pos += 1;
                if scalar_quote_open(&out).is_none() {
                    break;
                }
            } else {
                let piece = strip_inline_comment(&line.text).trim().to_string();
                self.pos += 1;
                if piece.is_empty() {
                    continue;
                }
                out.push(' ');
                out.push_str(&piece);
            }
        }
        out
    }

    /// 解析非空原始值：剥行尾注释 → 折叠多行续行 → 标量或 flow 集合。
    fn parse_value_text(&mut self, raw: &str, base_indent: usize) -> Result<Value, String> {
        let cleaned = strip_inline_comment(raw).trim().to_string();
        let folded = self.fold_continuations(cleaned, base_indent);
        parse_scalar_or_flow(&folded)
    }

    fn parse_map(&mut self, indent: usize) -> Result<Value, String> {
        let mut map = Map::new();
        while self.pos < self.lines.len() {
            let line = &self.lines[self.pos];
            if line.indent < indent || line.item {
                break;
            }
            if line.indent > indent {
                // 防御性跳过异常深行（正常嵌套已由空值递归消费）。
                self.pos += 1;
                continue;
            }
            let (key, raw) = split_kv(&line.text)?;
            self.pos += 1;
            let value = if raw.is_empty() {
                if self.pos < self.lines.len()
                    && Self::child_block_present(&self.lines[self.pos], indent)
                {
                    self.parse_block(self.lines[self.pos].indent)?
                } else {
                    Value::Null
                }
            } else {
                self.parse_value_text(&raw, indent)?
            };
            map.insert(key, value);
        }
        Ok(Value::Object(map))
    }

    fn parse_seq(&mut self, indent: usize) -> Result<Value, String> {
        let mut items: Vec<Value> = Vec::new();
        while self.pos < self.lines.len() {
            let line = &self.lines[self.pos];
            if !line.item || line.indent != indent {
                break;
            }
            let rest = if line.text == "-" {
                String::new()
            } else {
                line.text[2..].trim().to_string()
            };
            self.pos += 1;

            if rest.is_empty() {
                if self.pos < self.lines.len()
                    && Self::child_block_present(&self.lines[self.pos], indent)
                {
                    items.push(self.parse_block(self.lines[self.pos].indent)?);
                } else {
                    items.push(Value::Null);
                }
                continue;
            }

            // 行内首个键值（`- id: x`）：作为 map 首键，后续同条目续行并入。
            if let Ok((first_key, first_raw)) = split_kv(&rest) {
                let content_indent = indent + 2;
                let mut map = Map::new();
                let first_value = if first_raw.is_empty() {
                    if self.pos < self.lines.len()
                        && Self::child_block_present(&self.lines[self.pos], content_indent)
                    {
                        self.parse_block(self.lines[self.pos].indent)?
                    } else {
                        Value::Null
                    }
                } else {
                    self.parse_value_text(&first_raw, content_indent)?
                };
                map.insert(first_key, first_value);

                while self.pos < self.lines.len() {
                    let (next_indent, next_text, next_item) = {
                        let next = &self.lines[self.pos];
                        (next.indent, next.text.clone(), next.item)
                    };
                    if next_indent <= indent {
                        break; // 下一个同级序列项或去缩进
                    }
                    if next_item && next_indent == indent {
                        break;
                    }
                    if next_indent < content_indent {
                        break;
                    }
                    if next_item {
                        // 嵌套序列项（如 `- insert:` 的值为序列），由空值递归处理；
                        // 走到这里说明首键值已被消费，防御性跳出避免吞行。
                        break;
                    }
                    let (key, raw) = split_kv(&next_text)?;
                    self.pos += 1;
                    let value = if raw.is_empty() {
                        if self.pos < self.lines.len()
                            && Self::child_block_present(&self.lines[self.pos], next_indent)
                        {
                            self.parse_block(self.lines[self.pos].indent)?
                        } else {
                            Value::Null
                        }
                    } else {
                        self.parse_value_text(&raw, next_indent)?
                    };
                    map.insert(key, value);
                }
                items.push(Value::Object(map));
            } else {
                // 标量序列项（`- text`，可折行）。
                items.push(self.parse_value_text(&rest, indent)?);
            }
        }
        Ok(Value::Array(items))
    }
}

/// 解析 dsh 补丁根序列（结构保留用户全部条目）。
pub(crate) fn parse_root_seq(text: &str) -> Result<Value, String> {
    reject_complex(text)?;
    let lines = preprocess(text);
    let mut parser = YParser { lines: &lines, pos: 0 };
    parser.parse_root()
}

// ---------------------------------------------------------------------------
// YAML 渲染（块样式；字符串按需加引号）
// ---------------------------------------------------------------------------

fn yaml_needs_quote(s: &str) -> bool {
    if s.is_empty() || s != s.trim() {
        return true;
    }
    let lower = s.trim().to_ascii_lowercase();
    if matches!(lower.as_str(), "true" | "false" | "null" | "~" | "yes" | "no" | "on" | "off") {
        return true;
    }
    if s.parse::<f64>().is_ok() {
        return true;
    }
    let first = s.chars().next().unwrap_or(' ');
    if matches!(
        first,
        '-' | '?' | ':' | '[' | ']' | '{' | '}' | '#' | '&' | '*' | '!' | '|' | '>' | '\'' | '"'
            | '%' | '@' | '`' | ','
    ) {
        return true;
    }
    if s.contains(": ") || s.ends_with(':') || s.contains(" #") || s.contains('\n') || s.contains('\t') {
        return true;
    }
    // `reject_complex` 会把引号外的 `&` / `*` / `!!` 当作锚点 / 别名 / 标签拒绝，
    // 字符串里含这些字符时须加引号，否则写回后下一次解析会被自己拒绝。
    if s.contains('&') || s.contains('*') || s.contains("!!") {
        return true;
    }
    s.chars().any(char::is_control)
}

/// map 键渲染：`off` / `true` / 含空白等键按标量规则加引号，其余原样。
fn yaml_key(key: &str) -> String {
    if yaml_needs_quote(key) {
        quote_yaml_string(key)
    } else {
        key.to_string()
    }
}

fn quote_yaml_string(s: &str) -> String {
    let escaped = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    format!("\"{escaped}\"")
}

fn yaml_scalar(value: &Value) -> String {
    match value {
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Null => "null".to_string(),
        Value::String(s) => {
            if yaml_needs_quote(s) {
                quote_yaml_string(s)
            } else {
                s.clone()
            }
        }
        Value::Array(_) | Value::Object(_) => serde_json::to_string(value).unwrap_or_default(),
    }
}

fn emit_map(map: &Map<String, Value>, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    for (key, value) in map {
        let key = yaml_key(key);
        match value {
            Value::Object(nested) if !nested.is_empty() => {
                out.push_str(&format!("{pad}{key}:\n"));
                emit_map(nested, indent + 2, out);
            }
            Value::Array(items) if !items.is_empty() => {
                out.push_str(&format!("{pad}{key}:\n"));
                emit_array(items, indent + 2, out);
            }
            Value::Object(_) => out.push_str(&format!("{pad}{key}: {{}}\n")),
            Value::Array(_) => out.push_str(&format!("{pad}{key}: []\n")),
            other => out.push_str(&format!("{pad}{key}: {}\n", yaml_scalar(other))),
        }
    }
}

fn emit_array(items: &[Value], indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    for item in items {
        match item {
            Value::Object(map) => {
                let mut first = true;
                for (key, value) in map {
                    let key = yaml_key(key);
                    let prefix = if first { "- " } else { "  " };
                    first = false;
                    let key_col = indent + 2;
                    match value {
                        Value::Object(nested) if !nested.is_empty() => {
                            out.push_str(&format!("{pad}{prefix}{key}:\n"));
                            emit_map(nested, key_col + 2, out);
                        }
                        Value::Array(children) if !children.is_empty() => {
                            out.push_str(&format!("{pad}{prefix}{key}:\n"));
                            emit_array(children, key_col + 2, out);
                        }
                        Value::Object(_) => {
                            out.push_str(&format!("{pad}{prefix}{key}: {{}}\n"))
                        }
                        Value::Array(_) => out.push_str(&format!("{pad}{prefix}{key}: []\n")),
                        other => out.push_str(&format!(
                            "{pad}{prefix}{key}: {}\n",
                            yaml_scalar(other)
                        )),
                    }
                }
            }
            other => out.push_str(&format!("{pad}- {}\n", yaml_scalar(other))),
        }
    }
}

pub(crate) fn emit_root_seq(entries: &[Value]) -> String {
    let mut out = String::new();
    emit_array(entries, 0, &mut out);
    out
}

// ---------------------------------------------------------------------------
// 模型 / 路由节点
// ---------------------------------------------------------------------------

fn model_value(model: &WiringModel) -> Value {
    let mut o = Map::new();
    o.insert("id".to_string(), json!(model.id));
    let name = if model.name.is_empty() {
        model.id.clone()
    } else {
        model.name.clone()
    };
    o.insert("name".to_string(), json!(name));
    if let Some(cw) = model.context_window {
        o.insert("contextWindow".to_string(), json!(cw));
    }
    if let Some(mt) = model.max_tokens {
        o.insert("maxTokens".to_string(), json!(mt));
    }
    if !model.input.is_empty() {
        o.insert(
            "input".to_string(),
            Value::Array(model.input.iter().map(|s| json!(s)).collect()),
        );
    }
    if let Some(re) = &model.reasoning_efforts {
        o.insert("reasoningEfforts".to_string(), re.clone());
    }
    Value::Object(o)
}

fn provider_node(desired: &WiringDesired) -> Value {
    // cc-switch `dsh_config.rs:1317-1321`：wire_api 映射到 dsh `api` 字段。
    let api = match desired.wire_api.as_str() {
        "responses" => "openai-responses",
        _ => "openai-completions",
    };
    let models: Vec<Value> = if desired.models.is_empty() {
        vec![model_value(&WiringModel {
            id: desired.model.clone(),
            name: desired.model.clone(),
            context_window: None,
            max_tokens: None,
            input: Vec::new(),
            reasoning_efforts: None,
        })]
    } else {
        desired.models.iter().map(model_value).collect()
    };
    let mut node = Map::new();
    node.insert("displayName".to_string(), json!(MANAGED_ID));
    node.insert("apiKeyEnv".to_string(), json!(DSH_REF_KEY));
    node.insert("api".to_string(), json!(api));
    node.insert("baseURL".to_string(), json!(desired.base_url));
    node.insert("models".to_string(), Value::Array(models));
    Value::Object(node)
}

fn entry_with_provider(route: &str, provider: &Value) -> Value {
    let mut providers = Map::new();
    providers.insert(route.to_string(), provider.clone());
    let mut config = Map::new();
    config.insert("providers".to_string(), Value::Object(providers));
    let mut entry = Map::new();
    entry.insert("id".to_string(), json!(DSH_PI_ROW));
    entry.insert("config".to_string(), Value::Object(config));
    Value::Object(entry)
}

/// 在补丁序列里 upsert `llm-pi-ai` 条目下的路由节点；其余条目结构保留。
fn upsert_provider(patch_text: &str, route: &str, provider: &Value) -> Result<String, String> {
    let mut entries = parse_root_seq(patch_text)?;
    let arr = entries
        .as_array_mut()
        .ok_or_else(|| write_failed(Path::new("cordis.patch.yml"), "dsh 补丁根级必须是序列"))?;

    let mut found = false;
    for entry in arr.iter_mut() {
        if entry.get("id").and_then(Value::as_str) == Some(DSH_PI_ROW) {
            found = true;
            let entry_obj = entry
                .as_object_mut()
                .ok_or_else(|| write_failed(Path::new("cordis.patch.yml"), "llm-pi-ai 条目结构异常"))?;
            let config = entry_obj
                .entry("config".to_string())
                .or_insert(Value::Object(Map::new()));
            let config_obj = config
                .as_object_mut()
                .ok_or_else(|| write_failed(Path::new("cordis.patch.yml"), "llm-pi-ai config 结构异常"))?;
            let providers = config_obj
                .entry("providers".to_string())
                .or_insert(Value::Object(Map::new()));
            let providers_obj = providers
                .as_object_mut()
                .ok_or_else(|| write_failed(Path::new("cordis.patch.yml"), "providers 结构异常"))?;
            providers_obj.insert(route.to_string(), provider.clone());
        }
    }
    if !found {
        arr.push(entry_with_provider(route, provider));
    }
    Ok(emit_root_seq(arr))
}

/// 从补丁序列剔除本工具路由；其它路由 / 条目保留。
/// 路由清空后顺带剪枝空 `providers` / `config` / 仅剩 `id`+`name` 的 `llm-pi-ai` 条目
/// （对齐 magpie `dsh.go:2081-2089` 的空壳清理）。
fn remove_provider(patch_text: &str, route: &str) -> Result<String, String> {
    let mut entries = parse_root_seq(patch_text)?;
    let arr = entries
        .as_array_mut()
        .ok_or_else(|| write_failed(Path::new("cordis.patch.yml"), "dsh 补丁根级必须是序列"))?;

    for entry in arr.iter_mut() {
        if entry.get("id").and_then(Value::as_str) != Some(DSH_PI_ROW) {
            continue;
        }
        if let Some(providers) = entry
            .get_mut("config")
            .and_then(|c| c.get_mut("providers"))
            .and_then(|p| p.as_object_mut())
        {
            providers.remove(route);
        }
    }

    let mut kept: Vec<Value> = Vec::with_capacity(arr.len());
    for mut entry in arr.drain(..) {
        let mut keep = true;
        if entry.get("id").and_then(Value::as_str) == Some(DSH_PI_ROW) {
            // 1) 空 providers 键移除。
            if let Some(config) = entry.get_mut("config").and_then(|c| c.as_object_mut()) {
                let providers_empty = config
                    .get("providers")
                    .map(|p| p.is_null() || p.as_object().is_some_and(|m| m.is_empty()))
                    .unwrap_or(true);
                if providers_empty {
                    config.remove("providers");
                }
            }
            // 2) 空 config 键移除。
            let config_empty = entry
                .get("config")
                .map(|c| c.is_null() || c.as_object().is_some_and(|m| m.is_empty()))
                .unwrap_or(true);
            if config_empty {
                if let Some(obj) = entry.as_object_mut() {
                    obj.remove("config");
                }
            }
            // 3) 仅剩 id / name 的 llm-pi-ai 空条目整体移除。
            let only_id_name = entry
                .as_object()
                .is_some_and(|m| m.keys().all(|k| k == "id" || k == "name"));
            if only_id_name {
                keep = false;
            }
        }
        if keep {
            kept.push(entry);
        }
    }
    Ok(emit_root_seq(&kept))
}

/// 提取补丁里本工具路由节点（供 verify 回读比对）。
pub(super) fn extract_provider(patch_text: &str, route: &str) -> Option<Value> {
    let entries = parse_root_seq(patch_text).ok()?;
    let arr = entries.as_array()?;
    for entry in arr {
        if entry.get("id").and_then(Value::as_str) == Some(DSH_PI_ROW) {
            return entry
                .get("config")
                .and_then(|c| c.get("providers"))
                .and_then(|p| p.get(route))
                .cloned();
        }
    }
    None
}

// ---------------------------------------------------------------------------
// v17 旧命名检测 / 迁移（旧 `buddy` 路由 + `BUDDY_SWITCH_API_KEY` refs/env）
//
// 产品决策（默认口径，见 docs/specs/AGENT-WIRING.md「dsh 旧名迁移」）：
// - 旧-only（旧条目在、新条目不在）：apply 写入新托管条目后**自动移除旧名**，
//   旧路由节点由新 `buddy-switch` 节点权威替换，旧 refs/env 行由新同名引用替换；
//   写前备份 / 失败回滚 / 幂等均复用既有链路，`records:` 与其它用户条目不动。
// - 新旧并存：**不删除 / 不覆盖旧条目**（无法判断旧条目是否被用户手动保留），
//   仅在 apply/plan/verify 报告 `legacy` 字段提示；显式清理走 [`cleanup_legacy_dsh`]。
// ---------------------------------------------------------------------------

/// 旧条目扫描结果（apply 自动迁移决策 + plan/verify 只读报告共用）。
#[derive(Default, Clone)]
struct LegacyScan {
    /// 检测到的旧路由条目（报告用）。
    routes: Vec<Value>,
    /// 检测到的旧 refs 条目（报告用）。
    refs: Vec<Value>,
    /// 检测到的旧 `.env` 条目（报告用）。
    env: Vec<Value>,
    /// 含旧路由的 profile（迁移决策用）。
    route_profiles: Vec<String>,
    /// 其中新路由也已存在的 profile（并存 → 不自动删）。
    route_new_present: Vec<String>,
    /// 旧 refs 键名（迁移决策用；仅 `BUDDY_SWITCH_API_KEY` 可自动迁移）。
    ref_keys: Vec<String>,
    /// 新 refs 键是否已存在（旧-only 判定）。
    ref_new_present: bool,
    /// 旧 env 键名。
    env_keys: Vec<String>,
    /// 新 env 键是否已存在。
    env_new_present: bool,
}

/// 旧 refs/env 键集合：`BUDDY_SWITCH_API_KEY` 为自有旧名，恒检测；
/// `BUDDY_API_KEY` 仅在同 home 存在旧 `buddy` 路由时纳入（旧路由 apiKeyEnv 口径），
/// 避免误删用户同名自有 Key。
fn legacy_credential_keys(has_legacy_route: bool) -> Vec<&'static str> {
    let mut keys = vec![DSH_LEGACY_REF_KEY];
    if has_legacy_route {
        keys.push(DSH_LEGACY_ROUTE_APIKEY_ENV);
    }
    keys
}

fn detect_legacy(home: &Path, profiles: &[String]) -> LegacyScan {
    let mut scan = LegacyScan::default();

    for profile in profiles {
        let path = profile_patch(home, profile);
        let Ok(existing) = read_existing(&path) else {
            continue;
        };
        if !existing.existed {
            continue;
        }
        let Some(legacy_node) = extract_provider(&existing.text, DSH_LEGACY_ROUTE) else {
            continue;
        };
        let new_present = extract_provider(&existing.text, MANAGED_ID).is_some();
        scan.route_profiles.push(profile.clone());
        if new_present {
            scan.route_new_present.push(profile.clone());
        }
        scan.routes.push(json!({
            "profile": profile,
            "route": DSH_LEGACY_ROUTE,
            "apiKeyEnv": legacy_node
                .get("apiKeyEnv")
                .and_then(Value::as_str)
                .unwrap_or(""),
            "newRoutePresent": new_present,
        }));
    }

    let cred = credentials_path(home);
    if let Ok(existing) = read_existing(&cred) {
        if existing.existed {
            scan.ref_new_present = extract_ref(&existing.text, DSH_REF_KEY).is_some();
            for key in legacy_credential_keys(!scan.route_profiles.is_empty()) {
                if let Some(value) = extract_ref(&existing.text, key) {
                    scan.ref_keys.push(key.to_string());
                    scan.refs.push(json!({
                        "slot": "credentials",
                        "key": key,
                        "newKeyPresent": scan.ref_new_present,
                        "valuePresent": !value.is_empty(),
                    }));
                }
            }
        }
    }

    let env = env_path(home);
    if let Ok(existing) = read_existing(&env) {
        if existing.existed {
            scan.env_new_present = extract_env(&existing.text, DSH_REF_KEY).is_some();
            for key in legacy_credential_keys(!scan.route_profiles.is_empty()) {
                if let Some(value) = extract_env(&existing.text, key) {
                    scan.env_keys.push(key.to_string());
                    scan.env.push(json!({
                        "slot": "env",
                        "key": key,
                        "newKeyPresent": scan.env_new_present,
                        "valuePresent": !value.is_empty(),
                    }));
                }
            }
        }
    }

    scan
}

/// 旧-only 路由：旧路由存在且新路由原本不存在 → apply 写入新节点后移除旧键。
fn route_auto_migrate(scan: &LegacyScan, profile: &str) -> bool {
    scan.route_profiles.iter().any(|p| p == profile)
        && !scan.route_new_present.iter().any(|p| p == profile)
}

/// 旧-only 自有 refs（`BUDDY_SWITCH_API_KEY`）：新 refs 不存在 → 写入新键后移除旧键。
fn ref_auto_migrate(scan: &LegacyScan) -> bool {
    scan.ref_keys.contains(&DSH_LEGACY_REF_KEY.to_string()) && !scan.ref_new_present
}

fn env_auto_migrate(scan: &LegacyScan) -> bool {
    scan.env_keys.contains(&DSH_LEGACY_REF_KEY.to_string()) && !scan.env_new_present
}

/// 组装 apply/plan/verify 报告里的 `legacy` 字段。
/// `migrated` 仅 apply 传入实际迁移清单；只读阶段传空清单。
fn legacy_report_json(
    scan: &LegacyScan,
    migrated_routes: &[String],
    migrated_ref: bool,
    migrated_env: bool,
) -> Value {
    let coexistence = !scan.route_new_present.is_empty()
        || (scan.ref_new_present && !scan.ref_keys.is_empty())
        || (scan.env_new_present && !scan.env_keys.is_empty());
    let detected = !scan.routes.is_empty() || !scan.refs.is_empty() || !scan.env.is_empty();
    let mut report = Map::new();
    report.insert("detected".to_string(), json!(detected));
    report.insert("routes".to_string(), Value::Array(scan.routes.clone()));
    report.insert("refs".to_string(), Value::Array(scan.refs.clone()));
    report.insert("env".to_string(), Value::Array(scan.env.clone()));
    report.insert("coexistence".to_string(), json!(coexistence));
    report.insert("cleanupAvailable".to_string(), json!(detected));
    report.insert(
        "migrated".to_string(),
        json!({
            "routes": migrated_routes,
            "refs": migrated_ref,
            "env": migrated_env,
        }),
    );
    if coexistence {
        report.insert(
            "hint".to_string(),
            json!("检测到旧条目与新条目并存：默认不删除用户旧条目；确认后可调用 agent_wiring_cleanup_legacy 显式清理"),
        );
    }
    Value::Object(report)
}

/// home 级补丁若已带非 null `llm-pi-ai` config，会遮蔽 profile 路由，拒绝接入。
/// 对齐 cc-switch `dsh_config.rs:688-691`：`entry["id"] == "llm-pi-ai" && !entry["config"].is_null()`。
fn reject_home_shadow(home: &Path) -> Result<(), String> {
    let path = home_patch(home);
    if !path.exists() {
        return Ok(());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| write_failed(&path, &e.to_string()))?;
    let entries = parse_root_seq(&text)?;
    if let Some(arr) = entries.as_array() {
        for entry in arr {
            if entry.get("id").and_then(Value::as_str) == Some(DSH_PI_ROW)
                && entry.get("config").map(|c| !c.is_null()).unwrap_or(false)
            {
                return Err(AppError::new(
                    ErrorCode::AgentWiringParseFailed,
                    "home 级 cordis.patch.yml 已带 llm-pi-ai config，会遮蔽 profile 补丁中的 providers；请先移除该 home 级配置后再接入",
                )
                .with("path", path.to_string_lossy().to_string())
                .to_wire());
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// `.credentials.yaml` refs 文本编辑（records 逐行原样保留）
// ---------------------------------------------------------------------------

/// 定位顶层 `refs:` 块（仅认列 0 的键，避免误匹配 records 内的同名嵌套键）。
fn refs_block_range(lines: &[&str]) -> Option<(usize, usize)> {
    let start = lines.iter().position(|l| {
        let indent = l.len() - l.trim_start().len();
        indent == 0 && {
            let t = l.trim();
            t == "refs:" || t.starts_with("refs:")
        }
    })?;
    let mut end = start + 1;
    while end < lines.len() {
        let t = lines[end].trim();
        if t.is_empty() || t.starts_with('#') {
            end += 1;
            continue;
        }
        if lines[end].len() - lines[end].trim_start().len() == 0 {
            break;
        }
        end += 1;
    }
    Some((start, end))
}

fn ref_key_of(line: &str) -> Option<&str> {
    let t = line.trim();
    let colon = t.find(':')?;
    let key = t[..colon].trim();
    if key.is_empty() {
        None
    } else {
        Some(key)
    }
}

fn upsert_refs(text: &str, key: &str, value: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let Some((start, end)) = refs_block_range(&lines) else {
        let mut out = text.trim_end().to_string();
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("refs:\n  {key}: {value}\n"));
        return out;
    };

    let key_idx: Option<usize> = ((start + 1)..end).find(|&j| ref_key_of(lines[j]) == Some(key));

    let mut out: Vec<String> = lines[..=start].iter().map(|s| s.to_string()).collect();
    match key_idx {
        Some(j) => {
            out.extend(lines[start + 1..j].iter().map(|s| s.to_string()));
            out.push(format!("  {key}: {value}"));
            out.extend(lines[j + 1..end].iter().map(|s| s.to_string()));
        }
        None => {
            out.push(format!("  {key}: {value}"));
            out.extend(lines[start + 1..end].iter().map(|s| s.to_string()));
        }
    }
    out.extend(lines[end..].iter().map(|s| s.to_string()));
    out.join("\n")
}

fn remove_ref(text: &str, key: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let Some((start, end)) = refs_block_range(&lines) else {
        return text.to_string();
    };
    let key_idx = (start + 1..end).find(|&j| ref_key_of(lines[j]) == Some(key));
    let Some(key_idx) = key_idx else {
        return text.to_string();
    };

    // 块内除目标键外是否还有有效条目（注释不计）；若清空则连 `refs:` 头一并移除。
    let remaining_entries = ((start + 1)..end).any(|j| {
        if j == key_idx {
            return false;
        }
        let t = lines[j].trim();
        !t.is_empty() && !t.starts_with('#')
    });

    let mut out: Vec<String> = Vec::new();
    for (j, line) in lines.iter().enumerate() {
        if j == key_idx {
            continue;
        }
        if !remaining_entries && j == start {
            continue;
        }
        out.push(line.to_string());
    }
    out.join("\n")
}

pub(super) fn extract_ref(text: &str, key: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let (start, end) = refs_block_range(&lines)?;
    for line in &lines[(start + 1)..end] {
        if ref_key_of(line) == Some(key) {
            let t = line.trim();
            let colon = t.find(':')?;
            return Some(t[colon + 1..].trim().trim_matches('"').to_string());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// `.env` 文本编辑（兼容 `export KEY=...` 前缀）
// ---------------------------------------------------------------------------

fn env_key_of(line: &str) -> Option<&str> {
    let eq = line.find('=')?;
    let mut key = line[..eq].trim();
    if let Some(rest) = key.strip_prefix("export ") {
        key = rest.trim();
    }
    if key.is_empty() {
        None
    } else {
        Some(key)
    }
}

fn upsert_env(text: &str, key: &str, value: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in text.lines() {
        if env_key_of(line) == Some(key) {
            out.push(format!("{key}={value}"));
            replaced = true;
            continue;
        }
        out.push(line.to_string());
    }
    if !replaced {
        out.push(format!("{key}={value}"));
    }
    out.join("\n")
}

fn remove_env(text: &str, key: &str) -> String {
    text.lines()
        .filter(|line| env_key_of(line) != Some(key))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn extract_env(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        if env_key_of(line) == Some(key) {
            let eq = line.find('=')?;
            Some(line[eq + 1..].trim().to_string())
        } else {
            None
        }
    })
}

// ---------------------------------------------------------------------------
// 状态记录（复用父级 state / fingerprint 口径）
// ---------------------------------------------------------------------------

/// 状态托管映射：每个 profile 一个槽位 + credentials / env 两个引用槽位。
/// credentials / env 的期望值是本网关 Key 本身（verify 时与文件内引用值比对）。
fn managed_map_dsh(profiles: &[String], provider: &Value, key: &str) -> Value {
    let mut map = Map::new();
    for profile in profiles {
        map.insert(format!("profile:{profile}"), provider.clone());
    }
    map.insert("credentials".to_string(), json!({ DSH_REF_KEY: key }));
    map.insert("env".to_string(), json!({ DSH_REF_KEY: key }));
    Value::Object(map)
}

/// 多文件备份：四个 profile 补丁同名 `cordis.patch.yml`，按相对 home 的路径拼名消歧，
/// 避免同一时间戳目录内互相覆盖。
fn dsh_backup(
    spec: &AgentTargetSpec,
    base: Option<&Path>,
    path: &Path,
    original: &str,
) -> Result<String, String> {
    let home = dsh_home(base);
    let rel = path.strip_prefix(&home).unwrap_or(path);
    let safe_name = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("__");
    let dir = backups_dir(spec, base).join(utc_iso());
    std::fs::create_dir_all(&dir).map_err(|e| write_failed(&dir, &e.to_string()))?;
    let backup_path = dir.join(if safe_name.is_empty() {
        "config".to_string()
    } else {
        safe_name
    });
    atomic_write(&backup_path, original).map_err(|e| write_failed(&backup_path, &e.to_string()))?;
    Ok(dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default())
}

// ---------------------------------------------------------------------------
// apply / verify / restore / plan
// ---------------------------------------------------------------------------

pub(crate) fn apply_dsh(
    spec: &AgentTargetSpec,
    desired: &WiringDesired,
    base: Option<&Path>,
) -> Result<Value, String> {
    let home = dsh_home(base);
    reject_home_shadow(&home)?;
    let profiles = writable_profiles(&home);
    let provider = provider_node(desired);
    // v17：写前只读扫描旧 `buddy` 路由 / `BUDDY_SWITCH_API_KEY` refs/env，
    // 用于旧-only 自动迁移与并存报告（扫描不写任何文件）。
    let legacy = detect_legacy(&home, &profiles);

    let mut touched: Vec<(PathBuf, ExistingFile)> = Vec::new();
    let mut rendered: Vec<(PathBuf, String)> = Vec::new();
    let mut migrated_routes: Vec<String> = Vec::new();
    let mut migrated_ref = false;
    let mut migrated_env = false;

    // 1. 各可写 profile 补丁。
    for profile in &profiles {
        let path = profile_patch(&home, profile);
        let existing = read_existing(&path).map_err(|e| write_failed(&path, &e.to_string()))?;
        let mut body = if existing.existed {
            upsert_provider(&existing.text, MANAGED_ID, &provider)?
        } else {
            emit_root_seq(&[entry_with_provider(MANAGED_ID, &provider)])
        };
        // 旧-only：新节点写入后移除旧 `buddy` 路由键（新节点已权威替换其字段）；
        // 新旧并存时保留旧条目（产品决策：不替用户删，见模块头注释）。
        if route_auto_migrate(&legacy, profile) {
            body = remove_provider(&body, DSH_LEGACY_ROUTE)?;
            migrated_routes.push(profile.clone());
        }
        touched.push((path.clone(), existing));
        rendered.push((path, body));
    }

    // 2. 凭据 refs（records 不动）。
    let cred = credentials_path(&home);
    let cred_existing = read_existing(&cred).map_err(|e| write_failed(&cred, &e.to_string()))?;
    let mut cred_body = upsert_refs(&cred_existing.text, DSH_REF_KEY, &desired.key);
    if ref_auto_migrate(&legacy) {
        cred_body = remove_ref(&cred_body, DSH_LEGACY_REF_KEY);
        migrated_ref = true;
    }
    touched.push((cred.clone(), cred_existing));
    rendered.push((cred, cred_body));

    // 3. `.env` 同名引用。
    let env = env_path(&home);
    let env_existing = read_existing(&env).map_err(|e| write_failed(&env, &e.to_string()))?;
    let mut env_body = upsert_env(&env_existing.text, DSH_REF_KEY, &desired.key);
    if env_auto_migrate(&legacy) {
        env_body = remove_env(&env_body, DSH_LEGACY_REF_KEY);
        migrated_env = true;
    }
    touched.push((env.clone(), env_existing));
    rendered.push((env, env_body));

    // 凭据红线：只扫描本工具新生成的片段（profile 路由节点 + refs/env 行）。
    // `.credentials.yaml` 保留的 records 是 dsh 自有 OAuth grant 存储（含 access/refresh），
    // 属用户既有数据，不在本工具写入面内，不能对合并后的整文件做子串扫描。
    let authored = format!(
        "{}\n{DSH_REF_KEY}: {}\n{}={}",
        serde_json::to_string(&provider).unwrap_or_default(),
        desired.key,
        DSH_REF_KEY,
        desired.key
    );
    if let Some(leaked) = contains_credential_key(&authored) {
        return Err(AppError::new(
            ErrorCode::AgentWiringWriteFailed,
            format!("dsh 写入片段命中受保护凭据键 `{leaked}`，已中止"),
        )
        .to_wire());
    }

    // 备份（仅已存在文件；新文件失败时由回滚删除）。
    let mut backup_ids: Vec<String> = Vec::new();
    for (path, existing) in &touched {
        if existing.existed {
            backup_ids.push(dsh_backup(spec, base, path, &existing.text)?);
        }
    }

    let rollback_all = |touched: &[(PathBuf, ExistingFile)]| {
        for (path, existing) in touched {
            super::rollback(path, existing);
        }
    };

    // 写入 + 回读校验；失败逐文件还原原字节。
    for (path, text) in &rendered {
        if let Err(e) = ensure_parent(path) {
            rollback_all(&touched);
            return Err(e);
        }
        if let Err(e) = atomic_write(path, text) {
            rollback_all(&touched);
            return Err(write_failed(path, &e.to_string()));
        }
        let read_back = std::fs::read_to_string(path).map_err(|e| write_failed(path, &e.to_string()))?;
        let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let (ok, reason) = if file_name == ".credentials.yaml" {
            let ok = extract_ref(&read_back, DSH_REF_KEY).as_deref() == Some(desired.key.as_str());
            (ok, "refs 托管值回读不符".to_string())
        } else if file_name == ".env" {
            let ok = extract_env(&read_back, DSH_REF_KEY).as_deref() == Some(desired.key.as_str());
            (ok, ".env 托管值回读不符".to_string())
        } else if matches!(path.extension().and_then(|s| s.to_str()), Some("yml") | Some("yaml")) {
            let extracted = extract_provider(&read_back, MANAGED_ID);
            let ok = extracted
                .as_ref()
                .map(|node| desired_subset_matches(node, &provider))
                .unwrap_or(false);
            let reason = if extracted.is_none() {
                "回读未找到托管 provider 节点".to_string()
            } else {
                "provider 字段子集回读不符".to_string()
            };
            (ok, reason)
        } else {
            (true, String::new())
        };
        if !ok {
            rollback_all(&touched);
            return Err(write_failed(path, &format!("dsh 回读校验失败：{reason}")));
        }
    }

    let managed = managed_map_dsh(&profiles, &provider, &desired.key);
    let fingerprint = fingerprint_of(&managed);
    if let Err(reason) = save_state(spec, base, &fingerprint, &managed) {
        rollback_all(&touched);
        return Err(reason);
    }

    let primary = profiles
        .iter()
        .find_map(|p| {
            let path = profile_patch(&home, p);
            path.exists().then_some(path)
        })
        .or_else(|| profiles.first().map(|p| profile_patch(&home, p)))
        .unwrap_or_else(|| home_patch(&home));

    Ok(json!({
        "target": spec.id,
        "name": spec.name,
        "path": primary.to_string_lossy(),
        "changed": true,
        "backupId": backup_ids.first().cloned(),
        "fingerprint": fingerprint,
        "managedBlock": "providers",
        "legacy": legacy_report_json(&legacy, &migrated_routes, migrated_ref, migrated_env),
    }))
}

pub(crate) fn verify_dsh(
    spec: &AgentTargetSpec,
    base: Option<&Path>,
) -> Result<Value, String> {
    let home = dsh_home(base);
    let profiles = writable_profiles(&home);
    let state = load_state(spec, base);
    // v17：只读检测旧条目（不迁移、不删除），随状态报告返回供前端提示。
    let legacy = detect_legacy(&home, &profiles);

    let mut current_map: Map<String, Value> = Map::new();
    let mut parse_failed = false;
    let mut any_exists = false;

    for profile in &profiles {
        let path = profile_patch(&home, profile);
        let existing = read_existing(&path).map_err(|e| write_failed(&path, &e.to_string()))?;
        if !existing.existed {
            continue;
        }
        any_exists = true;
        match extract_provider(&existing.text, MANAGED_ID) {
            Some(node) => {
                current_map.insert(format!("profile:{profile}"), node);
            }
            None => {
                if parse_root_seq(&existing.text).is_err() {
                    parse_failed = true;
                }
            }
        }
    }

    let cred = credentials_path(&home);
    let cred_existing = read_existing(&cred).map_err(|e| write_failed(&cred, &e.to_string()))?;
    if cred_existing.existed {
        any_exists = true;
        if let Some(value) = extract_ref(&cred_existing.text, DSH_REF_KEY) {
            current_map.insert("credentials".to_string(), json!({ DSH_REF_KEY: value }));
        }
    }

    let env = env_path(&home);
    let env_existing = read_existing(&env).map_err(|e| write_failed(&env, &e.to_string()))?;
    if env_existing.existed {
        any_exists = true;
        if let Some(value) = extract_env(&env_existing.text, DSH_REF_KEY) {
            current_map.insert("env".to_string(), json!({ DSH_REF_KEY: value }));
        }
    }

    let stored_fingerprint = state
        .as_ref()
        .and_then(|s| s.get("fingerprint"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let applied_at = state.as_ref().and_then(|s| s.get("appliedAt")).cloned();

    let managed: Option<&Map<String, Value>> = state
        .as_ref()
        .and_then(|s| s.get("managed"))
        .and_then(|m| m.as_object());

    let status = if !any_exists {
        VerifyStatus::NotWired
    } else if parse_failed {
        VerifyStatus::ParseFailed
    } else {
        match managed {
            None => VerifyStatus::NotWired,
            Some(managed) => {
                let drifted = managed.iter().any(|(slot, desired_block)| {
                    let current = current_map.get(slot).cloned().unwrap_or(Value::Null);
                    !desired_subset_matches(&current, desired_block)
                });
                if drifted {
                    VerifyStatus::Drifted
                } else {
                    VerifyStatus::Wired
                }
            }
        }
    };

    let drift_entries = match status {
        VerifyStatus::Drifted => {
            let managed = state
                .as_ref()
                .and_then(|s| s.get("managed"))
                .cloned()
                .unwrap_or(Value::Null);
            let mut entries = Vec::new();
            if let Some(des_obj) = managed.as_object() {
                for (slot, desired_block) in des_obj {
                    let current = current_map.get(slot).cloned().unwrap_or(Value::Null);
                    let mut slot_entries = diff_entries(&current, desired_block);
                    for entry in slot_entries.iter_mut() {
                        entry["slot"] = json!(slot);
                    }
                    entries.append(&mut slot_entries);
                }
            }
            entries
        }
        _ => Vec::new(),
    };

    let primary = profiles
        .iter()
        .find_map(|p| {
            let path = profile_patch(&home, p);
            path.exists().then_some(path)
        })
        .or_else(|| profiles.first().map(|p| profile_patch(&home, p)))
        .unwrap_or_else(|| home_patch(&home));

    Ok(json!({
        "target": spec.id,
        "name": spec.name,
        "format": spec.format.as_str(),
        "path": primary.to_string_lossy(),
        "status": status.as_str(),
        "unsupported": false,
        "unsupportedReason": Value::Null,
        "fingerprint": stored_fingerprint,
        "appliedAt": applied_at,
        "driftEntries": drift_entries,
        "legacy": legacy_report_json(&legacy, &[], false, false),
    }))
}

pub(crate) fn restore_dsh(
    spec: &AgentTargetSpec,
    base: Option<&Path>,
) -> Result<Value, String> {
    let current = verify_dsh(spec, base)?;
    let status = current
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("not-wired");
    match status {
        "wired" | "drifted" => {}
        "parse-failed" => {
            return Err(AppError::new(
                ErrorCode::AgentWiringParseFailed,
                "dsh 配置文件解析失败，无法还原",
            )
            .to_wire());
        }
        _ => {
            return Err(AppError::new(
                ErrorCode::AgentWiringNotWired,
                format!("目标 {} 尚未接入，无需还原", spec.name),
            )
            .to_wire());
        }
    }

    let home = dsh_home(base);
    let profiles = writable_profiles(&home);
    let mut touched: Vec<(PathBuf, ExistingFile)> = Vec::new();
    let mut rendered: Vec<(PathBuf, String)> = Vec::new();

    // 仅重写确实含本工具路由的 profile；无路由文件保持原字节（避免注释/排版被规范化）。
    for profile in &profiles {
        let path = profile_patch(&home, profile);
        let existing = read_existing(&path).map_err(|e| write_failed(&path, &e.to_string()))?;
        if !existing.existed {
            continue;
        }
        if extract_provider(&existing.text, MANAGED_ID).is_none() {
            continue;
        }
        let body = remove_provider(&existing.text, MANAGED_ID)?;
        if body == existing.text {
            continue;
        }
        touched.push((path.clone(), existing));
        rendered.push((path, body));
    }

    let cred = credentials_path(&home);
    let cred_existing = read_existing(&cred).map_err(|e| write_failed(&cred, &e.to_string()))?;
    if cred_existing.existed && extract_ref(&cred_existing.text, DSH_REF_KEY).is_some() {
        let body = remove_ref(&cred_existing.text, DSH_REF_KEY);
        if body != cred_existing.text {
            touched.push((cred.clone(), cred_existing));
            rendered.push((cred, body));
        }
    }

    let env = env_path(&home);
    let env_existing = read_existing(&env).map_err(|e| write_failed(&env, &e.to_string()))?;
    if env_existing.existed && extract_env(&env_existing.text, DSH_REF_KEY).is_some() {
        let body = remove_env(&env_existing.text, DSH_REF_KEY);
        if body != env_existing.text {
            touched.push((env.clone(), env_existing));
            rendered.push((env, body));
        }
    }

    // 还原前同样备份（与通用 restore 口径一致）。
    for (path, existing) in &touched {
        dsh_backup(spec, base, path, &existing.text)?;
    }

    for (path, text) in &rendered {
        if let Err(e) = atomic_write(path, text) {
            for (p, existing) in &touched {
                super::rollback(p, existing);
            }
            return Err(write_failed(path, &e.to_string()));
        }
    }

    clear_state(spec, base);

    Ok(json!({
        "target": spec.id,
        "name": spec.name,
        "restored": true,
        "removed": rendered.len(),
    }))
}

/// 只读预检：按 profile / credentials / env 槽位计算改动条目，不写任何文件。
pub(crate) fn plan_dsh(
    spec: &AgentTargetSpec,
    desired: &WiringDesired,
    base: Option<&Path>,
) -> Result<Value, String> {
    let home = dsh_home(base);
    let profiles = writable_profiles(&home);
    let provider = provider_node(desired);
    // v17：预检只读报告旧条目（plan 不写文件，更不迁移）。
    let legacy = detect_legacy(&home, &profiles);

    let mut entries: Vec<Value> = Vec::new();
    let mut any_exists = false;
    let mut parse_ok = true;
    let mut any_changed = false;

    let mut push_slot = |slot: String, path: PathBuf, current: Value, desired_block: Value| {
        let mut slot_entries = diff_entries(&current, &desired_block);
        let changed = slot_entries
            .iter()
            .any(|e| e.get("state").and_then(Value::as_str) != Some("same"));
        if changed {
            any_changed = true;
        }
        for entry in &mut slot_entries {
            entry["slot"] = json!(slot);
            entry["path"] = json!(path.to_string_lossy());
        }
        entries.extend(slot_entries);
    };

    for profile in &profiles {
        let path = profile_patch(&home, profile);
        let existing = read_existing(&path).map_err(|e| write_failed(&path, &e.to_string()))?;
        let current = if existing.existed {
            any_exists = true;
            match extract_provider(&existing.text, MANAGED_ID) {
                Some(node) => node,
                None => {
                    if parse_root_seq(&existing.text).is_err() {
                        parse_ok = false;
                    }
                    Value::Null
                }
            }
        } else {
            Value::Null
        };
        push_slot(
            format!("profile:{profile}"),
            path,
            current,
            provider.clone(),
        );
    }

    let cred = credentials_path(&home);
    let cred_existing = read_existing(&cred).map_err(|e| write_failed(&cred, &e.to_string()))?;
    let cred_current = if cred_existing.existed {
        any_exists = true;
        extract_ref(&cred_existing.text, DSH_REF_KEY)
            .map(|v| json!({ DSH_REF_KEY: v }))
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    push_slot(
        "credentials".to_string(),
        cred,
        cred_current,
        json!({ DSH_REF_KEY: desired.key }),
    );

    let env = env_path(&home);
    let env_existing = read_existing(&env).map_err(|e| write_failed(&env, &e.to_string()))?;
    let env_current = if env_existing.existed {
        any_exists = true;
        extract_env(&env_existing.text, DSH_REF_KEY)
            .map(|v| json!({ DSH_REF_KEY: v }))
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    push_slot(
        "env".to_string(),
        env,
        env_current,
        json!({ DSH_REF_KEY: desired.key }),
    );

    let managed = managed_map_dsh(&profiles, &provider, &desired.key);
    let fingerprint = fingerprint_of(&managed);
    let primary = profiles
        .first()
        .map(|p| profile_patch(&home, p))
        .unwrap_or_else(|| home_patch(&home));

    Ok(json!({
        "target": spec.id,
        "name": spec.name,
        "format": spec.format.as_str(),
        "managedBlock": spec.managed_block,
        "path": primary.to_string_lossy(),
        "exists": any_exists,
        "parseOk": parse_ok,
        "entries": entries,
        "changed": any_changed,
        "fingerprint": fingerprint,
        "legacy": legacy_report_json(&legacy, &[], false, false),
    }))
}

/// 显式清理 dsh 旧命名条目（v17）：旧 `buddy` 路由 / `BUDDY_SWITCH_API_KEY` /
/// `BUDDY_API_KEY` refs 与 `.env` 引用。仅由 [`super::cleanup_legacy`] 在调用方显式请求时进入；
/// 默认 apply 不删并存旧条目。写前备份、回读校验、失败回滚；不触碰新托管条目与 `records:`。
pub(crate) fn cleanup_legacy_dsh(
    spec: &AgentTargetSpec,
    base: Option<&Path>,
    scope: super::LegacyCleanupScope,
) -> Result<Value, String> {
    let home = dsh_home(base);
    // 与 apply 同口径：home 级遮蔽配置存在时 fail-closed（清理也写 profile 补丁）。
    reject_home_shadow(&home)?;
    let profiles = writable_profiles(&home);

    let mut touched: Vec<(PathBuf, ExistingFile)> = Vec::new();
    let mut rendered: Vec<(PathBuf, String)> = Vec::new();
    let mut removed_routes: Vec<String> = Vec::new();
    let mut removed_refs: Vec<String> = Vec::new();
    let mut removed_env: Vec<String> = Vec::new();

    // 1. 旧 `buddy` 路由（仅可写 profile：web/desktop/headless/acp；
    //    multica/sdk/superagent 等不在 writable_profiles 白名单的目录一律不遍历、不改动）。
    if scope.routes {
        for profile in &profiles {
            let path = profile_patch(&home, profile);
            let existing = read_existing(&path).map_err(|e| write_failed(&path, &e.to_string()))?;
            if !existing.existed || extract_provider(&existing.text, DSH_LEGACY_ROUTE).is_none() {
                continue;
            }
            let body = remove_provider(&existing.text, DSH_LEGACY_ROUTE)?;
            if body == existing.text {
                continue;
            }
            removed_routes.push(profile.clone());
            touched.push((path.clone(), existing));
            rendered.push((path, body));
        }
    }

    // 2. 旧 refs（records 逐行保留；只删已知旧键）。
    if scope.refs {
        let cred = credentials_path(&home);
        let existing = read_existing(&cred).map_err(|e| write_failed(&cred, &e.to_string()))?;
        if existing.existed {
            let mut body = existing.text.clone();
            let mut removed: Vec<String> = Vec::new();
            for key in [DSH_LEGACY_REF_KEY, DSH_LEGACY_ROUTE_APIKEY_ENV] {
                if extract_ref(&body, key).is_some() {
                    body = remove_ref(&body, key);
                    removed.push(key.to_string());
                }
            }
            if !removed.is_empty() {
                removed_refs.extend(removed);
                touched.push((cred.clone(), existing));
                rendered.push((cred, body));
            }
        }
    }

    // 3. 旧 `.env` 引用。
    if scope.env {
        let env = env_path(&home);
        let existing = read_existing(&env).map_err(|e| write_failed(&env, &e.to_string()))?;
        if existing.existed {
            let mut body = existing.text.clone();
            let mut removed: Vec<String> = Vec::new();
            for key in [DSH_LEGACY_REF_KEY, DSH_LEGACY_ROUTE_APIKEY_ENV] {
                if extract_env(&body, key).is_some() {
                    body = remove_env(&body, key);
                    removed.push(key.to_string());
                }
            }
            if !removed.is_empty() {
                removed_env.extend(removed);
                touched.push((env.clone(), existing));
                rendered.push((env, body));
            }
        }
    }

    // 无旧条目：幂等成功，不写任何文件。
    if rendered.is_empty() {
        return Ok(json!({
            "target": spec.id,
            "name": spec.name,
            "cleaned": true,
            "removed": { "routes": [], "refs": [], "env": [] },
            "removedCount": 0,
        }));
    }

    // 写前备份（与 restore 同口径）。
    for (path, existing) in &touched {
        dsh_backup(spec, base, path, &existing.text)?;
    }

    let rollback_all = |touched: &[(PathBuf, ExistingFile)]| {
        for (path, existing) in touched {
            super::rollback(path, existing);
        }
    };

    for (path, text) in &rendered {
        if let Err(e) = ensure_parent(path) {
            rollback_all(&touched);
            return Err(e);
        }
        if let Err(e) = atomic_write(path, text) {
            rollback_all(&touched);
            return Err(write_failed(path, &e.to_string()));
        }
        let read_back = std::fs::read_to_string(path).map_err(|e| write_failed(path, &e.to_string()))?;
        let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let ok = if file_name == ".credentials.yaml" {
            [DSH_LEGACY_REF_KEY, DSH_LEGACY_ROUTE_APIKEY_ENV]
                .iter()
                .all(|key| extract_ref(&read_back, key).is_none())
        } else if file_name == ".env" {
            [DSH_LEGACY_REF_KEY, DSH_LEGACY_ROUTE_APIKEY_ENV]
                .iter()
                .all(|key| extract_env(&read_back, key).is_none())
        } else if matches!(path.extension().and_then(|s| s.to_str()), Some("yml") | Some("yaml")) {
            extract_provider(&read_back, DSH_LEGACY_ROUTE).is_none()
        } else {
            true
        };
        if !ok {
            rollback_all(&touched);
            return Err(write_failed(path, "dsh 旧条目清理回读校验失败：旧条目仍存在"));
        }
    }

    let removed_count = removed_routes.len() + removed_refs.len() + removed_env.len();
    Ok(json!({
        "target": spec.id,
        "name": spec.name,
        "cleaned": true,
        "removed": {
            "routes": removed_routes,
            "refs": removed_refs,
            "env": removed_env,
        },
        "removedCount": removed_count,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaml_multiline_scalars_fold_like_yaml() {
        let text = "\
- id: llm-pi-ai
  config:
    providers:
      workbuddy:
        models:
          - id: deep-model
            descriptionEn: Prioritizes depth and accuracy for complex analysis and
              high-stakes tasks
            descriptionEnQuoted: \"Alibaba's Qwen4-series flagship model: 2.4T sparse MoE
              architecture, natively multimodal, with a 1M-token context
              window.\"
            descriptionEnSingle: 'Kimi''s model wraps onto
              two lines'
          - id: next-model
            name: Next Model
        creditMultiplier: 0.72
        \"off\": none
        quickQuotaMode: off
        color: \"#009273\"
        name: 'dsh-connect-doubao' # dsh-market
";
        let doc = parse_root_seq(text).expect("多行标量补丁必须可解析");
        let cfg = &doc[0]["config"]["providers"]["workbuddy"];
        let model = &cfg["models"][0];
        assert_eq!(
            model["descriptionEn"],
            json!("Prioritizes depth and accuracy for complex analysis and high-stakes tasks")
        );
        assert_eq!(
            model["descriptionEnQuoted"],
            json!("Alibaba's Qwen4-series flagship model: 2.4T sparse MoE architecture, natively multimodal, with a 1M-token context window.")
        );
        assert_eq!(
            model["descriptionEnSingle"],
            json!("Kimi's model wraps onto two lines")
        );
        assert_eq!(cfg["models"][1]["id"], json!("next-model"));
        assert_eq!(model["id"], json!("deep-model"));
        // 浮点保持数字、引号键解包、引号标量类型不漂移、行内注释剥离。
        assert_eq!(cfg["creditMultiplier"].as_f64(), Some(0.72));
        assert_eq!(cfg["off"], json!("none"));
        assert_eq!(cfg["quickQuotaMode"], json!("off"));
        assert_eq!(cfg["color"], json!("#009273"));
        assert_eq!(cfg["name"], json!("dsh-connect-doubao"));

        // 写回 → 再解析 → 再写回：语义与文本均幂等。
        let emitted = emit_root_seq(doc.as_array().unwrap());
        assert!(emitted.contains("creditMultiplier: 0.72"), "{emitted}");
        assert!(emitted.contains("\"off\": none"), "{emitted}");
        let reparsed = parse_root_seq(&emitted).expect("写回产物必须可再解析");
        assert_eq!(reparsed, doc);
        let emitted_again = emit_root_seq(reparsed.as_array().unwrap());
        assert_eq!(emitted_again, emitted);
    }

    #[test]
    fn yaml_emitter_quotes_values_rejected_by_reject_complex() {
        let doc = json!([
            {"id": "x", "name": "R&D *team*", "note": "ends:", "off": "off"}
        ]);
        let emitted = emit_root_seq(doc.as_array().unwrap());
        assert!(emitted.contains("name: \"R&D *team*\""), "{emitted}");
        assert!(emitted.contains("note: \"ends:\""), "{emitted}");
        assert!(emitted.contains("\"off\": \"off\""), "{emitted}");
        let reparsed = parse_root_seq(&emitted).expect("写回产物不得被 reject_complex 拒绝");
        assert_eq!(reparsed, doc);
    }
}
