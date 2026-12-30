//! 客户端差分升级编排（上游 `internal/update/patch.go`：`patchFor` / `patchTo` /
//! `patchedBinary` / `patchedApp`）。
//!
//! 流程：先验签名 → 拉清单 → 按本地文件 SHA-256 选补丁 → 验补丁字节哈希 →
//! 应用补丁并校验目标 SHA-256（Tree 补丁再解包 + 平台签名检查）；任一失败记录
//! 具体原因并安全回退整包，半补丁产物一律删除。
//!
//! 纯核心逻辑：HTTP 下载通过可注入 [`AssetFetcher`] 抽象，测试用内存 Mock，
//! 生产可接 [`HttpAssetFetcher`]。不做 Tauri 命令 / server 路由接线。

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use super::codec;
use super::error::DeltaError;
use super::manifest::{Manifest, Patch, MANIFEST_NAME};
use super::tree;
use super::verify::{
    DenyByDefaultPlatformCheck, ManifestSignatureVerifier, PlatformSignatureCheck, Sha256Sums,
};

/// 拉取发布资产的抽象（生产接 HTTP，测试接内存 Mock）。
pub trait AssetFetcher: Send + Sync {
    /// 按官方基址 + 资产名拉取；返回 HTTP 状态码与字节体。
    fn fetch(&self, official_base_url: &str, asset_name: &str) -> Result<FetchReply, String>;
}

/// 一次资产拉取的回复。
pub struct FetchReply {
    pub status: u16,
    pub body: Vec<u8>,
}

/// 发布资产条目（哈希来自签名清单，不用 feed 自报）。
#[derive(Clone, Debug)]
pub struct ReleaseAsset {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

/// 待升级的发布信息。
#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub version: String,
    /// 官方更新源基址（`http(s)://host[:port]`）；host 必须落在白名单内。
    pub official_base_url: String,
    pub assets: Vec<ReleaseAsset>,
}

impl ReleaseInfo {
    fn asset(&self, name: &str) -> Option<&ReleaseAsset> {
        self.assets.iter().find(|a| a.name == name)
    }
}

/// 单步执行记录（回退原因必须非空、可排障）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct StepRecord {
    pub stage: String,
    pub outcome: String,
    pub reason: String,
}

/// 升级结果报告。
#[derive(Debug, Clone, serde::Serialize)]
pub struct UpgradeReport {
    pub version: String,
    pub asset: String,
    pub used_patch: bool,
    pub upgraded: bool,
    pub steps: Vec<StepRecord>,
}

/// 升级输入。
pub struct DeltaUpgradeInput {
    /// 本地已安装二进制路径（binary 模式）。
    pub current_exe: Option<PathBuf>,
    /// 已读入内存的本地字节（与 `current_exe` 二选一；优先 `base_bytes`）。
    pub base_bytes: Option<Vec<u8>>,
    /// 待升级发布。
    pub release: ReleaseInfo,
    /// 目标资产名。
    pub asset: String,
    /// `SHA256SUMS` 字节。
    pub sums_bytes: Vec<u8>,
    /// `SHA256SUMS` 签名字节。
    pub signature_bytes: Vec<u8>,
    /// 暂存产物输出路径（文件或 Tree 解包目录）。
    pub out_path: PathBuf,
    /// Tree 模式：`app_dir` 为当前已安装 app 目录，基线取其 Tree。
    pub tree_mode: bool,
    pub app_dir: Option<PathBuf>,
}

fn host_of(url: &str) -> Option<String> {
    let after = url.split("://").nth(1)?;
    let host_port = after.split('/').next()?;
    let host = match host_port.split_once(':') {
        Some((h, _)) => h,
        None => host_port,
    };
    Some(host.to_ascii_lowercase())
}

fn join_url(base: &str, name: &str) -> String {
    let base = base.trim_end_matches('/');
    format!("{base}/{name}")
}

/// 差分升级编排器。
pub struct DeltaUpdater {
    allowed_hosts: Vec<String>,
    fetcher: Box<dyn AssetFetcher>,
    verifier: Option<Box<dyn ManifestSignatureVerifier>>,
    platform_check: Option<Box<dyn PlatformSignatureCheck>>,
    max_output_bytes: usize,
}

impl DeltaUpdater {
    /// 构造编排器。
    ///
    /// `allowed_official_hosts`：官方白名单 host（小写）；不在名单内的请求 URL
    /// 直接拒绝，且**不会**调用 fetcher（禁走镜像）。
    pub fn new(
        allowed_official_hosts: Vec<String>,
        fetcher: Box<dyn AssetFetcher>,
        verifier: Option<Box<dyn ManifestSignatureVerifier>>,
        platform_check: Option<Box<dyn PlatformSignatureCheck>>,
        max_output_bytes: usize,
    ) -> Self {
        Self {
            allowed_hosts: allowed_official_hosts
                .into_iter()
                .map(|h| h.to_ascii_lowercase())
                .collect(),
            fetcher,
            verifier,
            platform_check,
            max_output_bytes,
        }
    }

    /// 校验 URL host 是否在官方白名单内；不在则返回拒绝原因，且不触发下载。
    fn ensure_official(&self, base_url: &str) -> Result<(), String> {
        let host = host_of(base_url).ok_or_else(|| format!("cannot parse update source: {base_url}"))?;
        if self.allowed_hosts.iter().any(|h| h == &host) {
            Ok(())
        } else {
            Err(format!("mirror refused: host {host} is not an official update source"))
        }
    }

    fn fetch_asset(&self, base_url: &str, name: &str) -> Result<FetchReply, String> {
        self.ensure_official(base_url)?;
        self.fetcher.fetch(base_url, name)
    }

