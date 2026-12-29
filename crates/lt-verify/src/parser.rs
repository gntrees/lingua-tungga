// Recursive-descent parser ported from spikes/verify/src/lang.ts.

use crate::ast::*;
use crate::int::IntLit;
use crate::lexer::{lex, Token, TokenKind};

const BINOPS: [&str; 13] = [
    "||", "&&", "==", "!=", "<", "<=", ">", ">=", "+", "-", "*", "/", "%",
];

fn prec(op: &str) -> Option<u8> {
    Some(match op {
        "||" => 1,
        "&&" => 2,
        "==" | "!=" => 3,
        "<" | "<=" | ">" | ">=" => 4,
        "+" | "-" => 5,
        "*" | "/" | "%" => 6,
        _ => return None,
    })
}

pub struct Parser {
    ts: Vec<Token>,
    i: usize,
}

impl Parser {
    pub fn new(src: &str) -> Result<Self, String> {
        Ok(Parser {
            ts: lex(src)?,
            i: 0,
        })
    }

    fn peek(&self, off: usize) -> &Token {
        let idx = (self.i + off).min(self.ts.len().saturating_sub(1));
        &self.ts[idx]
    }

    fn next(&mut self) -> Token {
        let t = self.ts[self.i.min(self.ts.len() - 1)].clone();
        if self.i < self.ts.len() {
            self.i += 1;
        }
        t
    }

    fn is_p(&self, v: &str, off: usize) -> bool {
        let t = self.peek(off);
        t.kind == TokenKind::Punct && t.v == v
    }

    fn is_id(&self, v: Option<&str>, off: usize) -> bool {
        let t = self.peek(off);
        t.kind == TokenKind::Id && v.map(|x| t.v == x).unwrap_or(true)
    }

    fn eat_p(&mut self, v: &str) -> Result<(), String> {
        if !self.is_p(v, 0) {
            return Err(self.err(&format!("expected '{}'", v)));
        }
        self.i += 1;
        Ok(())
    }

    fn eat_id(&mut self, v: &str) -> Result<(), String> {
        if !self.is_id(Some(v), 0) {
            return Err(self.err(&format!("expected '{}'", v)));
        }
        self.i += 1;
        Ok(())
    }

    fn err(&self, msg: &str) -> String {
        let t = self.peek(0);
        let got = if !t.v.is_empty() { &t.v } else { "eof" };
        format!("line {}: {}, got '{}'", t.line, msg, got)
    }

    fn skip_nl(&mut self) {
        while self.peek(0).kind == TokenKind::Nl {
            self.i += 1;
        }
    }

    pub fn parse_program(&mut self) -> Result<Package, String> {
        self.skip_nl();
        let name_tok = self.next();
        if name_tok.kind != TokenKind::Id {
            return Err(self.err("expected package name"));
        }
        self.eat_p("::")?;
        self.eat_id("package")?;
        self.eat_p("{")?;
        let mut pkg = Package {
            name: name_tok.v.clone(),
            functions: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            refines: Vec::new(),
            models: Vec::new(),
        };
        loop {
            self.skip_nl();
            if self.is_p("}", 0) {
                self.i += 1;
                break;
            }
            if self.peek(0).kind == TokenKind::Eof {
                return Err(self.err("unterminated package"));
            }
            self.parse_item(&mut pkg)?;
        }
        self.skip_nl();
        if self.peek(0).kind != TokenKind::Eof {
            return Err(self.err("trailing tokens after package"));
        }
        Ok(pkg)
    }

