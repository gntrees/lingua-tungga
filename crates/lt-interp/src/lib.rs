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

pub mod codec;
pub mod host;
pub mod int;
pub mod ir_interp;
pub mod json;
pub mod runtime;
pub mod value;

pub use codec::{
    canonicalize_json, canonicalize_json_at, decode_json, decode_json_at, encode_val,
    ensure_val_representable, type_contains_handle, CodecError,
};
pub use int::*;
pub use ir_interp::{
    call_ir_fn, call_ir_fn_index, call_ir_fn_val, eval_ir_binding, eval_ir_stmts, invoke_binding,
    invoke_fn, invoke_fn_index, model_fn_name, named_tag, IR_MODEL_PREFIX,
};
pub use json::{parse_json, quote, Json};
pub use runtime::{
    eval_err, flow_error, is_flow_error, new_ctx, Binding, CallCtx, CallError, CallErrorKind,
    CallFrame, Env, EvalError, EvalResult, Flow, InterpRuntime, NativeErrorInfo, NativeKind,
    Runtime, FLOW_SENTINEL, UNSUPPORTED_CONSTRUCT,
};
pub use value::*;
