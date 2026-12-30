//! Magpie `pluginrt` 插件运行时内核契约。

pub mod boundary;
pub mod config;
pub mod runtime;
pub mod schema;

pub use boundary::{
    check_boundary, missing_in_aggregator, ImportEdge, Violation,
};
pub use config::{by_default, compose, merge, Composed, File, Row, Source};
pub use runtime::{
    ApplyFn, compatible, Ctx, Manifest, Part, Runtime, State, Status, CORE, HOST_API,
};
pub use schema::{Property, Schema, ValueKind};
