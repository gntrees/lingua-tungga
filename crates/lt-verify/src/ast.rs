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
    Map(Vec<(Expr, Expr)>),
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
    /// Resolved package imports (`import binding`) as (local binding, package).
    pub imports: Vec<(String, std::rc::Rc<Package>)>,
}

impl Package {
    fn find_dotted_fn(&self, name: &str) -> Option<&FnDecl> {
        if let Some((binding, rest)) = name.split_once('.') {
            if let Some((_, pkg)) = self.imports.iter().find(|(b, _)| b == binding) {
                if let Some(found) = pkg.find_fn(rest) {
                    return Some(found);
                }
            }
            return None;
        }
        None
    }

    fn find_dotted_struct(&self, name: &str) -> Option<&StructDecl> {
        if let Some((binding, rest)) = name.split_once('.') {
            if let Some((_, pkg)) = self.imports.iter().find(|(b, _)| b == binding) {
                if let Some(found) = pkg.find_struct(rest) {
                    return Some(found);
                }
            }
            return None;
        }
        None
    }

    fn find_dotted_enum(&self, name: &str) -> Option<&EnumDecl> {
        if let Some((binding, rest)) = name.split_once('.') {
            if let Some((_, pkg)) = self.imports.iter().find(|(b, _)| b == binding) {
                if let Some(found) = pkg.find_enum(rest) {
                    return Some(found);
                }
            }
            return None;
        }
        None
    }

    fn find_dotted_refine(&self, name: &str) -> Option<&RefineDecl> {
        if let Some((binding, rest)) = name.split_once('.') {
            if let Some((_, pkg)) = self.imports.iter().find(|(b, _)| b == binding) {
                if let Some(found) = pkg.find_refine(rest) {
                    return Some(found);
                }
            }
            return None;
        }
        None
    }

    pub fn find_fn(&self, name: &str) -> Option<&FnDecl> {
        if let Some(f) = self.functions.iter().find(|f| f.name == name) {
            return Some(f);
        }
        if let Some(f) = self.find_dotted_fn(name) {
            return Some(f);
        }
        if !name.contains('.') {
            for (_, pkg) in &self.imports {
                if let Some(f) = pkg.find_fn(name) {
                    return Some(f);
                }
            }
        }
        None
    }
    pub fn find_struct(&self, name: &str) -> Option<&StructDecl> {
        if let Some(s) = self.structs.iter().find(|s| s.name == name) {
            return Some(s);
        }
        if let Some(s) = self.find_dotted_struct(name) {
            return Some(s);
        }
        if !name.contains('.') {
            for (_, pkg) in &self.imports {
                if let Some(s) = pkg.find_struct(name) {
                    return Some(s);
                }
            }
        }
        None
    }
    pub fn find_enum(&self, name: &str) -> Option<&EnumDecl> {
        if let Some(e) = self.enums.iter().find(|e| e.name == name) {
            return Some(e);
        }
        if let Some(e) = self.find_dotted_enum(name) {
            return Some(e);
        }
        if !name.contains('.') {
            for (_, pkg) in &self.imports {
                if let Some(e) = pkg.find_enum(name) {
                    return Some(e);
                }
            }
        }
        None
    }
    pub fn find_refine(&self, name: &str) -> Option<&RefineDecl> {
        if let Some(r) = self.refines.iter().find(|r| r.name == name) {
            return Some(r);
        }
        if let Some(r) = self.find_dotted_refine(name) {
            return Some(r);
        }
        if !name.contains('.') {
            for (_, pkg) in &self.imports {
                if let Some(r) = pkg.find_refine(name) {
                    return Some(r);
                }
            }
        }
        None
    }
}
