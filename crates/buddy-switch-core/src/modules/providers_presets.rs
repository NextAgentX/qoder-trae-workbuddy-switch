//! 内置供应商预设（magpie「Providers」全量预设移植）。
//!
//! 数据来源：magpie（yetone/magpie，MIT License，Copyright (c) 2026 yetone）
//! `internal/provider/presets.go`（2026-12 对照本机参考副本整理）。
//!
//! 与 magpie 全量 75 条顶层预设一一对应（`presets` 切片逐条抽取；其中带多区域 /
//! 自定义端点 / 决策 API 的条目按本仓单地址契约取默认地址或示例占位地址，见各条注释）。
//! 每条只取本仓契约用得到的单地址字段（`baseUrl` + `apiFormat`）：多协议
//! （chat/responses/anthropic）默认取 Chat（无 Chat 取 Responses / Anthropic），
//! 用户在表单里可切换 apiFormat 后自行改地址。
//! 预设仅用于「新增供应商」时快速填充，不参与台账持久化；用户保存后以台账记录为准。
//!
//! 字段契约见 `src/lib/api/providers.ts` 的 `GatewayProviderPreset`：
//! `{ id, name, baseUrl, apiFormat, defaultModels?, category? }`。

use serde::Serialize;

/// 一条内置预设。序列化为 camelCase，与前端 `GatewayProviderPreset` 对齐。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub base_url: &'static str,
    /// `anthropic` | `openai-chat` | `openai-responses`
    pub api_format: &'static str,
    pub default_models: &'static [&'static str],
    /// `vendor`（厂商）| `relay`（聚合/中转）| `local`（本机）
    pub category: &'static str,
}

