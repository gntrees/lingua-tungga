#![allow(
    clippy::get_first,
    clippy::inherent_to_string,
    clippy::should_implement_trait,
    clippy::manual_clamp,
    clippy::collapsible_if,
    clippy::if_same_then_else,
    clippy::type_complexity,
    clippy::while_let_loop
)]

// lt-verify: pure-Rust port of the LT verification spike (Tiers 1-4).
// Std-only, no external crates; Tier 3/4 can optionally call an external z3.

pub mod ast;
pub mod cli;
pub mod emit;
pub mod external;
pub mod frontend;
pub mod harness;
pub mod hash;
pub use lt_interp::{int, json};
pub mod ir_interp;
pub mod model;
pub mod obligation;
pub mod property;
pub mod runtime;
pub mod solver;
pub mod support;
pub mod verify;

pub use frontend::{parse_program, parse_program_lenient};
