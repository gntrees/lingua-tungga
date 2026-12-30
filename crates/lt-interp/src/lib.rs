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

//! Shared pure-Rust interpreter core over the compiler IR (`lt-ir`).
//!
//! `lt-interp` owns the shared value representation, fixed-width integer
//! semantics, runtime/call context, and the IR interpreter. It is std-only and
//! depends only on `lt-hir` and `lt-ir`; the verifier AST/spec evaluator,
//! solver, harnesses, and CLI stay in their owning crates.

pub mod int;
pub mod ir_interp;
pub mod json;
pub mod runtime;
pub mod value;

pub use int::*;
pub use ir_interp::{
    call_ir_fn, call_ir_fn_val, eval_ir_binding, eval_ir_stmts, model_fn_name, named_tag,
    IR_MODEL_PREFIX,
};
pub use json::{quote, Json};
pub use runtime::{
    eval_err, flow_error, is_flow_error, new_ctx, Binding, CallCtx, Env, EvalError, EvalResult,
    Flow, InterpRuntime, Runtime, FLOW_SENTINEL, UNSUPPORTED_CONSTRUCT,
};
pub use value::*;
