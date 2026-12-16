//! E1 / A3 · 平台 manifest（声明式兼容清单）—— 影子双读期的对照源。
//!
//! ## 背景（方向稿 E1 / A3）
//!
//! 平台差异原先分散在后端 `product.rs` 表与前端 `registry.ts` 两处硬编码。E1 的目标是
//! 「平台 = 数据声明」：前后端共享同一份 `platforms/<id>/manifest.json`。
//!
//! **当前处于影子双读期**：旧表（[`crate::modules::product::ProductSpec`] / 前端
//! `PLATFORM_DESCRIPTORS`）仍是运行时唯一事实来源；本模块只负责**解析 manifest 并与之对拍**，
//! 对拍全绿后下一轮才删旧表（方向稿 E 实施步骤 2）。
//!
//! ## compat 段（A3 / A4）
//!
//! 每份 manifest 的 `compat` 段承载：
//! - `versions`：已验证版本区间（`min` / `max`，可空表示不设界）；
//! - `fingerprints`：认证文件 / 数据目录 / 信封格式的稳定指纹（**不含凭据内容**）；
//! - `refreshWindow`：刷新 / 保活窗口。
//!
//! [`CompatibilityStatus`] 供 A4 概览待办使用：版本落在区间内 = `Verified`，越界 =
//! `OutOfRange`，探测不到版本或版本号不可解析 = `Unknown`（保守，不判越界）。
//!
//! ## 红线
//!
//! manifest 文件本身不得承载任何凭据；本模块测试按
//! [`crate::modules::backup::contains_credential_key`] 对 manifest 原文做 0 命中断言。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 已验证版本区间（A3 声明式兼容清单）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CompatVersions {
    /// 下界（含）；`None` = 不设下界。
    #[serde(default)]
    pub min: Option<String>,
    /// 上界（含）；`None` = 不设上界。
    #[serde(default)]
    pub max: Option<String>,
}

/// 刷新 / 保活窗口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshWindow {
    /// 窗口类型：`preset`（预设档）/ `sliding`（滑动窗口）。
    pub kind: String,
    /// 窗口分钟数（可选）。
    #[serde(default)]
    pub minutes: Option<u64>,
}

/// compat 段：版本区间 + 指纹 + 刷新窗口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatManifest {
    pub versions: CompatVersions,
    pub fingerprints: Vec<String>,
    pub refresh_window: RefreshWindow,
}

/// 网关能力声明。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayManifest {
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default)]
    pub protocols: Vec<String>,
}

/// 认证文件声明：上游信封类型与必备字段（A2 预检清单的数据源）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthFileManifest {
    /// 信封类型标识（`workbuddy-session` / `trae-cloud-ide` / `qoder-cosy` …）。
    #[serde(default)]
    pub kind: String,
    /// 上游信封声明的字段名（`session-credential` / `refresh-credential` …）。
    #[serde(default)]
    pub fields: Vec<String>,
}

/// 一份平台 manifest 的解析结果（影子双读对照源）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformManifest {
    /// 平台稳定标识（与 `Product::as_str` / 前端 `Product` 对齐）。
    pub id: String,
    /// 展示名。
    pub display_name: String,
    /// 作用域路径段短标识。
    #[serde(default)]
    pub slug: Option<String>,
    /// 数据目录名。
    #[serde(default)]
    pub dir_name: Option<String>,
    /// 声明的全部作用域（顺序即 UI 展示顺序）。
    pub scopes: Vec<String>,
    /// 区域轴取值。
    pub regions: Vec<String>,
    /// 能力标识（与前端 `Capability` 联合类型逐字对齐）。
    pub capabilities: Vec<String>,
    /// 进程名指纹。
    #[serde(default)]
    pub process_names: Vec<String>,
    /// 认证文件信封声明（A2 预检清单数据源）。
    #[serde(default)]
    pub auth_file: Option<AuthFileManifest>,
    /// compat 段（A3 / A4）。
    pub compat: CompatManifest,
    #[serde(default)]
    pub gateway: Option<GatewayManifest>,
    /// 风险等级：`low` / `medium` / `high`。
    #[serde(default)]
    pub risk_level: Option<String>,
    /// 成熟度分级：`official` / `community` / `experimental`。
    #[serde(default)]
    pub level: Option<String>,
}

