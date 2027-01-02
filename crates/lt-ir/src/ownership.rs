//! Conservative intra-procedural ownership analysis.
//!
//! Language-level collections are persistent values: `x = x.push(v)` returns a
//! new collection. When `x` is a mutable local that provably owns its
//! collection at that point (it was freshly created, or is the result of a
//! fresh-producing operation, and no read has created an alias since), the
//! operation can mutate in place instead of copying. Rewriting those
//! statements to the `*Mut` builtins is invisible to the program: the old
//! value is unreachable.
//!
//! The analysis is deliberately conservative:
//!
//! * Only mutable locals declared once in the function (`:=`), never
//!   parameters, pattern bindings, `for` bindings, or nested/lambda locals.
//! * Only a single-level statement `x = x.op(args)` where `args` mention
//!   neither `x` nor any branch/lambda.
//! * Fresh producers are literals, `map.empty`/`set.empty`, `map.from`,
//!   package-binding reads (which emit a copy), and pure collection builtins
//!   that always return a new collection.
//! * Any other read of `x` (including through a closure) makes `x` non-fresh;
//!   branches join by intersection; loops iterate to a must-fresh fixed point.
//! * Function calls, fields, options/results payloads and propagated `?`
//!   values are treated as possibly aliased.
//! * Lambda bodies are not rewritten; reads inside them invalidate outer
//!   locals.

use std::collections::HashSet;

use lt_hir::Ty;

use crate::ir::{Builtin, IrBlock, IrElse, IrExpr, IrLambdaBody, IrPattern, IrProgram, IrStmt};

/// Rewrite safe `x = x.push`. / `insert` / `remove` statements in place.
pub fn apply_ownership(program: &mut IrProgram) {
    for module in &mut program.modules {
        for function in &mut module.functions {
            let params: HashSet<String> = function.params.iter().map(|p| p.name.clone()).collect();
            analyze_body(&mut function.body, &params);
        }
        for test in &mut module.tests {
            analyze_body(&mut test.body, &HashSet::new());
        }
    }
}

fn analyze_body(block: &mut IrBlock, params: &HashSet<String>) {
    let eligible = eligible_locals(block, params);
    if eligible.is_empty() {
        return;
    }
    let mut analyzer = Analyzer {
        eligible: &eligible,
        state: HashSet::new(),
        allow_mut: true,
    };
    analyzer.block(block);
}

#[derive(Default)]
struct Decls {
    mutable: HashSet<String>,
    duplicated: HashSet<String>,
    other: HashSet<String>,
}

fn eligible_locals(block: &IrBlock, params: &HashSet<String>) -> HashSet<String> {
    let mut decls = Decls::default();
    collect_decls_block(block, &mut decls);
    decls
        .mutable
        .into_iter()
        .filter(|name| {
            !params.contains(name)
                && !decls.other.contains(name)
                && !decls.duplicated.contains(name)
        })
        .collect()
}

fn collect_decls_block(block: &IrBlock, decls: &mut Decls) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let {
                name,
                mutable,
                value,
                ..
            } => {
                if *mutable {
                    if !decls.mutable.insert(name.clone()) {
                        decls.duplicated.insert(name.clone());
                    }
                } else {
                    decls.other.insert(name.clone());
                }
                collect_decls_expr(value, decls);
            }
            IrStmt::Assign { value, .. } | IrStmt::Return(Some(value)) | IrStmt::Expr(value) => {
                collect_decls_expr(value, decls)
            }
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For {
                var, iter, body, ..
            } => {
                decls.other.insert(var.clone());
                collect_decls_expr(iter, decls);
                collect_decls_block(body, decls);
            }
            IrStmt::While { cond, body } => {
                collect_decls_expr(cond, decls);
                collect_decls_block(body, decls);
            }
        }
    }
}

