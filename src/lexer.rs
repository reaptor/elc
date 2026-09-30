//! Byte-level lexer for the F# subset. Produces tokens annotated with line/column and
//! adjacency flags; the offside rule is applied by the parser using those annotations.
use crate::diag::Diagnostic;
use crate::span::Span;
use std::sync::Arc;

pub type Name = Arc<str>;

#[derive(Clone, Debug, PartialEq)]
pub enum InterpPart {
    Lit(String),
    /// Byte range (in the file) of the embedded expression.
    Expr(u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kw {
    And, As, Begin, Do, DoBang, Done, Downto, Elif, Else, End, False, Finally, For, Fun, Function, If, In,
    Inline, Internal, Let, LetBang, Match, MatchBang, Member, Module, Mutable, Namespace, New, Null, Of, Open,
    Private, Public, Rec, Return, ReturnBang, Static, Then, To, True, Try, Type, Use, UseBang, When, While,
    With, Yield, YieldBang,
    /// Reserved words we do not support (class, interface, ...). The text is kept in the token ident.
    Unsupported,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(Name),
    TypeVar(Name),
    Int(String),
    Float(f64),
    Str(String),
    Interp(Vec<InterpPart>),
    Char(char),
    Kw(Kw),
    Op(Name),
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    LBrackBar,
    BarRBrack,
    LBraceBar,
    BarRBrace,
    LAttr,
    RAttr,
    Comma,
    Semi,
    Colon,
    Dot,
    DotDot,
    Underscore,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: Tok,
    pub lo: u32,
    pub hi: u32,
    pub line: u32,
    pub col: u32,
    /// First token on its line.
    pub nl: bool,
    /// Whitespace (or line start) directly before the token.
    pub sp_before: bool,
    /// Whitespace (or end of input) directly after the token.
    pub sp_after: bool,
}

impl Token {
    pub fn span(&self) -> Span {
        Span::new(self.lo, self.hi)
    }
}

fn keyword(s: &str) -> Option<Kw> {
    Some(match s {
        "and" => Kw::And,
        "as" => Kw::As,
        "begin" => Kw::Begin,
        "do" => Kw::Do,
        "done" => Kw::Done,
        "downto" => Kw::Downto,
        "elif" => Kw::Elif,
        "else" => Kw::Else,
        "end" => Kw::End,
        "false" => Kw::False,
        "finally" => Kw::Finally,
        "for" => Kw::For,
        "fun" => Kw::Fun,
        "function" => Kw::Function,
        "if" => Kw::If,
        "in" => Kw::In,
        "inline" => Kw::Inline,
        "internal" => Kw::Internal,
        "let" => Kw::Let,
        "match" => Kw::Match,
        "member" => Kw::Member,
        "module" => Kw::Module,
        "mutable" => Kw::Mutable,
        "namespace" => Kw::Namespace,
        "new" => Kw::New,
        "null" => Kw::Null,
        "of" => Kw::Of,
        "open" => Kw::Open,
        "private" => Kw::Private,
        "public" => Kw::Public,
        "rec" => Kw::Rec,
        "return" => Kw::Return,
        "static" => Kw::Static,
        "then" => Kw::Then,
        "to" => Kw::To,
        "true" => Kw::True,
        "try" => Kw::Try,
        "type" => Kw::Type,
        "use" => Kw::Use,
        "when" => Kw::When,
        "while" => Kw::While,
        "with" => Kw::With,
        "yield" => Kw::Yield,
        "abstract" | "base" | "class" | "default" | "delegate" | "downcast" | "exception" | "extern" | "fixed"
        | "global" | "inherit" | "interface" | "lazy" | "override" | "sig" | "struct" | "upcast" | "val" | "void"
        | "assert" => Kw::Unsupported,
        _ => return None,
    })
}

fn is_op_char(c: u8) -> bool {
    matches!(c, b'!' | b'%' | b'&' | b'*' | b'+' | b'-' | b'.' | b'/' | b'<' | b'=' | b'>' | b'?' | b'@' | b'^' | b'|' | b'~' | b':')
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}
fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '\''
}

pub struct Lexed {
    pub tokens: Vec<Token>,
    pub diags: Vec<Diagnostic>,
}

pub fn lex(src: &str) -> Lexed {
    lex_range(src, 0, src.len())
}

/// Lex `src[start..end]`; line/col numbers are relative to the start of that range's first line
/// (used for interpolated string expressions, where only relative positions matter).
pub fn lex_range(src: &str, start: usize, end: usize) -> Lexed {
    let bytes = src.as_bytes();
    let mut toks: Vec<Token> = Vec::with_capacity((end - start) / 4 + 4);
    let mut diags = Vec::new();
    let mut i = start;
    let mut line: u32 = 0;
    let mut line_start = start;
    let mut at_line_start = true; // no token emitted yet on this line
    let mut attr_depth = 0u32;
    let err = |diags: &mut Vec<Diagnostic>, lo: usize, hi: usize, msg: &str| {
        diags.push(Diagnostic::error("syntax", "Syntax problem", Span::new(lo as u32, hi as u32), msg));
    };

    macro_rules! push {
        ($kind:expr, $lo:expr, $hi:expr) => {{
            let lo: usize = $lo;
            let hi: usize = $hi;
            let col = src[line_start..lo].chars().count() as u32;
            let sp_before = lo == start || bytes[lo - 1].is_ascii_whitespace();
            let sp_after = hi >= end || bytes[hi].is_ascii_whitespace();
            toks.push(Token { kind: $kind, lo: lo as u32, hi: hi as u32, line, col, nl: at_line_start, sp_before, sp_after });
            at_line_start = false;
        }};
    }

    while i < end {
        let b = bytes[i];
        match b {
            b'\n' => {
                i += 1;
                line += 1;
                line_start = i;
                at_line_start = true;
            }
            b' ' | b'\t' | b'\r' => i += 1,
            b'/' if i + 1 < end && bytes[i + 1] == b'/' => {
                while i < end && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'(' if i + 1 < end && bytes[i + 1] == b'*' && !(i + 2 < end && bytes[i + 2] == b')') => {
                // block comment (nested)
                let lo = i;
                let mut depth = 1;
                i += 2;
                while i < end && depth > 0 {
                    if bytes[i] == b'(' && i + 1 < end && bytes[i + 1] == b'*' {
                        depth += 1;
                        i += 2;
                    } else if bytes[i] == b'*' && i + 1 < end && bytes[i + 1] == b')' {
                        depth -= 1;
                        i += 2;
                    } else {
                        if bytes[i] == b'\n' {
                            line += 1;
                            line_start = i + 1;
                            at_line_start = true;
                        }
                        i += 1;
                    }
                }
                if depth > 0 {
                    err(&mut diags, lo, lo + 2, "This comment is never closed. Add `*)` to close it.");
                }
            }
            b'(' => {
                if i + 2 < end && bytes[i + 1] == b'*' && bytes[i + 2] == b')' {
                    push!(Tok::LParen, i, i + 1);
                    push!(Tok::Op("*".into()), i + 1, i + 2);
                    push!(Tok::RParen, i + 2, i + 3);
                    i += 3;
                } else {
                    push!(Tok::LParen, i, i + 1);
                    i += 1;
                }
            }
            b')' => {
                push!(Tok::RParen, i, i + 1);
                i += 1;
            }
            b'[' => {
                if i + 1 < end && bytes[i + 1] == b'|' && !(i + 2 < end && bytes[i + 2] == b']') {
                    push!(Tok::LBrackBar, i, i + 2);
                    i += 2;
                } else if i + 1 < end && bytes[i + 1] == b'<' && !(i + 2 < end && is_op_char(bytes[i + 2]) && bytes[i + 2] != b'<') {
                    push!(Tok::LAttr, i, i + 2);
                    attr_depth += 1;
                    i += 2;
                } else {
                    push!(Tok::LBracket, i, i + 1);
                    i += 1;
                }
            }
            b']' => {
                push!(Tok::RBracket, i, i + 1);
                i += 1;
            }
            b'{' => {
                if i + 1 < end && bytes[i + 1] == b'|' {
                    push!(Tok::LBraceBar, i, i + 2);
                    i += 2;
                } else {
                    push!(Tok::LBrace, i, i + 1);
                    i += 1;
                }
            }
            b'}' => {
                push!(Tok::RBrace, i, i + 1);
                i += 1;
            }
            b',' => {
                push!(Tok::Comma, i, i + 1);
                i += 1;
            }
            b';' => {
                push!(Tok::Semi, i, i + 1);
                i += 1;
            }
            b'"' => {
                let lo = i;
                let (s, ni, ok) = lex_string(src, i, end);
                if !ok {
                    err(&mut diags, lo, lo + 1, "This string is never closed. Add a closing `\"`.");
                }
                // count newlines inside triple/multi-line strings
                push!(Tok::Str(s), lo, ni);
                for (k, &ch) in bytes[lo..ni].iter().enumerate() {
                    if ch == b'\n' {
                        line += 1;
                        line_start = lo + k + 1;
                    }
                }
                i = ni;
            }
            b'$' if i + 1 < end && bytes[i + 1] == b'"' => {
                let lo = i;
                let (parts, ni, ok) = lex_interp(src, i + 1, end);
                if !ok {
                    err(&mut diags, lo, lo + 2, "This interpolated string is never closed.");
                }
                push!(Tok::Interp(parts), lo, ni);
                i = ni;
            }
            b'\'' => {
                // char literal or type variable
                let rest = &src[i + 1..end];
                let mut chars = rest.chars();
                let c1 = chars.next();
                if let Some('\\') = c1 {
                    // escaped char literal
                    let lo = i;
                    let mut j = i + 2;
                    while j < end && bytes[j] != b'\'' && bytes[j] != b'\n' {
                        j += 1;
                    }
                    let esc = &src[i + 2..j.min(end)];
                    let ch = match esc {
                        "n" => '\n',
                        "t" => '\t',
                        "r" => '\r',
                        "\\" => '\\',
                        "'" => '\'',
                        "\"" => '"',
                        "0" => '\0',
                        _ => '?',
                    };
                    j = (j + 1).min(end);
                    push!(Tok::Char(ch), lo, j);
                    i = j;
                } else if let (Some(c), Some('\'')) = (c1, chars.next()) {
                    let lo = i;
                    let hi = i + 1 + c.len_utf8() + 1;
                    push!(Tok::Char(c), lo, hi);
                    i = hi;
                } else if c1.map_or(false, is_ident_start) {
                    let lo = i;
                    let mut j = i + 1;
                    while j < end {
                        let c = src[j..].chars().next().unwrap();
                        if is_ident_char(c) && c != '\'' {
                            j += c.len_utf8();
                        } else {
                            break;
                        }
                    }
                    push!(Tok::TypeVar(src[lo..j].into()), lo, j);
                    i = j;
                } else {
                    err(&mut diags, i, i + 1, "I did not expect this `'`.");
                    i += 1;
                }
            }
            b'0'..=b'9' => {
                let lo = i;
                let mut j = i;
                let mut is_float = false;
                if bytes[j] == b'0' && j + 1 < end && matches!(bytes[j + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O') {
                    j += 2;
                    while j < end && (bytes[j].is_ascii_hexdigit() || bytes[j] == b'_') {
                        j += 1;
                    }
                } else {
                    while j < end && (bytes[j].is_ascii_digit() || bytes[j] == b'_') {
                        j += 1;
                    }
                    if j + 1 < end && bytes[j] == b'.' && bytes[j + 1].is_ascii_digit() {
                        is_float = true;
                        j += 1;
                        while j < end && bytes[j].is_ascii_digit() {
                            j += 1;
                        }
                    } else if j < end && bytes[j] == b'.' && !(j + 1 < end && (bytes[j + 1] == b'.' || is_ident_start(bytes[j + 1] as char))) {
                        // `1.` float literal
                        is_float = true;
                        j += 1;
                    }
                    if j < end && (bytes[j] == b'e' || bytes[j] == b'E') {
                        let mut k = j + 1;
                        if k < end && (bytes[k] == b'+' || bytes[k] == b'-') {
                            k += 1;
                        }
                        if k < end && bytes[k].is_ascii_digit() {
                            is_float = true;
                            while k < end && bytes[k].is_ascii_digit() {
                                k += 1;
                            }
                            j = k;
                        }
                    }
                }
                let text: String = src[lo..j].chars().filter(|c| *c != '_').collect();
                // suffixes (unsupported numeric types)
                let mut suffix_end = j;
                while suffix_end < end && (bytes[suffix_end].is_ascii_alphabetic()) {
                    suffix_end += 1;
                }
                if suffix_end > j {
                    let suffix = &src[j..suffix_end];
                    err(
                        &mut diags,
                        lo,
                        suffix_end,
                        &format!("NOT SUPPORTED IN ELC: the numeric literal suffix `{}`. Only `int` and `float` literals are supported.", suffix),
                    );
                    j = suffix_end;
                }
                if is_float {
                    push!(Tok::Float(text.parse().unwrap_or(0.0)), lo, j);
                } else {
                    push!(Tok::Int(text), lo, j);
                }
                i = j;
            }
            b'`' if i + 1 < end && bytes[i + 1] == b'`' => {
                let lo = i;
                let mut j = i + 2;
                while j + 1 < end && !(bytes[j] == b'`' && bytes[j + 1] == b'`') {
                    j += 1;
                }
                let name = &src[i + 2..j.min(end)];
                j = (j + 2).min(end);
                push!(Tok::Ident(name.into()), lo, j);
                i = j;
            }
            _ if is_op_char(b) => {
                let lo = i;
                let mut j = i;
                while j < end && is_op_char(bytes[j]) {
                    j += 1;
                }
                // `|]` / `|}` terminators: `]` and `}` are not operator characters, so they follow the op run
                if bytes[j - 1] == b'|' && j < end && (bytes[j] == b']' || bytes[j] == b'}') {
                    if j - lo == 1 {
                        let closing = if bytes[j] == b']' { Tok::BarRBrack } else { Tok::BarRBrace };
                        push!(closing, lo, j + 1);
                        i = j + 1;
                        continue;
                    }
                    // operator glued to the terminator, e.g. `x ||]`: lex the operator first
                    j -= 1;
                }
                let mut text = &src[lo..j];
                // Split leading sequences that are separate tokens.
                if text.starts_with("|]") {
                    push!(Tok::BarRBrack, lo, lo + 2);
                    i = lo + 2;
                    continue;
                }
                if text.starts_with("|}") {
                    push!(Tok::BarRBrace, lo, lo + 2);
                    i = lo + 2;
                    continue;
                }
                // `>]` closes an attribute
                if attr_depth > 0 && text.starts_with(">") && j < end && bytes[j] == b']' && text == ">" {
                    push!(Tok::RAttr, lo, j + 1);
                    attr_depth -= 1;
                    i = j + 1;
                    continue;
                }
                // a trailing `|]`/`|}` glued to other operator chars is unusual; handle `|]` inside
                if let Some(p) = text.find("|]").or_else(|| text.find("|}")) {
                    if p > 0 {
                        text = &text[..p];
                        j = lo + p;
                    }
                }
                // `..` standalone
                let tok = match text {
                    "." => Tok::Dot,
                    ".." => Tok::DotDot,
                    ":" => Tok::Colon,
                    _ => Tok::Op(text.into()),
                };
                // `.` followed by `[` etc. are fine; but an operator may end with '.' e.g. `x.` no
                push!(tok, lo, j);
                i = j;
            }
            _ => {
                let c = src[i..].chars().next().unwrap();
                if is_ident_start(c) {
                    let lo = i;
                    let mut j = i;
                    while j < end {
                        let c = src[j..].chars().next().unwrap();
                        if is_ident_char(c) {
                            j += c.len_utf8();
                        } else {
                            break;
                        }
                    }
                    let text = &src[lo..j];
                    if text == "_" {
                        push!(Tok::Underscore, lo, j);
                        i = j;
                    } else if let Some(kw) = keyword(text) {
                        // `let!`, `do!`, `use!`, `return!`, `yield!`, `match!`
                        let bang = j < end && bytes[j] == b'!' && !(j + 1 < end && is_op_char(bytes[j + 1]));
                        let kw2 = if bang {
                            match kw {
                                Kw::Let => Some(Kw::LetBang),
                                Kw::Do => Some(Kw::DoBang),
                                Kw::Use => Some(Kw::UseBang),
                                Kw::Return => Some(Kw::ReturnBang),
                                Kw::Yield => Some(Kw::YieldBang),
                                Kw::Match => Some(Kw::MatchBang),
                                _ => None,
                            }
                        } else {
                            None
                        };
                        if let Some(k2) = kw2 {
                            push!(Tok::Kw(k2), lo, j + 1);
                            i = j + 1;
                        } else if kw == Kw::Unsupported {
                            push!(Tok::Ident(text.into()), lo, j); // reported by the parser as unsupported when used as keyword
                            // mark as keyword via Kw::Unsupported by re-labelling the token
                            let t = toks.last_mut().unwrap();
                            t.kind = Tok::Kw(Kw::Unsupported);
                            i = j;
                        } else {
                            push!(Tok::Kw(kw), lo, j);
                            i = j;
                        }
                    } else {
                        push!(Tok::Ident(text.into()), lo, j);
                        i = j;
                    }
                } else {
                    err(&mut diags, i, i + c.len_utf8(), &format!("I do not recognize the character `{}`.", c));
                    i += c.len_utf8();
                }
            }
        }
    }
    let col = src[line_start..end].chars().count() as u32;
    toks.push(Token { kind: Tok::Eof, lo: end as u32, hi: end as u32, line: line + 1, col: 0, nl: true, sp_before: true, sp_after: true });
    let _ = col;
    Lexed { tokens: toks, diags }
}

fn unescape(src: &str, i: &mut usize, out: &mut String) {
    // src[*i] is the char after the backslash
    let c = src[*i..].chars().next().unwrap();
    *i += c.len_utf8();
    match c {
        'n' => out.push('\n'),
        't' => out.push('\t'),
        'r' => out.push('\r'),
        'b' => out.push('\u{8}'),
        '0' => out.push('\0'),
        '\\' => out.push('\\'),
        '"' => out.push('"'),
        '\'' => out.push('\''),
        'u' => {
            let hex = &src[*i..(*i + 4).min(src.len())];
            if let Ok(n) = u32::from_str_radix(hex, 16) {
                if let Some(ch) = char::from_u32(n) {
                    out.push(ch);
                }
                *i += 4;
            }
        }
        'x' => {
            let hex = &src[*i..(*i + 2).min(src.len())];
            if let Ok(n) = u32::from_str_radix(hex, 16) {
                if let Some(ch) = char::from_u32(n) {
                    out.push(ch);
                }
                *i += 2;
            }
        }
        other => {
            out.push('\\');
            out.push(other);
        }
    }
}

/// Lex a (possibly triple-quoted) string starting at the opening quote. Returns (value, next index, closed).
fn lex_string(src: &str, start: usize, end: usize) -> (String, usize, bool) {
    let bytes = src.as_bytes();
    let mut out = String::new();
    if src[start..end].starts_with("\"\"\"") {
        let mut i = start + 3;
        while i < end {
            if src[i..end].starts_with("\"\"\"") {
                return (out, i + 3, true);
            }
            let c = src[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
        return (out, end, false);
    }
    let mut i = start + 1;
    while i < end {
        match bytes[i] {
            b'"' => return (out, i + 1, true),
            b'\\' => {
                i += 1;
                if i < end {
                    unescape(src, &mut i, &mut out);
                }
            }
            _ => {
                let c = src[i..].chars().next().unwrap();
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    (out, end, false)
}

fn lex_interp(src: &str, quote: usize, end: usize) -> (Vec<InterpPart>, usize, bool) {
    let bytes = src.as_bytes();
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut i = quote + 1;
    while i < end {
        match bytes[i] {
            b'"' => {
                if !cur.is_empty() {
                    parts.push(InterpPart::Lit(cur));
                }
                return (parts, i + 1, true);
            }
            b'\\' => {
                i += 1;
                if i < end {
                    unescape(src, &mut i, &mut cur);
                }
            }
            b'{' if i + 1 < end && bytes[i + 1] == b'{' => {
                cur.push('{');
                i += 2;
            }
            b'}' if i + 1 < end && bytes[i + 1] == b'}' => {
                cur.push('}');
                i += 2;
            }
            b'{' => {
                if !cur.is_empty() {
                    parts.push(InterpPart::Lit(std::mem::take(&mut cur)));
                }
                let lo = i + 1;
                let mut depth = 1;
                let mut j = lo;
                while j < end && depth > 0 {
                    match bytes[j] {
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        b'"' => {
                            let (_, nj, _) = lex_string(src, j, end);
                            j = nj;
                            continue;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                parts.push(InterpPart::Expr(lo as u32, (j - 1) as u32));
                i = j;
            }
            _ => {
                let c = src[i..].chars().next().unwrap();
                cur.push(c);
                i += c.len_utf8();
            }
        }
    }
    (parts, end, false)
}