/// manifest 读取 / 解析失败。
#[derive(Debug)]
pub struct ManifestError {
    /// 平台 id。
    pub id: String,
    /// 可读原因。
    pub message: String,
}

impl ManifestError {
    fn new(id: &str, message: impl Into<String>) -> Self {
        Self {
            id: id.to_string(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "平台 manifest「{}」加载失败：{}", self.id, self.message)
    }
}

impl std::error::Error for ManifestError {}

/// 仓库根目录（`CARGO_MANIFEST_DIR` = `crates/buddy-switch-core`，向上两级）。
///
/// ⚠️ 仅用于测试 / 校验路径解析；打包产物不读仓库内 manifest（I2 影子双读期的约束）。
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// `<repo_root>/platforms/<id>/manifest.json`。
pub fn manifest_path(repo_root: &Path, id: &str) -> PathBuf {
    repo_root.join("platforms").join(id).join("manifest.json")
}

/// 刷新 / 保活窗口回落默认值（分钟）：manifest 缺失或未声明 `minutes` 时使用。
/// 对齐上游闲置容忍线（#275 / #270）：保活节奏必须早于上游清理闲置会话的阈值。
pub const DEFAULT_REFRESH_WINDOW_MINUTES: u64 = 30;

/// 某平台 manifest 声明的刷新 / 保活窗口分钟数；读取失败或未声明时回落
/// [`DEFAULT_REFRESH_WINDOW_MINUTES`]。
pub fn refresh_window_minutes(id: &str) -> u64 {
    load_manifest(&repo_root(), id)
        .map(|manifest| {
            manifest
                .compat
                .refresh_window
                .minutes
                .unwrap_or(DEFAULT_REFRESH_WINDOW_MINUTES)
        })
        .unwrap_or(DEFAULT_REFRESH_WINDOW_MINUTES)
}

/// 读取并解析一份内置平台 manifest。
///
/// 失败即 `Err`（fail-closed）：不补默认值、不猜字段。
pub fn load_manifest(repo_root: &Path, id: &str) -> Result<PlatformManifest, ManifestError> {
    let path = manifest_path(repo_root, id);
    let raw = std::fs::read_to_string(&path).map_err(|error| {
        ManifestError::new(id, format!("读取 {} 失败：{error}", path.display()))
    })?;
    let manifest: PlatformManifest = serde_json::from_str(&raw)
        .map_err(|error| ManifestError::new(id, format!("JSON 解析失败：{error}")))?;
    Ok(manifest)
}

/// 本地覆写文件路径：`<store>/platform_overrides/<id>.json`（A3）。
///
/// 覆写只作用于 `compat` 段；平台身份 / 作用域 / 能力等声明仍以仓库 manifest 为准。
pub fn override_path(store: &Path, id: &str) -> PathBuf {
    store.join("platform_overrides").join(format!("{id}.json"))
}

/// 覆写 compat 段允许出现的键（严格白名单；未知键拒绝，不静默忽略）。
const OVERRIDE_COMPAT_KEYS: [&str; 3] = ["versions", "fingerprints", "refreshWindow"];

/// 把本地覆写 JSON 校验后合并进 base 的 compat 段。
///
/// 非法 / 越界（版本号不可解析、下界高于上界、刷新窗口类型非法、空指纹、未知键）一律
/// 返回 `Err`；调用方应回落仓库 manifest，而不是半合并一个被污染的 compat。
pub fn apply_compat_override(
    base: &mut PlatformManifest,
    raw: &serde_json::Value,
) -> Result<(), ManifestError> {
    let Some(compat) = raw.get("compat").and_then(|value| value.as_object()) else {
        return Err(ManifestError::new(&base.id, "覆写文件缺少 compat 段"));
    };
    for key in compat.keys() {
        if !OVERRIDE_COMPAT_KEYS.contains(&key.as_str()) {
            return Err(ManifestError::new(
                &base.id,
                format!("覆写 compat 段含未知键「{key}」"),
            ));
        }
    }

    if let Some(versions) = compat.get("versions") {
        let min = versions
            .get("min")
            .and_then(|value| value.as_str())
            .map(str::to_string);
        let max = versions
            .get("max")
            .and_then(|value| value.as_str())
            .map(str::to_string);
        for bound in min.iter().chain(max.iter()) {
            if compare_versions(bound, bound).is_none() {
                return Err(ManifestError::new(
                    &base.id,
                    format!("覆写版本号「{bound}」不可解析"),
                ));
            }
        }
        if let (Some(min), Some(max)) = (&min, &max) {
            if compare_versions(min, max) == Some(std::cmp::Ordering::Greater) {
                return Err(ManifestError::new(&base.id, "覆写版本区间下界高于上界"));
            }
        }
        base.compat.versions = CompatVersions { min, max };
    }

    if let Some(fingerprints) = compat
        .get("fingerprints")
        .and_then(|value| value.as_array())
    {
        let list: Vec<String> = fingerprints
            .iter()
            .map(|value| value.as_str().unwrap_or_default().to_string())
            .collect();
        if list.iter().any(|item| item.is_empty()) {
            return Err(ManifestError::new(&base.id, "覆写指纹列表含空条目"));
        }
        base.compat.fingerprints = list;
    }

    if let Some(window) = compat.get("refreshWindow") {
        let kind = window
            .get("kind")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        if kind != "preset" && kind != "sliding" {
            return Err(ManifestError::new(
                &base.id,
                format!("覆写 refreshWindow.kind「{kind}」非法"),
            ));
        }
        let minutes = window.get("minutes").and_then(|value| value.as_u64());
        base.compat.refresh_window = RefreshWindow {
            kind: kind.to_string(),
            minutes,
        };
    }

    Ok(())
}

/// 加载仓库 manifest 并合并本地覆写（A3）。
///
/// 覆写文件缺失 ⇒ 无覆写；覆写非法 / 越界 ⇒ `Err`，由调用方回落仓库 manifest。
pub fn load_manifest_with_override(
    store: &Path,
    id: &str,
) -> Result<PlatformManifest, ManifestError> {
    let mut manifest = load_manifest(&repo_root(), id)?;
    let path = override_path(store, id);
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(_) => return Ok(manifest),
    };
    let value: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|error| ManifestError::new(id, format!("覆写 JSON 解析失败：{error}")))?;
    apply_compat_override(&mut manifest, &value)?;
    Ok(manifest)
}