fn collect_decls_expr(expr: &IrExpr, decls: &mut Decls) {
    match expr {
        IrExpr::Lambda { .. } => {}
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            collect_decls_expr(cond, decls);
            collect_decls_block(then_block, decls);
            match else_branch {
                Some(IrElse::Block(block)) => collect_decls_block(block, decls),
                Some(IrElse::If(expr)) => collect_decls_expr(expr, decls),
                None => {}
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            collect_decls_expr(scrutinee, decls);
            for arm in arms {
                collect_pattern_names(&arm.pattern, &mut decls.other);
                if let Some(guard) = &arm.guard {
                    collect_decls_expr(guard, decls);
                }
                collect_decls_block(&arm.body, decls);
            }
        }
        other => each_child_expr(other, &mut |child| collect_decls_expr(child, decls)),
    }
}

fn collect_pattern_names(pattern: &IrPattern, out: &mut HashSet<String>) {
    match pattern {
        IrPattern::Wildcard => {}
        IrPattern::Binding { name, .. } => {
            out.insert(name.clone());
        }
        IrPattern::Struct { fields, .. } => {
            for (_, _, pattern) in fields {
                collect_pattern_names(pattern, out);
            }
        }
        IrPattern::Variant { args, .. } => {
            for pattern in args {
                collect_pattern_names(pattern, out);
            }
        }
        IrPattern::Literal { .. } => {}
    }
}

struct Analyzer<'a> {
    eligible: &'a HashSet<String>,
    state: HashSet<String>,
    allow_mut: bool,
}

