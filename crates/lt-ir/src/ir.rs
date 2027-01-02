//! Target-neutral typed IR.
//!
//! Produced from a type-checked [`lt_hir::Program`]. Every expression carries
//! its final type; resolution decisions (which struct, which function, which
//! enum variant) are already made, so an emitter only has to render.

use lt_hir::{
    fixed_int_for, parse_endian_helper, BoundaryMode, DecimalLit, DecimalWidth, FixedInt, ModuleId,
    TextType, Ty, TypeName,
};

#[derive(Debug, Clone)]
pub struct IrProgram {
    pub modules: Vec<IrModule>,
    /// Module id -> output-relative path without extension (e.g. `models/user`).
    pub names: Vec<String>,
}

/// Which callable item a generated host runner targets. Indices refer to the
/// owning module's declaration vectors so receiver overloads stay distinct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerTarget {
    Function(usize),
    Binding(usize),
}

/// One package.
#[derive(Debug, Clone)]
pub struct IrModule {
    pub id: ModuleId,
    /// Package name; also the output module name.
    pub name: String,
    /// False for packages that came from an external dependency.
    pub is_root: bool,
    /// True for compiler-shipped packages in the built-in `std` dependency.
    pub is_stdlib: bool,
    /// True for the compiler core prelude module.
    pub is_prelude: bool,
    /// True for `name :: native { ... }` packages.
    pub is_native: bool,
    /// First plugin-provided file (relative to the target output root) when
    /// emitting native wrappers; `None` while emitting the read-only skeleton.
    pub native_impl_entry: Option<String>,
    pub structs: Vec<IrStruct>,
    pub enums: Vec<IrEnum>,
    pub handles: Vec<IrHandle>,
    pub functions: Vec<IrFn>,
    pub bindings: Vec<IrBinding>,
    pub tests: Vec<IrTest>,
    /// Ghost refinements kept for the generated runtime `check_<type>`
    /// constructors. The refined name itself is erased in signatures and code.
    pub refines: Vec<IrRefine>,
    /// Lambda capture snapshot names generated for this module. Emitters use
    /// this set instead of guessing from identifier spelling.
    pub capture_snapshots: Vec<String>,
}

/// A ghost `Name :: refine Base where predicate` declaration.
#[derive(Debug, Clone)]
pub struct IrRefine {
    pub name: String,
    pub is_export: bool,
    pub is_api: bool,
    pub base: Ty,
    pub predicate: IrPredicate,
}

/// A predicate retained from a ghost `refine`/`invariant` clause so an emitter
/// can generate the runtime validation constructor.
///
/// The node types carry the fixed-width/text result types inferred by the
/// checker where an emitter needs them (for example TypeScript `bigint` versus
/// `number` literals). The supported subset is deliberately small: boolean
/// literals, integer/string literals, variables, field/variant projections,
/// `!`, `-`, comparisons, `&&`, `||`, and `+`/`-`/`*`. A predicate outside that
/// subset is represented by [`IrPredicate::Unsupported`]; emitters must emit a
/// safe constructor that refuses construction (`None`) and documents why in a
/// comment instead of silently accepting values.
#[derive(Debug, Clone)]
pub enum IrPredicate {
    Bool(bool),
    Int {
        raw: String,
        ty: Ty,
    },
    Str {
        value: String,
        ty: Ty,
    },
    Var {
        name: String,
        ty: Ty,
    },
    Field {
        base: Box<IrPredicate>,
        name: String,
        ty: Ty,
    },
    Variant {
        module: ModuleId,
        enum_name: String,
        variant: String,
        ty: Ty,
    },
    Unary {
        op: UnOp,
        value: Box<IrPredicate>,
        ty: Ty,
    },
    Binary {
        op: BinOp,
        lhs: Box<IrPredicate>,
        rhs: Box<IrPredicate>,
        ty: Ty,
    },
    Unsupported {
        reason: String,
    },
}

impl IrPredicate {
    /// Static type of a supported predicate node, when known.
    pub fn ty(&self) -> Option<&Ty> {
        match self {
            IrPredicate::Int { ty, .. }
            | IrPredicate::Str { ty, .. }
            | IrPredicate::Var { ty, .. }
            | IrPredicate::Field { ty, .. }
            | IrPredicate::Variant { ty, .. }
            | IrPredicate::Unary { ty, .. }
            | IrPredicate::Binary { ty, .. } => Some(ty),
            IrPredicate::Bool(_) => None,
            IrPredicate::Unsupported { .. } => None,
        }
    }
}