/// 编译期内嵌的内置平台 manifest（打包产物不读仓库目录；与前端 `registry.ts` 同源）。
fn embedded_manifest(id: &str) -> Option<PlatformManifest> {
    let raw = match id {
        "workbuddy" => include_str!("../../../../platforms/workbuddy/manifest.json"),
        "trae" => include_str!("../../../../platforms/trae/manifest.json"),
        "qoder" => include_str!("../../../../platforms/qoder/manifest.json"),
        "doubao" => include_str!("../../../../platforms/doubao/manifest.json"),
        "loomy" => include_str!("../../../../platforms/loomy/manifest.json"),
        "raccoon" => include_str!("../../../../platforms/raccoon/manifest.json"),
        _ => return None,
    };
    Some(serde_json::from_str(raw).expect("内置平台 manifest 解析失败（编译期声明缺陷）"))
}

/// 全部内置平台 id（顺序即 UI 展示顺序）。
pub fn manifest_ids() -> &'static [&'static str] {
    &["workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon"]
}

/// 命令层只读：返回内嵌 manifest（叠加本地覆写）；未知 id 报错。
pub fn manifest_with_override(store: &Path, id: &str) -> Result<PlatformManifest, String> {
    let mut base = embedded_manifest(id).ok_or_else(|| format!("未知平台清单：{id}"))?;
    let path = override_path(store, id);
    if let Ok(raw) = std::fs::read_to_string(&path) {
        let value: serde_json::Value =
            serde_json::from_str(&raw).map_err(|error| format!("覆写 JSON 解析失败：{error}"))?;
        apply_compat_override(&mut base, &value).map_err(|error| error.to_string())?;
    }
    Ok(base)
}

