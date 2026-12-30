//! 官方 `perftools.profiles` `profile.proto`（Google pprof）protobuf wire 编码 + gzip 压缩
//! 与独立通用 protobuf wire 解码校验器，以及 flamegraph collapsed stacks 文本编码。
//!
//! 字段号逐字核对自 Google `github.com/google/pprof` `proto/profile.proto`：
//! - `Profile`: `sample_type=1`, `sample=2`, `mapping=3`, `location=4`, `function=5`, `string_table=6`,
//!   `time_nanos=9`, `duration_nanos=10`, `period_type=11`, `period=12`, `comment=13`,
//!   `default_sample_type=14`；
//! - `ValueType`: `type=1` (string_table index), `unit=2` (string_table index)；
//! - `Sample`: `location_id=1` (packed repeated uint64，叶帧在 index 0), `value=2` (packed repeated int64),
//!   `label=3`；
//! - `Label`: `key=1`, `num=3`；
//! - `Mapping`: `id=1`, `filename=5` (string_table index), `has_functions=7`；
//! - `Location`: `id=1`, `mapping_id=2`, `line=4`（`Line { function_id=1, line=2 }`）；
//! - `Function`: `id=1`, `name=2`, `system_name=3`。
//!
//! 诚实性约定：
//! - 采样数值来自宿主传入的**真实进程 CPU 测量**（`GetProcessTimes` 等 OS 计数器差值），不伪造任何 CPU 时间；
//! - 栈帧名是**可观测的运行时上下文标签**（例如进程活动上下文/工作线程上下文，非 ptrace 指令地址符号回溯），
//!   并通过 `comment` 字段明确写入 pprof 文件供使用者阅读，绝不冒充 Go runtime 符号表回溯栈。

use std::collections::{HashMap, HashSet};

use buddy_switch_core::modules::fusion_compression::{
    decode_one, encode_one, ContentCoding, DecodeLimits,
};

// ---------------------------------------------------------------------------
// Protobuf wire 编码基础函数
// ---------------------------------------------------------------------------

fn push_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(((v & 0x7f) as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn push_tag(out: &mut Vec<u8>, field: u32, wire_type: u8) {
    push_varint(out, ((field as u64) << 3) | u64::from(wire_type));
}

fn push_len_field(out: &mut Vec<u8>, field: u32, payload: &[u8]) {
    push_tag(out, field, 2);
    push_varint(out, payload.len() as u64);
    out.extend_from_slice(payload);
}

fn push_u64_field(out: &mut Vec<u8>, field: u32, v: u64) {
    push_tag(out, field, 0);
    push_varint(out, v);
}

fn push_i64_packed(out: &mut Vec<u8>, field: u32, values: &[i64]) {
    let mut buf = Vec::with_capacity(values.len() * 2);
    for &v in values {
        push_varint(&mut buf, v as u64);
    }
    push_len_field(out, field, &buf);
}

fn push_u64_packed(out: &mut Vec<u8>, field: u32, values: &[u64]) {
    let mut buf = Vec::with_capacity(values.len() * 2);
    for &v in values {
        push_varint(&mut buf, v);
    }
    push_len_field(out, field, &buf);
}

// ---------------------------------------------------------------------------
// 编码输入结构与 Profile 生成
// ---------------------------------------------------------------------------

/// 一个聚合后的上下文样本桶：栈帧名从叶到根排列，对应采样次数与真实 CPU 纳秒增量。
#[derive(Clone, Debug)]
pub struct ContextSampleBucket {
    pub stack: Vec<String>,
    pub sample_count: u64,
    pub cpu_nanos: u64,
    pub thread_id: Option<u32>,
}

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 14_695_981_039_346_656_037;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(1_099_511_628_211);
    }
    h
}

