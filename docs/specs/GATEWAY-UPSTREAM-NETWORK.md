# 网关上游出站网络（直连 / 系统代理 / 重定向限制）

> 状态：现行 · 2026-11-08 落地；2026-12-18 补上游重定向限制；2026-12-18 补企业 CA 自定义根证书（WS-28）

## 一句话

**三条产品线的上游请求一律默认直连**，只有显式打开 WorkBuddy 的「上游连接方式」开关才走系统代理。

## 为什么必须钉住这条

`reqwest::Client::builder()` **不带 `.no_proxy()` 时会自动读取** `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY`。而这些变量典型地由代理客户端写入 **User 作用域**（持久化进注册表），**关掉代理客户端也仍然存在**。

后果是每一条上游请求都先去连环境变量里那个本地代理端口（典型如 `127.0.0.1:7897`）：

| 代理状态 | 表现 |
|:--|:--|
| 端口已关 | 连接被拒 ⇒ `error sending request for url (...)` |
| 端口还在但链路坏 | 代理侧把 TLS 握手中断 ⇒ `SSL: UNEXPECTED_EOF_WHILE_READING` |

两种表现都长得像「**必须开着代理才能用**」，而真实情况往往相反。某台 Windows 机器上的对照实测（TUN 关闭）：

| 目标 | 直连 | 经本地 HTTP 代理 |
|:--|:--|:--|
| `www.workbuddy.ai` | ✅ TLS 1.3，约 0.2s | ❌ `UNEXPECTED_EOF_WHILE_READING` |
| `www.codebuddy.cn` | ✅ | ✅ |
| `qoder.com` | ✅ | ✅ |
| `api3.qoder.sh` | ✅ | ✅ |

即「代理对某个上游是坏的那条路、直连才是通的」完全可能，所以**默认不该由环境变量替用户决定出口**。

## 实现

| 产品线 | 位置 | 做法 |
|:--|:--|:--|
| Qoder | `crates/buddy-switch-gateway/src/qoder/mod.rs` | 硬编码 `.no_proxy()` |
| Trae | `crates/buddy-switch-gateway/src/trae/mod.rs` | 硬编码 `.no_proxy()` |
| **WorkBuddy** | `crates/buddy-switch-gateway/src/state.rs` | 按配置 `upstream_via_proxy`（**默认 `false`**）决定是否 `.no_proxy()` |
| 共享 HTTP 层 | `crates/buddy-switch-core/src/modules/config.rs` | `http_request` 在拿到响应前失败时**回落直连重试一次** |

### WorkBuddy 为何用配置项而非硬编码

Qoder / Trae 硬编码即可（没有「只有代理能到上游」的常见场景）。WorkBuddy 的 `www.workbuddy.ai` 是国际站，存在少数网络下只有代理可达，因此留了逃生口：

- 配置键：`upstream_via_proxy`（`#[serde(alias = "upstreamViaProxy")]`，默认 `false`）
- 界面：WorkBuddy → 网关 → 模型 页的「上游连接方式」开关（复用 `ContextSourceCard`）
- ⚠️ **切换后需重启应用**：`reqwest::Client` 在网关状态初始化时构建一次，无法热改代理（与 `max_body_mb` 同类限制）

### 共享 HTTP 层的回落

`config.rs` 的 `http_request_with_proxy` 对**环境代理**这一档做回落：`send()` 返回 `Err` ⇒ 意味着零响应字节到达 ⇒ 换 `direct_client()`（`.no_proxy()`）重发一次。

- 只对环境代理回落；**显式** `Some(proxy)` 不回落（那是调用方明确指定的出口，不许偷偷改）
- 直连也失败 ⇒ 仍报**原始**错误，不掩盖真实故障

> 早期版本只认 `is_connect()` / `is_timeout()`，**漏掉了「代理端口活着但 TLS 被掐断」**这一最常见坏法，于是兜底不触发 —— 这正是「必须开代理」现象的成因。现已放宽为「任何发送前失败」。

## 上游重定向限制（2026-12-18）

WB 主上游（`state.rs`）、Trae（`trae/mod.rs`）、Qoder（`qoder/mod.rs`）的 `reqwest::Client` 统一挂 `crate::upstream_http::upstream_redirect_policy()`：