    /// 执行一次差分升级尝试；失败自动回退整包，返回全过程报告。
    pub fn upgrade_with_delta(&self, input: DeltaUpgradeInput) -> UpgradeReport {
        let mut steps: Vec<StepRecord> = Vec::new();
        let release = &input.release;
        let asset = &input.asset;

        // 1) 签名校验（fail-closed）。无验签器或验签失败 → 不进入补丁流程。
        let sums = match Sha256Sums::parse(&String::from_utf8_lossy(&input.sums_bytes)) {
            Ok(s) => s,
            Err(e) => {
                steps.push(StepRecord {
                    stage: "sums".into(),
                    outcome: "refused".into(),
                    reason: e.to_string(),
                });
                return self.report(release.version.clone(), asset.clone(), false, false, steps);
            }
        };

        let signature_ok = match &self.verifier {
            None => {
                steps.push(StepRecord {
                    stage: "signature".into(),
                    outcome: "refused".into(),
                    reason: "no signature verifier injected; refusing delta".into(),
                });
                false
            }
            Some(v) => {
                let message = format!("magpie release {}\n", release.version);
                let mut msg = message.into_bytes();
                msg.extend_from_slice(&input.sums_bytes);
                match v.verify(&msg, &input.signature_bytes) {
                    Ok(_) => {
                        steps.push(StepRecord {
                            stage: "signature".into(),
                            outcome: "ok".into(),
                            reason: "".into(),
                        });
                        true
                    }
                    Err(e) => {
                        steps.push(StepRecord {
                            stage: "signature".into(),
                            outcome: "refused".into(),
                            reason: e,
                        });
                        false
                    }
                }
            }
        };

        if !signature_ok {
            // 签名未通过：补丁与整包都不信任，直接拒绝升级。
            return self.report(release.version.clone(), asset.clone(), false, false, steps);
        }

        // 2) 本地基线字节（binary 读文件；tree 取当前 app 目录 Tree）。
        let base_bytes: Vec<u8> = if input.tree_mode {
            match &input.base_bytes {
                Some(b) => b.clone(),
                None => match &input.app_dir {
                    Some(dir) => match tree::tree_of_dir(dir) {
                        Ok(t) => t,
                        Err(e) => {
                            steps.push(StepRecord {
                                stage: "tree-base".into(),
                                outcome: "fallback-whole".into(),
                                reason: format!("read local app tree failed: {e}"),
                            });
                            return self.fallback_whole(&input, &sums, steps);
                        }
                    },
                    None => {
                        steps.push(StepRecord {
                            stage: "tree-base".into(),
                            outcome: "fallback-whole".into(),
                            reason: "tree mode input has neither base_bytes nor app_dir".into(),
                        });
                        return self.fallback_whole(&input, &sums, steps);
                    }
                },
            }
        } else {
            match &input.base_bytes {
                Some(b) => b.clone(),
                None => match &input.current_exe {
                    Some(p) => match std::fs::read(p) {
                        Ok(b) => b,
                        Err(e) => {
                            steps.push(StepRecord {
                                stage: "base-read".into(),
                                outcome: "fallback-whole".into(),
                                reason: format!("read local base file failed: {e}"),
                            });
                            return self.fallback_whole(&input, &sums, steps);
                        }
                    },
                    None => {
                        steps.push(StepRecord {
                            stage: "base-read".into(),
                            outcome: "fallback-whole".into(),
                            reason: "no local base bytes or path provided".into(),
                        });
                        return self.fallback_whole(&input, &sums, steps);
                    }
                },
            }
        };
        let base_sha256 = codec::sha256_hex(&base_bytes);

        // 3) 清单选择：资产不存在 / 清单拉取失败 / 版本不符 / 无匹配补丁 → 整包。
        if release.asset(asset).is_none() {
            steps.push(StepRecord {
                stage: "release-asset".into(),
                outcome: "fallback-whole".into(),
                reason: format!("release has no asset {asset}"),
            });
            return self.fallback_whole(&input, &sums, steps);
        }

        let patch = match self.select_patch(&input, &sums, asset, &base_sha256, &mut steps) {
            Ok(Some(p)) => p,
            Ok(None) => {
                return self.fallback_whole(&input, &sums, steps);
            }
            Err(e) => {
                steps.push(StepRecord {
                    stage: "patch-select".into(),
                    outcome: "fallback-whole".into(),
                    reason: e.to_string(),
                });
                return self.fallback_whole(&input, &sums, steps);
            }
        };

        // 4) 下载补丁（404 / 拉取失败 → 整包）。
        let patch_reply = match self.fetch_asset(&release.official_base_url, &patch.file) {
            Ok(r) => r,
            Err(e) => {
                steps.push(StepRecord {
                    stage: "patch-download".into(),
                    outcome: "fallback-whole".into(),
                    reason: e,
                });
                return self.fallback_whole(&input, &sums, steps);
            }
        };
        if patch_reply.status == 404 {
            steps.push(StepRecord {
                stage: "patch-download".into(),
                outcome: "fallback-whole".into(),
                reason: format!("patch {} returned 404", patch.file),
            });
            return self.fallback_whole(&input, &sums, steps);
        }
        if patch_reply.status != 200 {
            steps.push(StepRecord {
                stage: "patch-download".into(),
                outcome: "fallback-whole".into(),
                reason: format!("patch {} returned HTTP {}", patch.file, patch_reply.status),
            });
            return self.fallback_whole(&input, &sums, steps);
        }

        // 5) 补丁字节哈希必须等于签名清单条目（被改字节但清单未更新在此拦截）。
        match sums.lookup(&patch.file) {
            Some(want) => {
                let got = codec::sha256_hex(&patch_reply.body);
                if !got.eq_ignore_ascii_case(want) {
                    steps.push(StepRecord {
                        stage: "patch-hash".into(),
                        outcome: "fallback-whole".into(),
                        reason: format!("patch {} SHA-256 mismatch: {got} != {want}", patch.file),
                    });
                    return self.fallback_whole(&input, &sums, steps);
                }
            }
            None => {
                steps.push(StepRecord {
                    stage: "patch-hash".into(),
                    outcome: "fallback-whole".into(),
                    reason: format!("patch {} is not listed in signed SHA256SUMS", patch.file),
                });
                return self.fallback_whole(&input, &sums, steps);
            }
        }

        // 6) 应用补丁并校验目标哈希；任何失败删除半成品产物后回退整包。
        match self.apply_selected_patch(&input, &base_bytes, &patch, &patch_reply.body) {
            Ok(_) => {
                steps.push(StepRecord {
                    stage: "patch-apply".into(),
                    outcome: "ok".into(),
                    reason: "".into(),
                });
                self.report(release.version.clone(), asset.clone(), true, true, steps)
            }
            Err(e) => {
                steps.push(StepRecord {
                    stage: "patch-apply".into(),
                    outcome: "fallback-whole".into(),
                    reason: e.to_string(),
                });
                self.fallback_whole(&input, &sums, steps)
            }
        }
    }

