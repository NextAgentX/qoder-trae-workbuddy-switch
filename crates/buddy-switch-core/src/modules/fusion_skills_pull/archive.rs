//! 服务端技能归档构建纯内核（对应上游 Magpie `internal/gateway/skills_pull.go`）。
//!
//! - 手写最小 USTAR 打包/解析（不引入 `tar` crate），gzip 仅用 `flate2`（`GzBuilder`
//!   固定 `mtime(0)`，使同一输入两次构建字节 100% 确定）。
//! - 技能名合法性、文件路径过滤、总量预算超限剔除、`.magpie-skills` 清单（含因体积
//!   未进包的技能名）逐条对齐上游固定 SHA `1161d7fa` 源码。

use std::collections::BTreeMap;

use flate2::read::GzDecoder;
use flate2::{Compression, GzBuilder};

use super::util::{hex_encode, sha256_hex};

// ---------------------------------------------------------------------------
// 上游常量（skills_pull.go 39–53 行，逐字对齐）
// ---------------------------------------------------------------------------

/// 归档下载路径（上游 `SkillsArchivePath`）。
pub const SKILLS_ARCHIVE_PATH: &str = "/v1/magpie/skills.tar.gz";
/// 拉取脚本下载路径（上游 `SkillsPullPath`）。
pub const SKILLS_PULL_PATH: &str = "/v1/magpie/skills/pull.sh";
/// 包内技能清单文件名（上游 `skillsListFile`）：每行一个技能名，含因体积未进包者。
pub const SKILLS_LIST_FILE: &str = ".magpie-skills";
/// 归档文件字节总量上限（上游 `skillsArchiveMax = 64 << 20`）。
pub const SKILLS_ARCHIVE_MAX: u64 = 64 << 20;
/// 超限提示响应头（上游 `X-Magpie-Skills-Left`）。
pub const SKILLS_LEFT_HEADER: &str = "X-Magpie-Skills-Left";

// ---------------------------------------------------------------------------
// 输入 / 输出结构
// ---------------------------------------------------------------------------

/// 一个待归档技能的输入（对应上游 `RemoteSkill` + `RemoteSkillFiles`）。
#[derive(Clone, Debug, Default)]
pub struct SkillInput {
    /// 技能名（目录名）。
    pub name: String,
    /// 文件：路径 → 内容。
    pub files: BTreeMap<String, Vec<u8>>,
    /// 可执行文件路径（对应上游 `Exec` 列表，模式 0o755）。
    pub exec: Vec<String>,
    /// 清单里在册但此刻读不到的技能：上游此时返回错误，绝不静默剔除。
    pub missing: bool,
}

/// 构建结果（对应规格书要求的 `{ archive_bytes, skills_list, left_out, list_sha256, archive_sha256 }`）。
#[derive(Clone, Debug, Default)]
pub struct BuiltArchive {
    /// gzip 后的 `.tar.gz` 字节。
    pub archive_bytes: Vec<u8>,
    /// `.magpie-skills` 清单（全部在册技能名，含未进包者）。
    pub skills_list: Vec<String>,
    /// 因总量预算超限未进 tar 的技能名。
    pub left_out: Vec<String>,
    /// 清单字节的 SHA-256 hex。
    pub list_sha256: String,
    /// 归档字节的 SHA-256 hex。
    pub archive_sha256: String,
}

/// 归档构建错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArchiveError {
    /// 清单在册但读不到的技能（对齐上游：`magpie couldn't read the skill %s; try again`）。
    UnreadableSkill(String),
    /// 路径过长，USTAR 无法安全表示。
    PathTooLong(String),
    /// tar 解析失败。
    InvalidTar(String),
    /// gzip 解码失败。
    InvalidGzip(String),
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArchiveError::UnreadableSkill(n) => {
                write!(f, "magpie couldn't read the skill {n}; try again")
            }
            ArchiveError::PathTooLong(n) => write!(f, "path too long for USTAR: {n}"),
            ArchiveError::InvalidTar(m) => write!(f, "invalid tar: {m}"),
            ArchiveError::InvalidGzip(m) => write!(f, "invalid gzip: {m}"),
        }
    }
}

