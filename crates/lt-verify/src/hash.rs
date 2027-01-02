// Deterministic hashing helpers (SHA-256 implemented in std-only Rust).
// The seed algorithm matches the spike: uint32 LE of SHA-256("file|proc|idx"),
// fed into mulberry32.

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        let mut f = h[5];
        let mut g = h[6];
        let mut hh = h[7];
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

pub fn sha256_hex(data: &[u8]) -> String {
    let bytes = sha256_bytes(data);
    let mut s = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(s, "{:02x}", b);
    }
    s
}

/// Matches spike `specHash`: strip `//` line comments naively, collapse
/// whitespace runs to one space, trim, then SHA-256 hex.
pub fn spec_hash(text: &str) -> String {
    let mut no_comments = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if let Some(pos) = line.find("//") {
            no_comments.push_str(&line[..pos]);
            if line.ends_with('\n') {
                no_comments.push('\n');
            }
        } else {
            no_comments.push_str(line);
        }
    }
    let mut collapsed = String::with_capacity(no_comments.len());
    let mut in_ws = false;
    for ch in no_comments.chars() {
        if ch.is_whitespace() {
            if !in_ws {
                collapsed.push(' ');
                in_ws = true;
            }
        } else {
            collapsed.push(ch);
            in_ws = false;
        }
    }
    let trimmed = collapsed.trim();
    sha256_hex(trimmed.as_bytes())
}

/// Deterministic per-file+procedure seed used by Tier 1.
pub fn seed_for(file: &str, proc_name: &str, idx: usize) -> u32 {
    let input = format!("{}|{}|{}", file, proc_name, idx);
    let h = sha256_bytes(input.as_bytes());
    u32::from_le_bytes([h[0], h[1], h[2], h[3]])
}

// ---------- canonical ghost-only spec hash (A3) ----------

use crate::ast::*;
use crate::json::quote;

fn put_type(out: &mut String, ty: &TypeExpr) {
    out.push_str("(type ");
    out.push_str(&quote(&ty.name));
    for arg in &ty.args {
        out.push(' ');
        put_type(out, arg);
    }
    out.push(')');
}

fn put_opt_expr(out: &mut String, e: &Option<Expr>) {
    match e {
        Some(expr) => put_expr(out, expr),
        None => out.push_str("none"),
    }
}