impl Analyzer<'_> {
    fn block(&mut self, block: &mut IrBlock) {
        for stmt in &mut block.stmts {
            self.stmt(stmt);
        }
    }

    fn stmt(&mut self, stmt: &mut IrStmt) {
        match stmt {
            IrStmt::Let {
                name,
                mutable,
                value,
                ..
            } => {
                let fresh = fresh_expr(value);
                self.expr(value);
                if self.eligible.contains(name) {
                    if *mutable && fresh {
                        self.state.insert(name.clone());
                    } else {
                        self.state.remove(name);
                    }
                }
            }
            IrStmt::Assign { name, value } => {
                if self.try_rewrite(name, value) {
                    return;
                }
                let fresh = fresh_expr(value);
                self.expr(value);
                if self.eligible.contains(name) {
                    if fresh {
                        self.state.insert(name.clone());
                    } else {
                        self.state.remove(name);
                    }
                }
            }
            IrStmt::Return(Some(value)) | IrStmt::Expr(value) => self.expr(value),
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
            IrStmt::While { cond, body } => {
                self.expr(cond);
                self.loop_body(body);
            }
            IrStmt::For {
                var, iter, body, ..
            } => {
                self.expr(iter);
                let shadowed = self.state.remove(var);
                self.loop_body(body);
                self.state.remove(var);
                if shadowed && self.eligible.contains(var) {
                    // `var` shadowed an eligible local; stay conservative.
                    self.state.remove(var);
                }
            }
        }
    }

    /// Rewrite `x = x.op(args)` when `x` is a fresh, uniquely owned local.
    fn try_rewrite(&mut self, name: &str, value: &mut IrExpr) -> bool {
        if !self.allow_mut || !self.eligible.contains(name) || !self.state.contains(name) {
            return false;
        }
        let replacement = match value {
            IrExpr::Builtin { kind, .. } => match kind {
                Builtin::ListPush => Some(Builtin::ListPushMut),
                Builtin::MapInsert => Some(Builtin::MapInsertMut),
                Builtin::MapRemove => Some(Builtin::MapRemoveMut),
                Builtin::DictInsert => Some(Builtin::DictInsertMut),
                Builtin::DictRemove => Some(Builtin::DictRemoveMut),
                _ => None,
            },
            _ => None,
        };
        let Some(replacement) = replacement else {
            return false;
        };
        // Replace only when the receiver is exactly `Var(name)`, the receiver
        // type is the matching collection, and every argument is simple and
        // does not touch `name`.
        let IrExpr::Builtin {
            kind,
            receiver,
            args,
            ..
        } = value
        else {
            return false;
        };
        let IrExpr::Var(receiver_name) = receiver.as_ref() else {
            return false;
        };
        if receiver_name != name {
            return false;
        }
        if args
            .iter()
            .any(|arg| mentions_var(arg, name) || has_nested_exec(arg))
        {
            return false;
        }
        // Evaluate arguments (their reads invalidate other locals), then swap
        // the builtin. `name` is not read by the receiver: ownership moves in.
        for arg in args.iter_mut() {
            self.expr(arg);
        }
        *kind = replacement;
        true
    }

    /// Analyze a loop body to a must-fresh fixed point, then replay it once for
    /// rewriting with the fixed-point state at the loop head.
    fn loop_body(&mut self, body: &mut IrBlock) {
        let entry = self.state.clone();
        let saved_allow = self.allow_mut;
        self.allow_mut = false;
        let mut head = entry.clone();
        let limit = self.eligible.len() + 4;
        for _ in 0..limit {
            self.state = head.clone();
            self.block(body);
            let out = std::mem::take(&mut self.state);
            let next: HashSet<String> = entry.intersection(&out).cloned().collect();
            if next == head {
                break;
            }
            // Keep the loop head monotone (must-fresh only shrinks).
            let intersection: HashSet<String> = head.intersection(&next).cloned().collect();
            if intersection == head {
                head = next.intersection(&entry).cloned().collect();
                break;
            }
            head = intersection;
        }
        self.allow_mut = saved_allow;
        self.state = head.clone();
        self.block(body);
        self.state = head;
    }

    fn expr(&mut self, expr: &mut IrExpr) {
        match expr {
            IrExpr::Var(name) => {
                self.state.remove(name);
            }
            IrExpr::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                self.expr(cond);
                let before = self.state.clone();
                self.state = before.clone();
                self.block(then_block);
                let then_state = std::mem::take(&mut self.state);
                let else_state = match else_branch {
                    None => before.clone(),
                    Some(IrElse::Block(block)) => {
                        self.state = before.clone();
                        self.block(block);
                        std::mem::take(&mut self.state)
                    }
                    Some(IrElse::If(expr)) => {
                        self.state = before.clone();
                        self.expr(expr);
                        std::mem::take(&mut self.state)
                    }
                };
                self.state = then_state.intersection(&else_state).cloned().collect();
            }
            IrExpr::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                let before = self.state.clone();
                let mut joined: Option<HashSet<String>> = None;
                for arm in arms.iter_mut() {
                    self.state = before.clone();
                    bind_pattern(&arm.pattern, &mut self.state);
                    if let Some(guard) = &mut arm.guard {
                        self.expr(guard);
                    }
                    self.block(&mut arm.body);
                    let out = std::mem::take(&mut self.state);
                    joined = Some(match joined {
                        None => out,
                        Some(previous) => previous.intersection(&out).cloned().collect(),
                    });
                }
                let mut out = joined.unwrap_or_else(|| before.clone());
                out = out.intersection(&before).cloned().collect();
                self.state = out;
            }
            IrExpr::Lambda { body, .. } => {
                let mut used = HashSet::new();
                match body {
                    IrLambdaBody::Expr(expr) => collect_vars_expr(expr, &mut used),
                    IrLambdaBody::Block(block) => collect_vars_block(block, &mut used),
                }
                for name in used {
                    self.state.remove(&name);
                }
            }
            other => each_child_expr_mut(other, &mut |child| self.expr(child)),
        }
    }
}

fn bind_pattern(pattern: &IrPattern, state: &mut HashSet<String>) {
    let mut names = HashSet::new();
    collect_pattern_names(pattern, &mut names);
    for name in names {
        state.remove(&name);
    }
}

fn collection_ty(ty: &Ty) -> bool {
    matches!(ty, Ty::List(_) | Ty::Map(_, _) | Ty::Dict(_) | Ty::Set(_))
}

