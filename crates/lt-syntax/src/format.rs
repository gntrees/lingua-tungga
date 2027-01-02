//! Canonical pretty-printer with comment preservation.
//!
//! `fmt(fmt(x)) == fmt(x)` is the contract. Comments are attached to the
//! construct that follows them inside the same body (file, class, enum, test
//! class, block, or match). Inline comments (sharing a line with code) are
//! rejected rather than silently moved.

use std::collections::HashMap;

use crate::ast::*;
use crate::lexer::{inline_comment_flags, INLINE_COMMENT_MESSAGE};
use crate::span::{line_cols_at, Span};
use crate::token::TokenKind;

pub const WIDTH: usize = 100;

const INDENT: &str = "  ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentError {
    pub message: String,
    pub line: u32,
    pub col: u32,
}

fn pad(level: usize) -> String {
    INDENT.repeat(level)
}

fn exposure_sort_key(exposure: &ExposureDecl) -> (u8, String) {
    if exposure.audiences.is_empty() {
        (0, String::new())
    } else {
        let mut key: Vec<String> = exposure
            .audiences
            .iter()
            .map(|audience| match &audience.dependency {
                Some(dependency) => format!("{dependency}/{}", audience.package),
                None => audience.package.clone(),
            })
            .collect();
        key.sort();
        (1, key.join(","))
    }
}

fn fits_at(indent: usize, text: &str) -> bool {
    !text.contains('\n') && indent * INDENT.len() + text.chars().count() <= WIDTH
}

pub fn format_file(file: &File) -> String {
    Formatter::default().file(file)
}

pub fn format_file_with_comments(
    file: &File,
    src: &str,
    comments: &[Span],
) -> Result<String, CommentError> {
    let attachment = Attachment::build(file, src, comments)?;
    Ok(Formatter {
        attachment,
        src: Some(src),
    }
    .file(file))
}

struct Container {
    start: usize,
    end: usize,
    children: Vec<usize>,
}

#[derive(Default)]
struct Attachment {
    /// Comments keyed by the source offset of the node they precede. The
    /// offset is kept so an import group can tell a comment written above the
    /// opener from one written above the first entry.
    before: HashMap<usize, Vec<(usize, String)>>,
    trailing: HashMap<usize, Vec<String>>,
    /// Source offset just after the closing `)` of each function or lambda
    /// parameter list, keyed by the declaration/lambda start.
    param_close: HashMap<usize, usize>,
    /// Offset where a function header ends (the body start, or declaration end
    /// for bodyless native procedures), keyed by the declaration start.
    fn_header_end: HashMap<usize, usize>,
}

impl Attachment {
    fn build(file: &File, src: &str, comments: &[Span]) -> Result<Self, CommentError> {
        let lexed = crate::tokenize_full(src);
        let mut collector = Collector::new(&lexed.tokens);
        collector.file(file);
        let Collector {
            containers,
            param_close,
            fn_header_end,
            bodyless_header_ends,
            ..
        } = collector;

        let mut attachment = Attachment {
            param_close,
            fn_header_end,
            ..Attachment::default()
        };
        let mut import_spans: Vec<Span> = file
            .imports
            .iter()
            .map(|import| import.group_span.unwrap_or(import.span))
            .collect();
        for package in &file.packages {
            import_spans.extend(
                package
                    .imports
                    .iter()
                    .map(|import| import.group_span.unwrap_or(import.span)),
            );
        }
        let inline_comments = inline_comment_flags(src, comments);
        let comment_offsets: Vec<usize> = comments.iter().map(|span| span.start).collect();
        let comment_positions = line_cols_at(src, &comment_offsets);
        for (comment_index, span) in comments.iter().enumerate() {
            let offset = span.start;
            let pos = comment_positions[comment_index];
            if inline_comments[comment_index] {
                return Err(CommentError {
                    message: INLINE_COMMENT_MESSAGE.to_string(),
                    line: pos.line,
                    col: pos.col,
                });
            }
            if import_spans
                .iter()
                .any(|import_span| import_span.start < offset && offset < import_span.end)
            {
                return Err(CommentError {
                    message:
                        "comments inside an import declaration are not supported; put the comment on its own line before the declaration"
                            .to_string(),
                    line: pos.line,
                    col: pos.col,
                });
            }
            let text = normalize_comment(src, *span);

            let container = containers
                .iter()
                .filter(|container| container.start <= offset && offset <= container.end)
                .min_by_key(|container| container.end - container.start)
                .map(|container| (container.end, &container.children));

            let Some((end, children)) = container else {
                attachment
                    .trailing
                    .entry(file.span.start)
                    .or_default()
                    .push(text);
                continue;
            };

            let next = children.iter().copied().find(|child| *child > offset);
            match next {
                Some(child) => attachment
                    .before
                    .entry(child)
                    .or_default()
                    .push((offset, text)),
                None => {
                    if let Some(start) = bodyless_header_ends.get(&end) {
                        attachment
                            .before
                            .entry(*start)
                            .or_default()
                            .push((offset, text));
                    } else {
                        attachment.trailing.entry(end).or_default().push(text);
                    }
                }
            }
        }
        Ok(attachment)
    }
}

struct Collector<'a> {
    tokens: &'a [crate::Token],
    paren_close: Vec<Option<usize>>,
    containers: Vec<Container>,
    param_close: HashMap<usize, usize>,
    fn_header_end: HashMap<usize, usize>,
    bodyless_header_ends: HashMap<usize, usize>,
}

impl<'a> Collector<'a> {
    fn new(tokens: &'a [crate::Token]) -> Self {
        let mut paren_close = vec![None; tokens.len()];
        let mut stack = Vec::new();
        for (index, token) in tokens.iter().enumerate() {
            match token.kind {
                TokenKind::LParen => stack.push(index),
                TokenKind::RParen => {
                    if let Some(open) = stack.pop() {
                        paren_close[open] = Some(index);
                    }
                }
                _ => {}
            }
        }
        Self {
            tokens,
            paren_close,
            containers: Vec::new(),
            param_close: HashMap::new(),
            fn_header_end: HashMap::new(),
            bodyless_header_ends: HashMap::new(),
        }
    }

    fn fn_param_paren(&self, decl: &FnDecl) -> Option<(usize, usize)> {
        let start = self
            .tokens
            .partition_point(|token| token.span.start < decl.span.start);
        let mut seen_def = false;
        let mut open = None;
        for (index, token) in self.tokens.iter().enumerate().skip(start) {
            if token.span.start >= decl.span.end {
                break;
            }
            if !seen_def {
                if matches!(token.kind, TokenKind::ColonColon) {
                    seen_def = true;
                }
            } else if matches!(token.kind, TokenKind::LParen) {
                open = Some(index);
                break;
            }
        }
        let open_index = open?;
        let close_index = self.paren_close[open_index]?;
        Some((
            self.tokens[open_index].span.start,
            self.tokens[close_index].span.end,
        ))
    }

    fn lambda_param_paren(&self, span: Span) -> Option<(usize, usize)> {
        let open_index = self
            .tokens
            .binary_search_by_key(&span.start, |token| token.span.start)
            .ok()?;
        if !matches!(self.tokens[open_index].kind, TokenKind::LParen) {
            return None;
        }
        let close_index = self.paren_close[open_index]?;
        Some((
            self.tokens[open_index].span.start,
            self.tokens[close_index].span.end,
        ))
    }

