//! Abstract syntax tree for Lingua Tungga.
//!
//! The AST is deliberately close to the source: sugar such as `T?`,
//! `${...}` and JSX is preserved here and only lowered later in `lt-hir`.

use crate::span::Span;

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub imports: Vec<ImportDecl>,
    pub packages: Vec<PackageDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportDecl {
    /// Source package name as written; the checker verifies it exists in the target file.
    pub package: String,
    /// `source as local`: the local qualifier binding, if renamed.
    pub alias: Option<String>,
    /// `{ Price, format as fmt }`; empty means the package is bound as a qualifier.
    pub items: Vec<ImportItem>,
    /// Dependency key after `:: use "key"`; `None` for a package in the same
    /// dependency.
    pub from: Option<String>,
    /// Legacy v3 path specifier (`./wallet/money`), kept only so `lt migrate`
    /// can read old files. Empty in v5 syntax.
    pub path: String,
    /// Specs written in one comma-separated `:: import` declaration share the
    /// same id, so the formatter keeps them on one line instead of exploding them.
    pub group: Option<u32>,
    /// Span of the whole comma-separated `:: import` declaration, when grouped.
    pub group_span: Option<Span>,
    /// Number of specs in the group; 0 for a standalone import.
    pub group_size: usize,
    /// A blank line separated this declaration from the previous one in the source.
    /// Only the first spec in a group carries this flag.
    pub blank_before: bool,
    /// Span of this spec, or the whole declaration for a standalone import.
    pub span: Span,
}

impl ImportDecl {
    /// Name the source package is bound to inside the importing file.
    pub fn binding(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.package)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportItem {
    pub name: String,
    pub alias: Option<String>,
    /// `export name`: this item joins the importing package's API.
    pub is_export: bool,
    pub span: Span,
}

impl ImportItem {
    pub fn binding(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }
}

/// `name :: package { ... }` or `name :: native { ... }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageKind {
    Package,
    Native,
}

impl PackageKind {
    pub fn keyword(self) -> &'static str {
        match self {
            PackageKind::Package => "package",
            PackageKind::Native => "native",
        }
    }

    pub fn is_native(self) -> bool {
        matches!(self, PackageKind::Native)
    }
}

/// The only declaration container in v2. A file may hold several.
#[derive(Debug, Clone, PartialEq)]
pub struct PackageDecl {
    pub name: String,
    pub kind: PackageKind,
    /// v4: imports scoped to this package.
    pub imports: Vec<ImportDecl>,
    pub items: Vec<PackageItem>,
    /// Trailing `expose { ... }` clauses in source order.
    pub exposures: Vec<ExposureDecl>,
    pub span: Span,
}

/// `expose { Name, ... } [to Audience, ...]` at the end of a **Package**.
#[derive(Debug, Clone, PartialEq)]
pub struct ExposureDecl {
    pub items: Vec<ExposureItem>,
    /// Empty for public exposure; non-empty for qualified exposure.
    pub audiences: Vec<AudienceRef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExposureItem {
    pub name: String,
    pub span: Span,
}

/// An audience **Package** in a qualified exposure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudienceRef {
    /// `None` for a package in the same dependency; `Some(key)` for `key/pkg`.
    pub dependency: Option<String>,
    pub package: String,
    pub span: Span,
}

impl PackageDecl {
    pub fn is_native(&self) -> bool {
        self.kind.is_native()
    }
}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum PackageItem {
    Struct(StructDecl),
    Enum(EnumDecl),
    Handle(HandleDecl),
    Fn(FnDecl),
    Binding(BindingDecl),
    Test(TestDecl),
    Refine(RefineDecl),
    Alias(TypeAliasDecl),
    VerifyModel(ModelDecl),
}

impl PackageItem {
    pub fn span(&self) -> Span {
        match self {
            PackageItem::Struct(i) => i.span,
            PackageItem::Enum(i) => i.span,
            PackageItem::Handle(i) => i.span,
            PackageItem::Fn(i) => i.span,
            PackageItem::Binding(i) => i.span,
            PackageItem::Test(i) => i.span,
            PackageItem::Refine(i) => i.span,
            PackageItem::Alias(i) => i.span,
            PackageItem::VerifyModel(i) => i.span,
        }
    }
}

