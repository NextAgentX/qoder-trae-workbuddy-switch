# Wave 5 轨道 F `fusion_release_crypto` 交接文档（主 Agent 本人负责）

## 1. 交付边界与文件清单
全部文件位于独立 staging 目录 `fusion_release_crypto/`，零新增 Cargo 依赖（仅用主仓 core 已有的 `serde`、`serde_json`、`sha2`、`base64`；未用 `hex`/`tempfile`/`regex`/`rand`/`tokio` crate）：

- `mod.rs`：模块入口，`pub mod ed25519; pub mod signed;`。
- `ed25519.rs`：纯 Rust RFC 8032 `pure` Ed25519 验签与签名实现。
  - 5×51-bit radix 域运算（`u128` 乘法累加 + 进位归一）、扩展 Twisted Edwards 坐标 `(X,Y,Z,T)` 完全加法公式与倍点公式（RFC 8032 §5.1.4/§5.1.5）、无分支标量乘（固定 256 步双加选择）、`[u64; 4]` 标量模 `L` 运算。
  - 验签规则逐条对齐 Go `crypto/ed25519.Verify`（ref10 classic 无 cofactor 方程）：`sig.len()==64`、`sig[63]&224==0`、`S < L` 严格拒绝非规范 `S`；公钥 `SetBytes` 允许非规范 `y mod p` 与 `x=0` 负零符号位（与 Go 一致）；重算 `[S]B + [k](-A)` 的规范压缩字节与 `sig[:32]` 逐字节比较（因此非规范 `R` 与低阶余数分量必失败，而低阶公钥 `A` 若恰好满足无 cofactor 方程则按 Go 同样接受——已由 Go 实跑向量覆盖）。
  - 与 Go 唯一有意差异：Go 对 `pk.len() != 32` panic，本实现对任意非法长度一律安全返回 `false` 绝不 panic（有 0..128 异常长度与 200 组随机畸形字节测试）。
- `signed.rs`：1:1 移植上游 `internal/update/signed.go` 与 `internal/update/update.go` 的 `Newer`/`parse`/`comparePre`。
  - 内嵌生产公钥常量 `DEFAULT_SIGNING_KEY_BASE64 = "3XuYQEohIRDF+zxGQry1iXGZ1cfKYFX3vsST6GSSbYQ="`，`FIRST_SIGNED = "0.1.3862"`，`FIRST_ATTESTED = "0.1.3891"`，`UPDATE_FEED_ENV = "MAGPIE_UPDATE_FEED"`。
  - 签名消息精确为 `"magpie release " + version + "\n" + sums`（`sums` 字节不 trim）；base64 公钥/签名严格解码；清单行按 Unicode 空白 `split_whitespace`（对应 Go `strings.Fields`）取恰好 2 字段、首字段严格 64 位 hex 校验、`name` 仅剥 1 个前导 `*`、后行覆盖前行、hex 统一小写；未在签名清单中的资产剔除；feed `sha256` 非空且与签名值（忽略大小写）不等时报错 `"release <v>: the feed's checksum for <name> is not the signed one; not installed"`；`sha256` 改写为清单小写值，`attest = !newer("0.1.3891", version)`。
  - `Newer` 与上游精确对齐：主段 `strconv.Atoi` int64 语义且非负、恰好 3 段、先 `TrimSpace` + 剥一个 `v` + `+` build metadata 截断 + 首个 `-` 切预发布；预发布段比较用 `ParseUint(s, 10, 64)` 精确语义（**拒绝 `+`/`-`/`_`**，数值标识符低于非数值字符串标识符）。
- `data/go_cross_vectors.json`：99 条验签向量 + 43 条签名向量。全部 `valid` 由 **Go 1.23.0 标准库 `crypto/ed25519.Verify` 实际运行计算**（含 Go 生成的 60 条常规/边界向量、36 条低阶点/非规范编码/`S>=L`/`R` 特殊值/篡改边界向量、RFC 8032 §7.1 经 Python 参考签名器密码学自校验提取的向量；低阶 crafted cofactorless 签名的接受结果也来自 Go 实跑）。所有 43 条 `signVectors` 的 `sigHex` 由 Go `ed25519.Sign` 生成。
- `data/go_newer_vectors.json`：455 组版本号对，由上游 `internal/update/update.go` 中逐字抽取的 `Newer`/`parse`/`comparePre`/`semver` Go 代码实跑产生（每组断言 `Newer(a,b)` 与 `Newer(b,a)` 双向一致），覆盖 `1.0.0-+1`、前导零、uint64 溢出、空 pre 与非法段数等边界。
- `data/signed-sample.msg` 与 `data/signed-sample.sig`：原样复制自上游 `internal/update/testdata/`，真实 CI 生产私钥签名样本，用内嵌生产公钥验证通过。
- 生成/抽取脚本位于 `vm` `/tmp/gen_special.py`、`/tmp/gen_ed25519_vectors.go`、`/tmp/go_verify_batch.go`、`/tmp/gen_newer_vectors.go`（测试本身只用 `include_str!`/`include_bytes!` 内嵌数据，**运行测试不依赖 Python 或 Go 子进程，跨平台 Windows/Linux/macOS 均可直接跑**）。