    fn parse_item(&mut self, pkg: &mut Package) -> Result<(), String> {
        let mut api = false;
        let mut exported = false;
        loop {
            if self.is_id(Some("export"), 0) {
                exported = true;
                self.i += 1;
            } else if self.is_id(Some("api"), 0) {
                api = true;
                self.i += 1;
            } else {
                break;
            }
        }
        let name_tok = self.next();
        if name_tok.kind != TokenKind::Id {
            return Err(self.err("expected declaration name"));
        }
        let name = name_tok.v.clone();
        let line = name_tok.line;
        self.eat_p("::")?;
        if self.is_id(Some("struct"), 0) {
            self.i += 1;
            pkg.structs.push(self.parse_struct(&name, api, line)?);
            return Ok(());
        }
        if self.is_id(Some("enum"), 0) {
            self.i += 1;
            pkg.enums.push(self.parse_enum(&name, api, line)?);
            return Ok(());
        }
        if self.is_id(Some("refine"), 0) {
            self.i += 1;
            let base = self.parse_type()?;
            self.eat_id("where")?;
            let predicate = self.parse_expr(0)?;
            pkg.refines.push(RefineDecl {
                name,
                base,
                predicate,
                line,
            });
            return Ok(());
        }
        if self.is_id(Some("verify"), 0) && self.is_p(".", 1) && self.is_id(Some("model"), 2) {
            self.i += 3;
            pkg.models.push(self.parse_model(&name, line)?);
            return Ok(());
        }
        let mut ghost = false;
        if self.is_id(Some("spec"), 0) {
            self.i += 1;
            ghost = true;
        }
        if !self.is_p("(", 0) {
            return Err(self.err("expected procedure or declaration form"));
        }
        let f = self.parse_fn(&name, api, exported, ghost, line)?;
        pkg.functions.push(f);
        Ok(())
    }

    fn parse_fn(
        &mut self,
        name: &str,
        api: bool,
        exported: bool,
        ghost: bool,
        line: usize,
    ) -> Result<FnDecl, String> {
        self.eat_p("(")?;
        let mut params: Vec<(String, TypeExpr)> = Vec::new();
        self.skip_nl();
        while !self.is_p(")", 0) {
            let n = self.next();
            if n.kind != TokenKind::Id {
                return Err(self.err("expected parameter name"));
            }
            self.eat_p(":")?;
            let ty = self.parse_type()?;
            params.push((n.v.clone(), ty));
            self.skip_nl();
            if self.is_p(",", 0) {
                self.i += 1;
                self.skip_nl();
            } else {
                break;
            }
        }
        self.eat_p(")")?;
        let mut ret = None;
        if self.is_p("->", 0) {
            self.i += 1;
            ret = Some(self.parse_type()?);
        }
        let mut clauses: Vec<Clause> = Vec::new();
        let mut decreases = None;
        loop {
            self.skip_nl();
            if self.is_id(Some("requires"), 0)
                || self.is_id(Some("ensures"), 0)
                || self.is_id(Some("assume"), 0)
                || self.is_id(Some("decreases"), 0)
            {
                let kw = self.next().v;
                let e = self.parse_expr(0)?;
                if kw == "decreases" {
                    decreases = Some(e);
                } else {
                    let kind = match kw.as_str() {
                        "requires" => ClauseKind::Requires,
                        "ensures" => ClauseKind::Ensures,
                        "assume" => ClauseKind::Assume,
                        _ => unreachable!(),
                    };
                    let clause_line = self.peek(0).line;
                    clauses.push(Clause {
                        kind,
                        e,
                        line: clause_line,
                    });
                }
            } else {
                break;
            }
        }
        self.skip_nl();
        let body = self.parse_block()?;
        Ok(FnDecl {
            name: name.to_string(),
            api,
            exported,
            ghost,
            params,
            ret,
            clauses,
            decreases,
            body,
            line,
        })
    }

    fn parse_struct(&mut self, name: &str, api: bool, line: usize) -> Result<StructDecl, String> {
        self.eat_p("{")?;
        let mut fields: Vec<(String, TypeExpr)> = Vec::new();
        loop {
            self.skip_nl();
            if self.is_p("}", 0) {
                self.i += 1;
                break;
            }
            let n = self.next();
            if n.kind != TokenKind::Id {
                return Err(self.err("expected field name"));
            }
            self.eat_p(":")?;
            let ty = self.parse_type()?;
            fields.push((n.v.clone(), ty));
        }
        let mut invariant = None;
        let save = self.i;
        self.skip_nl();
        if self.is_id(Some("invariant"), 0) {
            self.i += 1;
            invariant = Some(self.parse_expr(0)?);
        } else {
            self.i = save;
        }
        Ok(StructDecl {
            name: name.to_string(),
            api,
            fields,
            invariant,
            line,
        })
    }