fn put_expr(out: &mut String, e: &Expr) {
    match &e.kind {
        ExprKind::Num(v) => {
            out.push_str("(num ");
            out.push_str(&v.to_string());
            out.push(')');
        }
        ExprKind::Decimal { raw } => {
            out.push_str("(decimal ");
            out.push_str(&quote(raw));
            out.push(')');
        }
        ExprKind::Bytes(bytes) => {
            out.push_str("(bytes ");
            for b in bytes {
                out.push_str(&format!("{b},"));
            }
            out.push(')');
        }
        ExprKind::Bool(b) => {
            out.push_str("(bool ");
            out.push_str(if *b { "true" } else { "false" });
            out.push(')');
        }
        ExprKind::Str(s) => {
            out.push_str("(str ");
            out.push_str(&quote(s));
            out.push(')');
        }
        ExprKind::Path(parts) => {
            out.push_str("(path");
            for p in parts {
                out.push(' ');
                out.push_str(&quote(p));
            }
            out.push(')');
        }
        ExprKind::Un { op, e: inner } => {
            out.push_str("(un ");
            out.push_str(&quote(op));
            out.push(' ');
            put_expr(out, inner);
            out.push(')');
        }
        ExprKind::Bin { op, l, r } => {
            out.push_str("(bin ");
            out.push_str(&quote(op));
            out.push(' ');
            put_expr(out, l);
            out.push(' ');
            put_expr(out, r);
            out.push(')');
        }
        ExprKind::Call { callee, args } => {
            out.push_str("(call ");
            put_expr(out, callee);
            for a in args {
                out.push_str(" (arg ");
                match &a.name {
                    Some(n) => out.push_str(&quote(n)),
                    None => out.push('-'),
                }
                out.push(' ');
                put_expr(out, &a.e);
                out.push(')');
            }
            out.push(')');
        }
        ExprKind::Index { base, index } => {
            out.push_str("(index ");
            put_expr(out, base);
            out.push(' ');
            put_expr(out, index);
            out.push(')');
        }
        ExprKind::Try(inner) => {
            out.push_str("(try ");
            put_expr(out, inner);
            out.push(')');
        }
        ExprKind::Match { scrutinee, arms } => {
            out.push_str("(match ");
            put_expr(out, scrutinee);
            for arm in arms {
                out.push_str(" (arm ");
                put_pattern(out, &arm.pattern);
                if let Some(g) = &arm.guard {
                    out.push_str(" (guard ");
                    put_expr(out, g);
                    out.push(')');
                }
                out.push(' ');
                match &arm.body {
                    MatchBody::Expr(expr) => put_expr(out, expr),
                    MatchBody::Block(stmts) => {
                        out.push_str("(block");
                        for s in stmts {
                            out.push(' ');
                            put_stmt(out, s);
                        }
                        out.push(')');
                    }
                }
                out.push(')');
            }
            out.push(')');
        }
        ExprKind::List(items) => {
            out.push_str("(list");
            for item in items {
                out.push(' ');
                put_expr(out, item);
            }
            out.push(')');
        }
        ExprKind::Map(entries) => {
            out.push_str("(map");
            for (k, v) in entries {
                out.push_str(" (entry ");
                put_expr(out, k);
                out.push(' ');
                put_expr(out, v);
                out.push(')');
            }
            out.push(')');
        }
        ExprKind::Dict(entries) => {
            out.push_str("(dict");
            for (k, v) in entries {
                out.push_str(" (entry ");
                put_expr(out, k);
                out.push(' ');
                put_expr(out, v);
                out.push(')');
            }
            out.push(')');
        }
        ExprKind::Record(fields) => {
            out.push_str("(record");
            for (name, value) in fields {
                out.push_str(" (field ");
                out.push_str(&quote(name));
                out.push(' ');
                put_expr(out, value);
                out.push(')');
            }
            out.push(')');
        }
        ExprKind::Field { base, name } => {
            out.push_str("(field ");
            put_expr(out, base);
            out.push(' ');
            out.push_str(&quote(name));
            out.push(')');
        }
        ExprKind::Unsupported { what } => {
            out.push_str("(unsupported ");
            out.push_str(&quote(what));
            out.push(')');
        }
        ExprKind::Lambda { params, body } => {
            out.push_str("(lambda (");
            for (i, p) in params.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                out.push_str(&quote(p));
            }
            out.push_str(") ");
            match body {
                LambdaBody::Expr(expr) => put_expr(out, expr),
                LambdaBody::Block(stmts) => {
                    out.push_str("(block");
                    for s in stmts {
                        out.push(' ');
                        put_stmt(out, s);
                    }
                    out.push(')');
                }
            }
            out.push(')');
        }
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            out.push_str("(if ");
            put_expr(out, cond);
            out.push_str(" (then");
            for s in then_body {
                out.push(' ');
                put_stmt(out, s);
            }
            out.push(')');
            if let Some(stmts) = else_body {
                out.push_str(" (else");
                for s in stmts {
                    out.push(' ');
                    put_stmt(out, s);
                }
                out.push(')');
            }
            out.push(')');
        }
    }
}

fn put_pattern(out: &mut String, pattern: &Pattern) {
    match pattern {
        Pattern::Wildcard => out.push_str("(p-wild)"),
        Pattern::NoneLit => out.push_str("(p-none)"),
        Pattern::Literal(expr) => {
            out.push_str("(p-lit ");
            put_expr(out, expr);
            out.push(')');
        }
        Pattern::Struct { path, fields } => {
            out.push_str("(p-struct (");
            for (i, p) in path.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                out.push_str(&quote(p));
            }
            out.push(')');
            for (name, inner) in fields {
                out.push_str(" (field ");
                out.push_str(&quote(name));
                out.push(' ');
                put_pattern(out, inner);
                out.push(')');
            }
            out.push(')');
        }
        Pattern::Or(patterns) => {
            out.push_str("(p-or");
            for p in patterns {
                out.push(' ');
                put_pattern(out, p);
            }
            out.push(')');
        }
        Pattern::Variant { path, args } => {
            out.push_str("(p-variant (");
            for (i, p) in path.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                out.push_str(&quote(p));
            }
            out.push(')');
            for arg in args {
                out.push(' ');
                put_pattern(out, arg);
            }
            out.push(')');
        }
    }
}