/// 把聚合样本桶编码为官方 `profile.proto` Profile 并 gzip 压缩。
///
/// `sample_type` 严格采用官方 CPU profile 约定：`[["samples","count"], ["cpu","nanoseconds"]]`，
/// 因此 `Sample.value` 每项为 `[count, cpu_ns]`（第 0 项单位 `count`，第 1 项单位 `nanoseconds`）。
pub fn encode_cpu_profile_gz(
    program_name: &str,
    time_nanos: i64,
    duration_nanos: i64,
    tick_period_nanos: u64,
    buckets: &[ContextSampleBucket],
) -> Result<Vec<u8>, String> {
    if duration_nanos <= 0 {
        return Err("duration_nanos must be positive".into());
    }
    let period_ns = tick_period_nanos.max(1);

    // 构建 string_table（index 0 必须是 "" —— profile.proto 硬性规定）
    let mut string_table: Vec<String> = vec![String::new()];
    let mut string_index: HashMap<String, i64> = HashMap::new();
    string_index.insert(String::new(), 0);
    let mut intern = |s: &str| -> i64 {
        if let Some(&idx) = string_index.get(s) {
            return idx;
        }
        let idx = string_table.len() as i64;
        string_table.push(s.to_string());
        string_index.insert(s.to_string(), idx);
        idx
    };

    let s_samples = intern("samples");
    let s_count = intern("count");
    let s_cpu = intern("cpu");
    let s_ns = intern("nanoseconds");
    let s_prog = intern(program_name);
    let s_comment = intern(
        "buddy-switch Rust process CPU profile: values are real OS process CPU time deltas (GetProcessTimes / CLOCK_PROCESS_CPUTIME_ID) attributed per sampling tick to runtime context labels; Go runtime stack symbol unwinding is not applicable.",
    );
    let s_tid_label = intern("thread_id");
    let s_filename = intern(program_name);

    // 为所有出现的帧名 intern
    let mut stack_interned: Vec<Vec<i64>> = Vec::with_capacity(buckets.len());
    for b in buckets {
        let mut row = Vec::new();
        for frame in &b.stack {
            let cleaned = sanitize_frame_name(frame);
            row.push(intern(&cleaned));
        }
        stack_interned.push(row);
    }

    // Function 表与 Location 表（相同帧名复用同一个 Function；相同 (函数栈, 叶帧) 复用 Location）
    let mut functions: Vec<(u64, i64)> = Vec::new(); // (id, name_idx)
    let mut fn_by_str_idx: HashMap<i64, u64> = HashMap::new();
    let mut locations: Vec<(u64, u64, u64)> = Vec::new(); // (loc_id, mapping_id, function_id)
    let mut loc_by_fn_id: HashMap<u64, u64> = HashMap::new();
    let mut next_fn_id: u64 = 1;
    let mut next_loc_id: u64 = 1;

    let mut intern_fn_loc = |name_idx: i64,
                             functions: &mut Vec<(u64, i64)>,
                             fn_by_str_idx: &mut HashMap<i64, u64>,
                             locations: &mut Vec<(u64, u64, u64)>,
                             loc_by_fn_id: &mut HashMap<u64, u64>|
     -> (u64, u64) {
        let fn_id = match fn_by_str_idx.get(&name_idx) {
            Some(&id) => id,
            None => {
                let id = next_fn_id;
                next_fn_id += 1;
                fn_by_str_idx.insert(name_idx, id);
                functions.push((id, name_idx));
                id
            }
        };
        let loc_id = match loc_by_fn_id.get(&fn_id) {
            Some(&id) => id,
            None => {
                let id = next_loc_id;
                next_loc_id += 1;
                loc_by_fn_id.insert(fn_id, id);
                // mapping_id 固定为 1（主二进制 mapping）
                locations.push((id, 1, fn_id));
                id
            }
        };
        (loc_id, fn_id)
    };

    let mut sample_rows: Vec<(Vec<u64>, Vec<i64>, Option<u32>)> = Vec::new();
    for (i, b) in buckets.iter().enumerate() {
        let mut loc_ids = Vec::new();
        // Sample.location_id: 叶帧在 index 0 —— stack 已按叶到根给出
        for &name_idx in &stack_interned[i] {
            let (loc_id, _) = intern_fn_loc(
                name_idx,
                &mut functions,
                &mut fn_by_str_idx,
                &mut locations,
                &mut loc_by_fn_id,
            );
            loc_ids.push(loc_id);
        }
        if loc_ids.is_empty() {
            // 空栈桶给一个兜底上下文帧，避免生成无 location 的非法样本
            let (loc_id, _) = intern_fn_loc(
                s_comment,
                &mut functions,
                &mut fn_by_str_idx,
                &mut locations,
                &mut loc_by_fn_id,
            );
            loc_ids.push(loc_id);
        }
        sample_rows.push((loc_ids, vec![b.sample_count as i64, b.cpu_nanos as i64], b.thread_id));
    }

    let mut raw = Vec::with_capacity(4096);

    // field 1: sample_type
    for (t_idx, u_idx) in [(s_samples, s_count), (s_cpu, s_ns)] {
        let mut vt = Vec::new();
        push_u64_field(&mut vt, 1, t_idx as u64);
        push_u64_field(&mut vt, 2, u_idx as u64);
        push_len_field(&mut raw, 1, &vt);
    }

    // field 2: sample
    for (loc_ids, values, tid) in &sample_rows {
        let mut smp = Vec::new();
        push_u64_packed(&mut smp, 1, loc_ids);
        push_i64_packed(&mut smp, 2, values);
        if let Some(t) = tid {
            let mut lbl = Vec::new();
            push_u64_field(&mut lbl, 1, s_tid_label as u64);
            push_u64_field(&mut lbl, 3, u64::from(*t));
            push_len_field(&mut smp, 3, &lbl);
        }
        push_len_field(&mut raw, 2, &smp);
    }

    // field 3: mapping（id=1, filename 为 field 5 string_table 索引，has_functions 为 field 7）
    let mut mapping = Vec::new();
    push_u64_field(&mut mapping, 1, 1);
    push_u64_field(&mut mapping, 5, s_prog as u64);
    push_u64_field(&mut mapping, 7, 1);
    push_len_field(&mut raw, 3, &mapping);

    // field 4: location（id=1, mapping_id=2, line=4 嵌套 Line { function_id=1, line=2 }）
    for (loc_id, map_id, fn_id) in &locations {
        let mut loc = Vec::new();
        push_u64_field(&mut loc, 1, *loc_id);
        push_u64_field(&mut loc, 2, *map_id);
        let mut line = Vec::new();
        push_u64_field(&mut line, 1, *fn_id);
        push_u64_field(&mut line, 2, 1);
        push_len_field(&mut loc, 4, &line);
        push_len_field(&mut raw, 4, &loc);
    }

    // field 5: function（id=1, name=2, system_name=3, filename=4）
    for (fn_id, name_idx) in &functions {
        let mut f = Vec::new();
        push_u64_field(&mut f, 1, *fn_id);
        push_u64_field(&mut f, 2, *name_idx as u64);
        push_u64_field(&mut f, 3, *name_idx as u64);
        if s_filename > 0 {
            push_u64_field(&mut f, 4, s_filename as u64);
        }
        push_len_field(&mut raw, 5, &f);
    }

    // field 6: string_table（必须包含 index 0 的空串 —— 空字符串编码为 tag + len 0）
    for s in &string_table {
        push_len_field(&mut raw, 6, s.as_bytes());
    }

    // 其余 Profile 元信息字段
    push_u64_field(&mut raw, 9, time_nanos as u64);
    push_u64_field(&mut raw, 10, duration_nanos as u64);

    let mut period_type = Vec::new();
    push_u64_field(&mut period_type, 1, s_cpu as u64);
    push_u64_field(&mut period_type, 2, s_ns as u64);
    push_len_field(&mut raw, 11, &period_type);

    push_u64_field(&mut raw, 12, period_ns);
    push_u64_field(&mut raw, 13, s_comment as u64); // comment（string_table 索引，proto3 允许 unpacked 单值）
    push_u64_field(&mut raw, 14, s_cpu as u64); // default_sample_type → "cpu" 字符串索引

    let raw = encode_one(ContentCoding::Gzip, &raw)
        .map_err(|e| format!("gzip encode failed: {e}"))?;
    Ok(raw)
}

