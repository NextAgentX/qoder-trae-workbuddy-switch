//! COMP-10：余额 `balance_path` 表达式 DSL 安全求值器。
//!
//! 语法与语义逐行对齐上游 magpie `internal/provider/balance.go`（固定 SHA
//! `1161d7fa`，`readBalanceOne` / `balanceExpr` / `balanceSegments` / `balanceClock`）：
//!
//! - **路径**：点路径 `data.total_available`，数组下标 `balance_infos.0.total_balance`；
//!   通配 `*` 遍历列表每项（或对象值）；条件段 `[status=active]`、`[plan.kind!=free]`。
//! - **四则**：`+ - * /`，括号，一元负号；`/` 除零得 NaN（按上游语义，不报除零错误）。
//! - **聚合函数**：`sum(...)` / `max(...)` / `min(...)` / `count(...)`，把路径遍历出的
//!   多个值合成一个；裸的多值表达式报「多个值处只要一个」。
//! - **多段**：`;` 分隔，每段可带 `标签:` 前缀；某段缺失显示 `—`，其余仍展示。
//! - **符号 / 百分号**：`$ ¥ € £` 前缀、`%` 后缀（份额 0.25 → 25）。
//! - **重置时间**：段尾 `@` 表示取时间：Unix 秒 / 毫秒（≥1e11 视为毫秒）、RFC3339、
//!   纯日期；`balanceClock` 拒绝 NaN / 无穷 / `<1e9` 的伪时间。
//!
//! 资源护栏（本仓安全要求，上游无显式上限）：表达式长度 ≤ 8 KiB、AST 深度 ≤ 64、
//! 单次求值步数 ≤ 20,000；超限报 [`ExprError::ComplexityLimit`]，绝不静默算成 0。

use chrono::NaiveDate;
use serde_json::Value;

/// 表达式长度上限（8 KiB）。
pub const MAX_EXPR_LEN: usize = 8_192;
/// AST 最大深度。
pub const MAX_AST_DEPTH: u32 = 64;
/// 单次求值最大步数。
pub const MAX_STEPS: u64 = 20_000;
/// 金额绝对值上限（对齐上游 `amountMost = 1e100`）。
const AMOUNT_MOST: f64 = 1e100;

/// 表达式求值 / 解析错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExprError {
    /// 超出长度 / 深度 / 步数护栏。
    ComplexityLimit(String),
    /// 语法无法解析。
    Parse(String),
    /// 路径在回复中缺失。
    MissingPath(String),
    /// 取值不是数字。
    NotANumber(String),
    /// 路径段条件非法。
    BadCondition(String),
    /// 除以零。
    DivideByZero,
    /// 值无法解析为时间。
    NotATime(String),
    /// 回复不是合法 JSON 对象 / 数组。
    BadReply(String),
}

impl std::fmt::Display for ExprError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExprError::ComplexityLimit(m) => write!(f, "表达式复杂度过限：{m}"),
            ExprError::Parse(m) => write!(f, "表达式解析失败：{m}"),
            ExprError::MissingPath(m) => write!(f, "路径缺失：{m}"),
            ExprError::NotANumber(m) => write!(f, "不是数字：{m}"),
            ExprError::BadCondition(m) => write!(f, "条件非法：{m}"),
            ExprError::DivideByZero => write!(f, "除以零"),
            ExprError::NotATime(m) => write!(f, "不是时间：{m}"),
            ExprError::BadReply(m) => write!(f, "回复非法：{m}"),
        }
    }
}

impl std::error::Error for ExprError {}

/// 一段余额展示结果（对齐上游 `BalancePart`）。
#[derive(Debug, Clone, PartialEq)]
pub struct BalancePart {
    pub label: String,
    pub text: String,
    /// 份额（0..=100），仅当段尾带 `%` 时存在。
    pub percent: Option<f64>,
    pub error: Option<String>,
}

fn is_amount(n: f64) -> bool {
    n.is_finite() && n.abs() <= AMOUNT_MOST
}

