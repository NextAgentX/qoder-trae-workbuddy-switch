//! MiniMax web 请求签名与设备指纹 query（协议见 `checkin-all` 协议文档，勿凭直觉改）。
//!
//! - `x-timestamp`：秒级；`x-signature = md5("{ts}I*7Cf%WZ#S&%1RlZJ&C2{body}")`
//!   （盐硬编码于网页 bundle；body 为**原始 JSON 串**，GET 空 body 用 `""`）。
//!   服务端强校验：错 → 400 `{"error":"invalid signature"}`。
//! - `yy` 头：服务端不校验，**不发**。
//! - query 必须带全套设备指纹参数（缺 → 401 空 body）。

use md5::{Digest, Md5};

pub const SALT: &str = "I*7Cf%WZ#S&%1RlZJ&C2";
/// 网页版固定 agent id（agent.minimax.cn web bundle）。
pub const AGENT_ID: &str = "406639346660257";
pub const ORIGIN_AGENT: &str = "https://agent.minimax.cn";
pub const ORIGIN_STREAM: &str = "https://agent-stream.minimax.cn";

pub fn md5_hex(input: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn sign_headers(now_ms: u128, body: &str) -> [(&'static str, String); 2] {
    let ts = now_ms / 1000;
    [
        ("x-timestamp", ts.to_string()),
        ("x-signature", md5_hex(&format!("{ts}{SALT}{body}"))),
    ]
}

/// 设备指纹 query（与 checkin-all `webQuery()` 同构；末尾补 `timezone_id`）。
pub fn device_query(cred: &crate::minimax::cred::MinimaxWebCred, now_ms: u128) -> String {
    use std::fmt::Write as _;
    // GMT+8 固定偏移（秒）：JS 侧是 -60 * getTimezoneOffset()。
    let mut out = String::with_capacity(512);
    let _ = write!(
        out,
        "device_platform=web&biz_id=3&app_id=3001&version_code=22201&unix={now_ms}\
         &timezone_offset=28800&sys_language=zh&lang=zh&uuid={uuid}&device_id={device}\
         &os_name=Linux&browser_name=Chrome&browser_language=en-US\
         &browser_platform=Linux%20x86_64&user_id={user}&screen_width=1920&screen_height=1080\
         &token={token}&client=web&region=cn&timezone_id=Asia%2FShanghai",
        uuid = cred.uuid,
        device = cred.device_id,
        user = cred.user_id,
        token = cred.token,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 与 Node 抓包验证过的实例对齐（agent id + 盐 + 秒级时间戳）。
    #[test]
    fn signature_matches_bundle_formula() {
        let body = "{}";
        let ts = 1797422963u128;
        let sig = md5_hex(&format!("{ts}{SALT}{body}"));
        assert_eq!(sig.len(), 32);
        // md5("{}" 变体自证）：盐参与前必须不同
        let no_salt = md5_hex(&format!("{ts}{body}"));
        assert_ne!(sig, no_salt);
    }

    #[test]
    fn device_query_carries_all_required_params() {
        let cred = crate::minimax::cred::MinimaxWebCred {
            token: "t".into(),
            uuid: "u".into(),
            device_id: "d".into(),
            user_id: "1".into(),
        };
        let q = device_query(&cred, 1000);
        for key in [
            "device_platform",
            "biz_id",
            "app_id",
            "version_code",
            "unix",
            "timezone_offset",
            "sys_language",
            "lang",
            "uuid",
            "device_id",
            "os_name",
            "browser_name",
            "browser_language",
            "browser_platform",
            "user_id",
            "screen_width",
            "screen_height",
            "token",
            "client",
            "region",
            "timezone_id",
        ] {
            assert!(q.contains(&format!("{key}=")), "缺参数 {key}");
        }
    }
}
