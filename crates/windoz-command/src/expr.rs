//! `eval` expressions: `cmd a b; cmd2 && cmd3 || cmd4`, with quoting.
//!
//! Grammar and precedence follow AeroSpace's shell (MIT, `Sources/AppBundle/shell/shellParser.swift`),
//! which deliberately differs from POSIX: `|` binds tightest, then `&&`, then `||`, then `;`
//! (or newline). So `a || b && c` is `a || (b && c)`. Parentheses group. `&&`/`||` chains are
//! left-associative.
//!
//! Lexing is a bit more permissive than AeroSpace: words may mix quoted and bare parts
//! (`--format="%{app-name}"`), backslash escapes a character outside single quotes, and `#`
//! starts a comment only at the start of a word.

use crate::ast::Command;
use crate::parse::{parse_args, ParseError};

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Command(Command),
    /// `a; b` — run both, result is b's
    Seq(Vec<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    /// `a | b` — b's stdin is a's stdout; fails if any element fails (`set -o pipefail`).
    /// Added by the command agent: AeroSpace's shell has pipes (`echo a b | workspace --stdin next`).
    Pipe(Vec<Expr>),
}

impl Expr {
    /// All leaf commands, left to right.
    pub fn commands(&self) -> Vec<&Command> {
        let mut out = Vec::new();
        fn go<'a>(e: &'a Expr, out: &mut Vec<&'a Command>) {
            match e {
                Expr::Command(c) => out.push(c),
                Expr::Seq(v) | Expr::Pipe(v) => v.iter().for_each(|x| go(x, out)),
                Expr::And(a, b) | Expr::Or(a, b) => {
                    go(a, out);
                    go(b, out);
                }
            }
        }
        go(self, &mut out);
        out
    }

    /// True for the empty expression (`""`, only whitespace or comments).
    pub fn is_empty(&self) -> bool {
        matches!(self, Expr::Seq(v) if v.is_empty())
    }
}

pub fn parse(src: &str) -> Result<Expr, ParseError> {
    let raw = parse_raw(src)?;
    to_expr(&raw)
}

/// Normalized text of a command string (`config --get mode.main.binding.<key>` output):
/// words re-quoted like AeroSpace's `joinArgs`, operators spaced, `exec-and-forget` verbatim.
pub fn describe(src: &str) -> Result<String, ParseError> {
    if let Some(script) = crate::parse::exec_and_forget_script(src) {
        return Ok(if script.is_empty() {
            "exec-and-forget".to_string()
        } else {
            format!("exec-and-forget {script}")
        });
    }
    Ok(render(&parse_raw(src)?))
}

// ---------------------------------------------------------------------------------------------
// Lexer

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    Word(String),
    And,
    Or,
    Pipe,
    Sep,
    LParen,
    RParen,
}

impl Tok {
    fn describe(&self) -> String {
        match self {
            Tok::Word(w) => w.clone(),
            Tok::And => "&&".into(),
            Tok::Or => "||".into(),
            Tok::Pipe => "|".into(),
            Tok::Sep => ";".into(),
            Tok::LParen => "(".into(),
            Tok::RParen => ")".into(),
        }
    }
}

fn err(message: impl Into<String>) -> ParseError {
    ParseError {
        message: message.into(),
        usage: None,
    }
}

