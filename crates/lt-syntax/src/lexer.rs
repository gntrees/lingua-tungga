//! Hand-written, error-tolerant lexer.
//!
//! The lexer is **mode driven**: template literals, `${}` interpolations and
//! JSX run in nested modes tracked on a stack. That is what lets `}` mean
//! three different things (block end, interpolation end, JSX expression end)
//! without the parser having to re-lex anything.

use crate::span::{line_cols_at, Span};
use crate::token::{LexError, Token, TokenKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Closer {
    /// `}` closes a `${ ... }` interpolation.
    InterpEnd,
    /// `}` closes a `{ ... }` JSX child/attribute expression.
    RBrace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mode {
    /// Inside template text, between `` ` `` and `${`/`` ` ``.
    Template,
    /// Inside an expression. `depth` counts nested `{` so `}` is unambiguous.
    Interp { depth: u32, closer: Closer },
    /// Inside a JSX tag: `<name attr="v">`, `</name>`, `<name/>`.
    JsxTag { closing: bool },
    /// Between a JSX opening tag and its matching close tag.
    JsxChildren,
}

#[derive(Debug, Clone, Copy)]
struct Mark {
    pos: usize,
    line: u32,
    col: u32,
}

pub struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    line: u32,
    col: u32,
    modes: Vec<Mode>,
    prev_sig: Option<TokenKind>,
    /// Line on which the previous significant token ended.
    prev_end_line: u32,
    errors: Vec<LexError>,
    comments: Vec<Span>,
}

/// Full lexer output, including the spans of skipped comments.
pub struct LexOutput {
    pub tokens: Vec<Token>,
    pub errors: Vec<LexError>,
    pub comments: Vec<Span>,
}

pub(crate) const INLINE_COMMENT_MESSAGE: &str =
    "inline comments are not allowed; put the comment on its own line";

/// Flags each comment that shares its start or end line with non-whitespace
/// code. Other comments on the same line do not count as code. One pass over
/// the source builds code runs, so many comments on one line stay fast.
pub(crate) fn inline_comment_flags(src: &str, comments: &[Span]) -> Vec<bool> {
    if comments.is_empty() {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..comments.len()).collect();
    order.sort_by_key(|&index| comments[index].start);
    let sorted: Vec<Span> = order.iter().map(|&index| comments[index]).collect();

    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut offset = 0usize;
    let mut comment_index = 0usize;
    while offset < src.len() {
        while comment_index < sorted.len() && sorted[comment_index].end <= offset {
            comment_index += 1;
        }
        if comment_index < sorted.len()
            && offset >= sorted[comment_index].start
            && offset < sorted[comment_index].end
        {
            offset = sorted[comment_index].end;
            continue;
        }
        let ch = src[offset..].chars().next().expect("char boundary");
        if ch.is_whitespace() {
            offset += ch.len_utf8();
            continue;
        }
        let run_start = offset;
        loop {
            while comment_index < sorted.len() && sorted[comment_index].end <= offset {
                comment_index += 1;
            }
            if comment_index < sorted.len()
                && offset >= sorted[comment_index].start
                && offset < sorted[comment_index].end
            {
                break;
            }
            let Some(next) = src[offset..].chars().next() else {
                break;
            };
            if next.is_whitespace() {
                break;
            }
            offset += next.len_utf8();
        }
        if offset > run_start {
            runs.push((run_start, offset));
        }
    }

    let newlines: Vec<usize> = src.match_indices('\n').map(|(index, _)| index).collect();
    let line_bounds = |at: usize| -> (usize, usize) {
        let index = newlines.partition_point(|&newline| newline < at);
        let start = if index == 0 {
            0
        } else {
            newlines[index - 1] + 1
        };
        let end = newlines.get(index).copied().unwrap_or(src.len());
        (start, end)
    };
    let has_code = |from: usize, to: usize| -> bool {
        if from >= to {
            return false;
        }
        let index = runs.partition_point(|&(_, end)| end <= from);
        runs.get(index).is_some_and(|&(start, _)| start < to)
    };

    comments
        .iter()
        .map(|comment| {
            let (start_line, _) = line_bounds(comment.start);
            let (_, end_line) = line_bounds(comment.end);
            has_code(start_line, comment.start) || has_code(comment.end, end_line)
        })
        .collect()
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
            col: 1,
            modes: Vec::new(),
            prev_sig: None,
            prev_end_line: 1,
            errors: Vec::new(),
            comments: Vec::new(),
        }
    }

    pub fn run(self) -> (Vec<Token>, Vec<LexError>) {
        let output = self.run_full();
        (output.tokens, output.errors)
    }

    pub fn run_full(mut self) -> LexOutput {
        let mut tokens = Vec::new();
        loop {
            let token = self.next_token();
            let is_eof = token.kind == TokenKind::Eof;
            if !is_eof {
                self.prev_end_line =
                    token.line + token.span.text(self.src).matches('\n').count() as u32;
                self.prev_sig = Some(token.kind.clone());
            }
            tokens.push(token);
            if is_eof {
                break;
            }
        }
        let inline = inline_comment_flags(self.src, &self.comments);
        let inline_spans: Vec<&Span> = self
            .comments
            .iter()
            .zip(inline)
            .filter(|(_, is_inline)| *is_inline)
            .map(|(span, _)| span)
            .collect();
        let offsets: Vec<usize> = inline_spans.iter().map(|span| span.start).collect();
        let positions = line_cols_at(self.src, &offsets);
        let inline_errors: Vec<LexError> = inline_spans
            .iter()
            .zip(positions)
            .map(|(span, pos)| LexError::error(INLINE_COMMENT_MESSAGE, **span, pos.line, pos.col))
            .collect();
        self.errors.extend(inline_errors);
        LexOutput {
            tokens,
            errors: self.errors,
            comments: self.comments,
        }
    }

    // ---------------------------------------------------------------- modes

    fn next_token(&mut self) -> Token {
        match self.modes.last().cloned() {
            Some(Mode::Template) => self.lex_template_part(),
            Some(Mode::JsxChildren) => self.lex_jsx_children(),
            Some(Mode::JsxTag { closing }) => self.lex_jsx_tag(closing),
            _ => self.lex_normal(),
        }
    }

    // -------------------------------------------------------------- char io

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek_at(&self, n: usize) -> Option<char> {
        self.src[self.pos..].chars().nth(n)
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn bump_n(&mut self, n: usize) {
        for _ in 0..n {
            self.bump();
        }
    }

    fn mark(&self) -> Mark {
        Mark {
            pos: self.pos,
            line: self.line,
            col: self.col,
        }
    }

    fn emit(&self, kind: TokenKind, mark: Mark) -> Token {
        Token {
            kind,
            span: Span::new(mark.pos, self.pos),
            line: mark.line,
            col: mark.col,
        }
    }

    fn emit_eof(&self) -> Token {
        let mark = self.mark();
        self.emit(TokenKind::Eof, mark)
    }

    fn error_at(&mut self, mark: Mark, message: impl Into<String>) {
        self.errors.push(LexError::error(
            message,
            Span::new(mark.pos, self.pos.max(mark.pos)),
            mark.line,
            mark.col,
        ));
    }

    // ----------------------------------------------------------- trivia

    /// Skip whitespace and comments. Returns false when at EOF.
    fn skip_trivia(&mut self) -> bool {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                Some('/') if self.peek_at(1) == Some('/') => {
                    let start = self.mark();
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.bump();
                    }
                    self.comments.push(Span::new(start.pos, self.pos));
                }
                Some('/') if self.peek_at(1) == Some('*') => {
                    let start = self.mark();
                    self.bump_n(2);
                    loop {
                        match self.peek() {
                            None => {
                                self.error_at(start, "unterminated block comment");
                                return false;
                            }
                            Some('*') if self.peek_at(1) == Some('/') => {
                                self.bump_n(2);
                                break;
                            }
                            _ => {
                                self.bump();
                            }
                        }
                    }
                    self.comments.push(Span::new(start.pos, self.pos));
                }
                _ => return self.peek().is_some(),
            }
        }
    }

    // ------------------------------------------------------------- normal

    fn lex_normal(&mut self) -> Token {
        loop {
            if !self.skip_trivia() {
                return self.emit_eof();
            }

            let mark = self.mark();
            let c = self.peek().expect("checked above");

            match c {
                'b' if self.peek_at(1) == Some('"') => {
                    self.bump();
                    return self.lex_bytes(mark);
                }
                '"' => return self.lex_string(mark),
                '`' => {
                    self.bump();
                    self.modes.push(Mode::Template);
                    return self.emit(TokenKind::TemplateStart, mark);
                }
                c if c.is_ascii_digit() => return self.lex_number(mark),
                c if is_ident_start(c) => return self.lex_ident(mark),
                '<' if self.jsx_allowed_here() && self.peek_at(1).is_some_and(is_ident_start) => {
                    self.bump();
                    self.modes.push(Mode::JsxTag { closing: false });
                    return self.emit(TokenKind::JsxTagOpen, mark);
                }
                _ => match self.lex_punct(mark) {
                    Some(token) => return token,
                    None => continue,
                },
            }
        }
    }

    /// JSX may only start where an expression may start. Without this, `a < b`
    /// and `List<Int>` would be misread as the beginning of an element.
    ///
    /// A token that can end an expression only continues with `<` as a
    /// comparison on the same line; a newline starts a fresh statement, which
    /// may be a JSX expression. Anything else is already an expression
    /// position (`=`, `(`, `,`, `:`, an operator, `return`, `match`, …).
    fn jsx_allowed_here(&self) -> bool {
        let Some(previous) = &self.prev_sig else {
            return true;
        };
        if self.line > self.prev_end_line {
            // A newline starts a fresh statement at the top level, but inside
            // brackets an expression can continue across the line. Require a
            // real tag before switching modes when the previous token closed an
            // expression, so `List\n<I64>` and line-wrapped comparisons stay
            // ordinary `<` tokens.
            if ends_expression(previous) {
                return self.looks_like_jsx_tag();
            }
            return true;
        }
        !ends_expression(previous)
    }

    /// Look ahead from the current `<` for enough tag syntax to distinguish a
    /// real JSX element from a line-wrapped comparison or generic type argument.
    fn looks_like_jsx_tag(&self) -> bool {
        let rest = &self.src[self.pos..];
        let mut chars = rest.char_indices().peekable();
        if !matches!(chars.next(), Some((_, '<'))) {
            return false;
        }
        let Some((_, first)) = chars.next() else {
            return false;
        };
        if !is_ident_start(first) {
            return false;
        }
        let mut path = String::new();
        path.push(first);
        while let Some(&(_, c)) = chars.peek() {
            if is_ident_continue(c) {
                path.push(c);
                chars.next();
            } else {
                break;
            }
        }
        while matches!(chars.peek(), Some(&(_, '.'))) {
            chars.next();
            path.push('.');
            let Some((_, c)) = chars.next() else {
                return false;
            };
            if !is_ident_start(c) {
                return false;
            }
            path.push(c);
            while let Some(&(_, c)) = chars.peek() {
                if is_ident_continue(c) {
                    path.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
        }

        let mut saw_attr = false;
        loop {
            while matches!(chars.peek(), Some(&(_, c)) if c.is_whitespace()) {
                chars.next();
            }
            match chars.peek().copied() {
                None => return false,
                Some((_, '>')) => {
                    chars.next();
                    if saw_attr {
                        return true;
                    }
                    let after = chars.peek().map_or(rest.len(), |(index, _)| *index);
                    return has_closing_tag(&rest[after..], &path);
                }
                Some((_, '/')) => {
                    let mut clone = chars.clone();
                    clone.next();
                    return matches!(clone.peek(), Some(&(_, '>')));
                }
                Some((_, c)) if is_ident_start(c) => {
                    saw_attr = true;
                    chars.next();
                    while let Some(&(_, c)) = chars.peek() {
                        if is_ident_continue(c) || c == '-' {
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    while matches!(chars.peek(), Some(&(_, c)) if c.is_whitespace()) {
                        chars.next();
                    }
                    if !matches!(chars.peek(), Some(&(_, '='))) {
                        continue;
                    }
                    chars.next();
                    while matches!(chars.peek(), Some(&(_, c)) if c.is_whitespace()) {
                        chars.next();
                    }
                    match chars.peek().copied() {
                        Some((_, '"')) => {
                            chars.next();
                            let mut closed = false;
                            for (_, ch) in chars.by_ref() {
                                if ch == '"' {
                                    closed = true;
                                    break;
                                }
                                if ch == '\n' {
                                    break;
                                }
                            }
                            if !closed {
                                return false;
                            }
                        }
                        Some((_, '{')) => {
                            let mut depth = 0u32;
                            let mut closed = false;
                            while let Some((_, ch)) = chars.next() {
                                match ch {
                                    '{' => depth += 1,
                                    '}' => {
                                        depth -= 1;
                                        if depth == 0 {
                                            closed = true;
                                            break;
                                        }
                                    }
                                    '"' => {
                                        let mut string_closed = false;
                                        while let Some((_, inner)) = chars.next() {
                                            if inner == '\\' {
                                                chars.next();
                                            } else if inner == '"' {
                                                string_closed = true;
                                                break;
                                            } else if inner == '\n' {
                                                return false;
                                            }
                                        }
                                        if !string_closed {
                                            return false;
                                        }
                                    }
                                    '`' => {
                                        let mut template_closed = false;
                                        while let Some((_, inner)) = chars.next() {
                                            if inner == '\\' {
                                                chars.next();
                                            } else if inner == '`' {
                                                template_closed = true;
                                                break;
                                            }
                                        }
                                        if !template_closed {
                                            return false;
                                        }
                                    }
                                    '/' if matches!(chars.peek(), Some(&(_, '/'))) => {
                                        chars.next();
                                        for (_, inner) in chars.by_ref() {
                                            if inner == '\n' {
                                                break;
                                            }
                                        }
                                    }
                                    '/' if matches!(chars.peek(), Some(&(_, '*'))) => {
                                        chars.next();
                                        let mut previous = '\0';
                                        let mut comment_closed = false;
                                        for (_, inner) in chars.by_ref() {
                                            if previous == '*' && inner == '/' {
                                                comment_closed = true;
                                                break;
                                            }
                                            previous = inner;
                                        }
                                        if !comment_closed {
                                            return false;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            if !closed {
                                return false;
                            }
                        }
                        _ => return false,
                    }
                }
                _ => return false,
            }
        }
    }

    fn lex_punct(&mut self, mark: Mark) -> Option<Token> {
        let c = self.peek().expect("checked by caller");
        let token = match c {
            '{' => {
                self.bump();
                if let Some(Mode::Interp { depth, .. }) = self.modes.last_mut() {
                    *depth += 1;
                }
                self.emit(TokenKind::LBrace, mark)
            }
            '}' => {
                let top = self.modes.last().cloned();
                if let Some(Mode::Interp { depth, closer }) = top {
                    if depth == 0 {
                        self.modes.pop();
                        self.bump();
                        let kind = match closer {
                            Closer::InterpEnd => TokenKind::InterpEnd,
                            Closer::RBrace => TokenKind::RBrace,
                        };
                        return Some(self.emit(kind, mark));
                    }
                    if let Some(Mode::Interp { depth, .. }) = self.modes.last_mut() {
                        *depth -= 1;
                    }
                    self.bump();
                    return Some(self.emit(TokenKind::RBrace, mark));
                }
                self.bump();
                self.emit(TokenKind::RBrace, mark)
            }
            '-' => {
                if self.peek_at(1) == Some('>') {
                    self.bump_n(2);
                    self.emit(TokenKind::Arrow, mark)
                } else {
                    self.bump();
                    self.emit(TokenKind::Minus, mark)
                }
            }
            '=' => {
                if self.peek_at(1) == Some('>') {
                    self.bump_n(2);
                    self.emit(TokenKind::FatArrow, mark)
                } else if self.peek_at(1) == Some('=') {
                    self.bump_n(2);
                    self.emit(TokenKind::EqEq, mark)
                } else {
                    self.bump();
                    self.emit(TokenKind::Eq, mark)
                }
            }
            '!' => {
                if self.peek_at(1) == Some('=') {
                    self.bump_n(2);
                    self.emit(TokenKind::BangEq, mark)
                } else {
                    self.bump();
                    self.emit(TokenKind::Bang, mark)
                }
            }
            '<' => {
                if self.peek_at(1) == Some('=') {
                    self.bump_n(2);
                    self.emit(TokenKind::LtEq, mark)
                } else if self.peek_at(1) == Some('<') {
                    self.bump_n(2);
                    self.emit(TokenKind::Shl, mark)
                } else {
                    self.bump();
                    self.emit(TokenKind::Lt, mark)
                }
            }
            '>' => {
                if self.peek_at(1) == Some('=') {
                    self.bump_n(2);
                    self.emit(TokenKind::GtEq, mark)
                } else if self.peek_at(1) == Some('>') {
                    self.bump_n(2);
                    self.emit(TokenKind::Shr, mark)
                } else {
                    self.bump();
                    self.emit(TokenKind::Gt, mark)
                }
            }
            '&' => {
                if self.peek_at(1) == Some('&') {
                    self.bump_n(2);
                    self.emit(TokenKind::AmpAmp, mark)
                } else {
                    self.bump();
                    self.emit(TokenKind::Amp, mark)
                }
            }
            '^' => {
                self.bump();
                self.emit(TokenKind::Caret, mark)
            }
            '~' => {
                self.bump();
                self.emit(TokenKind::Tilde, mark)
            }
            '|' => {
                if self.peek_at(1) == Some('|') {
                    self.bump_n(2);
                    self.emit(TokenKind::PipePipe, mark)
                } else {
                    self.bump();
                    self.emit(TokenKind::Pipe, mark)
                }
            }
            '(' => {
                self.bump();
                self.emit(TokenKind::LParen, mark)
            }
            ')' => {
                self.bump();
                self.emit(TokenKind::RParen, mark)
            }
            '[' => {
                self.bump();
                self.emit(TokenKind::LBracket, mark)
            }
            ']' => {
                self.bump();
                self.emit(TokenKind::RBracket, mark)
            }
            ',' => {
                self.bump();
                self.emit(TokenKind::Comma, mark)
            }
            ':' => {
                if self.peek_at(1) == Some(':') {
                    self.bump_n(2);
                    self.emit(TokenKind::ColonColon, mark)
                } else if self.peek_at(1) == Some('=') {
                    self.bump_n(2);
                    self.emit(TokenKind::ColonEq, mark)
                } else {
                    self.bump();
                    self.emit(TokenKind::Colon, mark)
                }
            }
            '.' => {
                self.bump();
                self.emit(TokenKind::Dot, mark)
            }
            '?' => {
                self.bump();
                self.emit(TokenKind::Question, mark)
            }
            ';' => {
                self.bump();
                self.emit(TokenKind::Semicolon, mark)
            }
            '+' => {
                self.bump();
                self.emit(TokenKind::Plus, mark)
            }
            '*' => {
                self.bump();
                self.emit(TokenKind::Star, mark)
            }
            '/' => {
                self.bump();
                self.emit(TokenKind::Slash, mark)
            }
            '%' => {
                self.bump();
                self.emit(TokenKind::Percent, mark)
            }
            other => {
                self.bump();
                self.error_at(mark, format!("unexpected character `{other}`"));
                return None;
            }
        };
        Some(token)
    }

    fn lex_number(&mut self, mark: Mark) -> Token {
        if self.peek() == Some('0') {
            if let Some(prefix) = self.peek_at(1) {
                let radix = match prefix {
                    'x' | 'X' => Some((16u32, "hexadecimal")),
                    'b' | 'B' => Some((2u32, "binary")),
                    'o' | 'O' => Some((8u32, "octal")),
                    _ => None,
                };
                if let Some((radix, label)) = radix {
                    if prefix.is_ascii_uppercase() {
                        self.bump_n(2);
                        self.error_at(
                            mark,
                            format!(
                                "use lowercase `0{}` for {label} integer literals",
                                prefix.to_ascii_lowercase()
                            ),
                        );
                        while let Some(c) = self.peek() {
                            if c.is_ascii_alphanumeric() || c == '_' {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                        return self.emit(TokenKind::Int, mark);
                    }
                    self.bump_n(2);
                    let digits_start = self.pos;
                    while let Some(c) = self.peek() {
                        if c.is_ascii_alphanumeric() || c == '_' {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    self.validate_radix_digits(
                        mark,
                        &self.src[digits_start..self.pos],
                        radix,
                        label,
                    );
                    return self.emit(TokenKind::Int, mark);
                }
            }
        }
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == '_' {
                self.bump();
            } else {
                break;
            }
        }

        let mut is_decimal = false;
        let mut trailing_underscore = self.src[mark.pos..self.pos].ends_with('_');
        if self.peek() == Some('.') && self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) {
            is_decimal = true;
            self.bump();
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() || c == '_' {
                    self.bump();
                } else {
                    break;
                }
            }
            if self.src[mark.pos..self.pos].ends_with('_') {
                trailing_underscore = true;
            }
            if matches!(self.peek(), Some('e') | Some('E')) {
                self.bump();
                if matches!(self.peek(), Some('+') | Some('-')) {
                    self.bump();
                }
                while let Some(c) = self.peek() {
                    if c.is_ascii_digit() || c == '_' {
                        self.bump();
                    } else {
                        break;
                    }
                }
                self.error_at(
                    mark,
                    "exponent notation is not allowed for Decimal literals",
                );
            }
        }

        if !is_decimal && matches!(self.peek(), Some('e') | Some('E')) {
            self.bump();
            if matches!(self.peek(), Some('+') | Some('-')) {
                self.bump();
            }
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() || c == '_' {
                    self.bump();
                } else {
                    break;
                }
            }
            self.error_at(
                mark,
                "exponent notation is not allowed for integer literals",
            );
        }

        if trailing_underscore {
            self.error_at(mark, "numeric literal may not end with `_`");
        }

        let kind = if is_decimal {
            TokenKind::Decimal
        } else {
            TokenKind::Int
        };
        self.emit(kind, mark)
    }

    fn validate_radix_digits(&mut self, mark: Mark, digits: &str, radix: u32, label: &str) {
        if digits.is_empty() {
            self.error_at(
                mark,
                format!("{label} integer literal is missing digits after its prefix"),
            );
            return;
        }
        let chars: Vec<char> = digits.chars().collect();
        let mut previous_underscore = false;
        for (index, ch) in chars.iter().copied().enumerate() {
            if ch == '_' {
                if index == 0
                    || index + 1 == chars.len()
                    || previous_underscore
                    || chars[index + 1] == '_'
                {
                    self.error_at(mark, "numeric literal may not start, end, or repeat `_`");
                    return;
                }
                previous_underscore = true;
                continue;
            }
            previous_underscore = false;
            if ch.to_digit(radix).is_none() {
                self.error_at(
                    mark,
                    format!("invalid digit `{ch}` for {label} integer literal"),
                );
                return;
            }
        }
    }

    fn lex_ident(&mut self, mark: Mark) -> Token {
        while let Some(c) = self.peek() {
            if is_ident_continue(c) {
                self.bump();
            } else {
                break;
            }
        }

        let text = &self.src[mark.pos..self.pos];
        let kind = match text {
            "package" => TokenKind::Package,
            "expose" => TokenKind::Expose,
            "api" => TokenKind::Api,
            "abi" => TokenKind::Abi,
            "struct" => TokenKind::Struct,
            "test" => TokenKind::Test,
            "enum" => TokenKind::Enum,
            "return" => TokenKind::Return,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "for" => TokenKind::For,
            "in" => TokenKind::In,
            "while" => TokenKind::While,
            "match" => TokenKind::Match,
            "use" => TokenKind::Use,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            "None" => TokenKind::NoneKw,
            "_" => TokenKind::Underscore,
            _ => TokenKind::Ident(text.to_string()),
        };
        self.emit(kind, mark)
    }

    fn lex_bytes(&mut self, mark: Mark) -> Token {
        self.bump(); // opening quote
        let mut out = Vec::new();
        loop {
            match self.peek() {
                None => {
                    self.error_at(mark, "unterminated bytes literal");
                    return self.emit_eof();
                }
                Some('"') => {
                    self.bump();
                    return self.emit(TokenKind::Bytes(out), mark);
                }
                Some('\n') => {
                    self.error_at(mark, "bytes literal may not contain a raw newline");
                    return self.emit(TokenKind::Bytes(out), mark);
                }
                Some('\\') => {
                    self.bump();
                    self.lex_byte_escape(&mut out, mark);
                }
                Some(c) if c.is_ascii() && (0x20..=0x7e).contains(&(c as u32)) => {
                    out.push(c as u8);
                    self.bump();
                }
                Some(c) => {
                    let at = self.mark();
                    self.bump();
                    if c.is_ascii() {
                        self.error_at(
                            at,
                            format!(
                                "bytes literal may only contain printable ASCII or escapes; use `\\x{:02x}` for control byte {:#04x}",
                                c as u32, c as u32
                            ),
                        );
                    } else {
                        let mut encoded = [0u8; 4];
                        let escapes: String = c
                            .encode_utf8(&mut encoded)
                            .bytes()
                            .map(|byte| format!("\\x{byte:02x}"))
                            .collect();
                        self.error_at(
                            at,
                            format!(
                                "bytes literal may only contain printable ASCII or escapes; write `{c}` as its UTF-8 bytes `{escapes}`"
                            ),
                        );
                    }
                }
            }
        }
    }

    fn lex_byte_escape(&mut self, out: &mut Vec<u8>, mark: Mark) {
        let Some(c) = self.peek() else {
            self.error_at(mark, "unterminated escape sequence");
            return;
        };
        match c {
            'n' => {
                out.push(b'\n');
                self.bump();
            }
            't' => {
                out.push(b'\t');
                self.bump();
            }
            'r' => {
                out.push(b'\r');
                self.bump();
            }
            '\\' => {
                out.push(b'\\');
                self.bump();
            }
            '"' => {
                out.push(b'"');
                self.bump();
            }
            'x' => {
                let esc = self.mark();
                self.bump();
                let hi = self.peek();
                let lo = self.peek_at(1);
                let parse = |c: Option<char>| c.and_then(|ch| ch.to_digit(16));
                if let (Some(hi_v), Some(lo_v)) = (parse(hi), parse(lo)) {
                    if hi.is_some_and(|ch| ch.is_ascii_hexdigit())
                        && lo.is_some_and(|ch| ch.is_ascii_hexdigit())
                    {
                        self.bump_n(2);
                        out.push((hi_v * 16 + lo_v) as u8);
                        return;
                    }
                }
                self.error_at(esc, "invalid `\\xHH` byte escape");
                while let Some(ch) = self.peek() {
                    if ch == '"' || ch == '\n' {
                        break;
                    }
                    self.bump();
                }
            }
            other => {
                let esc = self.mark();
                self.error_at(esc, format!("invalid escape `\\{other}` in bytes literal"));
                self.bump();
            }
        }
    }

    fn lex_string(&mut self, mark: Mark) -> Token {
        self.bump(); // opening quote
        let mut out = String::new();
        loop {
            match self.peek() {
                None => {
                    self.error_at(mark, "unterminated string literal");
                    return self.emit_eof();
                }
                Some('"') => {
                    self.bump();
                    return self.emit(TokenKind::Str(out), mark);
                }
                Some('\n') => {
                    self.error_at(mark, "string literal may not contain a raw newline");
                    return self.emit(TokenKind::Str(out), mark);
                }
                Some('\\') => {
                    self.bump();
                    if !self.lex_escape(&mut out, mark) {
                        return self.emit_eof();
                    }
                }
                Some(c) => {
                    out.push(c);
                    self.bump();
                }
            }
        }
    }

    /// Decode one escape sequence (the backslash is already consumed).
    /// Returns false when the input ended mid-escape.
    fn lex_escape(&mut self, out: &mut String, mark: Mark) -> bool {
        let Some(c) = self.peek() else {
            self.error_at(mark, "unterminated escape sequence");
            return false;
        };
        match c {
            'n' => {
                out.push('\n');
                self.bump();
            }
            't' => {
                out.push('\t');
                self.bump();
            }
            'r' => {
                out.push('\r');
                self.bump();
            }
            '\\' => {
                out.push('\\');
                self.bump();
            }
            '"' => {
                out.push('"');
                self.bump();
            }
            '`' => {
                out.push('`');
                self.bump();
            }
            '$' => {
                out.push('$');
                self.bump();
            }
            'u' => {
                let esc = self.mark();
                self.bump();
                if self.peek() != Some('{') {
                    self.error_at(esc, "expected `{` after `\\u`");
                    return true;
                }
                self.bump();
                let mut hex = String::new();
                while let Some(c) = self.peek() {
                    if c == '}' {
                        break;
                    }
                    hex.push(c);
                    self.bump();
                }
                if self.peek() != Some('}') {
                    self.error_at(esc, "unterminated unicode escape");
                    return true;
                }
                self.bump();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(ch) => out.push(ch),
                    None => self.error_at(esc, "invalid unicode escape"),
                }
            }
            other => {
                let esc = self.mark();
                self.error_at(esc, format!("invalid escape `\\{other}`"));
                out.push(other);
                self.bump();
            }
        }
        true
    }

    // ------------------------------------------------------------ template

    fn lex_template_part(&mut self) -> Token {
        let mark = self.mark();
        let mut text = String::new();
        loop {
            match self.peek() {
                None => {
                    self.error_at(mark, "unterminated template literal");
                    self.modes.clear();
                    return self.emit_eof();
                }
                Some('`') => {
                    if !text.is_empty() {
                        return self.emit(TokenKind::TemplateText(text), mark);
                    }
                    self.bump();
                    self.modes.pop();
                    return self.emit(TokenKind::TemplateEnd, mark);
                }
                Some('$') if self.peek_at(1) == Some('{') => {
                    if !text.is_empty() {
                        return self.emit(TokenKind::TemplateText(text), mark);
                    }
                    self.bump_n(2);
                    self.modes.push(Mode::Interp {
                        depth: 0,
                        closer: Closer::InterpEnd,
                    });
                    return self.emit(TokenKind::InterpStart, mark);
                }
                Some('\\') => {
                    self.bump();
                    if !self.lex_escape(&mut text, mark) {
                        self.modes.clear();
                        return self.emit_eof();
                    }
                }
                Some(c) => {
                    text.push(c);
                    self.bump();
                }
            }
        }
    }

    // ----------------------------------------------------------------- jsx

    fn lex_jsx_tag(&mut self, closing: bool) -> Token {
        loop {
            while let Some(c) = self.peek() {
                if c.is_whitespace() {
                    self.bump();
                } else {
                    break;
                }
            }

            let mark = self.mark();
            match self.peek() {
                None => {
                    self.error_at(mark, "unterminated JSX tag");
                    self.modes.clear();
                    return self.emit_eof();
                }
                Some('/') if self.peek_at(1) == Some('>') => {
                    self.bump_n(2);
                    self.modes.pop();
                    return self.emit(TokenKind::JsxTagSelfClose, mark);
                }
                Some('>') => {
                    self.bump();
                    self.modes.pop();
                    if !closing {
                        self.modes.push(Mode::JsxChildren);
                    } else {
                        // The element's children mode sits directly below.
                        if matches!(self.modes.last(), Some(Mode::JsxChildren)) {
                            self.modes.pop();
                        }
                    }
                    return self.emit(TokenKind::JsxTagEnd, mark);
                }
                Some('{') => {
                    self.bump();
                    self.modes.push(Mode::Interp {
                        depth: 0,
                        closer: Closer::RBrace,
                    });
                    return self.emit(TokenKind::LBrace, mark);
                }
                Some('"') => return self.lex_string(mark),
                Some(c) if is_ident_start(c) => return self.lex_ident(mark),
                Some('=') => {
                    self.bump();
                    return self.emit(TokenKind::Eq, mark);
                }
                // Qualified tag: `pkg.Component`.
                Some('.') => {
                    self.bump();
                    return self.emit(TokenKind::Dot, mark);
                }
                Some(c) => {
                    self.bump();
                    self.error_at(mark, format!("unexpected character `{c}` in JSX tag"));
                }
            }
        }
    }

    fn lex_jsx_children(&mut self) -> Token {
        let mark = self.mark();
        match self.peek() {
            None => {
                self.error_at(mark, "unterminated JSX element");
                self.modes.clear();
                self.emit_eof()
            }
            Some('{') => {
                self.bump();
                self.modes.push(Mode::Interp {
                    depth: 0,
                    closer: Closer::RBrace,
                });
                self.emit(TokenKind::LBrace, mark)
            }
            Some('<') => {
                if self.peek_at(1) == Some('/') {
                    self.bump_n(2);
                    self.modes.push(Mode::JsxTag { closing: true });
                    self.emit(TokenKind::JsxTagCloseOpen, mark)
                } else {
                    self.bump();
                    self.modes.push(Mode::JsxTag { closing: false });
                    self.emit(TokenKind::JsxTagOpen, mark)
                }
            }
            Some(_) => {
                let mut text = String::new();
                while let Some(c) = self.peek() {
                    if c == '<' || c == '{' {
                        break;
                    }
                    text.push(c);
                    self.bump();
                }
                self.emit(TokenKind::JsxText(text), mark)
            }
        }
    }
}

/// Tokens after which an expression must stop: a following `<` can only be a
/// comparison, not the start of a JSX element.
fn ends_expression(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Ident(_)
            | TokenKind::Int
            | TokenKind::Decimal
            | TokenKind::Str(_)
            | TokenKind::True
            | TokenKind::False
            | TokenKind::NoneKw
            | TokenKind::RParen
            | TokenKind::RBracket
            | TokenKind::RBrace
            | TokenKind::Question
            | TokenKind::TemplateEnd
            | TokenKind::JsxTagEnd
            | TokenKind::JsxTagSelfClose
    )
}

/// Does the source after an opening `<Name>` contain a matching `</Name>`?
fn has_closing_tag(source: &str, path: &str) -> bool {
    let mut search = source;
    while let Some(index) = search.find("</") {
        let rest = &search[index + 2..];
        let mut chars = rest.char_indices().peekable();
        while matches!(chars.peek(), Some(&(_, c)) if c.is_whitespace()) {
            chars.next();
        }
        let mut name = String::new();
        while let Some(&(_, c)) = chars.peek() {
            if is_ident_continue(c) || c == '.' {
                name.push(c);
                chars.next();
            } else {
                break;
            }
        }
        while matches!(chars.peek(), Some(&(_, c)) if c.is_whitespace()) {
            chars.next();
        }
        if name == path && matches!(chars.peek(), Some(&(_, '>'))) {
            return true;
        }
        search = &search[index + 2..];
    }
    false
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn is_ident_continue(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}