/// 命令层：带覆写的兼容区间判定。
pub fn compat_status_for(
    store: &Path,
    id: &str,
    version: Option<&str>,
) -> Result<CompatibilityStatus, String> {
    let manifest = manifest_with_override(store, id)?;
    Ok(compat_status(&manifest, version))
}

/// 版本号分段比较：`1.10` > `1.9`（数值序，不是字典序）。
///
/// 任一段不可解析返回 `None`（调用方按 `Unknown` 保守处理）。
fn compare_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    let parse = |v: &str| -> Option<Vec<u64>> {
        v.split('.')
            .map(|seg| seg.parse::<u64>().ok())
            .collect::<Option<Vec<_>>>()
    };
    let a = parse(a)?;
    let b = parse(b)?;
    let len = a.len().max(b.len());
    for i in 0..len {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        match av.cmp(&bv) {
            std::cmp::Ordering::Equal => continue,
            order => return Some(order),
        }
    }
    Some(std::cmp::Ordering::Equal)
}

impl CompatVersions {
    /// 给定版本号是否落在已验证区间内（下界含、上界含）。
    ///
    /// 版本号不可解析时返回 `true`（交由 [`CompatibilityStatus::Unknown`] 分支保守处理），
    /// 避免「解析不了就误判越界」把正常客户端刷成待办。
    pub fn contains(&self, version: &str) -> bool {
        let below_min = match &self.min {
            Some(min) => compare_versions(min, version)
                .map(|order| order == std::cmp::Ordering::Greater)
                .unwrap_or(false),
            None => false,
        };
        let above_max = match &self.max {
            Some(max) => compare_versions(version, max)
                .map(|order| order == std::cmp::Ordering::Greater)
                .unwrap_or(false),
            None => false,
        };
        !below_min && !above_max
    }
}

/// A4 · 兼容性等级判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CompatibilityStatus {
    /// 版本在已验证区间内。
    Verified,
    /// 版本明确越出已验证区间。
    OutOfRange,
    /// 探测不到版本，或版本号不可解析 —— 不判越界，等待观测证据。
    Unknown,
}