    /// 清单拉取 + 版本校验 + 条目选择；`Ok(None)` 表示无补丁可走（静默回退整包）。
    fn select_patch(
        &self,
        input: &DeltaUpgradeInput,
        sums: &Sha256Sums,
        asset: &str,
        base_sha256: &str,
        steps: &mut Vec<StepRecord>,
    ) -> Result<Option<Patch>, DeltaError> {
        let release = &input.release;
        if release.asset(MANIFEST_NAME).is_none() {
            steps.push(StepRecord {
                stage: "manifest".into(),
                outcome: "fallback-whole".into(),
                reason: format!("release has no {MANIFEST_NAME}"),
            });
            return Ok(None);
        }
        let reply = self
            .fetch_asset(&release.official_base_url, MANIFEST_NAME)
            .map_err(DeltaError::malformed)?;
        if reply.status != 200 {
            steps.push(StepRecord {
                stage: "manifest".into(),
                outcome: "fallback-whole".into(),
                reason: format!("{MANIFEST_NAME} returned HTTP {}", reply.status),
            });
            return Ok(None);
        }
        // 清单字节哈希必须在签名清单内。
        match sums.lookup(MANIFEST_NAME) {
            Some(want) => {
                let got = codec::sha256_hex(&reply.body);
                if !got.eq_ignore_ascii_case(want) {
                    return Err(DeltaError::verify(format!(
                        "{MANIFEST_NAME} SHA-256 mismatch: {got} != {want}"
                    )));
                }
            }
            None => {
                return Err(DeltaError::verify(format!(
                    "{MANIFEST_NAME} is not listed in signed SHA256SUMS"
                )));
            }
        }

        let manifest: Manifest = serde_json::from_slice(&reply.body)?;
        if manifest.version != release.version {
            steps.push(StepRecord {
                stage: "manifest".into(),
                outcome: "fallback-whole".into(),
                reason: format!(
                    "{MANIFEST_NAME} is for {}, not {}",
                    manifest.version, release.version
                ),
            });
            return Ok(None);
        }
        let Some(patch) = manifest.find(asset, base_sha256) else {
            steps.push(StepRecord {
                stage: "patch-select".into(),
                outcome: "fallback-whole".into(),
                reason: "no patch from this version".into(),
            });
            return Ok(None);
        };
        // Tree 类型护栏：binary / tree 补丁不可混用（同资产同哈希同时存在两类条目时，
        // 类型不一致视为无匹配补丁，回退整包）。
        if patch.tree != input.tree_mode {
            let patch_kind = if patch.tree { "tree" } else { "binary" };
            let want_kind = if input.tree_mode { "tree" } else { "binary" };
            steps.push(StepRecord {
                stage: "patch-select".into(),
                outcome: "fallback-whole".into(),
                reason: format!(
                    "patch type mismatch: manifest entry is {patch_kind} but upgrade is {want_kind}"
                ),
            });
            return Ok(None);
        }
        // 路径穿越拒绝（上游 `filepath.Base(p.File) != p.File`）。
        let file_name = Path::new(&patch.file)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        if file_name.as_deref() != Some(patch.file.as_str()) {
            return Err(DeltaError::malformed(format!(
                "patch file escapes its folder: {}",
                patch.file
            )));
        }
        if release.asset(&patch.file).is_none() {
            steps.push(StepRecord {
                stage: "patch-select".into(),
                outcome: "fallback-whole".into(),
                reason: format!("release has no {}", patch.file),
            });
            return Ok(None);
        }
        Ok(Some(patch.clone()))
    }

    /// 应用已选补丁：binary 直接写暂存文件；tree 解包到暂存目录并做平台签名检查。
    fn apply_selected_patch(
        &self,
        input: &DeltaUpgradeInput,
        base_bytes: &[u8],
        patch: &Patch,
        patch_bytes: &[u8],
    ) -> Result<(), DeltaError> {
        let decoded = codec::apply_patch_checked(
            base_bytes,
            patch_bytes,
            &patch.target,
            self.max_output_bytes,
        )?;

        if input.tree_mode {
            // Tree 模式：解码产物是 Tree 流，先写临时树文件再解包。
            let tree_tmp = input.out_path.with_extension("tree");
            std::fs::write(&tree_tmp, &decoded).map_err(DeltaError::from)?;
            let unpack_result = (|| -> Result<(), DeltaError> {
                if input.out_path.exists() {
                    let _ = std::fs::remove_dir_all(&input.out_path);
                }
                tree::unpack_tree(std::io::Cursor::new(&decoded), &input.out_path)?;
                let check: &dyn PlatformSignatureCheck = self
                    .platform_check
                    .as_deref()
                    .unwrap_or(&DenyByDefaultPlatformCheck);
                check
                    .check_app(&input.out_path)
                    .map_err(DeltaError::verify)?;
                Ok(())
            })();
            let _ = std::fs::remove_file(&tree_tmp);
            if let Err(e) = unpack_result {
                let _ = std::fs::remove_dir_all(&input.out_path);
                return Err(e);
            }
        } else {
            if let Some(parent) = input.out_path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).map_err(DeltaError::from)?;
                }
            }
            std::fs::write(&input.out_path, &decoded).map_err(DeltaError::from)?;
        }
        Ok(())
    }

    /// 整包回退：下载目标资产，校验哈希后写暂存路径。
    fn fallback_whole(
        &self,
        input: &DeltaUpgradeInput,
        sums: &Sha256Sums,
        mut steps: Vec<StepRecord>,
    ) -> UpgradeReport {
        let release = &input.release;
        let Some(asset) = release.asset(&input.asset) else {
            steps.push(StepRecord {
                stage: "whole-package".into(),
                outcome: "refused".into(),
                reason: format!("release has no asset {}", input.asset),
            });
            return self.report(release.version.clone(), input.asset.clone(), false, false, steps);
        };
        let reply = match self.fetch_asset(&release.official_base_url, &asset.name) {
            Ok(r) => r,
            Err(e) => {
                steps.push(StepRecord {
                    stage: "whole-package".into(),
                    outcome: "refused".into(),
                    reason: e,
                });
                return self.report(release.version.clone(), input.asset.clone(), false, false, steps);
            }
        };
        if reply.status != 200 {
            steps.push(StepRecord {
                stage: "whole-package".into(),
                outcome: "refused".into(),
                reason: format!("whole package {} returned HTTP {}", asset.name, reply.status),
            });
            return self.report(release.version.clone(), input.asset.clone(), false, false, steps);
        }
        // 整包字节：release 条目哈希 + 签名清单条目双重一致。
        let got = codec::sha256_hex(&reply.body);
        let mut hash_ok = got.eq_ignore_ascii_case(&asset.sha256);
        if let Some(want) = sums.lookup(&asset.name) {
            hash_ok = hash_ok && got.eq_ignore_ascii_case(want);
        } else {
            hash_ok = false;
        }
        if !hash_ok {
            steps.push(StepRecord {
                stage: "whole-package".into(),
                outcome: "refused".into(),
                reason: format!("whole package {} SHA-256 mismatch", asset.name),
            });
            return self.report(release.version.clone(), input.asset.clone(), false, false, steps);
        }
        if input.tree_mode {
            return self.fallback_whole_tree(input, &reply.body, steps);
        }
        if let Some(parent) = input.out_path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        if let Err(e) = std::fs::write(&input.out_path, &reply.body) {
            steps.push(StepRecord {
                stage: "whole-package".into(),
                outcome: "refused".into(),
                reason: format!("write staging file failed: {e}"),
            });
            return self.report(release.version.clone(), input.asset.clone(), false, false, steps);
        }
        steps.push(StepRecord {
            stage: "whole-package".into(),
            outcome: "ok".into(),
            reason: "".into(),
        });
        self.report(release.version.clone(), input.asset.clone(), false, true, steps)
    }

    /// Tree 模式整包回退：把下载的 `.zip` 安全解包到临时 staging 目录，过平台签名检查后
    /// 再替换到 `out_path` 目录；解包 / 检查 / 替换任一失败 fail-closed，不留半成品产物。
    fn fallback_whole_tree(
        &self,
        input: &DeltaUpgradeInput,
        body: &[u8],
        mut steps: Vec<StepRecord>,
    ) -> UpgradeReport {
        let staging = match make_staging_dir(&input.out_path) {
            Ok(d) => d,
            Err(e) => {
                steps.push(StepRecord {
                    stage: "whole-package-tree".into(),
                    outcome: "refused".into(),
                    reason: format!("create staging dir failed: {e}"),
                });
                return self.report(
                    input.release.version.clone(),
                    input.asset.clone(),
                    false,
                    false,
                    steps,
                );
            }
        };
        let staging_guard = StagingGuard(staging.clone());

        if let Err(e) = extract_whole_zip(body, &staging) {
            steps.push(StepRecord {
                stage: "whole-package-tree".into(),
                outcome: "refused".into(),
                reason: format!("zip unpack failed: {e}"),
            });
            return self.report(
                input.release.version.clone(),
                input.asset.clone(),
                false,
                false,
                steps,
            );
        }

        // zip 通常含单层顶层 `App.app/`；定位 .app 根目录作为平台检查对象。
        let app_root = locate_app_root(&staging);

        let check: &dyn PlatformSignatureCheck = self
            .platform_check
            .as_deref()
            .unwrap_or(&DenyByDefaultPlatformCheck);
        if let Err(e) = check.check_app(&app_root).map_err(DeltaError::verify) {
            steps.push(StepRecord {
                stage: "whole-package-tree".into(),
                outcome: "refused".into(),
                reason: format!("platform check failed: {e}"),
            });
            return self.report(
                input.release.version.clone(),
                input.asset.clone(),
                false,
                false,
                steps,
            );
        }

        // 替换 out_path：先清掉旧产物（可能是普通文件或旧目录）。
        if input.out_path.exists() {
            let _ = std::fs::remove_dir_all(&input.out_path);
            let _ = std::fs::remove_file(&input.out_path);
        }
        if let Some(parent) = input.out_path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        if let Err(e) = std::fs::rename(&app_root, &input.out_path) {
            steps.push(StepRecord {
                stage: "whole-package-tree".into(),
                outcome: "refused".into(),
                reason: format!("replace staged app failed: {e}"),
            });
            return self.report(
                input.release.version.clone(),
                input.asset.clone(),
                false,
                false,
                steps,
            );
        }
        drop(staging_guard);
        if !input.out_path.is_dir() {
            steps.push(StepRecord {
                stage: "whole-package-tree".into(),
                outcome: "refused".into(),
                reason: "staged whole package is not a directory".into(),
            });
            return self.report(
                input.release.version.clone(),
                input.asset.clone(),
                false,
                false,
                steps,
            );
        }
        steps.push(StepRecord {
            stage: "whole-package-tree".into(),
            outcome: "ok".into(),
            reason: "".into(),
        });
        self.report(
            input.release.version.clone(),
            input.asset.clone(),
            false,
            true,
            steps,
        )
    }

    fn report(
        &self,
        version: String,
        asset: String,
        used_patch: bool,
        upgraded: bool,
        steps: Vec<StepRecord>,
    ) -> UpgradeReport {
        UpgradeReport {
            version,
            asset,
            used_patch,
            upgraded,
            steps,
        }
    }
}

