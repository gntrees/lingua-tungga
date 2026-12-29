// AST for the LT verification subset (ported from spikes/verify/src/lang.ts).

use crate::int::IntLit;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeExpr {
    pub name: String,
    pub args: Vec<TypeExpr>,
}

impl TypeExpr {
    pub fn simple(name: &str) -> Self {
        TypeExpr {
            name: name.to_string(),
            args: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CallArg {
    pub name: Option<String>,
    pub e: Expr,
}

#[derive(Debug, Clone)]
pub enum LambdaBody {
    Expr(Box<Expr>),
    Block(Vec<Stmt>),
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Num(IntLit),
    Bool(bool),
    Str(String),
    Path(Vec<String>),
    Un {
        op: String,
        e: Box<Expr>,
    },
    Bin {
        op: String,
        l: Box<Expr>,
        r: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<CallArg>,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Try(Box<Expr>),
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    List(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Dict(Vec<(Expr, Expr)>),
    Record(Vec<(String, Expr)>),
    Field {
        base: Box<Expr>,
        name: String,
    },
    /// A real-LT construct that the verifier cannot model yet. Evaluating or
    /// encoding it produces a visible `unknown: unsupported-construct` result.
    Unsupported {
        what: String,
    },
    Lambda {
        params: Vec<String>,
        body: LambdaBody,
    },
    If {
        cond: Box<Expr>,
        then_body: Vec<Stmt>,
        else_body: Option<Vec<Stmt>>,
    },
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: MatchBody,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum MatchBody {
    Expr(Expr),
    Block(Vec<Stmt>),
}

#[derive(Debug, Clone)]
pub enum Pattern {
    Wildcard,
    NoneLit,
    Struct {
        path: Vec<String>,
        fields: Vec<(String, Pattern)>,
    },
    Or(Vec<Pattern>),
    Variant {
        path: Vec<String>,
        args: Vec<Pattern>,
    },
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Let {
        name: String,
        ty: Option<TypeExpr>,
        mutable: bool,
        e: Expr,
    },
    LetDestructure {
        mutable: bool,
        fields: Vec<(String, Option<String>)>,
        e: Expr,
    },
    Assign {
        name: String,
        e: Expr,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    For {
        var: String,
        iter: Expr,
        invariant: Option<Expr>,
        decreases: Option<Expr>,
        body: Vec<Stmt>,
        line: usize,
    },
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Option<Vec<Stmt>>,
    },
    While {
        cond: Expr,
        invariant: Option<Expr>,
        decreases: Option<Expr>,
        body: Vec<Stmt>,
        line: usize,
    },
    Expr(Expr),
    Assume(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClauseKind {
    Requires,
    Ensures,
    Assume,
}

impl ClauseKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ClauseKind::Requires => "requires",
            ClauseKind::Ensures => "ensures",
            ClauseKind::Assume => "assume",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Clause {
    pub kind: ClauseKind,
    pub e: Expr,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct FnDecl {
    pub name: String,
    pub api: bool,
    pub exported: bool,
    pub ghost: bool,
    pub params: Vec<(String, TypeExpr)>,
    pub ret: Option<TypeExpr>,
    pub clauses: Vec<Clause>,
    pub decreases: Option<Expr>,
    pub body: Vec<Stmt>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct StructDecl {
    pub name: String,
    pub api: bool,
    pub exported: bool,
    pub generic: bool,
    pub predicate_unsupported: Option<String>,
    pub fields: Vec<(String, TypeExpr)>,
    pub invariant: Option<Expr>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    pub api: bool,
    pub exported: bool,
    pub generic: bool,
    pub predicate_unsupported: Option<String>,
    pub variants: Vec<(String, Vec<TypeExpr>)>,
    pub invariant: Option<Expr>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct RefineDecl {
    pub name: String,
    pub api: bool,
    pub exported: bool,
    pub generic: bool,
    pub predicate_unsupported: Option<String>,
    pub base: TypeExpr,
    pub predicate: Expr,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct BindingDecl {
    pub name: String,
    pub exported: bool,
    pub ty: Option<TypeExpr>,
    pub value: Option<Expr>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct ModelDecl {
    pub name: String,
    pub state: TypeExpr,
    pub action: TypeExpr,
    pub init: Expr,
    pub actions: Expr,
    pub step: Expr,
    pub check: Expr,
    pub max_states: Option<i64>,
    pub max_depth: Option<i64>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Package {
    pub name: String,
    /// Stable unique identity for this package within the loaded program.
    pub key: String,
    /// Source path recorded by the frontend (used for imported obligations).
    pub source_file: String,
    pub functions: Vec<FnDecl>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
    pub refines: Vec<RefineDecl>,
    pub models: Vec<ModelDecl>,
    pub bindings: Vec<BindingDecl>,
    /// Destructured import items (`local :: source` / `{ Item }`) that may
    /// name ordinary package bindings in the imported package.
    pub imported_bindings: Vec<(String, std::rc::Rc<Package>, String)>,
    /// Resolved package imports (`import binding`) as (local binding, package).
    pub imports: Vec<(String, std::rc::Rc<Package>)>,
    /// HIR module id for this package (matches `IrModule::id`).
    pub module_id: usize,
    /// Compiler IR lowered from the same checked program, when lowering
    /// succeeded. The executable verifier runtime delegates compiled calls to
    /// the single interpreter over this IR (A8).
    pub ir_program: Option<std::rc::Rc<lt_ir::IrProgram>>,
}

impl Package {
    /// Canonical type identity for a local declaration in this package.
    pub fn canonical_name(&self, local: &str) -> String {
        format!("{}::{}", self.key, local)
    }

    fn resolve_fn_owner<'a>(&'a self, name: &str) -> Option<(&'a Package, &'a FnDecl)> {
        if let Some((prefix, rest)) = name.split_once("::") {
            if prefix == self.key {
                if let Some(f) = self.functions.iter().find(|f| f.name == rest) {
                    return Some((self, f));
                }
            }
            for (_, dep) in &self.imports {
                if let Some(found) = dep.resolve_fn_owner(name) {
                    return Some(found);
                }
            }
            return None;
        }
        if let Some((binding, rest)) = name.split_once('.') {
            if let Some((_, dep)) = self.imports.iter().find(|(b, _)| b == binding) {
                return dep.resolve_fn_owner(rest);
            }
            return None;
        }
        if let Some(f) = self.functions.iter().find(|f| f.name == name) {
            return Some((self, f));
        }
        for (_, dep) in &self.imports {
            if let Some(found) = dep.resolve_fn_owner(name) {
                return Some(found);
            }
        }
        None
    }

    fn resolve_struct_owner<'a>(&'a self, name: &str) -> Option<(&'a Package, &'a StructDecl)> {
        if let Some((prefix, rest)) = name.split_once("::") {
            if prefix == self.key {
                if let Some(s) = self.structs.iter().find(|s| s.name == rest) {
                    return Some((self, s));
                }
            }
            for (_, dep) in &self.imports {
                if dep.key == prefix {
                    if let Some(found) = dep.resolve_struct_owner(rest) {
                        return Some(found);
                    }
                }
            }
            for (_, dep) in &self.imports {
                if let Some(found) = dep.resolve_struct_owner(name) {
                    return Some(found);
                }
            }
            return None;
        }
        if let Some((binding, rest)) = name.split_once('.') {
            if let Some((_, dep)) = self.imports.iter().find(|(b, _)| b == binding) {
                return dep.resolve_struct_owner(rest);
            }
            return None;
        }
        if let Some(s) = self.structs.iter().find(|s| s.name == name) {
            return Some((self, s));
        }
        for (_, dep) in &self.imports {
            if let Some(found) = dep.resolve_struct_owner(name) {
                return Some(found);
            }
        }
        None
    }

    fn resolve_enum_owner<'a>(&'a self, name: &str) -> Option<(&'a Package, &'a EnumDecl)> {
        if let Some((prefix, rest)) = name.split_once("::") {
            if prefix == self.key {
                if let Some(e) = self.enums.iter().find(|e| e.name == rest) {
                    return Some((self, e));
                }
            }
            for (_, dep) in &self.imports {
                if dep.key == prefix {
                    if let Some(found) = dep.resolve_enum_owner(rest) {
                        return Some(found);
                    }
                }
            }
            for (_, dep) in &self.imports {
                if let Some(found) = dep.resolve_enum_owner(name) {
                    return Some(found);
                }
            }
            return None;
        }
        if let Some((binding, rest)) = name.split_once('.') {
            if let Some((_, dep)) = self.imports.iter().find(|(b, _)| b == binding) {
                return dep.resolve_enum_owner(rest);
            }
            return None;
        }
        if let Some(e) = self.enums.iter().find(|e| e.name == name) {
            return Some((self, e));
        }
        for (_, dep) in &self.imports {
            if let Some(found) = dep.resolve_enum_owner(name) {
                return Some(found);
            }
        }
        None
    }

    fn resolve_refine_owner<'a>(&'a self, name: &str) -> Option<(&'a Package, &'a RefineDecl)> {
        if let Some((prefix, rest)) = name.split_once("::") {
            if prefix == self.key {
                if let Some(r) = self.refines.iter().find(|r| r.name == rest) {
                    return Some((self, r));
                }
            }
            for (_, dep) in &self.imports {
                if dep.key == prefix {
                    if let Some(found) = dep.resolve_refine_owner(rest) {
                        return Some(found);
                    }
                }
            }
            for (_, dep) in &self.imports {
                if let Some(found) = dep.resolve_refine_owner(name) {
                    return Some(found);
                }
            }
            return None;
        }
        if let Some((binding, rest)) = name.split_once('.') {
            if let Some((_, dep)) = self.imports.iter().find(|(b, _)| b == binding) {
                return dep.resolve_refine_owner(rest);
            }
            return None;
        }
        if let Some(r) = self.refines.iter().find(|r| r.name == name) {
            return Some((self, r));
        }
        for (_, dep) in &self.imports {
            if let Some(found) = dep.resolve_refine_owner(name) {
                return Some(found);
            }
        }
        None
    }

    fn resolve_binding_owner<'a>(&'a self, name: &str) -> Option<(&'a Package, &'a BindingDecl)> {
        if let Some((prefix, rest)) = name.split_once("::") {
            if prefix == self.key {
                if let Some(b) = self.bindings.iter().find(|b| b.name == rest) {
                    return Some((self, b));
                }
            }
            for (_, dep) in &self.imports {
                if let Some(found) = dep.resolve_binding_owner(name) {
                    return Some(found);
                }
            }
            return None;
        }
        if let Some((binding, rest)) = name.split_once('.') {
            if let Some((_, dep)) = self.imports.iter().find(|(b, _)| b == binding) {
                return dep.resolve_binding_owner(rest);
            }
            return None;
        }
        if let Some(b) = self.bindings.iter().find(|b| b.name == name) {
            return Some((self, b));
        }
        for (local, dep, original) in &self.imported_bindings {
            if local == name {
                if let Some(found) = dep.resolve_binding_owner(original) {
                    return Some(found);
                }
            }
        }
        for (_, dep) in &self.imports {
            if let Some(found) = dep.resolve_binding_owner(name) {
                return Some(found);
            }
        }
        None
    }

    pub fn find_binding(&self, name: &str) -> Option<&BindingDecl> {
        self.resolve_binding_owner(name).map(|(_, b)| b)
    }
    pub fn find_binding_owner<'a>(&'a self, name: &str) -> Option<(&'a Package, &'a BindingDecl)> {
        self.resolve_binding_owner(name)
    }

    pub fn find_fn(&self, name: &str) -> Option<&FnDecl> {
        self.resolve_fn_owner(name).map(|(_, f)| f)
    }
    pub fn find_fn_owner<'a>(&'a self, name: &str) -> Option<(&'a Package, &'a FnDecl)> {
        self.resolve_fn_owner(name)
    }
    pub fn find_struct(&self, name: &str) -> Option<&StructDecl> {
        self.resolve_struct_owner(name).map(|(_, s)| s)
    }
    pub fn find_struct_owner<'a>(&'a self, name: &str) -> Option<(&'a Package, &'a StructDecl)> {
        self.resolve_struct_owner(name)
    }
    pub fn find_enum(&self, name: &str) -> Option<&EnumDecl> {
        self.resolve_enum_owner(name).map(|(_, e)| e)
    }
    pub fn find_enum_owner<'a>(&'a self, name: &str) -> Option<(&'a Package, &'a EnumDecl)> {
        self.resolve_enum_owner(name)
    }
    pub fn find_refine(&self, name: &str) -> Option<&RefineDecl> {
        self.resolve_refine_owner(name).map(|(_, r)| r)
    }
    pub fn find_refine_owner<'a>(&'a self, name: &str) -> Option<(&'a Package, &'a RefineDecl)> {
        self.resolve_refine_owner(name)
    }

    pub fn enum_tag(&self, name: &str) -> Option<String> {
        self.resolve_enum_owner(name)
            .map(|(pkg, decl)| pkg.canonical_name(&decl.name))
    }
    pub fn struct_tag(&self, name: &str) -> Option<String> {
        self.resolve_struct_owner(name)
            .map(|(pkg, decl)| pkg.canonical_name(&decl.name))
    }
}
