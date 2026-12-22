//! parse_trae_variant_tests（A4-07b 从 api.rs 抽出；经 mod.rs 的 `#[cfg(test)] mod parse_trae_variant_tests;` 挂载）。

use super::parse_trae_variant;
    use buddy_switch_core::modules::trae::variant::TraeVariant;

    #[test]
    fn parses_known_canonical_values() {
        assert_eq!(parse_trae_variant(Some("trae_work")), TraeVariant::TraeWork);
        assert_eq!(parse_trae_variant(Some("trae_cn")), TraeVariant::Trae);
    }

    /// ★ 前端只传区域（`cn` / `global`）：必须落到**本区域的合并版**。
    ///
    /// 反例（2026-10-20 用户报障）：`global` → 国际版 TraeWork ⇒ 授权页
    /// `auth_from=solo` ⇒ 「TraeWork is currently not available in your region」。
    #[test]
    fn region_ids_resolve_to_the_regions_merged_client() {
        assert_eq!(parse_trae_variant(Some("cn")), TraeVariant::TraeMerged);
        assert_eq!(
            parse_trae_variant(Some("global")),
            TraeVariant::GlobalTraeMerged
        );
    }

    #[test]
    fn parses_case_and_whitespace_insensitively() {
        // `TraeVariant::parse` 内部会 `trim + to_ascii_lowercase`。
        assert_eq!(parse_trae_variant(Some("TRAE_WORK")), TraeVariant::TraeWork);
        assert_eq!(parse_trae_variant(Some(" Trae CN ")), TraeVariant::Trae);
    }

    #[test]
    fn unknown_or_empty_falls_back_to_default() {
        // 未知值 / 空串 / 纯空白 / 缺省，都应回落到 `TraeVariant::default()`。
        // 断言「不 panic」本身就是这组输入的主要价值：钉死「未知值不报错」，
        // 防止未来有人把它改成 `parse(...).unwrap()`。
        let default = TraeVariant::default();
        assert_eq!(parse_trae_variant(Some("trae_bogus")), default);
        assert_eq!(parse_trae_variant(Some("")), default);
        assert_eq!(parse_trae_variant(Some("   ")), default);
        assert_eq!(parse_trae_variant(None), default);
    }