    fn file(&mut self, file: &File) {
        let mut children: Vec<usize> = file
            .imports
            .iter()
            .map(|import| import.span.start)
            .collect();
        children.extend(file.packages.iter().map(|package| package.span.start));
        children.sort_unstable();
        self.containers.push(Container {
            start: file.span.start,
            end: file.span.end,
            children,
        });

        for package in &file.packages {
            let mut children: Vec<usize> = package
                .imports
                .iter()
                .map(|import| import.span.start)
                .collect();
            children.extend(package.items.iter().map(|item| item.span().start));
            children.extend(package.exposures.iter().map(|exposure| exposure.span.start));
            children.sort_unstable();
            self.containers.push(Container {
                start: package.span.start,
                end: package.span.end,
                children,
            });
            for item in &package.items {
                match item {
                    PackageItem::Struct(decl) => {
                        self.containers.push(Container {
                            start: decl.span.start,
                            end: decl.span.end,
                            children: decl.fields.iter().map(|field| field.span.start).collect(),
                        });
                        if let Some(invariant) = &decl.invariant {
                            self.expr(invariant);
                        }
                    }
                    PackageItem::Enum(decl) => {
                        self.containers.push(Container {
                            start: decl.span.start,
                            end: decl.span.end,
                            children: decl
                                .variants
                                .iter()
                                .map(|variant| variant.span.start)
                                .collect(),
                        });
                        if let Some(invariant) = &decl.invariant {
                            self.expr(invariant);
                        }
                    }
                    PackageItem::Handle(decl) => self.containers.push(Container {
                        start: decl.span.start,
                        end: decl.span.end,
                        children: Vec::new(),
                    }),
                    PackageItem::Fn(decl) => {
                        let children: Vec<usize> =
                            decl.params.iter().map(|param| param.span.start).collect();
                        let header_end = decl
                            .body
                            .as_ref()
                            .map(|body| body.span.start)
                            .unwrap_or(decl.span.end);
                        self.fn_header_end.insert(decl.span.start, header_end);
                        if decl.body.is_none() {
                            self.bodyless_header_ends
                                .insert(decl.span.end, decl.span.start);
                        }
                        self.containers.push(Container {
                            start: decl.span.start,
                            end: header_end,
                            children: children.clone(),
                        });
                        self.containers.push(Container {
                            start: decl.span.start,
                            end: decl.span.end,
                            children: children.clone(),
                        });
                        if let Some((open, close)) = self.fn_param_paren(decl) {
                            self.containers.push(Container {
                                start: open,
                                end: close,
                                children,
                            });
                            self.param_close.insert(decl.span.start, close);
                        }
                        for clause in &decl.clauses {
                            self.expr(&clause.expr);
                        }
                        if let Some(decreases) = &decl.decreases {
                            self.expr(decreases);
                        }
                        if let Some(body) = &decl.body {
                            self.block(body);
                        }
                    }
                    PackageItem::Binding(decl) => {
                        if let Some(value) = &decl.value {
                            self.expr(value);
                        }
                    }
                    PackageItem::Test(decl) => self.block(&decl.body),
                    PackageItem::Refine(decl) => self.expr(&decl.predicate),
                    PackageItem::Alias(_) => {}
                    PackageItem::VerifyModel(decl) => {
                        for value in [&decl.init, &decl.actions, &decl.step, &decl.check] {
                            self.expr(value);
                        }
                        if let Some(limits) = &decl.limits {
                            self.expr(limits);
                        }
                    }
                }
            }
        }
    }

    fn block(&mut self, block: &Block) {
        self.containers.push(Container {
            start: block.span.start,
            end: block.span.end,
            children: block.stmts.iter().map(|stmt| stmt.span().start).collect(),
        });
        for stmt in &block.stmts {
            self.stmt(stmt);
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let { value, .. } => self.expr(value),
            Stmt::Assign { value, .. } => self.expr(value),
            Stmt::Return { value, .. } => {
                if let Some(value) = value {
                    self.expr(value);
                }
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::LetDestructure { value, .. } => self.expr(value),
            Stmt::For {
                iter,
                invariant,
                decreases,
                body,
                ..
            } => {
                self.expr(iter);
                if let Some(invariant) = invariant {
                    self.expr(invariant);
                }
                if let Some(decreases) = decreases {
                    self.expr(decreases);
                }
                self.block(body);
            }
            Stmt::While {
                cond,
                invariant,
                decreases,
                body,
                ..
            } => {
                self.expr(cond);
                if let Some(invariant) = invariant {
                    self.expr(invariant);
                }
                if let Some(decreases) = decreases {
                    self.expr(decreases);
                }
                self.block(body);
            }
            Stmt::Expr(expr) => self.expr(expr),
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::List { items, span } => {
                self.containers.push(Container {
                    start: span.start,
                    end: span.end,
                    children: items.iter().map(|item| item.span().start).collect(),
                });
                for item in items {
                    self.expr(item);
                }
            }
            Expr::Dict { entries, span } => {
                self.containers.push(Container {
                    start: span.start,
                    end: span.end,
                    children: entries.iter().map(|(key, _)| key.span().start).collect(),
                });
                for (key, value) in entries {
                    self.expr(key);
                    self.expr(value);
                }
            }
            Expr::Index { base, index, .. } => {
                self.expr(base);
                self.expr(index);
            }
            Expr::Call { callee, args, span } => {
                let children: Vec<usize> = match args {
                    Args::Positional(items) => items.iter().map(|item| item.span().start).collect(),
                    Args::Named(items) => items.iter().map(|item| item.span.start).collect(),
                    Args::Empty => Vec::new(),
                };
                self.containers.push(Container {
                    start: span.start,
                    end: span.end,
                    children,
                });
                self.expr(callee);
                match args {
                    Args::Positional(items) => {
                        for item in items {
                            self.expr(item);
                        }
                    }
                    Args::Named(items) => {
                        for item in items {
                            self.expr(&item.value);
                        }
                    }
                    Args::Empty => {}
                }
            }
            Expr::Field { base, .. } => self.expr(base),
            Expr::Try { value, .. } => self.expr(value),
            Expr::Template { exprs, .. } => {
                for inner in exprs {
                    self.expr(inner);
                }
            }
            Expr::TaggedTemplate { tag, exprs, .. } => {
                self.expr(tag);
                for inner in exprs {
                    self.expr(inner);
                }
            }
            Expr::Jsx(element) => self.jsx(element),
            Expr::Lambda { params, body, span } => {
                let mut children: Vec<usize> =
                    params.iter().map(|param| param.span.start).collect();
                let body_start = match body {
                    LambdaBody::Expr(inner) => inner.span().start,
                    LambdaBody::Block(block) => block.span.start,
                };
                children.push(body_start);
                children.sort_unstable();
                self.containers.push(Container {
                    start: span.start,
                    end: span.end,
                    children: children.clone(),
                });
                if let Some((open, close)) = self.lambda_param_paren(*span) {
                    self.containers.push(Container {
                        start: open,
                        end: close,
                        children: params.iter().map(|param| param.span.start).collect(),
                    });
                    self.param_close.insert(span.start, close);
                }
                match body {
                    LambdaBody::Expr(inner) => self.expr(inner),
                    LambdaBody::Block(block) => self.block(block),
                }
            }
            Expr::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                self.expr(cond);
                self.block(then_block);
                match else_branch {
                    Some(ElseBranch::Block(block)) => self.block(block),
                    Some(ElseBranch::If(nested)) => self.expr(nested),
                    None => {}
                }
            }
            Expr::Match {
                scrutinee,
                arms,
                span,
            } => {
                self.expr(scrutinee);
                self.containers.push(Container {
                    start: span.start,
                    end: span.end,
                    children: arms.iter().map(|arm| arm.pattern.span().start).collect(),
                });
                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        self.expr(guard);
                    }
                    match &arm.body {
                        MatchBody::Expr(inner) => self.expr(inner),
                        MatchBody::Block(block) => self.block(block),
                    }
                }
            }
            Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Expr::Unary { value, .. } => self.expr(value),
            Expr::Int { .. }
            | Expr::Decimal { .. }
            | Expr::Str { .. }
            | Expr::Bytes { .. }
            | Expr::Bool { .. }
            | Expr::NoneLit { .. }
            | Expr::Ident { .. } => {}
        }
    }

    fn jsx(&mut self, element: &JsxElement) {
        for attr in &element.attrs {
            if let JsxAttrValue::Expr(expr) = &attr.value {
                self.expr(expr);
            }
        }
        for child in &element.children {
            match child {
                JsxChild::Element(nested) => self.jsx(nested),
                JsxChild::Expr(expr) => self.expr(expr),
                JsxChild::Text(_) => {}
            }
        }
    }
}