fn put_stmt(out: &mut String, stmt: &Stmt) {
    match stmt {
        Stmt::Let {
            name,
            ty,
            mutable,
            e,
        } => {
            out.push_str("(let ");
            out.push_str(&quote(name));
            out.push(' ');
            out.push_str(if *mutable { "mut" } else { "imm" });
            out.push(' ');
            match ty {
                Some(t) => put_type(out, t),
                None => out.push_str("none"),
            }
            out.push(' ');
            put_expr(out, e);
            out.push(')');
        }
        Stmt::LetDestructure { mutable, fields, e } => {
            out.push_str("(destructure ");
            out.push_str(if *mutable { "mut" } else { "imm" });
            for (field, alias) in fields {
                out.push_str(" (field ");
                out.push_str(&quote(field));
                out.push(' ');
                match alias {
                    Some(a) => out.push_str(&quote(a)),
                    None => out.push_str("none"),
                }
                out.push(')');
            }
            out.push(' ');
            put_expr(out, e);
            out.push(')');
        }
        Stmt::Assign { name, e } => {
            out.push_str("(assign ");
            out.push_str(&quote(name));
            out.push(' ');
            put_expr(out, e);
            out.push(')');
        }
        Stmt::Return(e) => {
            out.push_str("(return ");
            put_opt_expr(out, e);
            out.push(')');
        }
        Stmt::Break => out.push_str("(break)"),
        Stmt::Continue => out.push_str("(continue)"),
        Stmt::For {
            var,
            iter,
            invariant,
            decreases,
            body,
            ..
        } => {
            out.push_str("(for ");
            out.push_str(&quote(var));
            out.push(' ');
            put_expr(out, iter);
            out.push_str(" (invariant ");
            put_opt_expr(out, invariant);
            out.push_str(") (decreases ");
            put_opt_expr(out, decreases);
            out.push_str(") (body");
            for s in body {
                out.push(' ');
                put_stmt(out, s);
            }
            out.push_str("))");
        }
        Stmt::While {
            cond,
            invariant,
            decreases,
            body,
            ..
        } => {
            out.push_str("(while ");
            put_expr(out, cond);
            out.push_str(" (invariant ");
            put_opt_expr(out, invariant);
            out.push_str(") (decreases ");
            put_opt_expr(out, decreases);
            out.push_str(") (body");
            for s in body {
                out.push(' ');
                put_stmt(out, s);
            }
            out.push_str("))");
        }
        Stmt::If {
            cond,
            then_body,
            else_body,
        } => {
            out.push_str("(stmt-if ");
            put_expr(out, cond);
            out.push_str(" (then");
            for s in then_body {
                out.push(' ');
                put_stmt(out, s);
            }
            out.push(')');
            if let Some(else_stmts) = else_body {
                out.push_str(" (else");
                for s in else_stmts {
                    out.push(' ');
                    put_stmt(out, s);
                }
                out.push(')');
            }
            out.push(')');
        }
        Stmt::Expr(e) => {
            out.push_str("(expr ");
            put_expr(out, e);
            out.push(')');
        }
        Stmt::Assume(e) => {
            out.push_str("(assume-stmt ");
            put_expr(out, e);
            out.push(')');
        }
    }
}