/// Convert a `PascalCase` type name to the `snake_case` stem used by the
/// generated runtime constructor (`Month` -> `check_month`, `HTTPServer` ->
/// `check_h_t_t_p_server` to match the Python emitter's `snake`).
pub fn runtime_check_name(type_name: &str) -> String {
    let mut stem = String::new();
    for (index, ch) in type_name.chars().enumerate() {
        if ch.is_uppercase() {
            if index > 0 && !stem.ends_with('_') {
                stem.push('_');
            }
            stem.extend(ch.to_lowercase());
        } else {
            stem.push(ch);
        }
    }
    if stem.is_empty() {
        stem.push('_');
    }
    format!("check_{stem}")
}

#[derive(Debug, Clone)]
pub struct IrStruct {
    pub name: String,
    pub generics: Vec<String>,
    pub is_export: bool,
    pub is_api: bool,
    pub is_abi: bool,
    pub fields: Vec<IrField>,
    /// Ghost `api struct` invariant, retained for the runtime constructor.
    pub invariant: Option<IrPredicate>,
}

#[derive(Debug, Clone)]
pub struct IrHandle {
    pub name: String,
    pub is_export: bool,
    pub is_abi: bool,
}

#[derive(Debug, Clone)]
pub struct IrField {
    pub name: String,
    pub ty: Ty,
}

/// A package-level function. Receiver functions are ordinary functions whose
/// first parameter is a struct/enum declared in the same package.
#[derive(Debug, Clone)]
pub struct IrFn {
    pub name: String,
    pub is_export: bool,
    pub is_api: bool,
    pub is_abi: bool,
    /// True for a bodyless declaration from a native package.
    pub is_native: bool,
    pub boundary: BoundaryMode,
    pub generics: Vec<String>,
    pub params: Vec<IrParam>,
    pub ret: Ty,
    pub body: IrBlock,
    /// True when the first parameter is the receiver type.
    pub is_receiver: bool,
}

#[derive(Debug, Clone)]
pub struct IrParam {
    pub name: String,
    pub ty: Ty,
}

#[derive(Debug, Clone)]
pub struct IrEnum {
    pub name: String,
    pub generics: Vec<String>,
    pub is_export: bool,
    pub is_api: bool,
    pub is_abi: bool,
    pub variants: Vec<IrVariant>,
    /// Ghost `api enum` invariant, retained for the runtime constructor.
    pub invariant: Option<IrPredicate>,
}

#[derive(Debug, Clone)]
pub struct IrVariant {
    pub name: String,
    pub payload: Vec<Ty>,
}

/// Immutable package-level binding.
#[derive(Debug, Clone)]
pub struct IrBinding {
    pub name: String,
    pub is_export: bool,
    pub ty: Ty,
    /// True for an initializer-less declaration from a native package.
    pub is_native: bool,
    pub value: IrExpr,
}

/// Kind of an impl-bearing native declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeImplKind {
    Function,
    Binding,
}

/// Encode a module output name into a safe, deterministic symbol fragment.
///
/// ASCII alphanumerics are kept as-is; every other byte (including `_`, `/`,
/// `.` and `-`) becomes `_` followed by two uppercase hex digits. Because a
/// literal `_` is always escaped, the encoding is injective and safe to embed
/// in identifiers across all targets (for example `fs/io` becomes `fs_2Fio`
/// and `fs_io` becomes `fs_5Fio`).
pub fn native_module_slug(module_output_name: &str) -> String {
    let mut out = String::new();
    for byte in module_output_name.bytes() {
        if byte.is_ascii_alphanumeric() {
            out.push(byte as char);
        } else {
            out.push_str(&format!("_{byte:02X}"));
        }
    }
    out
}

/// Compiler-owned impl symbol name for a native declaration.
///
/// Procedures use `__lt_native_<module_slug>_<name>`; bindings use
/// `__lt_native_get_<module_slug>_<NAME>`.
pub fn native_impl_name(module_output_name: &str, item_name: &str, kind: NativeImplKind) -> String {
    match kind {
        NativeImplKind::Function => format!(
            "__lt_native_{}_{}",
            native_module_slug(module_output_name),
            item_name
        ),
        NativeImplKind::Binding => format!(
            "__lt_native_get_{}_{}",
            native_module_slug(module_output_name),
            item_name
        ),
    }
}

/// Compiler-owned impl symbol name for a native procedure.
pub fn native_fn_impl_name(module_output_name: &str, function_name: &str) -> String {
    native_impl_name(module_output_name, function_name, NativeImplKind::Function)
}

/// Compiler-owned impl symbol name for a native binding getter.
pub fn native_binding_impl_name(module_output_name: &str, binding_name: &str) -> String {
    native_impl_name(module_output_name, binding_name, NativeImplKind::Binding)
}

impl IrModule {
    /// True when this module needs generated runtime `check_<type>` helpers.
    pub fn has_runtime_checks(&self) -> bool {
        !self.refines.is_empty()
            || self.structs.iter().any(|s| s.invariant.is_some())
            || self.enums.iter().any(|e| e.invariant.is_some())
    }

