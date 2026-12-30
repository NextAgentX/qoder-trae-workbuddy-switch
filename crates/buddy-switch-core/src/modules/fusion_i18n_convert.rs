//! FP-25 i18n 词典规模与格式转换管线核心（主方案 `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md` COMP-29 内核）。
//!
//! 覆盖内容：
//! - 上游 `uilang` 语言选择语义（`Pick` / `zhTraditional` / `LC_*` 环境变量解析，原样移植 + 扩展 8 语入口）；
//! - 跨语法插值兼容：Go `fmt` 位置参数（`%s`/`%d`/`%v`/`%q`/`%f`、显式索引 `%[2]s`、flag/宽度/精度、`%%`）转换为命名占位符
//!   `{{argN}}`（i18next）与 `{argN}`（Magpie `t()`），并支持 `{name}` ↔ `{{name}}` 互转与占位符集合提取；
//! - 内联标签白名单安全渲染层：仅放行成对合法 `<b>`、`<code>` 以及干净 `href`（http/https 且 host 非空、无 userinfo）的 `<a>`，
//!   `<a>` 内禁止嵌套 `<a>`；其余一切 HTML（如 `<script>`、`<img onerror=...>`）一律 HTML 转义输出；占位符值默认 HTML 转义防注入；
//! - 离线词典编译与别名表（语义 key ↔ 英文原文 fallback alias），把上游 5 语与新增译文合并进本仓 8 语言目标集；
//! - 等价 CI 门禁内核：`i18n-keys`（键集合 parity / 缺失 / 多余）、占位符集合一致性、内联标签配对合法性及 `i18n-en-no-cjk`
//!   （上游精确 Unicode 区间，保留 `＋` U+FF0B 例外与上游 5 条 `ON_PURPOSE` 白名单原文）。
//!
//! 上游依据（固定 SHA `1161d7fa`）：
//! - `docs/translating.md`：`SRC_LOCALE=en` 英文原文即 key、`zh/zh-TW/ja/de/ko` 5 门词典、`{name}` 与 `<b>/<a href>/<code>`、Go 侧 `%s`/`%d`；
//! - `internal/uilang/uilang.go`：`Pick`、`zhTraditional`、`Env`；
//! - `internal/gui/assets/i18n.js`：`t(s, vars)`（`I18N[locale]?.[s] ?? s`，仅替换 `vars` 中存在的键）；
//! - `internal/gui/tests/i18n-en-no-cjk.test.cjs`：CJK 正则区间与 5 条 `ON_PURPOSE` 白名单。

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// 上游词典自带的 5 门非英语言（`docs/translating.md` `TGT_FILES`）。
pub const UPSTREAM_5_LOCALES: [&str; 5] = ["zh", "zh-TW", "ja", "de", "ko"];
/// 本仓目标 8 语言（COMP-29 验收指定：`zh, zh-TW, en, ja, de, ko, ru, tr`）。
pub const TARGET_8_LOCALES: [&str; 8] = ["zh", "zh-TW", "en", "ja", "de", "ko", "ru", "tr"];

/// 上游 `i18n-en-no-cjk.test.cjs` 中允许保留 CJK 原文的 5 个精确特例（逐字一致）。
pub const CJK_ON_PURPOSE_ALLOWLIST: [&str; 5] = [
    "Aa 0123 · 中文",
    "万 / 亿",
    "After the word passport, 护照 or パスポート",
    "A date after birthday, DOB, born or 生日; a date alone stays",
    "After S/N, Serial or 序列号",
];

// ============================================================================
// 1. uilang 语言选择原样移植（含目标 8 语扩展入口）
// ============================================================================

/// 上游 `zhTraditional`：传入已小写并把 `_` 换成 `-` 的系统 locale 标签。
pub fn zh_traditional(sys: &str) -> bool {
    for p in ["zh-tw", "zh-hk", "zh-mo", "zh-hant"] {
        if sys == p
            || sys.starts_with(&format!("{p}-"))
            || sys.starts_with(&format!("{p}."))
            || sys.starts_with(&format!("{p}@"))
        {
            return true;
        }
    }
    false
}

/// 上游 `uilang.Pick(pref, system)` 逐字语义（支持 6 种偏好语言；`system`/空/未知走系统回退，非中/日/德/韩回 `en`）。
pub fn uilang_pick(pref: &str, system_locale: &str) -> String {
    match pref {
        "en" | "zh" | "zh-TW" | "ja" | "de" | "ko" => return pref.to_string(),
        _ => {}
    }
    let sys = system_locale.to_ascii_lowercase().replace('_', "-");
    if zh_traditional(&sys) {
        "zh-TW".to_string()
    } else if sys.starts_with("zh") {
        "zh".to_string()
    } else if sys.starts_with("ja") {
        "ja".to_string()
    } else if sys.starts_with("de") {
        "de".to_string()
    } else if sys.starts_with("ko") {
        "ko".to_string()
    } else {
        "en".to_string()
    }
}

/// 扩展目标 8 语言的偏好解析（新增 `ru`/`tr` 显式偏好与系统语言映射，其余规则与上游 `Pick` 完全一致）。
pub fn buddy_pick_8(pref: &str, system_locale: &str) -> String {
    if TARGET_8_LOCALES.contains(&pref) {
        return pref.to_string();
    }
    if pref == "zh-Hant" || pref.starts_with("zh-TW") || pref.starts_with("zh-HK") {
        return "zh-TW".to_string();
    }
    let sys = system_locale.to_ascii_lowercase().replace('_', "-");
    if zh_traditional(&sys) {
        "zh-TW".to_string()
    } else if sys.starts_with("zh") {
        "zh".to_string()
    } else if sys.starts_with("ja") {
        "ja".to_string()
    } else if sys.starts_with("de") {
        "de".to_string()
    } else if sys.starts_with("ko") {
        "ko".to_string()
    } else if sys.starts_with("ru") {
        "ru".to_string()
    } else if sys.starts_with("tr") {
        "tr".to_string()
    } else {
        "en".to_string()
    }
}

/// 上游 `uilang.Env`：按 `LC_ALL`、`LC_MESSAGES`、`LANG`、`LANGUAGE` 顺序取第一个非空且非 `C`/`POSIX`/`C.*` 的值。
pub fn uilang_env_locale(lookup: &dyn Fn(&str) -> Option<String>) -> String {
    for k in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Some(v) = lookup(k) {
            if !v.is_empty() && v != "C" && v != "POSIX" && !v.starts_with("C.") {
                return v;
            }
        }
    }
    String::new()
}

// ============================================================================
// 2. 跨语法插值（Go fmt ↔ 命名占位符、`{name}` ↔ `{{name}}`）
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum I18nError {
    EmptyIndexDirective,
    IndexOutOfRange,
    StarWidthUnsupported,
    TrailingPercent,
    UnknownFormatVerb(char),
    InvalidFormatChar(char),
}

impl fmt::Display for I18nError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyIndexDirective => write!(f, "格式化占位符索引不能为空 `[]`"),
            Self::IndexOutOfRange => write!(f, "格式化参数索引必须为 1..=100000 的正整数"),
            Self::StarWidthUnsupported => write!(f, "不支持 `%*s`/`%.*f` 动态星号宽度，请改为固定宽度"),
            Self::TrailingPercent => write!(f, "字符串末尾存在未完成的 `%` 格式化指令"),
            Self::UnknownFormatVerb(c) => write!(f, "不支持的格式化动词 `%{c}`（支持 s/d/v/q/f）"),
            Self::InvalidFormatChar(c) => write!(f, "格式化指令含非法字符 `{c}`"),
        }
    }
}

impl std::error::Error for I18nError {}

/// 占位符绑定关系（把转换后模板里的 `argN` 映射回原始 Go 参数序号与动词）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotBinding {
    /// 转换后的命名槽位名，例如 `"arg1"`（1-based 与 Go `%[1]s` 对齐）。
    pub slot_name: String,
    /// 对应的 Go 参数序号（1-based）。
    pub go_arg_index: usize,
    /// 原始 Go 动词字符（`s`/`d`/`v`/`q`/`f`）。
    pub verb: char,
    /// 是否来自 `%q`（渲染时加双引号转义）。
    pub quoted: bool,
}

/// Go 格式化串转换为命名占位符模板后的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoTemplateConversion {
    /// 供 i18next 使用的双花括号模板（例如 `Hello {{arg1}}`）。
    pub i18next_text: String,
    /// 供 Magpie 风格 `t()` 使用的单花括号模板（例如 `Hello {arg1}`）。
    pub curly_text: String,
    /// 按首次出现顺序去重后的槽位绑定表。
    pub bindings: Vec<SlotBinding>,
}

fn is_valid_verb(c: char) -> bool {
    matches!(c, 's' | 'd' | 'v' | 'q' | 'f')
}

