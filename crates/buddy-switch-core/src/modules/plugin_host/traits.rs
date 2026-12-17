//! 七类 kind 扩展点 trait（spec §2.2 扩展点矩阵 / §2.6 内置清单）。
//!
//! S0 只冻结接口形状与能力边界；具体适配器实现由 S1–S4 各工作流落地。所有 trait
//! 都要求 `Send + Sync + 'static`，便于宿主以 `Arc<dyn ...>` 持有并随快照原子热更新。
//!
//! 能力边界（不可越界）：
//! - 插件不直接接触账号库 / 凭据 / HTTP 客户端，一律经 [`super::broker::CapabilityBroker`]
//!   暴露的受控 API；
//! - 平台插件只贡献「平台声明 + 经宿主执行的签到 / 额度 / 切号适配指令」，账号库、
//!   凭据、切号事务仍归内核；
//! - 中间件钩子只拿受控上下文，返回继续 / 拒绝；不缓冲整段流式事件。

/// 协议适配：Chat / Messages / Responses ↔ 上游协议。
pub trait ProtocolPlugin: Send + Sync + 'static {
    /// 插件稳定 id（与清单 `id` 一致）。
    fn id(&self) -> &str;
    /// 支持的协议对（`chat` / `messages` / `responses`）。
    fn protocols(&self) -> &[&str];
}

/// 路由：策略排序与确定性规则。
pub trait RoutingPlugin: Send + Sync + 'static {
    /// 插件稳定 id。
    fn id(&self) -> &str;
    /// 对候选账号排序，返回排序后的候选 id（确定性；同序按 id 字典序）。
    fn rank(&self, candidates: &[&str]) -> Vec<String>;
}

/// 中间件：请求改写、流式事件、响应收尾。
pub trait MiddlewarePlugin: Send + Sync + 'static {
    /// 插件稳定 id。
    fn id(&self) -> &str;
    /// 声明的钩子（必须属于中间件钩子集合 `on_request / on_event / on_response`）。
    fn hooks(&self) -> &[&str];
}

/// 客户端接入：探测 / 计划 / 写入 / 校验 / 还原 / 漂移。
pub trait WiringPlugin: Send + Sync + 'static {
    /// 插件稳定 id。
    fn id(&self) -> &str;
    /// 接入目标标识（如 `claude-code` / `codex` / `opencode` / `dsh`）。
    fn targets(&self) -> &[&str];
}

/// 入口：客户端 → 网关的协议面（通常由 protocol 插件组合）。
pub trait EntryPlugin: Send + Sync + 'static {
    /// 插件稳定 id。
    fn id(&self) -> &str;
    /// 入口路径标识。
    fn paths(&self) -> &[&str];
}

/// 平台适配：账号库 + 签到 + 额度 + 切号指令（账号库 / 凭据 / 事务仍归内核）。
pub trait PlatformPlugin: Send + Sync + 'static {
    /// 插件稳定 id。
    fn id(&self) -> &str;
    /// 作用域标识（与冻结作用域 id 对齐，如 `wb-cn`）。
    fn scope(&self) -> &str;
}

/// 出口：账号源 → 网关（第三方余额 / 独立协议）。
pub trait ExportPlugin: Send + Sync + 'static {
    /// 插件稳定 id。
    fn id(&self) -> &str;
    /// 来源标识（第三方积分提供方，如 `doubao-cn`）。
    fn source(&self) -> &str;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockProtocol {
        id: &'static str,
        protocols: &'static [&'static str],
    }
    impl ProtocolPlugin for MockProtocol {
        fn id(&self) -> &str {
            self.id
        }
        fn protocols(&self) -> &[&str] {
            self.protocols
        }
    }

    struct MockRouting {
        id: &'static str,
    }
    impl RoutingPlugin for MockRouting {
        fn id(&self) -> &str {
            self.id
        }
        fn rank(&self, candidates: &[&str]) -> Vec<String> {
            let mut sorted: Vec<String> = candidates.iter().map(|s| s.to_string()).collect();
            sorted.sort();
            sorted
        }
    }

    struct MockMiddleware {
        id: &'static str,
        hooks: &'static [&'static str],
    }
    impl MiddlewarePlugin for MockMiddleware {
        fn id(&self) -> &str {
            self.id
        }
        fn hooks(&self) -> &[&str] {
            self.hooks
        }
    }

    struct MockWiring {
        id: &'static str,
        targets: &'static [&'static str],
    }
    impl WiringPlugin for MockWiring {
        fn id(&self) -> &str {
            self.id
        }
        fn targets(&self) -> &[&str] {
            self.targets
        }
    }

    struct MockEntry {
        id: &'static str,
        paths: &'static [&'static str],
    }
    impl EntryPlugin for MockEntry {
        fn id(&self) -> &str {
            self.id
        }
        fn paths(&self) -> &[&str] {
            self.paths
        }
    }

    struct MockPlatform {
        id: &'static str,
        scope: &'static str,
    }
    impl PlatformPlugin for MockPlatform {
        fn id(&self) -> &str {
            self.id
        }
        fn scope(&self) -> &str {
            self.scope
        }
    }

    struct MockExport {
        id: &'static str,
        source: &'static str,
    }
    impl ExportPlugin for MockExport {
        fn id(&self) -> &str {
            self.id
        }
        fn source(&self) -> &str {
            self.source
        }
    }

    #[test]
    fn seven_kind_mocks_implement_traits() {
        let protocol = MockProtocol {
            id: "proto-openai-chat",
            protocols: &["chat"],
        };
        assert_eq!(ProtocolPlugin::id(&protocol), "proto-openai-chat");
        assert_eq!(ProtocolPlugin::protocols(&protocol), &["chat"]);

        let routing = MockRouting { id: "strategy-current" };
        assert_eq!(RoutingPlugin::id(&routing), "strategy-current");
        assert_eq!(
            RoutingPlugin::rank(&routing, &["b", "a"]),
            vec!["a".to_string(), "b".to_string()]
        );

        let middleware = MockMiddleware {
            id: "mw-model-map",
            hooks: &["on_request"],
        };
        assert_eq!(MiddlewarePlugin::id(&middleware), "mw-model-map");
        assert_eq!(MiddlewarePlugin::hooks(&middleware), &["on_request"]);

        let wiring = MockWiring {
            id: "wiring-claude-code",
            targets: &["claude-code"],
        };
        assert_eq!(WiringPlugin::id(&wiring), "wiring-claude-code");
        assert_eq!(WiringPlugin::targets(&wiring), &["claude-code"]);

        let entry = MockEntry {
            id: "entry-unified",
            paths: &["unified"],
        };
        assert_eq!(EntryPlugin::id(&entry), "entry-unified");
        assert_eq!(EntryPlugin::paths(&entry), &["unified"]);

        let platform = MockPlatform {
            id: "wb-cn",
            scope: "wb-cn",
        };
        assert_eq!(PlatformPlugin::id(&platform), "wb-cn");
        assert_eq!(PlatformPlugin::scope(&platform), "wb-cn");

        let export = MockExport {
            id: "doubao-cn",
            source: "doubao",
        };
        assert_eq!(ExportPlugin::id(&export), "doubao-cn");
        assert_eq!(ExportPlugin::source(&export), "doubao");
    }
}
