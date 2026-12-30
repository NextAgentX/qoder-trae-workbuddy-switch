//! macOS app Tree 打包 / 解包（上游 `internal/update/delta/delta.go`：
//! `TreeOf` / `TreeOfZip` / `Unpack` / `treeHeader` / `treeMax`）。
//!
//! Tree 是 app 文件夹全部文件的首尾拼接流：头行 + 每条目（kind 字节 + uvarint 路径
//! 长度 + 路径 + 内容；符号链接内容为目标串）。目录不进流，mode 只保留可执行位
//! （`'x'` = 0755，`'f'` = 0644）。解包时拒绝任何逃逸目录、穿越 Tree 内符号链接、
//! 截断流与未知 kind。

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use super::error::DeltaError;

/// Tree 头行（上游 `treeHeader`）。
pub const TREE_HEADER: &str = "magpie tree 1\n";

/// 单条路径 / 符号链接目标字节上限（上游 `treeMax = 4096`）。
pub const TREE_MAX: usize = 4096;

const KIND_FILE: u8 = b'f';
const KIND_EXEC: u8 = b'x';
const KIND_LINK: u8 = b'l';

// ---------------------------------------------------------------------------
// uvarint（LEB128）
// ---------------------------------------------------------------------------

fn put_uvarint(mut value: u64, out: &mut Vec<u8>) {
    loop {
        let mut byte = (value & 0x7F) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn read_uvarint<R: Read>(r: &mut R) -> Result<u64, DeltaError> {
    let mut value: u64 = 0;
    let mut shift = 0u32;
    loop {
        let mut buf = [0u8; 1];
        r.read_exact(&mut buf).map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                DeltaError::malformed("tree entry truncated while reading length")
            } else {
                DeltaError::from(e)
            }
        })?;
        let byte = buf[0];
        if shift >= 64 {
            return Err(DeltaError::malformed("uvarint overflow"));
        }
        value |= ((byte & 0x7F) as u64) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
    }
}

fn read_string<R: Read>(r: &mut R) -> Result<String, DeltaError> {
    let n = read_uvarint(r)? as usize;
    if n == 0 || n > TREE_MAX {
        return Err(DeltaError::malformed(format!("tree entry name {n} bytes long")));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf).map_err(|e| {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            DeltaError::malformed("tree entry truncated while reading name")
        } else {
            DeltaError::from(e)
        }
    })?;
    String::from_utf8(buf).map_err(|e| DeltaError::malformed(format!("entry name not utf-8: {e}")))
}

// ---------------------------------------------------------------------------
// 路径校验（等价 Go `fs.ValidPath` + 上游反斜杠 / 冒号拒绝）
// ---------------------------------------------------------------------------

fn valid_tree_path(name: &str) -> bool {
    if name.is_empty() || name == "." || name.len() > TREE_MAX {
        return false;
    }
    if name.starts_with('/') || name.ends_with('/') {
        return false;
    }
    if name.contains('\\') || name.contains(':') {
        return false;
    }
    for seg in name.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return false;
        }
    }
    true
}