/// Tree 整包回退 zip 解包预算：最大条目数。
const WHOLE_ZIP_MAX_ENTRIES: usize = 4096;
/// Tree 整包回退 zip 解包预算：解压总字节上限（1 GiB）。
const WHOLE_ZIP_MAX_TOTAL_BYTES: u64 = 1 << 30;

/// staging 目录 RAII 守卫：Drop 时递归清理；成功替换后 `drop` 掉守卫即可保留 out_path。
struct StagingGuard(PathBuf);

impl Drop for StagingGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 在 `out_path` 同级创建唯一 staging 临时目录。
fn make_staging_dir(out_path: &Path) -> Result<PathBuf, DeltaError> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| DeltaError::Io(e.to_string()))?
        .as_nanos();
    let parent = out_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| DeltaError::malformed("out_path has no parent directory"))?;
    let dir = parent.join(format!(
        "wbs-delta-whole-{}-{}-{}",
        std::process::id(),
        nanos,
        n
    ));
    std::fs::create_dir_all(&dir).map_err(DeltaError::from)?;
    Ok(dir)
}

/// 校验 zip 成员路径：拒绝绝对路径、盘符冒号、反斜杠分隔、`..` 穿越、`.` 空段、
/// `__MACOSX` 目录与 `._` 资源叉条目。返回 staging 内的安全相对路径。
fn validated_zip_member(name: &str) -> Result<PathBuf, DeltaError> {
    let normalized = name.replace('\\', "/");
    if normalized.is_empty() {
        return Err(DeltaError::malformed(format!("zip entry {name:?} has an empty name")));
    }
    if normalized.starts_with("__MACOSX") {
        return Err(DeltaError::malformed(format!("zip entry {name:?} is a macOS metadata entry")));
    }
    if normalized.starts_with('/') {
        return Err(DeltaError::malformed(format!("zip entry {name:?} is an absolute path")));
    }
    if normalized.chars().any(|c| c == ':') {
        return Err(DeltaError::malformed(format!(
            "zip entry {name:?} contains a drive or path colon"
        )));
    }
    let mut rel = PathBuf::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(DeltaError::malformed(format!(
                "zip entry {name:?} escapes its folder"
            )));
        }
        if seg.starts_with("._") {
            return Err(DeltaError::malformed(format!(
                "zip entry {name:?} carries a resource fork"
            )));
        }
        rel.push(seg);
    }
    if rel.as_os_str().is_empty() {
        return Err(DeltaError::malformed(format!("zip entry {name:?} has no relative path")));
    }
    Ok(rel)
}

/// 把整包 zip 安全解包到 `staging`：限条目数 / 解压体积、拒绝穿越路径与符号链接条目。
fn extract_whole_zip(body: &[u8], staging: &Path) -> Result<(), DeltaError> {
    let reader = std::io::Cursor::new(body);
    let mut archive = zip::ZipArchive::new(reader)
        .map_err(|e| DeltaError::malformed(format!("invalid zip archive: {e}")))?;
    if archive.is_empty() {
        return Err(DeltaError::malformed("whole package zip is empty"));
    }
    if archive.len() > WHOLE_ZIP_MAX_ENTRIES {
        return Err(DeltaError::Budget(format!(
            "zip has {} entries > {WHOLE_ZIP_MAX_ENTRIES}",
            archive.len()
        )));
    }
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let mut zf = archive
            .by_index(i)
            .map_err(|e| DeltaError::malformed(e.to_string()))?;
        let name = zf.name().to_string();
        let rel = validated_zip_member(&name)?;
        let unix_mode = zf.unix_mode().unwrap_or(0);
        const S_IFLNK: u32 = 0o120000;
        const S_IFMT: u32 = 0o170000;
        if unix_mode & S_IFMT == S_IFLNK {
            return Err(DeltaError::malformed(format!(
                "zip entry {name} is a symlink; whole-package tree update refuses symlinks"
            )));
        }
        if zf.is_dir() {
            continue;
        }
        let mut content = Vec::with_capacity(zf.size() as usize);
        std::io::Read::read_to_end(&mut zf, &mut content).map_err(DeltaError::from)?;
        total += content.len() as u64;
        if total > WHOLE_ZIP_MAX_TOTAL_BYTES {
            return Err(DeltaError::Budget(format!(
                "zip decompressed size exceeds {WHOLE_ZIP_MAX_TOTAL_BYTES} bytes"
            )));
        }
        let target = staging.join(&rel);
        let parent = target
            .parent()
            .ok_or_else(|| DeltaError::malformed("zip entry has no parent"))?;
        std::fs::create_dir_all(parent).map_err(DeltaError::from)?;
        std::fs::write(&target, &content).map_err(DeltaError::from)?;
    }
    Ok(())
}

