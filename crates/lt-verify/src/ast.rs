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
    List(Vec<Expr>),
    Record(Vec<(String, Expr)>),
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
pub enum Stmt {
    Let {
        name: String,
        ty: Option<TypeExpr>,
        mutable: bool,
        e: Expr,
    },
    Assign {
        name: String,
        e: Expr,
    },
    Return(Option<Expr>),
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
    pub fields: Vec<(String, TypeExpr)>,
    pub invariant: Option<Expr>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    pub api: bool,
    pub variants: Vec<(String, Vec<TypeExpr>)>,
    pub invariant: Option<Expr>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct RefineDecl {
    pub name: String,
    pub base: TypeExpr,
    pub predicate: Expr,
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
    pub functions: Vec<FnDecl>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
    pub refines: Vec<RefineDecl>,
    pub models: Vec<ModelDecl>,
}

impl Package {
    pub fn find_fn(&self, name: &str) -> Option<&FnDecl> {
        self.functions.iter().find(|f| f.name == name)
    }
    pub fn find_struct(&self, name: &str) -> Option<&StructDecl> {
        self.structs.iter().find(|s| s.name == name)
    }
    pub fn find_enum(&self, name: &str) -> Option<&EnumDecl> {
        self.enums.iter().find(|e| e.name == name)
    }
    pub fn find_refine(&self, name: &str) -> Option<&RefineDecl> {
        self.refines.iter().find(|r| r.name == name)
    }
}