/// Shared word-lexing core. `operators` = recognise `; && || | ( )`, newline and comments.
pub(crate) fn lex(src: &str, operators: bool) -> Result<Vec<Tok>, ParseError> {
    let mut toks = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = src.chars().peekable();

    macro_rules! flush {
        () => {
            if in_word {
                toks.push(Tok::Word(std::mem::take(&mut cur)));
                in_word = false;
            }
        };
    }

    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(ch) => cur.push(ch),
                        None => return Err(err("Unclosed single quote")),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(e @ ('"' | '\\' | '$' | '`')) => cur.push(e),
                            Some('\n') => {}
                            Some(other) => {
                                cur.push('\\');
                                cur.push(other);
                            }
                            None => return Err(err("Unclosed double quote")),
                        },
                        Some(ch) => cur.push(ch),
                        None => return Err(err("Unclosed double quote")),
                    }
                }
            }
            '\\' => match chars.next() {
                Some('\n') => flush!(),
                Some(ch) => {
                    in_word = true;
                    cur.push(ch);
                }
                None => return Err(err("Trailing backslash")),
            },
            '\n' if operators => {
                flush!();
                toks.push(Tok::Sep);
            }
            '#' if operators && !in_word => {
                while let Some(&ch) = chars.peek() {
                    if ch == '\n' {
                        break;
                    }
                    chars.next();
                }
            }
            ';' if operators => {
                flush!();
                toks.push(Tok::Sep);
            }
            '&' if operators && chars.peek() == Some(&'&') => {
                chars.next();
                flush!();
                toks.push(Tok::And);
            }
            '|' if operators => {
                flush!();
                if chars.peek() == Some(&'|') {
                    chars.next();
                    toks.push(Tok::Or);
                } else {
                    toks.push(Tok::Pipe);
                }
            }
            '(' if operators => {
                flush!();
                toks.push(Tok::LParen);
            }
            ')' if operators => {
                flush!();
                toks.push(Tok::RParen);
            }
            c if c.is_whitespace() => flush!(),
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        toks.push(Tok::Word(cur));
    }
    Ok(toks)
}

// ---------------------------------------------------------------------------------------------
// Word-level tree

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Raw {
    Cmd(Vec<String>),
    Seq(Vec<Raw>),
    And(Vec<Raw>),
    Or(Vec<Raw>),
    Pipe(Vec<Raw>),
}

impl Raw {
    fn precedence(&self) -> u8 {
        match self {
            Raw::Cmd(_) => u8::MAX,
            Raw::Pipe(_) => 4,
            Raw::And(_) => 3,
            Raw::Or(_) => 2,
            Raw::Seq(_) => 1,
        }
    }
}

fn compound(mut items: Vec<Raw>, ctor: fn(Vec<Raw>) -> Raw) -> Raw {
    if items.len() == 1 {
        items.remove(0)
    } else {
        ctor(items)
    }
}

struct P {
    toks: Vec<Tok>,
    i: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i)
    }

    fn skip_seps(&mut self) {
        while self.peek() == Some(&Tok::Sep) {
            self.i += 1;
        }
    }

    fn seq(&mut self) -> Result<Raw, ParseError> {
        let mut items = Vec::new();
        loop {
            self.skip_seps();
            match self.peek() {
                None | Some(Tok::RParen) => break,
                _ => {}
            }
            items.push(self.or()?);
            match self.peek() {
                Some(Tok::Sep) => continue,
                None | Some(Tok::RParen) => break,
                Some(t) => return Err(err(format!("Unexpected token '{}'", t.describe()))),
            }
        }
        Ok(if items.len() == 1 {
            items.remove(0)
        } else {
            Raw::Seq(items)
        })
    }

    fn binary(
        &mut self,
        op: Tok,
        next: fn(&mut P) -> Result<Raw, ParseError>,
        ctor: fn(Vec<Raw>) -> Raw,
    ) -> Result<Raw, ParseError> {
        let mut items = vec![next(self)?];
        while self.peek() == Some(&op) {
            self.i += 1;
            self.skip_seps(); // allow a line break after a binary operator
            items.push(next(self)?);
        }
        Ok(compound(items, ctor))
    }

    fn or(&mut self) -> Result<Raw, ParseError> {
        self.binary(Tok::Or, P::and, Raw::Or)
    }

    fn and(&mut self) -> Result<Raw, ParseError> {
        self.binary(Tok::And, P::pipe, Raw::And)
    }

    fn pipe(&mut self) -> Result<Raw, ParseError> {
        self.binary(Tok::Pipe, P::primary, Raw::Pipe)
    }

    fn primary(&mut self) -> Result<Raw, ParseError> {
        if self.peek() == Some(&Tok::LParen) {
            self.i += 1;
            let inner = self.seq()?;
            if self.peek() != Some(&Tok::RParen) {
                let got = self
                    .peek()
                    .map(|t| t.describe())
                    .unwrap_or_else(|| "End of input".into());
                return Err(err(format!("Expected ')'. Got: '{got}'")));
            }
            self.i += 1;
            if matches!(&inner, Raw::Seq(v) if v.is_empty()) {
                return Err(err("Empty parentheses"));
            }
            return Ok(inner);
        }
        let mut words = Vec::new();
        while let Some(Tok::Word(w)) = self.peek() {
            words.push(w.clone());
            self.i += 1;
        }
        if words.is_empty() {
            let got = self
                .peek()
                .map(|t| t.describe())
                .unwrap_or_else(|| "End of input".into());
            return Err(err(format!("Expected at least one word. Got: '{got}'")));
        }
        Ok(Raw::Cmd(words))
    }
}

