// Shared interpreter runtime state: call context, local environments, flow
// sentinels, binding caches, and the runtime interface consumed by the IR
// interpreter.

use crate::value::{HostClosure, Val};
use lt_ir::IrProgram;
use std::collections::{BTreeSet, HashMap};

/// Marker used in interpreter errors for constructs outside the verifier
/// fragment; callers translate it to `unknown: unsupported-construct`.
pub const UNSUPPORTED_CONSTRUCT: &str = "unsupported-construct";

/// Internal sentinel propagated through `EvalResult` for non-local control
/// flow (`return`, `break`, `continue`) escaping an expression. The actual
/// control payload lives in `CallCtx::flow` until a function/lambda/loop
/// boundary consumes it.
pub const FLOW_SENTINEL: &str = "\u{0}lt-verify-flow";

#[derive(Debug, Clone)]
pub enum Flow {
    Return(Val),
    /// `?` unwraps Option/Result and propagates `None`/`Err` from the current
    /// function. Kept distinct from `Return` so contract evaluation can map
    /// only `?` propagation to a failing clause and reject explicit control
    /// flow as unsupported.
    Propagate(Val),
    Break,
    Continue,
}

pub fn flow_error<T>() -> EvalResult<T> {
    Err(FLOW_SENTINEL.to_string())
}

pub fn is_flow_error(e: &str) -> bool {
    e == FLOW_SENTINEL
}

#[derive(Debug, Clone)]
pub struct Binding {
    pub v: Val,
    pub mutable: bool,
}

#[derive(Debug, Clone)]
pub struct Env {
    pub scopes: Vec<HashMap<String, Binding>>,
}

impl Env {
    pub fn new() -> Self {
        Env {
            scopes: vec![HashMap::new()],
        }
    }
    pub fn from_parent(parent: &Env) -> Self {
        Env {
            scopes: parent.scopes.clone(),
        }
    }
    pub fn push(&mut self) {
        self.scopes.push(HashMap::new());
    }
    pub fn pop(&mut self) {
        self.scopes.pop();
    }
    pub fn declare(&mut self, name: &str, v: Val, mutable: bool) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), Binding { v, mutable });
        }
    }
    pub fn has(&self, name: &str) -> bool {
        self.scopes.iter().rev().any(|s| s.contains_key(name))
    }
    pub fn get(&self, name: &str) -> Option<Val> {
        for s in self.scopes.iter().rev() {
            if let Some(b) = s.get(name) {
                return Some(b.v.clone());
            }
        }
        None
    }
    pub fn assign(&mut self, name: &str, v: Val) -> Result<(), String> {
        for s in self.scopes.iter_mut().rev() {
            if let Some(b) = s.get_mut(name) {
                if !b.mutable {
                    return Err(format!("cannot assign to immutable local '{}'", name));
                }
                b.v = v;
                return Ok(());
            }
        }
        Err(format!("unknown local '{}'", name))
    }
}

impl Default for Env {
    fn default() -> Self {
        Env::new()
    }
}

/// Error type for interpreter evaluation (kept as strings to preserve the
/// existing verifier error semantics exactly; structured classification is
/// produced at the public invocation API boundary).
pub type EvalError = String;
pub type EvalResult<T> = Result<T, EvalError>;

pub fn eval_err(msg: impl Into<String>) -> EvalError {
    msg.into()
}

/// Kind of implementation-bearing native declaration reached by the
/// interpreter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeKind {
    Procedure,
    Binding,
}

impl NativeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NativeKind::Procedure => "procedure",
            NativeKind::Binding => "binding",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeErrorInfo {
    pub module: usize,
    pub item: String,
    pub kind: NativeKind,
}

/// One active call frame, retained for structured error call stacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallFrame {
    pub module: usize,
    pub item: String,
}

/// Structured failure returned by the public invocation API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallErrorKind {
    Native {
        module: String,
        module_id: usize,
        item: String,
        kind: NativeKind,
    },
    Unsupported {
        construct: String,
    },
    Fuel,
    Recursion,
    Runtime,
}

#[derive(Debug, Clone)]
pub struct CallError {
    pub kind: CallErrorKind,
    pub message: String,
    pub frames: Vec<CallFrame>,
}