/// 从 JSON 取值读金额（数字或数字字符串；对齐上游 `number`）。
fn as_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|x| is_amount(*x)),
        Value::String(s) => parse_amount(s),
        _ => None,
    }
}

fn parse_amount(s: &str) -> Option<f64> {
    let trimmed = s.trim();
    let n: f64 = trimmed.parse().ok()?;
    if is_amount(n) {
        Some(n)
    } else {
        None
    }
}

/// 取对象 / 数组子节点（对齐上游 `balanceChild`）。
fn child<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(map) => map.get(key),
        Value::Array(items) => {
            let idx: usize = key.parse().ok()?;
            items.get(idx)
        }
        _ => None,
    }
}

/// 列表项（对齐上游 `balanceItems`）：数组取项；对象按键排序取值。
fn items(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(items) => items.iter().collect(),
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            keys.into_iter().map(|k| &map[k]).collect()
        }
        _ => Vec::new(),
    }
}

#[derive(Debug, Clone)]
struct Test {
    path: Vec<String>,
    not: bool,
    want: String,
}

#[derive(Debug, Clone)]
struct Segment {
    key: String,
    tests: Vec<Test>,
}

impl Segment {
    fn spreads(&self) -> bool {
        self.key == "*" || !self.tests.is_empty()
    }

    fn passes(&self, x: &Value) -> bool {
        for t in &self.tests {
            let mut v = Some(x);
            for k in &t.path {
                v = v.and_then(|cur| child(cur, k));
                if v.is_none() {
                    break;
                }
            }
            let got = match v {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::Bool(b)) => b.to_string(),
                Some(Value::Null) => String::new(),
                _ => String::new(),
            };
            let matches = got == t.want;
            if matches == t.not {
                return false;
            }
        }
        true
    }

    fn step<'a>(&self, v: &'a Value) -> Vec<&'a Value> {
        let base: Vec<&Value> = if self.key == "*" {
            items(v)
        } else if !self.key.is_empty() {
            match child(v, &self.key) {
                Some(c) => vec![c],
                None => Vec::new(),
            }
        } else {
            vec![v]
        };
        if self.tests.is_empty() {
            return base;
        }
        let mut candidates: Vec<&Value> = Vec::new();
        for b in &base {
            candidates.extend(items(b));
        }
        candidates.into_iter().filter(|x| self.passes(x)).collect()
    }
}

/// 路径段切分（对齐上游 `balanceSegments`）：按 `.` 切，但 `[...]` 内的 `.` 不作分隔。
fn segments(path: &str) -> Result<Vec<Segment>, ExprError> {
    let chars: Vec<char> = path.chars().collect();
    let mut out = Vec::new();
    let mut depth: i32 = 0;
    let mut start = 0;
    for (i, c) in chars.iter().enumerate() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            '.' if depth == 0 => {
                let raw: String = chars[start..i].iter().collect();
                out.push(segment_of(&raw)?);
                start = i + 1;
            }
            _ => {}
        }
    }
    let raw: String = chars[start..].iter().collect();
    out.push(segment_of(&raw)?);
    Ok(out)
}

fn segment_of(raw: &str) -> Result<Segment, ExprError> {
    let mut segment = Segment { key: String::new(), tests: Vec::new() };
    let mut rest = raw;
    if let Some(open) = rest.find('[') {
        segment.key = rest[..open].to_string();
        rest = &rest[open..];
    } else {
        segment.key = rest.to_string();
        return Ok(segment);
    }

    while let Some(open) = rest.find('[') {
        let close = rest
            .find(']')
            .ok_or_else(|| ExprError::BadCondition("路径缺少 ]".to_string()))?;
        let body = &rest[open + 1..close];
        let (left, want) = body
            .split_once('=')
            .ok_or_else(|| ExprError::BadCondition(format!("条件 `{body}` 缺少 =")))?;
        let left = left.trim();
        let (not, left) = match left.strip_suffix('!') {
            Some(l) => (true, l),
            None => (false, left),
        };
        let path: Vec<String> = left
            .split('.')
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect();
        if path.is_empty() {
            return Err(ExprError::BadCondition(format!("条件 `{body}` 缺少字段")));
        }
        let want = want.trim_matches(|c| c == '"' || c == '\'').trim().to_string();
        segment.tests.push(Test { path, not, want });
        rest = &rest[close + 1..];
    }
    Ok(segment)
}