fn normalize_comment(src: &str, span: Span) -> String {
    let text = &src[span.start..span.end];

    if let Some(rest) = text.strip_prefix("//") {
        // Keep `///` (and longer runs of slashes) intact.
        if rest.starts_with('/') {
            return format!("//{}", rest.trim_end());
        }
        let content = rest.trim();
        return if content.is_empty() {
            "//".to_string()
        } else {
            format!("// {content}")
        };
    }

    let inner = text
        .strip_prefix("/*")
        .and_then(|rest| rest.strip_suffix("*/"))
        .unwrap_or(text);
    let lines: Vec<&str> = inner.lines().collect();
    if lines.len() <= 1 {
        let content = inner.trim();
        return if content.is_empty() {
            "/**/".to_string()
        } else {
            format!("/* {content} */")
        };
    }

    let mut contents: Vec<String> = lines
        .iter()
        .map(|line| {
            let trimmed = line.trim();
            trimmed
                .strip_prefix('*')
                .map(|rest| rest.trim_start().to_string())
                .unwrap_or_else(|| trimmed.to_string())
        })
        .collect();
    while contents.first().is_some_and(|line| line.is_empty()) {
        contents.remove(0);
    }
    while contents.last().is_some_and(|line| line.is_empty()) {
        contents.pop();
    }

    let mut out = String::from("/*");
    for line in contents {
        out.push('\n');
        if line.is_empty() {
            out.push_str(" *");
        } else {
            out.push_str(" * ");
            out.push_str(&line);
        }
    }
    out.push('\n');
    out.push_str(" */");
    out
}

/// Grouping helpers for imports: declarations are the output lines. Specs of
/// one comma-separated `:: import` declaration share a group id and stay on one
/// line; standalone imports are each their own declaration.
struct ImportBlocks;

impl ImportBlocks {
    fn declarations<'a>(imports: &[&'a ImportDecl]) -> Vec<Vec<&'a ImportDecl>> {
        let mut declarations: Vec<Vec<&'a ImportDecl>> = Vec::new();
        for &import in imports {
            let join = import.group.is_some()
                && declarations
                    .last()
                    .and_then(|last| last.first())
                    .is_some_and(|first| first.group == import.group);
            if join {
                declarations.last_mut().expect("non-empty").push(import);
            } else {
                declarations.push(vec![import]);
            }
        }
        declarations
    }

    /// Split on blank lines so an author can keep related imports together.
    fn subgroups<'a>(declarations: Vec<Vec<&'a ImportDecl>>) -> Vec<Vec<Vec<&'a ImportDecl>>> {
        let mut out: Vec<Vec<Vec<&'a ImportDecl>>> = Vec::new();
        for (index, declaration) in declarations.into_iter().enumerate() {
            if index == 0
                || declaration
                    .first()
                    .is_some_and(|import| import.blank_before)
            {
                out.push(Vec::new());
            }
            out.last_mut().expect("just pushed").push(declaration);
        }
        for subgroup in &mut out {
            subgroup.sort_by(|a, b| {
                let (a_first, b_first) = (a[0], b[0]);
                a_first
                    .from
                    .cmp(&b_first.from)
                    .then_with(|| a_first.path.cmp(&b_first.path))
                    .then_with(|| Self::spec_key(a).cmp(&Self::spec_key(b)))
            });
        }
        out
    }

    fn spec_key(declaration: &[&ImportDecl]) -> Vec<(String, Option<String>)> {
        let mut specs: Vec<(String, Option<String>)> = declaration
            .iter()
            .map(|decl| (decl.package.clone(), decl.alias.clone()))
            .collect();
        specs.sort();
        specs
    }
}

#[derive(Default)]
struct Formatter<'a> {
    attachment: Attachment,
    /// Present when formatting from source, so blank lines between statements
    /// can be kept. `format_file` has no source and cannot see them.
    src: Option<&'a str>,
}