    fn parse_enum(&mut self, name: &str, api: bool, line: usize) -> Result<EnumDecl, String> {
        self.eat_p("{")?;
        let mut variants: Vec<(String, Vec<TypeExpr>)> = Vec::new();
        loop {
            self.skip_nl();
            if self.is_p("}", 0) {
                self.i += 1;
                break;
            }
            let n = self.next();
            if n.kind != TokenKind::Id {
                return Err(self.err("expected variant name"));
            }
            let mut payload: Vec<TypeExpr> = Vec::new();
            if self.is_p("(", 0) {
                self.i += 1;
                self.skip_nl();
                while !self.is_p(")", 0) {
                    payload.push(self.parse_type()?);
                    self.skip_nl();
                    if self.is_p(",", 0) {
                        self.i += 1;
                        self.skip_nl();
                    } else {
                        break;
                    }
                }
                self.eat_p(")")?;
            }
            variants.push((n.v.clone(), payload));
            self.skip_nl();
            if self.is_p(",", 0) {
                self.i += 1;
            }
        }
        let mut invariant = None;
        let save = self.i;
        self.skip_nl();
        if self.is_id(Some("invariant"), 0) {
            self.i += 1;
            invariant = Some(self.parse_expr(0)?);
        } else {
            self.i = save;
        }
        Ok(EnumDecl {
            name: name.to_string(),
            api,
            variants,
            invariant,
            line,
        })
    }

    fn parse_model(&mut self, name: &str, line: usize) -> Result<ModelDecl, String> {
        self.eat_p("{")?;
        let mut state: Option<TypeExpr> = None;
        let mut action: Option<TypeExpr> = None;
        let mut init: Option<Expr> = None;
        let mut actions: Option<Expr> = None;
        let mut step: Option<Expr> = None;
        let mut check: Option<Expr> = None;
        let mut max_states: Option<i64> = None;
        let mut max_depth: Option<i64> = None;
        loop {
            self.skip_nl();
            if self.is_p("}", 0) {
                self.i += 1;
                break;
            }
            let key = self.next();
            if key.kind != TokenKind::Id {
                return Err(self.err("expected model field"));
            }
            self.eat_p(":")?;
            match key.v.as_str() {
                "state" => state = Some(self.parse_type()?),
                "action" => action = Some(self.parse_type()?),
                "init" => init = Some(self.parse_expr(0)?),
                "actions" => actions = Some(self.parse_expr(0)?),
                "step" => step = Some(self.parse_expr(0)?),
                "check" => check = Some(self.parse_expr(0)?),
                "limits" => {
                    let rec = self.parse_expr(0)?;
                    let fields = match rec.kind {
                        ExprKind::Record(fields) => fields,
                        ExprKind::Call { callee, args } => {
                            let is_limits = matches!(
                                &callee.kind,
                                ExprKind::Path(parts) if parts.len() == 1 && parts[0] == "Limits"
                            );
                            if !is_limits {
                                return Err(self.err("limits must be a record or Limits(...)"));
                            }
                            let mut fields = Vec::new();
                            for a in args {
                                let Some(name) = a.name else {
                                    return Err(self.err("Limits fields must be named"));
                                };
                                fields.push((name, a.e));
                            }
                            fields
                        }
                        _ => return Err(self.err("limits must be a record or Limits(...)")),
                    };
                    for (k, e) in fields {
                        let num = match e.kind {
                            ExprKind::Num(n) => n
                                .to_i64()
                                .ok_or_else(|| self.err("limit value out of range"))?,
                            _ => return Err(self.err("limit value must be a number")),
                        };
                        if k == "max_states" {
                            max_states = Some(num);
                        } else if k == "max_depth" {
                            max_depth = Some(num);
                        }
                    }
                }
                other => return Err(self.err(&format!("unknown model field '{}'", other))),
            }
        }
        match (state, action, init, actions, step, check) {
            (Some(state), Some(action), Some(init), Some(actions), Some(step), Some(check)) => {
                Ok(ModelDecl {
                    name: name.to_string(),
                    state,
                    action,
                    init,
                    actions,
                    step,
                    check,
                    max_states,
                    max_depth,
                    line,
                })
            }
            _ => Err(self.err("model requires state, action, init, actions, step, check")),
        }
    }