## 2. 公开 API 签名
`ed25519` 模块：
```rust
pub fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool
pub fn public_key_from_seed(seed: &[u8; 32]) -> [u8; 32]
pub fn sign(seed: &[u8; 32], message: &[u8]) -> [u8; 64]
```
`signed` 模块：
```rust
pub const DEFAULT_SIGNING_KEY_BASE64: &str;
pub const FIRST_SIGNED: &str;       // "0.1.3862"
pub const FIRST_ATTESTED: &str;     // "0.1.3891"
pub const UPDATE_FEED_ENV: &str;    // "MAGPIE_UPDATE_FEED"

pub struct Signed { pub sums: String, pub sig: String }
pub struct Asset { pub url: String, pub size: i64, pub sha256: String, pub api: String, pub github: String, pub attest: bool }
pub struct Release { pub version: String, pub notes: String, pub url: String, pub assets: std::collections::BTreeMap<String, Asset>, pub signed: Option<Signed> }
pub struct VerifyOptions { pub signing_key_base64: String, pub custom_update_feed: bool }
// VerifyOptions 实现 Default（内嵌公钥 + custom_update_feed=false）与 VerifyOptions::from_env()

pub fn newer(a: &str, b: &str) -> bool
pub fn signed_required(version: &str, custom_update_feed: bool) -> bool
pub fn sign_release_message(seed: &[u8; 32], version: &str, sums: &str) -> String
pub fn verify_release(rel: &mut Release, opts: &VerifyOptions) -> Result<(), String>
pub fn verify_release_with_embedded_key(rel: &mut Release, custom_update_feed: bool) -> Result<(), String>
pub fn resolved_signed_assets(rel: &Release, opts: &VerifyOptions) -> Result<std::collections::BTreeMap<String, Asset>, String>
```

## 3. 真实测试证据（vm 独立 #[path] harness）
- Harness：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w5-f`。
- 测试命令：`bash .../w5-coord/cargo-locked.sh .../harnesses/w5-f w5-f test -- --test-threads=2`
- 最终结果：**23 passed; 0 failed; exit code 0**（耗时 5s，测试本体 1.31s）。
  - 日志：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w5-f-20261230-112126-5816.log`（`test result: ok. 23 passed; 0 failed`，`[cargo-locked] cargo exited with code 0 in 5s`）。
- 非 test `cargo check --lib`：见同目录最新 `w5-f check` 日志，exit code 0 且本模块源码 **0 warning**（harness Cargo.toml 有 setup_harness.py 默认生成依赖的 cargo `unused dependency` manifest 提示，非模块源码 warning）。

## 4. 未完成边界与集成说明（诚实声明）
- 本轨道只交付发布签名校验与 Ed25519 基础密码学内核，**尚未接入主仓 `fusion_delta_patch`（H1）或 Tauri 更新器/下载流程**（本机离线，且该接线属主仓 wiring 层）。
- 建议接线方式：为 `fusion_delta_patch::verify::ManifestSignatureVerifier` 实现一个基于 `fusion_release_crypto::ed25519::verify` 的 `Ed25519Verifier`（`ed25519` crate 在 `fusion_delta_patch` 里期望的公钥/签名格式若与上游 base64 不同，在 adapter 中做 hex/base64 适配）；`Release`/`Asset` 签名清单语义直接调用 `signed::verify_release`。
- 时序侧信道说明：本实现验签公开输入采用双加无分支标量乘与 limb 掩码选择，未使用汇编/寄存器级 SIMD 优化；`sign` 内部标量乘同样为常量步数实现，但未经专业侧信道认证审计，生产更新流程验签（公开数据）完全适用，签名私钥运算建议仅在受信 CI 环境使用。
