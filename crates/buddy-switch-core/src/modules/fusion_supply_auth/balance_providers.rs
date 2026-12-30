//! COMP-10：各厂商余额响应方言解析器与单位换算。
//!
//! 厂商字段与单位对齐上游 magpie `internal/provider/balance.go`（固定 SHA
//! `1161d7fa`）的专用读取器：`readDeepSeek` / `readOpenRouter` / `readMoonshot*` /
//! `readSiliconFlow*` / `readMiniMax` / `readZhipu` / `readStepFun` / `readModelScope` /
//! `readAiHubMix*` / `readCommandCode` / `readVercel`。
//!
//! 通用（NewAPI / sub2api 等）走 [`balance_expr`](super::balance_expr) 的
//! `balance_path` 表达式取值；字段路径可在调用方传入。
//!
//! 单位约定：上游专用读取器的金额字段已是账户币种（元 / 美元 / 魔粒等）；通用解析支持
//! 显式 `unit_divisor`（如字段为分则传 100）。空数组、负数欠费、`is_available` 标记
//! 均按上游语义保留，不强行归零。

use serde_json::Value;

use crate::modules::fusion_supply_auth::balance_expr::{self, ExprError};

/// 余额解析错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BalanceError {
    /// 不认识的厂商标识。
    UnsupportedVendor(String),
    /// 响应结构缺失关键字段。
    MissingField(String),
    /// 响应不是合法 JSON 对象。
    BadReply(String),
    /// 表达式求值失败（透传 [`ExprError`]）。
    Expr(String),
}

impl std::fmt::Display for BalanceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BalanceError::UnsupportedVendor(v) => write!(f, "不支持的厂商 `{v}`"),
            BalanceError::MissingField(m) => write!(f, "缺少字段：{m}"),
            BalanceError::BadReply(m) => write!(f, "回复非法：{m}"),
            BalanceError::Expr(m) => write!(f, "表达式求值失败：{m}"),
        }
    }
}

impl std::error::Error for BalanceError {}

/// 归一化后的厂商余额汇总。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BalanceSummary {
    /// 可用余额（主展示）。
    pub total_balance: Option<f64>,
    /// 赠送 / 套餐余额。
    pub granted_balance: Option<f64>,
    /// 充值余额。
    pub topped_up_balance: Option<f64>,
    /// 已用额度。
    pub used_balance: Option<f64>,
    /// 币种 / 单位（如 `CNY` / `USD` / `魔粒`）。
    pub currency: Option<String>,
    /// 套餐名（上游 `Plan`）。
    pub plan_name: Option<String>,
    /// 厂商显式声明的可用性（如 DeepSeek `is_available`）。
    pub is_available: Option<bool>,
}

fn get<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = v;
    for part in path.split('.') {
        cur = cur.get(part)?;
    }
    Some(cur)
}

