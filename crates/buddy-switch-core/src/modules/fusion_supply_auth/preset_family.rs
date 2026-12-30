//! COMP-08 预设家族（厂商 / 套餐 / 地区）注册表与分组展开语义。
//!
//! 上游依据：`src/config/presetFamilies.ts`（固定 SHA `c4c6674d`）。
//!
//! 上游 `family` / `planKey` / `regionKey` 是**展示分组标签**：同一家厂商的国内站、
//! 海外站、不同套餐在添加供应商第一步合成一行，第二步再选版本；它本身**不做模型列表的
//! 笛卡尔展开**。dsh / mcode / omp / stepcode / kimi 等数组是从 `piProviderPresets`
//! 加上各自 `*OnlyPiPresets` 子集、按兼容模型过滤重映射派生而来——这些派生结果已经
//! 物化进 [`crate::modules::fusion_supply_auth::presets`] 的 2235 条 golden 记录里，
//! 运行期不需要再展开。本模块只移植上游的标签注册表、校验规则与分组聚合。

use std::collections::BTreeMap;

use serde_json::Value;

/// 上游 `PRESET_FAMILIES`：family id → 展示名（对齐 `presetFamilies.ts`）。
pub const PRESET_FAMILIES: &[(&str, &str)] = &[
    ("astron", "Astron"),
    ("aws-bedrock", "AWS Bedrock"),
    ("baidu-qianfan", "Baidu Qianfan"),
    ("compshare", "Compshare"),
    ("kimi", "Kimi"),
    ("minimax", "MiniMax"),
    ("opencode", "OpenCode"),
    ("qianwen", "千问AI平台"),
    ("qwencloud", "QwenCloud"),
    ("siliconflow", "SiliconFlow"),
    ("soruxgpt", "SoruxGPT"),
    ("stepfun", "StepFun"),
    ("streamlake", "StreamLake"),
    ("sudocode", "SudoCode"),
    ("tencent", "Tencent Cloud"),
    ("vercel", "Vercel AI Gateway"),
    ("volcengine", "Volcengine"),
    ("xiaomi-mimo", "Xiaomi MiMo"),
    ("zhipu", "Zhipu GLM"),
];

/// 上游 `PRESET_PLAN_KEYS`：套餐维度合法取值。
pub const PRESET_PLAN_KEYS: &[&str] = &[
    "payg",
    "coding",
    "codingPlan",
    "agentPlan",
    "tokenPlan",
    "tokenPass",
    "enterpriseLite",
    "enterprisePro",
    "stepPlan",
    "aksk",
    "apiKey",
];

/// 上游 `PRESET_REGION_KEYS`：地区维度合法取值。
pub const PRESET_REGION_KEYS: &[&str] = &["cn", "intl"];

/// 校验 family id 是否在注册表内。
pub fn is_known_family(family: &str) -> bool {
    PRESET_FAMILIES.iter().any(|(id, _)| *id == family)
}

/// 校验套餐键是否合法。
pub fn is_known_plan(plan: &str) -> bool {
    PRESET_PLAN_KEYS.contains(&plan)
}

/// 校验地区键是否合法。
pub fn is_known_region(region: &str) -> bool {
    PRESET_REGION_KEYS.contains(&region)
}

/// 取 family 的展示名。
pub fn family_display_name(family: &str) -> Option<&str> {
    PRESET_FAMILIES.iter().find(|(id, _)| *id == family).map(|(_, name)| *name)
}

/// 一条家族模板描述（上游 `PresetFamilyFields` 的归一化视图）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetFamilyTemplate {
    pub family: Option<String>,
    pub plan_key: Option<String>,
    pub region_key: Option<String>,
    pub name: String,
}

impl PresetFamilyTemplate {
    /// 从上游预设对象提取家族标签。
    pub fn from_preset(preset: &Value) -> Option<Self> {
        let name = preset.get("name").and_then(Value::as_str)?;
        Some(Self {
            family: preset.get("family").and_then(Value::as_str).map(str::to_string),
            plan_key: preset.get("planKey").and_then(Value::as_str).map(str::to_string),
            region_key: preset.get("regionKey").and_then(Value::as_str).map(str::to_string),
            name: name.to_string(),
        })
    }