impl Formatter<'_> {
    fn comments(&self, out: &mut String, start: usize, level: usize) {
        self.comments_between(out, start, level, None, None);
    }

    /// Emit comments attached to `start`, optionally limited to offsets in
    /// `[min, max)`, so an import group can separate its opener comment from
    /// the comments on its first entry.
    fn comments_between(
        &self,
        out: &mut String,
        start: usize,
        level: usize,
        min: Option<usize>,
        max: Option<usize>,
    ) {
        if let Some(comments) = self.attachment.before.get(&start) {
            for (offset, comment) in comments {
                if min.is_some_and(|min| *offset < min) || max.is_some_and(|max| *offset >= max) {
                    continue;
                }
                for line in comment.lines() {
                    out.push_str(&pad(level));
                    out.push_str(line);
                    out.push('\n');
                }
            }
        }
    }

    fn has_comments(&self, start: usize) -> bool {
        self.attachment
            .before
            .get(&start)
            .is_some_and(|comments| !comments.is_empty())
    }

    fn has_trailing(&self, end: usize) -> bool {
        self.attachment
            .trailing
            .get(&end)
            .is_some_and(|comments| !comments.is_empty())
    }

    fn trailing(&self, out: &mut String, start: usize, level: usize) {
        if let Some(comments) = self.attachment.trailing.get(&start) {
            for comment in comments {
                for line in comment.lines() {
                    out.push_str(&pad(level));
                    out.push_str(line);
                    out.push('\n');
                }
            }
        }
    }

    fn file(&self, file: &File) -> String {
        let mut out = String::new();

        for (index, package) in file.packages.iter().enumerate() {
            if index > 0 {
                let already_blank = out.ends_with("\n\n");
                if !already_blank {
                    out.push('\n');
                }
            }
            self.comments(&mut out, package.span.start, 0);
            out.push_str(&self.package_text(package));
            out.push('\n');
        }
        // When the last package closes exactly at EOF, a comment before its
        // `}` is already emitted by `package_text`; the offsets coincide, so
        // emitting them here too would duplicate the comment.
        let ends_in_package =
            file.packages.last().map(|package| package.span.end) == Some(file.span.end);
        if !ends_in_package {
            self.trailing(&mut out, file.span.end, 0);
        }
        out
    }

    /// Emit one import declaration per line. A comma-separated multi-spec
    /// declaration stays on one line with its specs sorted by source package.
    /// Each blank-line separated subgroup is sorted by dependency/path/package,
    /// so the output is stable and independent of how the author ordered imports.
    fn import_block(&self, out: &mut String, imports: &[&ImportDecl], indent: usize) {
        let declarations = ImportBlocks::declarations(imports);
        for (index, subgroup) in ImportBlocks::subgroups(declarations).iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            for declaration in subgroup {
                let first = declaration[0];
                self.comments(out, first.span.start, indent);
                out.push_str(&pad(indent));
                out.push_str(&self.import_line_text(declaration));
                out.push('\n');
            }
        }
    }

    fn import_line_text(&self, declaration: &[&ImportDecl]) -> String {
        let mut specs: Vec<&ImportDecl> = declaration.to_vec();
        specs.sort_by(|a, b| a.package.cmp(&b.package));
        let mut out = specs
            .iter()
            .map(|spec| self.import_spec_text(spec))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(" :: use");
        if let Some(from) = declaration.first().and_then(|decl| decl.from.as_ref()) {
            out.push_str(" \"");
            out.push_str(&escape_string(from));
            out.push('"');
        }
        out
    }

    fn import_spec_text(&self, import: &ImportDecl) -> String {
        let mut out = String::new();
        out.push_str(&import.package);
        if let Some(alias) = &import.alias {
            if alias != &import.package {
                out.push_str(" as ");
                out.push_str(alias);
            }
        }
        if !import.items.is_empty() {
            let items: Vec<String> = import
                .items
                .iter()
                .map(|item| {
                    let mut rendered = String::new();
                    rendered.push_str(&item.name);
                    if let Some(alias) = &item.alias {
                        if alias != &item.name {
                            rendered.push_str(" as ");
                            rendered.push_str(alias);
                        }
                    }
                    rendered
                })
                .collect();
            out.push_str(" { ");
            out.push_str(&items.join(", "));
            out.push_str(" }");
        }
        out
    }

    fn package_text(&self, package: &PackageDecl) -> String {
        let head = format!("{} :: {}", package.name, package.kind.keyword());

        let mut body = String::new();
        if !package.imports.is_empty() {
            let imports: Vec<&ImportDecl> = package.imports.iter().collect();
            self.import_block(&mut body, &imports, 1);
        }
        if !package.imports.is_empty() && !package.items.is_empty() {
            body.push('\n');
        }
        for (index, item) in package.items.iter().enumerate() {
            if index > 0 {
                body.push('\n');
            }
            self.comments(&mut body, item.span().start, 1);
            body.push_str(&pad(1));
            body.push_str(&self.package_item_text(item, 1));
            body.push('\n');
        }
        if !package.exposures.is_empty() {
            if !package.imports.is_empty() || !package.items.is_empty() {
                body.push('\n');
            }
            let mut exposures: Vec<&ExposureDecl> = package.exposures.iter().collect();
            exposures.sort_by_key(|exposure| exposure_sort_key(exposure));
            for (index, exposure) in exposures.into_iter().enumerate() {
                if index > 0 {
                    body.push('\n');
                }
                self.comments(&mut body, exposure.span.start, 1);
                body.push_str(&pad(1));
                body.push_str(&self.exposure_text(exposure, 1));
                body.push('\n');
            }
        }
        self.trailing(&mut body, package.span.end, 1);

        if body.is_empty() {
            return format!("{head} {{}}");
        }
        format!("{head} {{\n{body}}}")
    }

    fn package_item_text(&self, item: &PackageItem, indent: usize) -> String {
        match item {
            PackageItem::Struct(decl) => self.struct_text(decl, indent),
            PackageItem::Enum(decl) => self.enum_text(decl, indent),
            PackageItem::Handle(decl) => self.handle_text(decl, indent),
            PackageItem::Fn(decl) => self.fn_text(decl, indent),
            PackageItem::Binding(decl) => self.binding_text(decl, indent),
            PackageItem::Test(decl) => self.test_text(decl, indent),
            PackageItem::Refine(decl) => self.refine_text(decl, indent),
            PackageItem::Alias(decl) => self.alias_text(decl),
            PackageItem::VerifyModel(decl) => self.model_text(decl, indent),
        }
    }

    fn exposure_text(&self, exposure: &ExposureDecl, indent: usize) -> String {
        let mut names: Vec<&str> = exposure
            .items
            .iter()
            .map(|item| item.name.as_str())
            .collect();
        names.sort_unstable();
        let mut audiences: Vec<&AudienceRef> = exposure.audiences.iter().collect();
        audiences.sort_by_key(|audience| {
            (
                audience.dependency.as_deref().unwrap_or(""),
                audience.package.as_str(),
            )
        });
        let rendered_audiences: Vec<String> = audiences
            .iter()
            .map(|audience| match &audience.dependency {
                Some(dependency) => format!("{dependency}/{}", audience.package),
                None => audience.package.clone(),
            })
            .collect();
        let suffix = if rendered_audiences.is_empty() {
            String::new()
        } else {
            format!(" to {}", rendered_audiences.join(", "))
        };
        let single = format!("expose {{ {} }}{suffix}", names.join(", "));
        if fits_at(indent, &single) {
            return single;
        }
        let mut out = String::from("expose {\n");
        for name in names {
            out.push_str(&pad(indent + 1));
            out.push_str(name);
            out.push_str(",\n");
        }
        out.push_str(&pad(indent));
        out.push('}');
        if !suffix.is_empty() {
            if fits_at(indent, &format!("}}{suffix}")) {
                out.push_str(&suffix);
            } else {
                out.push_str(" to\n");
                for (index, audience) in rendered_audiences.iter().enumerate() {
                    out.push_str(&pad(indent + 1));
                    out.push_str(audience);
                    if index + 1 < rendered_audiences.len() {
                        out.push_str(",\n");
                    }
                }
            }
        }
        out
    }

    fn struct_text(&self, decl: &StructDecl, indent: usize) -> String {
        let mut head = String::new();
        head.push_str(&decl.name);
        head.push_str(&generics_text(&decl.generics));
        head.push_str(" :: ");
        if decl.is_api || decl.is_abi {
            head.push_str("api ");
        }
        if decl.is_abi {
            head.push_str("abi ");
        }
        head.push_str("struct");

        let inner = indent + 1;
        let mut body = String::new();
        for field in &decl.fields {
            self.comments(&mut body, field.span.start, inner);
            body.push_str(&pad(inner));
            if field.is_embed {
                body.push_str("embed ");
            }
            body.push_str(&format!("{}: {}", field.name, type_text(&field.ty)));
            body.push('\n');
        }
        self.trailing(&mut body, decl.span.end, inner);

        let mut out = if body.is_empty() {
            format!("{head} {{}}")
        } else {
            format!("{head} {{\n{body}{}}}", pad(indent))
        };
        if let Some(invariant) = &decl.invariant {
            out.push_str(" invariant ");
            out.push_str(&self.expr(invariant, indent));
        }
        out
    }

    fn handle_text(&self, decl: &HandleDecl, indent: usize) -> String {
        let mut head = String::new();
        head.push_str(&decl.name);
        head.push_str(" ::");
        let contract = if decl.is_abi { "api abi " } else { "api " };
        if self.has_trailing(decl.span.end) {
            let mut out = format!("{head}\n");
            self.trailing(&mut out, decl.span.end, indent + 1);
            out.push_str(&pad(indent + 1));
            out.push_str(contract);
            out.push_str("handle");
            out
        } else {
            format!("{head} {contract}handle")
        }
    }

    fn fn_text(&self, decl: &FnDecl, indent: usize) -> String {
        let mut out = String::new();
        out.push_str(&decl.name);
        out.push_str(&generics_text(&decl.generics));
        out.push_str(" :: ");
        if decl.is_api || decl.is_abi {
            out.push_str("api");
            if decl.is_abi {
                out.push_str(" abi");
            } else if let Some(mode) = decl.boundary {
                out.push('(');
                out.push_str(mode.name());
                out.push(')');
            }
            out.push(' ');
        }
        if decl.ghost {
            out.push_str("spec ");
        }
        out.push('(');

        let params: Vec<String> = decl
            .params
            .iter()
            .map(|param| format!("{}: {}", param.name, type_text(&param.ty)))
            .collect();
        let param_close = self.attachment.param_close.get(&decl.span.start).copied();
        let commented = decl
            .params
            .iter()
            .any(|param| self.has_comments(param.span.start))
            || param_close.is_some_and(|end| self.has_trailing(end));
        if commented {
            out.push('\n');
            for (param, rendered) in decl.params.iter().zip(&params) {
                self.comments(&mut out, param.span.start, indent + 1);
                out.push_str(&pad(indent + 1));
                out.push_str(rendered);
                out.push_str(",\n");
            }
            if let Some(end) = param_close {
                self.trailing(&mut out, end, indent + 1);
            }
            out.push_str(&pad(indent));
            out.push(')');
        } else {
            out.push_str(&params.join(", "));
            out.push(')');
        }

        if let Some(ret) = &decl.ret {
            out.push_str(" -> ");
            out.push_str(&type_text(ret));
        }
        let header_end = self.attachment.fn_header_end.get(&decl.span.start).copied();
        let header_commented = header_end.is_some_and(|end| self.has_trailing(end));
        if let Some(end) = header_end.filter(|_| header_commented) {
            out.push('\n');
            self.trailing(&mut out, end, indent + 1);
            while out.ends_with('\n') {
                out.pop();
            }
        }
        let has_clauses = !decl.clauses.is_empty() || decl.decreases.is_some();
        if has_clauses {
            for clause in &decl.clauses {
                out.push('\n');
                out.push_str(&pad(indent + 1));
                out.push_str(clause.kind.keyword());
                out.push(' ');
                out.push_str(&self.expr(&clause.expr, indent + 1));
            }
            if let Some(decreases) = &decl.decreases {
                out.push('\n');
                out.push_str(&pad(indent + 1));
                out.push_str("decreases ");
                out.push_str(&self.expr(decreases, indent + 1));
            }
            if let Some(body) = &decl.body {
                out.push('\n');
                out.push_str(&pad(indent));
                out.push_str(&self.block(body, indent));
            }
            return out;
        }
        if let Some(body) = &decl.body {
            if header_commented {
                out.push('\n');
                out.push_str(&pad(indent));
            } else {
                out.push(' ');
            }
            out.push_str(&self.block(body, indent));
        }
        out
    }

    fn binding_text(&self, decl: &BindingDecl, indent: usize) -> String {
        let mut out = String::new();
        out.push_str(&decl.name);
        if let Some(ty) = &decl.ty {
            out.push_str(": ");
            out.push_str(&type_text(ty));
        }
        if let Some(value) = &decl.value {
            out.push_str(" :: ");
            out.push_str(&self.expr(value, indent));
        }
        out
    }

    fn test_text(&self, decl: &TestDecl, indent: usize) -> String {
        format!("{} :: test {}", decl.name, self.block(&decl.body, indent))
    }

    fn alias_text(&self, decl: &TypeAliasDecl) -> String {
        format!(
            "{}{} :: {}",
            decl.name,
            generics_text(&decl.generics),
            type_text(&decl.target)
        )
    }

    fn refine_text(&self, decl: &RefineDecl, indent: usize) -> String {
        let mut out = String::new();
        out.push_str(&decl.name);
        out.push_str(&generics_text(&decl.generics));
        out.push_str(" :: ");
        if decl.is_api {
            out.push_str("api ");
        }
        out.push_str("refine ");
        out.push_str(&type_text(&decl.base));
        out.push_str(" where ");
        out.push_str(&self.expr(&decl.predicate, indent));
        out
    }

    fn model_text(&self, decl: &ModelDecl, indent: usize) -> String {
        let mut out = String::new();
        out.push_str(&decl.name);
        out.push_str(" :: ");
        if decl.is_api {
            out.push_str("api ");
        }
        out.push_str("verify.model {\n");
        let inner = indent + 1;
        let field = |out: &mut String, name: &str, value: String| {
            out.push_str(&pad(inner));
            out.push_str(name);
            out.push_str(": ");
            out.push_str(&value);
            out.push('\n');
        };
        field(&mut out, "state", type_text(&decl.state));
        field(&mut out, "action", type_text(&decl.action));
        field(&mut out, "init", self.expr(&decl.init, inner));
        field(&mut out, "actions", self.expr(&decl.actions, inner));
        field(&mut out, "step", self.expr(&decl.step, inner));
        field(&mut out, "check", self.expr(&decl.check, inner));
        if let Some(limits) = &decl.limits {
            field(&mut out, "limits", self.expr(limits, inner));
        }
        out.push_str(&pad(indent));
        out.push('}');
        out
    }

    fn enum_text(&self, decl: &EnumDecl, indent: usize) -> String {
        let mut head = String::new();
        head.push_str(&decl.name);
        head.push_str(&generics_text(&decl.generics));
        head.push_str(" :: ");
        if decl.is_api || decl.is_abi {
            head.push_str("api ");
        }
        if decl.is_abi {
            head.push_str("abi ");
        }
        head.push_str("enum");

        let inner = indent + 1;
        let mut body = String::new();
        for variant in &decl.variants {
            self.comments(&mut body, variant.span.start, inner);
            body.push_str(&pad(inner));
            body.push_str(&variant.name);
            if !variant.payload.is_empty() {
                let payload: Vec<String> = variant.payload.iter().map(type_text).collect();
                body.push('(');
                body.push_str(&payload.join(", "));
                body.push(')');
            }
            body.push('\n');
        }
        self.trailing(&mut body, decl.span.end, inner);

        let mut out = if body.is_empty() {
            format!("{head} {{}}")
        } else {
            format!("{head} {{\n{body}{}}}", pad(indent))
        };
        if let Some(invariant) = &decl.invariant {
            out.push_str(" invariant ");
            out.push_str(&self.expr(invariant, indent));
        }
        out
    }

    fn block(&self, block: &Block, indent: usize) -> String {
        let has_trailing = self
            .attachment
            .trailing
            .get(&block.span.end)
            .is_some_and(|comments| !comments.is_empty());
        if block.stmts.is_empty() && !has_trailing {
            return "{}".to_string();
        }
        let mut out = String::from("{\n");
        let mut previous_end: Option<usize> = None;
        for stmt in &block.stmts {
            if previous_end.is_some_and(|end| self.blank_line_between(end, stmt.span().start)) {
                out.push('\n');
            }
            self.comments(&mut out, stmt.span().start, indent + 1);
            out.push_str(&pad(indent + 1));
            out.push_str(&self.stmt_text(stmt, indent + 1));
            out.push('\n');
            previous_end = Some(stmt.span().end);
        }
        self.trailing(&mut out, block.span.end, indent + 1);
        out.push_str(&pad(indent));
        out.push('}');
        out
    }

    /// Did the source keep a blank line between two statements? A blank line
    /// collapses to one, and excess blank lines are already ignored because
    /// this only asks whether one exists.
    fn blank_line_between(&self, start: usize, end: usize) -> bool {
        let Some(src) = self.src else {
            return false;
        };
        let end = end.min(src.len());
        let start = start.min(end);
        let mut lines = src[start..end].split('\n');
        // The first piece is the rest of the previous statement's line.
        lines.next();
        let mut previous = None;
        for line in lines {
            if previous.is_some_and(|line: &str| line.trim().is_empty()) {
                return true;
            }
            previous = Some(line);
        }
        false
    }

    fn stmt_text(&self, stmt: &Stmt, indent: usize) -> String {
        match stmt {
            Stmt::Let {
                mutable,
                name,
                ty,
                value,
                ..
            } => {
                let mut out = String::new();
                out.push_str(name);
                if let Some(ty) = ty {
                    out.push_str(": ");
                    out.push_str(&type_text(ty));
                }
                out.push_str(if *mutable { " := " } else { " :: " });
                out.push_str(&self.expr(value, indent));
                out
            }
            Stmt::Assign { name, value, .. } => {
                format!("{name} = {}", self.expr(value, indent))
            }
            Stmt::LetDestructure {
                mutable,
                path,
                fields,
                value,
                ..
            } => {
                let rendered = destructure_fields_text(fields);
                let op = if *mutable { ":=" } else { "::" };
                format!(
                    "{} {{ {} }} {op} {}",
                    path.join("."),
                    rendered,
                    self.expr(value, indent)
                )
            }
            Stmt::Break { .. } => "break".to_string(),
            Stmt::Continue { .. } => "continue".to_string(),
            Stmt::Return { value: None, .. } => "return".to_string(),
            Stmt::Return {
                value: Some(value), ..
            } => format!("return {}", self.expr(value, indent)),
            Stmt::For {
                var,
                iter,
                invariant,
                decreases,
                body,
                ..
            } => {
                let mut out = format!("for {var} in {}", self.expr(iter, indent));
                if let Some(invariant) = invariant {
                    out.push_str(" invariant ");
                    out.push_str(&self.expr(invariant, indent));
                }
                if let Some(decreases) = decreases {
                    out.push_str(" decreases ");
                    out.push_str(&self.expr(decreases, indent));
                }
                out.push(' ');
                out.push_str(&self.block(body, indent));
                out
            }
            Stmt::While {
                cond,
                invariant,
                decreases,
                body,
                ..
            } => {
                let mut out = format!("while {}", self.expr(cond, indent));
                if let Some(invariant) = invariant {
                    out.push_str(" invariant ");
                    out.push_str(&self.expr(invariant, indent));
                }
                if let Some(decreases) = decreases {
                    out.push_str(" decreases ");
                    out.push_str(&self.expr(decreases, indent));
                }
                out.push(' ');
                out.push_str(&self.block(body, indent));
                out
            }
            Stmt::Expr(expr) => self.expr(expr, indent),
        }
    }

    fn expr_with_min(&self, value: &Expr, indent: usize, min: u8) -> String {
        let text = self.expr(value, indent);
        if precedence(value) < min {
            format!("({text})")
        } else {
            text
        }
    }

    fn expr(&self, value: &Expr, indent: usize) -> String {
        match value {
            Expr::Int { raw, .. } | Expr::Decimal { raw, .. } => raw.clone(),
            Expr::Str { value, .. } => format!("\"{}\"", escape_string(value)),
            Expr::Bytes { value, .. } => format!("b\"{}\"", escape_bytes(value)),
            Expr::Bool { value, .. } => value.to_string(),
            Expr::NoneLit { .. } => "None".to_string(),
            Expr::Ident { name, .. } => name.clone(),
            Expr::List { items, span } => self.list_text(items, *span, indent),
            Expr::Dict { entries, span } => self.dict_text(entries, *span, indent),
            Expr::Index { base, index, .. } => format!(
                "{}[{}]",
                self.expr_with_min(base, indent, 13),
                self.expr(index, indent)
            ),
            Expr::Call { callee, args, span } => self.call_text(callee, args, *span, indent),
            Expr::Field { base, name, .. } => {
                format!("{}.{}", self.expr_with_min(base, indent, 13), name)
            }
            Expr::Try { value, .. } => format!("{}?", self.expr_with_min(value, indent, 13)),
            Expr::Template { parts, exprs, .. } => self.template_text(parts, exprs, indent),
            Expr::TaggedTemplate {
                tag, parts, exprs, ..
            } => format!(
                "{}{}",
                self.expr_with_min(tag, indent, 13),
                self.template_text(parts, exprs, indent)
            ),
            Expr::Jsx(element) => self.jsx_text(element, indent),
            Expr::Lambda { params, body, span } => {
                let body_start = match body {
                    LambdaBody::Expr(inner) => inner.span().start,
                    LambdaBody::Block(block) => block.span.start,
                };
                let has_body_comments = self.has_comments(body_start);
                let body_text = match body {
                    LambdaBody::Expr(body) => self.expr_with_min(body, indent, 1),
                    LambdaBody::Block(body) => self.block(body, indent),
                };
                let body_block = if has_body_comments {
                    let mut out = String::from("\n");
                    self.comments(&mut out, body_start, indent + 1);
                    out.push_str(&pad(indent + 1));
                    out.push_str(&body_text);
                    out
                } else {
                    format!(" {body_text}")
                };
                let rendered: Vec<String> = params
                    .iter()
                    .map(|param| match &param.ty {
                        Some(ty) => format!("{}: {}", param.name, type_text(ty)),
                        None => param.name.clone(),
                    })
                    .collect();
                let param_close = self.attachment.param_close.get(&span.start).copied();
                let commented = params
                    .iter()
                    .any(|param| self.has_comments(param.span.start))
                    || param_close.is_some_and(|end| self.has_trailing(end));
                if commented {
                    let mut out = String::from("(\n");
                    for (param, rendered) in params.iter().zip(&rendered) {
                        self.comments(&mut out, param.span.start, indent + 1);
                        out.push_str(&pad(indent + 1));
                        out.push_str(rendered);
                        out.push_str(",\n");
                    }
                    if let Some(end) = param_close {
                        self.trailing(&mut out, end, indent + 1);
                    }
                    out.push_str(&pad(indent));
                    out.push_str(&format!(") =>{body_block}"));
                    out
                } else {
                    format!("({}) =>{body_block}", rendered.join(", "))
                }
            }
            Expr::If {
                cond,
                then_block,
                else_branch,
                ..
            } => {
                let mut out = format!(
                    "if {} {}",
                    self.expr(cond, indent),
                    self.block(then_block, indent)
                );
                match else_branch {
                    None => {}
                    Some(ElseBranch::Block(body)) => {
                        out.push_str(" else ");
                        out.push_str(&self.block(body, indent));
                    }
                    Some(ElseBranch::If(nested)) => {
                        out.push_str(" else ");
                        out.push_str(&self.expr(nested, indent));
                    }
                }
                out
            }
            Expr::Match {
                scrutinee,
                arms,
                span,
            } => {
                let mut out = format!("match {} {{\n", self.expr(scrutinee, indent));
                for arm in arms {
                    self.comments(&mut out, arm.pattern.span().start, indent + 1);
                    out.push_str(&pad(indent + 1));
                    out.push_str(&pattern_text(&arm.pattern));
                    if let Some(guard) = &arm.guard {
                        out.push_str(" if ");
                        out.push_str(&self.expr(guard, indent + 1));
                    }
                    out.push_str(" => ");
                    match &arm.body {
                        MatchBody::Expr(body) => out.push_str(&self.expr(body, indent + 1)),
                        MatchBody::Block(body) => out.push_str(&self.block(body, indent + 1)),
                    }
                    out.push('\n');
                }
                self.trailing(&mut out, span.end, indent + 1);
                out.push_str(&pad(indent));
                out.push('}');
                out
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let prec = match op {
                    BinOp::Or => 1,
                    BinOp::And => 2,
                    BinOp::Eq | BinOp::Ne => 3,
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 4,
                    BinOp::BitOr => 5,
                    BinOp::BitXor => 6,
                    BinOp::BitAnd => 7,
                    BinOp::Shl | BinOp::Shr => 8,
                    BinOp::Add | BinOp::Sub => 9,
                    BinOp::Mul | BinOp::Div | BinOp::Rem => 10,
                };
                format!(
                    "{} {} {}",
                    self.expr_with_min(lhs, indent, prec),
                    binop_symbol(*op),
                    self.expr_with_min(rhs, indent, prec + 1)
                )
            }
            Expr::Unary { op, value, .. } => match op {
                UnOp::Not => format!("!{}", self.expr_with_min(value, indent, 11)),
                UnOp::Neg => format!("-{}", self.expr_with_min(value, indent, 11)),
                UnOp::BitNot => format!("~{}", self.expr_with_min(value, indent, 11)),
            },
        }
    }

    fn list_text(&self, items: &[Expr], span: Span, indent: usize) -> String {
        if items.is_empty() {
            if self.has_trailing(span.end) {
                let mut out = String::from("[\n");
                self.trailing(&mut out, span.end, indent + 1);
                out.push_str(&pad(indent));
                out.push(']');
                return out;
            }
            return "[]".to_string();
        }
        let rendered: Vec<String> = items
            .iter()
            .map(|item| self.expr(item, indent + 1))
            .collect();
        let commented = items
            .iter()
            .any(|item| self.has_comments(item.span().start))
            || self.has_trailing(span.end);
        let single = format!("[{}]", rendered.join(", "));
        if !commented && fits_at(indent, &single) {
            return single;
        }
        let mut out = String::from("[\n");
        for (item, rendered) in items.iter().zip(&rendered) {
            self.comments(&mut out, item.span().start, indent + 1);
            out.push_str(&pad(indent + 1));
            out.push_str(rendered);
            out.push_str(",\n");
        }
        self.trailing(&mut out, span.end, indent + 1);
        out.push_str(&pad(indent));
        out.push(']');
        out
    }

    fn dict_text(&self, entries: &[(Expr, Expr)], span: Span, indent: usize) -> String {
        if entries.is_empty() {
            if self.has_trailing(span.end) {
                let mut out = String::from("[\n");
                self.trailing(&mut out, span.end, indent + 1);
                out.push_str(&pad(indent));
                out.push_str(":]");
                return out;
            }
            return "[:]".to_string();
        }
        let rendered: Vec<String> = entries
            .iter()
            .map(|(key, value)| {
                format!(
                    "{}: {}",
                    self.expr(key, indent + 1),
                    self.expr(value, indent + 1)
                )
            })
            .collect();
        let commented = entries
            .iter()
            .any(|(key, _)| self.has_comments(key.span().start))
            || self.has_trailing(span.end);
        let single = format!("[{}]", rendered.join(", "));
        if !commented && fits_at(indent, &single) {
            return single;
        }
        let mut out = String::from("[\n");
        for ((key, _), rendered) in entries.iter().zip(&rendered) {
            self.comments(&mut out, key.span().start, indent + 1);
            out.push_str(&pad(indent + 1));
            out.push_str(rendered);
            out.push_str(",\n");
        }
        self.trailing(&mut out, span.end, indent + 1);
        out.push_str(&pad(indent));
        out.push(']');
        out
    }

    fn call_text(&self, callee: &Expr, args: &Args, span: Span, indent: usize) -> String {
        let head = self.expr_with_min(callee, indent, 13);
        let (rendered, starts): (Vec<String>, Vec<usize>) = match args {
            Args::Empty => (Vec::new(), Vec::new()),
            Args::Positional(items) => (
                items
                    .iter()
                    .map(|item| self.expr(item, indent + 1))
                    .collect(),
                items.iter().map(|item| item.span().start).collect(),
            ),
            Args::Named(items) => (
                items
                    .iter()
                    .map(|item| format!("{}: {}", item.name, self.expr(&item.value, indent + 1)))
                    .collect(),
                items.iter().map(|item| item.span.start).collect(),
            ),
        };

        let trailing = self.has_trailing(span.end);
        if rendered.is_empty() {
            if trailing {
                let mut out = format!("{head}(\n");
                self.trailing(&mut out, span.end, indent + 1);
                out.push_str(&pad(indent));
                out.push(')');
                return out;
            }
            return format!("{head}()");
        }
        let commented = starts.iter().any(|start| self.has_comments(*start)) || trailing;
        let single = format!("{head}({})", rendered.join(", "));
        if !commented && fits_at(indent, &single) {
            return single;
        }

        let mut out = format!("{head}(\n");
        for (item, start) in rendered.iter().zip(&starts) {
            self.comments(&mut out, *start, indent + 1);
            out.push_str(&pad(indent + 1));
            out.push_str(item);
            out.push_str(",\n");
        }
        self.trailing(&mut out, span.end, indent + 1);
        out.push_str(&pad(indent));
        out.push(')');
        out
    }

    fn template_text(&self, parts: &[String], exprs: &[Expr], indent: usize) -> String {
        let mut out = String::from("`");
        for (index, part) in parts.iter().enumerate() {
            out.push_str(&escape_template(part));
            if let Some(inner) = exprs.get(index) {
                out.push_str("${");
                out.push_str(&self.expr(inner, indent));
                out.push('}');
            }
        }
        out.push('`');
        out
    }

    fn jsx_text(&self, element: &JsxElement, indent: usize) -> String {
        let mut out = format!("<{}", element.path.join("."));
        for attr in &element.attrs {
            out.push(' ');
            out.push_str(&attr.name);
            out.push('=');
            match &attr.value {
                JsxAttrValue::Str(value) => {
                    out.push('"');
                    out.push_str(&escape_string(value));
                    out.push('"');
                }
                JsxAttrValue::Expr(value) => {
                    out.push('{');
                    out.push_str(&self.expr(value, indent));
                    out.push('}');
                }
            }
        }

        if element.self_closing {
            out.push_str(" />");
            return out;
        }

        if element.children.is_empty() {
            out.push('>');
            out.push_str(&format!("</{}>", element.path.join(".")));
            return out;
        }

        let has_text = element
            .children
            .iter()
            .any(|child| matches!(child, JsxChild::Text(_)));
        let inline: String = element
            .children
            .iter()
            .map(|child| self.jsx_child_text(child, indent))
            .collect();

        let single = format!("{out}>{inline}</{}>", element.path.join("."));
        if has_text || fits_at(indent, &single) {
            return single;
        }

        out.push_str(">\n");
        for child in &element.children {
            out.push_str(&pad(indent + 1));
            out.push_str(&self.jsx_child_text(child, indent + 1));
            out.push('\n');
        }
        out.push_str(&pad(indent));
        out.push_str(&format!("</{}>", element.path.join(".")));
        out
    }

    fn jsx_child_text(&self, child: &JsxChild, indent: usize) -> String {
        match child {
            JsxChild::Element(element) => self.jsx_text(element, indent),
            JsxChild::Text(text) => text.clone(),
            JsxChild::Expr(value) => format!("{{{}}}", self.expr(value, indent)),
        }
    }
}