fn num_field(v: &Value, path: &str) -> Option<f64> {
    let raw = get(v, path)?;
    match raw {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn str_field(v: &Value, path: &str) -> Option<String> {
    get(v, path).and_then(Value::as_str).map(str::to_string)
}

fn bool_field(v: &Value, path: &str) -> Option<bool> {
    get(v, path).and_then(Value::as_bool)
}

/// 归一化厂商标识（大小写、连字符、下划线、别名）。
pub fn normalize_vendor(vendor: &str) -> &'static str {
    let folded: String = vendor
        .chars()
        .flat_map(|c| c.to_lowercase())
        .filter(|c| c.is_alphanumeric())
        .collect();
    match folded.as_str() {
        "deepseek" => "deepseek",
        "openrouter" => "openrouter",
        "moonshotcn" | "moonshotai" | "moonshot" | "kimi" => "moonshot",
        "siliconflowcn" | "siliconflowcom" | "siliconflow" => "siliconflow",
        "minimax" | "mcode" => "minimax",
        "zhipu" | "glm" | "zhipuai" => "zhipu",
        "stepfun" | "stepcode" => "stepfun",
        "modelscope" => "modelscope",
        "aihubmix" => "aihubmix",
        "commandcode" | "commandcodecli" => "commandcode",
        "xiamimimo" | "xiaomimimo" | "mimo" | "xiaomi" => "xiaomi-mimo",
        "vercel" => "vercel",
        _ => "generic",
    }
}

/// 通用解析：按表达式路径读取各字段；`unit_divisor` 非空时把金额除以它（分→元）。
pub fn parse_with_path(
    body: &Value,
    total_expr: Option<&str>,
    granted_expr: Option<&str>,
    topped_expr: Option<&str>,
    used_expr: Option<&str>,
    currency: Option<&str>,
    plan: Option<&str>,
    unit_divisor: Option<f64>,
) -> Result<BalanceSummary, BalanceError> {
    if !body.is_object() && !body.is_array() {
        return Err(BalanceError::BadReply("余额响应不是对象或数组".to_string()));
    }
    let div = unit_divisor.unwrap_or(1.0);
    let eval = |expr: &str| -> Result<Option<f64>, BalanceError> {
        if expr.is_empty() {
            return Ok(None);
        }
        match balance_expr::eval_amount(body, expr) {
            Ok(n) => Ok(Some(if div != 1.0 { n / div } else { n })),
            Err(ExprError::MissingPath(_)) => Ok(None),
            Err(e) => Err(BalanceError::Expr(e.to_string())),
        }
    };

    Ok(BalanceSummary {
        total_balance: eval(total_expr.unwrap_or(""))?,
        granted_balance: eval(granted_expr.unwrap_or(""))?,
        topped_up_balance: eval(topped_expr.unwrap_or(""))?,
        used_balance: eval(used_expr.unwrap_or(""))?,
        currency: currency.map(str::to_string),
        plan_name: plan.map(str::to_string),
        is_available: None,
    })
}

/// 解析厂商余额响应。
///
/// `body` 是 HTTP 响应体（已解析为 JSON）；`vendor` 可用别名，未识别时返回
/// [`BalanceError::UnsupportedVendor`]（与上游专用读取器覆盖范围一致）。
pub fn parse_vendor_balance(vendor: &str, body: &Value) -> Result<BalanceSummary, BalanceError> {
    if !body.is_object() && !body.is_array() {
        return Err(BalanceError::BadReply("余额响应不是对象或数组".to_string()));
    }
    match normalize_vendor(vendor) {
        "deepseek" => read_deepseek(body),
        "openrouter" => read_openrouter(body),
        "moonshot" => read_moonshot(body),
        "siliconflow" => read_siliconflow(body),
        "minimax" => read_minimax(body),
        "zhipu" => read_zhipu(body),
        "stepfun" => read_stepfun(body),
        "modelscope" => read_modelscope(body),
        "aihubmix" => read_aihubmix(body),
        "commandcode" => read_commandcode(body),
        "xiaomi-mimo" => read_xiaomi_mimo(body),
        "vercel" => read_vercel(body),
        other => Err(BalanceError::UnsupportedVendor(other.to_string())),
    }
}

fn read_deepseek(body: &Value) -> Result<BalanceSummary, BalanceError> {
    let infos = get(body, "balance_infos")
        .and_then(Value::as_array)
        .ok_or_else(|| BalanceError::MissingField("balance_infos".to_string()))?;
    if infos.is_empty() {
        return Ok(BalanceSummary {
            total_balance: None,
            granted_balance: None,
            topped_up_balance: None,
            currency: None,
            is_available: None,
            ..Default::default()
        });
    }
    let first = &infos[0];
    Ok(BalanceSummary {
        total_balance: num_field(first, "total_balance"),
        granted_balance: num_field(first, "granted_balance"),
        topped_up_balance: num_field(first, "topped_up_balance"),
        used_balance: None,
        currency: str_field(first, "currency"),
        plan_name: None,
        is_available: bool_field(first, "is_available"),
    })
}

fn read_openrouter(body: &Value) -> Result<BalanceSummary, BalanceError> {
    let credits = num_field(body, "data.total_credits")
        .ok_or_else(|| BalanceError::MissingField("data.total_credits".to_string()))?;
    let usage = num_field(body, "data.total_usage").unwrap_or(0.0);
    Ok(BalanceSummary {
        total_balance: Some(credits - usage),
        granted_balance: None,
        topped_up_balance: None,
        used_balance: Some(usage),
        currency: Some("USD".to_string()),
        plan_name: None,
        is_available: None,
    })
}

fn read_moonshot(body: &Value) -> Result<BalanceSummary, BalanceError> {
    Ok(BalanceSummary {
        total_balance: num_field(body, "data.available_balance"),
        granted_balance: None,
        topped_up_balance: None,
        used_balance: num_field(body, "data.used_balance"),
        currency: str_field(body, "data.currency"),
        plan_name: None,
        is_available: None,
    })
}

fn read_siliconflow(body: &Value) -> Result<BalanceSummary, BalanceError> {
    Ok(BalanceSummary {
        total_balance: num_field(body, "data.totalBalance"),
        granted_balance: num_field(body, "data.grantBalance"),
        topped_up_balance: num_field(body, "data.toppedBalance"),
        used_balance: num_field(body, "data.usedBalance"),
        currency: str_field(body, "data.currency"),
        plan_name: None,
        is_available: None,
    })
}

fn read_minimax(body: &Value) -> Result<BalanceSummary, BalanceError> {
    let code = num_field(body, "base_resp.status_code").unwrap_or(0.0);
    if code != 0.0 {
        return Err(BalanceError::MissingField(format!(
            "base_resp.status_code={code}（厂商返回错误）"
        )));
    }
    Ok(BalanceSummary {
        total_balance: num_field(body, "balance.available_amount"),
        granted_balance: None,
        topped_up_balance: None,
        used_balance: None,
        currency: str_field(body, "balance.currency"),
        plan_name: None,
        is_available: None,
    })
}

fn read_zhipu(body: &Value) -> Result<BalanceSummary, BalanceError> {
    Ok(BalanceSummary {
        total_balance: num_field(body, "data.availableBalance"),
        granted_balance: num_field(body, "data.grantedBalance"),
        topped_up_balance: num_field(body, "data.toppedBalance"),
        used_balance: num_field(body, "data.usedBalance"),
        currency: str_field(body, "data.currency"),
        plan_name: None,
        is_available: None,
    })
}

fn read_stepfun(body: &Value) -> Result<BalanceSummary, BalanceError> {
    Ok(BalanceSummary {
        total_balance: num_field(body, "data.balance"),
        granted_balance: None,
        topped_up_balance: None,
        used_balance: None,
        currency: str_field(body, "data.currency"),
        plan_name: None,
        is_available: None,
    })
}

fn read_modelscope(body: &Value) -> Result<BalanceSummary, BalanceError> {
    Ok(BalanceSummary {
        total_balance: num_field(body, "data.available_balance"),
        granted_balance: None,
        topped_up_balance: None,
        used_balance: num_field(body, "data.used_balance"),
        currency: Some("魔粒".to_string()),
        plan_name: None,
        is_available: None,
    })
}

fn read_aihubmix(body: &Value) -> Result<BalanceSummary, BalanceError> {
    // 账号口径：total_usage / 500000 折算美元额度（对齐上游 readAiHubMixAccount）。
    let usage = num_field(body, "data.total_usage").unwrap_or(0.0);
    Ok(BalanceSummary {
        total_balance: Some(usage / 500_000.0),
        granted_balance: None,
        topped_up_balance: None,
        used_balance: Some(usage),
        currency: Some("USD".to_string()),
        plan_name: None,
        is_available: None,
    })
}

fn read_commandcode(body: &Value) -> Result<BalanceSummary, BalanceError> {
    Ok(BalanceSummary {
        total_balance: num_field(body, "data.balance"),
        granted_balance: None,
        topped_up_balance: None,
        used_balance: None,
        currency: str_field(body, "data.currency"),
        plan_name: None,
        is_available: None,
    })
}

fn read_xiaomi_mimo(body: &Value) -> Result<BalanceSummary, BalanceError> {
    Ok(BalanceSummary {
        total_balance: num_field(body, "data.total_balance"),
        granted_balance: None,
        topped_up_balance: None,
        used_balance: None,
        currency: str_field(body, "data.currency"),
        plan_name: None,
        is_available: None,
    })
}

fn read_vercel(body: &Value) -> Result<BalanceSummary, BalanceError> {
    Ok(BalanceSummary {
        total_balance: num_field(body, "data.balance"),
        granted_balance: None,
        topped_up_balance: None,
        used_balance: None,
        currency: str_field(body, "data.currency"),
        plan_name: None,
        is_available: None,
    })
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deepseek_读余额_赠送充值_可用性_币种() {
        let body = json!({
            "balance_infos": [{
                "currency": "CNY",
                "total_balance": "110.00",
                "granted_balance": "10.00",
                "topped_up_balance": "100.00",
                "is_available": true
            }]
        });
        let s = parse_vendor_balance("deepseek", &body).unwrap();
        assert_eq!(s.total_balance, Some(110.0));
        assert_eq!(s.granted_balance, Some(10.0));
        assert_eq!(s.topped_up_balance, Some(100.0));
        assert_eq!(s.currency, Some("CNY".to_string()));
        assert_eq!(s.is_available, Some(true));
    }

    #[test]
    fn deepseek_空数组不炸不出0() {
        let body = json!({ "balance_infos": [] });
        let s = parse_vendor_balance("DeepSeek", &body).unwrap();
        assert!(s.total_balance.is_none());
        assert!(s.granted_balance.is_none());
    }

    #[test]
    fn deepseek_负数欠费保留() {
        let body = json!({ "balance_infos": [{ "total_balance": "-3.25" }] });
        let s = parse_vendor_balance("deepseek", &body).unwrap();
        assert_eq!(s.total_balance, Some(-3.25));
    }

    #[test]
    fn openrouter_credits减usage_美元() {
        let body = json!({ "data": { "total_credits": 12.5, "total_usage": 3.0 } });
        let s = parse_vendor_balance("openrouter", &body).unwrap();
        assert_eq!(s.total_balance, Some(9.5));
        assert_eq!(s.used_balance, Some(3.0));
        assert_eq!(s.currency, Some("USD".to_string()));
    }

    #[test]
    fn openrouter_缺usage按0() {
        let body = json!({ "data": { "total_credits": 8.0 } });
        let s = parse_vendor_balance("openrouter", &body).unwrap();
        assert_eq!(s.total_balance, Some(8.0));
    }

    #[test]
    fn moonshot_读可用余额与已用() {
        let body = json!({ "data": { "available_balance": 42.0, "used_balance": 7.5, "currency": "CNY" } });
        let s = parse_vendor_balance("moonshot-cn", &body).unwrap();
        assert_eq!(s.total_balance, Some(42.0));
        assert_eq!(s.used_balance, Some(7.5));
        assert_eq!(s.currency, Some("CNY".to_string()));
    }

    #[test]
    fn siliconflow_四分余额() {
        let body = json!({
            "data": {
                "totalBalance": 50.0,
                "grantBalance": 20.0,
                "toppedBalance": 30.0,
                "usedBalance": 5.0
            }
        });
        let s = parse_vendor_balance("siliconflow-com", &body).unwrap();
        assert_eq!(s.total_balance, Some(50.0));
        assert_eq!(s.granted_balance, Some(20.0));
        assert_eq!(s.topped_up_balance, Some(30.0));
        assert_eq!(s.used_balance, Some(5.0));
    }

    #[test]
    fn minimax_statuscode非0报错_可用金额读取() {
        let ok = json!({ "base_resp": { "status_code": 0 }, "balance": { "available_amount": 12.0 } });
        let s = parse_vendor_balance("mcode", &ok).unwrap();
        assert_eq!(s.total_balance, Some(12.0));

        let bad = json!({ "base_resp": { "status_code": 4201 }, "balance": {} });
        assert!(parse_vendor_balance("minimax", &bad).is_err());
    }

    #[test]
    fn zhipu_四分余额() {
        let body = json!({
            "data": {
                "availableBalance": 30.0,
                "grantedBalance": 10.0,
                "toppedBalance": 20.0,
                "usedBalance": 4.0
            }
        });
        let s = parse_vendor_balance("zhipu", &body).unwrap();
        assert_eq!(s.total_balance, Some(30.0));
        assert_eq!(s.granted_balance, Some(10.0));
        assert_eq!(s.topped_up_balance, Some(20.0));
        assert_eq!(s.used_balance, Some(4.0));
    }

    #[test]
    fn stepfun_modelscope_vercel_commandcode_mimo_字段对齐() {
        let step = json!({ "data": { "balance": 9.9 } });
        assert_eq!(parse_vendor_balance("stepcode", &step).unwrap().total_balance, Some(9.9));

        let ms = json!({ "data": { "available_balance": 120.0 } });
        let s = parse_vendor_balance("modelscope", &ms).unwrap();
        assert_eq!(s.total_balance, Some(120.0));
        assert_eq!(s.currency, Some("魔粒".to_string()));

        let vercel = json!({ "data": { "balance": 3.3 } });
        assert_eq!(parse_vendor_balance("vercel", &vercel).unwrap().total_balance, Some(3.3));

        let cc = json!({ "data": { "balance": 1.1 } });
        assert_eq!(parse_vendor_balance("commandcode", &cc).unwrap().total_balance, Some(1.1));

        let mimo = json!({ "data": { "total_balance": 6.6 } });
        assert_eq!(parse_vendor_balance("xiaomi", &mimo).unwrap().total_balance, Some(6.6));
    }

    #[test]
    fn aihubmix_usage折算美元() {
        let body = json!({ "data": { "total_usage": 2_500_000 } });
        let s = parse_vendor_balance("aihubmix", &body).unwrap();
        assert_eq!(s.total_balance, Some(5.0));
        assert_eq!(s.used_balance, Some(2_500_000.0));
    }

    #[test]
    fn 通用解析_表达式与单位换算() {
        let body = json!({ "data": { "balance": 500, "used": 200, "currency": "CNY" } });
        let s = parse_with_path(
            &body,
            Some("data.balance"),
            None,
            None,
            Some("data.used"),
            Some("CNY"),
            None,
            Some(100.0),
        )
        .unwrap();
        assert_eq!(s.total_balance, Some(5.0));
        assert_eq!(s.used_balance, Some(2.0));
        assert_eq!(s.currency, Some("CNY".to_string()));
    }

    #[test]
    fn 通用解析_缺失路径返None不报错() {
        let body = json!({ "data": {} });
        let s = parse_with_path(&body, Some("data.balance"), None, None, None, None, None, None).unwrap();
        assert!(s.total_balance.is_none());
    }

    #[test]
    fn 不支持厂商报错() {
        let body = json!({});
        assert!(matches!(
            parse_vendor_balance("some-future-vendor", &body),
            Err(BalanceError::UnsupportedVendor(_))
        ));
    }

    #[test]
    fn 非对象回复报错() {
        let body = json!("not-an-object");
        assert!(parse_vendor_balance("deepseek", &body).is_err());
    }

    #[test]
    fn 别名归一覆盖主要厂商() {
        assert_eq!(normalize_vendor("OPENROUTER"), "openrouter");
        assert_eq!(normalize_vendor("Kimi"), "moonshot");
        assert_eq!(normalize_vendor("SiliconFlow_CN"), "siliconflow");
        assert_eq!(normalize_vendor("StepCode"), "stepfun");
        assert_eq!(normalize_vendor("MiMo"), "xiaomi-mimo");
        assert_eq!(normalize_vendor("未知"), "generic");
    }
}