/// Data only. Behaviour lives in `FnDecl` with an explicit receiver parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct StructDecl {
    pub is_export: bool,
    pub is_api: bool,
    pub is_abi: bool,
    pub name: String,
    pub generics: Vec<String>,
    pub fields: Vec<Field>,
    /// `invariant <expr>` attached after the closing `}`.
    pub invariant: Option<Expr>,
    pub span: Span,
}

/// `[export] api Name :: handle`: an opaque pointer owned by the host. It has
/// no fields, generics, or methods.
#[derive(Debug, Clone, PartialEq)]
pub struct HandleDecl {
    pub is_export: bool,
    pub is_abi: bool,
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub ty: Type,
    /// `embed name: Type`: the outer struct is assignable where `Type` is
    /// expected. The field still behaves like a normal field everywhere else.
    pub is_embed: bool,
    pub span: Span,
}

/// Per-procedure `api(convert)` / `api(trap)` boundary mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiBoundary {
    Convert,
    Trap,
}

impl ApiBoundary {
    pub fn name(self) -> &'static str {
        match self {
            ApiBoundary::Convert => "convert",
            ApiBoundary::Trap => "trap",
        }
    }
}

/// A package-level function. A function whose first parameter is a struct/enum
/// type is callable with receiver sugar (`p.len()` ≡ `len(p)`).
#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    pub is_export: bool,
    pub is_api: bool,
    pub is_abi: bool,
    pub boundary: Option<ApiBoundary>,
    pub name: String,
    pub generics: Vec<String>,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    /// `name :: spec (params) -> Ret { ... }` ghost specification helper.
    pub ghost: bool,
    /// Newline-separated `requires` / `ensures` / `assume` clauses.
    pub clauses: Vec<Clause>,
    /// Optional `decreases <expr>` measure.
    pub decreases: Option<Expr>,
    /// `None` for a bodyless native package procedure signature.
    pub body: Option<Block>,
    pub span: Span,
}

/// A contract clause attached to a procedure signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClauseKind {
    Requires,
    Ensures,
    Assume,
}

impl ClauseKind {
    pub fn keyword(self) -> &'static str {
        match self {
            ClauseKind::Requires => "requires",
            ClauseKind::Ensures => "ensures",
            ClauseKind::Assume => "assume",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Clause {
    pub kind: ClauseKind,
    pub expr: Expr,
    pub span: Span,
}

/// `Name [<Generics>] :: Type`: a transparent, erased type alias.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeAliasDecl {
    pub is_export: bool,
    pub name: String,
    pub generics: Vec<String>,
    pub target: Type,
    pub span: Span,
}

/// `[export] [api] Name :: refine Base where predicate`.
#[derive(Debug, Clone, PartialEq)]
pub struct RefineDecl {
    pub is_export: bool,
    pub is_api: bool,
    pub name: String,
    pub generics: Vec<String>,
    pub base: Type,
    pub predicate: Expr,
    pub span: Span,
}

/// `[export] [api] Name :: verify.model { state: T … }`.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelDecl {
    pub is_export: bool,
    pub is_api: bool,
    pub name: String,
    pub state: Type,
    pub action: Type,
    pub init: Expr,
    pub actions: Expr,
    pub step: Expr,
    pub check: Expr,
    pub limits: Option<Expr>,
    pub span: Span,
}

/// Immutable package-level binding: `[export] name [: Type] :: expr`, or
/// `[export] NAME: Type` in a native package (no initializer).
#[derive(Debug, Clone, PartialEq)]
pub struct BindingDecl {
    pub is_export: bool,
    pub name: String,
    pub ty: Option<Type>,
    /// `None` for a native package binding with no initializer.
    pub value: Option<Expr>,
    pub span: Span,
}

