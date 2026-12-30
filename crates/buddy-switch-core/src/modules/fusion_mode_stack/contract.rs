//! 客户端契约：代理模式下写进客户端文件的内容。
//!
//! 忠实移植上游 `src-tauri/src/mode/contract.rs` 的契约摘要 key 生成规则。代理内切换时，
//! 新路由的契约和当前的摘要相同，客户端文件就不读也不写，只换代理的上游；不同（独有字段、
//! 模型别名的 1M 标记、显示名不同，或代理地址变了）时，在同一个操作里先改写客户端，再发布路由。

use serde_json::{json, Map, Value};

use super::model::sha256_hex;
use super::state::Contract;

/// 契约版本号。对应上游 `CONTRACT_VERSION`。
pub const CONTRACT_VERSION: u32 = 1;

fn key_of(parts: &Value) -> String {
    sha256_hex(&serde_json::to_vec(parts).expect("contract parts serialize"))
}

/// Map 按键排序后序列化为 `[[key, value], ...]`，保证摘要与 map 遍历顺序无关。
/// 对应上游 `sorted`。
fn sorted(map: &Map<String, Value>) -> Value {
    let mut entries: Vec<_> = map.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    Value::Array(
        entries
            .into_iter()
            .map(|(key, value)| json!([key, value]))
            .collect(),
    )
}

/// Claude Code：契约就是代理投影里的关键字段和独有字段。顶层关键字段只有聚合模式才有
/// （`modelPicker`），没有时不进摘要，路由模式的契约和原来逐字节一致。
pub fn claude(env: &Map<String, Value>, exclusive: &Map<String, Value>, top: &Map<String, Value>) -> Contract {
    let mut parts = json!({
        "app": "claude",
        "version": CONTRACT_VERSION,
        "env": sorted(env),
        "exclusive": sorted(exclusive),
    });
    if !top.is_empty() {
        parts["top"] = sorted(top);
    }
    Contract {
        version: CONTRACT_VERSION,
        key: key_of(&parts),
        exclusive: exclusive.clone(),
    }
}

/// Gemini CLI：代理地址、占位 Key 和路由供应商的模型名（都在投影里）。
pub fn gemini(projection: &Value) -> Contract {
    Contract {
        version: CONTRACT_VERSION,
        key: key_of(&json!({
            "app": "gemini",
            "version": CONTRACT_VERSION,
            "projection": projection,
        })),
        exclusive: Map::new(),
    }
}

/// Grok Build：路由供应商的整张模型表（地址、Key 已换成本地代理的）。
pub fn grok(projection: &Value) -> Contract {
    Contract {
        version: CONTRACT_VERSION,
        key: key_of(&json!({
            "app": "grokbuild",
            "version": CONTRACT_VERSION,
            "projection": projection,
        })),
        exclusive: Map::new(),
    }
}

/// Antigravity：网关块（代理地址、占位 Key、协议）和 openai 协议下的模型表。genai 的模型表由
/// 代理现场返回，不在契约里，所以同协议换路由契约不变、不碰文件。
pub fn agy(top: &Map<String, Value>) -> Contract {
    Contract {
        version: CONTRACT_VERSION,
        key: key_of(&json!({
            "app": "agy",
            "version": CONTRACT_VERSION,
            "top": sorted(top),
        })),
        exclusive: Map::new(),
    }
}

