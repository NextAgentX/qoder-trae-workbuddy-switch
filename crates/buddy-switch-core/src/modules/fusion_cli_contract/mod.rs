//! `fusion_cli_contract` (COMP-27 / MG-22-01 基础契约内核)
//!
//! Faithful Rust port of the upstream Magpie CLI dispatch/help contract
//! extracted from the fixed upstream Go source (see `scripts/` and
//! `data/cli_contract_golden.json`). This module is a pure contract kernel:
//! it parses command lines, answers `--help`/`-h`/`help` and validates
//! flags against the upstream-derived golden tree. It does **not** replace
//! the host `src-tauri` CLI entry binary or perform any real gateway action.

pub mod contract;
pub mod help;
pub mod parser;
pub mod gateway_key;
pub mod sandbox;

pub use contract::{Contract, Golden, TopNode, GkSub, JsonContract, JsonField};
pub use help::{help_asked, stray_flag, render_help, passes_words, is_flag};
pub use parser::{parse_command, ParsedInvocation, CliParseError, ParsedFlag};
pub use sandbox::{
    dir_tree_sha256, verify_help_zero_side_effects, HelpAuditReport, SideEffectHooks,
    run_cli_in_sandbox,
};