fn put_loop_ghosts_stmts(stmts: &[Stmt], out: &mut String, next_loop: &mut usize) {
    for stmt in stmts {
        match stmt {
            Stmt::While {
                cond,
                invariant,
                decreases,
                body,
                ..
            } => {
                let index = *next_loop;
                *next_loop += 1;
                if invariant.is_some() || decreases.is_some() {
                    out.push_str(" (loop-contract ");
                    out.push_str(&format!("(idx {}) (kind while) (cond ", index));
                    put_expr(out, cond);
                    out.push_str(") (invariant ");
                    put_opt_expr(out, invariant);
                    out.push_str(") (decreases ");
                    put_opt_expr(out, decreases);
                    out.push_str("))");
                }
                put_loop_ghosts_stmts(body, out, next_loop);
            }
            Stmt::For {
                var,
                iter,
                invariant,
                decreases,
                body,
                ..
            } => {
                let index = *next_loop;
                *next_loop += 1;
                if invariant.is_some() || decreases.is_some() {
                    out.push_str(" (loop-contract ");
                    out.push_str(&format!("(idx {}) (kind for) (var ", index));
                    out.push_str(&quote(var));
                    out.push_str(") (iter ");
                    put_expr(out, iter);
                    out.push_str(") (invariant ");
                    put_opt_expr(out, invariant);
                    out.push_str(") (decreases ");
                    put_opt_expr(out, decreases);
                    out.push_str("))");
                }
                put_loop_ghosts_stmts(body, out, next_loop);
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                put_loop_ghosts_stmts(then_body, out, next_loop);
                if let Some(els) = else_body {
                    put_loop_ghosts_stmts(els, out, next_loop);
                }
            }
            Stmt::Let { e, .. }
            | Stmt::LetDestructure { e, .. }
            | Stmt::Assign { e, .. }
            | Stmt::Return(Some(e))
            | Stmt::Expr(e) => put_loop_ghosts_expr(e, out, next_loop),
            Stmt::Return(None) | Stmt::Break | Stmt::Continue | Stmt::Assume(_) => {}
        }
    }
}

fn put_loop_ghosts_expr(e: &Expr, out: &mut String, next_loop: &mut usize) {
    match &e.kind {
        ExprKind::Un { e, .. } | ExprKind::Try(e) => put_loop_ghosts_expr(e, out, next_loop),
        ExprKind::Bin { l, r, .. } => {
            put_loop_ghosts_expr(l, out, next_loop);
            put_loop_ghosts_expr(r, out, next_loop);
        }
        ExprKind::Call { callee, args } => {
            put_loop_ghosts_expr(callee, out, next_loop);
            for a in args {
                put_loop_ghosts_expr(&a.e, out, next_loop);
            }
        }
        ExprKind::Index { base, index } => {
            put_loop_ghosts_expr(base, out, next_loop);
            put_loop_ghosts_expr(index, out, next_loop);
        }
        ExprKind::Match { scrutinee, arms } => {
            put_loop_ghosts_expr(scrutinee, out, next_loop);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    put_loop_ghosts_expr(g, out, next_loop);
                }
                match &arm.body {
                    MatchBody::Expr(inner) => put_loop_ghosts_expr(inner, out, next_loop),
                    MatchBody::Block(stmts) => put_loop_ghosts_stmts(stmts, out, next_loop),
                }
            }
        }
        ExprKind::List(items) => {
            for item in items {
                put_loop_ghosts_expr(item, out, next_loop);
            }
        }
        ExprKind::Map(entries) | ExprKind::Dict(entries) => {
            for (k, v) in entries {
                put_loop_ghosts_expr(k, out, next_loop);
                put_loop_ghosts_expr(v, out, next_loop);
            }
        }
        ExprKind::Record(fields) => {
            for (_, v) in fields {
                put_loop_ghosts_expr(v, out, next_loop);
            }
        }
        ExprKind::Field { base, .. } => put_loop_ghosts_expr(base, out, next_loop),
        ExprKind::Lambda { body, .. } => match body {
            LambdaBody::Expr(inner) => put_loop_ghosts_expr(inner, out, next_loop),
            LambdaBody::Block(stmts) => put_loop_ghosts_stmts(stmts, out, next_loop),
        },
        ExprKind::If {
            cond,
            then_body,
            else_body,
        } => {
            put_loop_ghosts_expr(cond, out, next_loop);
            put_loop_ghosts_stmts(then_body, out, next_loop);
            if let Some(els) = else_body {
                put_loop_ghosts_stmts(els, out, next_loop);
            }
        }
        ExprKind::Num(_)
        | ExprKind::Decimal { .. }
        | ExprKind::Bytes(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Path(_)
        | ExprKind::Unsupported { .. } => {}
    }
}