/// 预设表（顺序沿用 magpie `presets` 切片顺序；前端下拉按 category 分组展示）。
pub const PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        id: "anthropic",
        name: "Anthropic",
        base_url: "https://api.anthropic.com",
        api_format: "anthropic",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "openai",
        name: "OpenAI",
        base_url: "https://api.openai.com/v1",
        api_format: "openai-chat",
        default_models: &["gpt-4o", "gpt-4o-mini"],
        category: "vendor",
    },
    ProviderPreset {
        id: "google",
        name: "Google Gemini",
        base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "google-vertex",
        name: "Google Vertex AI",
        base_url: "https://aiplatform.googleapis.com/v1",
        api_format: "openai-chat",
        default_models: &["gemini-3.8-flash", "gemini-3.7-flash", "gemini-3.6-flash", "gemini-3.5-flash", "gemini-3.5-flash-lite"],
        category: "vendor",
    },
    ProviderPreset {
        id: "deepseek",
        name: "DeepSeek",
        base_url: "https://api.deepseek.com/v1",
        api_format: "openai-chat",
        default_models: &["deepseek-chat", "deepseek-reasoner"],
        category: "vendor",
    },
    ProviderPreset {
        id: "xai",
        name: "xAI",
        base_url: "https://api.x.ai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "meta",
        name: "Meta Model API",
        base_url: "https://api.meta.ai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "moonshot",
        name: "Kimi",
        base_url: "https://api.moonshot.ai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "moonshot-cn",
        name: "Kimi (China)",
        base_url: "https://api.moonshot.cn/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "kimi-code",
        name: "Kimi Code",
        base_url: "https://api.kimi.ai/coding/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "kimi-code-cn",
        name: "Kimi Code (China)",
        base_url: "https://api.kimi.com/coding/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "zhipu",
        name: "Zhipu GLM",
        base_url: "https://open.bigmodel.cn/api/paas/v4",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "zai",
        name: "Z.ai",
        base_url: "https://api.z.ai/api/paas/v4",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "minimax",
        name: "MiniMax",
        base_url: "https://api.minimax.io/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "minimax-cn",
        name: "MiniMax (China)",
        base_url: "https://api.minimaxi.com/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "stepfun",
        name: "StepFun",
        base_url: "https://api.stepfun.ai/step_plan/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "stepfun-cn",
        name: "StepFun (China)",
        base_url: "https://api.stepfun.com/step_plan/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "xiaomi",
        name: "Xiaomi MiMo",
        base_url: "https://token-plan-cn.xiaomimimo.com/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "longcat",
        name: "LongCat",
        base_url: "https://api.longcat.chat/openai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "teleai",
        name: "TeleAI",
        base_url: "https://api-maas.teleai.com.cn/v1",
        api_format: "openai-chat",
        default_models: &["Xing4.0-29B-A4B", "TeleChat3-438B-A24B", "Xing4.1-Preview"],
        category: "vendor",
    },
    ProviderPreset {
        id: "baidu-qianfan",
        name: "Baidu Qianfan",
        base_url: "https://qianfan.baidubce.com/v2/tokenplan/personal",
        api_format: "openai-chat",
        default_models: &["qianfan-code-latest", "deepseek-v4.1-flash", "deepseek-v4-pro", "deepseek-v4-pro-0813", "deepseek-v4-flash"],
        category: "vendor",
    },
    ProviderPreset {
        id: "tencent-cloud",
        name: "Tencent Cloud",
        base_url: "https://tokenhub.tencentmaas.com/plan/v3",
        api_format: "openai-chat",
        default_models: &["tc-code-latest", "auto", "hy4", "hy4-flash", "hy3"],
        category: "vendor",
    },
    ProviderPreset {
        id: "huaweicloud",
        name: "Huawei Cloud MaaS",
        base_url: "https://api.modelarts-maas.com/plan/v2",
        api_format: "openai-chat",
        default_models: &["glm-5.3", "glm-5.1", "kimi-k2.6", "deepseek-v4.1-flash", "deepseek-v4-flash"],
        category: "vendor",
    },
    ProviderPreset {
        id: "volcengine",
        name: "Volcengine Ark",
        base_url: "https://ark.cn-beijing.volces.com/api/coding/v3",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "qwen",
        name: "Qwen",
        base_url: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "qwen-cn",
        name: "Qwen (China)",
        base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "qwen-token-plan",
        name: "Qwen Token Plan",
        base_url: "https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "bailian-token-plan",
        name: "Bailian Token Plan",
        base_url: "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "alibaba-token-plan",
        name: "Alibaba Cloud Token Plan",
        base_url: "https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "qwencloud-token-plan",
        name: "Qwen Cloud Token Plan",
        base_url: "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "qwencloud",
        name: "Qwen Cloud",
        base_url: "https://ap-southeast-1.maas.qwencloudapi.com/compatible-mode/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "mistral",
        name: "Mistral",
        base_url: "https://api.mistral.ai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "voyage",
        name: "Voyage AI",
        base_url: "https://api.voyageai.com/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "groq",
        name: "Groq",
        base_url: "https://api.groq.com/openai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "bedrock",
        name: "Amazon Bedrock",
        base_url: "https://bedrock-runtime.us-east-1.amazonaws.com/openai/v1",
        api_format: "openai-chat",
        default_models: &["global.anthropic.claude-opus-5-5", "global.anthropic.claude-sonnet-5-5", "global.anthropic.claude-sonnet-5", "global.anthropic.claude-opus-5", "global.anthropic.claude-fable-5-2"],
        category: "vendor",
    },
    ProviderPreset {
        id: "bedrock-mantle",
        name: "Amazon Bedrock (Mantle)",
        base_url: "https://bedrock-mantle.us-east-1.api.aws/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "azure",
        name: "Azure OpenAI",
        base_url: "https://<resource>.openai.azure.com/openai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "ollama-cloud",
        name: "Ollama Cloud",
        base_url: "https://ollama.com/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "nous",
        name: "Nous Portal",
        base_url: "https://inference-api.nousresearch.com/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "openrouter",
        name: "OpenRouter",
        base_url: "https://openrouter.ai/api/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "vercel",
        name: "Vercel AI Gateway",
        base_url: "https://ai-gateway.vercel.sh/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "gmicloud",
        name: "GMI Cloud",
        base_url: "https://api.gmi-serving.com/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "nebius",
        name: "Nebius Token Factory",
        base_url: "https://api.tokenfactory.nebius.com/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "synthetic",
        name: "Synthetic",
        base_url: "https://api.synthetic.new/openai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "aiand",
        name: "ai&",
        base_url: "https://api.aiand.com/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "opencode-go",
        name: "OpenCode Go",
        base_url: "https://opencode.ai/inference/go/openai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "clinepass",
        name: "ClinePass",
        base_url: "https://api.cline.bot/api/v1",
        api_format: "openai-chat",
        default_models: &["cline-pass/glm-5.3", "cline-pass/glm-5.3-flash", "cline-pass/kimi-k3", "cline-pass/deepseek-v4-pro", "cline-pass/deepseek-v4.1-flash"],
        category: "relay",
    },
    ProviderPreset {
        id: "opencode-zen",
        name: "OpenCode Zen",
        base_url: "https://opencode.ai/zen/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "kilo",
        name: "Kilo Gateway",
        base_url: "https://api.kilo.ai/api/openrouter",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "commandcode",
        name: "Command Code",
        base_url: "https://api.commandcode.ai/provider/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "together",
        name: "Together AI",
        base_url: "https://api.together.xyz/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "fireworks",
        name: "Fireworks",
        base_url: "https://api.fireworks.ai/inference/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "fireworks-nexus",
        name: "Fireworks Nexus",
        base_url: "https://api.fireworks.ai/inference/v1",
        api_format: "openai-chat",
        default_models: &["auto"],
        category: "relay",
    },
    ProviderPreset {
        id: "siliconflow",
        name: "SiliconFlow",
        base_url: "https://api.siliconflow.cn/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "nvidia",
        name: "NVIDIA NIM",
        base_url: "https://integrate.api.nvidia.com/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "modelscope",
        name: "ModelScope",
        base_url: "https://api-inference.modelscope.cn/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "aihubmix",
        name: "AiHubMix",
        base_url: "https://aihubmix.com/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "pipellm",
        name: "PipeLLM",
        base_url: "https://api.pipellm.ai/openai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "302ai",
        name: "302.AI",
        base_url: "https://api.302.ai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "cherryin",
        name: "CherryIN",
        base_url: "https://open.cherryin.ai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "yylx",
        name: "鱼鱼连线",
        base_url: "https://app.yylx.io/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "aigocode",
        name: "AIGoCode",
        base_url: "https://api.aigocode.dev/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "typesafe",
        name: "TypeSafe Jev",
        base_url: "https://api.typesafe.ai/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "vercel-jev",
        name: "Jev · Vercel AI Gateway",
        base_url: "https://ai-gateway.vercel.sh/typesafe",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "cloudflare-jev",
        name: "Cloudflare Workers AI · Jev, Clef",
        base_url: "https://api.cloudflare.com/client/v4",
        api_format: "openai-chat",
        default_models: &[],
        category: "relay",
    },
    ProviderPreset {
        id: "bailian-decision",
        name: "Bailian Decision Model",
        base_url: "https://<workspace>.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "qwen-decision",
        name: "Qwen Decision Model",
        base_url: "https://maas.qianwenaiapi.com/compatible-mode/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "volcengine-decision",
        name: "Volcengine Ark Decision",
        base_url: "https://ark.cn-beijing.volces.com/api/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "vendor",
    },
    ProviderPreset {
        id: "ollama",
        name: "Ollama",
        base_url: "http://localhost:11434/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "local",
    },
    ProviderPreset {
        id: "lmstudio",
        name: "LM Studio",
        base_url: "http://localhost:1234/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "local",
    },
    ProviderPreset {
        id: "omlx",
        name: "oMLX",
        base_url: "http://localhost:8000/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "local",
    },
    ProviderPreset {
        id: "gpustack",
        name: "GPUStack",
        base_url: "http://localhost/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "local",
    },
    ProviderPreset {
        id: "mlx-serve",
        name: "MLX-Serve",
        base_url: "http://localhost:11234/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "local",
    },
    ProviderPreset {
        id: "llamacpp",
        name: "llama.cpp",
        base_url: "http://localhost:9931/v1",
        api_format: "openai-chat",
        default_models: &[],
        category: "local",
    },
    ProviderPreset {
        id: "remote-magpie",
        name: "Remote magpie",
        base_url: "http://192.168.1.20:3425",
        api_format: "openai-chat",
        default_models: &[],
        category: "local",
    },
];