fn ancestors(name: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut current = name;
    while let Some(idx) = current.rfind('/') {
        current = &current[..idx];
        if !current.is_empty() {
            out.push(current);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 打包
// ---------------------------------------------------------------------------

struct TreeEntry {
    path: String,
    kind: u8,
    size: u64,
    link: String,
    content: Vec<u8>,
}

fn build_tree(entries: &mut Vec<TreeEntry>) -> Result<Vec<u8>, DeltaError> {
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let mut out = Vec::new();
    out.extend_from_slice(TREE_HEADER.as_bytes());
    for (i, e) in entries.iter().enumerate() {
        if i > 0 && entries[i - 1].path == e.path {
            return Err(DeltaError::malformed(format!("{} is there twice", e.path)));
        }
        out.push(e.kind);
        put_uvarint(e.path.len() as u64, &mut out);
        out.extend_from_slice(e.path.as_bytes());
        if e.kind == KIND_LINK {
            put_uvarint(e.link.len() as u64, &mut out);
            out.extend_from_slice(e.link.as_bytes());
            continue;
        }
        put_uvarint(e.size, &mut out);
        if e.content.len() as u64 != e.size {
            return Err(DeltaError::malformed(format!("{} changed while it was read", e.path)));
        }
        out.extend_from_slice(&e.content);
    }
    Ok(out)
}

/// 读取本地 app 目录的 Tree。
pub fn tree_of_dir(dir: &Path) -> Result<Vec<u8>, DeltaError> {
    if !dir.is_dir() {
        return Err(DeltaError::malformed(format!("{} is not a directory", dir.display())));
    }
    let mut entries: Vec<TreeEntry> = Vec::new();
    walk_dir(dir, dir, &mut entries)?;
    if entries.is_empty() {
        return Err(DeltaError::malformed("tree directory is empty"));
    }
    build_tree(&mut entries)
}

#[cfg(unix)]
fn exec_bit(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn exec_bit(_meta: &std::fs::Metadata) -> bool {
    false
}

fn walk_dir(root: &Path, dir: &Path, entries: &mut Vec<TreeEntry>) -> Result<(), DeltaError> {
    for entry in std::fs::read_dir(dir).map_err(DeltaError::from)? {
        let entry = entry.map_err(DeltaError::from)?;
        let path = entry.path();
        let rel = path.strip_prefix(root).map_err(|e| DeltaError::malformed(e.to_string()))?;
        let rel_slash = rel.to_string_lossy().replace('\\', "/");
        let meta = entry.metadata().map_err(DeltaError::from)?;

        if meta.is_dir() {
            walk_dir(root, &path, entries)?;
            continue;
        }
        let is_symlink = meta.file_type().is_symlink();
        if is_symlink {
            let target = std::fs::read_link(&path)
                .map_err(|e| DeltaError::malformed(format!("readlink {}: {e}", rel_slash)))?
                .to_string_lossy()
                .into_owned();
            if target.len() > TREE_MAX {
                return Err(DeltaError::malformed(format!("symlink target too long: {rel_slash}")));
            }
            entries.push(TreeEntry {
                path: rel_slash,
                kind: KIND_LINK,
                size: 0,
                link: target,
                content: Vec::new(),
            });
            continue;
        }
        if !meta.is_file() {
            return Err(DeltaError::malformed(format!(
                "{} is neither a file nor a symlink",
                rel_slash
            )));
        }
        let mut content = Vec::new();
        File::open(&path)
            .map_err(DeltaError::from)?
            .read_to_end(&mut content)
            .map_err(DeltaError::from)?;
        if content.len() as u64 != meta.len() {
            return Err(DeltaError::malformed(format!("{} changed while it was read", rel_slash)));
        }
        let exec = exec_bit(&meta);
        entries.push(TreeEntry {
            path: rel_slash,
            kind: if exec { KIND_EXEC } else { KIND_FILE },
            size: meta.len(),
            link: String::new(),
            content,
        });
    }
    Ok(())
}

/// 读取发布 zip（ditto 打包的 `<name>.app/`）的 Tree。
pub fn tree_of_zip(zip_path: &Path) -> Result<Vec<u8>, DeltaError> {
    let file = File::open(zip_path).map_err(DeltaError::from)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| DeltaError::malformed(e.to_string()))?;
    if archive.is_empty() {
        return Err(DeltaError::malformed("the zip is empty"));
    }

    let mut entries: Vec<TreeEntry> = Vec::new();
    let mut top: Option<String> = None;

    for i in 0..archive.len() {
        let mut zf = archive.by_index(i).map_err(|e| DeltaError::malformed(e.to_string()))?;
        let full_name = zf.name().to_string();
        let (first, rest) = match full_name.split_once('/') {
            Some((a, b)) => (a.to_string(), b.to_string()),
            None => (full_name.clone(), String::new()),
        };
        match &top {
            None => top = Some(first.clone()),
            Some(t) => {
                if *t != first {
                    return Err(DeltaError::malformed(format!(
                        "{full_name} is not in one app's folder"
                    )));
                }
            }
        }
        let top_name = top.clone().unwrap_or_default();
        if !top_name.ends_with(".app") {
            return Err(DeltaError::malformed(format!(
                "{full_name} is not in one app's folder"
            )));
        }
        // 目录条目跳过
        let is_dir = zf.is_dir() || rest.is_empty();
        if is_dir {
            continue;
        }
        let base = rest.rsplit('/').next().unwrap_or_default();
        if base.starts_with("._") || rest.starts_with("__MACOSX") {
            return Err(DeltaError::malformed(format!(
                "{full_name} holds a resource fork or attributes, which a Tree doesn't carry"
            )));
        }

        let unix_mode = zf.unix_mode().unwrap_or(0);
        const S_IFLNK: u32 = 0o120000;
        const S_IFMT: u32 = 0o170000;
        let symlink = unix_mode & S_IFMT == S_IFLNK;
        if symlink {
            let mut target = Vec::new();
            zf.by_ref()
                .take(TREE_MAX as u64)
                .read_to_end(&mut target)
                .map_err(DeltaError::from)?;
            let link = String::from_utf8_lossy(&target).into_owned();
            entries.push(TreeEntry {
                path: rest,
                kind: KIND_LINK,
                size: 0,
                link,
                content: Vec::new(),
            });
            continue;
        }
        if !zf.is_file() {
            return Err(DeltaError::malformed(format!(
                "{full_name} is neither a file nor a symlink"
            )));
        }
        let size = zf.size();
        let mut content = Vec::with_capacity(size as usize);
        zf.by_ref()
            .read_to_end(&mut content)
            .map_err(DeltaError::from)?;
        if content.len() as u64 != size {
            return Err(DeltaError::malformed(format!("{full_name} changed while it was read")));
        }
        let exec = unix_mode & 0o111 != 0;
        entries.push(TreeEntry {
            path: rest,
            kind: if exec { KIND_EXEC } else { KIND_FILE },
            size,
            link: String::new(),
            content,
        });
    }

    if entries.is_empty() {
        return Err(DeltaError::malformed("the zip is empty"));
    }
    build_tree(&mut entries)
}

// ---------------------------------------------------------------------------
// 解包
// ---------------------------------------------------------------------------

/// 把 Tree 流解包到 `dest_dir`；`dest_dir` 必须尚不存在（对齐上游 `os.Mkdir`）。
pub fn unpack_tree<R: Read>(reader: R, dest_dir: &Path) -> Result<(), DeltaError> {
    let mut br = std::io::BufReader::new(reader);
    let header_len = TREE_HEADER.as_bytes().len();
    let mut head = vec![0u8; header_len];
    br.read_exact(&mut head).map_err(|e| {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            DeltaError::malformed("not a Tree")
        } else {
            DeltaError::from(e)
        }
    })?;
    if head != TREE_HEADER.as_bytes() {
        return Err(DeltaError::malformed("not a Tree"));
    }
    if dest_dir.exists() {
        return Err(DeltaError::malformed(format!(
            "{} already exists; Tree unpack refuses to merge",
            dest_dir.display()
        )));
    }
    std::fs::create_dir_all(dest_dir).map_err(DeltaError::from)?;

    let mut links: std::collections::HashSet<String> = std::collections::HashSet::new();

    loop {
        let mut kind_buf = [0u8; 1];
        match br.read_exact(&mut kind_buf) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(DeltaError::from(e)),
        }
        let kind = kind_buf[0];
        let name = read_string(&mut br)?;
        if !valid_tree_path(&name) {
            return Err(DeltaError::malformed(format!(
                "the Tree has a path that leaves its folder: {name:?}"
            )));
        }
        for ancestor in ancestors(&name) {
            if links.contains(ancestor) {
                return Err(DeltaError::malformed(format!(
                    "the Tree writes {name} through a symlink"
                )));
            }
        }

        let target: PathBuf = dest_dir.join(std::path::Path::new(&name));
        let parent = target.parent().unwrap_or(dest_dir);
        std::fs::create_dir_all(parent).map_err(DeltaError::from)?;

        match kind {
            KIND_LINK => {
                let link = read_string(&mut br)?;
                if link.len() > TREE_MAX {
                    return Err(DeltaError::malformed("symlink target too long"));
                }
                create_symlink(&link, &target)?;
                links.insert(name);
            }
            KIND_FILE | KIND_EXEC => {
                let size = read_uvarint(&mut br)?;
                let mut opts = OpenOptions::new();
                opts.write(true).create_new(true);
                let mut file = opts.open(&target).map_err(DeltaError::from)?;
                let mut remaining = size;
                let mut chunk = vec![0u8; 8192];
                while remaining > 0 {
                    let want = remaining.min(chunk.len() as u64) as usize;
                    match br.read_exact(&mut chunk[..want]) {
                        Ok(_) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                            let _ = std::fs::remove_file(&target);
                            return Err(DeltaError::malformed("tree entry content truncated"));
                        }
                        Err(e) => {
                            let _ = std::fs::remove_file(&target);
                            return Err(DeltaError::from(e));
                        }
                    }
                    file.write_all(&chunk[..want]).map_err(DeltaError::from)?;
                    remaining -= want as u64;
                }
                file.sync_all().map_err(DeltaError::from)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = if kind == KIND_EXEC { 0o755 } else { 0o644 };
                    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode))
                        .map_err(DeltaError::from)?;
                }
            }
            other => {
                return Err(DeltaError::malformed(format!(
                    "the Tree has an entry of unknown kind {other:?}"
                )))
            }
        }
    }
}

