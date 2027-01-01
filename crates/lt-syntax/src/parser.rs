//! Recursive-descent parser.
//!
//! Statement boundaries are newlines. A binary operator only continues an
//! expression when it sits on the same line as the previous token, or when we
//! are inside `(` / `[` / `${`. That single rule keeps `a` newline `-b` as two
//! statements while still allowing multi-line calls and templates.

use crate::ast::*;
use crate::diagnostics::Diagnostic;
use crate::ints::{parse_integer_magnitude, IntegerLiteralError};
use crate::span::Span;
use crate::token::{Token, TokenKind};

pub struct ParseOutput {
    pub file: File,
    pub diagnostics: Vec<Diagnostic>,
}

const INTERIOR_COMMENT_PREFIX: &str = "comments are not allowed inside";

/// Parse a whole `.lt` source file. Never panics; errors are collected.
pub fn parse(src: &str) -> ParseOutput {
    let (tokens, lex_errors) = crate::tokenize(src);
    let mut parser = Parser::new(src, tokens);
    let file = parser.parse_file();
    let mut diagnostics = lex_errors;
    for error in parser.errors {
        let duplicate_inline_comment = error.message.starts_with(INTERIOR_COMMENT_PREFIX)
            && diagnostics.iter().any(|existing| {
                existing.message == crate::lexer::INLINE_COMMENT_MESSAGE
                    && existing.span.start < error.span.end
                    && error.span.start < existing.span.end
            });
        if !duplicate_inline_comment {
            diagnostics.push(error);
        }
    }
    ParseOutput { file, diagnostics }
}

fn same_kind(a: &TokenKind, b: &TokenKind) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// Keywords that may stand in for a declaration name: none of them can begin a
/// statement, an expression, a type, or an item, so the position is unambiguous.
/// `from` is a plain identifier now, not a keyword.
const SOFT_KEYWORDS: &[&str] = &["in"];

/// `native` is contextual: it is an ordinary identifier everywhere except
/// after `::` in a package header, where it names the native package kind.
fn is_native_word(kind: &TokenKind) -> bool {
    matches!(kind, TokenKind::Ident(name) if name == "native")
}

fn is_package_kind_token(kind: &TokenKind) -> bool {
    matches!(kind, TokenKind::Package) || is_native_word(kind)
}

/// Ghost syntax keywords are contextual identifiers, never lexer keywords.
fn is_contextual_word(kind: &TokenKind, word: &str) -> bool {
    matches!(kind, TokenKind::Ident(name) if name == word)
}

/// True when `export` at `index` is the removed v5 prefix rather than an
/// ordinary identifier (e.g. `export<T> ::` or source package `export { X }`).
fn is_legacy_export_prefix_at(tokens: &[Token], index: usize) -> bool {
    if !tokens
        .get(index)
        .is_some_and(|token| is_contextual_word(&token.kind, "export"))
    {
        return false;
    }
    match tokens.get(index + 1).map(|token| &token.kind) {
        Some(TokenKind::Api | TokenKind::Abi) => true,
        Some(kind) if is_soft_name_token(kind) && !is_contextual_word(kind, "as") => true,
        _ => false,
    }
}

/// Cap on parser recursion so deeply nested input reports a diagnostic instead
/// of overflowing the stack.
const MAX_PARSE_DEPTH: u32 = 64;

/// Where a name is being read, which decides how much a keyword may step in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NameScope {
    /// Only an identifier: type names, struct/enum/variant names, generic params.
    Strict,
    /// Identifiers plus `SOFT_KEYWORDS`: bindings, function names, packages.
    Soft,
    /// Any keyword, because the position already proves it is a name: after `.`,
    /// before `:`, and anywhere else the caller used lookahead.
    Any,
}

/// Is this token usable as a name at all (ignoring the keyword tier)?
fn is_name_token(kind: &TokenKind) -> bool {
    matches!(kind, TokenKind::Ident(_)) || kind.is_keyword()
}

/// Is this token a name that needs no lookahead to disambiguate?
fn is_soft_name_token(kind: &TokenKind) -> bool {
    match kind {
        TokenKind::Ident(_) => true,
        kind if kind.is_keyword() => SOFT_KEYWORDS.contains(&kind.spelling()),
        _ => false,
    }
}

fn is_taggable(expr: &Expr) -> bool {
    matches!(expr, Expr::Ident { .. } | Expr::Field { .. })
}

fn binop_of(kind: &TokenKind) -> Option<(BinOp, u8)> {
    Some(match kind {
        TokenKind::PipePipe => (BinOp::Or, 1),
        TokenKind::AmpAmp => (BinOp::And, 2),
        TokenKind::EqEq => (BinOp::Eq, 3),
        TokenKind::BangEq => (BinOp::Ne, 3),
        TokenKind::Lt => (BinOp::Lt, 4),
        TokenKind::LtEq => (BinOp::Le, 4),
        TokenKind::Gt => (BinOp::Gt, 4),
        TokenKind::GtEq => (BinOp::Ge, 4),
        TokenKind::Pipe => (BinOp::BitOr, 5),
        TokenKind::Caret => (BinOp::BitXor, 6),
        TokenKind::Amp => (BinOp::BitAnd, 7),
        TokenKind::Shl => (BinOp::Shl, 8),
        TokenKind::Shr => (BinOp::Shr, 8),
        TokenKind::Plus => (BinOp::Add, 9),
        TokenKind::Minus => (BinOp::Sub, 9),
        TokenKind::Star => (BinOp::Mul, 10),
        TokenKind::Slash => (BinOp::Div, 10),
        TokenKind::Percent => (BinOp::Rem, 10),
        _ => return None,
    })
}

/// For every opening delimiter token, record the index of its matching closer.
///
/// Each delimiter family has its own stack so a malformed brace never hides a
/// perfectly balanced parenthesised procedure header (and vice versa).  Missing
/// closers, stray closers, and interpolation tokens simply leave entries as
/// `None` instead of panicking or falling back to repeated linear scans.
fn build_delimiter_matches(tokens: &[Token]) -> Vec<Option<usize>> {
    let mut matches = vec![None; tokens.len()];
    let mut parens = Vec::new();
    let mut brackets = Vec::new();
    let mut braces = Vec::new();
    let mut interps = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        match &token.kind {
            TokenKind::LParen => parens.push(index),
            TokenKind::RParen => {
                if let Some(open) = parens.pop() {
                    matches[open] = Some(index);
                }
            }
            TokenKind::LBracket => brackets.push(index),
            TokenKind::RBracket => {
                if let Some(open) = brackets.pop() {
                    matches[open] = Some(index);
                }
            }
            TokenKind::LBrace => braces.push(index),
            TokenKind::RBrace => {
                if let Some(open) = braces.pop() {
                    matches[open] = Some(index);
                }
            }
            TokenKind::InterpStart => interps.push(index),
            TokenKind::InterpEnd => {
                if let Some(open) = interps.pop() {
                    matches[open] = Some(index);
                }
            }
            _ => {}
        }
    }
    matches
}