    fn parse_type(&mut self) -> Result<TypeExpr, String> {
        let n = self.next();
        if n.kind != TokenKind::Id {
            return Err(self.err("expected type"));
        }
        let mut name = n.v.clone();
        if self.is_p(".", 0) {
            self.i += 1;
            let sub = self.next();
            if sub.kind != TokenKind::Id {
                return Err(self.err("expected type path segment"));
            }
            name.push('.');
            name.push_str(&sub.v);
        }
        let mut args: Vec<TypeExpr> = Vec::new();
        if self.is_p("<", 0) {
            self.i += 1;
            self.skip_nl();
            while !self.is_p(">", 0) {
                args.push(self.parse_type()?);
                self.skip_nl();
                if self.is_p(",", 0) {
                    self.i += 1;
                    self.skip_nl();
                } else {
                    break;
                }
            }
            self.eat_p(">")?;
        }
        if self.is_p("?", 0) {
            self.i += 1;
            return Ok(TypeExpr {
                name: "Option".to_string(),
                args: vec![TypeExpr { name, args }],
            });
        }
        Ok(TypeExpr { name, args })
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, String> {
        self.eat_p("{")?;
        let mut out = Vec::new();
        loop {
            self.skip_nl();
            if self.is_p("}", 0) {
                self.i += 1;
                break;
            }
            if self.peek(0).kind == TokenKind::Eof {
                return Err(self.err("unterminated block"));
            }
            out.push(self.parse_stmt()?);
            self.skip_nl();
        }
        Ok(out)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, String> {
        let t = self.peek(0).clone();
        if self.is_id(Some("if"), 0) {
            self.i += 1;
            let cond = self.parse_expr(0)?;
            self.skip_nl();
            let then_body = self.parse_block()?;
            let mut else_body = None;
            let save = self.i;
            self.skip_nl();
            if self.is_id(Some("else"), 0) {
                self.i += 1;
                if self.is_id(Some("if"), 0) {
                    else_body = Some(vec![self.parse_stmt()?]);
                } else {
                    self.skip_nl();
                    else_body = Some(self.parse_block()?);
                }
            } else {
                self.i = save;
            }
            return Ok(Stmt::If {
                cond,
                then_body,
                else_body,
            });
        }
        if self.is_id(Some("while"), 0) {
            let while_line = t.line;
            self.i += 1;
            let cond = self.parse_expr(0)?;
            let mut invariant = None;
            let mut decreases = None;
            loop {
                if self.is_id(Some("invariant"), 0) {
                    self.i += 1;
                    invariant = Some(self.parse_expr(0)?);
                } else if self.is_id(Some("decreases"), 0) {
                    self.i += 1;
                    decreases = Some(self.parse_expr(0)?);
                } else {
                    break;
                }
            }
            self.skip_nl();
            let body = self.parse_block()?;
            return Ok(Stmt::While {
                cond,
                invariant,
                decreases,
                body,
                line: while_line,
            });
        }
        if self.is_id(Some("return"), 0) {
            self.i += 1;
            if self.peek(0).kind == TokenKind::Nl || self.is_p("}", 0) {
                return Ok(Stmt::Return(None));
            }
            return Ok(Stmt::Return(Some(self.parse_expr(0)?)));
        }
        if self.is_id(Some("assume"), 0) && self.peek(1).kind != TokenKind::Nl && !self.is_p("(", 1)
        {
            self.i += 1;
            return Ok(Stmt::Assume(self.parse_expr(0)?));
        }
        if t.kind == TokenKind::Id {
            let save = self.i;
            self.i += 1;
            let mut ty: Option<TypeExpr> = None;
            if self.is_p(":", 0) {
                self.i += 1;
                ty = Some(self.parse_type()?);
            }
            if self.is_p("::", 0) || self.is_p(":=", 0) {
                let mutable = self.next().v == ":=";
                let e = self.parse_expr(0)?;
                return Ok(Stmt::Let {
                    name: t.v.clone(),
                    ty,
                    mutable,
                    e,
                });
            }
            if self.is_p("=", 0) {
                self.i += 1;
                let e = self.parse_expr(0)?;
                return Ok(Stmt::Assign {
                    name: t.v.clone(),
                    e,
                });
            }
            self.i = save;
        }
        Ok(Stmt::Expr(self.parse_expr(0)?))
    }

    fn parse_expr(&mut self, min_prec: u8) -> Result<Expr, String> {
        let mut left = self.parse_unary()?;
        loop {
            let op_line = self.peek(0).line;
            let op = match self.peek_op() {
                Some(o) => o.to_string(),
                None => break,
            };
            let p = prec(&op).unwrap();
            if p < min_prec {
                break;
            }
            self.i += 1;
            let right = self.parse_expr(p + 1)?;
            left = Expr {
                kind: ExprKind::Bin {
                    op,
                    l: Box::new(left),
                    r: Box::new(right),
                },
                line: op_line,
            };
        }
        Ok(left)
    }

    fn peek_op(&self) -> Option<&str> {
        let t = self.peek(0);
        if t.kind == TokenKind::Punct && BINOPS.contains(&t.v.as_str()) {
            Some(t.v.as_str())
        } else {
            None
        }
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        if self.is_p("!", 0) || self.is_p("-", 0) {
            let tok = self.next();
            let op = tok.v;
            let line = tok.line;
            let e = self.parse_unary()?;
            if op == "-" {
                if let ExprKind::Num(lit) = e.kind {
                    if let Some(nl) = lit.negate() {
                        return Ok(Expr {
                            kind: ExprKind::Num(nl),
                            line,
                        });
                    }
                    return Ok(Expr {
                        kind: ExprKind::Un {
                            op,
                            e: Box::new(Expr {
                                kind: ExprKind::Num(lit),
                                line: e.line,
                            }),
                        },
                        line,
                    });
                }
                return Ok(Expr {
                    kind: ExprKind::Un { op, e: Box::new(e) },
                    line,
                });
            }
            return Ok(Expr {
                kind: ExprKind::Un { op, e: Box::new(e) },
                line,
            });
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut e = self.parse_primary()?;
        loop {
            if self.is_p("(", 0) {
                let call_line = self.peek(0).line;
                let args = self.parse_args()?;
                e = Expr {
                    kind: ExprKind::Call {
                        callee: Box::new(e),
                        args,
                    },
                    line: call_line,
                };
            } else {
                break;
            }
        }
        Ok(e)
    }

    fn parse_args(&mut self) -> Result<Vec<CallArg>, String> {
        self.eat_p("(")?;
        let mut args = Vec::new();
        self.skip_nl();
        while !self.is_p(")", 0) {
            let mut name = None;
            if self.peek(0).kind == TokenKind::Id && self.is_p(":", 1) {
                name = Some(self.next().v);
                self.i += 1;
            }
            let e = self.parse_expr(0)?;
            args.push(CallArg { name, e });
            self.skip_nl();
            if self.is_p(",", 0) {
                self.i += 1;
                self.skip_nl();
            } else {
                break;
            }
        }
        self.eat_p(")")?;
        Ok(args)
    }

    fn parse_lambda_or_paren(&mut self) -> Result<Expr, String> {
        let save = self.i;
        let start_line = self.peek(0).line;
        self.eat_p("(")?;
        let mut params: Vec<String> = Vec::new();
        let mut ok = true;
        self.skip_nl();
        if !self.is_p(")", 0) {
            loop {
                if self.peek(0).kind != TokenKind::Id {
                    ok = false;
                    break;
                }
                params.push(self.next().v);
                if self.is_p(":", 0) {
                    self.i += 1;
                    if self.parse_type().is_err() {
                        ok = false;
                        break;
                    }
                }
                self.skip_nl();
                if self.is_p(",", 0) {
                    self.i += 1;
                    self.skip_nl();
                    continue;
                }
                break;
            }
        }
        if ok && self.is_p(")", 0) && (self.is_p("=>", 1) || self.is_p("->", 1)) {
            self.i += 1;
            self.i += 1;
            self.skip_nl();
            let body = if self.is_p("{", 0) {
                LambdaBody::Block(self.parse_block()?)
            } else {
                LambdaBody::Expr(Box::new(self.parse_expr(0)?))
            };
            return Ok(Expr {
                kind: ExprKind::Lambda { params, body },
                line: start_line,
            });
        }
        self.i = save;
        self.eat_p("(")?;
        self.skip_nl();
        let e = self.parse_expr(0)?;
        self.skip_nl();
        self.eat_p(")")?;
        Ok(e)
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        let t = self.peek(0).clone();
        if t.kind == TokenKind::Num {
            self.i += 1;
            let v =
                IntLit::parse_decimal(&t.v).ok_or_else(|| self.err("invalid number literal"))?;
            return Ok(Expr {
                kind: ExprKind::Num(v),
                line: t.line,
            });
        }
        if t.kind == TokenKind::Str {
            self.i += 1;
            return Ok(Expr {
                kind: ExprKind::Str(t.v.clone()),
                line: t.line,
            });
        }
        if self.is_p("(", 0) {
            return self.parse_lambda_or_paren();
        }
        if self.is_p("[", 0) {
            self.i += 1;
            let mut items = Vec::new();
            self.skip_nl();
            while !self.is_p("]", 0) {
                items.push(self.parse_expr(0)?);
                self.skip_nl();
                if self.is_p(",", 0) {
                    self.i += 1;
                    self.skip_nl();
                } else {
                    break;
                }
            }
            self.eat_p("]")?;
            return Ok(Expr {
                kind: ExprKind::List(items),
                line: t.line,
            });
        }
        if self.is_p("{", 0) {
            self.i += 1;
            let mut fields = Vec::new();
            self.skip_nl();
            while !self.is_p("}", 0) {
                let k = self.next();
                if k.kind != TokenKind::Id {
                    return Err(self.err("expected record field"));
                }
                self.eat_p(":")?;
                fields.push((k.v, self.parse_expr(0)?));
                self.skip_nl();
                if self.is_p(",", 0) {
                    self.i += 1;
                    self.skip_nl();
                }
            }
            self.eat_p("}")?;
            return Ok(Expr {
                kind: ExprKind::Record(fields),
                line: t.line,
            });
        }
        if self.is_id(Some("if"), 0) {
            self.i += 1;
            let cond = self.parse_expr(0)?;
            self.skip_nl();
            let then_body = self.parse_block()?;
            let mut else_body = None;
            let save = self.i;
            self.skip_nl();
            if self.is_id(Some("else"), 0) {
                self.i += 1;
                self.skip_nl();
                else_body = Some(self.parse_block()?);
            } else {
                self.i = save;
            }
            return Ok(Expr {
                kind: ExprKind::If {
                    cond: Box::new(cond),
                    then_body,
                    else_body,
                },
                line: t.line,
            });
        }
        if t.kind == TokenKind::Id {
            if t.v == "true" || t.v == "false" {
                self.i += 1;
                return Ok(Expr {
                    kind: ExprKind::Bool(t.v == "true"),
                    line: t.line,
                });
            }
            self.i += 1;
            let mut parts = vec![t.v.clone()];
            while self.is_p(".", 0) && self.peek(1).kind == TokenKind::Id {
                self.i += 1;
                parts.push(self.next().v);
            }
            return Ok(Expr {
                kind: ExprKind::Path(parts),
                line: t.line,
            });
        }
        Err(self.err("expected expression"))
    }
}

pub fn parse_program(src: &str) -> Result<Package, String> {
    Parser::new(src)?.parse_program()
}