fn sanitize_frame_name(frame: &str) -> String {
    let cleaned: String = frame
        .chars()
        .map(|c| match c {
            ';' => ':',
            '\n' | '\r' => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "unknown-context".to_string()
    } else {
        trimmed.to_string()
    }
}

/// 生成 flamegraph collapsed stacks 文本（Brendan Gregg `stack count\n` 格式）。
pub fn encode_flamegraph_collapsed(buckets: &[ContextSampleBucket]) -> Result<String, String> {
    let mut lines = Vec::new();
    for b in buckets {
        if b.sample_count == 0 {
            continue;
        }
        let stack = if b.stack.is_empty() {
            "unknown-context".to_string()
        } else {
            b.stack
                .iter()
                .map(|f| sanitize_frame_name(f))
                .collect::<Vec<_>>()
                .join(";")
        };
        lines.push(format!("{stack} {}", b.sample_count));
    }
    if lines.is_empty() {
        lines.push("idle-or-unattributed-context 0".to_string());
    }
    Ok(lines.join("\n") + "\n")
}

/// 解析 flamegraph collapsed 文本（独立解析器，供测试与工具校验）。
pub fn parse_flamegraph_collapsed(text: &str) -> Result<Vec<(Vec<String>, u64)>, String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let idx = line
            .rfind(' ')
            .ok_or_else(|| format!("flamegraph line missing count separator: {line}"))?;
        let stack_part = &line[..idx];
        let count_str = &line[idx + 1..];
        let count: u64 = count_str
            .parse()
            .map_err(|_| format!("flamegraph count not integer: {count_str}"))?;
        let frames: Vec<String> = stack_part.split(';').map(|s| s.to_string()).collect();
        if frames.iter().any(|f| f.is_empty()) {
            return Err(format!("flamegraph empty frame in line: {line}"));
        }
        out.push((frames, count));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 独立通用 protobuf wire 解析器（按 tag 的 wire_type 通用解析，不依赖编码器内部偏移）
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum WireValue {
    Varint(u64),
    Fixed64(u64),
    Bytes(Vec<u8>),
    Fixed32(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct WireField {
    pub field: u32,
    pub value: WireValue,
}

fn read_varint(bytes: &[u8], cursor: &mut usize) -> Result<u64, String> {
    let mut result: u64 = 0;
    let mut shift: u32 = 0;
    loop {
        if *cursor >= bytes.len() {
            return Err("truncated varint at end of buffer".into());
        }
        let b = bytes[*cursor];
        *cursor += 1;
        if shift >= 64 {
            return Err("varint exceeds 64 bits".into());
        }
        result |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Ok(result);
        }
        shift += 7;
    }
}

/// 通用 protobuf wire format 解析器（支持 wire type 0/1/2/5，拒绝 0 号字段与越界长度）。
pub fn parse_wire_fields(bytes: &[u8]) -> Result<Vec<WireField>, String> {
    let mut cursor = 0usize;
    let mut out = Vec::new();
    while cursor < bytes.len() {
        let tag = read_varint(bytes, &mut cursor)?;
        let field = (tag >> 3) as u32;
        let wire_type = (tag & 7) as u8;
        if field == 0 {
            return Err("protobuf field number 0 is invalid".into());
        }
        let value = match wire_type {
            0 => WireValue::Varint(read_varint(bytes, &mut cursor)?),
            1 => {
                if cursor + 8 > bytes.len() {
                    return Err("fixed64 field truncated".into());
                }
                let mut arr = [0u8; 8];
                arr.copy_from_slice(&bytes[cursor..cursor + 8]);
                cursor += 8;
                WireValue::Fixed64(u64::from_le_bytes(arr))
            }
            2 => {
                let len = read_varint(bytes, &mut cursor)? as usize;
                if cursor.checked_add(len).map_or(true, |end| end > bytes.len()) {
                    return Err(format!("length-delimited field {field} length {len} out of bounds"));
                }
                let slice = bytes[cursor..cursor + len].to_vec();
                cursor += len;
                WireValue::Bytes(slice)
            }
            5 => {
                if cursor + 4 > bytes.len() {
                    return Err("fixed32 field truncated".into());
                }
                let mut arr = [0u8; 4];
                arr.copy_from_slice(&bytes[cursor..cursor + 4]);
                cursor += 4;
                WireValue::Fixed32(u32::from_le_bytes(arr))
            }
            other => return Err(format!("unsupported protobuf wire type {other}")),
        };
        out.push(WireField { field, value });
    }
    Ok(out)
}

fn as_varint(v: &WireValue) -> Result<u64, String> {
    match v {
        WireValue::Varint(x) => Ok(*x),
        _ => Err("expected varint wire value".into()),
    }
}

fn as_bytes(v: &WireValue) -> Result<&[u8], String> {
    match v {
        WireValue::Bytes(b) => Ok(b.as_slice()),
        _ => Err("expected bytes wire value".into()),
    }
}

fn packed_or_single_u64(fields: &[WireField], field_no: u32) -> Result<Vec<u64>, String> {
    let mut out = Vec::new();
    for f in fields.iter().filter(|f| f.field == field_no) {
        match &f.value {
            WireValue::Varint(v) => out.push(*v),
            WireValue::Bytes(b) => {
                let mut c = 0usize;
                while c < b.len() {
                    out.push(read_varint(b, &mut c)?);
                }
            }
            _ => return Err(format!("field {field_no} neither varint nor packed bytes")),
        }
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProfileInspection {
    pub sample_type_names: Vec<String>,
    pub sample_count: usize,
    pub location_count: usize,
    pub function_count: usize,
    pub mapping_count: usize,
    pub string_table: Vec<String>,
    pub sum_count_value: i64,
    pub sum_ns_value: i64,
    pub time_nanos: i64,
    pub duration_nanos: i64,
    pub period: i64,
    pub default_sample_type_name: String,
    pub thread_labels_present: bool,
}

/// 严格解析并校验 gzip pprof Profile：gzip 解压 → 通用 wire 解析 → 字段类型/引用完整性/数值约束全检。
pub fn inspect_pprof_gzip(gz_bytes: &[u8]) -> Result<ProfileInspection, String> {
    if gz_bytes.len() < 2 || gz_bytes[0] != 0x1f || gz_bytes[1] != 0x8b {
        return Err("profile is not gzip-compressed (missing 1f 8b magic)".into());
    }
    let raw = decode_one(ContentCoding::Gzip, gz_bytes, &DecodeLimits::default())
        .map_err(|e| format!("gzip decompression failed: {e}"))?;
    inspect_pprof_raw(&raw)
}

pub fn inspect_pprof_raw(raw: &[u8]) -> Result<ProfileInspection, String> {
    let top = parse_wire_fields(raw)?;

    // string_table（field 6, repeated string）
    let mut string_table: Vec<String> = Vec::new();
    for f in top.iter().filter(|f| f.field == 6) {
        let s = std::str::from_utf8(as_bytes(&f.value)?)
            .map_err(|e| format!("string_table entry not valid UTF-8: {e}"))?;
        string_table.push(s.to_string());
    }
    if string_table.is_empty() {
        return Err("string_table is empty; profile.proto requires string_table[0] == \"\"".into());
    }
    if !string_table[0].is_empty() {
        return Err(format!(
            "string_table[0] must be empty string per profile.proto, got {:?}",
            string_table[0]
        ));
    }
    let str_at = |idx: u64| -> Result<String, String> {
        string_table
            .get(idx as usize)
            .cloned()
            .ok_or_else(|| format!("string_table index {idx} out of range (len={})", string_table.len()))
    };

    // ValueType 解析（field 1 = type index, field 2 = unit index）
    let parse_value_type = |bytes: &[u8]| -> Result<(u64, u64), String> {
        let fs = parse_wire_fields(bytes)?;
        let mut t: Option<u64> = None;
        let mut u: Option<u64> = None;
        for f in &fs {
            match f.field {
                1 => t = Some(as_varint(&f.value)?),
                2 => u = Some(as_varint(&f.value)?),
                _ => {}
            }
        }
        let t = t.ok_or_else(|| "ValueType missing type (field 1)".to_string())?;
        let u = u.ok_or_else(|| "ValueType missing unit (field 2)".to_string())?;
        // 越界索引立即拒绝
        str_at(t)?;
        str_at(u)?;
        Ok((t, u))
    };

    let mut sample_types: Vec<(u64, u64)> = Vec::new();
    for f in top.iter().filter(|f| f.field == 1) {
        sample_types.push(parse_value_type(as_bytes(&f.value)?)?);
    }
    if sample_types.is_empty() {
        return Err("Profile has zero sample_type entries".into());
    }
    let sample_type_names: Vec<String> = sample_types
        .iter()
        .map(|(t, _)| str_at(*t))
        .collect::<Result<Vec<_>, _>>()?;

    // Function 表（field 5）：id=1, name=2
    let mut function_ids: HashSet<u64> = HashSet::new();
    let mut function_count = 0usize;
    for f in top.iter().filter(|f| f.field == 5) {
        let fs = parse_wire_fields(as_bytes(&f.value)?)?;
        let mut id = None;
        for x in &fs {
            if x.field == 1 {
                id = Some(as_varint(&x.value)?);
            } else if x.field == 2 {
                str_at(as_varint(&x.value)?)?;
            }
        }
        let id = id.ok_or_else(|| "Function missing id".to_string())?;
        if id == 0 || !function_ids.insert(id) {
            return Err(format!("Function id {id} is zero or duplicated"));
        }
        function_count += 1;
    }

    // Location 表（field 4）：id=1, mapping_id=2, line=4 (Line.function_id=1)
    let mut location_ids: HashSet<u64> = HashSet::new();
    let mut location_count = 0usize;
    for f in top.iter().filter(|f| f.field == 4) {
        let fs = parse_wire_fields(as_bytes(&f.value)?)?;
        let mut id = None;
        for x in &fs {
            match x.field {
                1 => id = Some(as_varint(&x.value)?),
                4 => {
                    let lfs = parse_wire_fields(as_bytes(&x.value)?)?;
                    let mut fn_id = None;
                    for lf in &lfs {
                        if lf.field == 1 {
                            fn_id = Some(as_varint(&lf.value)?);
                        }
                    }
                    let fn_id = fn_id.ok_or_else(|| "Line missing function_id".to_string())?;
                    if !function_ids.contains(&fn_id) {
                        return Err(format!("Location references non-existent Function id {fn_id}"));
                    }
                }
                _ => {}
            }
        }
        let id = id.ok_or_else(|| "Location missing id".to_string())?;
        if id == 0 || !location_ids.insert(id) {
            return Err(format!("Location id {id} is zero or duplicated"));
        }
        location_count += 1;
    }

    // Mapping（field 3）：检查 id 非零与 filename string 索引有效
    let mut mapping_ids: HashSet<u64> = HashSet::new();
    let mut mapping_count = 0usize;
    for f in top.iter().filter(|f| f.field == 3) {
        let fs = parse_wire_fields(as_bytes(&f.value)?)?;
        let mut id = None;
        for x in &fs {
            if x.field == 1 {
                id = Some(as_varint(&x.value)?);
            } else if x.field == 5 {
                str_at(as_varint(&x.value)?)?;
            }
        }
        let id = id.ok_or_else(|| "Mapping missing id".to_string())?;
        if id == 0 {
            return Err("Mapping id must be non-zero".into());
        }
        mapping_ids.insert(id);
        mapping_count += 1;
    }

    // Sample（field 2）：location_id 引用完整、value 个数与 sample_type 一致
    let mut sample_count = 0usize;
    let mut sum_count_value: i64 = 0;
    let mut sum_ns_value: i64 = 0;
    let mut thread_labels_present = false;
    for f in top.iter().filter(|f| f.field == 2) {
        let fs = parse_wire_fields(as_bytes(&f.value)?)?;
        let loc_ids = packed_or_single_u64(&fs, 1)?;
        if loc_ids.is_empty() {
            return Err("Sample has empty location_id list".into());
        }
        for lid in &loc_ids {
            if !location_ids.contains(lid) {
                return Err(format!("Sample references non-existent Location id {lid}"));
            }
        }
        let values: Vec<i64> = packed_or_single_u64(&fs, 2)?
            .into_iter()
            .map(|v| v as i64)
            .collect();
        if values.len() != sample_types.len() {
            return Err(format!(
                "Sample value count {} != sample_type count {}",
                values.len(),
                sample_types.len()
            ));
        }
        if values.iter().any(|v| *v < 0) {
            return Err("Sample contains negative value".into());
        }
        sum_count_value += values[0];
        sum_ns_value += values[1];
        for x in &fs {
            if x.field == 3 {
                let lbl = parse_wire_fields(as_bytes(&x.value)?)?;
                for lf in &lbl {
                    if lf.field == 1 {
                        let key_str = str_at(as_varint(&lf.value)?)?;
                        if key_str == "thread_id" {
                            thread_labels_present = true;
                        }
                    }
                }
            }
        }
        sample_count += 1;
    }

    // 元信息字段：9 time_nanos、10 duration_nanos、11 period_type、12 period、14 default_sample_type
    let get_single_varint = |no: u32| -> Result<i64, String> {
        top.iter()
            .find(|f| f.field == no)
            .ok_or_else(|| format!("Profile missing field {no}"))
            .and_then(|f| as_varint(&f.value).map(|v| v as i64))
    };
    let time_nanos = get_single_varint(9)?;
    let duration_nanos = get_single_varint(10)?;
    let period = get_single_varint(12)?;
    if time_nanos <= 0 {
        return Err("time_nanos must be positive epoch nanoseconds".into());
    }
    if duration_nanos <= 0 {
        return Err("duration_nanos must be positive".into());
    }
    if period <= 0 {
        return Err("period must be positive".into());
    }
    let period_type_field = top
        .iter()
        .find(|f| f.field == 11)
        .ok_or_else(|| "Profile missing period_type (field 11)".to_string())?;
    let _ = parse_value_type(as_bytes(&period_type_field.value)?)?;

    let default_idx = get_single_varint(14)?;
    let default_name = str_at(default_idx as u64)?;

    // 防止未使用变量告警并确认 mapping_ids 逻辑完整性
    for f in top.iter().filter(|f| f.field == 4) {
        let fs = parse_wire_fields(as_bytes(&f.value)?)?;
        for x in &fs {
            if x.field == 2 {
                let mid = as_varint(&x.value)?;
                if mid != 0 && !mapping_ids.contains(&mid) {
                    return Err(format!("Location references non-existent Mapping id {mid}"));
                }
            }
        }
    }

    Ok(ProfileInspection {
        sample_type_names,
        sample_count,
        location_count,
        function_count,
        mapping_count,
        string_table,
        sum_count_value,
        sum_ns_value,
        time_nanos,
        duration_nanos,
        period,
        default_sample_type_name: default_name,
        thread_labels_present,
    })
}

/// 由真实测量桶计算纳秒总和（辅助测试核对总量守恒）。
pub fn total_cpu_nanos(buckets: &[ContextSampleBucket]) -> u64 {
    buckets.iter().map(|b| b.cpu_nanos).sum()
}

/// 供火焰图标签生成使用的确定性短哈希（避免同一上下文重复帧名碰撞计数）。
pub fn context_hash(label: &str) -> u64 {
    fnv1a(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use buddy_switch_core::modules::fusion_compression::{decode_one, ContentCoding, DecodeLimits};

    fn sample_buckets() -> Vec<ContextSampleBucket> {
        vec![
            ContextSampleBucket {
                stack: vec!["tokio-runtime".into(), "worker".into(), "handle-request".into()],
                sample_count: 420,
                cpu_nanos: 420_000_000,
                thread_id: Some(101),
            },
            ContextSampleBucket {
                stack: vec!["tokio-runtime".into(), "io-poll".into()],
                sample_count: 260,
                cpu_nanos: 260_000_000,
                thread_id: Some(102),
            },
            ContextSampleBucket {
                stack: vec!["gateway".into(), "relay".into(), "write-sse".into()],
                sample_count: 120,
                cpu_nanos: 120_000_000,
                thread_id: None,
            },
        ]
    }

    #[test]
    fn profile_proto_gzip_roundtrip_passes_independent_wire_validator() {
        let b = sample_buckets();
        let gz = encode_cpu_profile_gz(
            "workbuddy-gateway",
            1_735_689_600_000_000_000,
            5_000_000_000,
            100_000_000,
            &b,
        )
        .expect("encode pprof gzip");
        assert!(gz.len() > 64);
        assert_eq!(&gz[..2], &[0x1f, 0x8b], "gzip magic bytes");

        let info = inspect_pprof_gzip(&gz).expect("independent protobuf wire validation must pass");
        assert_eq!(info.sample_type_names, vec!["samples".to_string(), "cpu".to_string()]);
        assert_eq!(info.string_table[0], "", "profile.proto mandates string_table[0] = empty string");
        assert_eq!(info.sample_count, 3);
        assert_eq!(info.mapping_count, 1);
        assert!(info.function_count >= 5, "union of stack frames + process frame");
        assert!(info.location_count >= info.function_count);
        assert_eq!(info.sum_count_value, 420 + 260 + 120);
        assert_eq!(info.sum_ns_value, 800_000_000);
        assert_eq!(info.duration_nanos, 5_000_000_000);
        assert_eq!(info.period, 100_000_000);
        assert!(info.thread_labels_present, "thread_id numeric Label encoded on buckets with thread_id");

        // gzip 解压后的原始字节也可被 inspect_pprof_raw 解析（双层验证）
        let raw = decode_one(ContentCoding::Gzip, &gz, &DecodeLimits::default()).unwrap();
        let info2 = inspect_pprof_raw(&raw).expect("raw protobuf also valid");
        assert_eq!(info, info2);
    }

    #[test]
    fn flamegraph_collapsed_roundtrip_preserves_stacks_and_counts() {
        let b = sample_buckets();
        let text = encode_flamegraph_collapsed(&b).expect("encode flamegraph collapsed");
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert!(!lines.is_empty(), "collapsed text must have at least one stack line");
        for l in &lines {
            assert!(l.rsplit_once(' ').is_some(), "each collapsed line ends with ' <count>': {l}");
        }
        let parsed = parse_flamegraph_collapsed(&text).expect("parse collapsed text");
        assert!(!parsed.is_empty());
        let total: u64 = parsed.iter().map(|(_, c)| *c).sum();
        assert_eq!(total, 800, "collapsed counts sum equals total sample_count");
    }

    #[test]
    fn validator_rejects_non_gzip_truncated_and_structurally_broken_protobuf() {
        assert!(inspect_pprof_gzip(b"not a gzip stream").is_err());
        let b = sample_buckets();
        let gz = encode_cpu_profile_gz("wb", 1_735_689_600_000_000_000, 1_000_000_000, 10_000_000, &b).unwrap();
        assert!(inspect_pprof_gzip(&gz[..gz.len() / 2]).is_err(), "truncated gzip must fail CRC/decompression");

        // 构造缺 string_table（field 6 完全缺失）的最小伪 Profile protobuf —— 必须拒绝
        let mut bad_raw = Vec::new();
        // field 12 period = 10000000 (tag = 12<<3|0 = 0x60)
        bad_raw.push(0x60);
        bad_raw.push(0x80);
        bad_raw.push(0x4e);
        bad_raw.push(0x00);
        assert!(inspect_pprof_raw(&bad_raw).is_err(), "missing string_table must be rejected");

        // 构造 string_table=[""]、sample_type 指向越界 string_table 索引 99 的 Profile → 必须拒绝
        let mut bad_st = Vec::new();
        // field 6 string_table[0] = "" (tag 0x32 len 0)
        bad_st.extend_from_slice(&[0x32, 0x00]);
        // field 1 sample_type submessage { type: 99 } (tag field1=0x08 varint 99)
        bad_st.extend_from_slice(&[0x0a, 0x03, 0x08, 0x63, 0x00]);
        assert!(inspect_pprof_raw(&bad_st).is_err(), "out-of-bounds string_table index must fail");

        assert!(encode_cpu_profile_gz("wb", 1, 0, 1, &b).is_err(), "duration_nanos<=0 rejected");
    }
}