    /// Compiler-owned impl symbol name for a native procedure in this module.
    pub fn native_fn_impl_name(&self, function_name: &str) -> String {
        native_fn_impl_name(&self.name, function_name)
    }

    /// Compiler-owned impl symbol name for a native binding getter in this module.
    pub fn native_binding_impl_name(&self, binding_name: &str) -> String {
        native_binding_impl_name(&self.name, binding_name)
    }
}

#[derive(Debug, Clone)]
pub struct IrTest {
    pub title: String,
    pub body: IrBlock,
}

#[derive(Debug, Clone)]
pub struct IrBlock {
    pub stmts: Vec<IrStmt>,
    pub ty: Ty,
}

#[derive(Debug, Clone)]
pub enum IrStmt {
    Let {
        name: String,
        ty: Ty,
        mutable: bool,
        value: IrExpr,
    },
    Assign {
        name: String,
        value: IrExpr,
    },
    Return(Option<IrExpr>),
    Break,
    Continue,
    For {
        var: String,
        ty: Ty,
        iter: IrExpr,
        body: IrBlock,
    },
    While {
        cond: IrExpr,
        body: IrBlock,
    },
    Expr(IrExpr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Not,
    Neg,
}

#[derive(Debug, Clone)]
pub enum IrExpr {
    Int(i64),
    /// A fixed-width integer literal as its width-bit two's-complement pattern.
    FixedInt {
        ty: FixedInt,
        bits: u128,
    },
    Decimal(DecimalLit),
    /// A fixed-scale `Decimal<S, W>` literal; the type carries scale/width.
    DecimalFixed {
        value: DecimalLit,
        ty: Ty,
    },
    Str {
        value: String,
        ty: Ty,
    },
    Bytes {
        value: Vec<u8>,
        ty: Ty,
    },
    Bool(bool),
    List {
        items: Vec<IrExpr>,
        ty: Ty,
    },
    /// `["a": 1]` — entries keep their written order.
    DictLit {
        entries: Vec<(IrExpr, IrExpr)>,
        ty: Ty,
    },
    /// `ord.cmp(a, b)` — the comparison result as the prelude's `Ordering`.
    OrdCmp {
        left: Box<IrExpr>,
        right: Box<IrExpr>,
        prelude: ModuleId,
        ty: Ty,
    },
    /// Calling a value of function type.
    CallValue {
        callee: Box<IrExpr>,
        args: Vec<IrExpr>,
        ty: Ty,
    },
    /// `map.from(List<Entry<K, V>>)` — one bulk build instead of n inserts.
    MapFrom {
        entries: Box<IrExpr>,
        key_ty: Ty,
        value_ty: Ty,
        ty: Ty,
        prelude: ModuleId,
    },
    /// `json.parse` / `json.stringify`. `prelude` is the `value` module whose
    /// constructors the runtime needs when parsing.
    Json {
        parse: bool,
        pretty: bool,
        args: Vec<IrExpr>,
        prelude: ModuleId,
        ty: Ty,
    },
    /// `map.empty()` / `set.empty()`.
    EmptyCollection {
        ty: Ty,
    },
    Var(String),
    /// A package-level binding, possibly in another package.
    BindingRef {
        module: ModuleId,
        name: String,
        ty: Ty,
    },
    Field {
        base: Box<IrExpr>,
        name: String,
        ty: Ty,
    },
    /// Widen a struct to the type of its `embed` field. Emitters lower this to
    /// a plain field access (`users.table_info`), never to a cast or check.
    Upcast {
        value: Box<IrExpr>,
        field: String,
        ty: Ty,
    },
    /// Wrap a thin contract function pointer as an ordinary closure. The
    /// checker only allows this direction (C pointer into LT code); the
    /// reverse would require proving the closure captures nothing.
    WrapFnPtr {
        value: Box<IrExpr>,
        ty: Ty,
    },
    StructNew {
        module: ModuleId,
        strukt: String,
        /// Values in field declaration order.
        args: Vec<(String, IrExpr)>,
        ty: Ty,
    },
    NewVariant {
        target: VariantRef,
        variant: String,
        args: Vec<IrExpr>,
        ty: Ty,
    },
    /// A package-level function call, including receiver calls: the receiver
    /// is the first argument.
    FnCall {
        module: ModuleId,
        name: String,
        args: Vec<IrExpr>,
        /// Resolved type arguments of a generic callee, in declaration order.
        /// Targets with explicit instantiation need them when an argument
        /// erases the type parameter (`unwrap(Some(1))`).
        type_args: Vec<Ty>,
        ty: Ty,
        /// Compiler-owned provider symbol for a native package wrapper body.
        /// Emitters call this exact symbol instead of resolving `module/name`.
        impl_name: Option<String>,
    },
    /// A function used as a value: `call(inc)`.
    FnRef {
        module: ModuleId,
        name: String,
        ty: Ty,
    },
    Builtin {
        kind: Builtin,
        receiver: Box<IrExpr>,
        /// Type of the receiver, needed for explicit type arguments in Go.
        recv_ty: Ty,
        args: Vec<IrExpr>,
        ty: Ty,
    },
    Expect {
        name: String,
        args: Vec<IrExpr>,
        /// Type of each argument, so emitters without generic equality can
        /// pick a concrete comparator.
        tys: Vec<Ty>,
    },
    /// Write a value to standard output using its `Display` implementation.
    ///
    /// `lower` never produces this; it exists so the playground can synthesize
    /// a runnable "how to call this from the target language" program.
    Print {
        value: Box<IrExpr>,
    },
    /// Render a value with its `Display` implementation (`to_string()`).
    ToStr {
        value: Box<IrExpr>,
        ty: Ty,
        out: Ty,
    },
    Template {
        parts: Vec<String>,
        exprs: Vec<IrExpr>,
        ty: Ty,
    },
    Try {
        value: Box<IrExpr>,
        /// Type of `value` (`Option<_>` or `Result<_, _>`).
        source_ty: Ty,
        ty: Ty,
    },
    If {
        cond: Box<IrExpr>,
        then_block: IrBlock,
        else_branch: Option<IrElse>,
        ty: Ty,
    },
    Match {
        scrutinee: Box<IrExpr>,
        arms: Vec<IrArm>,
        ty: Ty,
    },
    Bin {
        op: BinOp,
        lhs: Box<IrExpr>,
        rhs: Box<IrExpr>,
        ty: Ty,
    },
    Un {
        op: UnOp,
        value: Box<IrExpr>,
        ty: Ty,
    },
    Lambda {
        params: Vec<IrParam>,
        ret: Ty,
        body: IrLambdaBody,
    },
}

#[derive(Debug, Clone)]
pub enum IrElse {
    Block(IrBlock),
    If(Box<IrExpr>),
}

#[derive(Debug, Clone)]
pub enum IrLambdaBody {
    Expr(Box<IrExpr>),
    Block(IrBlock),
}

#[derive(Debug, Clone)]
pub enum VariantRef {
    Enum { module: ModuleId, name: String },
    Option,
    Result,
}

impl VariantRef {
    pub fn type_name(&self) -> String {
        match self {
            VariantRef::Enum { name, .. } => format!("{name}.{name}"),
            VariantRef::Option => "Option".to_string(),
            VariantRef::Result => "Result".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct IrArm {
    pub pattern: IrPattern,
    /// Evaluated after the pattern binds; a false guard moves to the next arm.
    pub guard: Option<IrExpr>,
    pub body: IrBlock,
}

#[derive(Debug, Clone)]
pub enum IrPattern {
    Wildcard,
    /// Binds the whole scrutinee (a catch-all).
    Binding {
        name: String,
        ty: Ty,
    },
    Struct {
        /// The struct being destructured. A payload is stored as `any`, so the
        /// emitters need it to cast before reading a field.
        ty: Ty,
        /// Field name, its type, and the pattern that must hold for it.
        fields: Vec<(String, Ty, IrPattern)>,
    },
    Variant {
        variant: String,
        /// Owning enum type for user enum patterns; `None` for Option/Result.
        enum_ty: Option<TypeName>,
        /// Payload patterns, positionally. A `Binding` here binds one payload.
        args: Vec<IrPattern>,
    },
    /// A literal value pattern; `value` is one of the literal `IrExpr` forms
    /// and `ty` is the scrutinee type used for equality and range rules.
    Literal {
        value: IrExpr,
        ty: Ty,
    },
}

impl IrPattern {
    /// Whether an arm made of this pattern needs only a top-level tag test
    /// (or no test at all): a wildcard, a binding, or a variant whose payloads
    /// are bindings/wildcards. An unguarded match whose arms are all simple
    /// can be rendered as one if/else chain without a matched flag.
    pub fn is_simple_arm(&self) -> bool {
        match self {
            IrPattern::Wildcard | IrPattern::Binding { .. } => true,
            IrPattern::Variant { args, .. } => args
                .iter()
                .all(|arg| matches!(arg, IrPattern::Wildcard | IrPattern::Binding { .. })),
            IrPattern::Struct { .. } | IrPattern::Literal { .. } => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    StrLen,
    StrTrim,
    StrTrimIndent,
    StrLower,
    StrUpper,
    StrSplit,
    StrStartsWith,
    StrEndsWith,
    StrContains,
    StrReplace,
    StrSlice,
    StrChars,
    StrParseInt,
    StrParseDecimal,
    StrParseBool,
    StrParseFixed(FixedInt),
    StrByteLen,
    StrUtf16Len,
    StrFind,
    StrLines,
    StrRepeat,
    TextLen,
    TextSlice,
    TextGet,
    TextChars,
    TextIndex,
    TextConvert {
        from: TextType,
        to: TextType,
    },
    TextToBytes {
        from: TextType,
        endian: Option<bool>,
        optional: bool,
    },
    BytesToText {
        to: TextType,
        endian: Option<bool>,
    },
    LegacyStrToUtf8,
    Utf8ToLegacyStr,
    IntAdd,
    IntSub,
    IntMul,
    IntDiv,
    IntRem,
    IntNeg,
    FixedAbs(FixedInt),
    DecimalFromInt,
    DecimalToInt,
    DecimalScale,
    DecimalAdd,
    DecimalSub,
    DecimalMul,
    DecimalDiv,
    DecimalRem,
    DecimalNeg,
    DecimalAbs,
    DecimalRound,
    DecimalAddRound,
    DecimalSubRound,
    DecimalMulRound,
    DecimalDivRound,
    DecimalFixedFromInt {
        scale: u8,
        width: DecimalWidth,
        from: FixedInt,
    },
    DecimalFixedFromJsonNumber {
        scale: u8,
        width: DecimalWidth,
    },
    DecimalFixedAdd {
        scale: u8,
        width: DecimalWidth,
    },
    DecimalFixedSub {
        scale: u8,
        width: DecimalWidth,
    },
    DecimalFixedMul {
        s1: u8,
        s2: u8,
        width: DecimalWidth,
    },
    DecimalFixedDiv {
        scale: u8,
        width: DecimalWidth,
    },
    DecimalFixedRem {
        scale: u8,
        width: DecimalWidth,
    },
    DecimalFixedNeg {
        scale: u8,
        width: DecimalWidth,
    },
    DecimalFixedAbs {
        scale: u8,
        width: DecimalWidth,
    },
    DecimalFixedRound {
        from_scale: u8,
        from_width: DecimalWidth,
        to_scale: u8,
        to_width: DecimalWidth,
    },
    DecimalFixedAddRound {
        s1: u8,
        s2: u8,
        width: DecimalWidth,
        to_scale: u8,
        to_width: DecimalWidth,
    },
    DecimalFixedSubRound {
        s1: u8,
        s2: u8,
        width: DecimalWidth,
        to_scale: u8,
        to_width: DecimalWidth,
    },
    DecimalFixedMulRound {
        s1: u8,
        s2: u8,
        width: DecimalWidth,
        to_scale: u8,
        to_width: DecimalWidth,
    },
    DecimalFixedDivRound {
        s1: u8,
        s2: u8,
        width: DecimalWidth,
        to_scale: u8,
        to_width: DecimalWidth,
    },
    JsonNumber,
    FixedAdd(FixedInt),
    FixedSub(FixedInt),
    FixedMul(FixedInt),
    FixedDiv(FixedInt),
    FixedRem(FixedInt),
    FixedNeg(FixedInt),
    FixedBitAnd(FixedInt),
    FixedBitOr(FixedInt),
    FixedBitXor(FixedInt),
    FixedBitNot(FixedInt),
    FixedShl(FixedInt),
    FixedShr(FixedInt),
    FixedTo {
        from: FixedInt,
        to: FixedInt,
    },
    FixedTryTo {
        from: FixedInt,
        to: FixedInt,
    },
    BytesGetEndian {
        bits: u16,
        signed: bool,
        little: bool,
    },
    BytesPutEndian {
        bits: u16,
        signed: bool,
        little: bool,
    },
    BytesFromStr,
    BytesToStr,
    BytesLen,
    BytesGet,
    BytesSlice,
    BytesConcat,
    HexEncode,
    HexDecode,
    Base64Encode,
    Base64Decode,
    ListLen,
    ListGet,
    ArrayLen,
    ArrayGet,
    ListPush,
    /// In-place `List.push` for a uniquely owned local (ownership pass).
    ListPushMut,
    ListPop,
    ListMap,
    ListFilter,
    ListFold,
    ListAny,
    ListAll,
    ListSort,
    ListSortBy,
    ListEnumerate,
    ListZip,
    MapEntries,
    DictEntries,
    ListReverse,
    ListConcat,
    ListSlice,
    ListTake,
    ListDrop,
    ListFlatMap,
    ListUnique,
    ListMin,
    ListMax,
    ListContains,
    ListIndexOf,
    ListJoin,
    SetLen,
    SetInsert,
    SetRemove,
    SetContains,
    SetUnion,
    SetIntersect,
    SetDifference,
    SetIsSubset,
    SetIsSuperset,
    SetSymmetricDifference,
    StrChar,
    SetItems,
    DictLen,
    DictGet,
    DictInsert,
    DictRemove,
    /// In-place `Dict.insert`/`Dict.remove` for a uniquely owned local.
    DictInsertMut,
    DictRemoveMut,
    DictKeys,
    DictValues,
    DictContainsKey,
    MapLen,
    MapGet,
    MapInsert,
    MapRemove,
    /// In-place `Map.insert`/`Map.remove` for a uniquely owned local.
    MapInsertMut,
    MapRemoveMut,
    MapKeys,
    MapValues,
    MapContainsKey,
    OptionIsSome,
    OptionIsNone,
    OptionUnwrapOr,
    OptionMap,
    OptionAndThen,
    OptionOkOr,
    OptionFilter,
    OptionOrElse,
    ResultIsOk,
    ResultIsErr,
    ResultUnwrapOr,
    ResultMap,
    ResultMapErr,
    ResultAndThen,
    ResultOrElse,
    ResultUnwrapOrElse,
}

impl Builtin {
    /// True for the in-place variants emitted by the ownership pass. Their
    /// receiver is a uniquely owned local, so emitters may move it instead of
    /// copying.
    /// True for builtins that only read their receiver, so an emitter can
    /// borrow it (Rust) instead of cloning the collection.
    pub fn borrows_receiver(&self) -> bool {
        matches!(
            self,
            Builtin::ListLen
                | Builtin::ListGet
                | Builtin::ListPop
                | Builtin::ListContains
                | Builtin::ListIndexOf
                | Builtin::ListJoin
                | Builtin::ListSlice
                | Builtin::ListTake
                | Builtin::ListDrop
                | Builtin::ListFlatMap
                | Builtin::ListUnique
                | Builtin::ListMin
                | Builtin::ListMax
                | Builtin::ArrayLen
                | Builtin::ArrayGet
                | Builtin::MapLen
                | Builtin::MapGet
                | Builtin::MapKeys
                | Builtin::MapValues
                | Builtin::MapEntries
                | Builtin::MapContainsKey
                | Builtin::DictLen
                | Builtin::DictGet
                | Builtin::DictKeys
                | Builtin::DictValues
                | Builtin::DictEntries
                | Builtin::DictContainsKey
                | Builtin::SetLen
                | Builtin::SetContains
                | Builtin::SetItems
                | Builtin::BytesLen
                | Builtin::BytesGet
                | Builtin::BytesSlice
                | Builtin::BytesToStr
                | Builtin::StrByteLen
                | Builtin::StrUtf16Len
                | Builtin::StrFind
                | Builtin::StrLines
                | Builtin::StrRepeat
                | Builtin::StrParseFixed(_)
                | Builtin::JsonNumber
        )
    }

    pub fn is_mut(&self) -> bool {
        matches!(
            self,
            Builtin::ListPushMut
                | Builtin::MapInsertMut
                | Builtin::MapRemoveMut
                | Builtin::DictInsertMut
                | Builtin::DictRemoveMut
        )
    }

    pub fn from_method(receiver: &Ty, method: &str) -> Option<Builtin> {
        use Builtin::*;
        if let Ty::Fixed(from) = receiver {
            if let Some(rest) = method.strip_prefix("try_to_") {
                if let Some(to) = FixedInt::from_name(rest) {
                    return Some(FixedTryTo { from: *from, to });
                }
            }
            if let Some(rest) = method.strip_prefix("to_") {
                if let Some(to) = FixedInt::from_name(rest) {
                    return Some(FixedTo { from: *from, to });
                }
            }
        }
        if matches!(receiver, Ty::Bytes) {
            if let Some((is_get, bits, signed, little)) = parse_endian_helper(method) {
                if fixed_int_for(bits, signed).is_some() {
                    return Some(if is_get {
                        BytesGetEndian {
                            bits,
                            signed,
                            little,
                        }
                    } else {
                        BytesPutEndian {
                            bits,
                            signed,
                            little,
                        }
                    });
                }
            }
        }
        if let Ty::Text(kind) = receiver {
            if let Some(rest) = method.strip_prefix("to_") {
                if let Some(target) = match rest {
                    "ascii" => Some(TextType::Ascii),
                    "utf8" => Some(TextType::Utf8),
                    "utf16" => Some(TextType::Utf16),
                    "utf32" => Some(TextType::Utf32),
                    _ => None,
                } {
                    return Some(TextConvert {
                        from: *kind,
                        to: target,
                    });
                }
                match rest {
                    "bytes" => {
                        return Some(TextToBytes {
                            from: *kind,
                            endian: None,
                            optional: true,
                        })
                    }
                    "bytes_le" => {
                        return Some(TextToBytes {
                            from: *kind,
                            endian: Some(true),
                            optional: true,
                        })
                    }
                    "bytes_be" => {
                        return Some(TextToBytes {
                            from: *kind,
                            endian: Some(false),
                            optional: true,
                        })
                    }
                    _ => {}
                }
            }
            if *kind == TextType::Utf8 {
                let mapped = match method {
                    "len" => Some(StrLen),
                    "trim" => Some(StrTrim),
                    "trim_indent" => Some(StrTrimIndent),
                    "lower" => Some(StrLower),
                    "upper" => Some(StrUpper),
                    "split" => Some(StrSplit),
                    "starts_with" => Some(StrStartsWith),
                    "ends_with" => Some(StrEndsWith),
                    "contains" => Some(StrContains),
                    "replace" => Some(StrReplace),
                    "slice" => Some(StrSlice),
                    "chars" => Some(StrChars),
                    "parse_int" => Some(StrParseInt),
                    "parse_decimal" => Some(StrParseDecimal),
                    "parse_bool" => Some(StrParseBool),
                    "byte_len" => Some(StrByteLen),
                    "utf16_len" => Some(StrUtf16Len),
                    "find" => Some(StrFind),
                    "lines" => Some(StrLines),
                    "repeat" => Some(StrRepeat),
                    "get" => Some(TextGet),
                    _ => None,
                };
                if mapped.is_some() {
                    return mapped;
                }
            } else {
                let mapped = match method {
                    "len" => Some(TextLen),
                    "slice" => Some(TextSlice),
                    "get" => Some(TextGet),
                    "chars" => Some(TextChars),
                    _ => None,
                };
                if mapped.is_some() {
                    return mapped;
                }
            }
        }
        if matches!(receiver, Ty::Bytes) {
            match method {
                "to_utf8" => {
                    return Some(BytesToText {
                        to: TextType::Utf8,
                        endian: None,
                    })
                }
                "to_ascii" => {
                    return Some(BytesToText {
                        to: TextType::Ascii,
                        endian: None,
                    })
                }
                "to_utf16_le" => {
                    return Some(BytesToText {
                        to: TextType::Utf16,
                        endian: Some(true),
                    })
                }
                "to_utf16_be" => {
                    return Some(BytesToText {
                        to: TextType::Utf16,
                        endian: Some(false),
                    })
                }
                "to_utf32_le" => {
                    return Some(BytesToText {
                        to: TextType::Utf32,
                        endian: Some(true),
                    })
                }
                "to_utf32_be" => {
                    return Some(BytesToText {
                        to: TextType::Utf32,
                        endian: Some(false),
                    })
                }
                _ => {}
            }
        }
        Some(match (receiver, method) {
            (Ty::Str, "len") => StrLen,
            (Ty::Str, "trim") => StrTrim,
            (Ty::Str, "trim_indent") => StrTrimIndent,
            (Ty::Str, "lower") => StrLower,
            (Ty::Str, "upper") => StrUpper,
            (Ty::Str, "split") => StrSplit,
            (Ty::Str, "starts_with") => StrStartsWith,
            (Ty::Str, "ends_with") => StrEndsWith,
            (Ty::Str, "contains") => StrContains,
            (Ty::Str, "replace") => StrReplace,
            (Ty::Str, "slice") => StrSlice,
            (Ty::Str, "chars") => StrChars,
            (Ty::Str, "parse_int") => StrParseInt,
            (Ty::Str, "parse_decimal") => StrParseDecimal,
            (Ty::Str, "byte_len") => StrByteLen,
            (Ty::Str, "utf16_len") => StrUtf16Len,
            (Ty::Str, "find") => StrFind,
            (Ty::Str, "lines") => StrLines,
            (Ty::Str, "repeat") => StrRepeat,
            (Ty::Bytes, "len") => BytesLen,
            (Ty::Bytes, "get") => BytesGet,
            (Ty::Bytes, "slice") => BytesSlice,
            (Ty::Bytes, "concat") => BytesConcat,
            (Ty::Bytes, "to_str") => BytesToStr,
            (Ty::List(_), "len") => ListLen,
            (Ty::List(_), "get") => ListGet,
            (Ty::Array(_, _), "len") => ArrayLen,
            (Ty::Array(_, _), "get") => ArrayGet,
            (Ty::List(_), "push") => ListPush,
            (Ty::List(_), "pop") => ListPop,
            (Ty::List(_), "map") => ListMap,
            (Ty::List(_), "filter") => ListFilter,
            (Ty::List(_), "fold") => ListFold,
            (Ty::List(_), "any") => ListAny,
            (Ty::List(_), "all") => ListAll,
            (Ty::List(_), "sort") => ListSort,
            (Ty::List(_), "sort_by") => ListSortBy,
            (Ty::List(_), "enumerate") => ListEnumerate,
            (Ty::List(_), "zip") => ListZip,
            (Ty::Map(_, _), "entries") => MapEntries,
            (Ty::Dict(_), "entries") => DictEntries,
            (Ty::List(_), "reverse") => ListReverse,
            (Ty::List(_), "concat") => ListConcat,
            (Ty::List(_), "slice") => ListSlice,
            (Ty::List(_), "take") => ListTake,
            (Ty::List(_), "drop") => ListDrop,
            (Ty::List(_), "flat_map") => ListFlatMap,
            (Ty::List(_), "unique") => ListUnique,
            (Ty::List(_), "min") => ListMin,
            (Ty::List(_), "max") => ListMax,
            (Ty::List(_), "contains") => ListContains,
            (Ty::List(_), "index_of") => ListIndexOf,
            (Ty::List(_), "join") => ListJoin,
            (Ty::Set(_), "len") => SetLen,
            (Ty::Set(_), "insert") => SetInsert,
            (Ty::Set(_), "remove") => SetRemove,
            (Ty::Set(_), "contains") => SetContains,
            (Ty::Set(_), "union") => SetUnion,
            (Ty::Set(_), "intersect") => SetIntersect,
            (Ty::Set(_), "difference") => SetDifference,
            (Ty::Set(_), "is_subset") => SetIsSubset,
            (Ty::Set(_), "is_superset") => SetIsSuperset,
            (Ty::Set(_), "symmetric_difference") => SetSymmetricDifference,
            (Ty::Dict(_), "len") => DictLen,
            (Ty::Dict(_), "get") => DictGet,
            (Ty::Dict(_), "insert") => DictInsert,
            (Ty::Dict(_), "remove") => DictRemove,
            (Ty::Dict(_), "keys") => DictKeys,
            (Ty::Dict(_), "values") => DictValues,
            (Ty::Dict(_), "contains_key") => DictContainsKey,
            (Ty::Map(_, _), "len") => MapLen,
            (Ty::Map(_, _), "get") => MapGet,
            (Ty::Map(_, _), "insert") => MapInsert,
            (Ty::Map(_, _), "remove") => MapRemove,
            (Ty::Map(_, _), "keys") => MapKeys,
            (Ty::Map(_, _), "values") => MapValues,
            (Ty::Map(_, _), "contains_key") => MapContainsKey,
            (Ty::Option(_), "is_some") => OptionIsSome,
            (Ty::Option(_), "is_none") => OptionIsNone,
            (Ty::Option(_), "unwrap_or") => OptionUnwrapOr,
            (Ty::Option(_), "map") => OptionMap,
            (Ty::Option(_), "and_then") => OptionAndThen,
            (Ty::Option(_), "ok_or") => OptionOkOr,
            (Ty::Option(_), "filter") => OptionFilter,
            (Ty::Option(_), "or_else") => OptionOrElse,
            (Ty::Result(_, _), "is_ok") => ResultIsOk,
            (Ty::Result(_, _), "is_err") => ResultIsErr,
            (Ty::Result(_, _), "unwrap_or") => ResultUnwrapOr,
            (Ty::Result(_, _), "map") => ResultMap,
            (Ty::Result(_, _), "map_err") => ResultMapErr,
            (Ty::Result(_, _), "and_then") => ResultAndThen,
            (Ty::Result(_, _), "or_else") => ResultOrElse,
            (Ty::Result(_, _), "unwrap_or_else") => ResultUnwrapOrElse,
            _ => return None,
        })
    }

    /// How many arguments are lambdas, and which parameter types they take.
    pub fn lambda_params(&self, receiver: &Ty, first_arg_ty: Option<&Ty>) -> Option<Vec<Ty>> {
        use Builtin::*;
        let (ok, err, inner) = match receiver {
            Ty::List(inner) | Ty::Set(inner) => ((**inner).clone(), Ty::Error, (**inner).clone()),
            Ty::Option(inner) => ((**inner).clone(), Ty::Error, (**inner).clone()),
            Ty::Result(ok, err) => ((**ok).clone(), (**err).clone(), (**ok).clone()),
            _ => return None,
        };
        Some(match self {
            ListMap | ListFlatMap | ListFilter | ListAny | ListAll | ListSortBy => vec![inner],
            ListFold => vec![first_arg_ty.cloned().unwrap_or(Ty::Error), inner],
            OptionMap | OptionAndThen | OptionFilter => vec![ok],
            OptionOrElse => Vec::new(),
            ResultMap | ResultAndThen => vec![ok],
            ResultMapErr | ResultOrElse | ResultUnwrapOrElse => vec![err],
            _ => return None,
        })
    }
}

pub fn type_name_of(ty: &Ty) -> Option<&TypeName> {
    match ty {
        Ty::Named(name, _) => Some(name),
        _ => None,
    }
}