fn generics_text(generics: &[String]) -> String {
    if generics.is_empty() {
        String::new()
    } else {
        format!("<{}>", generics.join(", "))
    }
}

fn type_text(ty: &Type) -> String {
    let has_suffix = !ty.array_dims.is_empty() || ty.optional;
    let mut out = if ty.is_fn {
        let args: Vec<String> = ty.args.iter().map(type_text).collect();
        let mut fn_text = format!("({})", args.join(", "));
        if let Some(ret) = &ty.ret {
            fn_text.push_str(" -> ");
            fn_text.push_str(&type_text(ret));
        }
        if has_suffix {
            format!("({fn_text})")
        } else {
            fn_text
        }
    } else {
        let mut out = ty.path.join(".");
        if !ty.decimal_args.is_empty() {
            out.push('<');
            out.push_str(&ty.decimal_args.join(", "));
            out.push('>');
        } else if !ty.args.is_empty() {
            let args: Vec<String> = ty.args.iter().map(type_text).collect();
            out.push('<');
            out.push_str(&args.join(", "));
            out.push('>');
        }
        out
    };
    for (index, length) in ty.array_dims.iter().enumerate() {
        out.push('[');
        if let Some(raw) = ty.array_dim_spellings.get(index) {
            out.push_str(raw);
        } else {
            out.push_str(&length.to_string());
        }
        out.push(']');
    }
    if ty.optional {
        out.push('?');
    }
    out
}