/// Whether an expression always produces a freshly owned collection value
/// (shallow ownership of the collection's own storage).
fn fresh_expr(expr: &IrExpr) -> bool {
    match expr {
        IrExpr::List { ty, .. } => matches!(ty, Ty::List(_)),
        IrExpr::DictLit { ty, .. } => matches!(ty, Ty::Dict(_)),
        IrExpr::EmptyCollection { ty } => collection_ty(ty),
        IrExpr::MapFrom { ty, .. } => matches!(ty, Ty::Map(_, _)),
        // Generated code copies package bindings (or constructs them per call),
        // so the read is a fresh value.
        IrExpr::BindingRef { ty, .. } => collection_ty(ty),
        IrExpr::Builtin { kind, ty, .. } => fresh_builtin(kind) && collection_ty(ty),
        _ => false,
    }
}

fn fresh_builtin(kind: &Builtin) -> bool {
    matches!(
        kind,
        Builtin::ListPush
            | Builtin::ListMap
            | Builtin::ListFilter
            | Builtin::ListSort
            | Builtin::ListSortBy
            | Builtin::ListReverse
            | Builtin::ListEnumerate
            | Builtin::ListZip
            | Builtin::ListConcat
            | Builtin::ListSlice
            | Builtin::ListTake
            | Builtin::ListDrop
            | Builtin::ListFlatMap
            | Builtin::ListUnique
            | Builtin::StrSplit
            | Builtin::StrChars
            | Builtin::TextChars
            | Builtin::SetItems
            | Builtin::MapEntries
            | Builtin::DictEntries
            | Builtin::MapKeys
            | Builtin::MapValues
            | Builtin::DictKeys
            | Builtin::DictValues
            | Builtin::MapInsert
            | Builtin::MapRemove
            | Builtin::DictInsert
            | Builtin::DictRemove
            | Builtin::SetInsert
            | Builtin::SetRemove
            | Builtin::SetUnion
            | Builtin::SetIntersect
            | Builtin::SetDifference
    )
}

fn expr_mentions(expr: &IrExpr, name: &str) -> bool {
    let mut found = false;
    visit_expr(expr, &mut |node| {
        if let IrExpr::Var(var) = node {
            if var == name {
                found = true;
            }
        }
    });
    found
}

fn mentions_var(expr: &IrExpr, name: &str) -> bool {
    expr_mentions(expr, name)
}

fn has_nested_exec(expr: &IrExpr) -> bool {
    let mut found = false;
    visit_expr(expr, &mut |node| {
        if matches!(
            node,
            IrExpr::If { .. } | IrExpr::Match { .. } | IrExpr::Lambda { .. }
        ) {
            found = true;
        }
    });
    found
}

fn collect_vars_expr(expr: &IrExpr, out: &mut HashSet<String>) {
    visit_expr(expr, &mut |node| {
        if let IrExpr::Var(name) = node {
            out.insert(name.clone());
        }
    });
}

fn collect_vars_block(block: &IrBlock, out: &mut HashSet<String>) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { value, .. }
            | IrStmt::Assign { value, .. }
            | IrStmt::Return(Some(value))
            | IrStmt::Expr(value) => collect_vars_expr(value, out),
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For { iter, body, .. } => {
                collect_vars_expr(iter, out);
                collect_vars_block(body, out);
            }
            IrStmt::While { cond, body } => {
                collect_vars_expr(cond, out);
                collect_vars_block(body, out);
            }
        }
    }
}

fn visit_block<F: FnMut(&IrExpr)>(block: &IrBlock, f: &mut F) {
    for stmt in &block.stmts {
        match stmt {
            IrStmt::Let { value, .. }
            | IrStmt::Assign { value, .. }
            | IrStmt::Return(Some(value))
            | IrStmt::Expr(value) => visit_expr(value, f),
            IrStmt::Return(None) | IrStmt::Break | IrStmt::Continue => {}
            IrStmt::For { iter, body, .. } => {
                visit_expr(iter, f);
                visit_block(body, f);
            }
            IrStmt::While { cond, body } => {
                visit_expr(cond, f);
                visit_block(body, f);
            }
        }
    }
}