/// Canonical SHA-256 over parsed ghost forms only (A3): contract clauses
/// (`requires`/`ensures`/`assume`), `decreases`, struct/enum invariants,
/// `refine`, `verify.model`, and `spec` helper bodies. Ordinary implementation
/// body, signature, formatting, and comment edits are intentionally excluded.
pub fn ghost_spec_hash(pkg: &Package) -> String {
    let mut out = String::from("lt-spec-v1");
    for f in &pkg.functions {
        if f.ghost {
            out.push_str(" (spec-fn ");
            out.push_str(&quote(&f.name));
            out.push_str(" (params");
            for (name, ty) in &f.params {
                out.push_str(" (param ");
                out.push_str(&quote(name));
                out.push(' ');
                put_type(&mut out, ty);
                out.push(')');
            }
            out.push_str(") (ret ");
            match &f.ret {
                Some(ty) => put_type(&mut out, ty),
                None => out.push_str("none"),
            }
            out.push(')');
            for c in &f.clauses {
                out.push_str(" (");
                out.push_str(c.kind.as_str());
                out.push(' ');
                put_expr(&mut out, &c.e);
                out.push(')');
            }
            if let Some(d) = &f.decreases {
                out.push_str(" (decreases ");
                put_expr(&mut out, d);
                out.push(')');
            }
            out.push_str(" (body");
            for s in &f.body {
                out.push(' ');
                put_stmt(&mut out, s);
            }
            out.push_str("))");
        } else {
            if !f.clauses.is_empty() || f.decreases.is_some() {
                out.push_str(" (contract ");
                out.push_str(&quote(&f.name));
                for c in &f.clauses {
                    out.push_str(" (");
                    out.push_str(c.kind.as_str());
                    out.push(' ');
                    put_expr(&mut out, &c.e);
                    out.push(')');
                }
                if let Some(d) = &f.decreases {
                    out.push_str(" (decreases ");
                    put_expr(&mut out, d);
                    out.push(')');
                }
                out.push(')');
            }
            let mut loop_ghosts = String::new();
            let mut next_loop = 0usize;
            put_loop_ghosts_stmts(&f.body, &mut loop_ghosts, &mut next_loop);
            if !loop_ghosts.is_empty() {
                out.push_str(" (fn-loop-contracts ");
                out.push_str(&quote(&f.name));
                out.push_str(&loop_ghosts);
                out.push(')');
            }
        }
    }
    for s in &pkg.structs {
        if let Some(inv) = &s.invariant {
            out.push_str(" (struct-invariant ");
            out.push_str(&quote(&s.name));
            out.push(' ');
            put_expr(&mut out, inv);
            out.push(')');
        }
    }
    for e in &pkg.enums {
        if let Some(inv) = &e.invariant {
            out.push_str(" (enum-invariant ");
            out.push_str(&quote(&e.name));
            out.push(' ');
            put_expr(&mut out, inv);
            out.push(')');
        }
    }
    for r in &pkg.refines {
        out.push_str(" (refine ");
        out.push_str(&quote(&r.name));
        out.push(' ');
        put_type(&mut out, &r.base);
        out.push(' ');
        put_expr(&mut out, &r.predicate);
        out.push(')');
    }
    for m in &pkg.models {
        out.push_str(" (model ");
        out.push_str(&quote(&m.name));
        out.push(' ');
        put_type(&mut out, &m.state);
        out.push(' ');
        put_type(&mut out, &m.action);
        out.push_str(" (init ");
        put_expr(&mut out, &m.init);
        out.push_str(") (actions ");
        put_expr(&mut out, &m.actions);
        out.push_str(") (step ");
        put_expr(&mut out, &m.step);
        out.push_str(") (check ");
        put_expr(&mut out, &m.check);
        out.push_str(") (max_states ");
        match m.max_states {
            Some(v) => out.push_str(&v.to_string()),
            None => out.push_str("none"),
        }
        out.push_str(") (max_depth ");
        match m.max_depth {
            Some(v) => out.push_str(&v.to_string()),
            None => out.push_str("none"),
        }
        out.push_str("))");
    }
    sha256_hex(out.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