/// 定位 staging 内的 app 根目录：若存在唯一顶层 `.app` 目录则返回它，否则返回 staging 本身。
fn locate_app_root(staging: &Path) -> PathBuf {
    let entries: Vec<_> = std::fs::read_dir(staging)
        .map(|r| r.filter_map(|e| e.ok()).collect())
        .unwrap_or_default();
    if entries.len() == 1 {
        let p = entries[0].path();
        if p.is_dir() {
            if p
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.ends_with(".app"))
                .unwrap_or(false)
            {
                return p;
            }
        }
    }
    staging.to_path_buf()
}

/// 真实 HTTP 资产拉取器（reqwest；内部用 current-thread runtime `block_on`）。
pub struct HttpAssetFetcher;

impl HttpAssetFetcher {
    fn block_on<F: Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build current-thread runtime")
            .block_on(f)
    }
}

impl AssetFetcher for HttpAssetFetcher {
    fn fetch(&self, official_base_url: &str, asset_name: &str) -> Result<FetchReply, String> {
        let url = join_url(official_base_url, asset_name);
        Self::block_on(async {
            let client = reqwest::Client::new();
            let resp = client
                .get(&url)
                .send()
                .await
                .map_err(|e| format!("http download failed: {e}"))?;
            let status = resp.status().as_u16();
            let body = resp
                .bytes()
                .await
                .map_err(|e| format!("http read body failed: {e}"))?
                .to_vec();
            Ok(FetchReply { status, body })
        })
    }
}

/// 测试用内存 Fetcher：记录被请求的完整 URL；缺资产返回 404。
pub struct MockFetcher {
    pub body: std::collections::HashMap<String, Vec<u8>>,
    pub requested: Mutex<Vec<String>>,
}

impl Clone for MockFetcher {
    fn clone(&self) -> Self {
        Self {
            body: self.body.clone(),
            requested: Mutex::new(self.requested.lock().map(|g| g.clone()).unwrap_or_default()),
        }
    }
}

impl MockFetcher {
    pub fn new() -> Self {
        Self {
            body: std::collections::HashMap::new(),
            requested: Mutex::new(Vec::new()),
        }
    }

    pub fn put(&mut self, name: &str, body: Vec<u8>) {
        self.body.insert(name.to_string(), body);
    }