#[derive(Debug, Default, Clone)]
struct Val {
    n: f64,
    ns: Vec<f64>,
    many: bool,
    items: Vec<Value>,
}

struct Evaluator<'a> {
    reply: &'a Value,
    chars: Vec<char>,
    i: usize,
    depth: u32,
    steps: u64,
}

impl<'a> Evaluator<'a> {
    fn new(reply: &'a Value, expr: &str) -> Result<Self, ExprError> {
        if expr.len() > MAX_EXPR_LEN {
            return Err(ExprError::ComplexityLimit(format!(
                "表达式长度 {} > {MAX_EXPR_LEN}",
                expr.len()
            )));
        }
        Ok(Self {
            reply,
            chars: expr.chars().collect(),
            i: 0,
            depth: 0,
            steps: 0,
        })
    }

    fn step(&mut self) -> Result<(), ExprError> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err(ExprError::ComplexityLimit("求值步数超限".to_string()));
        }
        Ok(())
    }

    fn space(&mut self) {
        while self.i < self.chars.len() && self.chars[self.i] == ' ' {
            self.i += 1;
        }
    }

    fn many_values(&self) -> Result<Val, ExprError> {
        Err(ExprError::Parse("多个值处只要一个".to_string()))
    }

    /// 取路径上的一个值（对齐上游 `at`）。
    fn at(&self, path: &str) -> Result<&Value, ExprError> {
        let (vs, many) = self.all(path)?;
        if many {
            return Err(ExprError::MissingPath(format!("`{path}` 是多个值")));
        }
        vs.into_iter().next().ok_or_else(|| ExprError::MissingPath(path.to_string()))
    }

    /// 取路径上的一个或多个值（对齐上游 `all`）。
    fn all(&self, path: &str) -> Result<(Vec<&Value>, bool), ExprError> {
        let segs = segments(path)?;
        let mut vs: Vec<&Value> = vec![self.reply];
        let mut many = false;
        for seg in segs {
            let mut next: Vec<&Value> = Vec::new();
            for v in &vs {
                next.extend(seg.step(v));
            }
            many = many || seg.spreads();
            vs = next;
            if !many && (vs.len() != 1 || vs[0].is_null()) {
                return Err(ExprError::MissingPath(format!("`{path}` 无值")));
            }
        }
        Ok((vs, many))
    }

    fn number_val(&mut self) -> Result<f64, ExprError> {
        let v = self.sum()?;
        if self.i < self.chars.len() {
            return Err(ExprError::Parse(format!(
                "无法读取尾部 `{}`",
                self.chars[self.i..].iter().collect::<String>()
            )));
        }
        if v.many {
            return Err(ExprError::Parse(
                "多个值处只要一个：请包进 sum()/max()/min()/count()".to_string(),
            ));
        }
        Ok(v.n)
    }

    fn sum(&mut self) -> Result<Val, ExprError> {
        let mut v = self.product()?;
        loop {
            self.space();
            if self.i >= self.chars.len()
                || (self.chars[self.i] != '+' && self.chars[self.i] != '-')
            {
                break;
            }
            let op = self.chars[self.i];
            self.i += 1;
            let w = self.product()?;
            v = balance_op(v, w, op)?;
        }
        Ok(v)
    }

    fn product(&mut self) -> Result<Val, ExprError> {
        let mut v = self.unary()?;
        loop {
            self.space();
            if self.i >= self.chars.len()
                || (self.chars[self.i] != '*' && self.chars[self.i] != '/')
            {
                break;
            }
            let op = self.chars[self.i];
            self.i += 1;
            let w = self.unary()?;
            v = balance_op(v, w, op)?;
        }
        Ok(v)
    }

    fn unary(&mut self) -> Result<Val, ExprError> {
        self.space();
        if self.i >= self.chars.len() {
            return Err(ExprError::Parse("表达式在数字 / 路径处结束".to_string()));
        }
        match self.chars[self.i] {
            '-' => {
                self.i += 1;
                let v = self.unary()?;
                balance_op(Val { n: 0.0, ..Default::default() }, v, '-')
            }
            '(' => {
                self.i += 1;
                let depth = self.depth;
                if depth >= MAX_AST_DEPTH {
                    return Err(ExprError::ComplexityLimit("括号深度超限".to_string()));
                }
                self.depth += 1;
                let v = self.sum();
                self.depth = depth;
                self.closed(v)
            }
            c if c.is_ascii_digit() || c == '.' => {
                let start = self.i;
                while self.i < self.chars.len()
                    && (self.chars[self.i].is_ascii_digit() || self.chars[self.i] == '.')
                {
                    self.i += 1;
                }
                let text: String = self.chars[start..self.i].iter().collect();
                let n: f64 = text
                    .parse()
                    .map_err(|_| ExprError::Parse(format!("`{text}` 不是数字")))?;
                if !is_amount(n) {
                    return Err(ExprError::NotANumber(format!("`{text}` 金额越界")));
                }
                Ok(Val { n, ..Default::default() })
            }
            _ => self.path_expr(),
        }
    }

    fn path_expr(&mut self) -> Result<Val, ExprError> {
        self.step()?;
        let start = self.i;
        let mut j = self.i;
        while j < self.chars.len() {
            let c = self.chars[j];
            if c == '[' {
                let close = self.chars[j..].iter().position(|x| *x == ']').ok_or_else(|| {
                    ExprError::BadCondition("路径缺少 ]".to_string())
                })?;
                j += close;
                continue;
            }
            // `*` 紧跟点或在起点是通配。
            if c == '*' && (j == self.i || self.chars[j - 1] == '.') {
                j += 1;
                continue;
            }
            if "+-*/() ".contains(c) {
                break;
            }
            j += 1;
        }
        if j == start {
            return Err(ExprError::Parse(format!(
                "`{}` 处应为数字或路径",
                self.chars[self.i..].iter().collect::<String>()
            )));
        }
        let path: String = self.chars[start..j].iter().collect();
        self.i = j;

        // 函数：sum / max / min / count / abs / round / floor / ceil / len。
        if let Some(rest) = path.strip_prefix('$') {
            if !rest.is_empty() {
                return self.func_call(rest);
            }
        }
        if matches!(
            path.as_str(),
            "sum" | "max" | "min" | "count" | "abs" | "round" | "floor" | "ceil" | "len"
        ) {
            return self.func_call(&path);
        }
        let (vs, many) = self.all(&path)?;
        if !many {
            let v = vs
                .into_iter()
                .next()
                .ok_or_else(|| ExprError::MissingPath(path.clone()))?;
            let n = as_number(v).ok_or_else(|| ExprError::NotANumber(path.clone()))?;
            return Ok(Val { n, ..Default::default() });
        }
        let ns: Vec<f64> = vs
            .iter()
            .map(|x| as_number(x).unwrap_or(f64::NAN))
            .collect();
        let items: Vec<Value> = vs.iter().map(|x| (*x).clone()).collect();
        Ok(Val { ns, many: true, items, ..Default::default() })
    }

    fn func_call(&mut self, name: &str) -> Result<Val, ExprError> {
        if self.i >= self.chars.len() || self.chars[self.i] != '(' {
            return self.path_literal(name);
        }
        // `len(path)` 直接对数组路径求元素个数：不经过数值折算（对象数组/含 null 数组同样可求长度），
        // 同时支持 `len(plans)`（普通数组属性）与 `len(plans.*)`（通配展开序列）。
        if name == "len" {
            self.i += 1;
            self.space();
            let arg_start = self.i;
            while self.i < self.chars.len() && self.chars[self.i] != ')' {
                self.i += 1;
            }
            if self.i >= self.chars.len() {
                return Err(ExprError::Parse("len() 缺少 )".to_string()));
            }
            let raw_arg: String = self.chars[arg_start..self.i].iter().collect();
            self.i += 1; // 消费 ')'
            let trimmed = raw_arg.trim();
            if trimmed.is_empty() || trimmed.contains('(') {
                return Err(ExprError::BadCondition(
                    "len() 需要单个路径参数，不支持空参数或嵌套表达式".to_string(),
                ));
            }
            self.step()?;
            let (vs, many) = self.all(trimmed)?;
            let n = if many {
                vs.len() as f64
            } else {
                let v = vs
                    .into_iter()
                    .next()
                    .ok_or_else(|| ExprError::MissingPath(trimmed.to_string()))?;
                v.as_array().map(|a| a.len() as f64).ok_or_else(|| {
                    ExprError::BadCondition(format!("len() 参数 `{trimmed}` 不是数组"))
                })?
            };
            return Ok(Val { n, ..Default::default() });
        }
        self.i += 1;
        let depth = self.depth;
        if depth >= MAX_AST_DEPTH {
            return Err(ExprError::ComplexityLimit("函数嵌套深度超限".to_string()));
        }
        self.depth += 1;
        let v = self.sum();
        self.depth = depth;
        let v = self.closed(v)?;

        let ns: Vec<f64> = if v.many { v.ns.clone() } else { vec![v.n] };
        let out = match name {
            "sum" => ns.iter().copied().filter(|x| !x.is_nan()).sum(),
            "count" => {
                let items = if !v.items.is_empty() { v.items.clone() } else { Vec::new() };
                items.iter().filter(|x| !x.is_null()).count() as f64
            }
            "max" => extreme(&ns, true)?,
            "min" => extreme(&ns, false)?,
            "abs" | "round" | "floor" | "ceil" => {
                if v.many {
                    return Err(ExprError::BadCondition(format!("{name}() 需要单个数值参数，而非数组")));
                }
                if !v.n.is_finite() {
                    return Err(ExprError::NotANumber(format!("{name}() 输入非有限数值")));
                }
                match name {
                    "abs" => v.n.abs(),
                    // 对齐上游 JS `Math.round`：向 +∞ 方向取半进位（Math.round(-2.5) == -2）
                    "round" => (v.n + 0.5).floor(),
                    "floor" => v.n.floor(),
                    "ceil" => v.n.ceil(),
                    _ => unreachable!(),
                }
            }
            _ => return self.many_values(),
        };
        Ok(Val { n: out, ..Default::default() })
    }

    fn path_literal(&self, name: &str) -> Result<Val, ExprError> {
        let (vs, many) = self.all(name)?;
        if !many {
            let v = vs
                .into_iter()
                .next()
                .ok_or_else(|| ExprError::MissingPath(name.to_string()))?;
            let n = as_number(v).ok_or_else(|| ExprError::NotANumber(name.to_string()))?;
            return Ok(Val { n, ..Default::default() });
        }
        Err(ExprError::NotANumber(name.to_string()))
    }

    fn closed(&mut self, v: Result<Val, ExprError>) -> Result<Val, ExprError> {
        let v = v?;
        self.space();
        if self.i >= self.chars.len() || self.chars[self.i] != ')' {
            return Err(ExprError::Parse("括号缺少 )".to_string()));
        }
        self.i += 1;
        Ok(v)
    }
}

