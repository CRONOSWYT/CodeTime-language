//! CodeTime (.cdt) frontend: token-stream rewriter.
//!
//! Translates CodeTime surface syntax into equivalent Rust tokens so the
//! regular rustc parser/typeck/backend can be reused unchanged.
//!
//! Covered here:
//!   dum -> while, elif -> else if, yapi -> struct, ubah -> match,
//!   for (init; cond; incr) -> { init; loop { if !(cond) break; body incr; } }
//!   x: [mut] T = e; -> let [mut] x: T' = e;   (int->i64, float->f64, char->u8)
//!   fn f(..): T { } -> fn f(..) -> T { }
//!   ++/-- postfix -> += 1 / -= 1
//!   === / !== -> == / !=
//!   (x: T) => e / x => e -> closures |x: T'| e
//!   Forma.Variant -> Forma::Variant   (capitalized path segments)
//!   ptr[T] -> *mut T
//!   len(x) -> (x).len() as i64
//!   presi(..) -> println!(..) desugars
//!   'x' char literal -> byte integer (u8); 'ab' already cooked to Str
//!   integer literals get i64 suffix (except inside index brackets)
//!   yapi Name(args) -> Name { field: arg, ... } using same-file defs
//!   escapes \e and \x fixed inside string literals
//!   `;` after `}` before else/elif is dropped (Rust else must be adjacent)
//!
//! NOT covered yet (needs deeper/type-directed work):
//!   ternary ?:, texto `+` concat, texto[i] byte indexing, builtins
//!   (alocar/sisc/asm/typeof/datos/cstr/pint/pptr/fijar/liberar/lee),
//!   prefix ++/--, ptr arithmetic p+n, `use` package resolution.

use std::collections::HashMap;

use rustc_ast::token::{self, IdentKind, Token, TokenKind};
use rustc_ast::tokenstream::{DelimSpan, DelimSpacing, Delimiter, Spacing, TokenStream, TokenTree};
use rustc_literal_escaper::unescape_char;
use rustc_span::symbol::{kw, Symbol};
use rustc_span::Span;

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

fn ident_of(tt: &TokenTree) -> Option<Symbol> {
    if let TokenTree::Token(
        Token { kind: token::Ident(name, IdentKind::Normal | IdentKind::ForcedKeyword), .. },
        _,
    ) = tt
    {
        Some(*name)
    } else {
        None
    }
}

fn is_ident(tt: &TokenTree, sym: Symbol) -> bool {
    ident_of(tt) == Some(sym)
}

fn is_punct(tt: &TokenTree, kind: TokenKind) -> bool {
    matches!(tt, TokenTree::Token(Token { kind: k, .. }, _) if *k == kind)
}

fn token_kind(tt: &TokenTree) -> Option<TokenKind> {
    if let TokenTree::Token(t, _) = tt { Some(t.kind) } else { None }
}

fn token_spacing(tt: &TokenTree) -> Option<Spacing> {
    if let TokenTree::Token(_, sp) = tt { Some(*sp) } else { None }
}

fn tt_span(tt: &TokenTree) -> Span {
    match tt {
        TokenTree::Token(t, _) => t.span,
        TokenTree::Delimited(sp, ..) => sp.entire(),
    }
}

fn tok(kind: TokenKind, span: Span) -> TokenTree {
    TokenTree::Token(Token::new(kind, span), Spacing::Alone)
}

fn ident_tok(sym: Symbol, span: Span) -> TokenTree {
    tok(token::Ident(sym, IdentKind::Normal), span)
}

fn literal_tok(kind: token::LitKind, symbol: &str, suffix: Option<&str>, span: Span) -> TokenTree {
    TokenTree::Token(
        Token::new(
            token::Literal(token::Lit {
                kind,
                symbol: Symbol::intern(symbol),
                suffix: suffix.map(Symbol::intern),
            }),
            span,
        ),
        Spacing::Alone,
    )
}

fn delimited(dspan: DelimSpan, delim: Delimiter, inner: Vec<TokenTree>) -> TokenTree {
    TokenTree::Delimited(
        dspan,
        DelimSpacing::new(Spacing::Alone, Spacing::Alone),
        delim,
        TokenStream::new(inner),
    )
}