- **只允许同主机跳转**（host 相同，忽略端口差异），最多 **3 跳**；跨主机重定向直接停止跟随，由上游响应本身决定后续（不把 `Authorization` / 请求体带到别的主机）。
- 纯谓词 `redirect_allowed` 与回环集成测试在 `crates/buddy-switch-gateway/src/upstream_http.rs`；`sync_price_catalog`、`external.rs`、`trae/catalog.rs` 未接入（非推理上游）。
- 仅限推理上游客户端；企业 CA 自定义根证书（WS-28）已在同一组 builder 上统一挂，见下文「企业 CA 自定义根证书」。

## 企业 CA 自定义根证书（WS-28，2026-12-18）

企业内网常见 TLS 中间人（MITM）网关：上游（`www.workbuddy.ai` / `api.trae.cn` / `api3.qoder.sh` 等）证书由企业根 CA 签发，而 gateway 的 reqwest 客户端走 `rustls-tls`（内置 **webpki-roots 公共根**，**不读 Windows 证书库**），默认信任库里没有企业根时握手失败。WS-28 允许把一个 PEM 根证书文件**追加**到推理上游 client 的根信任库。

### 配置键

三处产品配置**同名同义**，均为可选 `Option<String>`，serde 名 `upstream_ca_path`（同时接受 camelCase 别名 `upstreamCaPath`）；缺键 / `null` / 空串 / 纯空白都视为**未配置**：

| 产品 | 结构体（文件） | 配置文件 |
|:--|:--|:--|
| WB 主上游 | `GatewayConfig`（`crates/buddy-switch-gateway/src/state.rs`） | `~/.buddy-switch/gateway_config.json` |
| Trae | `TraeGatewayConfig`（`crates/buddy-switch-gateway/src/trae/mod.rs`） | `~/.buddy-switch/trae/api_gateway.json` |
| Qoder | `QoderGatewayConfig`（`crates/buddy-switch-gateway/src/qoder/mod.rs`） | `~/.buddy-switch/qoder/gateway_config.json` |

> 任务书曾写「字段加在 `buddy-switch-core/src/modules/config.rs`」，但实际 `GatewayConfig` 定义在 gateway crate 的 `state.rs`（core 的 `config.rs` 中没有该结构体）；Trae/Qoder 又各有独立配置结构，故字段落在上述三个 gateway 配置结构体上，core 未改动。

### 行为与安全边界

- 一个 PEM 文件可拼接**多张** `-----BEGIN CERTIFICATE-----` 块（企业 CA 链 / 多根）。helper `crate::upstream_tls::apply_upstream_tls(&mut builder, ca_path)` 用 `reqwest::Certificate::from_pem_bundle` 一次性解析为 `Vec<Certificate>`，再逐张 `ClientBuilder::add_root_certificate`。
- 只做**追加信任根**：**绝不**使用 `danger_accept_invalid_certs`，不关闭主机名 / 有效期 / 链校验；内置 webpki-roots 根与自定义 CA 并存。
- 解析在追加之前一次性完成：任一证书解析失败时不会向 builder 追加半套根。
- **未配置时零影响**：`None` / 空白路径直接 `Ok(())` 返回，不读盘、不产生错误路径，client 构造与历史逐字节一致。

### 错误语义（不静默忽略）

helper 对以下情况返回带文件路径的中文 `Err(String)`：

| 情况 | 错误文案前缀 |
|:--|:--|
| 文件不存在 / 无权限 / 是目录等 IO 失败 | `读取企业 CA 根证书文件失败（<路径>）：…` |
| 坏 base64 / 畸形 PEM 块 | `解析企业 CA 根证书 PEM 失败（<路径>）：…` |
| 空文件 / 无任何 `CERTIFICATE` 块 | `企业 CA 根证书文件未包含任何 PEM 证书（<路径>）…` |

三处产品状态的 `new()` 均为 **infallible**（调用方含 server 与大量测试，本期不改签名），因此接线策略是：helper / client 构建失败时 `eprintln!` 打印明确错误并写入各自 `last_error`（管理面 `/status` 可见），client 回落为默认根构建（**TLS 校验不降级**）；若企业 CA 确实必需，首个上游请求会在 TLS 握手时明确失败，而不是被悄悄吞掉。Trae / Qoder 的 `build_http_client(ca_path) -> Result<reqwest::Client, String>` 是可直接单测的 Result 接缝；WB 在 `GatewayState::new` 内联处理。

### 生效边界

`reqwest::Client` 在各网关状态初始化时构建一次，与 `upstream_via_proxy` / `max_body_mb` 同为**启动期固化项**：修改 `upstream_ca_path` 后**需重启应用**生效。

### 接线范围与未接线判定

已接线（推理上游 TLS client）：