/// 按 manifest 的 compat 段评估客户端版本兼容性（A4 数据侧）。
///
/// UI 待办接线由前端 / 概览 lane 负责；本函数只给判定结论。
pub fn compat_status(
    manifest: &PlatformManifest,
    client_version: Option<&str>,
) -> CompatibilityStatus {
    let Some(version) = client_version.filter(|v| !v.is_empty()) else {
        return CompatibilityStatus::Unknown;
    };
    if compare_versions(version, version).is_none() {
        return CompatibilityStatus::Unknown;
    }
    if manifest.compat.versions.contains(version) {
        CompatibilityStatus::Verified
    } else {
        CompatibilityStatus::OutOfRange
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::backup::contains_credential_key;
    use crate::modules::capability::Capability;
    use crate::modules::product::{product_spec, Product, Scope};

    /// 冻结的 6 个核心作用域 id（方向稿 §3 冻结接口；不得增删改）。
    const FROZEN_CORE_SCOPES: [&str; 6] = [
        "wb-cn",
        "wb-global",
        "trae-cn",
        "trae-global",
        "qoder-cn",
        "qoder-global",
    ];

    fn repo_root() -> PathBuf {
        super::repo_root()
    }

    /// 内置三平台：manifest 声明的作用域 / slug / 能力必须与旧 `ProductSpec` 表**逐字对齐**
    /// —— 这就是影子双读期的对拍测试（方向稿 E 验收：迁移前后行为零差异）。
    #[test]
    fn builtin_manifests_match_product_spec_table() {
        let cases = [
            (Product::Workbuddy, "workbuddy"),
            (Product::Trae, "trae"),
            (Product::Qoder, "qoder"),
        ];
        for (product, id) in cases {
            let manifest =
                load_manifest(&repo_root(), id).unwrap_or_else(|error| panic!("{error}"));
            let spec = product_spec(product);

            assert_eq!(
                manifest.slug.as_deref(),
                Some(spec.slug.as_str()),
                "{id} slug 漂移"
            );
            assert_eq!(
                manifest.scopes,
                spec.regions
                    .iter()
                    .map(|s| s.as_str().to_string())
                    .collect::<Vec<_>>(),
                "{id} 作用域表与 ProductSpec 漂移"
            );
            let want_caps: Vec<String> = spec
                .capabilities
                .iter()
                .map(|c| c.as_str().to_string())
                .collect();
            assert_eq!(
                manifest.capabilities, want_caps,
                "{id} 能力表与 ProductSpec 漂移"
            );
        }
    }

    /// 冻结接口：聚合所有内置 manifest 的作用域，必须仍是既有 6 个核心作用域，id 不变。
    #[test]
    fn core_scope_ids_are_frozen() {
        let mut collected: Vec<String> = Vec::new();
        for id in ["workbuddy", "trae", "qoder"] {
            let manifest =
                load_manifest(&repo_root(), id).unwrap_or_else(|error| panic!("{error}"));
            collected.extend(manifest.scopes);
        }
        assert_eq!(
            collected, FROZEN_CORE_SCOPES,
            "核心作用域 id 被改动 —— 违反冻结接口"
        );

        // 每个 manifest 声明的作用域都能被 `Scope::parse` 往返（表与解析器不漂移）。
        for scope in Scope::all() {
            assert_eq!(Scope::parse(scope.as_str()), Ok(scope));
        }
    }

    /// manifest 原文对凭据键集 0 命中（红线：声明文件也不许夹带凭据载体键名）。
    #[test]
    fn manifest_text_has_no_credential_keys() {
        let ids = ["workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon"];
        for id in ids {
            let raw = std::fs::read_to_string(manifest_path(&repo_root(), id))
                .unwrap_or_else(|error| panic!("读不到 {id} 的 manifest：{error}"));
            assert!(
                contains_credential_key(&raw).is_none(),
                "{id} manifest 命中凭据键 —— 违反凭据红线"
            );
        }
    }

    /// compat 版本区间：区间内通过，越界拒绝；不可解析按 Unknown 保守。
    #[test]
    fn compat_version_range_contains_and_rejects() {
        let versions = CompatVersions {
            min: Some("1.2.0".to_string()),
            max: Some("2.5.0".to_string()),
        };
        assert!(versions.contains("1.2.0"));
        assert!(versions.contains("2.5.0"));
        assert!(versions.contains("1.10.3"));
        assert!(!versions.contains("1.1.9"));
        assert!(!versions.contains("2.6.0"));

        // 不设界的区间：两侧放开。
        let unbounded = CompatVersions::default();
        assert!(unbounded.contains("0.0.1"));
        assert!(unbounded.contains("99.99.99"));
    }

    /// A4 状态判定：在区间 / 越界 / 探测不到三态。
    #[test]
    fn compat_status_covers_verified_out_of_range_unknown() {
        let manifest = load_manifest(&repo_root(), "workbuddy").unwrap();
        // 区间内版本 Verified；缺版本 / 坏版本号 ⇒ Unknown。
        assert_eq!(
            compat_status(&manifest, Some("5.5.6")),
            CompatibilityStatus::Verified
        );
        assert_eq!(compat_status(&manifest, None), CompatibilityStatus::Unknown);
        assert_eq!(
            compat_status(&manifest, Some("")),
            CompatibilityStatus::Unknown
        );
        assert_eq!(
            compat_status(&manifest, Some("not-a-version")),
            CompatibilityStatus::Unknown
        );

        // 构造一个窄区间 manifest 做 OutOfRange 分支。
        let narrow = PlatformManifest {
            compat: CompatManifest {
                versions: CompatVersions {
                    min: Some("1.0.0".to_string()),
                    max: Some("1.5.0".to_string()),
                },
                fingerprints: vec![],
                refresh_window: RefreshWindow {
                    kind: "preset".into(),
                    minutes: None,
                },
            },
            ..manifest
        };
        assert_eq!(
            compat_status(&narrow, Some("2.0.0")),
            CompatibilityStatus::OutOfRange
        );
    }

    /// B2 · 续期窗口按平台 manifest 取值；缺失 / 坏 id 回落默认 30 分钟。
    #[test]
    fn refresh_window_minutes_reads_manifest_or_falls_back() {
        let wb = load_manifest(&repo_root(), "workbuddy").unwrap();
        assert_eq!(
            refresh_window_minutes("workbuddy"),
            wb.compat
                .refresh_window
                .minutes
                .unwrap_or(DEFAULT_REFRESH_WINDOW_MINUTES)
        );
        // 未知平台不抛错，回落默认窗口。
        assert_eq!(
            refresh_window_minutes("does-not-exist"),
            DEFAULT_REFRESH_WINDOW_MINUTES
        );
    }

    /// manifest 能力取值必须是后端 `Capability` 的合法子集（防手滑写新能力名）。
    #[test]
    fn manifest_capabilities_are_known_capabilities() {
        for id in ["workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon"] {
            let manifest =
                load_manifest(&repo_root(), id).unwrap_or_else(|error| panic!("{error}"));
            for cap in &manifest.capabilities {
                assert!(
                    Capability::parse(cap).is_some(),
                    "{id} manifest 声明了未知能力「{cap}」"
                );
            }
        }
    }

    /// A3 测试隔离目录（不碰真实 `~/.buddy-switch`）。
    fn test_store(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "buddy-switch-override-{}-{}-{tag}",
            std::process::id(),
            line!()
        ))
    }

    /// A3：合法覆写收窄版本区间；重载后回落仓库 manifest 的 compat 不再被污染。
    #[test]
    fn override_narrows_compat_range_and_falls_back_cleanly() {
        let store = test_store("narrow");
        let raw = r#"{ "compat": { "versions": { "min": "5.5.2", "max": null } } }"#;
        std::fs::create_dir_all(store.join("platform_overrides")).unwrap();
        std::fs::write(override_path(&store, "workbuddy"), raw).unwrap();

        let overridden = load_manifest_with_override(&store, "workbuddy").unwrap();
        assert_eq!(overridden.compat.versions.min, Some("5.5.2".to_string()));
        assert_eq!(overridden.compat.versions.max, None);
        assert_eq!(
            compat_status(&overridden, Some("5.5.1")),
            CompatibilityStatus::OutOfRange
        );
        assert_eq!(
            compat_status(&overridden, Some("5.5.6")),
            CompatibilityStatus::Verified
        );

        // 不带覆写加载：仓库 manifest 原样返回（覆写只落在临时 store，未污染仓库副本）。
        let base = load_manifest(&repo_root(), "workbuddy").unwrap();
        assert_eq!(base.compat.versions.min, Some("5.5.2".to_string()));
    }

    /// A3：覆写版本号不可解析 ⇒ 拒绝并回落仓库 manifest（不半合并）。
    #[test]
    fn override_invalid_version_is_rejected() {
        let store = test_store("invalid");
        let raw = r#"{ "compat": { "versions": { "min": "not-a-version", "max": null } } }"#;
        std::fs::create_dir_all(store.join("platform_overrides")).unwrap();
        std::fs::write(override_path(&store, "workbuddy"), raw).unwrap();

        let result = load_manifest_with_override(&store, "workbuddy");
        assert!(result.is_err(), "不可解析的版本号必须拒绝");

        // 回落：直接读仓库 manifest 保持原样。
        let base = load_manifest(&repo_root(), "workbuddy").unwrap();
        assert_eq!(base.compat.versions.min, Some("5.5.2".to_string()));
    }

    /// A3：覆写下界高于上界 ⇒ 拒绝。
    #[test]
    fn override_min_above_max_is_rejected() {
        let store = test_store("order");
        let raw = r#"{ "compat": { "versions": { "min": "2.0.0", "max": "1.0.0" } } }"#;
        std::fs::create_dir_all(store.join("platform_overrides")).unwrap();
        std::fs::write(override_path(&store, "trae"), raw).unwrap();

        assert!(load_manifest_with_override(&store, "trae").is_err());
    }

    /// A3：覆写文件缺失 ⇒ 仓库 manifest 原样返回。
    #[test]
    fn override_missing_file_keeps_base() {
        let store = test_store("missing");
        let manifest = load_manifest_with_override(&store, "trae").unwrap();
        assert_eq!(manifest.compat.versions.min, None);
        assert_eq!(manifest.compat.versions.max, None);
    }
}