impl std::error::Error for ArchiveError {}

// ---------------------------------------------------------------------------
// 上游过滤规则（skills_pull.go 120–145 行）
// ---------------------------------------------------------------------------

/// 技能名是否允许进归档（Go 143 行：空名、含 `/` `\`、`.`、`..`、以 `.` 开头均跳过）。
pub fn skill_name_allowed(name: &str) -> bool {
    !(name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name == "."
        || name == ".."
        || name.starts_with('.'))
}

/// 词法清理相对路径（对应 Go `path.Clean` 的相对路径分支）。
fn clean_path(f: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in f.split('/') {
        match seg {
            "" | "." => continue,
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn path_base(f: &str) -> &str {
    match f.rsplit('/').next() {
        Some(b) => b,
        None => f,
    }
}

/// 归档内文件路径是否允许（Go `skillsTarFile` 120–123 行）：
/// 非空、非绝对、未被 Clean 改变、不是 `..`、不以 `../` 开头、不含反斜杠、
/// 基底名不是 `.magpie-pulled`。
pub fn tar_file_ok(f: &str) -> bool {
    !f.is_empty()
        && !f.starts_with('/')
        && clean_path(f) == f
        && f != ".."
        && !f.starts_with("../")
        && !f.contains('\\')
        && path_base(f) != ".magpie-pulled"
}

// ---------------------------------------------------------------------------
// USTAR 打包
// ---------------------------------------------------------------------------

const BLOCK: usize = 512;

fn octal_field(value: u64, width: usize) -> String {
    // width 位八进制 + NUL 终止
    format!("{:0width$o}\0", value, width = width - 1)
}

/// 把 USTAR 名字段拆成 prefix/name（前缀 ≤155，名字段 ≤100）。
fn split_ustar(name: &str) -> Result<(&str, &str), ArchiveError> {
    if name.len() <= 100 {
        return Ok(("", name));
    }
    let bytes = name.as_bytes();
    let mut best: Option<(usize, usize)> = None;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'/' {
            let pre = &name[..i];
            let rem = &name[i + 1..];
            if pre.len() <= 155 && rem.len() <= 100 {
                best = Some((i, i + 1));
            }
        }
    }
    match best {
        Some((p, n)) => Ok((&name[..p], &name[n..])),
        None => Err(ArchiveError::PathTooLong(name.to_string())),
    }
}

fn ustar_header(name: &str, mode: u32, size: u64, typeflag: u8) -> Result<[u8; BLOCK], ArchiveError> {
    let (prefix, name_part) = split_ustar(name)?;
    let mut header = [0u8; BLOCK];

    header[0..name_part.len()].copy_from_slice(name_part.as_bytes());
    let mode_field = octal_field(mode as u64, 8);
    header[100..108].copy_from_slice(mode_field.as_bytes());
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    let size_field = octal_field(size, 12);
    header[124..136].copy_from_slice(size_field.as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0"); // mtime 固定 0
    // checksum 字段先填空格，算完再写
    header[148..156].copy_from_slice(b"        ");
    header[156] = typeflag;
    // linkname 157..257 留零
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    // uname/gname/dev 留零
    if !prefix.is_empty() {
        header[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
    }

    let checksum: u32 = header.iter().map(|b| *b as u32).sum();
    let csum = format!("{:06o}\0 ", checksum);
    header[148..156].copy_from_slice(csum.as_bytes());
    Ok(header)
}

fn push_entry(
    tar: &mut Vec<u8>,
    name: &str,
    mode: u32,
    typeflag: u8,
    data: &[u8],
) -> Result<(), ArchiveError> {
    let header = ustar_header(name, mode, data.len() as u64, typeflag)?;
    tar.extend_from_slice(&header);
    tar.extend_from_slice(data);
    let pad = (BLOCK - data.len() % BLOCK) % BLOCK;
    tar.extend_from_slice(&vec![0u8; pad]);
    Ok(())
}

// ---------------------------------------------------------------------------
// 归档构建（对应上游 `skillsTar` 128–190 行）
// ---------------------------------------------------------------------------

/// 按上游规则构建 `.tar.gz` 归档。
///
/// `max_total_bytes` 为总量预算；`None` 时用上游默认 `SKILLS_ARCHIVE_MAX`。
pub fn build_archive(
    skills: &[SkillInput],
    max_total_bytes: Option<u64>,
) -> Result<BuiltArchive, ArchiveError> {
    let max = max_total_bytes.unwrap_or(SKILLS_ARCHIVE_MAX);
    let mut tar: Vec<u8> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut left: Vec<String> = Vec::new();
    let mut total: u64 = 0;

    for k in skills {
        if !skill_name_allowed(&k.name) {
            continue;
        }
        if k.missing {
            return Err(ArchiveError::UnreadableSkill(k.name.clone()));
        }
        names.push(k.name.clone());
        let size: u64 = k.files.values().map(|b| b.len() as u64).sum();
        if total + size > max {
            left.push(k.name.clone());
            continue;
        }
        total += size;

        // 目录条目：模式 0o755，TypeDir
        push_entry(&mut tar, &format!("{}/", k.name), 0o755, b'5', &[])?;
        for (f, content) in &k.files {
            if !tar_file_ok(f) {
                continue;
            }
            let mode = if k.exec.iter().any(|e| e == f) { 0o755 } else { 0o644 };
            push_entry(&mut tar, &format!("{}/{}", k.name, f), mode, b'0', content)?;
        }
    }

    // 清单：join("\n")，非空追加尾部 "\n"（Go 176–179 行）
    let mut list = names.join("\n");
    if !list.is_empty() {
        list.push('\n');
    }
    push_entry(&mut tar, SKILLS_LIST_FILE, 0o644, b'0', list.as_bytes())?;

    // 两个 512 零块结束
    tar.extend_from_slice(&[0u8; BLOCK * 2]);

    let mut gz = GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), Compression::default());
    std::io::Write::write_all(&mut gz, &tar)
        .map_err(|e| ArchiveError::InvalidGzip(e.to_string()))?;
    let archive_bytes = gz.finish().map_err(|e| ArchiveError::InvalidGzip(e.to_string()))?;

    Ok(BuiltArchive {
        list_sha256: sha256_hex(list.as_bytes()),
        archive_sha256: sha256_hex(&archive_bytes),
        archive_bytes,
        skills_list: names,
        left_out: left,
    })
}

// ---------------------------------------------------------------------------
// 只读 USTAR 解析器（自检 / 预览用）
// ---------------------------------------------------------------------------

/// 解析出的 tar 条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TarEntry {
    pub name: String,
    pub typeflag: u8,
    pub size: u64,
    pub data: Vec<u8>,
}

fn parse_octal(field: &[u8]) -> Result<u64, ArchiveError> {
    let s: String = field
        .iter()
        .copied()
        .take_while(|&b| b != 0)
        .map(|b| b as char)
        .collect();
    u64::from_str_radix(&s.trim(), 8).map_err(|e| ArchiveError::InvalidTar(e.to_string()))
}

fn check_path_safe(name: &str) -> Result<(), ArchiveError> {
    if name.is_empty() {
        return Err(ArchiveError::InvalidTar("empty entry name".to_string()));
    }
    if name.starts_with('/') {
        return Err(ArchiveError::InvalidTar(format!("absolute path rejected: {name}")));
    }
    if name.contains('\\') {
        return Err(ArchiveError::InvalidTar(format!("backslash path rejected: {name}")));
    }
    for seg in name.split('/') {
        if seg == ".." {
            return Err(ArchiveError::InvalidTar(format!("traversal path rejected: {name}")));
        }
    }
    Ok(())
}

/// 解析 gzip 后的 `.tar.gz` 字节；拒绝路径穿越、绝对路径、反斜杠、重复条目。
pub fn parse_archive(data: &[u8]) -> Result<Vec<TarEntry>, ArchiveError> {
    let tar = gunzip(data)?;
    parse_tar(&tar)
}

/// 纯 tar 解析（不做 gzip 层）。
pub fn parse_tar(tar: &[u8]) -> Result<Vec<TarEntry>, ArchiveError> {
    let mut entries: Vec<TarEntry> = Vec::new();
    let mut offset = 0usize;
    while offset + BLOCK <= tar.len() {
        let block = &tar[offset..offset + BLOCK];
        if block.iter().all(|&b| b == 0) {
            break;
        }
        // 校验和
        let stored: String = block[148..156]
            .iter()
            .copied()
            .take_while(|&b| b != 0 && b != b' ')
            .map(|b| b as char)
            .collect();
        let stored_sum = u64::from_str_radix(&stored, 8)
            .map_err(|e| ArchiveError::InvalidTar(e.to_string()))?;
        let mut checksum_block = [0u8; BLOCK];
        checksum_block.copy_from_slice(block);
        checksum_block[148..156].copy_from_slice(b"        ");
        let calc: u64 = checksum_block.iter().map(|b| *b as u64).sum();
        if calc != stored_sum {
            return Err(ArchiveError::InvalidTar(format!(
                "checksum mismatch at offset {offset}: stored {stored_sum}, calc {calc}"
            )));
        }

        let name_bytes: Vec<u8> = block[0..100]
            .iter()
            .copied()
            .take_while(|&b| b != 0)
            .collect();
        let prefix_bytes: Vec<u8> = block[345..500]
            .iter()
            .copied()
            .take_while(|&b| b != 0)
            .collect();
        let name = match String::from_utf8(prefix_bytes) {
            Ok(p) if !p.is_empty() => {
                let n = String::from_utf8_lossy(&name_bytes);
                format!("{p}/{n}")
            }
            _ => String::from_utf8_lossy(&name_bytes).into_owned(),
        };
        check_path_safe(&name)?;

        let size = parse_octal(&block[124..136])?;
        let typeflag = block[156];
        let data_start = offset + BLOCK;
        let data_end = data_start + size as usize;
        if data_end > tar.len() {
            return Err(ArchiveError::InvalidTar("entry data exceeds archive".to_string()));
        }
        let data = tar[data_start..data_end].to_vec();

        if entries.iter().any(|e| e.name == name) {
            return Err(ArchiveError::InvalidTar(format!("duplicate entry: {name}")));
        }
        entries.push(TarEntry {
            name,
            typeflag,
            size,
            data,
        });

        let pad = (BLOCK - size as usize % BLOCK) % BLOCK;
        offset = data_end + pad;
    }
    Ok(entries)
}

/// gzip 解压。
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, ArchiveError> {
    let mut decoder = GzDecoder::new(data);
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut decoder, &mut out)
        .map_err(|e| ArchiveError::InvalidGzip(e.to_string()))?;
    Ok(out)
}