fn precedence(expr: &Expr) -> u8 {
    match expr {
        Expr::Binary { op, .. } => match op {
            BinOp::Or => 1,
            BinOp::And => 2,
            BinOp::Eq | BinOp::Ne => 3,
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 4,
            BinOp::BitOr => 5,
            BinOp::BitXor => 6,
            BinOp::BitAnd => 7,
            BinOp::Shl | BinOp::Shr => 8,
            BinOp::Add | BinOp::Sub => 9,
            BinOp::Mul | BinOp::Div | BinOp::Rem => 10,
        },
        Expr::Unary { .. } => 11,
        Expr::If { .. } | Expr::Match { .. } | Expr::Lambda { .. } => 0,
        _ => 13,
    }
}

fn binop_symbol(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
    }
}

fn literal_pattern_text(expr: &Expr) -> String {
    match expr {
        Expr::Int { raw, .. } | Expr::Decimal { raw, .. } => raw.clone(),
        Expr::Str { value, .. } => format!("\"{}\"", escape_string(value)),
        Expr::Bytes { value, .. } => format!("b\"{}\"", escape_bytes(value)),
        Expr::Bool { value, .. } => value.to_string(),
        Expr::Unary {
            op: UnOp::Neg,
            value,
            ..
        } => format!("-{}", literal_pattern_text(value)),
        _ => String::new(),
    }
}