    /// 校验标签合法性：family / planKey / regionKey 若出现则必须在注册表内。
    pub fn validate(&self) -> Result<(), String> {
        if let Some(family) = &self.family {
            if !is_known_family(family) {
                return Err(format!("未知 family `{family}`"));
            }
        }
        if let Some(plan) = &self.plan_key {
            if !is_known_plan(plan) {
                return Err(format!("未知 planKey `{plan}`"));
            }
        }
        if let Some(region) = &self.region_key {
            if !is_known_region(region) {
                return Err(format!("未知 regionKey `{region}`"));
            }
        }
        Ok(())
    }
}

/// 家族展开结果：上游语义下每个家族成员就是一条带标签的预设；这里返回校验通过的
/// 模板描述列表（不做模型笛卡尔展开，原因见模块头注释）。
pub fn expand_preset_family(template: &PresetFamilyTemplate) -> Vec<Value> {
    if template.validate().is_err() {
        return Vec::new();
    }
    vec![serde_json::json!({
        "family": template.family,
        "planKey": template.plan_key,
        "regionKey": template.region_key,
        "name": template.name,
    })]
}

/// 按 `family` 字段把预设分组（无 family 的预设归入 `_uncategorized`）。
pub fn group_by_family(presets: &[Value]) -> BTreeMap<String, Vec<&Value>> {
    let mut groups: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    for preset in presets {
        let family = preset
            .get("family")
            .and_then(Value::as_str)
            .unwrap_or("_uncategorized")
            .to_string();
        groups.entry(family).or_default().push(preset);
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fusion_supply_auth::presets;

    #[test]
    fn 注册表键集合完整() {
        assert!(is_known_family("zhipu"));
        assert!(is_known_plan("tokenPlan"));
        assert!(is_known_region("intl"));
        assert!(!is_known_family("no-such-family"));
        assert!(!is_known_plan("free"));
        assert!(!is_known_region("eu"));
        assert_eq!(family_display_name("vercel"), Some("Vercel AI Gateway"));
    }

    #[test]
    fn 模板校验拒绝未知标签() {
        let ok = PresetFamilyTemplate {
            family: Some("kimi".to_string()),
            plan_key: Some("coding".to_string()),
            region_key: Some("cn".to_string()),
            name: "Kimi".to_string(),
        };
        assert!(ok.validate().is_ok());

        let bad_plan = PresetFamilyTemplate {
            family: Some("kimi".to_string()),
            plan_key: Some("bogus".to_string()),
            region_key: None,
            name: "Kimi".to_string(),
        };
        assert!(bad_plan.validate().is_err());
    }

    #[test]
    fn golden_中所有家族标签均合法() {
        let m = presets::all_presets_manifest();
        let mut invalid = Vec::new();
        for app in &m.apps {
            for preset in &app.presets {
                if let Some(template) = PresetFamilyTemplate::from_preset(preset) {
                    if let Err(e) = template.validate() {
                        invalid.push(format!("{}: {e}", template.name));
                    }
                }
            }
        }
        assert!(invalid.is_empty(), "非法家族标签：{invalid:?}");
    }

    #[test]
    fn 分组聚合把预设按家族归集() {
        let m = presets::all_presets_manifest();
        let all: Vec<Value> = m.apps.iter().flat_map(|a| a.presets.clone()).collect();
        let groups = group_by_family(&all);
        // 至少存在一个带 family 的分组与一个未分组分组。
        assert!(groups.contains_key("_uncategorized"));
        let categorized: usize = groups
            .iter()
            .filter(|(k, _)| k.as_str() != "_uncategorized")
            .map(|(_, v)| v.len())
            .sum();
        assert!(categorized > 0, "golden 中应存在带 family 的预设");
    }
}