pub(crate) fn parse_raw(src: &str) -> Result<Raw, ParseError> {
    let toks = lex(src, true)?;
    let mut p = P { toks, i: 0 };
    let raw = p.seq()?;
    if let Some(t) = p.peek() {
        return Err(err(format!("Unexpected token '{}'", t.describe())));
    }
    Ok(raw)
}

fn to_expr(raw: &Raw) -> Result<Expr, ParseError> {
    Ok(match raw {
        Raw::Cmd(words) => {
            if words.first().map(String::as_str) == Some("eval") {
                return Err(err("Illegal eval (Tip: nested evals are forbidden)"));
            }
            Expr::Command(parse_args(words)?)
        }
        Raw::Seq(v) => Expr::Seq(v.iter().map(to_expr).collect::<Result<_, _>>()?),
        Raw::Pipe(v) => Expr::Pipe(v.iter().map(to_expr).collect::<Result<_, _>>()?),
        Raw::And(v) => fold(v, Expr::And)?,
        Raw::Or(v) => fold(v, Expr::Or)?,
    })
}

fn fold(v: &[Raw], ctor: fn(Box<Expr>, Box<Expr>) -> Expr) -> Result<Expr, ParseError> {
    let mut iter = v.iter();
    let first = iter.next().ok_or_else(|| err("Empty expression"))?;
    let mut acc = to_expr(first)?;
    for x in iter {
        acc = ctor(Box::new(acc), Box::new(to_expr(x)?));
    }
    Ok(acc)
}

fn render(raw: &Raw) -> String {
    let parent = raw.precedence();
    let child = |c: &Raw| {
        let d = render(c);
        if c.precedence() < parent {
            format!("({d})")
        } else {
            d
        }
    };
    match raw {
        Raw::Cmd(words) => join_args(words),
        Raw::Pipe(v) => v.iter().map(child).collect::<Vec<_>>().join(" | "),
        Raw::And(v) => v.iter().map(child).collect::<Vec<_>>().join(" && "),
        Raw::Or(v) => v.iter().map(child).collect::<Vec<_>>().join(" || "),
        Raw::Seq(v) => v.iter().map(child).collect::<Vec<_>>().join("; "),
    }
}

/// Re-quote words for display. Ported from AeroSpace (MIT), `Sources/Common/cmdArgs/joinArgs.swift`.
pub fn join_args<S: AsRef<str>>(words: &[S]) -> String {
    words
        .iter()
        .map(|w| {
            let w = w.as_ref();
            let ws = w.chars().any(char::is_whitespace);
            let sq = w.contains('\'');
            let dq = w.contains('"');
            match (sq, dq) {
                (false, true) => format!("'{w}'"),
                (true, false) => format!("\"{w}\""),
                (true, true) => format!("\"{}\"", w.replace('\'', "\\'").replace('"', "\\\"")),
                (false, false) if ws || w.is_empty() => format!("'{w}'"),
                (false, false) => w.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