fn extreme(ns: &[f64], maximize: bool) -> Result<f64, ExprError> {
    let mut best: Option<f64> = None;
    for n in ns {
        if n.is_nan() {
            continue;
        }
        match best {
            None => best = Some(*n),
            Some(b) => {
                if maximize {
                    if *n > b {
                        best = Some(*n);
                    }
                } else if *n < b {
                    best = Some(*n);
                }
            }
        }
    }
    best.ok_or_else(|| {
        ExprError::Parse("极值函数没有可取值".to_string())
    })
}

fn balance_op(v: Val, w: Val, op: char) -> Result<Val, ExprError> {
    let one = |a: f64, b: f64| -> f64 {
        match op {
            '+' => a + b,
            '-' => a - b,
            '*' => a * b,
            '/' => {
                if b == 0.0 {
                    f64::NAN
                } else {
                    a / b
                }
            }
            _ => f64::NAN,
        }
    };
    if !v.many && !w.many {
        if op == '/' && w.n == 0.0 {
            return Err(ExprError::DivideByZero);
        }
        return Ok(Val { n: one(v.n, w.n), ..Default::default() });
    }
    if v.many && w.many && v.ns.len() != w.ns.len() {
        return Err(ExprError::Parse(format!(
            "两个多值列表长度不一致（{} 与 {}）",
            v.ns.len(),
            w.ns.len()
        )));
    }
    let size = v.ns.len().max(w.ns.len());
    let mut ns = Vec::with_capacity(size);
    for i in 0..size {
        let a = if v.many { v.ns[i] } else { v.n };
        let b = if w.many { w.ns[i] } else { w.n };
        ns.push(one(a, b));
    }
    Ok(Val { ns, many: true, items: v.items, ..Default::default() })
}