fn pattern_text(pattern: &Pattern) -> String {
    match pattern {
        Pattern::Wildcard { .. } => "_".to_string(),
        Pattern::NoneLit { .. } => "None".to_string(),
        Pattern::Struct { path, fields, .. } => {
            if fields.is_empty() {
                return format!("{} {{}}", path.join("."));
            }
            let rendered: Vec<String> = fields
                .iter()
                .map(|(field, pattern)| match pattern {
                    Pattern::Variant { path, args, .. }
                        if path.len() == 1 && path[0] == *field && args.is_empty() =>
                    {
                        field.clone()
                    }
                    other => format!("{field}: {}", pattern_text(other)),
                })
                .collect();
            format!("{} {{ {} }}", path.join("."), rendered.join(", "))
        }
        Pattern::Literal { value, .. } => literal_pattern_text(value),
        Pattern::Or { patterns, .. } => patterns
            .iter()
            .map(pattern_text)
            .collect::<Vec<_>>()
            .join(" | "),
        Pattern::Variant { path, args, .. } => {
            let mut out = path.join(".");
            if !args.is_empty() {
                let rendered: Vec<String> = args.iter().map(pattern_text).collect();
                out.push('(');
                out.push_str(&rendered.join(", "));
                out.push(')');
            }
            out
        }
    }
}

fn destructure_fields_text(fields: &[DestructureField]) -> String {
    fields
        .iter()
        .map(|field| match field {
            DestructureField::Binding { field, alias, .. } => match alias {
                Some(alias) if alias != field => format!("{field} as {alias}"),
                _ => field.clone(),
            },
            DestructureField::Nested {
                field,
                path,
                fields,
                ..
            } => format!(
                "{field}: {} {{ {} }}",
                path.join("."),
                destructure_fields_text(fields)
            ),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn escape_bytes(value: &[u8]) -> String {
    let mut out = String::new();
    for &byte in value {
        match byte {
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            0x20..=0x7e => out.push(byte as char),
            other => out.push_str(&format!("\\x{other:02x}")),
        }
    }
    out
}

fn escape_string(input: &str) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out
}

fn escape_template(input: &str) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '`' => out.push_str("\\`"),
            '$' => out.push_str("\\$"),
            other => out.push(other),
        }
    }
    out
}