/// 把 Go `fmt` 格式串转成命名占位符模板（对齐 Go `fmt` 显式索引 `%[n]` 会重置后续未编号参数位置的规则）。
pub fn convert_go_fmt_to_slots(src: &str) -> Result<GoTemplateConversion, I18nError> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut i18next = String::with_capacity(src.len());
    let mut curly = String::with_capacity(src.len());
    let mut bindings: Vec<SlotBinding> = Vec::new();
    let mut seen_slots: BTreeMap<String, usize> = BTreeMap::new();
    // 下一个未显式指定参数将使用的 1-based 参数序号
    let mut next_arg: usize = 1;

    while i < chars.len() {
        if chars[i] != '%' {
            i18next.push(chars[i]);
            curly.push(chars[i]);
            i += 1;
            continue;
        }
        // 当前是 '%'
        i += 1;
        if i >= chars.len() {
            return Err(I18nError::TrailingPercent);
        }
        if chars[i] == '%' {
            // `%%` 是字面百分号，转换后不再需要 fmt 转义，保留单个 '%'
            i18next.push('%');
            curly.push('%');
            i += 1;
            continue;
        }

        let mut explicit_index: Option<usize> = None;
        // 解析前导 `[n]`
        if chars[i] == '[' {
            i += 1;
            let mut digits = String::new();
            while i < chars.len() && chars[i].is_ascii_digit() {
                digits.push(chars[i]);
                i += 1;
            }
            if digits.is_empty() {
                return Err(I18nError::EmptyIndexDirective);
            }
            if i >= chars.len() || chars[i] != ']' {
                return Err(I18nError::InvalidFormatChar(chars.get(i).copied().unwrap_or(' ')));
            }
            i += 1;
            let parsed: usize = digits.parse::<usize>().map_err(|_| I18nError::IndexOutOfRange)?;
            if parsed == 0 || parsed > 100_000 {
                return Err(I18nError::IndexOutOfRange);
            }
            explicit_index = Some(parsed);
        }

        // 解析 flags `+ - # 0`（刻意不把空格当 flag：UI 文案里的 `100% done` 几乎总是字面百分号+空格，
        // 保留空格 flag 会让未转义的裸 `%` 逃逸门禁。字面百分号必须写成 `%%`。）
        while i < chars.len() && matches!(chars[i], '+' | '-' | '#' | '0') {
            i += 1;
        }

        // 星号宽度检查
        if i < chars.len() && chars[i] == '*' {
            return Err(I18nError::StarWidthUnsupported);
        }
        // 数字宽度
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        // 可选精度 `.[digits]`
        if i < chars.len() && chars[i] == '.' {
            i += 1;
            if i < chars.len() && chars[i] == '*' {
                return Err(I18nError::StarWidthUnsupported);
            }
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
        }
        // Go fmt 允许把 `[n]` 放在宽度精度之后、动词之前（如 `%5[1]d`）
        if i < chars.len() && chars[i] == '[' {
            i += 1;
            let mut digits = String::new();
            while i < chars.len() && chars[i].is_ascii_digit() {
                digits.push(chars[i]);
                i += 1;
            }
            if digits.is_empty() {
                return Err(I18nError::EmptyIndexDirective);
            }
            if i >= chars.len() || chars[i] != ']' {
                return Err(I18nError::InvalidFormatChar(chars.get(i).copied().unwrap_or(' ')));
            }
            i += 1;
            let parsed: usize = digits.parse::<usize>().map_err(|_| I18nError::IndexOutOfRange)?;
            if parsed == 0 || parsed > 100_000 {
                return Err(I18nError::IndexOutOfRange);
            }
            explicit_index = Some(parsed);
        }

        if i >= chars.len() {
            return Err(I18nError::TrailingPercent);
        }
        let verb = chars[i];
        i += 1;
        if !is_valid_verb(verb) {
            return Err(I18nError::UnknownFormatVerb(verb));
        }

        let arg_index = match explicit_index {
            Some(idx) => {
                // Go fmt 语义：处理 [n] 后，后续未显式编号的动词从 n+1 开始
                next_arg = idx + 1;
                idx
            }
            None => {
                let cur = next_arg;
                next_arg += 1;
                cur
            }
        };
        let slot_name = format!("arg{arg_index}");
        if let Some(&existing_idx) = seen_slots.get(&slot_name) {
            // 同一槽位被以不同动词再次引用时保留第一次的动词语义，quoted 仅在显式 q 时取或
            if verb == 'q' {
                bindings[existing_idx].quoted = true;
            }
        } else {
            seen_slots.insert(slot_name.clone(), bindings.len());
            bindings.push(SlotBinding {
                slot_name: slot_name.clone(),
                go_arg_index: arg_index,
                verb,
                quoted: verb == 'q',
            });
        }

        i18next.push_str("{{");
        i18next.push_str(&slot_name);
        i18next.push_str("}}");
        curly.push('{');
        curly.push_str(&slot_name);
        curly.push('}');
    }

    Ok(GoTemplateConversion {
        i18next_text: i18next,
        curly_text: curly,
        bindings,
    })
}

fn is_placeholder_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.')
}

fn valid_placeholder_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 64
        && !name.starts_with('.')
        && name.chars().all(is_placeholder_name_char)
}