#[cfg(unix)]
fn create_symlink(link: &str, target: &Path) -> Result<(), DeltaError> {
    std::os::unix::fs::symlink(link, target).map_err(DeltaError::from)
}

#[cfg(not(unix))]
fn create_symlink(link: &str, target: &Path) -> Result<(), DeltaError> {
    let _ = link;
    let _ = target;
    Err(DeltaError::malformed("symlink entries are not supported on this platform"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_tree_entry(out: &mut Vec<u8>, kind: u8, name: &str, content: &[u8]) {
        out.push(kind);
        out.push(name.len() as u8);
        out.extend_from_slice(name.as_bytes());
        out.push(content.len() as u8);
        out.extend_from_slice(content);
    }

    #[test]
    fn dir_tree_roundtrip_preserves_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("manifest.txt"), b"hello tree").unwrap();
        std::fs::create_dir(dir.path().join("res")).unwrap();
        std::fs::write(dir.path().join("res/icon.bin"), vec![0xDE, 0xAD, 0xBE, 0xEF]).unwrap();

        let bytes = tree_of_dir(dir.path()).unwrap();
        let dest = tempfile::tempdir().unwrap();
        let out_dir = dest.path().join("app.app");
        unpack_tree(std::io::Cursor::new(bytes), &out_dir).unwrap();

        assert_eq!(
            std::fs::read(out_dir.join("manifest.txt")).unwrap(),
            b"hello tree"
        );
        assert_eq!(
            std::fs::read(out_dir.join("res/icon.bin")).unwrap(),
            vec![0xDE, 0xAD, 0xBE, 0xEF]
        );
    }

    #[test]
    fn traversal_path_is_rejected() {
        let mut stream = Vec::new();
        stream.extend_from_slice(TREE_HEADER.as_bytes());
        write_tree_entry(&mut stream, KIND_FILE, "../evil", b"bad");
        let dest = tempfile::tempdir().unwrap();
        let err = unpack_tree(std::io::Cursor::new(stream), &dest.path().join("x")).unwrap_err();
        assert!(err.to_string().contains("leaves its folder"));
    }

    #[test]
    fn duplicate_path_entry_is_rejected() {
        let mut stream = Vec::new();
        stream.extend_from_slice(TREE_HEADER.as_bytes());
        write_tree_entry(&mut stream, KIND_FILE, "same.bin", b"one");
        write_tree_entry(&mut stream, KIND_FILE, "same.bin", b"two");
        let dest = tempfile::tempdir().unwrap();
        let err = unpack_tree(std::io::Cursor::new(stream), &dest.path().join("x")).unwrap_err();
        assert!(err.to_string().contains("already exists") || err.to_string().contains("os error"));
    }

    #[test]
    fn truncated_tree_stream_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"truncated body content here").unwrap();
        let bytes = tree_of_dir(dir.path()).unwrap();
        let cut = bytes.len() / 2;
        let dest = tempfile::tempdir().unwrap();
        let err = unpack_tree(
            std::io::Cursor::new(&bytes[..cut]),
            &dest.path().join("x"),
        )
        .unwrap_err();
        assert!(err.to_string().contains("truncated") || err.to_string().contains("Tree"));
    }

    #[test]
    fn existing_destination_is_not_merged() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        let bytes = tree_of_dir(dir.path()).unwrap();
        let dest = tempfile::tempdir().unwrap();
        std::fs::create_dir(dest.path().join("app.app")).unwrap();
        let err = unpack_tree(std::io::Cursor::new(bytes), &dest.path().join("app.app")).unwrap_err();
        assert!(err.to_string().contains("already exists"));
    }

    #[test]
    fn zip_tree_reads_single_app_folder() {
        let zip_dir = tempfile::tempdir().unwrap();
        let zip_path = zip_dir.path().join("bundle.zip");
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::FileOptions::<()>::default();
        writer
            .start_file("MyApp.app/Contents/Info.plist", options)
            .unwrap();
        writer.write_all(b"<?xml version=\"1.0\"?>").unwrap();
        writer.finish().unwrap();

        let bytes = tree_of_zip(&zip_path).unwrap();
        let dest = tempfile::tempdir().unwrap();
        let out_dir = dest.path().join("MyApp.app");
        unpack_tree(std::io::Cursor::new(bytes), &out_dir).unwrap();
        assert_eq!(
            std::fs::read(out_dir.join("Contents/Info.plist")).unwrap(),
            b"<?xml version=\"1.0\"?>"
        );
    }
}