/// 裸路径判定（对齐上游 `lone`）：无运算符 / 括号 / 空格 / `[`，首字符非数字。
fn is_lone(expr: &str) -> bool {
    !expr.is_empty()
        && !expr.contains('+')
        && !expr.contains('-')
        && !expr.contains('*')
        && !expr.contains('/')
        && !expr.contains('(')
        && !expr.contains(')')
        && !expr.contains('[')
        && !expr.contains(' ')
        && !expr.chars().next().unwrap().is_ascii_digit()
}

/// 求值一个余额表达式，返回单一金额（f64）。
pub fn eval_amount(reply: &Value, expr: &str) -> Result<f64, ExprError> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err(ExprError::Parse("空表达式".to_string()));
    }
    let mut ev = Evaluator::new(reply, trimmed)?;
    if is_lone(trimmed) {
        let v = ev.at(trimmed)?;
        return as_number(v).ok_or_else(|| ExprError::NotANumber(trimmed.to_string()));
    }
    let n = ev.number_val()?;
    if !is_amount(n) {
        return Err(ExprError::NotANumber("结果金额越界".to_string()));
    }
    Ok(n)
}

/// 求值多段表达式（`;` 分隔，可带 `标签:`），返回各段展示结果。
pub fn eval_parts(reply: &Value, expr: &str) -> Vec<BalancePart> {
    let mut out = Vec::new();
    for part in expr.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (label, body) = match part.split_once(':') {
            Some((l, b)) => (l.trim().to_string(), b.trim().to_string()),
            None => (String::new(), part.to_string()),
        };
        match eval_amount(reply, &body) {
            Ok(n) => out.push(BalancePart {
                label,
                text: format!("{n:.2}"),
                percent: None,
                error: None,
            }),
            Err(e) => out.push(BalancePart {
                label,
                text: "—".to_string(),
                percent: None,
                error: Some(e.to_string()),
            }),
        }
    }
    out
}