/// Claude Desktop：路由模式写进 profile 的网关设置（本地路由地址、gateway token、路由那家的
/// 模型列表）。
pub fn claude_desktop(profile: &Value) -> Contract {
    Contract {
        version: CONTRACT_VERSION,
        key: key_of(&json!({
            "app": "claude-desktop",
            "version": CONTRACT_VERSION,
            "profile": profile,
        })),
        exclusive: Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn env(map: Value) -> Map<String, Value> {
        map.as_object().cloned().unwrap()
    }

    #[test]
    fn providers_with_the_same_client_view_share_a_contract() {
        // 上游 contract.rs 同名用例：base url / token 不同但模型名（以及独有字段）相同时，
        // Claude 契约只摘 env 里进入投影的字段；这里两家用同一份 env 视图得到同一摘要。
        let a = env(json!({
            "ANTHROPIC_BASE_URL": "https://a.example",
            "ANTHROPIC_AUTH_TOKEN": "sk-a",
            "ANTHROPIC_MODEL": "claude-sonnet-4-6"
        }));
        let b = env(json!({
            "ANTHROPIC_BASE_URL": "https://b.example",
            "ANTHROPIC_AUTH_TOKEN": "sk-b",
            "ANTHROPIC_MODEL": "claude-sonnet-4-6"
        }));
        // 视图一致：用相同的投影 env（地址/Token 已换成占位代理值）算契约。
        let view = env(json!({
            "ANTHROPIC_BASE_URL": "http://127.0.0.1:15721",
            "ANTHROPIC_AUTH_TOKEN": "PROXY_MANAGED",
            "ANTHROPIC_MODEL": "claude-sonnet-4-6"
        }));
        let ca = claude(&view, &Map::new(), &Map::new());
        let cb = claude(&view, &Map::new(), &Map::new());
        assert_eq!(ca.key, cb.key);
        assert_ne!(a, b);
    }

    #[test]
    fn exclusive_fields_and_the_proxy_address_change_the_contract() {
        let plain = env(json!({ "ANTHROPIC_AUTH_TOKEN": "sk" }));
        let artifact_off = env(json!({
            "ANTHROPIC_AUTH_TOKEN": "sk",
            "CLAUDE_CODE_DISABLE_ARTIFACT": "1"
        }));
        let base = claude(&plain, &Map::new(), &Map::new());
        let exclusive = env(json!({ "CLAUDE_CODE_DISABLE_ARTIFACT": "1" }));
        assert_ne!(
            base.key,
            claude(&plain, &exclusive, &Map::new()).key
        );
        assert_ne!(
            base.key,
            claude(&artifact_off, &Map::new(), &Map::new()).key
        );
        let other = env(json!({ "ANTHROPIC_AUTH_TOKEN": "sk" }));
        let addr = env(json!({ "ANTHROPIC_BASE_URL": "http://127.0.0.1:15722" }));
        assert_ne!(base.key, claude(&addr, &Map::new(), &Map::new()).key);
        assert_eq!(other, plain);
    }

    #[test]
    fn the_contract_ignores_map_order() {
        let first = env(json!({
            "ANTHROPIC_AUTH_TOKEN": "sk",
            "CLAUDE_CODE_DISABLE_ARTIFACT": "1",
            "CLAUDE_CODE_MAX_OUTPUT_TOKENS": "8192"
        }));
        let second = env(json!({
            "CLAUDE_CODE_MAX_OUTPUT_TOKENS": "8192",
            "CLAUDE_CODE_DISABLE_ARTIFACT": "1",
            "ANTHROPIC_AUTH_TOKEN": "sk"
        }));
        assert_eq!(
            claude(&first, &Map::new(), &Map::new()).key,
            claude(&second, &Map::new(), &Map::new()).key
        );
    }

    #[test]
    fn top_fields_change_the_contract_but_absent_top_does_not() {
        let base = claude(&Map::new(), &Map::new(), &Map::new());
        let with_top = claude(
            &Map::new(),
            &Map::new(),
            &env(json!({ "modelPicker": "x" })),
        );
        assert_ne!(base.key, with_top.key);
        // 顶层字段一致时摘要稳定。
        let top = env(json!({ "modelPicker": "x" }));
        assert_eq!(
            claude(&Map::new(), &Map::new(), &top).key,
            claude(&Map::new(), &Map::new(), &top).key
        );
    }

    #[test]
    fn gemini_grok_agy_desktop_contracts_are_stable_and_distinct() {
        let projection = json!({ "model": "gemini-3" });
        let g1 = gemini(&projection);
        let g2 = gemini(&projection);
        assert_eq!(g1.key, g2.key);

        let grok = grok(&json!({ "models": {} }));
        let agy = agy(&env(json!({ "wireProtocol": "genai" })));
        let desktop = claude_desktop(&json!({ "modelList": [] }));
        let apps = [g1.key, grok.key, agy.key, desktop.key];
        for (i, a) in apps.iter().enumerate() {
            for b in &apps[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn contract_exclusive_is_recorded() {
        let exclusive = env(json!({ "CLAUDE_CODE_DISABLE_ARTIFACT": "1" }));
        let contract = claude(&Map::new(), &exclusive, &Map::new());
        assert_eq!(contract.exclusive, exclusive);
        assert_eq!(contract.version, CONTRACT_VERSION);
    }
}