fn visit_expr<F: FnMut(&IrExpr)>(expr: &IrExpr, f: &mut F) {
    f(expr);
    match expr {
        IrExpr::Int(_)
        | IrExpr::FixedInt { .. }
        | IrExpr::Decimal(_)
        | IrExpr::DecimalFixed { .. }
        | IrExpr::Str { .. }
        | IrExpr::Bytes { .. }
        | IrExpr::Bool(_)
        | IrExpr::EmptyCollection { .. }
        | IrExpr::Var(_)
        | IrExpr::BindingRef { .. }
        | IrExpr::FnRef { .. } => {}
        IrExpr::List { items, .. } => {
            for item in items {
                visit_expr(item, f);
            }
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                visit_expr(key, f);
                visit_expr(value, f);
            }
        }
        IrExpr::OrdCmp { left, right, .. } => {
            visit_expr(left, f);
            visit_expr(right, f);
        }
        IrExpr::CallValue { callee, args, .. } => {
            visit_expr(callee, f);
            for arg in args {
                visit_expr(arg, f);
            }
        }
        IrExpr::MapFrom { entries, .. } => visit_expr(entries, f),
        IrExpr::Json { args, .. } => {
            for arg in args {
                visit_expr(arg, f);
            }
        }
        IrExpr::Field { base, .. } => visit_expr(base, f),
        IrExpr::Upcast { value, .. }
        | IrExpr::WrapFnPtr { value, .. }
        | IrExpr::ToStr { value, .. }
        | IrExpr::Try { value, .. }
        | IrExpr::Print { value } => visit_expr(value, f),
        IrExpr::StructNew { args, .. } => {
            for (_, arg) in args {
                visit_expr(arg, f);
            }
        }
        IrExpr::NewVariant { args, .. } => {
            for arg in args {
                visit_expr(arg, f);
            }
        }
        IrExpr::FnCall { args, .. } => {
            for arg in args {
                visit_expr(arg, f);
            }
        }
        IrExpr::Builtin { receiver, args, .. } => {
            visit_expr(receiver, f);
            for arg in args {
                visit_expr(arg, f);
            }
        }
        IrExpr::Expect { args, .. } => {
            for arg in args {
                visit_expr(arg, f);
            }
        }
        IrExpr::Template { exprs, .. } => {
            for expr in exprs {
                visit_expr(expr, f);
            }
        }
        IrExpr::If {
            cond,
            then_block,
            else_branch,
            ..
        } => {
            visit_expr(cond, f);
            visit_block(then_block, f);
            match else_branch {
                Some(IrElse::Block(block)) => visit_block(block, f),
                Some(IrElse::If(expr)) => visit_expr(expr, f),
                None => {}
            }
        }
        IrExpr::Match {
            scrutinee, arms, ..
        } => {
            visit_expr(scrutinee, f);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    visit_expr(guard, f);
                }
                visit_block(&arm.body, f);
            }
        }
        IrExpr::Bin { lhs, rhs, .. } => {
            visit_expr(lhs, f);
            visit_expr(rhs, f);
        }
        IrExpr::Un { value, .. } => visit_expr(value, f),
        IrExpr::Lambda { body, .. } => match body {
            IrLambdaBody::Expr(expr) => visit_expr(expr, f),
            IrLambdaBody::Block(block) => visit_block(block, f),
        },
    }
}