fn inner_vec(ts: &TokenStream) -> Vec<TokenTree> {
    ts.iter().cloned().collect()
}

fn stream_of(tt: &TokenTree) -> Option<&TokenStream> {
    if let TokenTree::Delimited(_, _, _, ts) = tt { Some(ts) } else { None }
}

fn is_expr_end(tt: &TokenTree) -> bool {
    match tt {
        TokenTree::Delimited(..) => true,
        TokenTree::Token(t, _) => match t.kind {
            token::Ident(..) => !(t.is_used_keyword()),
            token::Literal(..) => true,
            _ => false,
        },
    }
}

/// split a flat token list at top-level occurrences of `seps`
fn split_top(tts: &[TokenTree], seps: &[TokenKind]) -> Vec<Vec<TokenTree>> {
    let mut parts = Vec::new();
    let mut cur = Vec::new();
    for tt in tts {
        if let Some(k) = token_kind(tt)
            && seps.contains(&k)
        {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(tt.clone());
        }
    }
    parts.push(cur);
    parts
}

fn fix_str_escapes(s: &str) -> String {
    // CodeTime: `\e` = ESC(27), `\x` is literal (not hex).
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.peek() {
                Some('e') => {
                    it.next();
                    out.push_str("\\u{1b}");
                }
                Some('x') => {
                    it.next();
                    out.push_str("\\\\x");
                }
                _ => {
                    out.push('\\');
                    if let Some(n) = it.next() {
                        out.push(n);
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// yapi collection: same-file struct defs for constructor rewriting
// ---------------------------------------------------------------------------

fn collect_yapis(stream: &TokenStream, map: &mut HashMap<Symbol, Vec<Symbol>>) {
    let tts: Vec<TokenTree> = stream.iter().cloned().collect();
    for (i, tt) in tts.iter().enumerate() {
        if let Some(name) = ident_of(tt)
            && (name == Symbol::intern("yapi") || name == kw::Struct)
            && let Some(fname) = tts.get(i + 1).and_then(ident_of)
            && let Some(body) = tts.get(i + 2).and_then(stream_of)
        {
            let mut fields = Vec::new();
            for chunk in split_top(&inner_vec(body), &[token::Semi, token::Comma]) {
                if let Some(TokenTree::Token(
                    Token { kind: token::Ident(f, ..), .. },
                    _,
                )) = chunk.first()
                {
                    fields.push(*f);
                }
            }
            map.insert(fname, fields);
        }
        if let Some(inner) = stream_of(tt) {
            collect_yapis(inner, map);
        }
    }
}

// ---------------------------------------------------------------------------
// entry point
// ---------------------------------------------------------------------------

pub fn rewrite(stream: TokenStream) -> TokenStream {
    let mut yapis = HashMap::new();
    collect_yapis(&stream, &mut yapis);
    let tts: Vec<TokenTree> = stream.iter().cloned().collect();
    TokenStream::new(rewrite_seq(&tts, &yapis, Mode::Stmt, false))
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// statement context: `let` insertion allowed
    Stmt,
    /// expression context
    Expr,
    /// inside yapi/enum/union body: no let, `;` -> `,`, variant transform
    TypeBody,
}

// ---------------------------------------------------------------------------
// main rewriter
// ---------------------------------------------------------------------------

fn rewrite_seq(
    tts: &[TokenTree],
    yapis: &HashMap<Symbol, Vec<Symbol>>,
    mode: Mode,
    suppress_suffix: bool,
) -> Vec<TokenTree> {
    let mut out: Vec<TokenTree> = Vec::with_capacity(tts.len() + 8);
    let mut i = 0usize;
    let mut at_stmt_start = mode == Mode::Stmt;
    let mut fn_state = 0u8; // 0 none, 1 saw `fn`, 2 saw name, 3 saw params
    let mut pending_type: Option<usize> = None; // Some(kind) after yapi/enum/union
    let mut pending_name = false; // saw the type name after the keyword

    while i < tts.len() {
        let tt = tts[i].clone();
        let span = tt_span(&tt);
        let next = tts.get(i + 1);
        let next2 = tts.get(i + 2);

        // ---- `fn f(..):` -> `fn f(..) ->` ----
        if fn_state == 3 && is_punct(&tt, token::Colon) {
            out.push(tok(token::RArrow, span));
            fn_state = 0;
            i += 1;
            continue;
        }

        // ---- delimiters ----
        if let TokenTree::Delimited(dspan, _, delim, inner) = &tt {
            // arrow params: `(x: T) => body` -> `|x: T'| body`
            if *delim == Delimiter::Parenthesis
                && next.is_some_and(|n| is_punct(n, token::FatArrow))
            {
                let inner_t = rewrite_seq(&inner_vec(inner), yapis, Mode::Expr, false);
                out.push(tok(token::Or, span));
                out.extend(inner_t);
                out.push(tok(token::Or, span));
                i += 2;
                at_stmt_start = false;
                if fn_state != 0 {
                    fn_state = 0;
                }
                continue;
            }

            if fn_state == 2 && *delim == Delimiter::Parenthesis {
                fn_state = 3;
            } else if fn_state != 0 {
                fn_state = 0;
            }

            // TypeBody propagates into all nested groups
            let child_mode = if mode == Mode::TypeBody {
                Mode::TypeBody
            } else {
                match delim {
                    Delimiter::Brace => {
                        if pending_type.is_some() {
                            pending_type = None;
                            pending_name = false;
                            Mode::TypeBody
                        } else {
                            Mode::Stmt
                        }
                    }
                    _ => Mode::Expr,
                }
            };
            let mut new_inner = rewrite_seq(&inner_vec(inner), yapis, child_mode, false);
            // index brackets `expr[..]`: cast the index to usize so i64
            // arithmetic inside works: `a[i + 1]` -> `a[(i + 1i64) as usize]`
            if *delim == Delimiter::Bracket
                && out.last().is_some_and(is_expr_end)
                && !new_inner.is_empty()
            {
                new_inner = vec![
                    delimited(
                        DelimSpan::from_single(span),
                        Delimiter::Parenthesis,
                        new_inner,
                    ),
                    ident_tok(kw::As, span),
                    ident_tok(Symbol::intern("usize"), span),
                ];
            }
            out.push(delimited(*dspan, *delim, new_inner));
            at_stmt_start = *delim == Delimiter::Brace;
            i += 1;
            continue;
        }

        // ---- non-ident tokens (punct, literals) ----
        let name = ident_of(&tt);
        if name.is_none() {
            // TypeBody: `;` -> `,`
            if mode == Mode::TypeBody && is_punct(&tt, token::Semi) {
                out.push(tok(token::Comma, span));
                i += 1;
                continue;
            }
            // Stmt: drop `;` between `}` and else/elif
            if mode == Mode::Stmt
                && is_punct(&tt, token::Semi)
                && next.is_some_and(|n| {
                    is_ident(n, kw::Else) || is_ident(n, Symbol::intern("elif"))
                })
                && out.last().is_some_and(|p| {
                    matches!(p, TokenTree::Delimited(_, _, Delimiter::Brace, _))
                })
            {
                i += 1;
                at_stmt_start = false;
                continue;
            }
            // `===` -> `==`, `!==` -> `!=`
            if let TokenTree::Token(t, _) = &tt {
                match t.kind {
                    token::EqEq
                        if next.is_some_and(|n| is_punct(n, token::Eq))
                            && token_spacing(&tt) == Some(Spacing::Joint) =>
                    {
                        out.push(tok(token::EqEq, span));
                        i += 2;
                        at_stmt_start = false;
                        continue;
                    }
                    token::Ne
                        if next.is_some_and(|n| is_punct(n, token::Eq))
                            && token_spacing(&tt) == Some(Spacing::Joint) =>
                    {
                        out.push(tok(token::Ne, span));
                        i += 2;
                        at_stmt_start = false;
                        continue;
                    }
                    // postfix `++`/`--` -> `+= 1` / `-= 1`
                    token::Plus | token::Minus
                        if token_spacing(&tt) == Some(Spacing::Joint)
                            && next.is_some_and(|n| is_punct(n, t.kind)) =>
                    {
                        if out.last().is_some_and(is_expr_end) {
                            let kind = if t.kind == token::Plus {
                                token::PlusEq
                            } else {
                                token::MinusEq
                            };
                            out.push(tok(kind, span));
                            out.push(literal_tok(
                                token::Integer,
                                "1",
                                if suppress_suffix { None } else { Some("i64") },
                                span,
                            ));
                            i += 2;
                        } else {
                            out.push(tt.clone());
                            i += 1;
                        }
                        at_stmt_start = false;
                        continue;
                    }
                    // `.` -> `::` before capitalized segment
                    token::Dot
                        if next.and_then(ident_of).is_some_and(|n| {
                            n.as_str().chars().next().is_some_and(char::is_uppercase)
                        }) =>
                    {
                        out.push(tok(token::PathSep, span));
                        i += 1;
                        at_stmt_start = false;
                        continue;
                    }
                    _ => {}
                }
            }
            // literal fixes
            if let TokenTree::Token(t, _) = &tt
                && let token::Literal(lit) = t.kind
            {
                let fixed = match lit.kind {
                    token::Integer if lit.suffix.is_none() && !suppress_suffix => {
                        literal_tok(token::Integer, lit.symbol.as_str(), Some("i64"), span)
                    }
                    token::Char => {
                        match unescape_char(lit.symbol.as_str()) {
                            Ok(c) if (c as u32) <= 0xFF => literal_tok(
                                token::Integer,
                                &(c as u8).to_string(),
                                if suppress_suffix { None } else { Some("u8") },
                                span,
                            ),
                            _ => tt.clone(),
                        }
                    }
                    token::Str => {
                        let fixed = fix_str_escapes(lit.symbol.as_str());
                        if fixed == lit.symbol.as_str() {
                            tt.clone()
                        } else {
                            literal_tok(token::Str, &fixed, lit.suffix.as_ref().map(|s| s.as_str()), span)
                        }
                    }
                    _ => tt.clone(),
                };
                out.push(fixed);
                i += 1;
                at_stmt_start = false;
                if fn_state != 0 {
                    fn_state = 0;
                }
                continue;
            }
            out.push(tt.clone());
            at_stmt_start = is_punct(&tt, token::Semi);
            if fn_state != 0 {
                fn_state = 0;
            }
            i += 1;
            continue;
        }

        // ---- ident tokens ----
        let name = name.unwrap();

        // fn-name / type-name tracking (before dispatch)
        let became_fn_name = fn_state == 1;
        if became_fn_name {
            fn_state = 2;
        }
        if pending_type.is_some() {
            if !pending_name {
                pending_name = true;
            } else {
                pending_type = None;
                pending_name = false;
            }
        }

        // ---- type-body keywords (need caller state) ----
        if name == Symbol::intern("yapi") || name == kw::Enum || name == kw::Union {
            pending_type = Some(if name == kw::Enum { 1 } else { 0 });
            pending_name = false;
            match name {
                n if n == Symbol::intern("yapi") => out.push(ident_tok(kw::Struct, span)),
                _ => out.push(tt.clone()),
            }
            i += 1;
            at_stmt_start = false;
            continue;
        }
        if name == kw::Fn {
            fn_state = 1;
        }

        // ---- enum variant fields: `Var(a: T, b: T)` -> `Var(T, T)` ----
        if mode == Mode::TypeBody
            && let Some(TokenTree::Delimited(dsp, _, Delimiter::Parenthesis, inner)) = next
            && let Some(stripped) = strip_variant_fields(inner)
        {
            let stripped = rewrite_seq(&stripped, yapis, Mode::Expr, false);
            out.push(tt.clone());
            out.push(delimited(*dsp, Delimiter::Parenthesis, stripped));
            i += 2;
            at_stmt_start = false;
            continue;
        }

        // ---- statement-start `let` insertion: `x: [mut] T ...` ----
        if mode == Mode::Stmt
            && at_stmt_start
            && next.is_some_and(|n| is_punct(n, token::Colon))
        {
            let is_mut = next2.is_some_and(|n| is_ident(n, kw::Mut));
            let renamed = type_rename(name, out.last());
            out.push(ident_tok(kw::Let, span));
            if is_mut {
                out.push(ident_tok(kw::Mut, span));
            }
            out.push(match renamed {
                Some(r) => ident_tok(Symbol::intern(r), span),
                None => tt.clone(),
            });
            out.push(tok(token::Colon, span));
            i += if is_mut { 3 } else { 2 };
            at_stmt_start = false;
            continue;
        }

        // ---- keyword / builtin dispatch ----
        let handled = dispatch_ident(
            &tt, name, next, next2, tts, i, &mut out, yapis, mode, fn_state == 0, span,
        );
        if let Some(used) = handled {
            i += used;
            at_stmt_start = false;
            continue;
        }

        // ---- arrow single-ident: `x => e` -> `|x| e` ----
        if next.is_some_and(|n| is_punct(n, token::FatArrow)) {
            out.push(tok(token::Or, span));
            // move ident inside the pipes: pop nothing — emit order is
            // `|` ident `|`; we haven't pushed the ident yet.
            out.push(tt.clone());
            out.push(tok(token::Or, span));
            i += 2;
            at_stmt_start = false;
            continue;
        }

        // ---- default: type rename or plain ident ----
        match type_rename(name, out.last()) {
            Some(r) => out.push(ident_tok(Symbol::intern(r), span)),
            None => out.push(tt.clone()),
        }
        // yapi constructor: Name(args) -> Name { field: value, ... }
        if let Some(fields) = yapis.get(&name)
            && let Some(TokenTree::Delimited(dsp, _, Delimiter::Parenthesis, inner)) = next
        {
            // NOTE: ident already pushed above; replace paren group with brace
            let inner_t = inner_vec(inner);
            let args = split_top(&inner_t, &[token::Comma]);
            let fields = fields.clone();
            let mut body: Vec<TokenTree> = Vec::new();
            for (idx, arg) in args.iter().enumerate() {
                if arg.is_empty() {
                    continue;
                }
                let (fname, vals) = if arg.len() >= 3
                    && ident_of(&arg[0]).is_some()
                    && is_punct(&arg[1], token::Eq)
                {
                    (ident_of(&arg[0]).unwrap(), arg[2..].to_vec())
                } else if let Some(f) = fields.get(idx) {
                    (*f, arg.clone())
                } else {
                    continue;
                };
                let vals = rewrite_seq(&vals, yapis, Mode::Expr, false);
                body.push(ident_tok(fname, span));
                body.push(tok(token::Colon, span));
                body.extend(vals);
                body.push(tok(token::Comma, span));
            }
            // pop the paren-group we are about to skip: we did NOT push it;
            // we pushed only the ident. Append the brace group now.
            out.push(delimited(DelimSpan::from_single(*dsp), Delimiter::Brace, body));
            i += 2;
            at_stmt_start = false;
            continue;
        }

        i += 1;
        at_stmt_start = false;
        if fn_state == 3 {
            fn_state = 0;
        }
    }
    out
}

fn type_rename(name: Symbol, prev: Option<&TokenTree>) -> Option<&'static str> {
    let after_dot = prev.is_some_and(|p| is_punct(p, token::Dot));
    if after_dot {
        return None;
    }
    if name == Symbol::intern("int") {
        Some("i64")
    } else if name == Symbol::intern("float") {
        Some("f64")
    } else if name == Symbol::intern("char") {
        Some("u8")
    } else if name == Symbol::intern("texto") {
        Some("String")
    } else {
        None
    }
}

/// returns Some(tokens_consumed) if the ident was fully handled
#[allow(clippy::too_many_arguments)]
fn dispatch_ident(
    tt: &TokenTree,
    name: Symbol,
    next: Option<&TokenTree>,
    _next2: Option<&TokenTree>,
    tts: &[TokenTree],
    i: usize,
    out: &mut Vec<TokenTree>,
    yapis: &HashMap<Symbol, Vec<Symbol>>,
    _mode: Mode,
    allow_builtin: bool,
    span: Span,
) -> Option<usize> {
    match name {
        n if n == Symbol::intern("dum") => {
            out.push(ident_tok(kw::While, span));
            Some(1)
        }
        n if n == Symbol::intern("elif") => {
            out.push(ident_tok(kw::Else, span));
            out.push(ident_tok(kw::If, span));
            Some(1)
        }
        n if n == Symbol::intern("ubah") => {
            if let Some((trees, used)) = try_ubah(tts, i, yapis) {
                out.extend(trees);
                Some(used)
            } else {
                out.push(ident_tok(kw::Match, span));
                Some(1)
            }
        }
        n if n == kw::For => {
            if let Some((trees, used)) = try_for(tts, i, yapis) {
                out.extend(trees);
                Some(used)
            } else {
                out.push(tt.clone());
                Some(1)
            }
        }
        n if n == kw::Fn => {
            out.push(tt.clone());
            Some(1)
        }
        n if allow_builtin && n == Symbol::intern("ptr") => {
            if let Some(TokenTree::Delimited(_, _, Delimiter::Bracket, inner)) = next {
                out.push(tok(token::Star, span));
                out.push(ident_tok(kw::Mut, span));
                out.extend(rewrite_seq(&inner_vec(inner), yapis, Mode::Expr, false));
                Some(2)
            } else {
                out.push(tt.clone());
                Some(1)
            }
        }
        n if allow_builtin && n == Symbol::intern("len") => {
            if let Some(TokenTree::Delimited(dsp, _, Delimiter::Parenthesis, inner)) = next {
                let inner_t = rewrite_seq(&inner_vec(inner), yapis, Mode::Expr, false);
                out.push(delimited(*dsp, Delimiter::Parenthesis, inner_t));
                out.push(tok(token::Dot, span));
                out.push(ident_tok(Symbol::intern("len"), span));
                out.push(delimited(
                    DelimSpan::from_single(span),
                    Delimiter::Parenthesis,
                    vec![],
                ));
                out.push(ident_tok(kw::As, span));
                out.push(ident_tok(Symbol::intern("i64"), span));
                Some(2)
            } else {
                out.push(tt.clone());
                Some(1)
            }
        }
        n if allow_builtin && n == Symbol::intern("presi") => {
            if let Some(TokenTree::Delimited(dsp, _, Delimiter::Parenthesis, inner)) = next {
                out.extend(presi_desugar(inner, *dsp, yapis));
                Some(2)
            } else {
                out.push(tt.clone());
                Some(1)
            }
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// presi -> println! desugar
// ---------------------------------------------------------------------------

fn presi_desugar(
    inner: &TokenStream,
    dspan: DelimSpan,
    yapis: &HashMap<Symbol, Vec<Symbol>>,
) -> Vec<TokenTree> {
    let println = Symbol::intern("println");
    let span = dspan.entire();
    let inner_t = inner_vec(inner);
    let mut out = vec![ident_tok(println, span), tok(token::Bang, span)];

    let is_fmt_first = matches!(
        inner_t.first().and_then(token_kind),
        Some(token::Literal(token::Lit { kind: token::Str | token::StrRaw(_), .. }))
    );

    if inner_t.is_empty() || is_fmt_first {
        // presi() -> println!(""); presi("fmt", args..) -> println!("fmt", args..)
        let new_inner = if inner_t.is_empty() {
            vec![literal_tok(token::Str, "", None, span)]
        } else {
            rewrite_seq(&inner_t, yapis, Mode::Expr, false)
        };
        out.push(delimited(dspan, Delimiter::Parenthesis, new_inner));
        return out;
    }

    // presi(a, b, c) -> println!("{} {} {}", a, b, c)
    let nargs = split_top(&inner_t, &[token::Comma])
        .iter()
        .filter(|p| !p.is_empty())
        .count();
    let fmt = vec!["{}"; nargs.max(1)].join(" ");
    let mut new_inner = vec![
        literal_tok(token::Str, &fmt, None, span),
        tok(token::Comma, span),
    ];
    new_inner.extend(rewrite_seq(&inner_t, yapis, Mode::Expr, false));
    out.push(delimited(dspan, Delimiter::Parenthesis, new_inner));
    out
}

// ---------------------------------------------------------------------------
// for (init; cond; incr) { body } -> { init; loop { if !(cond) {break;} body incr; } }
// ---------------------------------------------------------------------------

fn try_for(
    tts: &[TokenTree],
    i: usize,
    yapis: &HashMap<Symbol, Vec<Symbol>>,
) -> Option<(Vec<TokenTree>, usize)> {
    let for_span = tt_span(&tts[i]);
    let (paren_dspan, paren_inner) = match tts.get(i + 1)? {
        TokenTree::Delimited(dsp, _, Delimiter::Parenthesis, ts) => (*dsp, ts.clone()),
        _ => return None,
    };
    let (body_dspan, body_inner) = match tts.get(i + 2)? {
        TokenTree::Delimited(dsp, _, Delimiter::Brace, ts) => (*dsp, ts.clone()),
        _ => return None,
    };

    let parts = split_top(&inner_vec(&paren_inner), &[token::Semi]);
    let init = parts.first().cloned().unwrap_or_default();
    let cond = parts.get(1).cloned().unwrap_or_default();
    let incr: Vec<TokenTree> = parts.iter().skip(2).flatten().cloned().collect();

    let init_r = rewrite_seq(&init, yapis, Mode::Stmt, false);
    let cond_r = {
        let c = rewrite_seq(&cond, yapis, Mode::Expr, false);
        if c.is_empty() {
            vec![ident_tok(kw::True, for_span)]
        } else {
            c
        }
    };
    let incr_r = rewrite_seq(&incr, yapis, Mode::Expr, false);
    let body_r = rewrite_seq(&inner_vec(&body_inner), yapis, Mode::Stmt, false);

    // if !(cond) { break; }
    let if_guard = vec![
        ident_tok(kw::If, for_span),
        tok(token::Bang, for_span),
        delimited(paren_dspan, Delimiter::Parenthesis, cond_r),
        delimited(
            DelimSpan::from_single(for_span),
            Delimiter::Brace,
            vec![ident_tok(kw::Break, for_span), tok(token::Semi, for_span)],
        ),
    ];

    let mut loop_inner = if_guard;
    loop_inner.push(delimited(body_dspan, Delimiter::Brace, body_r));
    if !incr_r.is_empty() {
        loop_inner.extend(incr_r);
        loop_inner.push(tok(token::Semi, for_span));
    }

    let mut outer_inner = Vec::new();
    if !init_r.is_empty() {
        outer_inner.extend(init_r);
        outer_inner.push(tok(token::Semi, for_span));
    }
    outer_inner.push(ident_tok(kw::Loop, for_span));
    outer_inner.push(delimited(
        DelimSpan::from_single(for_span),
        Delimiter::Brace,
        loop_inner,
    ));

    let result = vec![delimited(
        DelimSpan::from_single(for_span),
        Delimiter::Brace,
        outer_inner,
    )];
    Some((result, 3))
}

// ---------------------------------------------------------------------------
// ubah (x) { case pat: body ... defaut: body } -> match
// ---------------------------------------------------------------------------

fn try_ubah(
    tts: &[TokenTree],
    i: usize,
    yapis: &HashMap<Symbol, Vec<Symbol>>,
) -> Option<(Vec<TokenTree>, usize)> {
    let ubah_span = tt_span(&tts[i]);
    let (scrut_dspan, scrut_inner) = match tts.get(i + 1)? {
        TokenTree::Delimited(dsp, _, Delimiter::Parenthesis, ts) => (*dsp, ts.clone()),
        _ => return None,
    };
    let (body_dspan, body_inner) = match tts.get(i + 2)? {
        TokenTree::Delimited(dsp, _, Delimiter::Brace, ts) => (*dsp, ts.clone()),
        _ => return None,
    };

    let body_tts = inner_vec(&body_inner);
    let case_kw = Symbol::intern("case");
    let defaut_kw = Symbol::intern("defaut");

    let mut arms: Vec<TokenTree> = Vec::new();
    let mut pats: Vec<Vec<TokenTree>> = Vec::new(); // stacked case patterns
    let mut found_any = false;

    let mut j = 0usize;
    while j < body_tts.len() {
        let t = &body_tts[j];
        let is_case = is_ident(t, case_kw);
        let is_def = is_ident(t, defaut_kw);
        if !is_case && !is_def {
            // stray tokens before first case: keep them out (malformed)
            j += 1;
            continue;
        }
        found_any = true;
        j += 1;
        // collect pattern until top-level `:`
        let mut pat: Vec<TokenTree> = Vec::new();
        while j < body_tts.len() && !is_punct(&body_tts[j], token::Colon) {
            pat.push(body_tts[j].clone());
            j += 1;
        }
        if j < body_tts.len() {
            j += 1; // skip ':'
        }
        let pat = if is_def {
            vec![ident_tok(kw::Underscore, ubah_span)]
        } else {
            rewrite_seq(&pat, yapis, Mode::Expr, false)
        };
        // collect body until next case/defaut or end
        let mut case_body: Vec<TokenTree> = Vec::new();
        while j < body_tts.len()
            && !is_ident(&body_tts[j], case_kw)
            && !is_ident(&body_tts[j], defaut_kw)
        {
            case_body.push(body_tts[j].clone());
            j += 1;
        }
        if case_body.is_empty() {
            // stacked case: `case 2: case 3: body`
            pats.push(pat);
        } else {
            pats.push(pat);
            emit_arm(&pats, &case_body, &mut arms, yapis, ubah_span);
            pats.clear();
        }
    }

    // trailing stacked/empty cases -> empty arms
    if !pats.is_empty() {
        emit_arm(&pats, &[], &mut arms, yapis, ubah_span);
        pats.clear();
    }

    if !found_any {
        return None;
    }

    let scrut_r = rewrite_seq(&inner_vec(&scrut_inner), yapis, Mode::Expr, false);
    let out = vec![
        ident_tok(kw::Match, ubah_span),
        delimited(scrut_dspan, Delimiter::Parenthesis, scrut_r),
        delimited(body_dspan, Delimiter::Brace, arms),
    ];
    Some((out, 3))
}

/// enum variant `Var(a: T, b: T)` -> `Var(T, T)`; returns None if the
/// inner tokens are not all `name: type` comma-separated fields.
fn strip_variant_fields(inner: &TokenStream) -> Option<Vec<TokenTree>> {
    let tts = inner_vec(inner);
    if tts.is_empty() {
        return Some(vec![]);
    }
    let parts = split_top(&tts, &[token::Comma]);
    let mut out = Vec::new();
    for (idx, part) in parts.iter().enumerate() {
        // each part must be `Ident : <type...>`
        if part.len() < 2
            || ident_of(&part[0]).is_none()
            || !is_punct(&part[1], token::Colon)
        {
            return None;
        }
        if idx > 0 {
            out.push(tok(token::Comma, tt_span(&part[0])));
        }
        out.extend(part[2..].iter().cloned());
    }
    Some(out)
}

fn emit_arm(
    pats: &[Vec<TokenTree>],
    body: &[TokenTree],
    out: &mut Vec<TokenTree>,
    yapis: &HashMap<Symbol, Vec<Symbol>>,
    span: Span,
) {
    for (idx, pat) in pats.iter().enumerate() {
        if idx > 0 {
            out.push(tok(token::Or, span));
        }
        out.extend(pat.iter().cloned());
    }
    out.push(tok(token::FatArrow, span));
    let body_r = rewrite_seq(body, yapis, Mode::Stmt, false);
    out.push(delimited(
        DelimSpan::from_single(span),
        Delimiter::Brace,
        body_r,
    ));
    out.push(tok(token::Comma, span));
}