/// 全部内置预设。
pub fn all() -> &'static [ProviderPreset] {
    PRESETS
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn presets_full_magpie_set_and_ids_unique() {
        // magpie presets.go 全量 75 条顶层预设。
        assert_eq!(PRESETS.len(), 75, "预设应为 magpie 全量 75 条，实际 {}", PRESETS.len());
        let mut ids = HashSet::new();
        for p in PRESETS {
            assert!(ids.insert(p.id), "预设 id 重复：{}", p.id);
            assert!(!p.name.trim().is_empty(), "{} 名称为空", p.id);
            assert!(
                p.base_url.starts_with("http://") || p.base_url.starts_with("https://"),
                "{} baseUrl 非法：{}",
                p.id,
                p.base_url
            );
            assert!(
                matches!(p.api_format, "anthropic" | "openai-chat" | "openai-responses"),
                "{} apiFormat 非法：{}",
                p.id,
                p.api_format
            );
            assert!(matches!(p.category, "vendor" | "relay" | "local"), "{} category 非法", p.id);
        }
        let vendors = PRESETS.iter().filter(|p| p.category == "vendor").count();
        let relays = PRESETS.iter().filter(|p| p.category == "relay").count();
        let locals = PRESETS.iter().filter(|p| p.category == "local").count();
        assert!(vendors > 30 && relays > 15 && locals >= 7, "分类数量异常：vendor={vendors} relay={relays} local={locals}");
    }

    #[test]
    fn presets_cover_mainstream_and_china() {
        let ids: HashSet<&str> = PRESETS.iter().map(|p| p.id).collect();
        for expected in [
            "anthropic", "openai", "google", "deepseek", "xai", "mistral", "groq",
            "zhipu", "zai", "siliconflow", "openrouter", "openai", "ollama", "lmstudio",
            "qwen-cn", "moonshot-cn", "minimax-cn", "stepfun-cn", "xiaomi", "volcengine",
            "azure", "bedrock", "google-vertex", "remote-magpie", "clinepass", "302ai",
        ] {
            assert!(ids.contains(expected), "缺少预设：{expected}");
        }
    }

    #[test]
    fn presets_match_magpie_reference_id_set() {
        // 证据测试（P6 预设对比）：与 magpie `internal/provider/presets.go` 的顶层预设全集对齐。
        // 参考侧 = 68 条内联 `{ID: "…"}` 顶层条目 + 7 条以常量/多行声明的 ID
        // （google-vertex / azure / omlx / gpustack / mlx-serve / llamacpp / remote-magpie）= 75。
        const MAGPIE_TOP_LEVEL_IDS: [&str; 75] = [
            "anthropic", "openai", "google", "google-vertex", "deepseek", "xai", "meta",
            "moonshot", "moonshot-cn", "kimi-code", "kimi-code-cn", "zhipu", "zai", "minimax",
            "minimax-cn", "stepfun", "stepfun-cn", "xiaomi", "longcat", "teleai",
            "baidu-qianfan", "tencent-cloud", "huaweicloud", "volcengine", "qwen", "qwen-cn",
            "qwen-token-plan", "bailian-token-plan", "alibaba-token-plan", "qwencloud-token-plan",
            "qwencloud", "mistral", "voyage", "groq", "bedrock", "bedrock-mantle", "azure",
            "ollama-cloud", "nous", "openrouter", "vercel", "gmicloud", "nebius", "synthetic",
            "aiand", "opencode-go", "clinepass", "opencode-zen", "kilo", "commandcode", "together",
            "fireworks", "fireworks-nexus", "siliconflow", "nvidia", "modelscope", "aihubmix",
            "pipellm", "302ai", "cherryin", "yylx", "aigocode", "typesafe", "vercel-jev",
            "cloudflare-jev", "bailian-decision", "qwen-decision", "volcengine-decision",
            "ollama", "lmstudio", "omlx", "gpustack", "mlx-serve", "llamacpp", "remote-magpie",
        ];
        let actual: HashSet<&str> = PRESETS.iter().map(|p| p.id).collect();
        let expected: HashSet<&str> = MAGPIE_TOP_LEVEL_IDS.into_iter().collect();
        let missing: Vec<&str> = expected.difference(&actual).copied().collect();
        let extra: Vec<&str> = actual.difference(&expected).copied().collect();
        assert!(missing.is_empty(), "缺少 magpie 参考预设：{missing:?}");
        assert!(extra.is_empty(), "多出参考中不存在的预设：{extra:?}");
        assert_eq!(PRESETS.len(), 75);
        assert_eq!(actual.len(), 75);
    }

    #[test]
    fn presets_include_anthropic_and_local_entries() {
        let anthropic = PRESETS.iter().find(|p| p.id == "anthropic").expect("anthropic preset");
        assert_eq!(anthropic.api_format, "anthropic");
        assert_eq!(anthropic.base_url, "https://api.anthropic.com");
        let ollama = PRESETS.iter().find(|p| p.id == "ollama").expect("ollama preset");
        assert_eq!(ollama.category, "local");
        assert_eq!(ollama.api_format, "openai-chat");
    }
}
