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
//!   texto -> codetime::Texto (type + string/backtick literals)
//!   ternary `c ? a : b` -> `(if (c) { a } else { b })`
//!   prefix ++x/--x -> `({ x += 1; x })`
//!   runtime builtins -> codetime:: calls:
//!     alocar/liberar/lee/sisc(n,a1..a6)/datos/cstr/pint/pptr
//!   asm("...") -> unsafe { core::arch::asm!("...") } (verbatim template)
//!
//! NOT covered yet (needs deeper/type-directed work):
//!   `texto` return-type inference, `p + n` ptr arithmetic, `fijar` RAII
//!   disarm (alocar currently yields a raw ptr, not an owned guard),
//!   `typeof(x)`, `presi("{a + b}")` expression interpolation,
//!   `use` package resolution, `texto` globals (static init must be const).
//!
//! Top-level `x: [mut] T = e;` becomes `#[allow(non_upper_case_globals)]
//! static [mut] x: T = e;` — requires const-evaluable initializers.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use rustc_ast::token::{self, Delimiter, IdentKind, Token, TokenKind};
use rustc_ast::tokenstream::{DelimSpan, DelimSpacing, Spacing, TokenStream, TokenTree};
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

// Package names imported via `use pkg;` in this file. `pkg.fn(...)` call
// syntax must become `pkg::fn(...)` — Rust parses `a.b()` as a method
// call on a value, not a module path. Collected in a pre-pass and shared
// with every `rewrite_seq` recursion via thread-local (avoids threading
// a parameter through ~20 call sites).
thread_local! {
    static CDT_PKGS: RefCell<HashSet<Symbol>> = RefCell::new(HashSet::new());
}

fn is_toolchain_path(name: Symbol) -> bool {
    matches!(
        &*name.as_str(),
        "self" | "crate" | "super" | "std" | "core" | "alloc" | "codetime"
    )
}

fn collect_uses(stream: &TokenStream, set: &mut HashSet<Symbol>) {
    let tts: Vec<TokenTree> = stream.iter().cloned().collect();
    for (i, tt) in tts.iter().enumerate() {
        if ident_of(tt) != Some(kw::Use) {
            if let Some(inner) = stream_of(tt) {
                collect_uses(inner, set);
            }
            continue;
        }
        // Bound names = last path segment, or members of a trailing
        // `::{a, b}` group — same rule as Rust `use`.
        let mut cur: Option<Symbol> = None;
        let mut group_members: Vec<Symbol> = Vec::new();
        let mut j = i + 1;
        while j < tts.len() && !is_punct(&tts[j], token::Semi) {
            let t = &tts[j];
            if is_punct(t, token::PathSep) {
                cur = None;
            } else if let TokenTree::Delimited(_, _, Delimiter::Brace, inner) = t {
                for m in inner.iter() {
                    if let Some(s) = ident_of(m) {
                        group_members.push(s);
                    }
                }
            } else if let Some(s) = ident_of(t) {
                cur = Some(s);
            }
            j += 1;
        }
        if group_members.is_empty() {
            if let Some(c) = cur {
                group_members.push(c);
            }
        }
        for name in group_members {
            if !is_toolchain_path(name) {
                set.insert(name);
            }
        }
    }
}

fn pkg_member_access(name: Symbol, next: Option<&TokenTree>, next2: Option<&TokenTree>) -> bool {
    CDT_PKGS.with(|pkgs| {
        pkgs.borrow().contains(&name)
            && next.is_some_and(|n| is_punct(n, token::Dot))
            && next2.and_then(ident_of).is_some()
    })
}

// ---------------------------------------------------------------------------
// entry point
// ---------------------------------------------------------------------------

