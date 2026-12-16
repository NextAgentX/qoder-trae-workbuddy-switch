//! webui / CLI 形态的 **MiniMax** 网关宿主（feat/minimax-web · 默认 `127.0.0.1:57896`）。
//!
//! 与 qoder/trae 宿主不同：`minimax` 通道是**独立最小实现**，不实现
//! [`GatewayProduct`]（无池 / 无 failover / 无金库），所以这里不走泛型
//! [`GatewayHost`]，直接起一个 axum listener。
//!
//! 开关：本测试分支默认监听 127.0.0.1:57896；`MINIMAX_GATEWAY_PORT=off|0` 关闭。
//! 鉴权：`MINIMAX_GATEWAY_KEY` 设了则校验 Bearer；未设则只靠回环绑定
//! （模块文档已注明，不声不响对外监听这件事不发生）。

use buddy_switch_gateway::minimax;

/// 按环境开关启动监听；返回监听地址（未启用返回 `None`）。
/// 启动监听（本测试分支**默认开启**，端口 57896）；`MINIMAX_GATEWAY_PORT` 可改端口，
/// 设为 `off`（或 `0`/空）关闭；返回监听地址（关闭返回 `None`）。
pub async fn apply() -> Result<Option<String>, String> {
    let setting = std::env::var("MINIMAX_GATEWAY_PORT").unwrap_or_default();
    let setting = setting.trim().to_owned();
    if matches!(setting.as_str(), "off" | "0") {
        return Ok(None);
    }
    let port: u16 = if setting.is_empty() {
        57896
    } else {
        setting
            .parse()
            .map_err(|error| format!("MINIMAX_GATEWAY_PORT 不是合法端口: {error}"))?
    };
    let addr = format!("127.0.0.1:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|error| format!("{addr} 被占用或不可用（{error}）"))?;
    let bound = listener.local_addr().map_err(|error| error.to_string())?.to_string();
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, minimax::router()).await {
            crate::runtime_log::error("minimax-gateway", format!("监听中断: {error}"));
        }
    });
    Ok(Some(bound))
}