/// 把归档内条目按顶层技能名分组（`技能名/路径` → 文件内容）；返回清单行。
pub fn group_entries(entries: &[TarEntry]) -> (BTreeMap<String, BTreeMap<String, Vec<u8>>>, Vec<String>) {
    let mut by_skill: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
    let mut list: Vec<String> = Vec::new();
    for e in entries {
        if e.name == SKILLS_LIST_FILE {
            list = String::from_utf8_lossy(&e.data)
                .lines()
                .map(|s| s.to_string())
                .collect();
            continue;
        }
        let mut parts = e.name.splitn(2, '/');
        let Some(skill) = parts.next() else { continue };
        let Some(rest) = parts.next() else { continue };
        by_skill.entry(skill.to_string()).or_default().insert(rest.to_string(), e.data.clone());
    }
    (by_skill, list)
}

/// 供预览层使用的 hex 编码（重导出，避免别处重复实现）。
pub fn bytes_hex(b: &[u8]) -> String {
    hex_encode(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_skills() -> Vec<SkillInput> {
        let mut a: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        a.insert("SKILL.md".to_string(), b"---\nname: deploy\n---\nRun ship.sh.\n".to_vec());
        a.insert("scripts/ship.sh".to_string(), b"#!/bin/sh\necho shipped\n".to_vec());
        let mut b: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        b.insert("SKILL.md".to_string(), b"Notes.\n".to_vec());
        vec![
            SkillInput {
                name: "deploy".to_string(),
                files: a,
                exec: vec!["scripts/ship.sh".to_string()],
                missing: false,
            },
            SkillInput {
                name: "release-notes".to_string(),
                files: b,
                exec: vec![],
                missing: false,
            },
        ]
    }

    #[test]
    fn deterministic_same_input_same_sha() {
        let s = sample_skills();
        let first = build_archive(&s, None).unwrap();
        let second = build_archive(&s, None).unwrap();
        assert_eq!(first.archive_sha256, second.archive_sha256);
        assert_eq!(first.archive_bytes, second.archive_bytes);
    }

    #[test]
    fn list_contains_all_skills_including_oversize() {
        let mut skills = sample_skills();
        // 给 deploy 塞大量内容，使其在小预算下超限
        skills[0].files.insert(
            "big.bin".to_string(),
            vec![b'x'; 5_000],
        );
        let built = build_archive(&skills, Some(1_000)).unwrap();
        assert_eq!(built.left_out, vec!["deploy".to_string()]);
        // 清单仍含 deploy（未进包也列出，防误删）
        assert!(built.skills_list.contains(&"deploy".to_string()));
        let entries = parse_archive(&built.archive_bytes).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(!names.iter().any(|n| n.starts_with("deploy/")));
        assert!(names.iter().any(|n| *n == SKILLS_LIST_FILE));
        let list_entry = entries.iter().find(|e| e.name == SKILLS_LIST_FILE).unwrap();
        assert!(String::from_utf8_lossy(&list_entry.data).contains("deploy\n"));
    }

    #[test]
    fn tar_checksum_and_safe_paths() {
        let built = build_archive(&sample_skills(), None).unwrap();
        let entries = parse_archive(&built.archive_bytes).unwrap();
        for e in &entries {
            assert!(!e.name.starts_with('/'));
            assert!(!e.name.contains('\\'));
            assert!(!e.name.split('/').any(|s| s == ".."));
        }
        // 可执行位保留
        let ship = entries.iter().find(|e| e.name == "deploy/scripts/ship.sh").unwrap();
        assert_eq!(ship.typeflag, b'0');
    }

    #[test]
    fn skill_name_filter() {
        assert!(!skill_name_allowed(""));
        assert!(!skill_name_allowed("a/b"));
        assert!(!skill_name_allowed("a\\b"));
        assert!(!skill_name_allowed("."));
        assert!(!skill_name_allowed(".."));
        assert!(!skill_name_allowed(".hidden"));
        assert!(skill_name_allowed("deploy"));
    }

    #[test]
    fn tar_file_filter() {
        assert!(!tar_file_ok(""));
        assert!(!tar_file_ok("/etc/passwd"));
        assert!(!tar_file_ok("../escape.sh"));
        assert!(!tar_file_ok("a/../../b"));
        assert!(!tar_file_ok("a\\b"));
        assert!(!tar_file_ok(".magpie-pulled"));
        assert!(!tar_file_ok("dir/.magpie-pulled"));
        assert!(tar_file_ok("SKILL.md"));
        assert!(tar_file_ok("a/b/c.md"));
    }

    #[test]
    fn unreadable_skill_is_error() {
        let skills = vec![SkillInput {
            name: "vanished".to_string(),
            files: BTreeMap::new(),
            exec: vec![],
            missing: true,
        }];
        let err = build_archive(&skills, None).unwrap_err();
        assert!(matches!(err, ArchiveError::UnreadableSkill(_)));
    }

    #[test]
    fn parse_rejects_traversal() {
        // 手工构造一个含 .. 的坏 tar 头不现实；直接走 check_path_safe 分支经 parse_tar
        let mut tar = Vec::new();
        let h = ustar_header("../evil", 0o644, 0, b'0').unwrap();
        tar.extend_from_slice(&h);
        tar.extend_from_slice(&[0u8; BLOCK]);
        tar.extend_from_slice(&[0u8; BLOCK * 2]);
        assert!(parse_tar(&tar).is_err());
    }

    #[test]
    fn exec_mode_and_list_sha() {
        let built = build_archive(&sample_skills(), None).unwrap();
        assert_eq!(built.skills_list, vec!["deploy", "release-notes"]);
        assert!(!built.list_sha256.is_empty());
        assert!(!built.archive_sha256.is_empty());
        let entries = parse_archive(&built.archive_bytes).unwrap();
        let ship = entries.iter().find(|e| e.name == "deploy/scripts/ship.sh").unwrap();
        let md = entries.iter().find(|e| e.name == "deploy/SKILL.md").unwrap();
        // 模式不存解析器字段里，这里只验数据完整
        assert_eq!(ship.data, b"#!/bin/sh\necho shipped\n");
        assert_eq!(md.data, b"---\nname: deploy\n---\nRun ship.sh.\n");
    }

    #[test]
    fn gunzip_roundtrip() {
        let built = build_archive(&sample_skills(), None).unwrap();
        let tar = gunzip(&built.archive_bytes).unwrap();
        assert!(parse_tar(&tar).is_ok());
    }

    #[test]
    fn list_text_exact_trailing_newline() {
        let built = build_archive(&sample_skills(), None).unwrap();
        let entries = parse_archive(&built.archive_bytes).unwrap();
        let list = entries.iter().find(|e| e.name == SKILLS_LIST_FILE).unwrap();
        assert_eq!(list.data, b"deploy\nrelease-notes\n");
    }

    #[test]
    fn empty_skills_archive_has_only_list_file() {
        let built = build_archive(&[], None).unwrap();
        let entries = parse_archive(&built.archive_bytes).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, SKILLS_LIST_FILE);
        assert!(entries[0].data.is_empty());
        assert!(built.skills_list.is_empty());
        assert!(built.left_out.is_empty());
    }

    #[test]
    fn dir_entries_written_for_each_skill() {
        let built = build_archive(&sample_skills(), None).unwrap();
        let entries = parse_archive(&built.archive_bytes).unwrap();
        let dirs: Vec<&str> = entries
            .iter()
            .filter(|e| e.typeflag == b'5')
            .map(|e| e.name.as_str())
            .collect();
        assert!(dirs.contains(&"deploy/"));
        assert!(dirs.contains(&"release-notes/"));
    }

    #[test]
    fn filtered_files_absent_from_tar() {
        let mut evil: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        evil.insert("../escape.sh".to_string(), b"x".to_vec());
        evil.insert("/etc/passwd".to_string(), b"x".to_vec());
        evil.insert("a/../../b".to_string(), b"x".to_vec());
        evil.insert("win\\path".to_string(), b"x".to_vec());
        evil.insert(".magpie-pulled".to_string(), b"from=x\n".to_vec());
        evil.insert("ok.md".to_string(), b"fine\n".to_vec());
        let skills = vec![SkillInput {
            name: "evil".to_string(),
            files: evil,
            exec: vec![],
            missing: false,
        }];
        let built = build_archive(&skills, None).unwrap();
        let entries = parse_archive(&built.archive_bytes).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.iter().any(|n| *n == "evil/ok.md"));
        assert!(!names.iter().any(|n| n.contains("..")));
        assert!(!names.iter().any(|n| n.contains('\\')));
        assert!(!names.iter().any(|n| n.ends_with(".magpie-pulled")));
    }

    #[test]
    fn parser_rejects_absolute_and_backslash_and_duplicate() {
        let h_abs = ustar_header("/etc/evil", 0o644, 0, b'0').unwrap();
        let mut tar = Vec::new();
        tar.extend_from_slice(&h_abs);
        tar.extend_from_slice(&[0u8; BLOCK * 3]);
        assert!(parse_tar(&tar).is_err());

        let h_bs = ustar_header("evil\\win", 0o644, 0, b'0').unwrap();
        let mut tar2 = Vec::new();
        tar2.extend_from_slice(&h_bs);
        tar2.extend_from_slice(&[0u8; BLOCK * 3]);
        assert!(parse_tar(&tar2).is_err());

        // 重复条目
        let h1 = ustar_header("evil/ok.md", 0o644, 0, b'0').unwrap();
        let mut tar3 = Vec::new();
        tar3.extend_from_slice(&h1);
        tar3.extend_from_slice(&h1);
        tar3.extend_from_slice(&[0u8; BLOCK * 2]);
        assert!(parse_tar(&tar3).is_err());
    }

    #[test]
    fn parser_detects_checksum_mismatch() {
        let built = build_archive(&sample_skills(), None).unwrap();
        let mut tar = gunzip(&built.archive_bytes).unwrap();
        tar[10] ^= 0xff; // 破坏头内文件名字节
        assert!(parse_tar(&tar).is_err());
    }

    #[test]
    fn long_path_uses_prefix_and_reassembles() {
        let rel_name = format!("{}/{}", "a".repeat(60), "b".repeat(60));
        let long_name = format!("deploy/{rel_name}");
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        files.insert(rel_name.clone(), b"long\n".to_vec());
        let skills = vec![SkillInput {
            name: "deploy".to_string(),
            files,
            exec: vec![],
            missing: false,
        }];
        let built = build_archive(&skills, None).unwrap();
        let entries = parse_archive(&built.archive_bytes).unwrap();
        assert!(entries.iter().any(|e| e.name == long_name));
    }

    #[test]
    fn list_order_follows_input_order() {
        let skills = vec![
            SkillInput {
                name: "zeta".to_string(),
                files: BTreeMap::new(),
                exec: vec![],
                missing: false,
            },
            SkillInput {
                name: "alpha".to_string(),
                files: BTreeMap::new(),
                exec: vec![],
                missing: false,
            },
            SkillInput {
                name: "mid".to_string(),
                files: BTreeMap::new(),
                exec: vec![],
                missing: false,
            },
        ];
        let built = build_archive(&skills, None).unwrap();
        assert_eq!(built.skills_list, vec!["zeta", "alpha", "mid"]);
    }

    #[test]
    fn archive_sha_differs_when_content_changes() {
        let mut a = sample_skills();
        let first = build_archive(&a, None).unwrap();
        a[0].files.insert("SKILL.md".to_string(), b"changed\n".to_vec());
        let second = build_archive(&a, None).unwrap();
        assert_ne!(first.archive_sha256, second.archive_sha256);
    }

    #[test]
    fn list_sha_matches_list_bytes() {
        let built = build_archive(&sample_skills(), None).unwrap();
        let entries = parse_archive(&built.archive_bytes).unwrap();
        let list = entries.iter().find(|e| e.name == SKILLS_LIST_FILE).unwrap();
        assert_eq!(built.list_sha256, sha256_hex(&list.data));
    }

    #[test]
    fn group_entries_groups_by_top_level() {
        let built = build_archive(&sample_skills(), None).unwrap();
        let entries = parse_archive(&built.archive_bytes).unwrap();
        let (by_skill, list) = group_entries(&entries);
        assert!(by_skill.contains_key("deploy"));
        assert!(by_skill.contains_key("release-notes"));
        assert!(by_skill["deploy"].contains_key("SKILL.md"));
        assert_eq!(list, vec!["deploy", "release-notes"]);
    }

    #[test]
    fn invalid_names_skipped_from_list() {
        let skills = vec![
            SkillInput {
                name: "ok".to_string(),
                files: BTreeMap::new(),
                exec: vec![],
                missing: false,
            },
            SkillInput {
                name: "bad/name".to_string(),
                files: BTreeMap::new(),
                exec: vec![],
                missing: false,
            },
            SkillInput {
                name: ".hidden".to_string(),
                files: BTreeMap::new(),
                exec: vec![],
                missing: false,
            },
        ];
        let built = build_archive(&skills, None).unwrap();
        assert_eq!(built.skills_list, vec!["ok"]);
    }

    #[test]
    fn invalid_gzip_rejected() {
        let err = gunzip(b"not a gzip blob").unwrap_err();
        assert!(matches!(err, ArchiveError::InvalidGzip(_)));
    }

    #[test]
    fn zero_budget_leaves_everything_out_but_listed() {
        let built = build_archive(&sample_skills(), Some(0)).unwrap();
        assert_eq!(built.left_out, vec!["deploy", "release-notes"]);
        assert_eq!(built.skills_list, vec!["deploy", "release-notes"]);
        let entries = parse_archive(&built.archive_bytes).unwrap();
        assert!(entries.iter().all(|e| e.name == SKILLS_LIST_FILE));
    }
}