impl CallError {
    pub fn is_native(&self) -> bool {
        matches!(self.kind, CallErrorKind::Native { .. })
    }
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CallError {}

pub struct CallCtx {
    pub fuel: i64,
    pub depth: i64,
    pub stack: Vec<String>,
    pub flow: Option<Flow>,
    /// Active call frames (module id + item name) for structured errors.
    pub frames: Vec<CallFrame>,
    /// Deepest captured frame chain when an error escaped a call.
    pub error_frames: Option<Vec<CallFrame>>,
    /// Set when the escaped error came from an implementation-bearing native
    /// declaration, so the public API can report a structured Native error
    /// without changing the verifier-facing string error message.
    pub native_error: Option<NativeErrorInfo>,
}

pub fn new_ctx(fuel: i64) -> CallCtx {
    CallCtx {
        fuel,
        depth: 0,
        stack: Vec::new(),
        flow: None,
        frames: Vec::new(),
        error_frames: None,
        native_error: None,
    }
}

impl CallCtx {
    /// Clear per-invocation structured-error bookkeeping.
    pub fn reset_error_state(&mut self) {
        self.error_frames = None;
        self.native_error = None;
        self.flow = None;
    }

    pub fn capture_frames(&mut self, frames: &[CallFrame]) {
        if self.error_frames.is_none() {
            self.error_frames = Some(frames.to_vec());
        }
    }
}

impl Default for CallCtx {
    fn default() -> Self {
        new_ctx(200000)
    }
}

/// Runtime state shared with the IR interpreter. `lt-verify`'s AST runtime
/// implements this over its existing fields; `lt-interp`'s standalone
/// [`Runtime`] implements it for future CLI/embedding callers.
pub trait InterpRuntime {
    fn collecting(&self) -> bool;
    fn record_called(&mut self, name: String);
    fn binding_cache_get(&self, key: &str) -> Option<Val>;
    fn binding_cache_insert(&mut self, key: String, value: Val);
    fn binding_stack_contains(&self, key: &str) -> bool;
    fn binding_stack_push(&mut self, key: String);
    fn binding_stack_pop(&mut self);
    fn call_host_closure(
        &mut self,
        f: &dyn HostClosure,
        args: Vec<Val>,
        ctx: &mut CallCtx,
    ) -> EvalResult<Val>;
}

/// Standalone interpreter runtime for callers that execute a lowered
/// `IrProgram` without the verifier AST.
pub struct Runtime<'a> {
    pub ir: Option<&'a IrProgram>,
    pub collecting: bool,
    pub called: BTreeSet<String>,
    pub spec_mode: bool,
    pub(crate) binding_cache: HashMap<String, Val>,
    pub(crate) binding_stack: Vec<String>,
}

impl<'a> Runtime<'a> {
    pub fn new(ir: &'a IrProgram) -> Self {
        Runtime::with_ir(Some(ir))
    }

    pub fn with_ir(ir: Option<&'a IrProgram>) -> Self {
        Runtime {
            ir,
            collecting: false,
            called: BTreeSet::new(),
            spec_mode: false,
            binding_cache: HashMap::new(),
            binding_stack: Vec::new(),
        }
    }

    /// Invoke a compiled function by module id and function name.
    pub fn call_fn(
        &mut self,
        module: usize,
        name: &str,
        args: Vec<Val>,
        ctx: &mut CallCtx,
    ) -> EvalResult<Val> {
        let ir = self
            .ir
            .ok_or_else(|| "IR program unavailable".to_string())?;
        crate::ir_interp::call_ir_fn(self, ir, module, name, args, ctx)
    }

    /// Evaluate a package binding by module id and binding name.
    pub fn eval_binding(
        &mut self,
        module: usize,
        name: &str,
        ctx: &mut CallCtx,
    ) -> EvalResult<Val> {
        let ir = self
            .ir
            .ok_or_else(|| "IR program unavailable".to_string())?;
        crate::ir_interp::eval_ir_binding(self, ir, module, name, ctx)
    }
}

impl InterpRuntime for Runtime<'_> {
    fn collecting(&self) -> bool {
        self.collecting
    }
    fn record_called(&mut self, name: String) {
        self.called.insert(name);
    }
    fn binding_cache_get(&self, key: &str) -> Option<Val> {
        self.binding_cache.get(key).cloned()
    }
    fn binding_cache_insert(&mut self, key: String, value: Val) {
        self.binding_cache.insert(key, value);
    }
    fn binding_stack_contains(&self, key: &str) -> bool {
        self.binding_stack.iter().any(|k| k == key)
    }
    fn binding_stack_push(&mut self, key: String) {
        self.binding_stack.push(key);
    }
    fn binding_stack_pop(&mut self) {
        self.binding_stack.pop();
    }
    fn call_host_closure(
        &mut self,
        _f: &dyn HostClosure,
        _args: Vec<Val>,
        _ctx: &mut CallCtx,
    ) -> EvalResult<Val> {
        Err("host closures are not supported by this runtime".to_string())
    }
}