    pub fn requested_urls(&self) -> Vec<String> {
        self.requested.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl AssetFetcher for MockFetcher {
    fn fetch(&self, official_base_url: &str, asset_name: &str) -> Result<FetchReply, String> {
        let url = join_url(official_base_url, asset_name);
        if let Ok(mut g) = self.requested.lock() {
            g.push(url);
        }
        match self.body.get(asset_name) {
            Some(b) => Ok(FetchReply {
                status: 200,
                body: b.clone(),
            }),
            None => Ok(FetchReply {
                status: 404,
                body: Vec::new(),
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// 跨层纯内存入口（无副作用，可直接 spawn_blocking 包装）
// ---------------------------------------------------------------------------

fn hex_decode(input: &str) -> Result<Vec<u8>, String> {
    let input = input.trim();
    if input.len() % 2 != 0 {
        return Err("hex string has odd length".into());
    }
    (0..input.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&input[i..i + 2], 16).map_err(|e| format!("hex decode: {e}"))
        })
        .collect()
}

/// 纯内存计划：解析清单并返回本次升级该走补丁还是整包。
///
/// 无文件 IO、无网络；参数均可空，缺信息按整包处理。
pub fn plan_delta_upgrade(
    manifest_json: Option<String>,
    asset: Option<String>,
    current_sha256: Option<String>,
    manifest_version: Option<String>,
) -> Result<serde_json::Value, String> {
    let asset = asset.unwrap_or_default();
    let current_sha256 = current_sha256.unwrap_or_default();
    let mut result = serde_json::json!({
        "found": false,
        "action": "whole",
        "file": "",
        "reason": "insufficient input",
        "base": "",
        "target": "",
    });
    let Some(json) = manifest_json else {
        result["reason"] = serde_json::Value::from("manifest json not provided");
        return Ok(result);
    };
    let manifest: Manifest = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    if let Some(ver) = manifest_version {
        if ver != manifest.version {
            result["reason"] = serde_json::Value::from(format!(
                "manifest is for {}, not {ver}",
                manifest.version
            ));
            return Ok(result);
        }
    }
    match manifest.find(&asset, &current_sha256) {
        Some(p) => {
            result = serde_json::json!({
                "found": true,
                "action": "patch",
                "file": p.file,
                "reason": "patch candidate found",
                "base": p.base,
                "target": p.target,
                "tree": p.tree,
            });
        }
        None => {
            result["reason"] = serde_json::Value::from("no patch from this version");
        }
    }
    Ok(result)
}

/// 纯内存自检：对 hex 解码后的基线 / 补丁字节试跑一次解码，返回哈希与体积。
///
/// 入参 hex 上限 2 MB（约 4 MB hex 字符），防超大字符串入参；无文件 IO、无网络。
pub fn verify_patch_bytes_report(
    base_hex: Option<String>,
    patch_hex: Option<String>,
) -> Result<serde_json::Value, String> {
    const MAX_HEX_BYTES: usize = 2 * 1024 * 1024;
    let base = hex_decode(&base_hex.unwrap_or_default())?;
    let patch = hex_decode(&patch_hex.unwrap_or_default())?;
    if base.len() > MAX_HEX_BYTES || patch.len() > MAX_HEX_BYTES {
        return Err("input exceeds 2 MB byte limit".into());
    }
    match codec::apply_patch(&base, &patch, codec::DEFAULT_MAX_OUTPUT_BYTES) {
        Ok(decoded) => Ok(serde_json::json!({
            "ok": true,
            "decodedSize": decoded.len(),
            "sha256": codec::sha256_hex(&decoded),
            "error": null,
        })),
        Err(e) => Ok(serde_json::json!({
            "ok": false,
            "decodedSize": 0,
            "sha256": "",
            "error": e,
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::codec;
    use super::super::verify::HmacSha256Verifier;
    use super::*;
    use std::io::{Read, Write};

    const PATCH_NAME: &str = "app.bin.from-1.0.zst";

    fn pseudo(len: usize, seed: u64) -> Vec<u8> {
        let mut s = seed;
        let mut v = Vec::with_capacity(len);
        for i in 0..len {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            if (i / 1024) % 3 == 0 {
                v.push(b'a' + (i % 26) as u8);
            } else {
                v.push(((s >> 32) & 0xFF) as u8);
            }
        }
        v
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    fn fixture_base() -> Vec<u8> {
        pseudo(8192, 1)
    }

    fn fixture_target() -> Vec<u8> {
        let mut target = fixture_base();
        target[..256].copy_from_slice(&pseudo(256, 7));
        target.extend_from_slice(b"target tail bytes for upgrade");
        target
    }

    fn fixture_patch() -> Vec<u8> {
        codec::create_patch_from(&fixture_base(), &fixture_target()).unwrap()
    }

    struct Fixture {
        base: Vec<u8>,
        target: Vec<u8>,
        patch: Vec<u8>,
        manifest: Vec<u8>,
        sums: String,
        sig: Vec<u8>,
        key: Vec<u8>,
        mock: MockFetcher,
        release: ReleaseInfo,
    }

    fn hmac_sign(key: &[u8], msg: &[u8]) -> Vec<u8> {
        use hmac::{Hmac, Mac};
        type H = Hmac<sha2::Sha256>;
        let mut m = H::new_from_slice(key).unwrap();
        m.update(msg);
        m.finalize().into_bytes().to_vec()
    }

    fn build_fixture(patch_body: Option<Vec<u8>>, assets: &[&str]) -> Fixture {
        let base = fixture_base();
        let target = fixture_target();
        let patch = fixture_patch();
        let base_hash = codec::sha256_hex(&base);
        let target_hash = codec::sha256_hex(&target);
        let patch_hash = codec::sha256_hex(&patch);

        let manifest = Manifest {
            version: "2.0".into(),
            patches: vec![Patch {
                asset: "app.bin".into(),
                from: "1.0".into(),
                file: PATCH_NAME.into(),
                base: base_hash,
                target: target_hash.clone(),
                size: patch.len() as i64,
                tree: false,
            }],
        };
        let manifest_json = serde_json::to_vec(&manifest).unwrap();
        let manifest_hash = codec::sha256_hex(&manifest_json);

        let entries = vec![
            ("app.bin".to_string(), target_hash.clone()),
            ("DELTAS.json".to_string(), manifest_hash),
            (PATCH_NAME.to_string(), patch_hash),
        ];
        let sums = Sha256Sums::render(&entries);
        let key = b"test-hmac-key".to_vec();
        let message = format!("magpie release 2.0\n{sums}");
        let sig = hmac_sign(&key, message.as_bytes());

        let assets: Vec<ReleaseAsset> = assets
            .iter()
            .map(|name| match *name {
                "app.bin" => ReleaseAsset {
                    name: "app.bin".into(),
                    sha256: target_hash.clone(),
                    size: target.len() as u64,
                },
                "DELTAS.json" => ReleaseAsset {
                    name: "DELTAS.json".into(),
                    sha256: codec::sha256_hex(&manifest_json),
                    size: manifest_json.len() as u64,
                },
                _ => ReleaseAsset {
                    name: (*name).into(),
                    sha256: codec::sha256_hex(&patch),
                    size: patch.len() as u64,
                },
            })
            .collect();

        let mut mock = MockFetcher::new();
        mock.put("app.bin", target.clone());
        mock.put("DELTAS.json", manifest_json.clone());
        if let Some(body) = patch_body {
            mock.put(PATCH_NAME, body);
        }

        Fixture {
            base,
            target,
            patch,
            manifest: manifest_json,
            sums,
            sig,
            key,
            mock,
            release: ReleaseInfo {
                version: "2.0".into(),
                official_base_url: "https://updates.example.com".into(),
                assets,
            },
        }
    }

    fn make_input(
        base: Option<Vec<u8>>,
        release: ReleaseInfo,
        sums: String,
        sig: Vec<u8>,
        out_path: PathBuf,
    ) -> DeltaUpgradeInput {
        DeltaUpgradeInput {
            current_exe: None,
            base_bytes: base,
            release,
            asset: "app.bin".into(),
            sums_bytes: sums.into_bytes(),
            signature_bytes: sig,
            out_path,
            tree_mode: false,
            app_dir: None,
        }
    }

    #[test]
    fn happy_path_patch_upgrade_uses_delta() {
        let fx = build_fixture(Some(fixture_patch()), &[
            "app.bin",
            "DELTAS.json",
            PATCH_NAME,
        ]);
        let Fixture {
            base,
            target,
            patch: _patch,
            manifest: _manifest,
            sums,
            sig,
            key,
            mock,
            release,
        } = fx;
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.bin");
        let verifier = HmacSha256Verifier::new(key).unwrap();
        let updater = DeltaUpdater::new(
            vec!["updates.example.com".into()],
            Box::new(mock),
            Some(Box::new(verifier)),
            None,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let report = updater.upgrade_with_delta(make_input(Some(base), release, sums, sig, out.clone()));
        assert!(report.upgraded, "report: {report:?}");
        assert!(report.used_patch);
        assert_eq!(std::fs::read(&out).unwrap(), target);
    }

    #[test]
    fn patch_404_falls_back_to_whole_package() {
        let fx = build_fixture(None, &["app.bin", "DELTAS.json", PATCH_NAME]);
        let Fixture {
            base,
            target,
            patch: _patch,
            manifest: _manifest,
            sums,
            sig,
            key,
            mock,
            release,
        } = fx;
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.bin");
        let verifier = HmacSha256Verifier::new(key).unwrap();
        let updater = DeltaUpdater::new(
            vec!["updates.example.com".into()],
            Box::new(mock),
            Some(Box::new(verifier)),
            None,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let report = updater.upgrade_with_delta(make_input(Some(base), release, sums, sig, out.clone()));
        assert!(report.upgraded);
        assert!(!report.used_patch);
        assert_eq!(std::fs::read(&out).unwrap(), target);
        assert!(report.steps.iter().any(|s| s.reason.contains("404")));
    }

    #[test]
    fn tampered_patch_hash_falls_back_to_whole_package() {
        let mut bad = fixture_patch();
        let idx = bad.len() / 2;
        bad[idx] ^= 0xFF;
        let fx = build_fixture(Some(bad), &["app.bin", "DELTAS.json", PATCH_NAME]);
        let Fixture {
            base,
            target: _target,
            patch: _patch,
            manifest: _manifest,
            sums,
            sig,
            key,
            mock,
            release,
        } = fx;
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.bin");
        let verifier = HmacSha256Verifier::new(key).unwrap();
        let updater = DeltaUpdater::new(
            vec!["updates.example.com".into()],
            Box::new(mock),
            Some(Box::new(verifier)),
            None,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let report = updater.upgrade_with_delta(make_input(Some(base), release, sums, sig, out.clone()));
        assert!(report.upgraded);
        assert!(!report.used_patch);
        assert!(report.steps.iter().any(|s| s.stage == "patch-hash"));
    }

    #[test]
    fn tampered_local_base_has_no_patch_and_falls_back_whole() {
        let fx = build_fixture(Some(fixture_patch()), &[
            "app.bin",
            "DELTAS.json",
            PATCH_NAME,
        ]);
        let tampered = {
            let mut b = fx.base.clone();
            b[10] ^= 0xFF;
            b
        };
        let Fixture {
            base: _base,
            target,
            patch: _patch,
            manifest: _manifest,
            sums,
            sig,
            key,
            mock,
            release,
        } = fx;
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.bin");
        let verifier = HmacSha256Verifier::new(key).unwrap();
        let updater = DeltaUpdater::new(
            vec!["updates.example.com".into()],
            Box::new(mock),
            Some(Box::new(verifier)),
            None,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let report = updater.upgrade_with_delta(make_input(Some(tampered), release, sums, sig, out.clone()));
        assert!(report.upgraded);
        assert!(!report.used_patch);
        assert_eq!(std::fs::read(&out).unwrap(), target);
    }

    #[test]
    fn unauthorized_host_is_refused_without_calling_fetcher() {
        let fx = build_fixture(Some(fixture_patch()), &["app.bin"]);
        let urls_before = fx.mock.requested_urls();
        let Fixture {
            base,
            target: _target,
            patch: _patch,
            manifest: _manifest,
            sums,
            sig,
            key,
            mock,
            release,
        } = fx;
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.bin");
        let verifier = HmacSha256Verifier::new(key).unwrap();
        let updater = DeltaUpdater::new(
            vec!["other.example.com".into()],
            Box::new(mock),
            Some(Box::new(verifier)),
            None,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let report = updater.upgrade_with_delta(make_input(Some(base), release, sums, sig, out));
        assert!(!report.upgraded);
        assert!(report.steps.iter().any(|s| s.reason.contains("mirror refused")));
        assert!(urls_before.is_empty());
    }

    #[test]
    fn forged_signature_is_refused() {
        let mut fx = build_fixture(Some(fixture_patch()), &["app.bin"]);
        fx.sig = vec![0u8; 32];
        let Fixture {
            base,
            target: _target,
            patch: _patch,
            manifest: _manifest,
            sums,
            sig,
            key,
            mock,
            release,
        } = fx;
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.bin");
        let verifier = HmacSha256Verifier::new(key).unwrap();
        let updater = DeltaUpdater::new(
            vec!["updates.example.com".into()],
            Box::new(mock),
            Some(Box::new(verifier)),
            None,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let report = updater.upgrade_with_delta(make_input(Some(base), release, sums, sig, out));
        assert!(!report.upgraded);
        assert!(!report.used_patch);
    }

    #[test]
    fn plan_delta_upgrade_pure_function_selects_patch() {
        let fx = build_fixture(Some(fixture_patch()), &["app.bin"]);
        let plan = plan_delta_upgrade(
            Some(String::from_utf8_lossy(&fx.manifest).to_string()),
            Some("app.bin".into()),
            Some(codec::sha256_hex(&fx.base)),
            Some("2.0".into()),
        )
        .unwrap();
        assert_eq!(plan["found"], serde_json::Value::Bool(true));
        assert_eq!(plan["action"], serde_json::Value::from("patch"));
        assert_eq!(plan["file"], serde_json::Value::from(PATCH_NAME));

        let none = plan_delta_upgrade(None, None, None, None).unwrap();
        assert_eq!(none["action"], serde_json::Value::from("whole"));
    }

    #[test]
    fn verify_patch_bytes_report_pure_function_roundtrips() {
        let fx = build_fixture(Some(fixture_patch()), &["app.bin"]);
        let report = verify_patch_bytes_report(Some(hex(&fx.base)), Some(hex(&fx.patch))).unwrap();
        assert_eq!(report["ok"], serde_json::Value::Bool(true));
        assert_eq!(report["sha256"], serde_json::Value::from(codec::sha256_hex(&fx.target)));
        assert_eq!(report["decodedSize"], serde_json::Value::from(fx.target.len()));
    }

    #[test]
    fn manifest_version_mismatch_falls_back_whole() {
        let mut fx = build_fixture(Some(fixture_patch()), &[
            "app.bin",
            "DELTAS.json",
            PATCH_NAME,
        ]);
        // 重造一份版本不符的清单，并重签签名清单（HMAC 测试密钥）。
        let mut m: Manifest = serde_json::from_slice(&fx.manifest).unwrap();
        m.version = "1.9".into();
        let manifest_json = serde_json::to_vec(&m).unwrap();
        let manifest_hash = codec::sha256_hex(&manifest_json);
        let patch_hash = codec::sha256_hex(&fx.patch);
        let target_hash = codec::sha256_hex(&fx.target);
        let entries = vec![
            ("app.bin".to_string(), target_hash),
            ("DELTAS.json".to_string(), manifest_hash),
            (PATCH_NAME.to_string(), patch_hash),
        ];
        let sums = Sha256Sums::render(&entries);
        let message = format!("magpie release 2.0\n{sums}");
        let sig = hmac_sign(&fx.key, message.as_bytes());
        fx.mock.put("DELTAS.json", manifest_json);

        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.bin");
        let verifier = HmacSha256Verifier::new(fx.key).unwrap();
        let updater = DeltaUpdater::new(
            vec!["updates.example.com".into()],
            Box::new(fx.mock),
            Some(Box::new(verifier)),
            None,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let report = updater.upgrade_with_delta(make_input(Some(fx.base), fx.release, sums, sig, out));
        assert!(report.upgraded);
        assert!(!report.used_patch);
        assert!(report
            .steps
            .iter()
            .any(|s| s.reason.contains("not 2.0")));
    }

    #[test]
    fn patch_file_traversal_is_refused() {
        let mut fx = build_fixture(Some(fixture_patch()), &[
            "app.bin",
            "DELTAS.json",
            PATCH_NAME,
        ]);
        // 把补丁文件改成路径穿越形态；清单重签。
        let mut m: Manifest = serde_json::from_slice(&fx.manifest).unwrap();
        m.patches[0].file = "../evil.zst".into();
        let manifest_json = serde_json::to_vec(&m).unwrap();
        let manifest_hash = codec::sha256_hex(&manifest_json);
        let patch_hash = codec::sha256_hex(&fx.patch);
        let target_hash = codec::sha256_hex(&fx.target);
        let entries = vec![
            ("app.bin".to_string(), target_hash),
            ("DELTAS.json".to_string(), manifest_hash),
            (PATCH_NAME.to_string(), patch_hash),
        ];
        let sums = Sha256Sums::render(&entries);
        let message = format!("magpie release 2.0\n{sums}");
        let sig = hmac_sign(&fx.key, message.as_bytes());
        fx.mock.put("DELTAS.json", manifest_json);

        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.bin");
        let verifier = HmacSha256Verifier::new(fx.key).unwrap();
        let updater = DeltaUpdater::new(
            vec!["updates.example.com".into()],
            Box::new(fx.mock),
            Some(Box::new(verifier)),
            None,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let report = updater.upgrade_with_delta(make_input(Some(fx.base), fx.release, sums, sig, out));
        assert!(report.upgraded);
        assert!(!report.used_patch);
        assert!(report
            .steps
            .iter()
            .any(|s| s.reason.contains("escapes")));
    }

    struct PassingPlatformCheck;

    impl PlatformSignatureCheck for PassingPlatformCheck {
        fn check_app(&self, _app_dir: &Path) -> Result<(), String> {
            Ok(())
        }
    }

    fn tree_roundtrip_fixture() -> (MockFetcher, ReleaseInfo, String, Vec<u8>, Vec<u8>, Vec<u8>) {
        let base_dir = tempfile::tempdir().unwrap();
        std::fs::write(base_dir.path().join("Info.plist"), b"base-bytes").unwrap();
        let target_dir = tempfile::tempdir().unwrap();
        std::fs::write(target_dir.path().join("Info.plist"), b"target-content").unwrap();
        let base_tree = tree::tree_of_dir(base_dir.path()).unwrap();
        let target_tree = tree::tree_of_dir(target_dir.path()).unwrap();
        let patch = codec::create_patch_from(&base_tree, &target_tree).unwrap();
        let base_hash = codec::sha256_hex(&base_tree);
        let target_hash = codec::sha256_hex(&target_tree);
        let patch_hash = codec::sha256_hex(&patch);

        let manifest = Manifest {
            version: "2.0".into(),
            patches: vec![Patch {
                asset: "app.bin".into(),
                from: "1.0".into(),
                file: PATCH_NAME.into(),
                base: base_hash,
                target: target_hash.clone(),
                size: patch.len() as i64,
                tree: true,
            }],
        };
        let manifest_json = serde_json::to_vec(&manifest).unwrap();
        let manifest_len = manifest_json.len();
        let manifest_hash = codec::sha256_hex(&manifest_json);
        let entries = vec![
            ("app.bin".to_string(), target_hash),
            ("DELTAS.json".to_string(), manifest_hash.clone()),
            (PATCH_NAME.to_string(), patch_hash),
        ];
        let sums = Sha256Sums::render(&entries);
        let key = b"test-hmac-key".to_vec();
        let message = format!("magpie release 2.0\n{sums}");
        let sig = hmac_sign(&key, message.as_bytes());

        let mut mock = MockFetcher::new();
        mock.put("app.bin", target_tree.clone());
        mock.put("DELTAS.json", manifest_json);
        mock.put(PATCH_NAME, patch);
        let release = ReleaseInfo {
            version: "2.0".into(),
            official_base_url: "https://updates.example.com".into(),
            assets: vec![
                ReleaseAsset {
                    name: "app.bin".into(),
                    sha256: codec::sha256_hex(&target_tree),
                    size: target_tree.len() as u64,
                },
                ReleaseAsset {
                    name: "DELTAS.json".into(),
                    sha256: manifest_hash,
                    size: manifest_len as u64,
                },
                ReleaseAsset {
                    name: PATCH_NAME.into(),
                    sha256: codec::sha256_hex(&mock.body[PATCH_NAME]),
                    size: mock.body[PATCH_NAME].len() as u64,
                },
            ],
        };
        (mock, release, sums, sig, base_tree, target_tree)
    }

    #[test]
    fn tree_mode_unpacks_target_when_platform_check_passes() {
        let (mock, release, sums, sig, base_tree, _target_tree) = tree_roundtrip_fixture();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app");
        let verifier = HmacSha256Verifier::new(b"test-hmac-key".to_vec()).unwrap();
        let updater = DeltaUpdater::new(
            vec!["updates.example.com".into()],
            Box::new(mock),
            Some(Box::new(verifier)),
            Some(Box::new(PassingPlatformCheck)),
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let mut input = make_input(Some(base_tree), release, sums, sig, out.clone());
        input.tree_mode = true;
        let report = updater.upgrade_with_delta(input);
        assert!(report.upgraded, "report: {report:?}");
        assert!(report.used_patch);
        assert!(out.join("Info.plist").exists());
        assert_eq!(std::fs::read(out.join("Info.plist")).unwrap(), b"target-content");
    }

    #[test]
    fn tree_mode_platform_check_rejection_cleans_up_staging() {
        let (mock, release, sums, sig, base_tree, _target_tree) = tree_roundtrip_fixture();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app");
        let verifier = HmacSha256Verifier::new(b"test-hmac-key".to_vec()).unwrap();
        // 未注入平台检查器：DenyByDefault 必须拒绝 Tree 补丁并清空暂存目录。
        let updater = DeltaUpdater::new(
            vec!["updates.example.com".into()],
            Box::new(mock),
            Some(Box::new(verifier)),
            None,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let mut input = make_input(Some(base_tree), release, sums, sig, out.clone());
        input.tree_mode = true;
        let report = updater.upgrade_with_delta(input);
        assert!(!report.used_patch);
        assert!(report
            .steps
            .iter()
            .any(|s| s.reason.contains("code-signature")));
    }

    #[test]
    fn real_http_fetch_serves_patch_happy_path() {
        let fx = build_fixture(Some(fixture_patch()), &[
            "app.bin",
            "DELTAS.json",
            PATCH_NAME,
        ]);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let target = fx.target.clone();
        let manifest = fx.manifest.clone();
        let patch = fx.patch.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 1024];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("/");
                let (body, status): (&[u8], &str) = match path {
                    "/app.bin" => (&target, "200 OK"),
                    "/DELTAS.json" => (&manifest, "200 OK"),
                    "/app.bin.from-1.0.zst" => (&patch, "200 OK"),
                    _ => (&b""[..], "404 Not Found"),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
            }
        });

        let Fixture {
            base,
            target,
            patch: _patch,
            manifest: _manifest,
            sums,
            sig,
            key,
            mock: _mock,
            mut release,
        } = fx;
        release.official_base_url = format!("http://127.0.0.1:{port}");
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.bin");
        let verifier = HmacSha256Verifier::new(key).unwrap();
        let updater = DeltaUpdater::new(
            vec!["127.0.0.1".into()],
            Box::new(HttpAssetFetcher),
            Some(Box::new(verifier)),
            None,
            codec::DEFAULT_MAX_OUTPUT_BYTES,
        );
        let report = updater.upgrade_with_delta(make_input(Some(base), release, sums, sig, out.clone()));
        assert!(report.upgraded, "report: {report:?}");
        assert!(report.used_patch);
        assert_eq!(std::fs::read(&out).unwrap(), target);
    }
}