fn each_child_expr(expr: &IrExpr, f: &mut dyn FnMut(&IrExpr)) {
    match expr {
        IrExpr::List { items, .. } => {
            for item in items {
                f(item);
            }
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                f(key);
                f(value);
            }
        }
        IrExpr::OrdCmp { left, right, .. } => {
            f(left);
            f(right);
        }
        IrExpr::CallValue { callee, args, .. } => {
            f(callee);
            for arg in args {
                f(arg);
            }
        }
        IrExpr::MapFrom { entries, .. } => f(entries),
        IrExpr::Json { args, .. } => {
            for arg in args {
                f(arg);
            }
        }
        IrExpr::Field { base, .. } => f(base),
        IrExpr::Upcast { value, .. }
        | IrExpr::WrapFnPtr { value, .. }
        | IrExpr::ToStr { value, .. }
        | IrExpr::Try { value, .. }
        | IrExpr::Print { value } => f(value),
        IrExpr::StructNew { args, .. } => {
            for (_, arg) in args {
                f(arg);
            }
        }
        IrExpr::NewVariant { args, .. } | IrExpr::FnCall { args, .. } => {
            for arg in args {
                f(arg);
            }
        }
        IrExpr::Builtin { receiver, args, .. } => {
            f(receiver);
            for arg in args {
                f(arg);
            }
        }
        IrExpr::Expect { args, .. } => {
            for arg in args {
                f(arg);
            }
        }
        IrExpr::Template { exprs, .. } => {
            for expr in exprs {
                f(expr);
            }
        }
        IrExpr::Bin { lhs, rhs, .. } => {
            f(lhs);
            f(rhs);
        }
        IrExpr::Un { value, .. } => f(value),
        IrExpr::Lambda { body, .. } => match body {
            IrLambdaBody::Expr(expr) => f(expr),
            IrLambdaBody::Block(block) => visit_block(block, &mut |node| f(node)),
        },
        IrExpr::If { .. }
        | IrExpr::Match { .. }
        | IrExpr::Int(_)
        | IrExpr::FixedInt { .. }
        | IrExpr::Decimal(_)
        | IrExpr::DecimalFixed { .. }
        | IrExpr::Str { .. }
        | IrExpr::Bytes { .. }
        | IrExpr::Bool(_)
        | IrExpr::EmptyCollection { .. }
        | IrExpr::Var(_)
        | IrExpr::BindingRef { .. }
        | IrExpr::FnRef { .. } => {}
    }
}

fn each_child_expr_mut(expr: &mut IrExpr, f: &mut dyn FnMut(&mut IrExpr)) {
    match expr {
        IrExpr::List { items, .. } => {
            for item in items {
                f(item);
            }
        }
        IrExpr::DictLit { entries, .. } => {
            for (key, value) in entries {
                f(key);
                f(value);
            }
        }
        IrExpr::OrdCmp { left, right, .. } => {
            f(left);
            f(right);
        }
        IrExpr::CallValue { callee, args, .. } => {
            f(callee);
            for arg in args {
                f(arg);
            }
        }
        IrExpr::MapFrom { entries, .. } => f(entries),
        IrExpr::Json { args, .. } => {
            for arg in args {
                f(arg);
            }
        }
        IrExpr::Field { base, .. } => f(base),
        IrExpr::Upcast { value, .. }
        | IrExpr::WrapFnPtr { value, .. }
        | IrExpr::ToStr { value, .. }
        | IrExpr::Try { value, .. }
        | IrExpr::Print { value } => f(value),
        IrExpr::StructNew { args, .. } => {
            for (_, arg) in args {
                f(arg);
            }
        }
        IrExpr::NewVariant { args, .. } | IrExpr::FnCall { args, .. } => {
            for arg in args {
                f(arg);
            }
        }
        IrExpr::Builtin { receiver, args, .. } => {
            f(receiver);
            for arg in args {
                f(arg);
            }
        }
        IrExpr::Expect { args, .. } => {
            for arg in args {
                f(arg);
            }
        }
        IrExpr::Template { exprs, .. } => {
            for expr in exprs {
                f(expr);
            }
        }
        IrExpr::Bin { lhs, rhs, .. } => {
            f(lhs);
            f(rhs);
        }
        IrExpr::Un { value, .. } => f(value),
        IrExpr::Lambda { .. }
        | IrExpr::If { .. }
        | IrExpr::Match { .. }
        | IrExpr::Int(_)
        | IrExpr::FixedInt { .. }
        | IrExpr::Decimal(_)
        | IrExpr::DecimalFixed { .. }
        | IrExpr::Str { .. }
        | IrExpr::Bytes { .. }
        | IrExpr::Bool(_)
        | IrExpr::EmptyCollection { .. }
        | IrExpr::Var(_)
        | IrExpr::BindingRef { .. }
        | IrExpr::FnRef { .. } => {}
    }
}