pub fn rewrite(stream: TokenStream) -> TokenStream {
    let mut yapis = HashMap::new();
    collect_yapis(&stream, &mut yapis);
    let mut pkgs = HashSet::new();
    collect_uses(&stream, &mut pkgs);
    let tts: Vec<TokenTree> = stream.iter().cloned().collect();
    CDT_PKGS.with(|cell| *cell.borrow_mut() = pkgs);
    TokenStream::new(rewrite_seq(&tts, &yapis, Mode::Top, false))
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// statement context: `let` insertion allowed
    Stmt,
    /// expression context
    Expr,
    /// inside yapi/enum/union body: no let, `;` -> `,`, variant transform
    TypeBody,
    /// match-arm pattern: literals stay raw (no `Texto::from` wrapping)
    Pat,
    /// crate top level: like Stmt, but `x: T = e;` becomes `static`/`static mut`
    Top,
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
    let mut at_stmt_start = matches!(mode, Mode::Stmt | Mode::Top);
    let mut fn_state = 0u8; // 0 none, 1 saw `fn`, 2 saw name, 3 saw params
    let mut pending_type: Option<usize> = None; // Some(kind) after yapi/enum/union
    let mut pending_name = false; // saw the type name after the keyword
    let mut pending_item_block = false; // saw `impl`/`trait`/`mod` at top level
    let mut drop_next_semi = false; // `;` after an item-closing `}` is dropped

    while i < tts.len() {
        // CodeTime closes items with `};` (`fn f() {...};`, `yapi P {...};`)
        // but Rust rejects `;` after those items — drop it. Any other token
        // clears the pending drop so real `;`s (e.g. after `static`) survive.
        if mode == Mode::Top && drop_next_semi {
            drop_next_semi = false;
            if is_punct(&tts[i], token::Semi) {
                i += 1;
                at_stmt_start = true;
                continue;
            }
        }

        let tt = tts[i].clone();
        let span = tt_span(&tt);
        let next = tts.get(i + 1);
        let next2 = tts.get(i + 2);

        // ---- `fn f(..):` -> `fn f(..) ->` ----
        if fn_state == 3 && is_punct(&tt, token::Colon) {
            out.push(tok(token::RArrow, span));
            fn_state = 0;
            // the fn body brace still follows the return type — mark it
            // so its trailing `;` is dropped at top level
            if mode == Mode::Top {
                pending_item_block = true;
            }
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

            let brace_is_fn_body = fn_state == 3 && *delim == Delimiter::Brace;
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
            // item bodies at top level: fn bodies, yapi/enum/union bodies,
            // impl/trait/mod blocks — their trailing `;` gets dropped
            drop_next_semi = mode == Mode::Top
                && *delim == Delimiter::Brace
                && (brace_is_fn_body
                    || pending_item_block
                    || child_mode == Mode::TypeBody);
            pending_item_block = false;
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
                    // prefix `++x`/`--x` -> `{ x += 1; x }` / `{ x -= 1; x }`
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
                        } else if let Some(target) =
                            tts.get(i + 2).filter(|t| ident_of(t).is_some())
                        {
                            let kind = if t.kind == token::Plus {
                                token::PlusEq
                            } else {
                                token::MinusEq
                            };
                            let target = target.clone();
                            // `( { x op= 1; x } )` — parens so the block
                            // can be an operand of surrounding operators.
                            out.push(delimited(
                                DelimSpan::from_single(span),
                                Delimiter::Parenthesis,
                                vec![delimited(
                                    DelimSpan::from_single(span),
                                    Delimiter::Brace,
                                    vec![
                                        target.clone(),
                                        tok(kind, span),
                                        literal_tok(
                                            token::Integer,
                                            "1",
                                            if suppress_suffix { None } else { Some("i64") },
                                            span,
                                        ),
                                        tok(token::Semi, span),
                                        target,
                                    ],
                                )],
                            ));
                            i += 3;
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
                    // `cond ? a : b` -> `(if (cond) { a } else { b })`
                    token::Question if mode != Mode::TypeBody => {
                        match try_ternary(&mut out, tts, i, yapis) {
                            Some(used) => i += used,
                            None => {
                                out.push(tt.clone());
                                i += 1;
                            }
                        }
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
                    token::Str if mode != Mode::Pat => {
                        let fixed = fix_str_escapes(lit.symbol.as_str());
                        // `texto` literals become `codetime::Texto::from("..")`
                        let lit_tt = if fixed == lit.symbol.as_str() {
                            tt.clone()
                        } else {
                            literal_tok(token::Str, &fixed, lit.suffix.as_ref().map(|s| s.as_str()), span)
                        };
                        out.push(ident_tok(Symbol::intern("codetime"), span));
                        out.push(tok(token::PathSep, span));
                        out.push(ident_tok(Symbol::intern("Texto"), span));
                        out.push(tok(token::PathSep, span));
                        out.push(ident_tok(Symbol::intern("from"), span));
                        out.push(delimited(
                            DelimSpan::from_single(span),
                            Delimiter::Parenthesis,
                            vec![lit_tt],
                        ));
                        i += 1;
                        at_stmt_start = false;
                        if fn_state != 0 {
                            fn_state = 0;
                        }
                        continue;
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
        // `impl`/`trait`/`mod` blocks at top level are items — their
        // closing brace also drops a following `;`
        if mode == Mode::Top
            && (name == kw::Impl || name == kw::Trait || name == kw::Mod)
        {
            pending_item_block = true;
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

        // ---- statement-start `let`/`static` insertion: `x: [mut] T ...` ----
        if matches!(mode, Mode::Stmt | Mode::Top)
            && at_stmt_start
            && next.is_some_and(|n| is_punct(n, token::Colon))
        {
            let is_mut = next2.is_some_and(|n| is_ident(n, kw::Mut));
            // top-level bindings are items: `static`/`static mut`
            // (const-evaluable initializers only — non-const inits error)
            if mode == Mode::Top {
                // CodeTime globals keep their lowercase names
                out.push(tok(token::Pound, span));
                out.push(delimited(
                    DelimSpan::from_single(span),
                    Delimiter::Bracket,
                    vec![
                        ident_tok(Symbol::intern("allow"), span),
                        delimited(
                            DelimSpan::from_single(span),
                            Delimiter::Parenthesis,
                            vec![ident_tok(
                                Symbol::intern("non_upper_case_globals"),
                                span,
                            )],
                        ),
                    ],
                ));
            }
            let decl = if mode == Mode::Top { kw::Static } else { kw::Let };
            out.push(ident_tok(decl, span));
            if is_mut {
                out.push(ident_tok(kw::Mut, span));
            }
            let prev_tt = out.last().cloned();
            push_type_name(&mut out, name, span, prev_tt);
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

        // ---- package member access: `pkg.fn` -> `pkg::fn` ----
        // Only for names imported via `use pkg;` (see collect_uses).
        if pkg_member_access(name, next, next2) {
            out.push(ident_tok(name, span));
            out.push(tok(token::PathSep, span));
            i += 2; // skip the `.` — the member ident is handled next round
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
        let prev_tt = out.last().cloned();
        push_type_name(&mut out, name, span, prev_tt);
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
            out.push(delimited(*dsp, Delimiter::Brace, body));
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

/// Push a type-name ident, desugaring CodeTime types to their runtime
/// paths. `texto` becomes `codetime::Texto` (multi-token path).
fn push_type_name(out: &mut Vec<TokenTree>, name: Symbol, span: Span, prev: Option<TokenTree>) {
    let prev_ref = prev.as_ref();
    let after_dot = prev_ref.is_some_and(|p| is_punct(p, token::Dot));
    if !after_dot && name == Symbol::intern("texto") {
        out.push(ident_tok(Symbol::intern("codetime"), span));
        out.push(tok(token::PathSep, span));
        out.push(ident_tok(Symbol::intern("Texto"), span));
        return;
    }
    match type_rename(name, prev_ref) {
        Some(r) => out.push(ident_tok(Symbol::intern(r), span)),
        None => out.push(ident_tok(name, span)),
    }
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
        // ---- asm("...") -> unsafe { core::arch::asm!("...") } ----
        // The template must stay a raw string literal (asm! requires a
        // literal), so the first arg is peeled like `presi`'s format.
        n if allow_builtin && n == Symbol::intern("asm") => {
            if let Some(TokenTree::Delimited(dsp, _, Delimiter::Parenthesis, inner)) = next {
                let span = dsp.entire();
                let inner_t = inner_vec(inner);
                let mut call_inner: Vec<TokenTree> = Vec::new();
                if let Some(TokenTree::Token(t, _)) = inner_t.first()
                    && let token::Literal(lit) = t.kind
                    && matches!(lit.kind, token::Str | token::StrRaw(_))
                {
                    // asm! treats `{}` as operand slots; double the braces
                    // so the template is emitted truly verbatim.
                    let fixed = fix_str_escapes(lit.symbol.as_str())
                        .replace('{', "{{")
                        .replace('}', "}}");
                    call_inner.push(literal_tok(
                        token::Str,
                        &fixed,
                        lit.suffix.as_ref().map(|s| s.as_str()),
                        span,
                    ));
                    let rest = &inner_t[1..];
                    if !rest.is_empty() {
                        call_inner.push(tok(token::Comma, span));
                        call_inner.extend(rewrite_seq(rest, yapis, Mode::Expr, false));
                    }
                } else {
                    call_inner.extend(rewrite_seq(&inner_t, yapis, Mode::Expr, false));
                }
                // core::arch::asm!( ... )
                let mut call = vec![
                    ident_tok(Symbol::intern("core"), span),
                    tok(token::PathSep, span),
                    ident_tok(Symbol::intern("arch"), span),
                    tok(token::PathSep, span),
                    ident_tok(Symbol::intern("asm"), span),
                    tok(token::Bang, span),
                    delimited(*dsp, Delimiter::Parenthesis, call_inner),
                ];
                call.shrink_to_fit();
                out.extend(unsafe_wrap(span, call));
                Some(2)
            } else {
                out.push(tt.clone());
                Some(1)
            }
        }
        // ---- runtime builtins -> codetime:: paths ----
        n if allow_builtin && is_runtime_builtin(n) => {
            if let Some(TokenTree::Delimited(dsp, _, Delimiter::Parenthesis, inner)) = next {
                out.extend(builtin_desugar(name, inner, *dsp, yapis));
                Some(2)
            } else {
                out.push(tt.clone());
                Some(1)
            }
        }
        // ---- `use pkg::...` -> `use codetime::pkg::...` ----
        // CodeTime packages live as modules of the `codetime` runtime
        // crate. Toolchain paths (std/core/alloc/self/crate/super and
        // `codetime` itself) pass through untouched.
        n if n == kw::Use => {
            out.push(tt.clone());
            if let Some(first) = next.and_then(ident_of) {
                let toolchain = matches!(
                    &*first.as_str(),
                    "self" | "crate" | "super" | "std" | "core" | "alloc" | "codetime"
                );
                if !toolchain {
                    out.push(ident_tok(Symbol::intern("codetime"), span));
                    out.push(tok(token::PathSep, span));
                }
            }
            Some(1)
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

    if is_fmt_first {
        // The format string must stay a plain `&str` literal — `println!`
        // requires a literal, so it is emitted raw (escape-fixed) and only
        // the remaining args go through the rewriter.
        let mut new_inner = Vec::new();
        if let Some(first) = inner_t.first() {
            if let TokenTree::Token(t, _) = first
                && let token::Literal(lit) = t.kind
            {
                let fixed = fix_str_escapes(lit.symbol.as_str());
                new_inner.push(literal_tok(
                    token::Str,
                    &fixed,
                    lit.suffix.as_ref().map(|s| s.as_str()),
                    span,
                ));
            }
        }
        let rest = &inner_t[1..];
        if !rest.is_empty() {
            new_inner.push(tok(token::Comma, span));
            new_inner.extend(rewrite_seq(rest, yapis, Mode::Expr, false));
        }
        out.push(delimited(dspan, Delimiter::Parenthesis, new_inner));
        return out;
    }

    if inner_t.is_empty() {
        // presi() -> println!("")
        out.push(delimited(
            dspan,
            Delimiter::Parenthesis,
            vec![literal_tok(token::Str, "", None, span)],
        ));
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
            rewrite_seq(&pat, yapis, Mode::Pat, false)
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

// ---------------------------------------------------------------------------
// runtime builtins -> `codetime::` calls
// ---------------------------------------------------------------------------

fn is_runtime_builtin(name: Symbol) -> bool {
    name == Symbol::intern("alocar")
        || name == Symbol::intern("liberar")
        || name == Symbol::intern("sisc")
        || name == Symbol::intern("datos")
        || name == Symbol::intern("cstr")
        || name == Symbol::intern("pint")
        || name == Symbol::intern("pptr")
        || name == Symbol::intern("lee")
}

/// `codetime::<fname>(args)` as a token sequence.
fn cd_call(span: Span, fname: &str, args: Vec<TokenTree>) -> Vec<TokenTree> {
    let mut out = vec![
        ident_tok(Symbol::intern("codetime"), span),
        tok(token::PathSep, span),
        ident_tok(Symbol::intern(fname), span),
        delimited(DelimSpan::from_single(span), Delimiter::Parenthesis, args),
    ];
    out.shrink_to_fit();
    out
}

/// Wrap tokens as `( unsafe { ... } )` — parenthesized so the block can sit
/// anywhere an expression can (bare blocks can't be a binop's left operand).
fn unsafe_wrap(span: Span, inner: Vec<TokenTree>) -> Vec<TokenTree> {
    vec![delimited(
        DelimSpan::from_single(span),
        Delimiter::Parenthesis,
        vec![
            ident_tok(kw::Unsafe, span),
            delimited(DelimSpan::from_single(span), Delimiter::Brace, inner),
        ],
    )]
}

/// `(expr) as Ty` for the small set of cast targets we emit — the expr is
/// always parenthesized so multi-token expressions can't bind wrongly.
fn as_cast(span: Span, expr: Vec<TokenTree>, ty: &[&str]) -> Vec<TokenTree> {
    let mut out = vec![delimited(
        DelimSpan::from_single(span),
        Delimiter::Parenthesis,
        expr,
    )];
    out.push(ident_tok(kw::As, span));
    for seg in ty {
        match *seg {
            "*mut" => {
                out.push(tok(token::Star, span));
                out.push(ident_tok(kw::Mut, span));
            }
            "*const" => {
                out.push(tok(token::Star, span));
                out.push(ident_tok(kw::Const, span));
            }
            _ => out.push(ident_tok(Symbol::intern(seg), span)),
        }
    }
    out
}

fn builtin_desugar(
    name: Symbol,
    inner: &TokenStream,
    dspan: DelimSpan,
    yapis: &HashMap<Symbol, Vec<Symbol>>,
) -> Vec<TokenTree> {
    let span = dspan.entire();
    let inner_t = inner_vec(inner);
    let args: Vec<Vec<TokenTree>> = split_top(&inner_t, &[token::Comma])
        .iter()
        .filter(|p| !p.is_empty())
        .map(|p| rewrite_seq(p, yapis, Mode::Expr, false))
        .collect();

    if name == Symbol::intern("sisc") {
        // sisc(nr, a1..a6) -> unsafe { codetime::siscK(nr, a1..aK) }
        // rebuild the arg list WITH commas — split_top drops separators
        let arity = args.len().saturating_sub(1).min(6);
        let fname = format!("sisc{}", arity);
        let mut flat: Vec<TokenTree> = Vec::new();
        for (idx, a) in args.into_iter().enumerate() {
            if idx > 0 {
                flat.push(tok(token::Comma, span));
            }
            flat.extend(a);
        }
        let call = cd_call(span, &fname, flat);
        return unsafe_wrap(span, call);
    }

    let mut arg_iter = args.into_iter();
    let first = arg_iter.next().unwrap_or_default();

    if name == Symbol::intern("alocar") {
        // alocar(n) -> unsafe { codetime::alocar(n as usize) } : *mut u8
        let call = cd_call(span, "alocar", as_cast(span, first, &["usize"]));
        return unsafe_wrap(span, call);
    }
    if name == Symbol::intern("liberar") {
        // liberar(p) -> unsafe { codetime::liberar(p as *mut u8) }
        let call = cd_call(span, "liberar", as_cast(span, first, &["*mut", "u8"]));
        return unsafe_wrap(span, call);
    }
    if name == Symbol::intern("datos") {
        // datos(t) -> codetime::datos(&(t)) : *const u8
        let inner_args = vec![
            tok(token::And, span),
            delimited(DelimSpan::from_single(span), Delimiter::Parenthesis, first),
        ];
        return cd_call(span, "datos", inner_args);
    }
    if name == Symbol::intern("cstr") {
        // cstr(t) -> unsafe { codetime::cstr(&(t)) } : *mut u8
        let inner_args = vec![
            tok(token::And, span),
            delimited(DelimSpan::from_single(span), Delimiter::Parenthesis, first),
        ];
        let call = cd_call(span, "cstr", inner_args);
        return unsafe_wrap(span, call);
    }
    if name == Symbol::intern("pint") {
        // pint(p) -> (codetime::pint(p as *const u8)) as i64
        let call = cd_call(span, "pint", as_cast(span, first, &["*const", "u8"]));
        let mut wrapped = vec![delimited(
            DelimSpan::from_single(span),
            Delimiter::Parenthesis,
            as_cast(span, call, &["i64"]),
        )];
        wrapped.shrink_to_fit();
        return wrapped;
    }
    if name == Symbol::intern("pptr") {
        // pptr(n) -> codetime::pptr(n as usize) : *mut u8
        return cd_call(span, "pptr", as_cast(span, first, &["usize"]));
    }
    if name == Symbol::intern("lee") {
        // lee(buf) -> unsafe { codetime::lee(buf as *mut u8) } : i64
        let call = cd_call(span, "lee", as_cast(span, first, &["*mut", "u8"]));
        return unsafe_wrap(span, call);
    }

    Vec::new()
}

// ---------------------------------------------------------------------------
// ternary `cond ? a : b` -> `(if (cond) { a } else { b })`
// ---------------------------------------------------------------------------

/// A token that cannot appear inside an expression — scanning backwards
/// from `?`, the first of these marks where the condition starts.
fn is_expr_boundary(tt: &TokenTree) -> bool {
    if let TokenTree::Token(t, _) = tt {
        match t.kind {
            token::Semi
            | token::Comma
            | token::Eq
            | token::FatArrow
            | token::Colon
            | token::Question
            | token::PlusEq
            | token::MinusEq
            | token::StarEq
            | token::SlashEq
            | token::PercentEq
            | token::CaretEq
            | token::AndEq
            | token::OrEq
            | token::ShlEq
            | token::ShrEq => return true,
            _ => {}
        }
    }
    if let Some(name) = ident_of(tt) {
        const BOUNDARY: &[&str] = &[
            "let", "return", "if", "else", "while", "for", "loop", "match", "break",
            "continue", "in", "const", "static", "fn", "struct", "enum", "union", "impl",
            "trait", "type", "where", "move", "async", "unsafe", "do", "yield", "become",
            "priv", "abstract", "final", "override", "macro", "typeof", "unsized",
        ];
        let s: &str = &*name.as_str();
        return BOUNDARY.iter().any(|b| *b == s);
    }
    false
}

/// Try to rewrite `cond ? then : else` starting at `tts[q]` == `?`.
/// The condition has already been emitted into `out` (rewritten); it is
/// drained from its expression start. Returns tokens consumed.
fn try_ternary(
    out: &mut Vec<TokenTree>,
    tts: &[TokenTree],
    q: usize,
    yapis: &HashMap<Symbol, Vec<Symbol>>,
) -> Option<usize> {
    // 1. condition start: scan `out` backwards to the nearest boundary.
    let mut start = out.len();
    while start > 0 && !is_expr_boundary(&out[start - 1]) {
        start -= 1;
    }
    if start == out.len() {
        return None; // `?` with empty condition — not a ternary
    }

    // 2. matching `:` for our `?` — stack over nested `?`/`:` pairs.
    //    Abort at statement boundaries so a stray `?` (e.g. Rust's try
    //    operator `f()?`) can't pair with a `:` from a later statement.
    let mut depth = 1i32;
    let mut colon = None;
    for (k, t) in tts[q + 1..].iter().enumerate() {
        if is_punct(t, token::Semi)
            || is_punct(t, token::Comma)
            || is_punct(t, token::FatArrow)
        {
            return None;
        }
        if is_punct(t, token::Question) {
            depth += 1;
        } else if is_punct(t, token::Colon) {
            depth -= 1;
            if depth == 0 {
                colon = Some(q + 1 + k);
                break;
            }
        }
    }
    let colon = colon?;

    // 3. end of the else branch: first top-level `;`/`,`/`=>`, an
    //    unmatched `:`, or the end of this token group.
    let mut qdepth = 0i32;
    let mut end = tts.len();
    for (k, t) in tts[colon + 1..].iter().enumerate() {
        if is_punct(t, token::Question) {
            qdepth += 1;
        } else if is_punct(t, token::Colon) {
            if qdepth == 0 {
                end = colon + 1 + k;
                break;
            }
            qdepth -= 1;
        } else if is_punct(t, token::Semi)
            || is_punct(t, token::Comma)
            || is_punct(t, token::FatArrow)
        {
            end = colon + 1 + k;
            break;
        }
    }

    // 4. emit `(if (cond) { then } else { else })`
    let span = tt_span(&tts[q]);
    let cond: Vec<TokenTree> = out.drain(start..).collect();
    let then_t = rewrite_seq(&tts[q + 1..colon], yapis, Mode::Expr, false);
    let else_t = rewrite_seq(&tts[colon + 1..end], yapis, Mode::Expr, false);

    let paren = |inner: Vec<TokenTree>| {
        delimited(DelimSpan::from_single(span), Delimiter::Parenthesis, inner)
    };
    let brace = |inner: Vec<TokenTree>| {
        delimited(DelimSpan::from_single(span), Delimiter::Brace, inner)
    };
    out.push(paren(vec![
        ident_tok(kw::If, span),
        paren(cond),
        brace(then_t),
        ident_tok(kw::Else, span),
        brace(else_t),
    ]));
    Some(end - q)
}

// ---------------------------------------------------------------------------
// tests — end-to-end .cdt -> Rust token rewrite -> parse
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rustc_ast::ast::Crate;
    use rustc_ast_pretty::pprust::item_to_string;
    use rustc_session::parse::ParseSess;
    use rustc_span::create_default_session_globals_then;

    use crate::lexer::StripTokens;
    use crate::{new_parser_from_source_str, unwrap_or_emit_fatal};

    /// Parse `.cdt` source end-to-end (lex -> cdt rewrite -> rustc parse)
    /// and return each top-level item pretty-printed.
    fn parse_cdt(src: &str) -> Vec<String> {
        create_default_session_globals_then(|| {
            let psess = ParseSess::new();
            let sm = psess.source_map();
            let name = rustc_span::FileName::Real(
                sm.path_mapping()
                    .to_real_filename(sm.working_dir(), PathBuf::from("test.cdt")),
            );
            let mut p = unwrap_or_emit_fatal(new_parser_from_source_str(
                &psess,
                name,
                src.to_string(),
                StripTokens::Nothing,
            ));
            let krate: Crate = p.parse_crate_mod().unwrap();
            p.dcx().abort_if_errors();
            krate.items.iter().map(|i| item_to_string(i)).collect()
        })
    }

    #[test]
    fn cdt_fn_signature_and_ints() {
        let items = parse_cdt("fn suma(a: int, b: int): int {\n    return a + b;\n};");
        assert_eq!(items.len(), 1);
        assert!(items[0].contains("fn suma"), "{}", items[0]);
        assert!(items[0].contains("-> i64"), "{}", items[0]);
    }

    #[test]
    fn cdt_top_level_binding_is_static() {
        let items = parse_cdt("x: int = 5;");
        assert_eq!(items.len(), 1);
        assert!(items[0].contains("static"), "{}", items[0]);
        assert!(items[0].contains("i64"), "{}", items[0]);
    }

    #[test]
    fn cdt_let_mut_and_postfix_inc() {
        let items = parse_cdt("fn f(): int {\n    i: mut int = 0;\n    i++;\n    return i;\n};");
        let s = items.concat();
        assert!(s.contains("let mut i"), "{s}");
        assert!(s.contains("i += 1"), "{s}");
    }

    #[test]
    fn cdt_texto_concat_and_index() {
        // must parse: "a" + t -> Texto::from + Texto, t[i] -> usize index
        let _ = parse_cdt("fn f() {\n    t = \"hola\";\n    u = t + \"!\";\n    b = t[0];\n};");
    }

    #[test]
    fn cdt_ternary() {
        let _ = parse_cdt("fn f(): int {\n    c: bool = true;\n    x = c ? 1 : 2;\n    return x;\n};");
    }

    #[test]
    fn cdt_prefix_inc() {
        let _ = parse_cdt("fn f(): int {\n    i: mut int = 0;\n    j = ++i;\n    return j;\n};");
    }

    #[test]
    fn cdt_use_package_and_dot_call() {
        let items = parse_cdt("use fs;\nfn f() {\n    r = fs.abrir(\"x\", 0);\n};");
        let s = items.concat();
        assert!(s.contains("codetime::fs"), "{s}");
        assert!(s.contains("fs::abrir"), "{s}");
    }

    #[test]
    fn cdt_yapi_and_constructor() {
        let items = parse_cdt("yapi Punto {\n    x: int;\n    y: int;\n};\nfn f() {\n    p = Punto(1, 2);\n};");
        let s = items.concat();
        assert!(s.contains("struct Punto"), "{s}");
    }

    #[test]
    fn cdt_ubah_match() {
        let _ = parse_cdt("fn f(x: int): int {\n    ubah (x) {\n        case 1:\n            return 10;\n        case 2:\n        case 3:\n            return 20;\n        defaut:\n            return 0;\n    };\n};");
    }

    #[test]
    fn cdt_for_c_style() {
        let _ = parse_cdt("fn f() {\n    for (i: mut int = 0; i < 3; i++) {\n        presi(\"{i}\");\n    };\n};");
    }

    #[test]
    fn cdt_builtins() {
        let _ = parse_cdt("fn f() {\n    p = alocar(64);\n    unsafe { liberar(p); }\n    n = sisc(0, 0, 0, 0, 0, 0, 0);\n};");
    }

    #[test]
    fn cdt_presi_interp() {
        let _ = parse_cdt("fn f() {\n    nombre = \"luna\";\n    presi(\"hola {nombre}\");\n    presi(1, \"x\", 2.5);\n};");
    }
}
