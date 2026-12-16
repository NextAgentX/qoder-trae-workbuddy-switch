//! A5 · golden 样本回归：三平台认证文件各留一份合成 / 脱敏样本，上游格式一变，
//! 解析与字段断言先红。
//!
//! 样本位于 `tests/golden/<platform>/auth.json`，均为合成占位数据，不含真实凭据。
//! 本测试只做结构与必备字段断言，不访问本机真实环境。

use std::fs;
use std::path::PathBuf;

use serde_json::Value;

struct Fixture {
    dir: &'static str,
    platform: &'static str,
    required: &'static [&'static str],
}

fn fixtures() -> Vec<Fixture> {
    vec![
        Fixture {
            dir: "workbuddy-cn",
            platform: "workbuddy-cn",
            required: &[
                "uid",
                "access_token",
                "refresh_token",
                "expiresAt",
                "domain",
            ],
        },
        Fixture {
            dir: "trae-cn",
            platform: "trae-cn",
            required: &[
                "uid",
                "accessToken",
                "refreshToken",
                "deviceId",
                "expiresAt",
            ],
        },
        Fixture {
            dir: "qoder-global",
            platform: "qoder-global",
            required: &["uid", "accessToken", "refreshToken", "scope", "expiresAt"],
        },
    ]
}

fn sample_path(dir: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(dir)
        .join("auth.json")
}

fn load_sample(dir: &str) -> Value {
    let text = fs::read_to_string(sample_path(dir)).expect("样本文件应存在");
    serde_json::from_str::<Value>(&text).expect("样本应为合法 JSON")
}

fn validate(value: &Value, required: &[&str]) -> Result<(), String> {
    let account = value.get("account").ok_or("缺少 `account` 段")?;
    for field in required {
        let present = match account.get(*field) {
            Some(Value::String(value)) => !value.trim().is_empty(),
            Some(Value::Number(_)) | Some(Value::Bool(_)) => true,
            _ => false,
        };
        if !present {
            return Err(format!("账号缺少必备字段 `{field}`"));
        }
    }
    let version = value
        .get("formatVersion")
        .and_then(Value::as_i64)
        .ok_or("缺少 `formatVersion`")?;
    if version < 1 {
        return Err("formatVersion 不合法".to_string());
    }
    Ok(())
}

/// 三份样本都必须能解析、顶层 platform 匹配、必备字段齐全。
#[test]
fn golden_samples_parse_and_keep_required_fields() {
    for fixture in fixtures() {
        let sample = load_sample(fixture.dir);
        assert_eq!(
            sample.get("platform").and_then(Value::as_str),
            Some(fixture.platform),
            "样本 platform 标注不一致：{}",
            fixture.dir
        );
        validate(&sample, fixture.required)
            .unwrap_or_else(|error| panic!("{} 样本校验失败：{error}", fixture.dir));
    }
}

/// 改坏样本字段（删掉一个必备字段）后，校验必须失败 —— 钉住「样本一变先红」。
#[test]
fn broken_sample_is_rejected_by_validation() {
    for fixture in fixtures() {
        let mut sample = load_sample(fixture.dir);
        let account = sample["account"]
            .as_object_mut()
            .expect("样本有 account 段");
        let removed = fixture.required[0];
        account.remove(removed);
        let result = validate(&sample, fixture.required);
        assert!(
            result.is_err(),
            "删掉 `{removed}` 后的 {} 样本必须校验失败",
            fixture.dir
        );
    }
}

/// 样本里不得出现真实令牌形态（`sk-` 前缀等）；占位符必须可辨识。
#[test]
fn samples_hold_placeholders_not_real_tokens() {
    for fixture in fixtures() {
        let text = fs::read_to_string(sample_path(fixture.dir)).expect("样本可读");
        assert!(
            !text.contains("sk-"),
            "样本不得包含真实 sk- 令牌：{}",
            fixture.dir
        );
    }
}