- WB 主上游：`state.rs` `GatewayState::new` 内的 `reqwest::Client::builder()`（约 `state.rs:724`），经 `UpstreamClient::new(http)` 供 WB 全部推理请求使用；`catalog_probe.rs` 无独立 client，复用 `state.upstream`，自动覆盖。
- Trae：`trae/mod.rs` `build_http_client(ca_path)`（约 `trae/mod.rs:817`）。
- Qoder：`qoder/mod.rs` `build_http_client(ca_path)`（约 `qoder/mod.rs:82`）。

**未接线**（均非推理上游 TLS 链路，附判定依据）：

- **unified 路由**：`unified/routes.rs:842` 的 client 仅用于 `forward_external` 转发到本机外部平台网关 `http://127.0.0.1:{port}`（**明文回环、无 TLS**），挂根证书无意义；统一入口的 WB / Trae / Qoder 命名空间流量复用三家 state 的 client（`unified/state.rs` 按命名空间分发到对应 `chat_for_region`），已被上述三处覆盖。`unified/config.rs` 因此不加字段（也不在本期允许改动清单内）。
- `external.rs` 三处 builder：`models_snapshot` / router proxy 均指向本机回环外部网关（`http://127.0.0.1:{port}`），另一处是带 SSRF 防护的远程图片公网下载，属公共出站而非推理上游，不接。
- `state.rs::sync_price_catalog`（models.dev 价格目录）与 `trae/catalog.rs:425`（Trae 模型目录抓取）是非推理的公共目录出站，与 WS-4 重定向策略口径一致，不接。

### TLS 后端与遗留风险

- gateway 依赖 `reqwest` 0.12 `rustls-tls`（= `rustls-tls-webpki-roots`），默认信任内置公共根；企业 CA 必须以 **PEM 文件**提供，本期不支持直接读取 Windows 证书存储。helper 基于 `Certificate::from_pem_bundle`，native-tls 后端同样可用（本期未切换后端）。
- 坏配置在启动期**不阻止进程启动**（infallible `new` + 回落默认 client），错误经 `last_error` / `eprintln!` 暴露；若未来要求「配置错误即启动失败」，需把三个 `new()` 改为 `Result` 并同步 server / 测试调用方（超出本期文件范围）。
- 仅覆盖推理上游 client；外部积分、价格目录、远程图片下载等公共出站请求不覆盖。

## 回归防线

- `state.rs::tests::upstream_client_defaults_to_direct_connection` —— 默认值必须是直连，旧配置缺键也必须是直连，且必须接受 camelCase 别名
- `state.rs::tests::gateway_config_serializes_with_snake_case_keys` —— 序列化键集**钉死**，新增配置项必须同步登记（否则前端会静默丢字段）；Trae 侧 `trae::tests::config_serializes_with_pinned_snake_case_keys` 同理，两处均已登记 `upstream_ca_path`
- `upstream_tls::tests::*` —— WS-28 helper：未配置（None/空串/空白）零影响、文件缺失 / 空文件 / 坏 PEM / 畸形块均返回含路径的 Err、单证书与多证书 bundle 可解析并成功 build client
- `qoder::tests::build_http_client_handles_enterprise_ca_config` —— WS-28 接线集成测试：真实走 Qoder builder 链（超时 + 重定向 + CA helper），临时文件验证坏配置 Err、合法 / 多证书 Ok，不依赖真实用户目录、不发起真实 TLS 握手

## 排查手法

```powershell
# 1) 上游是否可达（直连 vs 经代理）
#    用任意 Python/curl 分别测 443 的 TLS 握手，看是否 SSLEOF

# 2) 应用实际走了哪条路
$pid = (Get-Process buddy-switch-rust).Id
Get-NetTCPConnection -OwningProcess $pid -State Established |
  Group-Object RemotePort | Select-Object Name, Count
#   RemotePort 7897 = 走了系统代理；其它 = 直连

# 3) TUN 虚拟网卡残留（部分 VPN 客户端关闭界面后不清理）
Get-NetAdapter -ErrorAction SilentlyContinue |
  Where-Object { $_.InterfaceDescription -match 'TUN|TAP|wintun' } |
  Select-Object Name, Status
```

若虚拟网卡仍抢占默认路由，先在 VPN 客户端里彻底关闭 TUN 模式；这属于**网络层**问题，与网关出站配置无关。

## 相关

- 请求代理（把**客户端**指向本机网关，C 路）：[`P12-ARCH.md`](P12-ARCH.md) —— 与本文是**两件不同的事**：本文讲网关怎么出站，P12 讲客户端怎么进来