struct Parser<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    /// Precomputed matching-closer index for each opener token.
    matching_delimiters: Vec<Option<usize>>,
    pos: usize,
    errors: Vec<Diagnostic>,
    bracket_depth: u32,
    depth: u32,
    last_end: usize,
    last_end_line: u32,
    /// Accept `(params) -> body` as a lambda inside `verify.model` fields
    /// (the locked D9 example uses `->`), while ordinary LT keeps `=>`.
    allow_arrow_lambda: bool,
    /// Next id for a multi-spec `:: import` declaration group.
    next_import_group: u32,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str, tokens: Vec<Token>) -> Self {
        let matching_delimiters = build_delimiter_matches(&tokens);
        Self {
            src,
            tokens,
            matching_delimiters,
            pos: 0,
            errors: Vec::new(),
            bracket_depth: 0,
            depth: 0,
            last_end: 0,
            last_end_line: 1,
            allow_arrow_lambda: false,
            next_import_group: 0,
        }
    }

    fn enter_depth(&mut self, what: &str) -> bool {
        if self.depth >= MAX_PARSE_DEPTH {
            self.error_here(format!("{what} is nested too deeply"));
            false
        } else {
            self.depth += 1;
            true
        }
    }

    fn leave_depth(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    // ------------------------------------------------------------ tokens

    fn peek(&self) -> &Token {
        let last = self.tokens.len().saturating_sub(1);
        &self.tokens[self.pos.min(last)]
    }

    fn peek_at(&self, n: usize) -> &Token {
        let last = self.tokens.len().saturating_sub(1);
        &self.tokens[(self.pos + n).min(last)]
    }

    fn at(&self, kind: &TokenKind) -> bool {
        same_kind(&self.peek().kind, kind)
    }

    fn at_eof(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }

    fn bump(&mut self) -> Token {
        let token = self.peek().clone();
        if !matches!(token.kind, TokenKind::Eof) {
            self.pos += 1;
            self.last_end = token.span.end;
            self.last_end_line =
                token.line + token.span.text(self.src).matches('\n').count() as u32;
            match token.kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::InterpStart => {
                    self.bracket_depth += 1;
                }
                TokenKind::RParen | TokenKind::RBracket | TokenKind::InterpEnd => {
                    self.bracket_depth = self.bracket_depth.saturating_sub(1);
                }
                _ => {}
            }
        }
        token
    }

    fn eat(&mut self, kind: &TokenKind) -> Option<Token> {
        if self.at(kind) {
            Some(self.bump())
        } else {
            None
        }
    }

    fn expect(&mut self, kind: TokenKind, ctx: &str) -> Option<Token> {
        if self.at(&kind) {
            return Some(self.bump());
        }
        let token = self.peek().clone();
        let suffix = if ctx.is_empty() {
            String::new()
        } else {
            format!(" {ctx}")
        };
        self.error(
            format!(
                "expected {}{suffix}, found {}",
                kind.describe(),
                token.kind.describe()
            ),
            token.span,
            token.line,
            token.col,
        );
        None
    }

    /// Close a `<...>` type list. A `>>` token is split across two closes so
    /// nested generics keep working while shifts remain one token.
    fn expect_gt(&mut self, ctx: &str) -> Option<Token> {
        if self.at(&TokenKind::Shr) {
            // Represent one `>` now and leave the other for the enclosing close.
            let token = self.tokens[self.pos].clone();
            self.tokens[self.pos].kind = TokenKind::Gt;
            return Some(token);
        }
        self.expect(TokenKind::Gt, ctx)
    }

    fn expect_ident(&mut self, ctx: &str) -> Option<(String, Span)> {
        self.expect_name(ctx, NameScope::Strict)
    }

    /// A declaration name: an identifier, or a keyword that cannot begin a
    /// statement, expression, type, or item.
    fn expect_soft_name(&mut self, ctx: &str) -> Option<(String, Span)> {
        self.expect_name(ctx, NameScope::Soft)
    }

    /// An imported item name: ordinary/soft names plus the keyword-named
    /// `true`/`false` functions exported by the standard `expect` package.
    fn expect_import_item_name(&mut self, ctx: &str) -> Option<(String, Span)> {
        let token = self.peek().clone();
        if matches!(token.kind, TokenKind::True | TokenKind::False) {
            let word = token.kind.spelling();
            self.bump();
            return Some((word.to_string(), token.span));
        }
        self.expect_soft_name(ctx)
    }

    /// A name in a position that already proves it is a name (after `.`, before
    /// `:`), so every keyword is acceptable.
    fn expect_any_name(&mut self, ctx: &str) -> Option<(String, Span)> {
        self.expect_name(ctx, NameScope::Any)
    }

    fn expect_name(&mut self, ctx: &str, scope: NameScope) -> Option<(String, Span)> {
        let token = self.peek().clone();
        if let TokenKind::Ident(name) = token.kind.clone() {
            self.bump();
            return Some((name, token.span));
        }
        if token.kind.is_keyword() {
            let word = token.kind.spelling();
            let allowed = match scope {
                NameScope::Strict => false,
                NameScope::Soft => SOFT_KEYWORDS.contains(&word),
                NameScope::Any => true,
            };
            if allowed {
                self.bump();
                return Some((word.to_string(), token.span));
            }
            self.error(
                format!("`{word}` is a keyword; rename it to `{word}_`"),
                token.span,
                token.line,
                token.col,
            );
            return None;
        }
        let suffix = if ctx.is_empty() {
            String::new()
        } else {
            format!(" {ctx}")
        };
        self.error(
            format!(
                "expected an identifier{suffix}, found {}",
                self.peek().kind.describe()
            ),
            token.span,
            token.line,
            token.col,
        );
        None
    }

    /// Member names after `.` may collide with any keyword (`Expect.true`,
    /// `range.from`), because the position has already settled that it is a name.
    fn expect_member_name(&mut self, ctx: &str) -> Option<(String, Span)> {
        self.expect_any_name(ctx)
    }

    fn error(&mut self, message: impl Into<String>, span: Span, line: u32, col: u32) {
        self.errors
            .push(Diagnostic::error(message, span, line, col));
    }

    fn error_here(&mut self, message: impl Into<String>) {
        let token = self.peek().clone();
        self.error(message, token.span, token.line, token.col);
    }

    /// May this token continue the previous line's expression?
    fn continuation_ok(&self, line: u32) -> bool {
        self.bracket_depth > 0 || line == self.last_end_line
    }

    /// Binding, destructuring, and assignment values must start on the same
    /// line as their operator.
    fn require_same_line(&mut self, op: &str) {
        if !self.at_eof() && self.peek().line != self.last_end_line {
            let token = self.peek().clone();
            let (line, col) = self.position(token.span.start);
            self.error(
                format!("the value after `{op}` must start on the same line"),
                token.span,
                line,
                col,
            );
        }
    }

    /// Is the given 1-based source line empty or whitespace only?
    fn line_is_blank(&self, line: u32) -> bool {
        self.src
            .lines()
            .nth(line.saturating_sub(1) as usize)
            .is_none_or(|text| text.trim().is_empty())
    }

    /// The 1-based line and column of a byte offset in the source.
    fn position(&self, offset: usize) -> (u32, u32) {
        let offset = offset.min(self.src.len());
        let before = &self.src[..offset];
        let line = before.matches('\n').count() as u32 + 1;
        let rest = before.rsplit_once('\n').map_or(before, |(_, rest)| rest);
        (line, rest.chars().count() as u32 + 1)
    }

    // ------------------------------------------------------------- file

    fn parse_file(&mut self) -> File {
        let mut packages = Vec::new();
        while !self.at_eof() {
            let before = self.pos;
            let old_import_start = self.at_legacy_import_prefix()
                || (self.at_contextual("export")
                    && (is_contextual_word(&self.peek_at(1).kind, "import")
                        || matches!(self.peek_at(1).kind, TokenKind::Use)));
            if self.at(&TokenKind::Use) || old_import_start {
                self.error_here(if self.at_contextual("import") || self.at_contextual("export") {
                    "imports must be declared inside a package, before the first non-import item; the `import` keyword is now `use`"
                } else {
                    "use declarations must be declared inside a package, before the first non-use item"
                });
                self.skip_line();
            } else if self.at(&TokenKind::Expose) {
                self.error_here(
                    "`expose` clauses must be declared inside a package, after its items",
                );
                self.skip_line();
            } else if self.at(&TokenKind::Api) {
                self.error_here(
                    "package declarations take no `api` modifiers; write `name :: package { ... }`",
                );
                self.skip_line();
            } else if self.at(&TokenKind::Abi) {
                self.error_here(
                    "package declarations take no `abi` modifiers; write `name :: package { ... }`",
                );
                self.skip_line();
            } else if self.starts_package_decl() {
                if let Some(package) = self.parse_package() {
                    packages.push(package);
                }
            } else if self.at_contextual("export") {
                self.error_here(
                    "`export` was removed; expose package items in a trailing `expose { ... }` block",
                );
                self.skip_line();
            } else {
                self.error_here(
                    "expected a package declaration: `name :: package { ... }` or `name :: native { ... }`",
                );
                self.recover_item();
            }
            if self.at_eof() {
                break;
            }
            if self.pos == before {
                self.bump();
            }
        }

        File {
            imports: Vec::new(),
            packages,
            span: Span::new(0, self.src.len()),
        }
    }

    fn starts_package_decl(&self) -> bool {
        if !(is_soft_name_token(&self.peek().kind)
            && (same_kind(&self.peek_at(1).kind, &TokenKind::ColonColon)
                || same_kind(&self.peek_at(1).kind, &TokenKind::ColonEq))
            && is_package_kind_token(&self.peek_at(2).kind))
        {
            return false;
        }
        // `native` is a contextual name, so only `name :: native {` is a
        // package header; `name :: native` can still be an expression.
        if is_native_word(&self.peek_at(2).kind) {
            same_kind(&self.peek_at(3).kind, &TokenKind::LBrace)
        } else {
            true
        }
    }

    fn reject_nested_package(&mut self) {
        self.error_here(
            "packages cannot be nested inside another package; declare each package at the top level",
        );
        let mut brace = None;
        let mut index = self.pos;
        while let Some(token) = self.tokens.get(index) {
            match token.kind {
                TokenKind::LBrace => {
                    brace = Some(index);
                    break;
                }
                TokenKind::RBrace | TokenKind::Eof => break,
                _ => index += 1,
            }
        }
        if let Some(open) = brace {
            if let Some(close) = self.matching_delimiters.get(open).copied().flatten() {
                while self.pos <= close && !self.at_eof() {
                    self.bump();
                }
                return;
            }
        }
        self.skip_line();
    }

    fn recover_item(&mut self) {
        while !self.at_eof() {
            if self.starts_package_decl() {
                return;
            }
            self.bump();
        }
    }

    /// Token immediately after the `)` matching the `(` at `self.pos`.
    fn token_after_matching_paren(&self) -> Option<&Token> {
        if !same_kind(&self.peek().kind, &TokenKind::LParen) {
            return None;
        }
        let close = self.matching_delimiters.get(self.pos).copied().flatten()?;
        self.tokens.get(close + 1)
    }

    /// `( … ) =>` starts a procedure literal in expression position.
    fn lambda_follows(&self) -> bool {
        self.token_after_matching_paren().is_some_and(|token| {
            same_kind(&token.kind, &TokenKind::FatArrow)
                || (self.allow_arrow_lambda && same_kind(&token.kind, &TokenKind::Arrow))
        })
    }

    /// `( … ) -> Ret {` or `( … ) {` is a named procedure declaration.
    fn procedure_decl_follows(&self) -> bool {
        self.procedure_decl_follows_at(self.pos)
    }

    /// Distinguish a procedure declaration with a body/contract from a Type
    /// alias whose target is a function type: `Name :: () -> Ret { ... }` vs
    /// `Name :: (A) -> Ret`.
    fn procedure_with_body_follows(&self) -> bool {
        let Some(close) = self.matching_delimiters.get(self.pos).copied().flatten() else {
            return false;
        };
        let Some(next) = self.tokens.get(close + 1) else {
            return false;
        };
        if same_kind(&next.kind, &TokenKind::LBrace) {
            return true;
        }
        if matches!(
            &next.kind,
            TokenKind::Ident(word)
                if matches!(
                    word.as_str(),
                    "requires" | "ensures" | "assume" | "decreases"
                )
        ) {
            return true;
        }
        if !same_kind(&next.kind, &TokenKind::Arrow) {
            return false;
        }
        let signature_line = next.line;
        let mut index = close + 2;
        while let Some(token) = self.tokens.get(index) {
            if same_kind(&token.kind, &TokenKind::LBrace) {
                return true;
            }
            if token.line > signature_line {
                return matches!(
                    &token.kind,
                    TokenKind::Ident(word)
                        if matches!(
                            word.as_str(),
                            "requires" | "ensures" | "assume" | "decreases"
                        )
                );
            }
            index += 1;
        }
        false
    }

    /// Whether the tokens after an uppercase-only LHS look like a type alias
    /// target rather than a binding initializer. A single uppercase type name
    /// (including fixed-width integers such as `U64`) or a function type can
    /// never be a bare value expression, while `Color.Red` and `User(...)` are
    /// valid expression forms and stay bindings.
    fn uppercase_alias_target_follows(&self) -> bool {
        match &self.peek().kind {
            TokenKind::Ident(target) => {
                let starts_upper = target
                    .chars()
                    .next()
                    .is_some_and(|ch| ch.is_ascii_uppercase());
                let builtin_upper = matches!(
                    target.as_str(),
                    "U8" | "U16" | "U32" | "U64" | "U128" | "I8" | "I16" | "I32" | "I64" | "I128"
                );
                let type_like = starts_upper
                    && (target.chars().any(|ch| ch.is_ascii_lowercase()) || builtin_upper);
                type_like && !matches!(self.peek_at(1).kind, TokenKind::Dot | TokenKind::LParen)
            }
            TokenKind::LParen => {
                !self.procedure_with_body_follows()
                    && self
                        .token_after_matching_paren()
                        .is_some_and(|token| same_kind(&token.kind, &TokenKind::Arrow))
            }
            _ => false,
        }
    }

    fn procedure_decl_follows_at(&self, paren_index: usize) -> bool {
        let Some(close) = self.matching_delimiters.get(paren_index).copied().flatten() else {
            return false;
        };
        let Some(next) = self.tokens.get(close + 1) else {
            return false;
        };
        same_kind(&next.kind, &TokenKind::Arrow)
            || same_kind(&next.kind, &TokenKind::LBrace)
            || matches!(
                &next.kind,
                TokenKind::Ident(word)
                    if matches!(
                        word.as_str(),
                        "requires" | "ensures" | "assume" | "decreases"
                    )
            )
    }

    fn at_contextual(&self, word: &str) -> bool {
        is_contextual_word(&self.peek().kind, word)
    }

    fn contextual_at(&self, n: usize, word: &str) -> bool {
        is_contextual_word(&self.peek_at(n).kind, word)
    }

    /// `name :: refine Base where ...` — `refine` is contextual; a binding
    /// whose value merely starts with an identifier named `refine` stays a
    /// binding when the next token cannot begin a type.
    fn refine_follows(&self) -> bool {
        if !self.at_contextual("refine") {
            return false;
        }
        let next = self.peek_at(1);
        if !is_soft_name_token(&next.kind) {
            return false;
        }
        // A `where` may wrap onto a following line; a binding such as
        // `Y :: refine(1)` is still rejected by the name check above.
        let mut n = 2usize;
        while n <= 40 {
            let tok = self.peek_at(n);
            if same_kind(&tok.kind, &TokenKind::Eof) {
                return false;
            }
            if is_contextual_word(&tok.kind, "where") {
                return true;
            }
            if same_kind(&tok.kind, &TokenKind::LBrace) {
                return false;
            }
            n += 1;
        }
        false
    }

    /// `name :: verify.model { ... }` — all three words are contextual.
    fn model_follows(&self) -> bool {
        self.at_contextual("verify")
            && same_kind(&self.peek_at(1).kind, &TokenKind::Dot)
            && self.contextual_at(2, "model")
            && same_kind(&self.peek_at(3).kind, &TokenKind::LBrace)
    }

    /// `name :: spec (params) -> Ret { ... }` — a ghost specification helper.
    fn ghost_fn_follows(&self) -> bool {
        self.at_contextual("spec")
            && same_kind(&self.peek_at(1).kind, &TokenKind::LParen)
            && self.procedure_decl_follows_at(self.pos + 1)
    }

    fn contextual_clause_keyword(&self) -> Option<String> {
        let TokenKind::Ident(name) = &self.peek().kind else {
            return None;
        };
        if matches!(
            name.as_str(),
            "requires" | "ensures" | "assume" | "decreases"
        ) && !matches!(
            self.peek_at(1).kind,
            TokenKind::Colon | TokenKind::ColonColon | TokenKind::ColonEq | TokenKind::Lt
        ) {
            Some(name.clone())
        } else {
            None
        }
    }

    /// Source-first import declaration lookahead:
    /// `spec ("," spec)* "::" "import"`, where a spec is
    /// `package ["as" binding] ["{" items "}"]`. The leading `export` shape is
    /// also matched so the parser can reject it with a targeted diagnostic.
    fn at_legacy_export_prefix(&self) -> bool {
        is_legacy_export_prefix_at(&self.tokens, self.pos)
    }

    /// `import` can name a source package or declaration in v6 when the next
    /// token continues that name (`as`, `{`, `,`, `:`, `::`, `:=`, `<`).
    /// Anything else (e.g. an old group `import ( ... )`) is the removed
    /// legacy prefix.
    fn at_legacy_import_prefix(&self) -> bool {
        if !self.at_contextual("import") {
            return false;
        }
        let next = &self.peek_at(1).kind;
        let import_is_name = matches!(
            next,
            TokenKind::Colon
                | TokenKind::ColonColon
                | TokenKind::ColonEq
                | TokenKind::Lt
                | TokenKind::LBrace
                | TokenKind::Comma
        ) || is_contextual_word(next, "as");
        !import_is_name
    }

    fn starts_import_decl(&self) -> bool {
        let mut index = self.pos;
        while self.tokens.get(index).is_some_and(|token| {
            is_legacy_export_prefix_at(&self.tokens, index)
                || matches!(token.kind, TokenKind::Api | TokenKind::Abi)
        }) {
            index += 1;
        }
        if !self
            .tokens
            .get(index)
            .is_some_and(|token| is_soft_name_token(&token.kind))
        {
            return false;
        }
        let Some(mut index) = self.scan_import_spec_end(index + 1) else {
            return false;
        };
        while matches!(
            self.tokens.get(index).map(|t| &t.kind),
            Some(TokenKind::Comma)
        ) {
            index += 1;
            if !self
                .tokens
                .get(index)
                .is_some_and(|token| is_soft_name_token(&token.kind))
            {
                return false;
            }
            let Some(next) = self.scan_import_spec_end(index + 1) else {
                return false;
            };
            index = next;
        }
        matches!(
            self.tokens.get(index).map(|t| &t.kind),
            Some(TokenKind::ColonColon) | Some(TokenKind::ColonEq)
        ) && self.tokens.get(index + 1).is_some_and(|token| {
            matches!(token.kind, TokenKind::Use) || is_contextual_word(&token.kind, "import")
        })
    }

    /// Advance past the optional `as binding` and optional `{ items }` of an
    /// import spec in the lookahead token stream.
    fn scan_import_spec_end(&self, mut index: usize) -> Option<usize> {
        if self
            .tokens
            .get(index)
            .is_some_and(|token| is_contextual_word(&token.kind, "as"))
        {
            index += 1;
            if self
                .tokens
                .get(index)
                .is_some_and(|token| is_soft_name_token(&token.kind))
            {
                index += 1;
            }
        }
        if matches!(
            self.tokens.get(index).map(|token| &token.kind),
            Some(TokenKind::LBrace)
        ) {
            let close = self.matching_delimiters.get(index).copied().flatten()?;
            index = close + 1;
        }
        Some(index)
    }

    fn star_import_follows(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Star)
            && matches!(self.peek_at(1).kind, TokenKind::ColonColon)
            && (matches!(self.peek_at(2).kind, TokenKind::Use)
                || is_contextual_word(&self.peek_at(2).kind, "import"))
    }

    fn parse_import(&mut self, previous_line: Option<u32>) -> Vec<ImportDecl> {
        let token_start = self.pos;
        let start = self.peek().span.start;
        let start_line = self.peek().line;
        let mut blank_before = false;
        if let Some(previous) = previous_line {
            blank_before = (previous + 1..start_line).any(|line| self.line_is_blank(line));
        }

        loop {
            if self.at_legacy_export_prefix() {
                let export = self.bump();
                self.error(
                    "`export` was removed; re-expose imported bindings in the trailing `expose { ... }` block and use `:: use`"
                        .to_string(),
                    export.span,
                    export.line,
                    export.col,
                );
            } else if self.at(&TokenKind::Api) {
                self.error_here(
                    "`api` does not apply to imports: a facade package cannot re-export contract items",
                );
                self.bump();
            } else if self.at(&TokenKind::Abi) {
                self.error_here(
                    "`abi` does not apply to imports: an `abi` marker applies only to declarations",
                );
                self.bump();
            } else {
                break;
            }
        }

        let mut specs: Vec<(String, Option<String>, Vec<ImportItem>, Span)> = Vec::new();
        loop {
            let spec_start = self.peek().span.start;
            let Some((package, _)) = self.expect_soft_name("as import source package") else {
                self.skip_line();
                return Vec::new();
            };
            let mut alias = None;
            if self.at_contextual("as") {
                self.bump();
                alias = self
                    .expect_soft_name("as the local import binding")
                    .map(|(name, _)| name);
            }

            let mut items = Vec::new();
            if let Some(open) = self.eat(&TokenKind::LBrace) {
                loop {
                    if self.at(&TokenKind::RBrace) {
                        break;
                    }
                    if self.at_eof() {
                        self.error_here("unexpected end of file in an import list");
                        break;
                    }
                    let before = self.pos;
                    let item_start = self.peek().span.start;
                    let legacy_item_export = self.at_contextual("export")
                        && !matches!(
                            self.peek_at(1).kind,
                            TokenKind::RBrace
                                | TokenKind::Comma
                                | TokenKind::ColonColon
                                | TokenKind::ColonEq
                        )
                        && !is_contextual_word(&self.peek_at(1).kind, "as");
                    if legacy_item_export {
                        let token = self.bump();
                        self.error(
                            "per-item `export` was removed; import the binding with `use` and list it in the trailing `expose { ... }` block"
                                .to_string(),
                            token.span,
                            token.line,
                            token.col,
                        );
                        if self.at(&TokenKind::Star) {
                            let token = self.bump();
                            self.error(
                                "wildcard exposure is not supported; list each exposed item explicitly"
                                    .to_string(),
                                token.span,
                                token.line,
                                token.col,
                            );
                            if self.eat(&TokenKind::Comma).is_some() {
                                continue;
                            }
                            continue;
                        }
                        if self.at(&TokenKind::RBrace) || self.at(&TokenKind::Comma) {
                            self.error_here(
                                "`export` in a use item needs a name; list the binding in `expose { ... }`",
                            );
                            if self.eat(&TokenKind::Comma).is_some() {
                                continue;
                            }
                            continue;
                        }
                    }
                    if self.at(&TokenKind::Star) {
                        let token = self.bump();
                        self.error(
                            "wildcard imports are not supported; name each imported item explicitly"
                                .to_string(),
                            token.span,
                            token.line,
                            token.col,
                        );
                        if self.eat(&TokenKind::Comma).is_some() {
                            continue;
                        }
                        continue;
                    }
                    let Some((first_name, _)) = self.expect_import_item_name("as imported name")
                    else {
                        while !self.at_eof()
                            && !self.at(&TokenKind::Comma)
                            && !self.at(&TokenKind::RBrace)
                        {
                            self.bump();
                        }
                        if self.eat(&TokenKind::Comma).is_some() {
                            continue;
                        }
                        if self.pos == before {
                            self.bump();
                        }
                        continue;
                    };
                    let (name, item_alias) = if self.at(&TokenKind::ColonColon)
                        || self.at(&TokenKind::ColonEq)
                    {
                        let mutable = self.at(&TokenKind::ColonEq);
                        self.bump();
                        let source = self
                            .expect_soft_name("after the alias operator in an import item")
                            .map(|(source, _)| source)
                            .unwrap_or_else(|| first_name.clone());
                        let (line, col) = self.position(item_start);
                        let message = if mutable {
                            format!(
                                "`:=` is not allowed in imports; write `{source} as {first_name}`"
                            )
                        } else {
                            format!(
                                    "old use item alias `{first_name} :: {source}` is not supported; write `{source} as {first_name}`"
                                )
                        };
                        self.error(message, Span::new(item_start, self.last_end), line, col);
                        (source, Some(first_name))
                    } else if self.at_contextual("as") {
                        self.bump();
                        let alias = self
                            .expect_soft_name("as an import item alias")
                            .map(|(alias, _)| alias);
                        (first_name, alias)
                    } else {
                        (first_name, None)
                    };
                    items.push(ImportItem {
                        name,
                        alias: item_alias,
                        is_export: false,
                        span: Span::new(item_start, self.last_end),
                    });
                    if self.eat(&TokenKind::Comma).is_some() {
                        if self.at(&TokenKind::RBrace) {
                            break;
                        }
                        continue;
                    }
                    if !self.at(&TokenKind::RBrace) && !self.at_eof() {
                        self.error_here("expected `,` or `}` in an import list");
                        while !self.at_eof()
                            && !self.at(&TokenKind::Comma)
                            && !self.at(&TokenKind::RBrace)
                        {
                            self.bump();
                        }
                        if self.eat(&TokenKind::Comma).is_some() {
                            continue;
                        }
                    }
                    if self.pos == before {
                        self.bump();
                    }
                }
                let close = match self.expect(TokenKind::RBrace, "to close the import list") {
                    Some(close) => close,
                    None => return Vec::new(),
                };
                if items.is_empty() {
                    self.error(
                        "an empty import list does nothing; remove the braces or name at least one item",
                        Span::new(open.span.start, close.span.end),
                        open.line,
                        open.col,
                    );
                }
            }

            let spec_end = self.last_end;
            specs.push((package, alias, items, Span::new(spec_start, spec_end)));
            if self.eat(&TokenKind::Comma).is_some() {
                if self.at(&TokenKind::ColonColon) || self.at(&TokenKind::ColonEq) || self.at_eof()
                {
                    self.error_here("expected a source package after `,` in an import declaration");
                    break;
                }
                continue;
            }
            break;
        }

        if self.at(&TokenKind::ColonEq) {
            self.error_here("`:=` is not allowed on use declarations; write `::`");
            self.bump();
        } else if self.at(&TokenKind::ColonColon) {
            self.bump();
        } else {
            self.error_here("expected `::` before `use` in a use declaration");
            self.skip_line();
            return Vec::new();
        }
        match self.peek().kind.clone() {
            TokenKind::Use => {
                self.bump();
            }
            _ if is_contextual_word(&self.peek().kind, "import") => {
                let token = self.bump();
                self.error(
                    "`import` was replaced by `use`; write `:: use`".to_string(),
                    token.span,
                    token.line,
                    token.col,
                );
            }
            _ => {
                self.error_here("expected `use` in a use declaration");
                self.skip_line();
                return Vec::new();
            }
        }

        let import_line = self.last_end_line;
        let mut from = None;
        if self.peek().line == import_line {
            if matches!(self.peek().kind, TokenKind::Str(_)) {
                if let TokenKind::Str(value) = self.bump().kind {
                    from = Some(value);
                }
            } else if is_contextual_word(&self.peek().kind, "from")
                && matches!(self.peek_at(1).kind, TokenKind::Str(_))
                && self.peek_at(1).line == import_line
            {
                let at = self.peek().span;
                self.bump();
                let value = match self.bump().kind {
                    TokenKind::Str(value) => value,
                    _ => String::new(),
                };
                let (line, col) = self.position(at.start);
                self.error(
                    format!(
                        "`from` was removed from use declarations; write the dependency key directly after `use`, e.g. `:: use \"{value}\"`"
                    ),
                    at,
                    line,
                    col,
                );
                from = Some(value);
            } else if is_soft_name_token(&self.peek().kind) {
                let token = self.peek().clone();
                let trailing = match &token.kind {
                    TokenKind::Ident(name) => name.clone(),
                    kind => kind.spelling().to_string(),
                };
                let local = specs
                    .first()
                    .map(|spec| spec.1.clone().unwrap_or_else(|| spec.0.clone()))
                    .unwrap_or_else(|| "local".to_string());
                let suggestion = if trailing == local {
                    format!("{trailing} :: use")
                } else {
                    format!("{trailing} as {local} :: use")
                };
                let message = if trailing == "from" {
                    format!(
                        "`from` is no longer part of use syntax; put the source package first and write the dependency key directly after `use`, e.g. `{suggestion} \"key\"`"
                    )
                } else {
                    format!("use source must come before `:: use`; write `{suggestion}`")
                };
                self.error(message, token.span, token.line, token.col);
                self.skip_line();
            }
        }

        self.reject_import_interior_comments(token_start, self.pos);

        if specs.is_empty() {
            return Vec::new();
        }
        let declaration_end = self.last_end;
        let count = specs.len();
        let group = if count > 1 {
            let id = self.next_import_group;
            self.next_import_group += 1;
            Some(id)
        } else {
            None
        };
        let group_span = if count > 1 {
            Some(Span::new(start, declaration_end))
        } else {
            None
        };
        let group_size = if count > 1 { count } else { 0 };
        specs
            .into_iter()
            .enumerate()
            .map(|(index, (package, alias, items, spec_span))| ImportDecl {
                package,
                alias,
                items,
                from: from.clone(),
                path: String::new(),
                group,
                group_span,
                group_size,
                blank_before: index == 0 && blank_before,
                span: if count == 1 {
                    Span::new(start, declaration_end)
                } else {
                    spec_span
                },
            })
            .collect()
    }

    /// Comments are only allowed before an import declaration, never between
    /// comma-separated specs or items. The lexer drops comments, so inspect the
    /// gaps between the tokens we just consumed.
    fn reject_import_interior_comments(&mut self, token_start: usize, token_end: usize) {
        if token_end <= token_start + 1 || token_end > self.tokens.len() {
            return;
        }
        for index in token_start..token_end - 1 {
            let gap_start = self.tokens[index].span.end;
            let gap_end = self.tokens[index + 1].span.start;
            if gap_start >= gap_end || gap_end > self.src.len() {
                continue;
            }
            let gap = &self.src[gap_start..gap_end];
            if let Some(rel) = gap.find(|c: char| !c.is_whitespace()) {
                let at = gap_start + rel;
                let (line, col) = self.position(at);
                self.error(
                    "comments are not allowed inside an import declaration; put the comment on its own line before the declaration"
                        .to_string(),
                    Span::new(at, gap_end),
                    line,
                    col,
                );
                break;
            }
        }
    }

    /// Consume the rest of the current line, so one rejected declaration does
    /// not cascade into noise for the leftover tokens.
    fn skip_line(&mut self) {
        let line = self.peek().line;
        while !self.at_eof() && self.peek().line == line && !self.at(&TokenKind::RBrace) {
            self.bump();
        }
    }

    // --------------------------------------------------------- packages

    fn parse_expose_clause(&mut self) -> Option<ExposureDecl> {
        let start = self.peek().span.start;
        let token_start = self.pos;
        self.bump(); // `expose`
        if !self.at(&TokenKind::LBrace) {
            self.error_here("expected `{` after `expose`");
            self.skip_line();
            return None;
        }
        self.bump(); // `{`
        let mut items = Vec::new();
        loop {
            if self.at(&TokenKind::RBrace) {
                break;
            }
            if self.at_eof() {
                self.error_here("unexpected end of file in an exposure list");
                break;
            }
            if self.at(&TokenKind::Star) {
                let token = self.bump();
                self.error(
                    "wildcard exposure is not supported; name each exposed item explicitly"
                        .to_string(),
                    token.span,
                    token.line,
                    token.col,
                );
                if self.eat(&TokenKind::Comma).is_some() {
                    continue;
                }
                continue;
            }
            let item_start = self.peek().span.start;
            let Some((name, name_span)) = self.expect_soft_name("as an exposed name") else {
                while !self.at_eof() && !self.at(&TokenKind::Comma) && !self.at(&TokenKind::RBrace)
                {
                    self.bump();
                }
                if self.eat(&TokenKind::Comma).is_some() {
                    continue;
                }
                continue;
            };
            let mut item_end = name_span.end;
            if self.at_contextual("as") {
                self.error_here(
                    "aliases are not allowed in exposure lists; alias the binding at `use` instead",
                );
                self.bump();
                if let Some((_, alias_span)) = self.expect_soft_name("as an alias") {
                    item_end = alias_span.end;
                }
            }
            items.push(ExposureItem {
                name,
                span: Span::new(item_start, item_end),
            });
            if self.eat(&TokenKind::Comma).is_some() {
                if self.at(&TokenKind::RBrace) {
                    break;
                }
                continue;
            }
            if !self.at(&TokenKind::RBrace) {
                self.error_here("expected `,` or `}` in an exposure list");
                while !self.at_eof() && !self.at(&TokenKind::Comma) && !self.at(&TokenKind::RBrace)
                {
                    self.bump();
                }
                if self.eat(&TokenKind::Comma).is_some() {
                    continue;
                }
            }
        }
        let close = self.expect(TokenKind::RBrace, "to close the exposure list")?;
        if items.is_empty() {
            let (line, col) = self.position(start);
            self.error(
                "an empty exposure list does nothing; remove the clause or name at least one item"
                    .to_string(),
                Span::new(start, close.span.end),
                line,
                col,
            );
        }
        let mut audiences = Vec::new();
        let to_follows = self.at_contextual("to")
            && !matches!(
                self.peek_at(1).kind,
                TokenKind::Colon | TokenKind::ColonColon | TokenKind::ColonEq | TokenKind::Lt
            );
        if to_follows {
            self.bump(); // `to`
            loop {
                if self.at_eof() || !is_soft_name_token(&self.peek().kind) {
                    self.error_here("expected an audience package after `to`");
                    break;
                }
                let audience_start = self.peek().span.start;
                let Some((first, _)) = self.expect_soft_name("as an audience package") else {
                    break;
                };
                let (dependency, package) = if self.eat(&TokenKind::Slash).is_some() {
                    let Some((package, _)) = self.expect_soft_name("as an audience package") else {
                        break;
                    };
                    (Some(first), package)
                } else {
                    (None, first)
                };
                audiences.push(AudienceRef {
                    dependency,
                    package,
                    span: Span::new(audience_start, self.last_end),
                });
                if self.eat(&TokenKind::Comma).is_some() {
                    if self.at_eof() || !is_soft_name_token(&self.peek().kind) {
                        self.error_here("expected an audience package after `,` in a `to` list");
                        break;
                    }
                    continue;
                }
                break;
            }
        }
        self.reject_exposure_interior_comments(token_start, self.pos);
        Some(ExposureDecl {
            items,
            audiences,
            span: Span::new(start, self.last_end),
        })
    }

    fn reject_exposure_interior_comments(&mut self, token_start: usize, token_end: usize) {
        if token_end <= token_start + 1 || token_end > self.tokens.len() {
            return;
        }
        for index in token_start..token_end - 1 {
            let gap_start = self.tokens[index].span.end;
            let gap_end = self.tokens[index + 1].span.start;
            if gap_start >= gap_end || gap_end > self.src.len() {
                continue;
            }
            let gap = &self.src[gap_start..gap_end];
            if let Some(rel) = gap.find(|c: char| !c.is_whitespace()) {
                let at = gap_start + rel;
                let (line, col) = self.position(at);
                self.error(
                    "comments are not allowed inside an exposure clause; put the comment on its own line before the clause"
                        .to_string(),
                    Span::new(at, gap_end),
                    line,
                    col,
                );
                break;
            }
        }
    }

    fn apply_exposures(
        &mut self,
        package_name: &str,
        imports: &mut [ImportDecl],
        items: &mut [PackageItem],
        exposures: &[ExposureDecl],
    ) {
        if exposures.is_empty() {
            return;
        }
        for exposure in exposures {
            let mut seen_audiences: Vec<(Option<String>, String)> = Vec::new();
            for audience in &exposure.audiences {
                let key = (audience.dependency.clone(), audience.package.clone());
                if audience.dependency.is_none() && audience.package == package_name {
                    let (line, col) = self.position(audience.span.start);
                    self.error(
                        format!(
                            "cannot qualified-expose to package `{package_name}` itself; remove the `to` target"
                        ),
                        audience.span,
                        line,
                        col,
                    );
                } else if seen_audiences.contains(&key) {
                    let (line, col) = self.position(audience.span.start);
                    self.error(
                        format!(
                            "audience package `{}` is listed more than once",
                            audience.package
                        ),
                        audience.span,
                        line,
                        col,
                    );
                } else {
                    seen_audiences.push(key);
                }
            }
        }
        let has_inline = items.iter().any(|item| match item {
            PackageItem::Struct(decl) => decl.is_export,
            PackageItem::Enum(decl) => decl.is_export,
            PackageItem::Handle(decl) => decl.is_export,
            PackageItem::Fn(decl) => decl.is_export,
            PackageItem::Binding(decl) => decl.is_export,
            PackageItem::Refine(decl) => decl.is_export,
            PackageItem::Alias(decl) => decl.is_export,
            PackageItem::VerifyModel(decl) => decl.is_export,
            PackageItem::Test(_) => false,
        }) || imports
            .iter()
            .any(|import| import.items.iter().any(|item| item.is_export));
        if has_inline {
            let span = exposures[0].span;
            let (line, col) = self.position(span.start);
            self.error(
                "cannot mix inline `export` with an `expose` block; move all exposed names into the exposure block"
                    .to_string(),
                span,
                line,
                col,
            );
        }
        let mut seen: Vec<String> = Vec::new();
        for exposure in exposures {
            for exposed in &exposure.items {
                if seen.contains(&exposed.name) {
                    let (line, col) = self.position(exposed.span.start);
                    self.error(
                        format!("`{}` is exposed more than once", exposed.name),
                        exposed.span,
                        line,
                        col,
                    );
                } else {
                    seen.push(exposed.name.clone());
                }
            }
        }
        for exposure in exposures {
            for exposed in &exposure.items {
                let mut found = false;
                for item in items.iter_mut() {
                    match item {
                        PackageItem::Struct(decl) if decl.name == exposed.name => {
                            decl.is_export = true;
                            found = true;
                        }
                        PackageItem::Enum(decl) if decl.name == exposed.name => {
                            decl.is_export = true;
                            found = true;
                        }
                        PackageItem::Handle(decl) if decl.name == exposed.name => {
                            decl.is_export = true;
                            found = true;
                        }
                        PackageItem::Fn(decl) if decl.name == exposed.name => {
                            decl.is_export = true;
                            found = true;
                        }
                        PackageItem::Binding(decl) if decl.name == exposed.name => {
                            decl.is_export = true;
                            found = true;
                        }
                        PackageItem::Refine(decl) if decl.name == exposed.name => {
                            decl.is_export = true;
                            found = true;
                        }
                        PackageItem::Alias(decl) if decl.name == exposed.name => {
                            decl.is_export = true;
                            found = true;
                        }
                        PackageItem::VerifyModel(decl) if decl.name == exposed.name => {
                            decl.is_export = true;
                            found = true;
                        }
                        PackageItem::Test(decl) if decl.name == exposed.name => {
                            found = true;
                            let (line, col) = self.position(exposed.span.start);
                            self.error(
                                "tests cannot be exposed; tests stay package-private".to_string(),
                                exposed.span,
                                line,
                                col,
                            );
                        }
                        _ => {}
                    }
                }
                for import in imports.iter_mut() {
                    for import_item in &mut import.items {
                        if import_item.binding() == exposed.name {
                            import_item.is_export = true;
                            found = true;
                        }
                    }
                }
                if !found {
                    let (line, col) = self.position(exposed.span.start);
                    self.error(
                        format!(
                            "`{}` is not a local declaration or imported binding in this package",
                            exposed.name
                        ),
                        exposed.span,
                        line,
                        col,
                    );
                }
            }
        }
    }

    fn parse_package(&mut self) -> Option<PackageDecl> {
        let start = self.peek().span.start;
        let (name, _) = self.expect_soft_name("as package name")?;
        if self.at(&TokenKind::ColonEq) {
            self.error_here("`:=` is not allowed on package declarations; write `::`");
            self.bump();
        } else {
            self.expect(TokenKind::ColonColon, "after the package name")?;
        }
        let kind = if self.eat(&TokenKind::Package).is_some() {
            PackageKind::Package
        } else if is_native_word(&self.peek().kind) {
            self.bump();
            PackageKind::Native
        } else {
            let token = self.peek().clone();
            self.error(
                format!(
                    "expected `package` or `native` after `::`, found {}",
                    token.kind.describe()
                ),
                token.span,
                token.line,
                token.col,
            );
            PackageKind::Package
        };
        let is_native = kind.is_native();
        self.expect(TokenKind::LBrace, "to start the package body")?;

        let mut imports = Vec::new();
        let mut items = Vec::new();
        let mut exposures = Vec::new();
        let mut saw_exposure = false;
        let mut exposure_order_reported = false;
        let mut last_import_line: Option<u32> = None;
        let mut imports_closed = false;
        loop {
            if self.at(&TokenKind::RBrace) {
                self.bump();
                break;
            }
            if self.at_eof() {
                self.error_here("unexpected end of file, expected `}` to close the package");
                break;
            }

            let before = self.pos;
            if self.at(&TokenKind::Expose) {
                if let Some(exposure) = self.parse_expose_clause() {
                    exposures.push(exposure);
                }
                saw_exposure = true;
                imports_closed = true;
                if self.pos == before {
                    self.bump();
                }
                continue;
            }
            if saw_exposure && !exposure_order_reported {
                exposure_order_reported = true;
                self.error_here("expose clauses must appear after all other package items");
            }
            let legacy_import_line = self.at_legacy_import_prefix()
                || (self.at_contextual("export")
                    && (is_contextual_word(&self.peek_at(1).kind, "import")
                        || matches!(self.peek_at(1).kind, TokenKind::Use)));
            if self.at(&TokenKind::Use) || legacy_import_line {
                if self.at_contextual("import") {
                    self.error_here(
                        "`import` was replaced by `use`; write `source as local :: use` or `source { items } :: use` inside the package",
                    );
                } else if self.at_contextual("export") {
                    self.error_here(
                        "`export` prefix was removed; re-expose imported bindings in the trailing `expose { ... }` block and use `:: use`",
                    );
                } else {
                    self.error_here(
                        "use declarations are inside the package: write `source as local :: use` or `source { items } :: use`; use groups are removed",
                    );
                }
                self.skip_line();
                imports_closed = true;
            } else if self.at(&TokenKind::Star) && self.star_import_follows() {
                self.error_here(
                    "wildcard use declarations are not supported; name each used package explicitly, e.g. `list :: use \"std\"`",
                );
                self.skip_line();
                imports_closed = true;
            } else if self.starts_package_decl() {
                self.reject_nested_package();
                imports_closed = true;
            } else if self.starts_import_decl() {
                let parsed = self.parse_import(last_import_line);
                if imports_closed {
                    let (span, line, col) = match parsed.first() {
                        Some(import) => {
                            let (line, col) = self.position(import.span.start);
                            (import.span, line, col)
                        }
                        None => (self.peek().span, self.peek().line, self.peek().col),
                    };
                    self.error(
                        "use declarations must appear before the first non-use item in a package"
                            .to_string(),
                        span,
                        line,
                        col,
                    );
                } else if !parsed.is_empty() {
                    last_import_line = Some(self.last_end_line);
                    imports.extend(parsed);
                }
            } else if let Some(item) = self.parse_package_item(is_native) {
                imports_closed = true;
                items.push(item);
            } else {
                imports_closed = true;
            }
            if self.pos == before {
                self.bump();
            }
        }

        self.apply_exposures(&name, &mut imports, &mut items, &exposures);
        Some(PackageDecl {
            name,
            kind,
            imports,
            items,
            exposures,
            span: Span::new(start, self.last_end),
        })
    }

    /// Package-scope definition operator: `::` only. `:=` is only for locals.
    fn expect_package_def_op(&mut self) -> Option<&'static str> {
        if self.at(&TokenKind::ColonColon) {
            self.bump();
            return Some("::");
        }
        if self.at(&TokenKind::ColonEq) {
            let next_is_use = matches!(self.peek_at(1).kind, TokenKind::Use)
                || is_contextual_word(&self.peek_at(1).kind, "import");
            self.error_here(if next_is_use {
                "`:=` is not allowed on use declarations; write `::`"
            } else {
                "`:=` is only allowed for local declarations; package items are immutable, use `::`"
            });
            self.bump();
            return Some(":=");
        }
        let token = self.peek().clone();
        self.error(
            format!("expected `::`, found {}", token.kind.describe()),
            token.span,
            token.line,
            token.col,
        );
        None
    }

    fn parse_rhs_contract_modifiers(
        &mut self,
        is_api: &mut bool,
        api_explicit: &mut bool,
        is_abi: &mut bool,
        abi_span: &mut Option<Span>,
        boundary: &mut Option<ApiBoundary>,
        boundary_span: &mut Option<Span>,
    ) {
        let mut saw_modifier = false;
        loop {
            if self.at(&TokenKind::Api) {
                let token = self.peek().clone();
                if *is_api {
                    self.error_here("`api` must be written once: write `Name :: api …`");
                } else if *is_abi {
                    self.error_here("`api` comes before `abi`: write `Name :: api abi …`");
                }
                self.bump();
                *is_api = true;
                *api_explicit = true;
                saw_modifier = true;
                if self.at(&TokenKind::LParen)
                    && matches!(self.peek_at(1).kind, TokenKind::Ident(_))
                    && matches!(self.peek_at(2).kind, TokenKind::RParen)
                {
                    self.bump();
                    if let Some((mode, span)) = self.expect_ident("as boundary mode") {
                        *boundary = Some(match mode.as_str() {
                            "convert" => ApiBoundary::Convert,
                            "trap" => ApiBoundary::Trap,
                            other => {
                                let (line, col) = self.position(span.start);
                                self.error(
                                    format!(
                                        "unknown api boundary mode `{other}`; expected `convert` or `trap`"
                                    ),
                                    span,
                                    line,
                                    col,
                                );
                                ApiBoundary::Convert
                            }
                        });
                    } else {
                        while !self.at(&TokenKind::RParen) && !self.at_eof() {
                            self.bump();
                        }
                    }
                    if self
                        .expect(TokenKind::RParen, "to close api boundary mode")
                        .is_some()
                        && boundary.is_some()
                    {
                        *boundary_span = Some(Span::new(token.span.start, self.last_end));
                    }
                }
                continue;
            }
            if self.at(&TokenKind::Abi) {
                let token = self.peek().clone();
                if *is_abi {
                    self.error_here(
                        "`abi` must be written once, after `api`: write `Name :: api abi …`",
                    );
                } else if abi_span.is_none() {
                    *abi_span = Some(token.span);
                }
                self.bump();
                *is_abi = true;
                saw_modifier = true;
                if self.at(&TokenKind::LParen)
                    && matches!(self.peek_at(1).kind, TokenKind::Ident(_))
                    && matches!(self.peek_at(2).kind, TokenKind::RParen)
                {
                    let mode_start = self.peek().span.start;
                    self.bump();
                    while !self.at(&TokenKind::RParen) && !self.at_eof() {
                        self.bump();
                    }
                    if self
                        .expect(TokenKind::RParen, "to close `abi` mode")
                        .is_some()
                    {
                        let span = Span::new(mode_start, self.last_end);
                        let (line, col) = self.position(span.start);
                        self.error(
                            "`abi` procedures are always strict and take no boundary mode",
                            span,
                            line,
                            col,
                        );
                    }
                }
                continue;
            }
            break;
        }
        if saw_modifier {
            if *is_abi && !*is_api {
                let span = abi_span.unwrap_or_else(|| self.peek().span);
                let (line, col) = self.position(span.start);
                self.error(
                    "`abi` requires `api`: write `Name :: api abi …`",
                    span,
                    line,
                    col,
                );
                *is_api = true;
            }
            if *is_abi && boundary.is_some() {
                if let Some(span) = *boundary_span {
                    let (line, col) = self.position(span.start);
                    self.error(
                        "`api(convert)`/`api(trap)` cannot be combined with `abi`: `abi` procedures are always strict",
                        span,
                        line,
                        col,
                    );
                }
                *boundary = None;
                *boundary_span = None;
            }
        }
    }

    fn parse_package_item(&mut self, is_native: bool) -> Option<PackageItem> {
        let start = self.peek().span.start;
        // canonical order only: `[export] [api] abi`
        let mut is_export = false;
        let mut is_api = false;
        let mut api_explicit = false;
        let mut is_abi = false;
        let mut abi_span: Option<Span> = None;
        let mut boundary = None;
        let mut boundary_span = None;

        loop {
            if self.at_legacy_export_prefix() {
                let export = self.bump();
                self.error(
                    "`export` was removed; list exposed declarations in the trailing `expose { ... }` block"
                        .to_string(),
                    export.span,
                    export.line,
                    export.col,
                );
                is_export = true;
                continue;
            }
            if self.at(&TokenKind::Api) {
                let token = self.peek().clone();
                if is_api {
                    self.error_here("`api` must be written once: write `Name :: api …`");
                } else if is_abi {
                    self.error_here("`api` comes before `abi`: write `Name :: api abi …`");
                }
                self.error(
                    "contract modifiers go after `::`: write `Name :: api ...`".to_string(),
                    token.span,
                    token.line,
                    token.col,
                );
                self.bump();
                is_api = true;
                api_explicit = true;
                if self.at(&TokenKind::LParen) {
                    self.bump();
                    if let Some((mode, span)) = self.expect_ident("as boundary mode") {
                        boundary = Some(match mode.as_str() {
                            "convert" => ApiBoundary::Convert,
                            "trap" => ApiBoundary::Trap,
                            other => {
                                let (line, col) = self.position(span.start);
                                self.error(
                                    format!(
                                        "unknown api boundary mode `{other}`; expected `convert` or `trap`"
                                    ),
                                    span,
                                    line,
                                    col,
                                );
                                ApiBoundary::Convert
                            }
                        });
                    } else {
                        // Recover to the closing paren so the malformed mode reports
                        // once instead of cascading into a second `)` diagnostic.
                        while !self.at(&TokenKind::RParen) && !self.at_eof() {
                            self.bump();
                        }
                    }
                    self.expect(TokenKind::RParen, "to close api boundary mode")?;
                    if boundary.is_some() {
                        boundary_span = Some(Span::new(token.span.start, self.last_end));
                    }
                }
                continue;
            }
            if self.at(&TokenKind::Abi) {
                let token = self.peek().clone();
                if is_abi {
                    self.error_here(
                        "`abi` must be written once, after `api`: write `Name :: api abi …`",
                    );
                } else if abi_span.is_none() {
                    abi_span = Some(token.span);
                }
                self.error(
                    "`abi` goes after `:: api`: write `Name :: api abi ...`".to_string(),
                    token.span,
                    token.line,
                    token.col,
                );
                self.bump();
                is_abi = true;
                if self.at(&TokenKind::LParen) {
                    let mode_start = self.peek().span.start;
                    self.bump();
                    while !self.at(&TokenKind::RParen) && !self.at_eof() {
                        self.bump();
                    }
                    self.expect(TokenKind::RParen, "to close `abi` mode")?;
                    let span = Span::new(mode_start, self.last_end);
                    let (line, col) = self.position(span.start);
                    self.error(
                        "`abi` procedures are always strict and take no boundary mode",
                        span,
                        line,
                        col,
                    );
                }
                continue;
            }
            break;
        }

        if is_abi && !is_api {
            let span = abi_span.unwrap_or_else(|| self.peek().span);
            let (line, col) = self.position(span.start);
            self.error(
                "`abi` requires `api`: write `api abi Name :: …`",
                span,
                line,
                col,
            );
            is_api = true;
        }
        if is_abi && boundary.is_some() {
            if let Some(span) = boundary_span {
                let (line, col) = self.position(span.start);
                self.error(
                    "`api(convert)`/`api(trap)` cannot be combined with `abi`: `abi` procedures are always strict",
                    span,
                    line,
                    col,
                );
            }
            boundary = None;
            boundary_span = None;
        }

        let (name, name_span) = self.expect_soft_name("as package item name")?;
        let generics = if self.at(&TokenKind::Lt) {
            self.parse_generic_params()?
        } else {
            Vec::new()
        };
        // Typed package binding: `name: Type :: expr`, or `name: Type` in a
        // native package (no initializer).
        if self.eat(&TokenKind::Colon).is_some() {
            let ty = self.parse_type()?;
            if !generics.is_empty() {
                self.error_here(
                    "generics are only allowed on struct, enum, and procedure declarations",
                );
            }
            let value = if is_native {
                if is_abi {
                    self.error_here(
                        "`abi` does not apply to bindings: a package-level binding is not part of the contract (use a procedure)",
                    );
                } else if api_explicit {
                    self.error_here(
                        "`api` does not apply to bindings: a package-level binding is not part of the contract (use a procedure)",
                    );
                }
                if self.at(&TokenKind::ColonColon) || self.at(&TokenKind::ColonEq) {
                    let mutable_op = self.at(&TokenKind::ColonEq);
                    if mutable_op {
                        self.error_here(
                            "`:=` is only allowed for local declarations; package items are immutable, use `::`",
                        );
                    }
                    let op = if mutable_op { ":=" } else { "::" };
                    self.bump();
                    self.require_same_line(op);
                    let value = self.parse_expr()?;
                    if !mutable_op {
                        let (line, col) = self.position(name_span.start);
                        self.error(
                            "native bindings have no initializer: write `NAME: Type`".to_string(),
                            name_span,
                            line,
                            col,
                        );
                    }
                    Some(value)
                } else {
                    None
                }
            } else {
                let def_op = self.expect_package_def_op();
                self.parse_rhs_contract_modifiers(
                    &mut is_api,
                    &mut api_explicit,
                    &mut is_abi,
                    &mut abi_span,
                    &mut boundary,
                    &mut boundary_span,
                );
                if is_abi {
                    self.error_here(
                        "`abi` does not apply to bindings: a package-level binding is not part of the contract (use a procedure)",
                    );
                } else if api_explicit {
                    self.error_here(
                        "`api` does not apply to bindings: a package-level binding is not part of the contract (use a procedure)",
                    );
                }
                if let Some(op) = def_op {
                    self.require_same_line(op);
                }
                Some(self.parse_expr()?)
            };
            return Some(PackageItem::Binding(BindingDecl {
                is_export,
                name,
                ty: Some(ty),
                value,
                span: Span::new(start, self.last_end),
            }));
        }

        let def_op = self.expect_package_def_op();
        self.parse_rhs_contract_modifiers(
            &mut is_api,
            &mut api_explicit,
            &mut is_abi,
            &mut abi_span,
            &mut boundary,
            &mut boundary_span,
        );
        if is_native && is_abi {
            let span = abi_span.unwrap_or(name_span);
            let (line, col) = self.position(span.start);
            self.error(
                "`api abi` is not supported in a `native` package; v1 supports ordinary packages only",
                span,
                line,
                col,
            );
            is_abi = false;
        }

        if self.refine_follows() {
            if is_abi {
                self.error_here(
                    "`abi` does not apply to refined types: an `abi` marker applies only to struct, enum, handle, and procedure declarations",
                );
            }
            if let Some(span) = boundary_span {
                let (line, col) = self.position(span.start);
                self.error(
                    "`api(convert)`/`api(trap)` applies only to procedures",
                    span,
                    line,
                    col,
                );
            }
            return self
                .parse_refine(start, is_export, is_api, name, generics)
                .map(PackageItem::Refine);
        }
        if self.model_follows() {
            if is_abi {
                self.error_here(
                    "`abi` does not apply to models: an `abi` marker applies only to struct, enum, handle, and procedure declarations",
                );
            }
            if let Some(span) = boundary_span {
                let (line, col) = self.position(span.start);
                self.error(
                    "`api(convert)`/`api(trap)` applies only to procedures",
                    span,
                    line,
                    col,
                );
            }
            return self
                .parse_model(start, is_export, is_api, name)
                .map(PackageItem::VerifyModel);
        }
        if self.ghost_fn_follows() {
            if let Some(span) = boundary_span {
                let (line, col) = self.position(span.start);
                self.error(
                    "`api(convert)`/`api(trap)` applies only to procedures",
                    span,
                    line,
                    col,
                );
            }
            if is_api {
                let (line, col) = self.position(name_span.start);
                self.error(
                    "ghost specification helpers cannot be `api`".to_string(),
                    name_span,
                    line,
                    col,
                );
            }
            if is_abi {
                let (line, col) = self.position(name_span.start);
                self.error(
                    "`abi` does not apply to ghost specification helpers".to_string(),
                    name_span,
                    line,
                    col,
                );
            }
            if !generics.is_empty() {
                self.error_here("ghost specification helpers cannot take generic parameters");
            }
            self.bump(); // `spec`
            return self
                .parse_fn(
                    start, is_export, is_api, is_abi, boundary, name, generics, is_native, true,
                )
                .map(PackageItem::Fn);
        }

        if self.at(&TokenKind::Package)
            || (is_native_word(&self.peek().kind)
                && same_kind(&self.peek_at(1).kind, &TokenKind::LBrace))
        {
            self.reject_nested_package();
            return None;
        }

        // `Name [<Generics>] :: Type`: a transparent type alias. The LHS naming
        // rule (PascalCase with at least one lowercase letter) keeps this
        // unambiguous against UPPER_SNAKE_CASE bindings whose initializer is a
        // bare identifier.
        let alias_target_start = match &self.peek().kind {
            TokenKind::Ident(_) => !is_contextual_word(&self.peek().kind, "handle"),
            TokenKind::LParen => !self.procedure_with_body_follows(),
            _ => false,
        };
        let alias_name_pascal = name
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_uppercase())
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        let alias_name_has_lowercase = name.chars().any(|ch| ch.is_ascii_lowercase());
        let alias_candidate = alias_name_pascal && alias_name_has_lowercase && alias_target_start;
        let uppercase_alias_attempt =
            alias_name_pascal && !alias_name_has_lowercase && self.uppercase_alias_target_follows();
        if alias_candidate || uppercase_alias_attempt {
            if uppercase_alias_attempt {
                let (line, col) = self.position(name_span.start);
                self.error(
                    format!(
                        "type alias `{name}` must be `PascalCase` with at least one lowercase letter (e.g. `Url`); uppercase-only names like `{name}` are reserved for `UPPER_SNAKE_CASE` bindings"
                    ),
                    name_span,
                    line,
                    col,
                );
            }
            if is_abi {
                let (line, col) = self.position(name_span.start);
                self.error(
                    "`api abi` does not apply to type aliases: aliases are transparent and erased, so they have no ABI identity".to_string(),
                    name_span,
                    line,
                    col,
                );
            } else if api_explicit {
                let (line, col) = self.position(name_span.start);
                self.error(
                    "`api` does not apply to type aliases: aliases are transparent and erased; mark the underlying type `api` instead".to_string(),
                    name_span,
                    line,
                    col,
                );
            }
            if let Some(span) = boundary_span {
                let (line, col) = self.position(span.start);
                self.error(
                    "`api(convert)`/`api(trap)` applies only to procedures",
                    span,
                    line,
                    col,
                );
            }
            let target = self.parse_type()?;
            return Some(PackageItem::Alias(TypeAliasDecl {
                is_export,
                name,
                generics,
                target,
                span: Span::new(start, self.last_end),
            }));
        }

        if self.at(&TokenKind::Struct) {
            if let Some(span) = boundary_span {
                let (line, col) = self.position(span.start);
                self.error(
                    "`api(convert)`/`api(trap)` applies only to procedures",
                    span,
                    line,
                    col,
                );
            }
            return self
                .parse_struct(start, is_export, is_api, is_abi, name, generics)
                .map(PackageItem::Struct);
        }
        if self.at(&TokenKind::Enum) {
            if let Some(span) = boundary_span {
                let (line, col) = self.position(span.start);
                self.error(
                    "`api(convert)`/`api(trap)` applies only to procedures",
                    span,
                    line,
                    col,
                );
            }
            return self
                .parse_enum(start, is_export, is_api, is_abi, name, generics)
                .map(PackageItem::Enum);
        }
        if is_api && matches!(self.peek().kind, TokenKind::Ident(ref word) if word == "handle") {
            let handle_token = self.peek().clone();
            if let Some(span) = boundary_span {
                let (line, col) = self.position(span.start);
                self.error(
                    "`api(convert)`/`api(trap)` applies only to procedures",
                    span,
                    line,
                    col,
                );
            }
            self.bump();
            if !generics.is_empty() {
                let (line, col) = self.position(handle_token.span.start);
                self.error(
                    "handles cannot take generic parameters",
                    handle_token.span,
                    line,
                    col,
                );
            }
            if self.at(&TokenKind::LBrace) {
                self.error_here("a handle has no fields; write `Name :: api handle`");
            }
            return Some(PackageItem::Handle(HandleDecl {
                is_export,
                is_abi,
                name,
                span: Span::new(start, self.last_end),
            }));
        }
        if self.at(&TokenKind::Use) || self.at_contextual("import") {
            self.error_here(if self.at_contextual("import") {
                "`import` was replaced by `use`; write `source :: use` and keep it before the first non-use item"
            } else if is_abi {
                "`abi` does not apply to use declarations: an `abi` marker applies only to declarations"
            } else if api_explicit {
                "`api` does not apply to use declarations: a facade package cannot re-expose contract items"
            } else {
                "use declarations must appear before the first non-use item in a package"
            });
            return None;
        }
        if self.at(&TokenKind::Test) {
            if is_abi {
                self.error_here("`abi` does not apply to tests");
            } else if api_explicit {
                self.error_here("`api` does not apply to tests");
            }
            if is_export {
                self.error_here("`export` does not apply to tests; tests stay package-private");
            }
            if !generics.is_empty() {
                self.error_here("tests cannot take generic parameters");
            }
            if is_native {
                self.error_here("`test` declarations are not allowed in a native package");
            }
            return self.parse_test(start, name).map(PackageItem::Test);
        }
        if self.at(&TokenKind::LParen) && (self.procedure_decl_follows() || is_native) {
            if is_native && !generics.is_empty() {
                let (line, col) = self.position(name_span.start);
                self.error(
                    "generic parameters are not allowed on native procedures".to_string(),
                    name_span,
                    line,
                    col,
                );
            }
            return self
                .parse_fn(
                    start, is_export, is_api, is_abi, boundary, name, generics, is_native, false,
                )
                .map(PackageItem::Fn);
        }

        if !generics.is_empty() {
            self.error_here(
                "generics are only allowed on struct, enum, and procedure declarations",
            );
        }
        if is_abi {
            self.error_here(
                "`abi` does not apply to bindings: a package-level binding is not part of the contract (use a procedure)",
            );
        } else if api_explicit {
            self.error_here(
                "`api` does not apply to bindings: a package-level binding is not part of the contract (use a procedure)",
            );
        }
        if let Some(op) = def_op {
            self.require_same_line(op);
        }
        let value = self.parse_expr()?;
        if is_native {
            let (line, col) = self.position(name_span.start);
            self.error(
                "a native package binding must have an explicit type and no initializer: write `NAME: Type`".to_string(),
                name_span,
                line,
                col,
            );
        }
        Some(PackageItem::Binding(BindingDecl {
            is_export,
            name,
            ty: None,
            value: Some(value),
            span: Span::new(start, self.last_end),
        }))
    }

    fn parse_struct(
        &mut self,
        start: usize,
        is_export: bool,
        is_api: bool,
        is_abi: bool,
        name: String,
        generics: Vec<String>,
    ) -> Option<StructDecl> {
        self.expect(TokenKind::Struct, "")?;
        self.expect(TokenKind::LBrace, "to start the struct body")?;

        let mut fields = Vec::new();
        loop {
            if self.at(&TokenKind::RBrace) {
                self.bump();
                break;
            }
            if self.at_eof() {
                self.error_here("unexpected end of file, expected `}` to close the struct");
                break;
            }

            let before = self.pos;
            let embed = self.at_embed_marker();
            if embed {
                let field_start = self.bump().span.start;
                if let Some(field) = self.parse_field(field_start, true) {
                    fields.push(field);
                }
            } else if is_name_token(&self.peek().kind)
                && same_kind(&self.peek_at(1).kind, &TokenKind::Colon)
            {
                let field_start = self.peek().span.start;
                if let Some(field) = self.parse_field(field_start, false) {
                    fields.push(field);
                }
            } else {
                self.error_here("expected a field declaration");
            }
            if self.pos == before {
                self.bump();
            }
        }

        let invariant = self.parse_trailing_invariant()?;

        Some(StructDecl {
            is_export,
            is_api,
            is_abi,
            name,
            generics,
            fields,
            invariant,
            span: Span::new(start, self.last_end),
        })
    }

    /// `invariant <expr>` directly after a struct/enum closing brace, on the
    /// same or the next line. An item named `invariant` starts with `:`, `::`,
    /// or `:=` and is therefore not mistaken for a clause.
    fn parse_trailing_invariant(&mut self) -> Option<Option<Expr>> {
        if !self.at_contextual("invariant")
            || matches!(
                self.peek_at(1).kind,
                TokenKind::Colon | TokenKind::ColonColon | TokenKind::ColonEq | TokenKind::Lt
            )
            || self.peek().line > self.last_end_line + 1
        {
            return Some(None);
        }
        self.bump();
        Some(Some(self.parse_expr()?))
    }

    fn parse_refine(
        &mut self,
        start: usize,
        is_export: bool,
        is_api: bool,
        name: String,
        generics: Vec<String>,
    ) -> Option<RefineDecl> {
        self.bump(); // `refine`
        let base = self.parse_type()?;
        if !self.at_contextual("where") {
            self.error_here("expected `where` after the base type in `refine`");
            return None;
        }
        self.bump();
        let predicate = self.parse_expr()?;
        Some(RefineDecl {
            is_export,
            is_api,
            name,
            generics,
            base,
            predicate,
            span: Span::new(start, self.last_end),
        })
    }

    fn parse_model_expr(&mut self) -> Option<Expr> {
        let previous = self.allow_arrow_lambda;
        self.allow_arrow_lambda = true;
        let result = self.parse_expr();
        self.allow_arrow_lambda = previous;
        result
    }

    fn parse_model(
        &mut self,
        start: usize,
        is_export: bool,
        is_api: bool,
        name: String,
    ) -> Option<ModelDecl> {
        self.bump(); // `verify`
        self.bump(); // `.`
        self.bump(); // `model`
        self.expect(TokenKind::LBrace, "to start the verify.model body")?;

        let mut state: Option<Type> = None;
        let mut action: Option<Type> = None;
        let mut init: Option<Expr> = None;
        let mut actions: Option<Expr> = None;
        let mut step: Option<Expr> = None;
        let mut check: Option<Expr> = None;
        let mut limits: Option<Expr> = None;
        let close_span;
        loop {
            if self.at(&TokenKind::RBrace) {
                let close = self.bump();
                close_span = Some(close.span);
                break;
            }
            if self.at_eof() {
                self.error_here("unexpected end of file, expected `}` to close verify.model");
                return None;
            }
            let before = self.pos;
            let (field, fspan) = self.expect_any_name("as a verify.model field")?;
            self.expect(TokenKind::Colon, "after a verify.model field name")?;
            let duplicate = match field.as_str() {
                "state" => state.is_some(),
                "action" => action.is_some(),
                "init" => init.is_some(),
                "actions" => actions.is_some(),
                "step" => step.is_some(),
                "check" => check.is_some(),
                "limits" => limits.is_some(),
                _ => false,
            };
            if duplicate {
                let (line, col) = self.position(fspan.start);
                self.error(
                    format!("duplicate verify.model field `{field}`"),
                    fspan,
                    line,
                    col,
                );
            }
            match field.as_str() {
                "state" => {
                    let ty = self.parse_type()?;
                    if !duplicate {
                        state = Some(ty);
                    }
                }
                "action" => {
                    let ty = self.parse_type()?;
                    if !duplicate {
                        action = Some(ty);
                    }
                }
                "init" => {
                    let value = self.parse_model_expr()?;
                    if !duplicate {
                        init = Some(value);
                    }
                }
                "actions" => {
                    let value = self.parse_model_expr()?;
                    if !duplicate {
                        actions = Some(value);
                    }
                }
                "step" => {
                    let value = self.parse_model_expr()?;
                    if !duplicate {
                        step = Some(value);
                    }
                }
                "check" => {
                    let value = self.parse_model_expr()?;
                    if !duplicate {
                        check = Some(value);
                    }
                }
                "limits" => {
                    let value = self.parse_model_expr()?;
                    if !duplicate {
                        limits = Some(value);
                    }
                }
                other => {
                    let (line, col) = self.position(fspan.start);
                    self.error(
                        format!("unknown verify.model field `{other}`"),
                        fspan,
                        line,
                        col,
                    );
                    let _ = self.parse_model_expr()?;
                }
            }
            if self.pos == before {
                self.bump();
            }
        }

        let mut missing = Vec::new();
        if state.is_none() {
            missing.push("state");
        }
        if action.is_none() {
            missing.push("action");
        }
        if init.is_none() {
            missing.push("init");
        }
        if actions.is_none() {
            missing.push("actions");
        }
        if step.is_none() {
            missing.push("step");
        }
        if check.is_none() {
            missing.push("check");
        }
        if !missing.is_empty() {
            let span = close_span.unwrap_or_else(|| self.peek().span);
            let (line, col) = self.position(span.start);
            self.error(
                format!(
                    "verify.model is missing required field{}: {}",
                    if missing.len() == 1 { "" } else { "s" },
                    missing.join(", ")
                ),
                span,
                line,
                col,
            );
            return None;
        }

        Some(ModelDecl {
            is_export,
            is_api,
            name,
            state: state?,
            action: action?,
            init: init?,
            actions: actions?,
            step: step?,
            check: check?,
            limits,
            span: Span::new(start, self.last_end),
        })
    }

    /// `embed name: Type` is a marker; a field literally named `embed` is
    /// written `embed: Type` and therefore does not match this lookahead.
    fn at_embed_marker(&self) -> bool {
        self.peek().span.text(self.src) == "embed"
            && is_name_token(&self.peek_at(1).kind)
            && same_kind(&self.peek_at(2).kind, &TokenKind::Colon)
    }

    fn parse_field(&mut self, start: usize, is_embed: bool) -> Option<Field> {
        let (name, nspan) = self.expect_any_name("as field name")?;
        self.expect(TokenKind::Colon, "after field name")?;
        let ty = self.parse_type()?;
        Some(Field {
            name,
            ty,
            is_embed,
            span: Span::new(start.min(nspan.start), self.last_end),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_fn(
        &mut self,
        start: usize,
        is_export: bool,
        is_api: bool,
        is_abi: bool,
        boundary: Option<ApiBoundary>,
        name: String,
        generics: Vec<String>,
        is_native: bool,
        ghost: bool,
    ) -> Option<FnDecl> {
        self.expect(TokenKind::LParen, "to start parameters")?;

        let params = if self.at(&TokenKind::RParen) {
            Vec::new()
        } else {
            self.parse_params()?
        };
        self.expect(TokenKind::RParen, "to close parameters")?;

        let ret = if self.eat(&TokenKind::Arrow).is_some() {
            Some(self.parse_type()?)
        } else {
            None
        };
        let mut clauses = Vec::new();
        let mut decreases = None;
        while let Some(word) = self.contextual_clause_keyword() {
            let keyword = self.bump();
            match word.as_str() {
                "decreases" => {
                    let expr = self.parse_expr()?;
                    if decreases.is_some() {
                        let (line, col) = self.position(keyword.span.start);
                        self.error(
                            "duplicate `decreases` clause".to_string(),
                            keyword.span,
                            line,
                            col,
                        );
                    }
                    decreases = Some(expr);
                }
                _ => {
                    let kind = match word.as_str() {
                        "requires" => ClauseKind::Requires,
                        "ensures" => ClauseKind::Ensures,
                        _ => ClauseKind::Assume,
                    };
                    let expr = self.parse_expr()?;
                    clauses.push(Clause {
                        kind,
                        expr,
                        span: Span::new(keyword.span.start, self.last_end),
                    });
                }
            }
        }
        let body = if self.at(&TokenKind::LBrace) {
            let body = self.parse_block()?;
            if is_native {
                let (line, col) = self.position(body.span.start);
                self.error(
                    "native procedures cannot have a body; end the declaration after its return type"
                        .to_string(),
                    body.span,
                    line,
                    col,
                );
            }
            Some(body)
        } else if is_native {
            None
        } else {
            Some(self.parse_block()?)
        };

        Some(FnDecl {
            is_export,
            is_api,
            is_abi,
            boundary,
            name,
            generics,
            params,
            ret,
            ghost,
            clauses,
            decreases,
            body,
            span: Span::new(start, self.last_end),
        })
    }

    fn parse_test(&mut self, start: usize, name: String) -> Option<TestDecl> {
        self.expect(TokenKind::Test, "")?;
        let body = self.parse_block()?;
        Some(TestDecl {
            name,
            body,
            span: Span::new(start, self.last_end),
        })
    }

    fn parse_params(&mut self) -> Option<Vec<Param>> {
        let mut params = Vec::new();
        loop {
            let (name, nspan) = self.expect_any_name("as parameter name")?;
            self.expect(TokenKind::Colon, "after parameter name")?;
            let ty = self.parse_type()?;
            params.push(Param {
                name,
                ty,
                span: Span::new(nspan.start, self.last_end),
            });
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
            if self.at(&TokenKind::RParen) {
                break;
            }
        }
        Some(params)
    }

    fn parse_enum(
        &mut self,
        start: usize,
        is_export: bool,
        is_api: bool,
        is_abi: bool,
        name: String,
        generics: Vec<String>,
    ) -> Option<EnumDecl> {
        self.expect(TokenKind::Enum, "")?;
        self.expect(TokenKind::LBrace, "to start the enum body")?;

        let mut variants = Vec::new();
        loop {
            if self.at(&TokenKind::RBrace) {
                self.bump();
                break;
            }
            if self.at_eof() {
                self.error_here("unexpected end of file, expected `}` to close the enum");
                break;
            }

            let before = self.pos;
            let (variant_name, vspan) = match self.expect_ident("as enum variant") {
                Some(v) => v,
                None => {
                    self.bump();
                    continue;
                }
            };
            let mut payload = Vec::new();
            if self.eat(&TokenKind::LParen).is_some() {
                loop {
                    if self.at(&TokenKind::RParen) {
                        break;
                    }
                    match self.parse_type() {
                        Some(ty) => payload.push(ty),
                        None => break,
                    }
                    if self.eat(&TokenKind::Comma).is_none() {
                        break;
                    }
                }
                self.expect(TokenKind::RParen, "to close enum variant payload")?;
            }
            variants.push(Variant {
                name: variant_name,
                payload,
                span: Span::new(vspan.start, self.last_end),
            });
            if self.pos == before {
                self.bump();
            }
        }

        let invariant = self.parse_trailing_invariant()?;

        Some(EnumDecl {
            is_export,
            is_api,
            is_abi,
            name,
            generics,
            variants,
            invariant,
            span: Span::new(start, self.last_end),
        })
    }

    fn parse_generic_params(&mut self) -> Option<Vec<String>> {
        if self.eat(&TokenKind::Lt).is_none() {
            return Some(Vec::new());
        }
        let mut names = Vec::new();
        loop {
            let (name, _) = self.expect_ident("as generic parameter")?;
            names.push(name);
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
            if self.at(&TokenKind::Gt) || self.at(&TokenKind::Shr) {
                break;
            }
        }
        self.expect_gt("to close generic parameters")?;
        Some(names)
    }

    // ------------------------------------------------------------- types

    fn parse_type(&mut self) -> Option<Type> {
        if !self.enter_depth("type") {
            return None;
        }
        let result = self.parse_type_inner();
        self.leave_depth();
        result
    }

    fn parse_type_inner(&mut self) -> Option<Type> {
        // `(Int, Str) -> Bool` — function type, no `fn` keyword.
        if self.at(&TokenKind::LParen) {
            let open = self.bump();
            let mut params = Vec::new();
            while !self.at(&TokenKind::RParen) {
                if self.at_eof() {
                    self.error_here("unexpected end of file in a function type");
                    return None;
                }
                params.push(self.parse_type()?);
                if self.eat(&TokenKind::Comma).is_none() {
                    break;
                }
            }
            self.expect(TokenKind::RParen, "to close function type parameters")?;
            let ret = if self.eat(&TokenKind::Arrow).is_some() {
                Some(Box::new(self.parse_type()?))
            } else {
                None
            };
            if ret.is_none()
                && params.len() == 1
                && params[0].is_fn
                && (self.at(&TokenKind::LBracket) || self.at(&TokenKind::Question))
            {
                if !params[0].array_dims.is_empty() || params[0].optional {
                    self.error_here(
                        "a grouped function type cannot wrap an already-suffixed function type; write the suffix once",
                    );
                    return None;
                }
                let mut grouped = params.pop().expect("one function type");
                self.parse_type_suffixes(&mut grouped)?;
                grouped.span = Span::new(open.span.start, self.last_end);
                return Some(grouped);
            }
            return Some(Type {
                path: vec!["fn".to_string()],
                args: params,
                is_fn: true,
                decimal_args: Vec::new(),
                array_dims: Vec::new(),
                array_dim_spellings: Vec::new(),
                optional: false,
                ret,
                span: Span::new(open.span.start, self.last_end),
            });
        }
        let (first, fspan) = self.expect_soft_name("as a type name")?;
        let mut path = vec![first];
        while self.eat(&TokenKind::Dot).is_some() {
            let (segment, _) = self.expect_member_name("after `.` in a type path")?;
            path.push(segment);
        }

        let mut args = Vec::new();
        let mut decimal_args = Vec::new();
        if path == ["Decimal"] && self.eat(&TokenKind::Lt).is_some() {
            let scale = self.peek().clone();
            if !matches!(scale.kind, TokenKind::Int) {
                self.error_here("Decimal scale must be an integer literal");
            } else {
                self.bump();
                decimal_args.push(scale.span.text(self.src).to_string());
            }
            if self.eat(&TokenKind::Comma).is_some() {
                let width = self.peek().clone();
                match &width.kind {
                    TokenKind::Ident(name) => {
                        self.bump();
                        decimal_args.push(name.clone());
                    }
                    _ => self.error_here("Decimal width must be `I64` or `I128`"),
                }
            } else if self.at(&TokenKind::Gt) || self.at(&TokenKind::Shr) {
                // Sugar `Decimal<S>`: width defaults to I128 in the checker.
            }
            self.expect_gt("to close Decimal arguments")?;
        } else if self.eat(&TokenKind::Lt).is_some() {
            loop {
                args.push(self.parse_type()?);
                if self.eat(&TokenKind::Comma).is_none() {
                    break;
                }
                if self.at(&TokenKind::Gt) || self.at(&TokenKind::Shr) {
                    break;
                }
            }
            self.expect_gt("to close type arguments")?;
        }

        let mut ty = Type {
            path,
            args,
            is_fn: false,
            decimal_args,
            array_dims: Vec::new(),
            array_dim_spellings: Vec::new(),
            optional: false,
            ret: None,
            span: Span::new(fspan.start, self.last_end),
        };
        self.parse_type_suffixes(&mut ty)?;
        ty.span = Span::new(fspan.start, self.last_end);
        Some(ty)
    }

    fn parse_type_suffixes(&mut self, ty: &mut Type) -> Option<()> {
        while self.at(&TokenKind::LBracket) {
            self.bump();
            let token = self.peek().clone();
            if !matches!(token.kind, TokenKind::Int) {
                self.error_here("an array length must be an integer literal");
                break;
            }
            self.bump();
            let raw = token.span.text(self.src);
            match parse_integer_magnitude(raw) {
                Ok(0) => self.error(
                    "an array length must be at least 1".to_string(),
                    token.span,
                    token.line,
                    token.col,
                ),
                Ok(magnitude) => match u64::try_from(magnitude) {
                    Ok(length) => {
                        ty.array_dims.push(length);
                        ty.array_dim_spellings.push(raw.to_string());
                    }
                    Err(_) => self.error(
                        "an array length does not fit in 64 bits".to_string(),
                        token.span,
                        token.line,
                        token.col,
                    ),
                },
                Err(IntegerLiteralError::Overflow) => self.error(
                    "an array length does not fit in 64 bits".to_string(),
                    token.span,
                    token.line,
                    token.col,
                ),
                Err(_) => self.error(
                    "an array length must be an integer literal".to_string(),
                    token.span,
                    token.line,
                    token.col,
                ),
            }
            self.expect(TokenKind::RBracket, "to close an array length")?;
        }

        ty.optional = ty.optional || self.eat(&TokenKind::Question).is_some();
        if ty.optional && self.at(&TokenKind::LBracket) {
            self.error_here("write the array length before `?`: `Item[3]?`");
        }
        Some(())
    }

    // -------------------------------------------------------- statements

    fn parse_block(&mut self) -> Option<Block> {
        let open = self.expect(TokenKind::LBrace, "to start a block")?;
        let saved_bracket_depth = self.bracket_depth;
        self.bracket_depth = 0;
        let block = (|| {
            let mut stmts = Vec::new();
            loop {
                if self.at(&TokenKind::RBrace) {
                    let close = self.bump();
                    return Some(Block {
                        stmts,
                        span: Span::new(open.span.start, close.span.end),
                    });
                }
                if self.at_eof() {
                    self.error_here("unexpected end of file, expected `}`");
                    return Some(Block {
                        stmts,
                        span: Span::new(open.span.start, self.last_end),
                    });
                }

                let before = self.pos;
                match self.parse_stmt() {
                    Some(stmt) => {
                        stmts.push(stmt);
                        // Statements are newline separated: `xs[0]` used to parse as
                        // two statements on one line and quietly drop the first.
                        if !self.at(&TokenKind::RBrace)
                            && !self.at_eof()
                            && self.peek().line == self.last_end_line
                        {
                            self.error_here("statements must start on a new line");
                        }
                    }
                    None => self.sync_stmt(),
                }
                if self.pos == before {
                    self.bump();
                }
            }
        })();
        self.bracket_depth = saved_bracket_depth;
        block
    }

    fn sync_stmt(&mut self) {
        while !self.at_eof() {
            if self.at(&TokenKind::RBrace)
                || self.at(&TokenKind::Return)
                || self.at(&TokenKind::For)
                || self.at(&TokenKind::While)
            {
                return;
            }
            self.bump();
        }
    }

    fn parse_stmt(&mut self) -> Option<Stmt> {
        match self.peek().kind {
            TokenKind::Return => self.parse_return(),
            TokenKind::Break => {
                let span = self.bump().span;
                Some(Stmt::Break { span })
            }
            TokenKind::Continue => {
                let span = self.bump().span;
                Some(Stmt::Continue { span })
            }
            TokenKind::For => self.parse_for(),
            TokenKind::While => self.parse_while(),
            _ => {
                if self.is_destructure_start() {
                    self.parse_let_destructure()
                } else if self.is_local_binding_start() {
                    self.parse_let()
                } else if self.is_assign_start() {
                    self.parse_assign()
                } else {
                    let expr = self.parse_expr()?;
                    Some(Stmt::Expr(expr))
                }
            }
        }
    }

    fn is_local_binding_start(&self) -> bool {
        is_soft_name_token(&self.peek().kind)
            && matches!(
                self.peek_at(1).kind,
                TokenKind::Colon | TokenKind::ColonColon | TokenKind::ColonEq
            )
    }

    fn is_destructure_start(&self) -> bool {
        if !is_soft_name_token(&self.peek().kind) {
            return false;
        }
        let mut index = self.pos + 1;
        while matches!(
            self.tokens.get(index).map(|t| &t.kind),
            Some(TokenKind::Dot)
        ) {
            index += 1;
            let Some(segment) = self.tokens.get(index) else {
                return false;
            };
            if !is_name_token(&segment.kind) {
                return false;
            }
            index += 1;
        }
        if !matches!(
            self.tokens.get(index).map(|t| &t.kind),
            Some(TokenKind::LBrace)
        ) {
            return false;
        }
        let Some(close) = self.matching_delimiters.get(index).copied().flatten() else {
            return false;
        };
        self.tokens.get(close + 1).is_some_and(|token| {
            same_kind(&token.kind, &TokenKind::ColonColon)
                || same_kind(&token.kind, &TokenKind::ColonEq)
        })
    }

    fn is_assign_start(&self) -> bool {
        is_soft_name_token(&self.peek().kind) && same_kind(&self.peek_at(1).kind, &TokenKind::Eq)
    }

    fn parse_let(&mut self) -> Option<Stmt> {
        let start = self.peek().span.start;
        let (name, _) = self.expect_soft_name("as local binding name")?;
        let ty = if self.eat(&TokenKind::Colon).is_some() {
            Some(self.parse_type()?)
        } else {
            None
        };
        let mutable = if self.eat(&TokenKind::ColonColon).is_some() {
            false
        } else if self.eat(&TokenKind::ColonEq).is_some() {
            true
        } else {
            self.error_here("expected `::` (immutable) or `:=` (mutable) in a local binding");
            return None;
        };
        self.require_same_line(if mutable { ":=" } else { "::" });
        let value = self.parse_expr()?;
        Some(Stmt::Let {
            mutable,
            name,
            ty,
            value,
            span: Span::new(start, self.last_end),
        })
    }

    fn parse_let_destructure(&mut self) -> Option<Stmt> {
        let start = self.peek().span.start;
        let (first, _) = self.expect_soft_name("as destructuring type")?;
        let mut path = vec![first];
        while self.eat(&TokenKind::Dot).is_some() {
            path.push(
                self.expect_member_name("after `.` in a destructuring path")?
                    .0,
            );
        }
        self.expect(TokenKind::LBrace, "to start the destructuring list")?;
        let fields = self.parse_destructure_fields()?;
        let mutable = if self.eat(&TokenKind::ColonColon).is_some() {
            false
        } else if self.eat(&TokenKind::ColonEq).is_some() {
            true
        } else {
            self.error_here(
                "expected `::` (immutable) or `:=` (mutable) after a destructuring pattern",
            );
            return None;
        };
        self.require_same_line(if mutable { ":=" } else { "::" });
        let value = self.parse_expr()?;
        Some(Stmt::LetDestructure {
            mutable,
            path,
            fields,
            value,
            span: Span::new(start, self.last_end),
        })
    }

    fn parse_destructure_fields(&mut self) -> Option<Vec<DestructureField>> {
        let mut fields = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            if self.at_eof() {
                self.error_here("unexpected end of file in a destructuring pattern");
                return None;
            }
            let (first, first_span) = self.expect_any_name("as a field to destructure")?;
            let field_start = first_span.start;
            if self.at(&TokenKind::ColonColon) || self.at(&TokenKind::ColonEq) {
                let op = if self.at(&TokenKind::ColonEq) {
                    ":="
                } else {
                    "::"
                };
                self.bump();
                let (source, _) = self.expect_any_name("after the alias operator")?;
                let (line, col) = self.position(first_span.start);
                self.error(
                    format!(
                        "old destructuring alias `{first} {op} {source}` is not supported; write `{source} as {first}`"
                    ),
                    Span::new(first_span.start, self.last_end),
                    line,
                    col,
                );
                fields.push(DestructureField::Binding {
                    field: source,
                    alias: Some(first),
                    span: Span::new(field_start, self.last_end),
                });
            } else if self.at(&TokenKind::Colon) {
                self.bump();
                let (first_seg, _) = self.expect_soft_name("as the nested destructuring type")?;
                let mut nested_path = vec![first_seg];
                while self.eat(&TokenKind::Dot).is_some() {
                    nested_path.push(
                        self.expect_member_name("after `.` in a nested destructuring path")?
                            .0,
                    );
                }
                self.expect(TokenKind::LBrace, "to start the nested destructuring list")?;
                let nested = self.parse_destructure_fields()?;
                fields.push(DestructureField::Nested {
                    field: first,
                    path: nested_path,
                    fields: nested,
                    span: Span::new(field_start, self.last_end),
                });
            } else if self.at_contextual("as") {
                self.bump();
                let (alias, _) = self.expect_soft_name("as a destructuring alias")?;
                fields.push(DestructureField::Binding {
                    field: first,
                    alias: Some(alias),
                    span: Span::new(field_start, self.last_end),
                });
            } else {
                fields.push(DestructureField::Binding {
                    field: first,
                    alias: None,
                    span: Span::new(field_start, self.last_end),
                });
            }
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        self.expect(TokenKind::RBrace, "to close the destructuring list")?;
        Some(fields)
    }

    fn parse_assign(&mut self) -> Option<Stmt> {
        let (name, nspan) = self.expect_soft_name("in an assignment")?;
        self.expect(TokenKind::Eq, "in an assignment")?;
        self.require_same_line("=");
        let value = self.parse_expr()?;
        Some(Stmt::Assign {
            name,
            value,
            span: Span::new(nspan.start, self.last_end),
        })
    }

    fn parse_return(&mut self) -> Option<Stmt> {
        let start = self.bump().span.start;
        let has_value = !self.at(&TokenKind::RBrace)
            && !self.at_eof()
            && self.peek().line == self.last_end_line;
        let value = if has_value {
            Some(self.parse_expr()?)
        } else {
            None
        };
        Some(Stmt::Return {
            value,
            span: Span::new(start, self.last_end),
        })
    }

    fn parse_for(&mut self) -> Option<Stmt> {
        if !self.enter_depth("loop statement") {
            return None;
        }
        let result = self.parse_for_inner();
        self.leave_depth();
        result
    }

    fn parse_for_inner(&mut self) -> Option<Stmt> {
        let start = self.bump().span.start;
        let (var, _) = self.expect_soft_name("after `for`")?;
        self.expect(TokenKind::In, "in a `for` loop")?;
        let iter = self.parse_expr()?;
        let (invariant, decreases) = self.parse_loop_clauses()?;
        let body = self.parse_block()?;
        Some(Stmt::For {
            var,
            iter,
            invariant,
            decreases,
            body,
            span: Span::new(start, self.last_end),
        })
    }

    fn parse_while(&mut self) -> Option<Stmt> {
        if !self.enter_depth("loop statement") {
            return None;
        }
        let result = self.parse_while_inner();
        self.leave_depth();
        result
    }

    fn parse_while_inner(&mut self) -> Option<Stmt> {
        let start = self.bump().span.start;
        let cond = self.parse_expr()?;
        let (invariant, decreases) = self.parse_loop_clauses()?;
        let body = self.parse_block()?;
        Some(Stmt::While {
            cond,
            invariant,
            decreases,
            body,
            span: Span::new(start, self.last_end),
        })
    }

    /// `invariant P` and optional `decreases M` before a loop body. Both words
    /// are contextual; an expression stops before them because they are plain
    /// identifiers on the same line.
    fn parse_loop_clauses(&mut self) -> Option<(Option<Expr>, Option<Expr>)> {
        let mut invariant = None;
        let mut decreases = None;
        loop {
            if self.at_contextual("invariant") {
                let keyword = self.bump();
                let expr = self.parse_expr()?;
                if invariant.is_some() {
                    let (line, col) = self.position(keyword.span.start);
                    self.error(
                        "duplicate loop `invariant` clause".to_string(),
                        keyword.span,
                        line,
                        col,
                    );
                }
                invariant = Some(expr);
            } else if self.at_contextual("decreases") {
                let keyword = self.bump();
                let expr = self.parse_expr()?;
                if decreases.is_some() {
                    let (line, col) = self.position(keyword.span.start);
                    self.error(
                        "duplicate loop `decreases` clause".to_string(),
                        keyword.span,
                        line,
                        col,
                    );
                }
                decreases = Some(expr);
            } else {
                break;
            }
        }
        Some((invariant, decreases))
    }

    // ------------------------------------------------------- expressions

    fn parse_expr(&mut self) -> Option<Expr> {
        if !self.enter_depth("expression") {
            return None;
        }
        let result = self.parse_binary(1);
        self.leave_depth();
        result
    }

    fn parse_lambda(&mut self) -> Option<Expr> {
        let start = self.expect(TokenKind::LParen, "to start procedure parameters")?;

        // Types are optional; without them the expected type must supply them.
        let mut params = Vec::new();
        while !self.at(&TokenKind::RParen) {
            if self.at_eof() {
                self.error_here("unexpected end of file in a procedure literal");
                return None;
            }
            let (name, span) = self.expect_any_name("as procedure parameter")?;
            let ty = if self.eat(&TokenKind::Colon).is_some() {
                Some(self.parse_type()?)
            } else {
                None
            };
            params.push(LambdaParam { name, ty, span });
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        self.expect(TokenKind::RParen, "to close procedure parameters")?;
        if !(self.allow_arrow_lambda && self.eat(&TokenKind::Arrow).is_some()) {
            self.expect(TokenKind::FatArrow, "after procedure parameters")?;
        }

        let body = if self.at(&TokenKind::LBrace) {
            LambdaBody::Block(self.parse_block()?)
        } else {
            LambdaBody::Expr(Box::new(self.parse_expr()?))
        };

        Some(Expr::Lambda {
            params,
            body,
            span: Span::new(start.span.start, self.last_end),
        })
    }

    fn parse_binary(&mut self, min_prec: u8) -> Option<Expr> {
        let mut lhs = self.parse_unary()?;
        while let Some((op, prec)) = binop_of(&self.peek().kind) {
            if prec < min_prec {
                break;
            }
            if !self.continuation_ok(self.peek().line) {
                break;
            }
            self.bump();
            let rhs = self.parse_binary(prec + 1)?;
            let span = Span::new(lhs.span().start, rhs.span().end);
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
                span,
            };
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<Expr> {
        let mut ops = Vec::new();
        while self.at(&TokenKind::Bang) || self.at(&TokenKind::Minus) || self.at(&TokenKind::Tilde)
        {
            let op = if self.at(&TokenKind::Bang) {
                UnOp::Not
            } else if self.at(&TokenKind::Tilde) {
                UnOp::BitNot
            } else {
                UnOp::Neg
            };
            let start = self.bump().span.start;
            ops.push((op, start));
        }
        let mut expr = self.parse_postfix()?;
        for (op, start) in ops.into_iter().rev() {
            expr = Expr::Unary {
                op,
                span: Span::new(start, expr.span().end),
                value: Box::new(expr),
            };
        }
        Some(expr)
    }

    fn parse_postfix(&mut self) -> Option<Expr> {
        let mut expr = self.parse_primary()?;
        loop {
            let token = self.peek().clone();
            match token.kind {
                TokenKind::Dot => {
                    self.bump();
                    let (name, _) = self.expect_member_name("after `.`")?;
                    let span = Span::new(expr.span().start, self.last_end);
                    expr = Expr::Field {
                        base: Box::new(expr),
                        name,
                        span,
                    };
                }
                TokenKind::LParen if self.continuation_ok(token.line) => {
                    self.bump();
                    let args = self.parse_args()?;
                    let span = Span::new(expr.span().start, self.last_end);
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        args,
                        span,
                    };
                }
                TokenKind::Question => {
                    self.bump();
                    let span = Span::new(expr.span().start, self.last_end);
                    expr = Expr::Try {
                        value: Box::new(expr),
                        span,
                    };
                }
                // `xs[0]` continues the previous line, or any line inside
                // brackets; a `[` elsewhere begins a fresh statement.
                TokenKind::LBracket if self.continuation_ok(token.line) => {
                    self.bump();
                    let index = self.parse_expr()?;
                    self.expect(TokenKind::RBracket, "to close the index")?;
                    let span = Span::new(expr.span().start, self.last_end);
                    expr = Expr::Index {
                        base: Box::new(expr),
                        index: Box::new(index),
                        span,
                    };
                }
                TokenKind::TemplateStart
                    if self.continuation_ok(token.line) && is_taggable(&expr) =>
                {
                    let (parts, exprs, tspan) = self.parse_template()?;
                    let span = Span::new(expr.span().start, tspan.end);
                    expr = Expr::TaggedTemplate {
                        tag: Box::new(expr),
                        parts,
                        exprs,
                        span,
                    };
                }
                _ => break,
            }
        }
        Some(expr)
    }

    fn parse_args(&mut self) -> Option<Args> {
        if self.at(&TokenKind::RParen) {
            self.bump();
            return Some(Args::Empty);
        }

        let named =
            is_name_token(&self.peek().kind) && same_kind(&self.peek_at(1).kind, &TokenKind::Colon);

        if named {
            let mut items = Vec::new();
            loop {
                let (name, nspan) = self.expect_any_name("as named argument")?;
                self.expect(TokenKind::Colon, "after named argument")?;
                let value = self.parse_expr()?;
                items.push(NamedArg {
                    name,
                    span: Span::new(nspan.start, value.span().end),
                    value,
                });
                if self.eat(&TokenKind::Comma).is_none() {
                    break;
                }
                if self.at(&TokenKind::RParen) {
                    break;
                }
            }
            self.expect(TokenKind::RParen, "to close arguments")?;
            Some(Args::Named(items))
        } else {
            let mut items = Vec::new();
            loop {
                items.push(self.parse_expr()?);
                if self.eat(&TokenKind::Comma).is_none() {
                    break;
                }
                if self.at(&TokenKind::RParen) {
                    break;
                }
            }
            self.expect(TokenKind::RParen, "to close arguments")?;
            Some(Args::Positional(items))
        }
    }

    fn parse_primary(&mut self) -> Option<Expr> {
        let token = self.peek().clone();
        match token.kind {
            TokenKind::Int => {
                self.bump();
                Some(Expr::Int {
                    raw: token.span.text(self.src).to_string(),
                    span: token.span,
                })
            }
            TokenKind::Decimal => {
                self.bump();
                Some(Expr::Decimal {
                    raw: token.span.text(self.src).to_string(),
                    span: token.span,
                })
            }
            TokenKind::Str(value) => {
                self.bump();
                Some(Expr::Str {
                    value,
                    span: token.span,
                })
            }
            TokenKind::Bytes(value) => {
                self.bump();
                Some(Expr::Bytes {
                    value,
                    span: token.span,
                })
            }
            TokenKind::True => {
                self.bump();
                Some(Expr::Bool {
                    value: true,
                    span: token.span,
                })
            }
            TokenKind::False => {
                self.bump();
                Some(Expr::Bool {
                    value: false,
                    span: token.span,
                })
            }
            TokenKind::NoneKw => {
                self.bump();
                Some(Expr::NoneLit { span: token.span })
            }
            TokenKind::Ident(name) => {
                self.bump();
                Some(Expr::Ident {
                    name,
                    span: token.span,
                })
            }
            // `from(1)`, `x.from()` and friends: the soft set can name a
            // function, so it must also be readable as an expression.
            ref kind if is_soft_name_token(kind) => {
                let name = token.kind.spelling().to_string();
                self.bump();
                Some(Expr::Ident {
                    name,
                    span: token.span,
                })
            }
            TokenKind::LBracket => {
                let start = self.bump().span.start;
                // `[:]` is the empty dict; `[k: v, ...]` is a dict; everything
                // else is a list. One expression of lookahead decides.
                if self.eat(&TokenKind::Colon).is_some() {
                    self.expect(TokenKind::RBracket, "to close the empty dict literal")?;
                    return Some(Expr::Dict {
                        entries: Vec::new(),
                        span: Span::new(start, self.last_end),
                    });
                }
                if self.at(&TokenKind::RBracket) {
                    self.bump();
                    return Some(Expr::List {
                        items: Vec::new(),
                        span: Span::new(start, self.last_end),
                    });
                }
                let first = self.parse_expr()?;
                if self.eat(&TokenKind::Colon).is_some() {
                    let mut entries = Vec::new();
                    let value = self.parse_expr()?;
                    self.check_dict_key(&first);
                    entries.push((first, value));
                    while self.eat(&TokenKind::Comma).is_some() {
                        if self.at(&TokenKind::RBracket) {
                            break;
                        }
                        let key = self.parse_expr()?;
                        self.expect(TokenKind::Colon, "after a dict key")?;
                        let value = self.parse_expr()?;
                        self.check_dict_key(&key);
                        entries.push((key, value));
                    }
                    self.expect(TokenKind::RBracket, "to close the dict literal")?;
                    return Some(Expr::Dict {
                        entries,
                        span: Span::new(start, self.last_end),
                    });
                }
                let mut items = vec![first];
                while self.eat(&TokenKind::Comma).is_some() {
                    if self.at(&TokenKind::RBracket) {
                        break;
                    }
                    items.push(self.parse_expr()?);
                }
                self.expect(TokenKind::RBracket, "to close the list literal")?;
                Some(Expr::List {
                    items,
                    span: Span::new(start, self.last_end),
                })
            }
            TokenKind::TemplateStart => {
                let (parts, exprs, span) = self.parse_template()?;
                Some(Expr::Template { parts, exprs, span })
            }
            TokenKind::JsxTagOpen => {
                let element = self.parse_jsx()?;
                Some(Expr::Jsx(element))
            }
            TokenKind::LParen => {
                if self.lambda_follows() {
                    return self.parse_lambda();
                }
                self.bump();
                let expr = self.parse_expr()?;
                self.expect(TokenKind::RParen, "to close the group")?;
                Some(expr)
            }
            TokenKind::If => self.parse_if(),
            TokenKind::Match => self.parse_match(),
            _ => {
                self.error(
                    format!("expected an expression, found {}", token.kind.describe()),
                    token.span,
                    token.line,
                    token.col,
                );
                None
            }
        }
    }

    /// Dict keys are string literals; `["a" + b: 1]` is rejected at the point
    /// where the reader can see the offending expression.
    fn check_dict_key(&mut self, key: &Expr) {
        if !matches!(key, Expr::Str { .. }) {
            let span = key.span();
            let start = span.start;
            let mut line = 1;
            let mut col = 1;
            for (index, ch) in self.src.char_indices() {
                if index >= start {
                    break;
                }
                if ch == '\n' {
                    line += 1;
                    col = 1;
                } else {
                    col += 1;
                }
            }
            self.error(
                "dict keys must be string literals, e.g. [\"name\": 1]".to_string(),
                span,
                line,
                col,
            );
        }
    }

    fn parse_template(&mut self) -> Option<(Vec<String>, Vec<Expr>, Span)> {
        let start = self.expect(TokenKind::TemplateStart, "to start a template literal")?;
        let mut parts = vec![String::new()];
        let mut exprs = Vec::new();

        let end = loop {
            let token = self.peek().clone();
            match token.kind {
                TokenKind::TemplateText(text) => {
                    self.bump();
                    if let Some(last) = parts.last_mut() {
                        last.push_str(&text);
                    }
                }
                TokenKind::InterpStart => {
                    self.bump();
                    let expr = self.parse_expr()?;
                    exprs.push(expr);
                    self.expect(TokenKind::InterpEnd, "to close `${ ... }`")?;
                    parts.push(String::new());
                }
                TokenKind::TemplateEnd => break self.bump().span,
                other => {
                    self.error(
                        format!(
                            "expected template text or `` ` ``, found {}",
                            other.describe()
                        ),
                        token.span,
                        token.line,
                        token.col,
                    );
                    return None;
                }
            }
        };

        Some((parts, exprs, Span::new(start.span.start, end.end)))
    }

    fn parse_if(&mut self) -> Option<Expr> {
        if !self.enter_depth("if expression") {
            return None;
        }
        let result = self.parse_if_inner();
        self.leave_depth();
        result
    }

    fn parse_if_inner(&mut self) -> Option<Expr> {
        let start = self.expect(TokenKind::If, "to start `if`")?;
        let cond = self.parse_expr()?;
        let then_block = self.parse_block()?;
        let else_branch = if self.eat(&TokenKind::Else).is_some() {
            if self.at(&TokenKind::If) {
                Some(ElseBranch::If(Box::new(self.parse_if()?)))
            } else {
                Some(ElseBranch::Block(self.parse_block()?))
            }
        } else {
            None
        };
        Some(Expr::If {
            cond: Box::new(cond),
            then_block,
            else_branch,
            span: Span::new(start.span.start, self.last_end),
        })
    }

    fn parse_match(&mut self) -> Option<Expr> {
        let start = self.expect(TokenKind::Match, "to start `match`")?;
        let scrutinee = self.parse_expr()?;
        self.expect(TokenKind::LBrace, "to start match arms")?;

        let mut arms = Vec::new();
        loop {
            if self.at(&TokenKind::RBrace) {
                self.bump();
                break;
            }
            if self.at_eof() {
                self.error_here("unexpected end of file, expected `}` to close `match`");
                break;
            }

            let before = self.pos;
            let pattern = match self.parse_pattern() {
                Some(p) => p,
                None => {
                    self.bump();
                    continue;
                }
            };
            // `A | B` alternatives, then an optional guard.
            let mut alternatives = vec![pattern];
            while self.eat(&TokenKind::Pipe).is_some() {
                if let Some(next) = self.parse_pattern() {
                    alternatives.push(next);
                }
            }
            let pattern = if alternatives.len() == 1 {
                alternatives.pop().expect("one alternative")
            } else {
                let span = Span::new(
                    alternatives[0].span().start,
                    alternatives.last().expect("non-empty").span().end,
                );
                Pattern::Or {
                    patterns: alternatives,
                    span,
                }
            };
            let guard = if self.eat(&TokenKind::If).is_some() {
                Some(self.parse_expr()?)
            } else {
                None
            };
            self.expect(TokenKind::FatArrow, "after a match pattern")?;
            let body = if self.at(&TokenKind::LBrace) {
                MatchBody::Block(self.parse_block()?)
            } else {
                MatchBody::Expr(self.parse_expr()?)
            };
            arms.push(MatchArm {
                span: Span::new(pattern.span().start, self.last_end),
                pattern,
                guard,
                body,
            });
            if self.pos == before {
                self.bump();
            }
        }

        Some(Expr::Match {
            scrutinee: Box::new(scrutinee),
            arms,
            span: Span::new(start.span.start, self.last_end),
        })
    }

    fn parse_pattern(&mut self) -> Option<Pattern> {
        if !self.enter_depth("pattern") {
            return None;
        }
        let result = self.parse_pattern_inner();
        self.leave_depth();
        result
    }

    fn parse_pattern_inner(&mut self) -> Option<Pattern> {
        let token = self.peek().clone();
        match token.kind {
            TokenKind::Underscore => {
                self.bump();
                Some(Pattern::Wildcard { span: token.span })
            }
            TokenKind::NoneKw => {
                self.bump();
                Some(Pattern::NoneLit { span: token.span })
            }
            TokenKind::True | TokenKind::False => {
                let value = matches!(token.kind, TokenKind::True);
                self.bump();
                Some(Pattern::Literal {
                    value: Box::new(Expr::Bool {
                        value,
                        span: token.span,
                    }),
                    span: token.span,
                })
            }
            TokenKind::Int => {
                self.bump();
                Some(Pattern::Literal {
                    value: Box::new(Expr::Int {
                        raw: token.span.text(self.src).to_string(),
                        span: token.span,
                    }),
                    span: token.span,
                })
            }
            TokenKind::Decimal => {
                self.bump();
                Some(Pattern::Literal {
                    value: Box::new(Expr::Decimal {
                        raw: token.span.text(self.src).to_string(),
                        span: token.span,
                    }),
                    span: token.span,
                })
            }
            TokenKind::Str(ref value) => {
                let value = value.clone();
                self.bump();
                Some(Pattern::Literal {
                    value: Box::new(Expr::Str {
                        value,
                        span: token.span,
                    }),
                    span: token.span,
                })
            }
            TokenKind::Bytes(ref value) => {
                let value = value.clone();
                self.bump();
                Some(Pattern::Literal {
                    value: Box::new(Expr::Bytes {
                        value,
                        span: token.span,
                    }),
                    span: token.span,
                })
            }
            TokenKind::Minus
                if matches!(self.peek_at(1).kind, TokenKind::Int | TokenKind::Decimal)
                    && self.peek_at(1).line == token.line =>
            {
                self.bump();
                let literal = self.bump();
                let inner = match literal.kind {
                    TokenKind::Int => Expr::Int {
                        raw: literal.span.text(self.src).to_string(),
                        span: literal.span,
                    },
                    _ => Expr::Decimal {
                        raw: literal.span.text(self.src).to_string(),
                        span: literal.span,
                    },
                };
                let span = Span::new(token.span.start, literal.span.end);
                Some(Pattern::Literal {
                    value: Box::new(Expr::Unary {
                        op: UnOp::Neg,
                        value: Box::new(inner),
                        span,
                    }),
                    span,
                })
            }
            ref kind if is_soft_name_token(kind) => {
                let (name, _) = self.expect_soft_name("in a pattern")?;
                let mut path = vec![name];
                while self.eat(&TokenKind::Dot).is_some() {
                    let (segment, _) = self.expect_member_name("after `.` in a pattern")?;
                    path.push(segment);
                }
                if self.at(&TokenKind::LBrace) {
                    self.bump();
                    let mut fields = Vec::new();
                    while !self.at(&TokenKind::RBrace) {
                        let (field, field_span) = self.expect_any_name("as a field pattern")?;
                        let pattern = if self.eat(&TokenKind::Colon).is_some() {
                            self.parse_pattern()?
                        } else {
                            Pattern::Variant {
                                path: vec![field.clone()],
                                args: Vec::new(),
                                span: field_span,
                            }
                        };
                        fields.push((field, pattern));
                        if self.eat(&TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                    self.expect(TokenKind::RBrace, "to close the field patterns")?;
                    return Some(Pattern::Struct {
                        path,
                        fields,
                        span: Span::new(token.span.start, self.last_end),
                    });
                }
                let mut args = Vec::new();
                if self.eat(&TokenKind::LParen).is_some() {
                    while !self.at(&TokenKind::RParen) {
                        if self.at_eof() {
                            break;
                        }
                        args.push(self.parse_pattern()?);
                        if self.eat(&TokenKind::Comma).is_none() {
                            break;
                        }
                    }
                    self.expect(TokenKind::RParen, "to close the pattern")?;
                }
                Some(Pattern::Variant {
                    path,
                    args,
                    span: Span::new(token.span.start, self.last_end),
                })
            }
            _ => {
                self.error(
                    format!("expected a pattern, found {}", token.kind.describe()),
                    token.span,
                    token.line,
                    token.col,
                );
                None
            }
        }
    }

    /// Parse `{ expression }` inside a JSX attribute or child. The brace is not
    /// tracked by `bump`, so raise `bracket_depth` by hand: a continuation on
    /// the next line inside the braces belongs to the same expression, exactly
    /// as inside `(` or a template interpolation.
    fn parse_braced_expr(&mut self, ctx: &str) -> Option<Expr> {
        self.expect(TokenKind::LBrace, "to start an expression")?;
        self.bracket_depth += 1;
        let expr = self.parse_expr();
        self.bracket_depth -= 1;
        let expr = expr?;
        self.expect(TokenKind::RBrace, ctx)?;
        Some(expr)
    }

    fn parse_jsx(&mut self) -> Option<JsxElement> {
        if !self.enter_depth("JSX element") {
            return None;
        }
        let result = self.parse_jsx_inner();
        self.leave_depth();
        result
    }

    fn parse_jsx_inner(&mut self) -> Option<JsxElement> {
        let open = self.expect(TokenKind::JsxTagOpen, "to start a JSX element")?;
        let mut path = vec![self.expect_soft_name("as JSX tag name")?.0];
        while self.eat(&TokenKind::Dot).is_some() {
            path.push(self.expect_member_name("after `.` in a JSX tag")?.0);
        }

        let mut attrs = Vec::new();
        loop {
            if self.at(&TokenKind::JsxTagSelfClose) {
                self.bump();
                return Some(JsxElement {
                    path,
                    attrs,
                    children: Vec::new(),
                    self_closing: true,
                    span: Span::new(open.span.start, self.last_end),
                });
            }
            if self.at(&TokenKind::JsxTagEnd) {
                self.bump();
                break;
            }
            if self.at_eof() {
                self.error_here("unexpected end of file in a JSX tag");
                return None;
            }

            let (attr_name, aspan) = self.expect_any_name("as JSX attribute")?;
            self.expect(TokenKind::Eq, "after a JSX attribute name")?;
            let value_token = self.peek().clone();
            let value = match value_token.kind {
                TokenKind::Str(value) => {
                    self.bump();
                    JsxAttrValue::Str(value)
                }
                TokenKind::LBrace => JsxAttrValue::Expr(
                    self.parse_braced_expr("to close a JSX attribute expression")?,
                ),
                _ => {
                    self.error(
                        format!(
                            "expected a string or `{{ expression }}` as JSX attribute value, found {}",
                            value_token.kind.describe()
                        ),
                        value_token.span,
                        value_token.line,
                        value_token.col,
                    );
                    return None;
                }
            };
            attrs.push(JsxAttr {
                name: attr_name,
                value,
                span: Span::new(aspan.start, self.last_end),
            });
        }

        let mut children = Vec::new();
        loop {
            let token = self.peek().clone();
            match token.kind {
                TokenKind::JsxText(text) => {
                    self.bump();
                    if !text.trim().is_empty() {
                        children.push(JsxChild::Text(text));
                    }
                }
                TokenKind::LBrace => {
                    let expr = self.parse_braced_expr("to close a JSX child expression")?;
                    children.push(JsxChild::Expr(expr));
                }
                TokenKind::JsxTagOpen => {
                    children.push(JsxChild::Element(self.parse_jsx()?));
                }
                TokenKind::JsxTagCloseOpen => {
                    self.bump();
                    let (close_name, cspan) = self.expect_soft_name("in a JSX closing tag")?;
                    let mut close_path = vec![close_name];
                    while self.eat(&TokenKind::Dot).is_some() {
                        close_path
                            .push(self.expect_member_name("after `.` in a JSX closing tag")?.0);
                    }
                    if close_path != path {
                        let (line, col) = self.position(cspan.start);
                        self.error(
                            format!(
                                "JSX closing tag `{}` does not match opening tag `{}`",
                                close_path.join("."),
                                path.join(".")
                            ),
                            cspan,
                            line,
                            col,
                        );
                    }
                    self.expect(TokenKind::JsxTagEnd, "to close a JSX tag")?;
                    break;
                }
                _ => {
                    self.error(
                        format!(
                            "expected JSX text, `{{ expression }}`, or a closing tag, found {}",
                            token.kind.describe()
                        ),
                        token.span,
                        token.line,
                        token.col,
                    );
                    return None;
                }
            }
        }

        Some(JsxElement {
            path,
            attrs,
            children,
            self_closing: false,
            span: Span::new(open.span.start, self.last_end),
        })
    }
}