/// `name :: test { … }`. Tests live inside the package they exercise.
#[derive(Debug, Clone, PartialEq)]
pub struct TestDecl {
    pub name: String,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumDecl {
    pub is_export: bool,
    pub is_api: bool,
    pub is_abi: bool,
    pub name: String,
    pub generics: Vec<String>,
    pub variants: Vec<Variant>,
    /// `invariant <expr>` attached after the closing `}`.
    pub invariant: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub name: String,
    pub payload: Vec<Type>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Type {
    pub path: Vec<String>,
    pub args: Vec<Type>,
    /// `(A, B) -> R`: an explicit discriminator so a user type named `fn`
    /// cannot be confused with a function type.
    pub is_fn: bool,
    /// Raw `Decimal<scale[, width]>` arguments, when this is the built-in
    /// fixed-scale Decimal special form.
    pub decimal_args: Vec<String>,
    /// `T[3]`: an array of three elements. Dimensions are written outermost
    /// first, so `T[3][4]` is three rows of four.
    pub array_dims: Vec<u64>,
    /// Written spelling for each array dimension (for example `0x4`), so the
    /// formatter can preserve radix literals; empty for synthetic types.
    pub array_dim_spellings: Vec<String>,
    /// `T?` sugar for `Option<T>`.
    pub optional: bool,
    /// Return type of `(A, B) -> R`; `None` for every other type.
    pub ret: Option<Box<Type>>,
    pub span: Span,
}

impl Type {
    pub fn name(&self) -> String {
        self.path.join(".")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Let {
        mutable: bool,
        name: String,
        ty: Option<Type>,
        value: Expr,
        span: Span,
    },
    /// `Point { y, x as horizontal } :: p` (immutable) or `:= p` (mutable).
    /// Fields may nest using `field: Type { ... }`.
    LetDestructure {
        mutable: bool,
        path: Vec<String>,
        fields: Vec<DestructureField>,
        value: Expr,
        span: Span,
    },
    Assign {
        name: String,
        value: Expr,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Break {
        span: Span,
    },
    Continue {
        span: Span,
    },
    For {
        var: String,
        iter: Expr,
        invariant: Option<Expr>,
        decreases: Option<Expr>,
        body: Block,
        span: Span,
    },
    While {
        cond: Expr,
        invariant: Option<Expr>,
        decreases: Option<Expr>,
        body: Block,
        span: Span,
    },
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum DestructureField {
    Binding {
        field: String,
        alias: Option<String>,
        span: Span,
    },
    Nested {
        field: String,
        path: Vec<String>,
        fields: Vec<DestructureField>,
        span: Span,
    },
}

impl DestructureField {
    pub fn span(&self) -> Span {
        match self {
            DestructureField::Binding { span, .. } | DestructureField::Nested { span, .. } => *span,
        }
    }
}

impl Stmt {
    pub fn span(&self) -> Span {
        match self {
            Stmt::Let { span, .. }
            | Stmt::Assign { span, .. }
            | Stmt::Return { span, .. }
            | Stmt::Break { span }
            | Stmt::Continue { span }
            | Stmt::LetDestructure { span, .. }
            | Stmt::For { span, .. }
            | Stmt::While { span, .. } => *span,
            Stmt::Expr(e) => e.span(),
        }
    }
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
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Not,
    Neg,
    BitNot,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Int {
        raw: String,
        span: Span,
    },
    Decimal {
        raw: String,
        span: Span,
    },
    Str {
        value: String,
        span: Span,
    },
    Bytes {
        value: Vec<u8>,
        span: Span,
    },
    Bool {
        value: bool,
        span: Span,
    },
    NoneLit {
        span: Span,
    },
    Ident {
        name: String,
        span: Span,
    },
    List {
        items: Vec<Expr>,
        span: Span,
    },
    /// `["a": 1]` — string keys, written in order. Empty is `[:]`.
    Dict {
        entries: Vec<(Expr, Expr)>,
        span: Span,
    },
    /// `xs[0]` / `d["a"]` — partial lookup, always an `Option`.
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    Call {
        callee: Box<Expr>,
        args: Args,
        span: Span,
    },
    Field {
        base: Box<Expr>,
        name: String,
        span: Span,
    },
    Try {
        value: Box<Expr>,
        span: Span,
    },
    Template {
        /// `parts.len() == exprs.len() + 1`
        parts: Vec<String>,
        exprs: Vec<Expr>,
        span: Span,
    },
    TaggedTemplate {
        tag: Box<Expr>,
        parts: Vec<String>,
        exprs: Vec<Expr>,
        span: Span,
    },
    Jsx(JsxElement),
    Lambda {
        params: Vec<LambdaParam>,
        body: LambdaBody,
        span: Span,
    },
    If {
        cond: Box<Expr>,
        then_block: Block,
        else_branch: Option<ElseBranch>,
        span: Span,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
        span: Span,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
        span: Span,
    },
    Unary {
        op: UnOp,
        value: Box<Expr>,
        span: Span,
    },
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Int { span, .. }
            | Expr::Decimal { span, .. }
            | Expr::Str { span, .. }
            | Expr::Bytes { span, .. }
            | Expr::Bool { span, .. }
            | Expr::NoneLit { span }
            | Expr::Ident { span, .. }
            | Expr::List { span, .. }
            | Expr::Dict { span, .. }
            | Expr::Index { span, .. }
            | Expr::Call { span, .. }
            | Expr::Field { span, .. }
            | Expr::Try { span, .. }
            | Expr::Template { span, .. }
            | Expr::TaggedTemplate { span, .. }
            | Expr::Lambda { span, .. }
            | Expr::If { span, .. }
            | Expr::Match { span, .. }
            | Expr::Binary { span, .. }
            | Expr::Unary { span, .. } => *span,
            Expr::Jsx(el) => el.span,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LambdaParam {
    pub name: String,
    /// `(x: Int) => …`; inferred from the expected type when absent.
    pub ty: Option<Type>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LambdaBody {
    Expr(Box<Expr>),
    Block(Block),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ElseBranch {
    If(Box<Expr>),
    Block(Block),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Args {
    Empty,
    Positional(Vec<Expr>),
    Named(Vec<NamedArg>),
}

impl Args {
    pub fn len(&self) -> usize {
        match self {
            Args::Empty => 0,
            Args::Positional(a) => a.len(),
            Args::Named(a) => a.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NamedArg {
    pub name: String,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub pattern: Pattern,
    /// `pat if cond => …` — evaluated after the pattern binds.
    pub guard: Option<Expr>,
    pub body: MatchBody,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    Wildcard {
        span: Span,
    },
    /// `Point { x, y }` — field patterns; bindings take the field's name.
    Struct {
        path: Vec<String>,
        fields: Vec<(String, Pattern)>,
        span: Span,
    },
    /// `A | B` — every alternative must bind the same names.
    Or {
        patterns: Vec<Pattern>,
        span: Span,
    },
    NoneLit {
        span: Span,
    },
    /// `true`, `-5`, `1.50`, `"text"`, `b"bytes"` — a literal value pattern.
    Literal {
        value: Box<Expr>,
        span: Span,
    },
    Variant {
        path: Vec<String>,
        args: Vec<Pattern>,
        span: Span,
    },
}

impl Pattern {
    pub fn span(&self) -> Span {
        match self {
            Pattern::Wildcard { span } | Pattern::NoneLit { span } => *span,
            Pattern::Literal { span, .. }
            | Pattern::Or { span, .. }
            | Pattern::Variant { span, .. }
            | Pattern::Struct { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatchBody {
    Expr(Expr),
    Block(Block),
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsxElement {
    /// `Component` or `pkg.Component`.
    pub path: Vec<String>,
    pub attrs: Vec<JsxAttr>,
    pub children: Vec<JsxChild>,
    pub self_closing: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsxAttr {
    pub name: String,
    pub value: JsxAttrValue,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum JsxAttrValue {
    Str(String),
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum JsxChild {
    Element(JsxElement),
    Text(String),
    Expr(Expr),
}