/// 把 `{name}` 转为 i18next `{{name}}`（已是 `{{name}}` 的不重复转换；JSON 等非标识符花括号原样保留）。
pub fn convert_curly_to_i18next(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut out = String::with_capacity(src.len());
    while i < chars.len() {
        if chars[i] == '{' {
            // 尝试 `{{name}}`
            if i + 1 < chars.len() && chars[i + 1] == '{' {
                if let Some(close) = find_double_close(&chars, i + 2) {
                    let inner: String = chars[i + 2..close].iter().collect();
                    if valid_placeholder_name(&inner) {
                        out.push_str("{{");
                        out.push_str(&inner);
                        out.push_str("}}");
                        i = close + 2;
                        continue;
                    }
                }
            }
            // 尝试单花括号 `{name}`
            if let Some(close) = find_single_close(&chars, i + 1) {
                let inner: String = chars[i + 1..close].iter().collect();
                if valid_placeholder_name(&inner) {
                    out.push_str("{{");
                    out.push_str(&inner);
                    out.push_str("}}");
                    i = close + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn find_double_close(chars: &[char], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 1 < chars.len() {
        if chars[i] == '{' {
            return None;
        }
        if chars[i] == '}' && chars[i + 1] == '}' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn find_single_close(chars: &[char], from: usize) -> Option<usize> {
    let mut i = from;
    while i < chars.len() {
        if chars[i] == '{' || chars[i] == '}' {
            return if chars[i] == '}' { Some(i) } else { None };
        }
        i += 1;
    }
    None
}

/// 把 i18next `{{name}}` 转回 `{name}`（已是 `{name}` 的保持不变）。
pub fn convert_i18next_to_curly(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut out = String::with_capacity(src.len());
    while i < chars.len() {
        if chars[i] == '{' && i + 1 < chars.len() && chars[i + 1] == '{' {
            if let Some(close) = find_double_close(&chars, i + 2) {
                let inner: String = chars[i + 2..close].iter().collect();
                if valid_placeholder_name(&inner) {
                    out.push('{');
                    out.push_str(&inner);
                    out.push('}');
                    i = close + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// 提取字符串中的命名占位符集合（`{name}` 与 `{{name}}` 统一归一为 `name`）。
pub fn extract_curly_placeholders(src: &str) -> BTreeSet<String> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = BTreeSet::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '{' {
            if i + 1 < chars.len() && chars[i + 1] == '{' {
                if let Some(close) = find_double_close(&chars, i + 2) {
                    let inner: String = chars[i + 2..close].iter().collect();
                    if valid_placeholder_name(&inner) {
                        out.insert(inner);
                        i = close + 2;
                        continue;
                    }
                }
            }
            if let Some(close) = find_single_close(&chars, i + 1) {
                let inner: String = chars[i + 1..close].iter().collect();
                if valid_placeholder_name(&inner) {
                    out.insert(inner);
                    i = close + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// 提取模板的语义占位符集合（自动把 Go `%` 指令转成 `argN` 后与 `{name}` 求并集）。
pub fn extract_slot_names(src: &str) -> Result<BTreeSet<String>, I18nError> {
    let mut set = extract_curly_placeholders(src);
    if src.contains('%') {
        // 只把真正含格式指令的 '%' 交给 Go 解析器；字符串若含孤立百分号由解析器明确报错，防止带病进词典。
        let conv = convert_go_fmt_to_slots(src)?;
        for b in conv.bindings {
            set.insert(b.slot_name);
        }
    }
    Ok(set)
}

/// 用命名变量映射填充模板中的 `{name}` / `{{name}}`（仅替换 `vars` 中存在的键——与上游 `i18n.js` `t()` 一致）。
pub fn substitute_named_plain(template: &str, vars: &BTreeMap<String, String>) -> String {
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0usize;
    let mut out = String::with_capacity(template.len());
    while i < chars.len() {
        if chars[i] == '{' {
            if i + 1 < chars.len() && chars[i + 1] == '{' {
                if let Some(close) = find_double_close(&chars, i + 2) {
                    let inner: String = chars[i + 2..close].iter().collect();
                    if valid_placeholder_name(&inner) {
                        if let Some(val) = vars.get(&inner) {
                            out.push_str(val);
                            i = close + 2;
                            continue;
                        }
                    }
                }
            }
            if let Some(close) = find_single_close(&chars, i + 1) {
                let inner: String = chars[i + 1..close].iter().collect();
                if valid_placeholder_name(&inner) {
                    if let Some(val) = vars.get(&inner) {
                        out.push_str(val);
                        i = close + 1;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// 用位置参数数组按 `SlotBinding` 渲染 Go 转换后的模板（支持不同语言调整语序，参数顺序仍按原始 Go 参数序号取）。
pub fn render_go_positional(
    conv: &GoTemplateConversion,
    positional_args: &[String],
    html_escape_values: bool,
) -> String {
    let mut vars = BTreeMap::new();
    for b in &conv.bindings {
        if b.go_arg_index >= 1 && b.go_arg_index <= positional_args.len() {
            let raw = &positional_args[b.go_arg_index - 1];
            let val = if b.quoted {
                format!("\"{raw}\"")
            } else {
                raw.clone()
            };
            vars.insert(b.slot_name.clone(), if html_escape_values { escape_html(&val) } else { val });
        }
    }
    if html_escape_values {
        // 模板本身由我们生成的 `{{argN}}` 组成，普通文本段需要原样保留：
        // 直接走安全渲染层（同时支持标签白名单与转义）。
        render_inline_message(&conv.i18next_text, &vars).safe_html
    } else {
        substitute_named_plain(&conv.i18next_text, &vars)
    }
}

// ============================================================================
// 3. 内联标签白名单安全渲染与合法性门禁
// ============================================================================

/// 安全 HTML 转义（`& < > " '` 全部转实体，绝不留可执行标签）。
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn escape_html_attr(s: &str) -> String {
    escape_html(s)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagValidationError {
    UnclosedTag(String),
    MismatchedCloseTag(String),
    NestedAnchorTag,
    UnsafeAnchorTag(String),
}

impl fmt::Display for TagValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnclosedTag(t) => write!(f, "内联标签未闭合：<{t}>"),
            Self::MismatchedCloseTag(t) => write!(f, "内联闭合标签与栈顶不匹配：</{t}>"),
            Self::NestedAnchorTag => write!(f, "HTML 不允许在 <a> 内嵌套 <a> 链接标签"),
            Self::UnsafeAnchorTag(why) => write!(f, "不安全的 <a> 标签：{why}"),
        }
    }
}

impl std::error::Error for TagValidationError {}

/// 解析 `<a ...>` 标签内部文本（不含 `<a` 与 `>` 的部分），返回合法的 `href` URL。
///
/// 严格仅允许单一 `href="..."` 或 `href='...'` 属性：一旦出现 `onclick`/`style`/`target` 等其它属性、未加引号或多余内容，返回 None。
pub fn parse_safe_anchor_href(after_a: &str) -> Option<String> {
    let mut s = after_a.trim();
    if !s.is_empty() && !after_a.starts_with(char::is_whitespace) {
        // `<ab>` 之类不是 `<a>` 标签（在调用处已保证紧跟 <a 后首个字符是空白或 >）
    }
    // 去掉属性名 `href`（大小写不敏感）
    if s.len() < 4 || !s[..4].eq_ignore_ascii_case("href") {
        return None;
    }
    s = s[4..].trim_start();
    if !s.starts_with('=') {
        return None;
    }
    s = s[1..].trim_start();
    let quote = s.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    s = &s[1..];
    let close_pos = s.find(quote)?;
    let url = &s[..close_pos];
    let remainder = s[close_pos + 1..].trim();
    if !remainder.is_empty() {
        return None; // 闭合引号后还有多余属性（如 onclick）
    }
    if !is_safe_http_url(url) {
        return None;
    }
    Some(url.to_string())
}

/// 校验 URL 是干净的 `http://` 或 `https://` 链接：无控制字符、无内嵌空白、authority 非空且不含 `@`（防 userinfo 钓鱼）。
pub fn is_safe_http_url(url: &str) -> bool {
    if url.is_empty() || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &url[8..]
    } else if lower.starts_with("http://") {
        &url[7..]
    } else {
        return false;
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    !authority.is_empty()
        && !authority.contains('@')
        && !authority.contains('\\')
        && !authority.starts_with('.')
}

/// 严格内联标签合法性检查（用于 CI parity 门禁）：
/// 仅检查 `<b>`、`</b>`、`<code>`、`<code>`、`<a ...>`、`</a>`；其它标签不在白名单内（渲染时会被转义），本函数对非白名单标签不压栈。
/// 若出现属性不干净的 `<a ...>`（例如带 onclick 或 href 非 http/https），作为 `UnsafeAnchorTag` 报错（CI 门禁要求词典作者写干净的 `<a href="...">`）。
pub fn validate_inline_tags(template: &str) -> Result<(), TagValidationError> {
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0usize;
    let mut stack: Vec<&'static str> = Vec::new();
    while i < chars.len() {
        if chars[i] != '<' {
            i += 1;
            continue;
        }
        let close = chars[i + 1..].iter().position(|&c| c == '>').map(|off| i + 1 + off);
        let Some(close) = close else {
            // 未闭合的 '<' 当普通文本，门禁放行（渲染会转义）
            break;
        };
        let inner: String = chars[i + 1..close].iter().collect();
        match classify_tag_inner(&inner) {
            TagClass::OpenB => {
                stack.push("b");
            }
            TagClass::CloseB => match stack.pop() {
                Some("b") => {}
                Some(other) => {
                    stack.push(other);
                    return Err(TagValidationError::MismatchedCloseTag("b".into()));
                }
                None => return Err(TagValidationError::MismatchedCloseTag("b".into())),
            },
            TagClass::OpenCode => stack.push("code"),
            TagClass::CloseCode => match stack.pop() {
                Some("code") => {}
                Some(other) => {
                    stack.push(other);
                    return Err(TagValidationError::MismatchedCloseTag("code".into()));
                }
                None => return Err(TagValidationError::MismatchedCloseTag("code".into())),
            },
            TagClass::OpenAnchor(after_a) => match parse_safe_anchor_href(&after_a) {
                Some(_) => {
                    if stack.contains(&"a") {
                        return Err(TagValidationError::NestedAnchorTag);
                    }
                    stack.push("a");
                }
                None => return Err(TagValidationError::UnsafeAnchorTag(inner)),
            },
            TagClass::CloseAnchor => match stack.pop() {
                Some("a") => {}
                Some(other) => {
                    stack.push(other);
                    return Err(TagValidationError::MismatchedCloseTag("a".into()));
                }
                None => return Err(TagValidationError::MismatchedCloseTag("a".into())),
            },
            TagClass::Other => {}
        }
        i = close + 1;
    }
    if let Some(top) = stack.last() {
        return Err(TagValidationError::UnclosedTag((*top).to_string()));
    }
    Ok(())
}

enum TagClass {
    OpenB,
    CloseB,
    OpenCode,
    CloseCode,
    OpenAnchor(String),
    CloseAnchor,
    Other,
}

fn classify_tag_inner(inner: &str) -> TagClass {
    if inner == "b" {
        TagClass::OpenB
    } else if inner == "/b" {
        TagClass::CloseB
    } else if inner == "code" {
        TagClass::OpenCode
    } else if inner == "/code" {
        TagClass::CloseCode
    } else if inner == "/a" {
        TagClass::CloseAnchor
    } else if inner == "a" {
        // `<a>` 无 href：在严格校验中视为 UnsafeAnchor；返回 OpenAnchor("") 由 parse_safe_anchor_href 拒掉
        TagClass::OpenAnchor(String::new())
    } else if inner.starts_with("a") && inner.len() > 1 {
        let after = inner[1..].to_string();
        if after.starts_with(char::is_whitespace) {
            TagClass::OpenAnchor(after)
        } else {
            TagClass::Other
        }
    } else {
        TagClass::Other
    }
}

/// 提取模板中白名单内联标签的出现序列（用于门禁比对源文与译文是否保留相同标签骨架）。
pub fn extract_allowed_tag_sequence(template: &str) -> Vec<String> {
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0usize;
    let mut out = Vec::new();
    while i < chars.len() {
        if chars[i] != '<' {
            i += 1;
            continue;
        }
        let close = chars[i + 1..].iter().position(|&c| c == '>').map(|off| i + 1 + off);
        let Some(close) = close else { break };
        let inner: String = chars[i + 1..close].iter().collect();
        match classify_tag_inner(&inner) {
            TagClass::OpenB => out.push("<b>".to_string()),
            TagClass::CloseB => out.push("</b>".to_string()),
            TagClass::OpenCode => out.push("<code>".to_string()),
            TagClass::CloseCode => out.push("</code>".to_string()),
            TagClass::OpenAnchor(after) => {
                if parse_safe_anchor_href(&after).is_some() {
                    out.push("<a>".to_string());
                }
            }
            TagClass::CloseAnchor => out.push("</a>".to_string()),
            TagClass::Other => {}
        }
        i = close + 1;
    }
    out
}

/// 安全渲染结果：同时提供可直接插入 DOM 的 `safe_html` 与用于 TUI/通知纯文本场景的 `plain_text`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedMessage {
    pub safe_html: String,
    pub plain_text: String,
}

#[derive(Clone)]
struct OpenTagFrame {
    name: &'static str,
    rendered: bool,
}

fn push_text_with_placeholders(
    text: &str,
    vars: &BTreeMap<String, String>,
    safe_html: &mut String,
    plain_text: &mut String,
) {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '{' {
            // 支持 {{name}} 与 {name}
            if i + 1 < chars.len() && chars[i + 1] == '{' {
                if let Some(close) = find_double_close(&chars, i + 2) {
                    let inner: String = chars[i + 2..close].iter().collect();
                    if valid_placeholder_name(&inner) {
                        if let Some(v) = vars.get(&inner) {
                            safe_html.push_str(&escape_html(v));
                            plain_text.push_str(v);
                            i = close + 2;
                            continue;
                        }
                    }
                }
            }
            if let Some(close) = find_single_close(&chars, i + 1) {
                let inner: String = chars[i + 1..close].iter().collect();
                if valid_placeholder_name(&inner) {
                    if let Some(v) = vars.get(&inner) {
                        safe_html.push_str(&escape_html(v));
                        plain_text.push_str(v);
                        i = close + 1;
                        continue;
                    }
                }
            }
        }
        let ch_str = chars[i].to_string();
        safe_html.push_str(&escape_html(&ch_str));
        plain_text.push(chars[i]);
        i += 1;
    }
}

/// 内联标签安全渲染器（COMP-29 子项 2 核心）：
/// - 白名单：`<b>`/`<code>`（配对成对渲染）与 `<a href="http(s)...">`（额外加 `rel="noopener noreferrer"`）；
/// - 被白名单接受但属性不干净的 `<a ...>`（如 `onclick` 或 `javascript:`）：标签本身不输出（连同配对 `</a>` 一起吞掉），只保留内部纯文本；
/// - 非白名单标签（`<script>`、`<img ...>`、`<div>`、`</script>` 等）：**全部 HTML 转义成可见文本**（绝不产生可执行 DOM 节点）；
/// - 文本与占位符值中的 `<`/`>`/`&`/引号全部转义；模板不闭合时在末尾自动闭合已输出的标签，保证输出 HTML 结构永远良构。
pub fn render_inline_message(template: &str, vars: &BTreeMap<String, String>) -> RenderedMessage {
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0usize;
    let mut safe_html = String::with_capacity(template.len());
    let mut plain_text = String::with_capacity(template.len());
    let mut stack: Vec<OpenTagFrame> = Vec::new();
    let mut text_buf = String::new();

    let flush_text = |buf: &mut String, sh: &mut String, pt: &mut String| {
        if !buf.is_empty() {
            push_text_with_placeholders(buf, vars, sh, pt);
            buf.clear();
        }
    };

    while i < chars.len() {
        if chars[i] != '<' {
            text_buf.push(chars[i]);
            i += 1;
            continue;
        }
        let close = chars[i + 1..].iter().position(|&c| c == '>').map(|off| i + 1 + off);
        let Some(close) = close else {
            text_buf.push('<');
            i += 1;
            continue;
        };
        let inner: String = chars[i + 1..close].iter().collect();
        let class = classify_tag_inner(&inner);
        // 非白名单标签一律作为普通文本转义，不改变标签栈
        if matches!(class, TagClass::Other) {
            text_buf.push_str(&chars[i..=close].iter().collect::<String>());
            i = close + 1;
            continue;
        }

        flush_text(&mut text_buf, &mut safe_html, &mut plain_text);
        match class {
            TagClass::OpenB => {
                stack.push(OpenTagFrame { name: "b", rendered: true });
                safe_html.push_str("<b>");
            }
            TagClass::OpenCode => {
                stack.push(OpenTagFrame { name: "code", rendered: true });
                safe_html.push_str("<code>");
            }
            TagClass::OpenAnchor(after) => match parse_safe_anchor_href(&after) {
                Some(url) if !stack.iter().any(|f| f.name == "a") => {
                    stack.push(OpenTagFrame { name: "a", rendered: true });
                    safe_html.push_str("<a href=\"");
                    safe_html.push_str(&escape_html_attr(&url));
                    safe_html.push_str("\" rel=\"noopener noreferrer\">");
                }
                _ => {
                    // href 不安全或嵌套 <a>：压入 rendered=false 标记帧，使其配对 </a> 同样不输出
                    stack.push(OpenTagFrame { name: "a", rendered: false });
                }
            },
            TagClass::CloseB | TagClass::CloseCode | TagClass::CloseAnchor => {
                let want = match class {
                    TagClass::CloseB => "b",
                    TagClass::CloseCode => "code",
                    _ => "a",
                };
                // 查找栈顶是否匹配；若不匹配，在栈中向上找到最近同名开标签，关闭其上方未闭合项（HTML 容错语义）
                if let Some(pos) = stack.iter().rposition(|f| f.name == want) {
                    while let Some(frame) = stack.pop() {
                        if frame.rendered {
                            safe_html.push_str("</");
                            safe_html.push_str(frame.name);
                            safe_html.push('>');
                        }
                        if frame.name == want && stack.len() == pos {
                            break;
                        }
                    }
                } else {
                    // 没有对应开标签的闭合标签：吞掉不输出（绝不吐出裸 </b> 等）
                }
            }
            TagClass::Other => {}
        }
        i = close + 1;
    }
    flush_text(&mut text_buf, &mut safe_html, &mut plain_text);
    // 关闭仍未闭合的已输出标签
    while let Some(frame) = stack.pop() {
        if frame.rendered {
            safe_html.push_str("</");
            safe_html.push_str(frame.name);
            safe_html.push('>');
        }
    }

    RenderedMessage { safe_html, plain_text }
}

// ============================================================================
// 4. 词典编译、英文 alias 映射与 8 语言 parity / CJK CI 门禁内核
// ============================================================================

/// 判断字符是否属于上游 `i18n-en-no-cjk.test.cjs` 的 CJK 正则命中范围：
/// `\p{Script=Han}|\p{Script=Hiragana}|\p{Script=Katakana}|\p{Script=Hangul}` 以及 `　-〿`、`-＊`、`，-／`、`：-？`。
/// **刻意不含 U+FF0B `＋`**（上游原注释说明全角加号是 Add 按钮符号，明确豁免）。
pub fn is_cjk_or_cjk_punct_char(c: char) -> bool {
    let u = c as u32;
    matches!(
        u,
        // CJK Radicals / Kangxi / Han 部首与扩展（覆盖 Script=Han 常见区段）
        0x2E80..=0x2FDF
        // CJK Symbols & Punctuation：`　` U+3000 到 `〿` U+303F（包含 `、` `。` `「` `」` 等）
        | 0x3000..=0x303F
        // Hiragana 平假名
        | 0x3040..=0x309F
        // Katakana 片假名及音标扩展
        | 0x30A0..=0x30FF
        | 0x31F0..=0x31FF
        // 半角片假名与半角韩文
        | 0xFF66..=0xFF9F
        | 0xFFA0..=0xFFDC
        // CJK Unified Ideographs Ext A / 基本区 / 兼容汉字
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF
        // 生僻字平面扩展区 B..G / 兼容补充
        | 0x20000..=0x2FA1F
        | 0x30000..=0x3134F
        // Hangul 韩文音节与字母区
        | 0x1100..=0x11FF
        | 0x3130..=0x318F
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7A3
        | 0xD7B0..=0xD7FF
        // 正则中三个全角标点区间：！-＊ (FF01..FF0A)、，-／ (FF0C..FF0F)、：-？ (FF1A..FF1F)
        | 0xFF01..=0xFF0A
        | 0xFF0C..=0xFF0F
        | 0xFF1A..=0xFF1F
    )
}

/// 英文 key/值是否符合上游 `i18n-en-no-cjk` 门禁（不含 CJK 字符；5 条例外白名单精确放行）。
pub fn is_english_free_of_cjk(s: &str) -> bool {
    if CJK_ON_PURPOSE_ALLOWLIST.contains(&s) {
        return true;
    }
    !s.chars().any(is_cjk_or_cjk_punct_char)
}

/// 由英文原文生成稳定、唯一、ASCII 安全的语义 key（`msg_<sha256前16hex>`），用于跨语言目录键名。
pub fn semantic_key_for_english(english: &str) -> String {
    let digest = Sha256::digest(english.as_bytes());
    let mut hex = String::with_capacity(32);
    for b in &digest[..8] {
        hex.push_str(&format!("{b:02x}"));
    }
    format!("msg_{hex}")
}

/// 离线词典编译输出：语义键 → 各语言译文映射、英文原文 fallback alias 映射以及英文原键 → 语义键反查。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompiledDictionaryBundle {
    /// 语义 key → （语言代码 → 译文字符串）。
    pub entries: BTreeMap<String, BTreeMap<String, String>>,
    /// 语义 key → 英文原文（保留上游英文 key 作为 fallback alias 映射表，兼容 Magpie `t(english)` 调用）。
    pub semantic_to_english_alias: BTreeMap<String, String>,
    /// 英文原文 → 语义 key 反查索引。
    pub english_to_semantic: BTreeMap<String, String>,
    /// 编译统计（上游 5 语提供的非空译文条数、补齐为英文占位 fallback 的条数）。
    pub translated_count: usize,
    pub fallback_english_count: usize,
}

/// 离线词典合并器：
/// - 以 `en_keys`（英文原文集合）为主键全集；
/// - `source_dicts` 为上游 5 语 JS 词典/Go 文案抽取后按语言代码分组的键值表（key 为英文原文，value 为译文）；
/// - `extra_dicts` 为后续补齐的译文表（如 `ru`/`tr`），优先级高于 `source_dicts`（允许用校对后的新译文覆盖上游初稿）；
/// - 输出 `target_locales`（默认 `zh, zh-TW, en, ja, de, ko, ru, tr` 8 语）的完整矩阵，`en` 语言值即英文原文本身；
///   非英语言缺失译文时暂时以英文原文回填并在统计中如实记录 `fallback_english_count`（由 parity 门禁决定是否允许回填通过）。
pub fn compile_dictionaries(
    en_keys: &BTreeSet<String>,
    source_dicts: &BTreeMap<String, BTreeMap<String, String>>,
    extra_dicts: &BTreeMap<String, BTreeMap<String, String>>,
    target_locales: &[&str],
) -> CompiledDictionaryBundle {
    let mut entries = BTreeMap::new();
    let mut sem_to_en = BTreeMap::new();
    let mut en_to_sem = BTreeMap::new();
    let mut translated_count = 0usize;
    let mut fallback_english_count = 0usize;

    for en in en_keys {
        let sem = semantic_key_for_english(en);
        en_to_sem.insert(en.clone(), sem.clone());
        sem_to_en.insert(sem.clone(), en.clone());
        let mut row = BTreeMap::new();
        for &loc in target_locales {
            if loc == "en" {
                row.insert("en".to_string(), en.clone());
                continue;
            }
            let found = extra_dicts
                .get(loc)
                .and_then(|m| m.get(en))
                .or_else(|| source_dicts.get(loc).and_then(|m| m.get(en)))
                .cloned();
            match found {
                Some(val) if !val.trim().is_empty() => {
                    row.insert(loc.to_string(), val);
                    translated_count += 1;
                }
                _ => {
                    row.insert(loc.to_string(), en.clone());
                    fallback_english_count += 1;
                }
            }
        }
        entries.insert(sem, row);
    }

    CompiledDictionaryBundle {
        entries,
        semantic_to_english_alias: sem_to_en,
        english_to_semantic: en_to_sem,
        translated_count,
        fallback_english_count,
    }
}

impl CompiledDictionaryBundle {
    /// 把语义键矩阵展开成「按语言分组的词典」（key = 英文原文 alias，value = 译文），便于 `t()` 兼容查找。
    pub fn as_english_keyed_locale_dicts(&self, target_locales: &[&str]) -> BTreeMap<String, BTreeMap<String, String>> {
        let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for loc in target_locales {
            out.insert((*loc).to_string(), BTreeMap::new());
        }
        for (sem, row) in &self.entries {
            let en = self.semantic_to_english_alias.get(sem).cloned().unwrap_or_default();
            for loc in target_locales {
                if let Some(v) = row.get(*loc) {
                    out.get_mut(*loc).unwrap().insert(en.clone(), v.clone());
                }
            }
        }
        out
    }

    /// 双语查词：先按语义键查目标语言，缺失时回退英文原文 alias 表；再按 `vars` 做占位符替换（纯文本）。
    pub fn lookup(&self, semantic_key: &str, locale: &str, vars: &BTreeMap<String, String>) -> String {
        let row = self.entries.get(semantic_key);
        let raw = row
            .and_then(|r| r.get(locale))
            .or_else(|| row.and_then(|r| r.get("en")))
            .cloned()
            .or_else(|| self.semantic_to_english_alias.get(semantic_key).cloned())
            .unwrap_or_else(|| semantic_key.to_string());
        substitute_named_plain(&raw, vars)
    }
}

/// Parity 门禁配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParityGateOptions {
    /// 是否要求所有目标语言覆盖 100% 英文 key（true = 严格全量 parity，false = 允许英文回填但记警告）。
    pub require_full_key_parity: bool,
    /// 是否禁止目标语言出现不在英文 key 集合里的多余/过期 key。
    pub forbid_extra_keys: bool,
    /// 是否检查源 key 与译文里的占位符集合一致（支持通过 `value_slot_map` 把译文的 `arg1` 映射回源槽名 `name`）。
    pub check_placeholders: bool,
    /// 是否检查源文与译文的内联标签序列一致且译文标签配对合法。
    pub check_inline_tags: bool,
    /// 是否检查英文 key 不含 CJK（上游 `i18n-en-no-cjk` 门禁）。
    pub check_en_no_cjk: bool,
    /// 译文槽名 → 源槽名 的显式重命名映射（例如把 Go `%s` 转出的 `arg1` 映射到 `{name}` 的 `name`）。
    pub value_slot_map: BTreeMap<String, String>,
}

impl Default for ParityGateOptions {
    fn default() -> Self {
        Self {
            require_full_key_parity: true,
            forbid_extra_keys: true,
            check_placeholders: true,
            check_inline_tags: true,
            check_en_no_cjk: true,
            value_slot_map: BTreeMap::new(),
        }
    }
}

/// 占位符不一致问题详情。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceholderIssue {
    pub locale: String,
    pub key: String,
    pub missing_slots: Vec<String>,
    pub extra_slots: Vec<String>,
}

/// 标签或渲染问题详情。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagIssue {
    pub locale: String,
    pub key: String,
    pub detail: String,
}

/// 多语言 parity 门禁报告。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParityReport {
    pub ok: bool,
    pub target_locales_count: usize,
    pub checked_entries: usize,
    pub missing_locales: Vec<String>,
    pub missing_keys_by_locale: BTreeMap<String, Vec<String>>,
    pub extra_keys_by_locale: BTreeMap<String, Vec<String>>,
    pub placeholder_issues: Vec<PlaceholderIssue>,
    pub tag_issues: Vec<TagIssue>,
    pub english_cjk_violations: Vec<String>,
}

fn extract_value_slots(src: &str, map: &BTreeMap<String, String>) -> Result<BTreeSet<String>, I18nError> {
    let raw = extract_slot_names(src)?;
    let mut out = BTreeSet::new();
    for s in raw {
        let target = map.get(&s).cloned().unwrap_or(s);
        out.insert(target);
    }
    Ok(out)
}

/// 对目标语言集合执行等价 CI 门禁（合并 `i18n-keys` 键 parity、`i18n-en-no-cjk` 英文无 CJK、占位符一致、内联标签配对四道门）。
pub fn run_i18n_parity_gate(
    en_keys: &BTreeSet<String>,
    locale_dicts: &BTreeMap<String, BTreeMap<String, String>>,
    target_locales: &[&str],
    options: &ParityGateOptions,
) -> ParityReport {
    let mut report = ParityReport {
        ok: true,
        target_locales_count: target_locales.len(),
        ..Default::default()
    };

    if options.check_en_no_cjk {
        for k in en_keys {
            if !is_english_free_of_cjk(k) {
                report.english_cjk_violations.push(k.clone());
            }
        }
        report.english_cjk_violations.sort();
    }

    for &loc in target_locales {
        let Some(dict) = locale_dicts.get(loc) else {
            report.missing_locales.push(loc.to_string());
            continue;
        };
        let mut missing = Vec::new();
        for k in en_keys {
            if !dict.contains_key(k) {
                missing.push(k.clone());
            }
        }
        if !missing.is_empty() {
            if options.require_full_key_parity {
                report.missing_keys_by_locale.insert(loc.to_string(), missing);
            } else {
                report.checked_entries += dict.len();
            }
        }
        if options.forbid_extra_keys {
            let extra: Vec<String> = dict.keys().filter(|k| !en_keys.contains(*k)).cloned().collect();
            if !extra.is_empty() {
                report.extra_keys_by_locale.insert(loc.to_string(), extra);
            }
        }

        for (key, val) in dict {
            report.checked_entries += 1;
            if options.check_placeholders {
                let src_slots = match extract_slot_names(key) {
                    Ok(s) => s,
                    Err(e) => {
                        report.tag_issues.push(TagIssue {
                            locale: loc.to_string(),
                            key: key.clone(),
                            detail: format!("源 key 含非法格式化指令：{e}"),
                        });
                        continue;
                    }
                };
                let val_slots = extract_value_slots(val, &options.value_slot_map).unwrap_or_default();
                if src_slots != val_slots {
                    let missing_slots: Vec<String> = src_slots.difference(&val_slots).cloned().collect();
                    let extra_slots: Vec<String> = val_slots.difference(&src_slots).cloned().collect();
                    report.placeholder_issues.push(PlaceholderIssue {
                        locale: loc.to_string(),
                        key: key.clone(),
                        missing_slots,
                        extra_slots,
                    });
                }
            }
            if options.check_inline_tags {
                if let Err(e) = validate_inline_tags(val) {
                    report.tag_issues.push(TagIssue {
                        locale: loc.to_string(),
                        key: key.clone(),
                        detail: format!("标签配对错误：{e}"),
                    });
                } else {
                    let src_tags = extract_allowed_tag_sequence(key);
                    let val_tags = extract_allowed_tag_sequence(val);
                    if src_tags != val_tags {
                        report.tag_issues.push(TagIssue {
                            locale: loc.to_string(),
                            key: key.clone(),
                            detail: format!("内联标签序列与源文不一致：源 {src_tags:?} vs 译文 {val_tags:?}"),
                        });
                    }
                }
            }
        }
    }

    let has_fatal = !report.missing_locales.is_empty()
        || !report.missing_keys_by_locale.is_empty()
        || !report.extra_keys_by_locale.is_empty()
        || !report.placeholder_issues.is_empty()
        || !report.tag_issues.is_empty()
        || !report.english_cjk_violations.is_empty();
    report.ok = !has_fatal;
    report
}

// ============================================================================
// 测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn bmap(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn uilang_pick_exact_upstream_rules() {
        assert_eq!(uilang_pick("zh-TW", "ja_JP.UTF-8"), "zh-TW");
        assert_eq!(uilang_pick("system", "zh_TW.UTF-8"), "zh-TW");
        assert_eq!(uilang_pick("system", "zh-Hant-HK"), "zh-TW");
        assert_eq!(uilang_pick("system", "zh_HK"), "zh-TW");
        assert_eq!(uilang_pick("system", "zh_Hans_CN.UTF-8"), "zh");
        assert_eq!(uilang_pick("system", "zh-CN"), "zh");
        assert_eq!(uilang_pick("system", "ja_JP"), "ja");
        assert_eq!(uilang_pick("system", "de-DE"), "de");
        assert_eq!(uilang_pick("system", "ko-KR"), "ko");
        assert_eq!(uilang_pick("system", "ru_RU.UTF-8"), "en", "上游 Pick 不含 ru，系统俄语回退 en");
        assert_eq!(buddy_pick_8("ru", "en-US"), "ru");
        assert_eq!(buddy_pick_8("system", "tr_TR.UTF-8"), "tr");
        assert_eq!(buddy_pick_8("system", "ru_RU.UTF-8"), "ru");
    }

    #[test]
    fn zh_traditional_boundary_rules() {
        assert!(zh_traditional("zh-tw"));
        assert!(zh_traditional("zh-tw-hant"));
        assert!(zh_traditional("zh-hant.tw"));
        assert!(zh_traditional("zh-hk@pinin"));
        assert!(!zh_traditional("zh-hans"));
        assert!(!zh_traditional("zh-twof"));
    }

    #[test]
    fn uilang_env_priority_and_c_locale_skip() {
        let env: HashMap<&str, &str> = [
            ("LC_ALL", "C.UTF-8"),
            ("LC_MESSAGES", "POSIX"),
            ("LANG", "de_DE.UTF-8"),
            ("LANGUAGE", "ja"),
        ]
        .into_iter()
        .collect();
        let got = uilang_env_locale(&|k| env.get(k).map(|s| s.to_string()));
        assert_eq!(got, "de_DE.UTF-8", "C.UTF-8 与 POSIX 必须跳过，选中 LANG=de_DE.UTF-8");
        let empty = HashMap::<String, String>::new();
        assert_eq!(uilang_env_locale(&|k| empty.get(k).cloned()), "");
    }

    #[test]
    fn cjk_ranges_match_upstream_and_keep_fullwidth_plus() {
        assert!(is_english_free_of_cjk("Add + settings"));
        assert!(is_english_free_of_cjk("＋"), "上游明确注释：全角加号 U+FF0B 是 Add 按钮符号，不在禁止区间");
        assert!(is_english_free_of_cjk("ＡＢ"), "全角英文字母不在禁止区间");
        assert!(!is_english_free_of_cjk("含中文"), "汉字应拦截");
        assert!(!is_english_free_of_cjk("ひらがな"), "平假名应拦截");
        assert!(!is_english_free_of_cjk("カタカナ"), "片假名应拦截");
        assert!(!is_english_free_of_cjk("한글"), "韩文音节应拦截");
        assert!(!is_english_free_of_cjk("foo「bar」"), "CJK 引号「」应拦截");
        assert!(!is_english_free_of_cjk("foo、bar"), "顿号应拦截");
        assert!(!is_english_free_of_cjk("foo，bar"), "全角逗号 U+FF0C 应拦截");
        assert!(!is_english_free_of_cjk("foo：bar"), "全角冒号 U+FF1A 应拦截");
        assert!(!is_english_free_of_cjk("foo！bar"), "全角叹号 U+FF01 应拦截");
        assert!(!is_english_free_of_cjk("foo！"), "全角感叹号 U+FF01 在 ！-＊ 区间内，应拦截");
        assert!(is_english_free_of_cjk("foo＋bar"), "U+FF0B 全角加号不在三段标点区间内，应放行");
    }

    #[test]
    fn cjk_on_purpose_allowlist_exact_five() {
        for s in CJK_ON_PURPOSE_ALLOWLIST {
            assert!(is_english_free_of_cjk(s), "白名单原文 {s} 应放行");
        }
        assert!(!is_english_free_of_cjk("万"), "只含单字万不在白名单中，仍应拦截");
        assert!(!is_english_free_of_cjk("Aa 0123 · 中文 extra"), "多一个字符的变体不应豁免");
    }

    #[test]
    fn go_fmt_basic_and_flags_precision_conversion() {
        let conv = convert_go_fmt_to_slots("Hello %s, you have %d new items (%.2f%%)").unwrap();
        assert_eq!(
            conv.i18next_text,
            "Hello {{arg1}}, you have {{arg2}} new items ({{arg3}}%)"
        );
        assert_eq!(
            conv.curly_text,
            "Hello {arg1}, you have {arg2} new items ({arg3}%)"
        );
        assert_eq!(conv.bindings.len(), 3);
        assert_eq!(conv.bindings[1].verb, 'd');
        assert_eq!(conv.bindings[2].verb, 'f');

        let flags = convert_go_fmt_to_slots("%+08.2f|%q|%v").unwrap();
        assert_eq!(flags.i18next_text, "{{arg1}}|{{arg2}}|{{arg3}}");
        assert!(flags.bindings[1].quoted, "%q 应标记 quoted=true");
    }

    #[test]
    fn go_fmt_explicit_index_go_semantics_and_positional_reorder() {
        // Go 规则：%[2]s 后未编号参数接着用第 3 个参数；随后 %[1]d 使下一个未编号参数回到第 2 个
        let conv = convert_go_fmt_to_slots("%[2]s before %[1]d after %s").unwrap();
        assert_eq!(
            conv.i18next_text,
            "{{arg2}} before {{arg1}} after {{arg2}}"
        );
        assert_eq!(conv.bindings.len(), 2, "arg2 重复引用只产生一个槽位绑定");
        // 验证占位渲染可按语言语序重排（日/德/俄语常见）：位置参数 [第1个="A", 第2个="B"]
        let args = vec!["first-value".to_string(), "second-value".to_string()];
        let rendered = render_go_positional(&conv, &args, false);
        assert_eq!(rendered, "second-value before first-value after second-value");
        assert_eq!(
            convert_go_fmt_to_slots("%5[2]d").unwrap().i18next_text,
            "{{arg2}}"
        );
    }

    #[test]
    fn go_fmt_rejects_invalid_or_star_width() {
        assert_eq!(convert_go_fmt_to_slots("%").unwrap_err(), I18nError::TrailingPercent);
        assert_eq!(convert_go_fmt_to_slots("%s %").unwrap_err(), I18nError::TrailingPercent);
        assert_eq!(convert_go_fmt_to_slots("%[0]s").unwrap_err(), I18nError::IndexOutOfRange);
        assert_eq!(convert_go_fmt_to_slots("%[999999]s").unwrap_err(), I18nError::IndexOutOfRange);
        assert_eq!(convert_go_fmt_to_slots("%[]s").unwrap_err(), I18nError::EmptyIndexDirective);
        assert_eq!(convert_go_fmt_to_slots("%*s").unwrap_err(), I18nError::StarWidthUnsupported);
        assert_eq!(convert_go_fmt_to_slots("%.*f").unwrap_err(), I18nError::StarWidthUnsupported);
        assert_eq!(convert_go_fmt_to_slots("%z").unwrap_err(), I18nError::UnknownFormatVerb('z'));
    }

    #[test]
    fn curly_and_i18next_conversion_preserves_json_and_double_braces() {
        assert_eq!(
            convert_curly_to_i18next("Hello {name}, {{already}} done. JSON: {\"a\": 1, \"k\": 2}"),
            "Hello {{name}}, {{already}} done. JSON: {\"a\": 1, \"k\": 2}"
        );
        assert_eq!(
            convert_i18next_to_curly("Hello {{name}}, {already}. JSON: {\"a\": 1}"),
            "Hello {name}, {already}. JSON: {\"a\": 1}"
        );
        let names = extract_curly_placeholders("Hi {name} and {{count_2}} and {{bad name with space}} and {x}");
        assert_eq!(names, bmap(&[("name", ""), ("count_2", ""), ("x", "")]).into_keys().collect::<BTreeSet<_>>());
        // 上游 t() 只替换 vars 里存在的键，缺失时保留占位符原样
        let out = substitute_named_plain("Hello {name}, count={{count}}, missing={nope}", &bmap(&[("name", "小明"), ("count", "3")]));
        assert_eq!(out, "Hello 小明, count=3, missing={nope}");
    }

    #[test]
    fn render_inline_safe_whitelisted_tags_and_placeholders() {
        let vars = bmap(&[("name", "世界"), ("cmd", "ls -la")]);
        let out = render_inline_message(
            "你好 <b>{name}</b>，运行 <code>{{cmd}}</code>，详情见 <a href=\"https://example.com/docs\">文档</a>",
            &vars,
        );
        assert_eq!(
            out.safe_html,
            "你好 <b>世界</b>，运行 <code>ls -la</code>，详情见 <a href=\"https://example.com/docs\" rel=\"noopener noreferrer\">文档</a>"
        );
        assert_eq!(out.plain_text, "你好 世界，运行 ls -la，详情见 文档");
    }

    #[test]
    fn render_inline_escapes_script_and_placeholder_xss_and_neutralizes_bad_anchor() {
        let vars = bmap(&[("name", "<script>alert(2)</script>")]);
        let out = render_inline_message(
            "User: <b>{name}</b> <script>alert(1)</script> <img src=x onerror=alert(3)>",
            &vars,
        );
        assert!(!out.safe_html.contains("<script>"), "渲染结果绝不能含可执行 <script> 标签：{}", out.safe_html);
        assert!(!out.safe_html.contains("<img"), "不能含未转义 <img> 标签");
        assert!(out.safe_html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(out.safe_html.contains("&lt;script&gt;alert(2)&lt;/script&gt;"), "占位符值里的脚本也必须转义");

        // javascript: scheme 的链接：标签与配对 </a> 都不输出，只留下纯文本，绝不输出 href="javascript:..."
        let js_out = render_inline_message("点 <a href=\"javascript:alert(9)\">这里</a> 查看", &BTreeMap::new());
        assert_eq!(js_out.safe_html, "点 这里 查看");
        assert!(!js_out.safe_html.contains("javascript:"));
        assert!(!js_out.safe_html.contains("<a"));

        // 带 onclick 额外属性的 <a> 被中和
        let click_out = render_inline_message("<a href=\"https://ok.com\" onclick=\"evil()\">链接</a>", &BTreeMap::new());
        assert_eq!(click_out.safe_html, "链接");
        assert!(!click_out.safe_html.contains("onclick"));

        // 用户凭据 userinfo 链接拒绝
        assert!(!is_safe_http_url("https://trusted.com@evil.com/"));
        assert!(is_safe_http_url("https://example.com/path?q=1"));
    }

    #[test]
    fn render_inline_handles_mismatched_or_unclosed_whitelist_tags_without_broken_html() {
        // 模板里开了 <b> 没关：末尾自动闭合
        let out1 = render_inline_message("<b>加粗 {x}", &bmap(&[("x", "字")]));
        assert_eq!(out1.safe_html, "<b>加粗 字</b>");
        // 错误交叉闭合 <b><code>x</b></code>：安全闭合不 panic，不含未配对的裸标签
        let out2 = render_inline_message("<b><code>x</b></code>", &BTreeMap::new());
        assert_eq!(out2.safe_html, "<b><code>x</code></b>");
        // 孤儿闭合标签不输出
        let out3 = render_inline_message("a</b>b", &BTreeMap::new());
        assert_eq!(out3.safe_html, "ab");
        // 严格校验函数能抓出这些不平衡（供 CI 门禁判红）
        assert!(validate_inline_tags("<b>加粗").is_err());
        assert!(validate_inline_tags("<b><code>x</b></code>").is_err());
        assert!(validate_inline_tags("a</b>b").is_err());
        assert!(validate_inline_tags("<a href=\"https://a.com\"><a href=\"https://b.com\">x</a></a>").is_err());
        assert!(validate_inline_tags("<a href=\"javascript:1\">x</a>").is_err());
        assert!(validate_inline_tags("<b>ok</b> and <code>ok</code> and <a href=\"https://a.com\">go</a>").is_ok());
    }

    #[test]
    fn semantic_keys_deterministic_and_collision_free() {
        let k1 = semantic_key_for_english("Hello {name}");
        let k2 = semantic_key_for_english("Hello {name}");
        let k3 = semantic_key_for_english("Hello {name}!");
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert!(k1.starts_with("msg_") && k1.len() == 4 + 16);
    }

    #[test]
    fn offline_compile_merges_5_upstream_into_8_targets_with_alias_and_parity() {
        let keys: BTreeSet<String> = [
            "Saved",
            "Hello {name}",
            "<b>Connected</b> via {provider}",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut source = BTreeMap::new();
        for loc in UPSTREAM_5_LOCALES {
            let val2 = match loc {
                "zh" => "你好 {name}",
                "zh-TW" => "你好 {name}",
                "ja" => "こんにちは {name}",
                "de" => "Hallo {name}",
                "ko" => "안녕하세요 {name}",
                _ => unreachable!(),
            };
            let val3 = match loc {
                "zh" => "<b>已连接</b>，经由 {provider}",
                "zh-TW" => "<b>已連線</b>，經由 {provider}",
                "ja" => "<b>接続済み</b> via {provider}",
                "de" => "<b>Verbunden</b> über {provider}",
                "ko" => "<b>연결됨</b> via {provider}",
                _ => unreachable!(),
            };
            source.insert(
                loc.to_string(),
                bmap(&[(keys.iter().next().unwrap().as_str(), "OK")]),
            );
            let mut m = source.remove(loc).unwrap();
            m.insert("Hello {name}".to_string(), val2.to_string());
            m.insert("<b>Connected</b> via {provider}".to_string(), val3.to_string());
            m.insert("Saved".to_string(), format!("Saved-{loc}"));
            source.insert(loc.to_string(), m);
        }
        let mut extra = BTreeMap::new();
        extra.insert("ru".to_string(), bmap(&[
            ("Saved", "Сохранено"),
            ("Hello {name}", "Привет {name}"),
            ("<b>Connected</b> via {provider}", "<b>Подключено</b> через {provider}"),
        ]));
        extra.insert("tr".to_string(), bmap(&[
            ("Saved", "Kaydedildi"),
            ("Hello {name}", "Merhaba {name}"),
            ("<b>Connected</b> via {provider}", "<b>Bağlandı</b> şununla: {provider}"),
        ]));

        let bundle = compile_dictionaries(&keys, &source, &extra, &TARGET_8_LOCALES);
        assert_eq!(bundle.entries.len(), 3);
        assert_eq!(bundle.translated_count, 3 * 7, "除 en 外 7 门语言共 21 条非空译文");
        assert_eq!(bundle.fallback_english_count, 0);

        // 用英文 alias 表查询（兼容上游 Magpie `t(英文原文)` 调用）
        let en_dicts = bundle.as_english_keyed_locale_dicts(&TARGET_8_LOCALES);
        assert_eq!(en_dicts.len(), 8);
        for loc in TARGET_8_LOCALES {
            assert!(en_dicts.contains_key(loc));
        }
        assert_eq!(
            bundle.lookup(&bundle.english_to_semantic["Hello {name}"], "ja", &bmap(&[("name", "太郎")])),
            "こんにちは 太郎"
        );
        // 未知语言回退英文 alias
        assert_eq!(
            bundle.lookup(&bundle.english_to_semantic["Saved"], "fr", &BTreeMap::new()),
            "Saved"
        );

        // 8 语言全量 parity 门禁通过（en 是英文本身）
        let report = run_i18n_parity_gate(&keys, &en_dicts, &TARGET_8_LOCALES, &ParityGateOptions::default());
        assert!(report.ok, "完整 8 语词典应通过全量 parity 门禁，失败详情：{report:?}");
        assert_eq!(report.checked_entries, 3 * 8);
    }

    #[test]
    fn parity_gate_detects_missing_key_extra_key_placeholder_and_tag_and_cjk() {
        let keys: BTreeSet<String> = ["Hello {name}", "<b>Hi</b>"].iter().map(|s| s.to_string()).collect();
        let mut locales = BTreeMap::new();
        for loc in TARGET_8_LOCALES {
            locales.insert(loc.to_string(), bmap(&[
                ("Hello {name}", "Hello {name}"),
                ("<b>Hi</b>", "<b>Hi</b>"),
            ]));
        }
        assert!(run_i18n_parity_gate(&keys, &locales, &TARGET_8_LOCALES, &ParityGateOptions::default()).ok);

        // 缺 key
        locales.get_mut("ru").unwrap().remove("Hello {name}");
        let r1 = run_i18n_parity_gate(&keys, &locales, &TARGET_8_LOCALES, &ParityGateOptions::default());
        assert!(!r1.ok);
        assert_eq!(r1.missing_keys_by_locale["ru"], vec!["Hello {name}".to_string()]);
        locales.get_mut("ru").unwrap().insert("Hello {name}".into(), "Привет {name}".into());

        // 多余过期 key
        locales.get_mut("tr").unwrap().insert("Removed key".into(), "eski".into());
        assert!(!run_i18n_parity_gate(&keys, &locales, &TARGET_8_LOCALES, &ParityGateOptions::default()).ok);
        locales.get_mut("tr").unwrap().remove("Removed key");

        // 占位符不一致
        locales.get_mut("ja").unwrap().insert("Hello {name}".into(), "こんにちは {other}".into());
        let r3 = run_i18n_parity_gate(&keys, &locales, &TARGET_8_LOCALES, &ParityGateOptions::default());
        assert!(!r3.ok);
        assert_eq!(r3.placeholder_issues[0].missing_slots, vec!["name"]);
        assert_eq!(r3.placeholder_issues[0].extra_slots, vec!["other"]);
        locales.get_mut("ja").unwrap().insert("Hello {name}".into(), "こんにちは {name}".into());

        // 标签未配对/标签丢失
        locales.get_mut("de").unwrap().insert("<b>Hi</b>".into(), "<b>Hallo".into());
        let r4 = run_i18n_parity_gate(&keys, &locales, &TARGET_8_LOCALES, &ParityGateOptions::default());
        assert!(!r4.ok);
        assert!(!r4.tag_issues.is_empty());
        locales.get_mut("de").unwrap().insert("<b>Hi</b>".into(), "Hallo".into());
        assert!(!run_i18n_parity_gate(&keys, &locales, &TARGET_8_LOCALES, &ParityGateOptions::default()).ok, "丢掉 <b> 标签骨架也应被拦下");
        locales.get_mut("de").unwrap().insert("<b>Hi</b>".into(), "<b>Hallo</b>".into());

        // 英文 key 混入中文（i18n-en-no-cjk 失败）
        let bad_en: BTreeSet<String> = ["Hello".into(), "「接入」 goes off".into()].into_iter().collect();
        assert!(!run_i18n_parity_gate(&bad_en, &BTreeMap::new(), &["en"], &ParityGateOptions::default()).ok);

        // 恢复后全绿
        assert!(run_i18n_parity_gate(&keys, &locales, &TARGET_8_LOCALES, &ParityGateOptions::default()).ok);
    }

    #[test]
    fn parity_gate_supports_go_percent_source_with_explicit_slot_map() {
        let en_keys: BTreeSet<String> = ["Count: %s (%d)"].iter().map(|s| s.to_string()).collect();
        let mut locales = BTreeMap::new();
        for loc in TARGET_8_LOCALES {
            locales.insert(loc.to_string(), bmap(&[("Count: %s (%d)", "总数 {count} ({n})")]));
        }
        let mut opts = ParityGateOptions::default();
        // 这里英文源是 `%s (%d)`（槽位是 arg1、arg2），译文是命名占位符 `{count}`/`{n}`：
        // 需要把源侧也做映射——演示显式将译文槽名映射为源 argN 的两种方向能力：
        // value_slot_map 是把「译文槽名 → 源槽名」映射，因此令 count->arg1, n->arg2 即对齐。
        opts.value_slot_map.insert("count".to_string(), "arg1".to_string());
        opts.value_slot_map.insert("n".to_string(), "arg2".to_string());
        let r = run_i18n_parity_gate(&en_keys, &locales, &TARGET_8_LOCALES, &opts);
        assert!(r.ok, "显式槽位映射后应判定占位符一致：{r:?}");
    }

    #[test]
    fn compile_fills_missing_non_en_with_english_fallback_and_reports_count() {
        let keys: BTreeSet<String> = ["OnlyKey"].iter().map(|s| s.to_string()).collect();
        let source = bmap(&[("zh", "只有中文")]).into_iter().map(|(k, v)| (k, bmap(&[("OnlyKey", &v)]))).collect::<BTreeMap<_, _>>();
        let extra = BTreeMap::new();
        let bundle = compile_dictionaries(&keys, &source, &extra, &TARGET_8_LOCALES);
        assert_eq!(bundle.translated_count, 1);
        assert_eq!(bundle.fallback_english_count, 6, "zh 已有译文，其余 6 门非英语言暂无译文回填英文");
        // 宽松模式（允许英文回填）键 parity 不报 missing，但仍能产出完整 8 语言词典结构
        let dicts = bundle.as_english_keyed_locale_dicts(&TARGET_8_LOCALES);
        let mut opts = ParityGateOptions::default();
        opts.require_full_key_parity = false;
        assert!(run_i18n_parity_gate(&keys, &dicts, &TARGET_8_LOCALES, &opts).ok);
    }

    #[test]
    fn slot_extraction_catches_bad_percent_source_in_gate() {
        let bad_keys: BTreeSet<String> = ["Progress 100% done"].iter().map(|s| s.to_string()).collect();
        // `"Progress 100% done"` 中 `% d` → verb=' '（不在 s/d/v/q/f 集合）→ extract_slot_names 报 UnknownFormatVerb(' ') → 门禁标红
        let mut dicts = BTreeMap::new();
        dicts.insert("en".to_string(), bmap(&[("Progress 100% done", "Progress 100% done")]));
        let r = run_i18n_parity_gate(&bad_keys, &dicts, &["en"], &ParityGateOptions::default());
        assert!(!r.ok, "含裸 % 未转义的英文源词条应在门禁中显式报错，不静默跳过");
    }
}
/// 上游 Magpie 全量 GUI 词典运行时（COMP-29：由 `fusion_i18n_data/export_upstream_i18n.cjs` 从固定 SHA 真实抽取）。
///
/// 词典事实（上游 `1161d7fa` 实测）：
/// - 上游界面语言共 6 种：默认英文 `en`（英文原文即 key，缺 key 回退原文）+ `onelang.go` 的
///   `wordLangs = ["zh", "zh-TW", "ja", "de", "ko"]`（非英语 5 种，ru/tr 不是 Magpie 界面语言）；
/// - 每种语言主 `i18n.js` 7,381 键 + 7 个内置插件 `magpie.strings` 合并后共 11,123 键（零键冲突跳过、全非字符串值 0）；
/// - 合并遵循上游 `kernel.js` `strings(dict)` 的「先到先得、`k in to` 则跳过」规则；
/// - 查询遵循上游 `i18n.js` `t(s, vars)` 的 `I18N[locale]?.[s] ?? s` 与按 `vars` 顺序替换 `{k}` 语义。
pub mod upstream {
    use serde::Deserialize;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    use std::sync::OnceLock;

    /// 上游 `onelang.go` `wordLangs`：非英语词汇文件语言（不含默认英语 `en`）。
    pub const WORD_LANGS: [&str; 5] = ["zh", "zh-TW", "ja", "de", "ko"];

    /// 内嵌 golden JSON 文件字节 SHA-256（防手改损坏，由 `golden_file_sha256_ok` 自检）。
    pub const GOLDEN_FILE_SHA256: &str = "d7221ecfcfa0f8a90ab1c165e317ee50c5273899b89e4e20ddbde970a4540eeb";

    /// 内嵌的上游全量 GUI 词典 JSON（仅首次调用 `bundle()` 时解析一次，`OnceLock` 缓存）。
    pub const RAW_GOLDEN_JSON: &str = include_str!("fusion_i18n_data/upstream_i18n_golden.json");

    /// 源词典文件溯源信息（路径、字节数、SHA-256）。
    #[derive(Debug, Clone, Deserialize)]
    pub struct SourceFileProvenance {
        pub path: String,
        pub bytes: u64,
        pub sha256: String,
    }

    /// 内嵌词典根对象（元数据 + 各语言 `英文原文 -> 译文` 映射）。
    #[derive(Debug, Deserialize)]
    pub struct UpstreamBundle {
        pub upstream_repo: String,
        pub upstream_sha: String,
        pub word_langs: Vec<String>,
        pub lang_tags: BTreeMap<String, String>,
        pub source_files: Vec<SourceFileProvenance>,
        pub core_counts: BTreeMap<String, usize>,
        pub merged_counts: BTreeMap<String, usize>,
        pub duplicates_skipped: BTreeMap<String, usize>,
        pub non_string_values: usize,
        pub strings: BTreeMap<String, BTreeMap<String, String>>,
    }

    static BUNDLE: OnceLock<UpstreamBundle> = OnceLock::new();

    /// 惰性解析并返回内嵌词典单例（构建期已随仓库字节固化，测试保证可解析且 SHA 匹配）。
    pub fn bundle() -> &'static UpstreamBundle {
        BUNDLE.get_or_init(|| {
            serde_json::from_str(RAW_GOLDEN_JSON).expect("内嵌 upstream_i18n_golden.json 必须为合法 JSON")
        })
    }

    /// 校验内嵌 golden 文件字节与生成时记录的 SHA-256 完全一致。
    pub fn golden_file_sha256_ok() -> bool {
        format!("{:x}", Sha256::digest(RAW_GOLDEN_JSON.as_bytes())) == GOLDEN_FILE_SHA256
    }

    /// 上游 `internal/gui/onelang.go` `wordsTag(lang)` 逐字语义：
    /// `"en"` → `"en"`，`wordLangs` 成员 → 自身，其余（含 `"zh-CN"` 未归一标签）→ `""`。
    pub fn words_tag(lang: &str) -> &'static str {
        match lang {
            "en" => "en",
            "zh" => "zh",
            "zh-TW" => "zh-TW",
            "ja" => "ja",
            "de" => "de",
            "ko" => "ko",
            _ => "",
        }
    }

    /// 上游 `uilang.Pick(pref, system)` 逐字语言解析（复用本文件既有 `uilang_pick`）。
    pub fn resolve_ui_lang(pref: &str, system_locale: &str) -> String {
        super::uilang_pick(pref, system_locale)
    }

    /// 上游 `t(s)` 无变量语义：`I18N[lang]?.[s] ?? s`（缺语言或缺 key 原样回退英文原文，`en` 恒回原文）。
    pub fn lookup(lang: &str, english: &str) -> String {
        bundle()
            .strings
            .get(lang)
            .and_then(|m| m.get(english))
            .cloned()
            .unwrap_or_else(|| english.to_string())
    }

    /// 上游 `i18n.js` `t(s, vars)` 逐字语义：先取译文（缺则取英文 `s`），再按 `vars` 顺序对每个存在的
    /// `(k, v)` 执行字面量全局替换 `{k} -> v`（未提供的槽位原样保留，与 `split("{k}").join(v)` 一致）。
    pub fn t(lang: &str, english: &str, vars: &[(&str, &str)]) -> String {
        let mut out = lookup(lang, english);
        for (k, v) in vars {
            out = out.replace(&format!("{{{k}}}"), v);
        }
        out
    }

    /// 获取某语言合并后的完整词典只读引用（未知语言返回 `None`）。
    pub fn merged_dict(lang: &str) -> Option<&'static BTreeMap<String, String>> {
        bundle().strings.get(lang)
    }
}

#[cfg(test)]
mod upstream_golden_tests {
    use super::upstream;

    #[test]
    fn upstream_golden_file_integrity_and_source_provenance() {
        assert!(upstream::golden_file_sha256_ok(), "golden JSON SHA-256 自检失败");
        let b = upstream::bundle();
        assert_eq!(b.upstream_repo, "https://github.com/yetone/magpie.git");
        assert_eq!(b.upstream_sha, "1161d7fa77716470b9113980abd2404f0cfa0b2b");
        assert_eq!(b.source_files.len(), 8, "应为 1 个主 i18n.js + 7 个内置插件 i18n.js");
        assert_eq!(b.source_files[0].path, "internal/gui/assets/i18n.js");
        for sf in &b.source_files {
            assert!(sf.bytes > 0 && !sf.path.is_empty());
            assert_eq!(sf.sha256.len(), 64);
            assert!(sf.sha256.chars().all(|c| c.is_ascii_hexdigit()));
        }
        assert_eq!(b.word_langs, vec!["zh", "zh-TW", "ja", "de", "ko"]);
        assert_eq!(b.lang_tags.get("zh").map(String::as_str), Some("zh-CN"));
        assert_eq!(b.lang_tags.get("zh-TW").map(String::as_str), Some("zh-TW"));
        assert_eq!(b.non_string_values, 0);
    }

    #[test]
    fn upstream_golden_exact_key_counts_and_no_silent_overwrites() {
        let b = upstream::bundle();
        for lang in upstream::WORD_LANGS {
            assert_eq!(b.core_counts[lang], 7381, "{lang} 主词典键数");
            assert_eq!(b.merged_counts[lang], 11123, "{lang} 合并词典键数");
            assert_eq!(b.duplicates_skipped[lang], 0, "{lang} 重复 key 跳过数");
            assert_eq!(upstream::merged_dict(lang).unwrap().len(), 11123);
        }
        // 5 语言 x 11123 = 55,615 条真实上游翻译
        let total: usize = b.strings.values().map(|m| m.len()).sum();
        assert_eq!(total, 55_615);
    }

    #[test]
    fn upstream_real_translations_and_english_fallback() {
        assert_eq!(upstream::lookup("zh", "Labels"), "标签");
        assert_eq!(upstream::lookup("zh-TW", "Labels"), "標籤");
        assert_eq!(upstream::lookup("ja", "Labels"), "ラベル");
        assert_eq!(upstream::lookup("de", "Labels"), "Labels");
        assert_eq!(upstream::lookup("ko", "Labels"), "라벨");

        // 插件词典合并进来后的真实词条
        assert_eq!(upstream::lookup("zh", "Pick it too"), "一并选上");
        assert_eq!(upstream::lookup("zh-TW", "Pick it too"), "一併選取");

        // 上游缺 key 回退英文原文规则；en 与未知语言均原样返回英文原文
        assert_eq!(upstream::lookup("en", "Labels"), "Labels");
        assert_eq!(upstream::lookup("fr", "Labels"), "Labels");
        let sentinel = "Nonexistent Magpie UI English string sentinel 9f3c7a1b";
        assert_eq!(upstream::lookup("zh", sentinel), sentinel);
        assert_eq!(upstream::lookup("zh", sentinel), upstream::t("zh", sentinel, &[]));
    }

    #[test]
    fn upstream_t_substitutes_supplied_slots_only() {
        // 真实上游词条："About {name}" -> zh "关于 {name}" / ja "{name} について"
        assert_eq!(upstream::t("zh", "About {name}", &[("name", "cc-switch")]), "关于 cc-switch");
        assert_eq!(upstream::t("ja", "About {name}", &[("name", "Magpie")]), "Magpie について");
        // 未提供的槽位保留原样（上游 JS for..in 只替换 vars 中出现的键）
        assert_eq!(upstream::t("zh", "About {name}", &[]), "关于 {name}");
        // 真实上游双槽位且中英文槽位顺序颠倒词条："{n} on {day}" -> zh "{day}的 {n} 个请求"
        assert_eq!(
            upstream::t("zh", "{n} on {day}", &[("n", "5"), ("day", "周一")]),
            "周一的 5 个请求"
        );
        // 只提供部分槽位：未提供的 {h} 原样保留（上游 JS 只遍历 vars 存在的键）
        assert_eq!(upstream::t("zh", "{h}h {m}m", &[("m", "15")]), "{h} 小时 15 分");
        // 同一槽位多次出现全部替换（用未知语言回退到模板原文隔离验证替换本身）
        assert_eq!(upstream::t("fr", "{a}/{a}", &[("a", "X")]), "X/X");
        // 顺序替换语义与 JS `for (const k in vars)` 一致：已处理过的键不会被后续插入的新 `{k}` 二次替换
        assert_eq!(upstream::t("fr", "{a}-{b}", &[("b", "B"), ("a", "X{b}")]), "X{b}-B");
        // 未知语言回退英文 key 后同样做槽位填充（上游 I18N[locale]?.[s] ?? s 之后仍执行 vars 循环）
        assert_eq!(upstream::t("fr", "About {name}", &[("name", "X")]), "About X");
    }

    #[test]
    fn upstream_words_tag_and_locale_resolution_match_go_sources() {
        // onelang.go `wordsTag`：只认已归一化的 6 个 tag，原始 "zh-CN" 传入返回 ""
        assert_eq!(upstream::words_tag("en"), "en");
        assert_eq!(upstream::words_tag("zh-TW"), "zh-TW");
        assert_eq!(upstream::words_tag("zh-CN"), "");
        assert_eq!(upstream::words_tag("ru"), "");
        assert_eq!(upstream::words_tag("fr"), "");

        // uilang.Pick：显式 6 语言原样返回；system/未知 pref 走系统回退（繁体地区/Hant -> zh-TW，其余 zh -> zh）
        assert_eq!(upstream::resolve_ui_lang("zh-TW", "en-US"), "zh-TW");
        assert_eq!(upstream::resolve_ui_lang("system", "zh_TW.UTF-8"), "zh-TW");
        assert_eq!(upstream::resolve_ui_lang("system", "zh-Hant-HK"), "zh-TW");
        assert_eq!(upstream::resolve_ui_lang("system", "zh_CN.UTF-8"), "zh");
        assert_eq!(upstream::resolve_ui_lang("system", "ja-JP"), "ja");
        assert_eq!(upstream::resolve_ui_lang("system", "de-DE"), "de");
        assert_eq!(upstream::resolve_ui_lang("system", "ko-KR"), "ko");
        assert_eq!(upstream::resolve_ui_lang("system", "ru-RU"), "en");
        assert_eq!(upstream::resolve_ui_lang("fr", "de-DE"), "de");

        // 组合链路：偏好 -> resolve_ui_lang -> lookup
        let lang = upstream::resolve_ui_lang("system", "zh-HK");
        assert_eq!(lang, "zh-TW");
        assert_eq!(upstream::lookup(&lang, "Labels"), "標籤");
    }

    #[test]
    fn upstream_all_55615_entries_are_nonempty_clean_strings() {
        for lang in upstream::WORD_LANGS {
            let dict = upstream::merged_dict(lang).unwrap();
            let mut cjk_nonempty = 0usize;
            for (k, v) in dict {
                assert!(!k.is_empty() && !v.is_empty(), "{lang} 存在空键或空译文");
                assert!(!k.contains('\0') && !v.contains('\0'), "{lang} 含 NUL 字符");
                assert!(v.is_char_boundary(0));
                if super::is_cjk_or_cjk_punct_char(v.chars().next().unwrap()) || v.chars().any(super::is_cjk_or_cjk_punct_char) {
                    cjk_nonempty += 1;
                }
            }
            if lang == "zh" || lang == "zh-TW" {
                // 中英混合词条极多，但绝大多数译文至少含一个汉字/CJK 标点（实测占比远高于 50%）
                assert!(cjk_nonempty * 2 > dict.len(), "{lang} 含 CJK 字符的译文占比异常偏低：{cjk_nonempty}/{}", dict.len());
            }
        }
    }
}