/// 把值解析为 Unix 秒（对齐上游 `balanceClock` / `unixClock`）。
///
/// 数字：≥1e11 视为毫秒，否则秒；`<1e9`、NaN、无穷拒绝。字符串：先按浮点解析，
/// 再按 RFC3339 / 日期时间 / 纯日期解析。
pub fn reset_unix_seconds(value: &Value) -> Result<i64, ExprError> {
    match value {
        Value::String(s) => {
            let trimmed = s.trim();
            if let Ok(n) = trimmed.parse::<f64>() {
                return unix_clock(n);
            }
            if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
                return Ok(dt.timestamp());
            }
            if let Some(date) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").ok() {
                return Ok(date.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc().timestamp());
            }
            Err(ExprError::NotATime(format!("`{trimmed}` 不是日期")))
        }
        Value::Number(n) => {
            let f = n.as_f64().ok_or_else(|| ExprError::NotATime("数字越界".to_string()))?;
            unix_clock(f)
        }
        _ => Err(ExprError::NotATime("不是日期或数字".to_string())),
    }
}

fn unix_clock(f: f64) -> Result<i64, ExprError> {
    if f.is_nan() || f.is_infinite() {
        return Err(ExprError::NotATime("伪时间（NaN / 无穷）".to_string()));
    }
    let secs = if f >= 1e11 { f / 1000.0 } else { f };
    // 9999-12-31 23:59:59 秒界；超出即视为伪时间。
    const MAX_SECS: f64 = 253_402_300_799.0;
    if secs < 1e9 || secs > MAX_SECS {
        return Err(ExprError::NotATime("伪时间（过小 / 越界）".to_string()));
    }
    Ok(secs as i64)
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reply() -> Value {
        json!({
            "is_available": true,
            "balance_infos": [
                {"currency": "CNY", "total_balance": "110.00", "granted_balance": "10.00", "topped_up_balance": "100.00"},
                {"currency": "USD", "total_balance": 20.5, "granted_balance": 0.0, "topped_up_balance": 20.5}
            ],
            "credits": {"monthlyCredits": 70, "used": 21.0},
            "subs": [
                {"status": "active", "used": 3.0, "cap": 10.0},
                {"status": "free", "used": 1.0, "cap": 5.0},
                {"status": "active", "used": 4.0, "cap": 10.0}
            ],
            "resets_at": 1767196800,
            "resets_at_ms": 1767196800000i64,
            "resets_at_text": "2026-12-31T00:00:00Z"
        })
    }

    #[test]
    fn 路径取值_下标与字符串金额() {
        let r = reply();
        assert_eq!(eval_amount(&r, "balance_infos.0.total_balance").unwrap(), 110.0);
        assert_eq!(eval_amount(&r, "balance_infos.1.total_balance").unwrap(), 20.5);
    }

    #[test]
    fn 四则运算与括号优先级() {
        let r = reply();
        assert_eq!(eval_amount(&r, "credits.monthlyCredits - credits.used").unwrap(), 49.0);
        assert_eq!(eval_amount(&r, "credits.used / credits.monthlyCredits").unwrap(), 0.3);
        assert_eq!(eval_amount(&r, "(credits.monthlyCredits - credits.used) * 2").unwrap(), 98.0);
        assert_eq!(eval_amount(&r, "credits.used + 1 * 5").unwrap(), 26.0);
    }

    #[test]
    fn 通配与聚合函数_sum_max_min_count() {
        let r = reply();
        assert_eq!(eval_amount(&r, "sum(subs.*.used)").unwrap(), 8.0);
        assert_eq!(eval_amount(&r, "max(subs.*.cap)").unwrap(), 10.0);
        assert_eq!(eval_amount(&r, "min(subs.*.used)").unwrap(), 1.0);
        assert_eq!(eval_amount(&r, "count(subs.*.used)").unwrap(), 3.0);
    }

    #[test]
    fn 条件段过滤active() {
        let r = reply();
        assert_eq!(eval_amount(&r, "sum(subs[status=active].used)").unwrap(), 7.0);
        assert_eq!(eval_amount(&r, "sum(subs[status!=free].used)").unwrap(), 7.0);
    }

    #[test]
    fn 缺失路径与非数字报错不静默为0() {
        let r = reply();
        assert!(matches!(eval_amount(&r, "balance_infos.9.total_balance"), Err(ExprError::MissingPath(_))));
        assert!(matches!(eval_amount(&r, "credits.monthlyCredits.nope"), Err(_)));
        assert!(eval_amount(&r, "balance_infos.0.currency").is_err());
    }

    #[test]
    fn 多段标签与缺段_其余仍展示() {
        let r = reply();
        let parts = eval_parts(&r, "已用: credits.used; 总额: credits.monthlyCredits; 缺失: nope.x");
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].label, "已用");
        assert!(parts[0].error.is_none());
        assert_eq!(parts[2].text, "—");
        assert!(parts[2].error.is_some());
    }

    #[test]
    fn 重置时间_秒_毫秒_RFC3339() {
        let r = reply();
        let sec = eval_amount(&r, "resets_at").unwrap();
        assert!(reset_unix_seconds(&json!(sec)).unwrap() > 1_700_000_000);
        assert_eq!(
            reset_unix_seconds(&r["resets_at"]).unwrap(),
            reset_unix_seconds(&r["resets_at_ms"]).unwrap()
        );
        let text = reset_unix_seconds(&r["resets_at_text"]).unwrap();
        assert!(text > 1_700_000_000);
    }

    #[test]
    fn 伪时间被拒绝() {
        assert!(reset_unix_seconds(&json!(5)).is_err());
        assert!(reset_unix_seconds(&json!(1.7e308)).is_err());
        assert!(reset_unix_seconds(&json!("not-a-date")).is_err());
    }

    #[test]
    fn 除零与多值裸表达报错() {
        let r = reply();
        assert!(eval_amount(&r, "credits.used / 0").is_err());
        assert!(eval_amount(&r, "subs.*.used").is_err());
    }

    #[test]
    fn 复杂度护栏拦截超长与深括号() {
        let long = json!({});
        let expr = "1".repeat(MAX_EXPR_LEN + 1);
        assert!(eval_amount(&long, &expr).is_err());
        let deep = "(".repeat(MAX_AST_DEPTH as usize + 2) + "1" + &")".repeat(MAX_AST_DEPTH as usize + 2);
        assert!(eval_amount(&long, &deep).is_err());
    }
}

#[cfg(test)]
mod math_func_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn abs_round_floor_ceil_scalar_and_nested_arithmetic() {
        let r = json!({"neg": -12.6, "pos": 3.2, "arr": [1, 2, 3]});
        assert_eq!(eval_amount(&r, "abs(neg)").unwrap(), 12.6);
        assert_eq!(eval_amount(&r, "abs(2 - 5)").unwrap(), 3.0);
        assert_eq!(eval_amount(&r, "$abs(-4.25)").unwrap(), 4.25);
        assert_eq!(eval_amount(&r, "floor(neg)").unwrap(), -13.0);
        assert_eq!(eval_amount(&r, "ceil(neg)").unwrap(), -12.0);
        assert_eq!(eval_amount(&r, "floor(pos) + ceil(pos)").unwrap(), 7.0);
        assert_eq!(eval_amount(&r, "round(2.5)").unwrap(), 3.0);
        // JS Math.round 与 Rust f64::round 的差异点：-2.5 -> -2
        assert_eq!(eval_amount(&r, "round(-2.5)").unwrap(), -2.0);
        assert_eq!(eval_amount(&r, "round(2.4)").unwrap(), 2.0);
        assert_eq!(eval_amount(&r, "abs(-2) * ceil(1.2) + floor(9.9)").unwrap(), 13.0);
        // 字段名恰好叫 abs 时，不带 `(` 仍按普通路径字段取值（不破坏已有字段访问）
        let named = json!({"abs": 7.5});
        assert_eq!(eval_amount(&named, "abs").unwrap(), 7.5);
    }

    #[test]
    fn len_counts_array_elements_including_null_unlike_count() {
        let r = json!({"plans": [{"q": 1}, {"q": 2}, null], "empty": [], "scalar": 5});
        assert_eq!(eval_amount(&r, "len(plans)").unwrap(), 3.0);
        assert_eq!(eval_amount(&r, "len(plans.*)").unwrap(), 3.0);
        assert_eq!(eval_amount(&r, "len(empty)").unwrap(), 0.0);
        assert_eq!(eval_amount(&r, "count(plans.*)").unwrap(), 2.0, "count 跳过 null 而 len 计入 null");
        assert_eq!(eval_amount(&r, "sum(plans.*.q)").unwrap(), 3.0);
        assert_eq!(eval_amount(&r, "len(plans) + sum(plans.*.q)").unwrap(), 6.0);
        // 参数类型误用必须明确报错，绝不静默把数组求和或把标量长度当 1
        assert!(eval_amount(&r, "abs(plans)").is_err(), "abs(数组) 应拒绝");
        assert!(eval_amount(&r, "round(arr)").is_err(), "round(数组) 应拒绝");
        assert!(eval_amount(&r, "len(scalar)").is_err(), "len(标量) 应拒绝");
    }
}
