use chumsky::prelude::*;

use crate::Script;
use crate::Span;
use crate::ast::{BinOp, DurationMs, Expr, Param, Part, UnaryOp};
use crate::blocks::{AnnotatedLine, assemble};
use crate::error::SyntaxError;
use crate::shape::{self, RawLine};

type Err<'src> = extra::Err<Rich<'src, char>>;

pub fn parse(source: &str) -> Result<Script, Vec<SyntaxError>> {
    let parser = line_parser();
    parse_with(source, &parser)
}

fn parse_with<'src, P>(source: &'src str, parser: &P) -> Result<Script, Vec<SyntaxError>>
where
    P: Parser<'src, &'src str, RawLine, Err<'src>>,
{
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    let mut leading = Vec::new();
    let mut offset = 0usize;
    let mut shell: Option<OpenShell> = None;
    let expression = expr();
    for line in source.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let trimmed = body.trim();
        if shell.is_some() {
            match shell_mark(body) {
                Some(ShellMark::Close { trailing }) => {
                    if let Some(open) = shell.take() {
                        match parse_shell_close(body, offset, &expression) {
                            Ok((into, status)) => match parse_shell_lines(
                                source,
                                strip_shared_indent(open.lines),
                                &expression,
                            ) {
                                Ok(shell_lines) => lines.push(AnnotatedLine {
                                    line: shape::Line {
                                        span: open.start..offset + body.len(),
                                        kind: shape::LineKind::Stmt(crate::StmtKind::Shell {
                                            lines: shell_lines,
                                            into,
                                            status,
                                            end_trailing: trailing,
                                        }),
                                    },
                                    leading: open.leading,
                                    trailing: open.trailing,
                                }),
                                Err(mut line_errors) => errors.append(&mut line_errors),
                            },
                            Err(err) => errors.push(err),
                        }
                    }
                }
                Some(ShellMark::Open { .. }) => {
                    errors.push(SyntaxError::new(
                        offset..offset + body.len(),
                        "nested @shell",
                    ));
                }
                Some(ShellMark::Bad) => {
                    errors.push(SyntaxError::new(
                        offset..offset + body.len(),
                        "shell takes no arguments",
                    ));
                }
                None => {
                    if let Some(open) = shell.as_mut() {
                        open.lines.push((offset, body.to_owned()));
                    }
                }
            }
            offset += line.len();
            continue;
        }
        match shell_mark(body) {
            Some(ShellMark::Open { trailing }) => {
                shell = Some(OpenShell {
                    start: offset,
                    lines: Vec::new(),
                    leading: std::mem::take(&mut leading),
                    trailing,
                });
                offset += line.len();
                continue;
            }
            Some(ShellMark::Close { .. }) => {
                errors.push(SyntaxError::new(
                    offset..offset + body.len(),
                    "@endshell without @shell",
                ));
                offset += line.len();
                continue;
            }
            Some(ShellMark::Bad) => {
                errors.push(SyntaxError::new(
                    offset..offset + body.len(),
                    "shell takes no arguments",
                ));
                offset += line.len();
                continue;
            }
            None => {}
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            leading.push(trimmed.to_owned());
            offset += line.len();
            continue;
        }
        let (code, trailing) = split_comment(body);
        match parser.parse(code).into_result() {
            Ok(raw) => match shape::lower_line(shape::shift_raw(raw, offset)) {
                Ok(parsed) => lines.push(AnnotatedLine {
                    line: parsed,
                    leading: std::mem::take(&mut leading),
                    trailing,
                }),
                Err(err) => errors.push(err),
            },
            Err(parse_errors) => {
                for err in parse_errors {
                    errors.push(syntax_error(&err, offset));
                }
            }
        }
        offset += line.len();
    }
    if let Some(open) = shell {
        errors.push(SyntaxError::new(
            open.start..open.start + 6,
            "unclosed @shell",
        ));
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    match assemble(lines) {
        Ok(stmts) => Ok(Script {
            stmts,
            trailing: leading,
        }),
        Err(err) => Err(vec![err]),
    }
}

struct OpenShell {
    start: usize,
    lines: Vec<(usize, String)>,
    leading: Vec<String>,
    trailing: Option<String>,
}

enum ShellMark {
    Open { trailing: Option<String> },
    Close { trailing: Option<String> },
    Bad,
}

fn shell_mark(body: &str) -> Option<ShellMark> {
    let (code, trailing) = split_comment(body);
    let trimmed = code.trim();
    let keyword = trimmed.split_whitespace().next().unwrap_or("");
    if keyword.eq_ignore_ascii_case("@shell") {
        if trimmed.eq_ignore_ascii_case("@shell") {
            Some(ShellMark::Open { trailing })
        } else {
            Some(ShellMark::Bad)
        }
    } else if keyword.eq_ignore_ascii_case("@endshell") {
        Some(ShellMark::Close { trailing })
    } else {
        None
    }
}

fn parse_shell_close<'src, E>(
    body: &'src str,
    offset: usize,
    expression: &E,
) -> Result<(Option<String>, Option<String>), SyntaxError>
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let (code, _) = split_comment(body);
    let trimmed = code.trim();
    let rest = trimmed.get("@endshell".len()..).unwrap_or("").trim();
    if rest.is_empty() {
        return Ok((None, None));
    }
    let parser = shell_close_items(expression.clone());
    match parser.parse(rest).into_result() {
        Ok((into, status)) => Ok((into, status)),
        Err(_) => Err(SyntaxError::new(
            offset..offset + body.len(),
            "shell takes no arguments",
        )),
    }
}

fn shell_close_items<'src, E>(
    _expression: E,
) -> impl Parser<'src, &'src str, (Option<String>, Option<String>), Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().at_least(1).ignored();
    let into = just("into")
        .ignore_then(ws)
        .ignore_then(just('$'))
        .ignore_then(text::ascii::ident())
        .map(|name: &str| canon(name));
    let status = text::ascii::ident()
        .filter(|name: &&str| name.eq_ignore_ascii_case("status"))
        .ignore_then(just('='))
        .ignore_then(just('$'))
        .ignore_then(text::ascii::ident())
        .map(|name: &str| canon(name));
    choice((
        into.then(ws.ignore_then(status).or_not())
            .map(|(into, status)| (Some(into), status)),
        status.map(|status| (None, Some(status))),
    ))
    .then_ignore(end())
}

fn strip_shared_indent(lines: Vec<(usize, String)>) -> Vec<(usize, String)> {
    let min = lines
        .iter()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(_, line)| line.chars().take_while(|ch| *ch == ' ').count())
        .min()
        .unwrap_or(0);
    lines
        .into_iter()
        .map(|(offset, line)| {
            if line.trim().is_empty() {
                (offset, String::new())
            } else {
                (offset + min, line.chars().skip(min).collect())
            }
        })
        .collect()
}

fn parse_shell_lines<'src, E>(
    source: &'src str,
    lines: Vec<(usize, String)>,
    expression: &E,
) -> Result<Vec<Vec<Part>>, Vec<SyntaxError>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let mut parsed = Vec::with_capacity(lines.len());
    let mut errors = Vec::new();
    for (offset, line) in lines {
        match parse_shell_line(source, &line, offset, expression) {
            Ok(parts) => parsed.push(parts),
            Err(err) => errors.push(err),
        }
    }
    if errors.is_empty() {
        Ok(parsed)
    } else {
        Err(errors)
    }
}

fn parse_shell_line<'src, E>(
    source: &'src str,
    line: &str,
    offset: usize,
    expression: &E,
) -> Result<Vec<Part>, SyntaxError>
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let mut parts = Vec::new();
    let mut lit = String::new();
    let mut index = 0;
    while index < line.len() {
        let rest = &line[index..];
        if rest.starts_with("\\{{") {
            lit.push_str("{{");
            index += 3;
            continue;
        }
        if rest.starts_with("{{") {
            if !lit.is_empty() {
                parts.push(Part::Lit(std::mem::take(&mut lit)));
            }
            let inner_at = index + 2;
            let Some(rel) = line[inner_at..].find("}}") else {
                return Err(SyntaxError::new(
                    offset + index..offset + line.len(),
                    "missing }}",
                ));
            };
            let inner_start = offset + inner_at;
            let inner_end = inner_start + rel;
            let Some(inner) = source.get(inner_start..inner_end) else {
                return Err(SyntaxError::new(
                    offset + index..offset + line.len(),
                    "missing }}",
                ));
            };
            let inner_parser = expression
                .clone()
                .padded_by(one_of(" \t").repeated().ignored())
                .then_ignore(end());
            match inner_parser.parse(inner).into_result() {
                Ok(expr) => parts.push(Part::Group(Box::new(shape::shift_expr(
                    expr,
                    offset + inner_at,
                )))),
                Err(parse_errors) => {
                    let err = parse_errors
                        .into_iter()
                        .next()
                        .map(|err| syntax_error(&err, offset + inner_at))
                        .unwrap_or_else(|| {
                            SyntaxError::new(
                                offset + inner_at..offset + inner_at + inner.len(),
                                "missing }}",
                            )
                        });
                    return Err(err);
                }
            }
            index = inner_at + rel + 2;
            continue;
        }
        let ch = rest.chars().next().unwrap_or('\0');
        lit.push(ch);
        index += ch.len_utf8();
    }
    if !lit.is_empty() || parts.is_empty() {
        parts.push(Part::Lit(lit));
    }
    Ok(parts)
}

fn split_comment(body: &str) -> (&str, Option<String>) {
    let mut quote = None;
    let mut escape = false;
    for (index, ch) in body.char_indices() {
        if let Some(opener) = quote {
            if escape {
                escape = false;
                continue;
            }
            if ch == '\\' {
                escape = true;
                continue;
            }
            if ch == opener {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '#' => {
                let comment = body[index..].trim_end().to_owned();
                return (body[..index].trim_end(), Some(comment));
            }
            _ => {}
        }
    }
    (body, None)
}

fn syntax_error(err: &Rich<'_, char>, offset: usize) -> SyntaxError {
    let span = err.span();
    SyntaxError::new(span.start() + offset..span.end() + offset, err.to_string())
}

fn canon(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn ci_word<'src>(word: &'static str) -> impl Parser<'src, &'src str, (), Err<'src>> + Clone {
    text::ascii::ident()
        .filter(move |got: &&str| got.eq_ignore_ascii_case(word))
        .ignored()
}

fn line_parser<'src>() -> impl Parser<'src, &'src str, RawLine, Err<'src>> {
    let expression = expr();
    let ws = one_of(" \t").repeated().ignored();
    let comment = just('#')
        .then(none_of('\n').repeated())
        .ignored()
        .padded_by(ws);

    choice((
        assign(expression.clone()),
        fn_header(expression.clone()),
        local_line(expression.clone()),
        call_line(expression.clone()),
        for_line(expression.clone()),
        command(expression),
    ))
    .padded_by(ws)
    .then_ignore(comment.or_not())
    .then_ignore(end())
}

fn assign<'src, E>(expression: E) -> impl Parser<'src, &'src str, RawLine, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>>,
{
    let ws = one_of(" \t").repeated().ignored();
    just('$')
        .ignore_then(text::ascii::ident())
        .then_ignore(ws)
        .then_ignore(just('='))
        .then_ignore(ws)
        .then(expression)
        .map_with(|(name, value): (&str, Expr), extra| RawLine::Assign {
            span: span_range(extra),
            name: canon(name),
            expr: value,
        })
}

fn fn_header<'src, E>(expression: E) -> impl Parser<'src, &'src str, RawLine, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().ignored();
    let gap = one_of(" \t").repeated().at_least(1).ignored();
    ci_word("fn")
        .ignore_then(gap)
        .ignore_then(text::ascii::ident())
        .then_ignore(ws)
        .then(param_list(expression))
        .map_with(|(name, params): (&str, Vec<Param>), extra| RawLine::Fn {
            span: span_range(extra),
            name: canon(name),
            params,
        })
}

fn param_list<'src, E>(expression: E) -> impl Parser<'src, &'src str, Vec<Param>, Err<'src>> + Clone
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().ignored();
    param(expression)
        .padded_by(ws)
        .separated_by(just(','))
        .collect::<Vec<_>>()
        .delimited_by(just('('), just(')'))
}

fn param<'src, E>(expression: E) -> impl Parser<'src, &'src str, Param, Err<'src>> + Clone
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().ignored();
    just('?')
        .or_not()
        .then(just('&').or_not())
        .then_ignore(just('$'))
        .then(text::ascii::ident())
        .then(
            ws.ignore_then(just('='))
                .ignore_then(ws)
                .ignore_then(expression)
                .or_not(),
        )
        .map(
            |(((optional, by_ref), name), default): (((_, _), &str), _)| Param {
                name: canon(name),
                by_ref: by_ref.is_some(),
                optional: optional.is_some(),
                default,
            },
        )
}

fn local_line<'src, E>(expression: E) -> impl Parser<'src, &'src str, RawLine, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>>,
{
    let ws = one_of(" \t").repeated().ignored();
    let gap = one_of(" \t").repeated().at_least(1).ignored();
    ci_word("local")
        .ignore_then(gap)
        .ignore_then(just('$'))
        .ignore_then(text::ascii::ident())
        .then(
            ws.ignore_then(just('='))
                .ignore_then(ws)
                .ignore_then(expression)
                .or_not(),
        )
        .map_with(|(name, expr): (&str, Option<Expr>), extra| RawLine::Local {
            span: span_range(extra),
            name: canon(name),
            expr,
        })
}

fn call_line<'src, E>(expression: E) -> impl Parser<'src, &'src str, RawLine, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().ignored();
    text::ascii::ident()
        .then_ignore(ws)
        .then(arg_list(expression))
        .map_with(|(name, args): (&str, Vec<Expr>), extra| RawLine::Call {
            span: span_range(extra),
            name: canon(name),
            args,
        })
}

fn arg_list<'src, E>(expression: E) -> impl Parser<'src, &'src str, Vec<Expr>, Err<'src>> + Clone
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().ignored();
    expression
        .padded_by(ws)
        .separated_by(just(','))
        .collect::<Vec<_>>()
        .delimited_by(just('('), just(')'))
}

fn command<'src, E>(expression: E) -> impl Parser<'src, &'src str, RawLine, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().at_least(1).ignored();
    path()
        .then(
            ws.ignore_then(item(expression))
                .repeated()
                .collect::<Vec<_>>(),
        )
        .map_with(|(path, items), extra| RawLine::Command {
            span: span_range(extra),
            path,
            items,
        })
}

fn path<'src>() -> impl Parser<'src, &'src str, String, Err<'src>> {
    text::ascii::ident()
        .then(just('.').ignore_then(text::ascii::ident()).or_not())
        .map(|(head, tail): (&str, Option<&str>)| match tail {
            Some(tail) => format!("{}.{}", canon(head), canon(tail)),
            None => canon(head),
        })
}

fn item<'src, E>(expression: E) -> impl Parser<'src, &'src str, shape::Item, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    choice((
        option_item(expression.clone()),
        duration_item(),
        ref_item(),
        expr_item(expression),
        combo_item(),
        word_item(),
    ))
}

fn ref_item<'src>() -> impl Parser<'src, &'src str, shape::Item, Err<'src>> {
    just('&')
        .ignore_then(just('$'))
        .ignore_then(text::ascii::ident())
        .map_with(|name: &str, extra| shape::Item {
            span: span_range(extra),
            kind: shape::ItemKind::Ref(canon(name)),
        })
}

fn for_line<'src, E>(expression: E) -> impl Parser<'src, &'src str, RawLine, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().ignored();
    let gap = one_of(" \t").repeated().at_least(1).ignored();
    let var = just('$')
        .ignore_then(text::ascii::ident())
        .map(|name: &str| canon(name));
    ci_word("for")
        .ignore_then(gap)
        .ignore_then(var)
        .then(
            ws.ignore_then(just(','))
                .ignore_then(ws)
                .ignore_then(var)
                .or_not(),
        )
        .then_ignore(gap)
        .then_ignore(ci_word("in"))
        .then_ignore(gap)
        .then(expression)
        .map_with(|((first, second), iterable), extra| {
            let mut items = vec![shape::Item {
                span: span_range(extra),
                kind: shape::ItemKind::Expr(Expr::Var {
                    span: span_range(extra),
                    name: first,
                }),
            }];
            if let Some(second) = second {
                items.push(shape::Item {
                    span: span_range(extra),
                    kind: shape::ItemKind::Expr(Expr::Var {
                        span: span_range(extra),
                        name: second,
                    }),
                });
            }
            items.push(shape::Item {
                span: span_range(extra),
                kind: shape::ItemKind::Word("in".to_owned()),
            });
            items.push(shape::Item {
                span: iterable.span(),
                kind: shape::ItemKind::Expr(iterable),
            });
            RawLine::Command {
                span: span_range(extra),
                path: "for".to_owned(),
                items,
            }
        })
}

fn duration_item<'src>() -> impl Parser<'src, &'src str, shape::Item, Err<'src>> {
    duration().map_with(|dur, extra| shape::Item {
        span: span_range(extra),
        kind: shape::ItemKind::Dur(dur),
    })
}

fn option_item<'src, E>(expression: E) -> impl Parser<'src, &'src str, shape::Item, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>>,
{
    text::ascii::ident()
        .then_ignore(just('='))
        .then(opt_value(expression))
        .map_with(|(name, value): (&str, shape::OptVal), extra| shape::Item {
            span: span_range(extra),
            kind: shape::ItemKind::Opt {
                name: canon(name),
                value: match value {
                    shape::OptVal::Word(word) => shape::OptVal::Word(canon(&word)),
                    other => other,
                },
            },
        })
}

fn opt_value<'src, E>(expression: E) -> impl Parser<'src, &'src str, shape::OptVal, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>>,
{
    choice((
        duration().map(shape::OptVal::Dur),
        region_word().map(shape::OptVal::Word),
        decimal_word().map(shape::OptVal::Word),
        expression.map(shape::OptVal::Expr),
        text::ascii::ident().map(|word: &str| shape::OptVal::Word(word.to_owned())),
    ))
}

fn decimal_word<'src>() -> impl Parser<'src, &'src str, String, Err<'src>> {
    text::int(10)
        .then(just('.'))
        .then(text::digits(10))
        .to_slice()
        .map(|text: &str| text.to_owned())
}

fn region_word<'src>() -> impl Parser<'src, &'src str, String, Err<'src>> {
    text::int(10)
        .then(just(','))
        .then(text::int(10))
        .then(just(','))
        .then(text::int(10))
        .then(just(','))
        .then(text::int(10))
        .to_slice()
        .map(|text: &str| text.to_owned())
}

fn expr_item<'src, E>(expression: E) -> impl Parser<'src, &'src str, shape::Item, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>>,
{
    expression.map_with(|value, extra| shape::Item {
        span: span_range(extra),
        kind: shape::ItemKind::Expr(value),
    })
}

fn word_item<'src>() -> impl Parser<'src, &'src str, shape::Item, Err<'src>> {
    text::ascii::ident().map_with(|word: &str, extra| shape::Item {
        span: span_range(extra),
        kind: shape::ItemKind::Word(canon(word)),
    })
}

fn combo_item<'src>() -> impl Parser<'src, &'src str, shape::Item, Err<'src>> {
    text::ascii::ident()
        .then(
            just('+')
                .ignore_then(text::ascii::ident())
                .repeated()
                .at_least(1)
                .collect::<Vec<_>>(),
        )
        .map_with(|(head, rest): (&str, Vec<&str>), extra| {
            let mut combo = canon(head);
            for part in rest {
                combo.push('+');
                combo.push_str(&canon(part));
            }
            shape::Item {
                span: span_range(extra),
                kind: shape::ItemKind::Word(combo),
            }
        })
}

fn expr<'src>() -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone {
    recursive(|expr| {
        let ws = one_of(" \t").repeated().ignored();
        let atom = choice((
            expr.clone()
                .padded_by(ws)
                .delimited_by(just('('), just(')')),
            list_expr(expr.clone()),
            map_expr(expr.clone()),
            string_expr(expr.clone()),
            now_expr(),
            builtin_expr(expr.clone()),
            call_expr(expr.clone()),
            env_expr(),
            var_expr(),
            word_value(),
            int_expr(),
        ));
        let field = just('.')
            .ignore_then(text::ascii::ident())
            .map(|name: &str| Postfix::Field(canon(name)));
        let index = expr
            .clone()
            .padded_by(ws)
            .delimited_by(just('['), just(']'))
            .map_with(|index, extra| Postfix::Index {
                index,
                end: span_range(extra).end,
            });
        let primary = atom
            .then(
                ws.ignore_then(choice((field, index)))
                    .repeated()
                    .collect::<Vec<_>>(),
            )
            .map(|(base, postfixes)| apply_postfix(base, postfixes));
        let product = left_assoc(
            primary,
            choice((
                just('*').to(BinOp::Mul),
                just('/').to(BinOp::Div),
                just('%').to(BinOp::Rem),
            ))
            .padded_by(ws),
        );
        let sum = left_assoc(
            product,
            choice((just('+').to(BinOp::Add), just('-').to(BinOp::Sub))).padded_by(ws),
        );
        let cmp_op = choice((
            just("==").to(BinOp::Eq),
            just("!=").to(BinOp::Ne),
            just("<=").to(BinOp::Le),
            just(">=").to(BinOp::Ge),
            just('<').to(BinOp::Lt),
            just('>').to(BinOp::Gt),
        ));
        let cmp = sum
            .clone()
            .then(cmp_op.padded_by(ws).then(sum).or_not())
            .map(|(left, rest)| match rest {
                None => left,
                Some((op, right)) => binary(op, left, right),
            });
        let nots = ci_word("not")
            .padded_by(ws)
            .map_with(|_, extra| span_range(extra))
            .repeated()
            .collect::<Vec<_>>()
            .then(cmp)
            .map(|(nots, expr)| {
                let mut expr = expr;
                for span in nots.into_iter().rev() {
                    let full = span.start..expr.span().end;
                    expr = Expr::Unary {
                        span: full,
                        op: UnaryOp::Not,
                        expr: Box::new(expr),
                    };
                }
                expr
            });
        let and = left_assoc(nots, ci_word("and").padded_by(ws).to(BinOp::And));
        left_assoc(and, ci_word("or").padded_by(ws).to(BinOp::Or))
    })
}

fn left_assoc<'src, P, O>(item: P, op: O) -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone
where
    P: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
    O: Parser<'src, &'src str, BinOp, Err<'src>> + Clone,
{
    item.clone()
        .foldl(op.then(item).repeated(), |left, (op, right)| {
            binary(op, left, right)
        })
}

fn binary(op: BinOp, left: Expr, right: Expr) -> Expr {
    let span = left.span().start..right.span().end;
    Expr::Binary {
        span,
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}

enum Postfix {
    Field(String),
    Index { index: Expr, end: usize },
}

fn apply_postfix(base: Expr, postfixes: Vec<Postfix>) -> Expr {
    let mut expr = base;
    for postfix in postfixes {
        expr = match postfix {
            Postfix::Field(field) => {
                let mut span = expr.span();
                span.end = span.end.saturating_add(1 + field.len());
                Expr::Field {
                    span,
                    base: Box::new(expr),
                    field,
                }
            }
            Postfix::Index { index, end } => {
                let mut span = expr.span();
                span.end = end;
                Expr::Index {
                    span,
                    base: Box::new(expr),
                    index: Box::new(index),
                }
            }
        };
    }
    expr
}

fn list_expr<'src, P>(expr: P) -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone
where
    P: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().ignored();
    expr.padded_by(ws)
        .separated_by(just(','))
        .allow_trailing()
        .collect::<Vec<_>>()
        .delimited_by(just('['), just(']'))
        .map_with(|items, extra| Expr::List {
            span: span_range(extra),
            items,
        })
}

fn map_expr<'src, P>(expr: P) -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone
where
    P: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().ignored();
    let key = choice((
        text::ascii::ident().map(|name: &str| canon(name)),
        just('"')
            .ignore_then(none_of('"').repeated().to_slice())
            .then_ignore(just('"'))
            .map(|name: &str| name.to_owned()),
    ));
    let entry = key
        .padded_by(ws)
        .then_ignore(just(':'))
        .then(expr.padded_by(ws));
    entry
        .separated_by(just(','))
        .allow_trailing()
        .collect::<Vec<_>>()
        .delimited_by(just('{'), just('}'))
        .map_with(|entries, extra| Expr::Map {
            span: span_range(extra),
            entries,
        })
}

fn now_expr<'src>() -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone {
    let ws = one_of(" \t").repeated().ignored();
    ci_word("now")
        .ignore_then(ws)
        .then_ignore(just('('))
        .then_ignore(ws)
        .then_ignore(just(')'))
        .map_with(|_, extra| Expr::Now {
            span: span_range(extra),
        })
}

fn builtin_expr<'src, P>(expr: P) -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone
where
    P: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().ignored();
    text::ascii::ident()
        .filter(|name: &&str| shape::is_builtin_fn(&canon(name)))
        .then_ignore(ws)
        .then(arg_list(expr))
        .map_with(|(name, args): (&str, Vec<Expr>), extra| Expr::Builtin {
            span: span_range(extra),
            name: canon(name),
            args,
        })
}

fn call_expr<'src, P>(expr: P) -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone
where
    P: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().ignored();
    text::ascii::ident()
        .then_ignore(ws)
        .then(arg_list(expr))
        .map_with(|(name, args): (&str, Vec<Expr>), extra| Expr::Call {
            span: span_range(extra),
            name: canon(name),
            args,
        })
}

fn string_expr<'src, P>(expr: P) -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone
where
    P: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    choice((quoted(expr.clone(), '"'), quoted(expr, '\'')))
}

fn quoted<'src, P>(expr: P, quote: char) -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone
where
    P: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let ws = one_of(" \t").repeated().ignored();
    let escape = just('\\').ignore_then(choice((
        just('\\').to(Part::Lit("\\".to_owned())),
        just(quote).to(Part::Lit(quote.to_string())),
        just('n').to(Part::Lit("\n".to_owned())),
        just('t').to(Part::Lit("\t".to_owned())),
        just('{')
            .ignore_then(just('{'))
            .to(Part::Lit("{{".to_owned())),
        any().try_map(|ch: char, span| {
            Err::<Part, _>(Rich::custom(span, format!("unknown escape \\{ch}")))
        }),
    )));
    let group = just("{{")
        .ignore_then(expr.padded_by(ws))
        .then_ignore(just("}}"))
        .map(|inner| Part::Group(Box::new(inner)));
    let brace = just('{')
        .then_ignore(just('{').not())
        .to(Part::Lit("{".to_owned()));
    let plain = any()
        .filter(move |ch: &char| *ch != quote && *ch != '\\' && *ch != '{')
        .repeated()
        .at_least(1)
        .to_slice()
        .map(|text: &str| Part::Lit(text.to_owned()));
    choice((escape, group, brace, plain))
        .repeated()
        .collect::<Vec<_>>()
        .delimited_by(just(quote), just(quote))
        .map_with(|parts, extra| Expr::String {
            span: span_range(extra),
            parts,
        })
}

fn env_expr<'src>() -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone {
    just('$')
        .ignore_then(text::ascii::ident().filter(|name: &&str| name.eq_ignore_ascii_case("env")))
        .ignore_then(just('.'))
        .ignore_then(text::ascii::ident())
        .map_with(|name: &str, extra| Expr::Env {
            span: span_range(extra),
            name: name.to_owned(),
        })
}

fn var_expr<'src>() -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone {
    let ws = one_of(" \t").repeated().ignored();
    let brackets = just('[')
        .padded_by(ws)
        .ignore_then(none_of(']').repeated().to_slice())
        .padded_by(ws)
        .then_ignore(just(']'));
    let param = just('$')
        .ignore_then(text::ascii::ident().filter(|name: &&str| name.eq_ignore_ascii_case("param")))
        .then(brackets)
        .validate(|(_, text): (&str, &str), extra, emitter| {
            let span = span_range(extra);
            let parsed = text
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|index| *index <= 254);
            if let Some(index) = parsed {
                return Expr::Param { span, index };
            }
            emitter.emit(Rich::custom(
                extra.span(),
                "parameter index must be 0 through 254",
            ));
            Expr::Var {
                span,
                name: "param".to_owned(),
            }
        });
    let plain =
        just('$')
            .ignore_then(text::ascii::ident())
            .validate(|name: &str, extra, emitter| {
                let span = span_range(extra);
                if name.eq_ignore_ascii_case("env") {
                    emitter.emit(Rich::custom(extra.span(), "expected $env.NAME"));
                }
                Expr::Var {
                    span,
                    name: canon(name),
                }
            });
    choice((param, plain))
}

fn word_value<'src>() -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone {
    text::ascii::ident().try_map(|word: &str, span: SimpleSpan| {
        let range = span.start()..span.end();
        match canon(word).as_str() {
            "true" => Ok(Expr::Bool {
                span: range,
                value: true,
            }),
            "false" => Ok(Expr::Bool {
                span: range,
                value: false,
            }),
            "null" => Ok(Expr::Null { span: range }),
            _ => Err(Rich::custom(span, "expected a value")),
        }
    })
}

fn int_expr<'src>() -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone {
    just('-').or_not().then(text::int(10)).try_map(
        |(sign, digits): (Option<char>, &str), span: SimpleSpan| {
            let value: i64 = digits
                .parse()
                .map_err(|_| Rich::custom(span, "number does not fit in an integer"))?;
            let value = if sign.is_some() {
                value
                    .checked_neg()
                    .ok_or_else(|| Rich::custom(span, "number does not fit in an integer"))?
            } else {
                value
            };
            Ok(Expr::Int {
                span: span.start()..span.end(),
                value,
            })
        },
    )
}

fn duration<'src>() -> impl Parser<'src, &'src str, DurationMs, Err<'src>> {
    text::int(10)
        .then(choice((just("ms"), just("s"), just("m"))))
        .try_map(|(digits, unit): (&str, &str), span| {
            let value: u64 = digits
                .parse()
                .map_err(|_| Rich::custom(span, "duration does not fit"))?;
            let factor: u64 = match unit {
                "ms" => 1,
                "s" => 1_000,
                "m" => 60_000,
                _ => return Err(Rich::custom(span, "unknown duration unit")),
            };
            let ms = value
                .checked_mul(factor)
                .ok_or_else(|| Rich::custom(span, "duration does not fit"))?;
            Ok(DurationMs::from_millis(ms))
        })
}

fn span_range<'src>(extra: &mut chumsky::input::MapExtra<'src, '_, &'src str, Err<'src>>) -> Span {
    let span = extra.span();
    span.start()..span.end()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_error(source: &str) -> String {
        parse(source)
            .expect_err("expected a syntax error")
            .remove(0)
            .message
    }

    #[test]
    fn parses_assignment_and_interpolation() {
        let script = parse("$name = \"hi {{$name}} and {{$env.USER}}\"\n").unwrap();
        assert_eq!(script.stmts.len(), 1);
        let script = parse("$cost = \"cost is $5\"\n").unwrap();
        match &script.stmts[0].kind {
            crate::StmtKind::Assign { expr, .. } => match expr {
                crate::Expr::String { parts, .. } => {
                    assert!(
                        matches!(parts.as_slice(), [crate::Part::Lit(text)] if text == "cost is $5")
                    );
                }
                other => panic!("unexpected {other:?}"),
            },
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parameter_indexes_are_literal_and_bounded() {
        let script = parse("print $param[0]\nprint $PARAM[254]\n").unwrap();
        assert_eq!(script.stmts.len(), 2);
        assert!(parse("$param = 1\n").is_ok());
        let message = first_error("input \"How many times to loop:\"\n");
        assert!(message.contains("into"), "{message}");
        for source in [
            "print $param[255]\n",
            "print $param[-1]\n",
            "print $param[$i]\n",
        ] {
            let message = first_error(source);
            assert!(message.contains("parameter index"), "{source}: {message}");
        }
    }

    #[test]
    fn shell_block_keeps_case_and_strips_shared_indent() {
        let script =
            parse("@SHELL\n  printf '%s\\n' MixedCase\n\n  # Keep Case\n@endshell\n").unwrap();
        match &script.stmts[0].kind {
            crate::StmtKind::Shell { lines, .. } => {
                assert_eq!(
                    lines,
                    &vec![
                        vec![crate::Part::Lit("printf '%s\\n' MixedCase".to_owned())],
                        vec![crate::Part::Lit(String::new())],
                        vec![crate::Part::Lit("# Keep Case".to_owned())],
                    ]
                );
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn shell_block_parses_interpolation_and_literal_braces() {
        let script =
            parse("@shell\nprintf '%s\\n' {{$name}}\nprintf '%s\\n' \\{{$name}}\n@endshell\n")
                .unwrap();
        match &script.stmts[0].kind {
            crate::StmtKind::Shell { lines, .. } => {
                assert!(matches!(
                    lines[0].as_slice(),
                    [crate::Part::Lit(prefix), crate::Part::Group(_)]
                        if prefix == "printf '%s\\n' "
                ));
                assert_eq!(
                    lines[1],
                    vec![crate::Part::Lit("printf '%s\\n' {{$name}}".to_owned())]
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(first_error("@shell\necho {{$name}\n@endshell\n").contains("missing }}"));
    }

    #[test]
    fn list_indexes_read_an_element() {
        let script = parse(
            "print $items[0]\nprint $items[$i]\nprint $wins[0].title\nprint $grid[0][1]\nprint $items[1 + 2]\n",
        )
        .unwrap();
        assert!(matches!(
            script.stmts[0].kind,
            crate::StmtKind::Print {
                expr: crate::Expr::Index { .. }
            }
        ));
        assert!(matches!(
            script.stmts[2].kind,
            crate::StmtKind::Print {
                expr: crate::Expr::Field { .. }
            }
        ));
        match &script.stmts[3].kind {
            crate::StmtKind::Print {
                expr: crate::Expr::Index { index, .. },
            } => {
                assert!(matches!(index.as_ref(), crate::Expr::Int { value: 1, .. }));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(first_error("print $items[]\n").contains("found"));
    }

    #[test]
    fn parses_v11_language_forms() {
        parse("read.text \"a.txt\" into $text\nread.lines \"a.txt\" into $lines\nread.json \"a.json\" into $data\nread.csv \"a.csv\" into $rows header=false delimiter=\";\"\nparse.json $text into $data floats=error\n").unwrap();
        parse("@shell\necho hi\n@endshell into $out status=$code\n").unwrap();
        parse("$n = len($items)\n$s = trim($name)\n").unwrap();
        parse("append &$items 1\nfor $item in $items\nprint $item\nend\nfor $i, $item in $items\nend\nfor $k, $v in $map\nend\n").unwrap();
        parse("try\nassert false\nelse\nprint $error.message\nend\n").unwrap();
        parse("win.exists \"Save\" into $ok\nweb.exists \"#popup\" timeout=0s into $ok\n").unwrap();
        parse("web.eval \"1\" json into $n\n").unwrap();
        parse("web.tabs into $tabs\nweb.tab 1\nweb.tab title=\"Inbox\"\nweb.tab url=\"mail.\"\nweb.tab new \"https://example.test\"\nweb.tab close\nweb.frame \"#pay\"\nweb.frame main\nweb.dialog accept\nweb.dialog dismiss\nweb.dialog accept prompt=\"hi\"\nweb.upload \"input[type=file]\" \"/tmp/a.pdf\"\nweb.download into $path\nweb.download dir=\"/tmp/dl\" timeout=60s into $path\n").unwrap();
        parse("win.move \"Notes\" 10 20\nwin.resize $win 800 600\nwin.maximize \"Notes\"\nwin.maximize \"Notes\" off\nwin.workspace \"Notes\" 2\n").unwrap();
        parse("screen.shot \"shot.png\"\nscreen.shot \"part.png\" region=100,100,800,600\nscreen.pixel 640 480 into $color\nscreen.find \"btn.png\" into $hit\nscreen.find \"btn.png\" region=0,0,1920,1080 threshold=0.95 timeout=5s into $hit\nscreen.find \"btn.png\" threshold=950 exact into $hit\n").unwrap();
        parse("ui.find \"Save\" role=button app=\"Kate\" into $el\nui.exists \"Save\" role=button into $ok\nui.wait \"Save\" role=button timeout=10s into $el\nui.click \"Save\" role=button app=\"Kate\"\nui.click $el\nui.click \"Save\" via=mouse\nui.type \"Search\" \"hello\" role=text app=\"Firefox\"\nui.read \"Status\" role=label into $text\nui.list app=\"Kate\" into $els\nui.find \"Save\" exact index=1 into $el\n").unwrap();
        parse("http.get \"https://example.test\" into $resp\nhttp.post \"https://example.test\" json_body=$data header=\"Accept: application/json\" header=\"X-Trace: 1\" into $resp\nhttp.put \"https://example.test\" body=\"hi\" into $resp\nhttp.patch \"https://example.test\" into $resp\nhttp.delete \"https://example.test\" into $resp\nhttp.head \"https://example.test\" timeout=5s follow=false fail=true json floats=error into $resp\nhttp.post \"https://example.test\" json_body=$resp.json json into $posted\n").unwrap();
        parse("clip.get into $text\nclip.set \"hello\"\nclip.clear\n").unwrap();
        parse("$ok = regex_match(\"abc\", \"a.\")\n$hit = regex_find(\"abc\", \"b\")\n$groups = regex_groups(\"ab\", \"(a)(b)\")\n$all = regex_find_all(\"aba\", \"a\")\n$out = regex_replace(\"ab\", \"a\", \"x\")\n").unwrap();
    }

    #[test]
    fn rejects_bad_ui_commands() {
        assert!(first_error("ui.find \"Save\"\n").contains("into"));
        assert!(first_error("ui.exists \"Save\"\n").contains("into"));
        assert!(first_error("ui.wait \"Save\"\n").contains("into"));
        assert!(
            first_error("ui.click\n").contains("missing")
                || first_error("ui.click\n").contains("target")
        );
        assert!(
            first_error("ui.type \"Search\"\n").contains("missing")
                || first_error("ui.type \"Search\"\n").contains("text")
        );
        assert!(first_error("ui.read \"Status\"\n").contains("into"));
        assert!(first_error("ui.list\n").contains("into"));
        assert!(first_error("ui.click \"Save\" via=keyboard\n").contains("via"));
        assert!(first_error("ui.find \"Save\" nope=1 into $el\n").contains("unknown option"));
    }

    #[test]
    fn rejects_bad_window_and_screen_commands() {
        assert!(first_error("win.move \"Notes\"\n").contains("missing"));
        assert!(first_error("win.resize \"Notes\" 10\n").contains("missing"));
        assert!(first_error("screen.shot\n").contains("path"));
        assert!(first_error("screen.pixel 1\n").contains("missing"));
        assert!(first_error("screen.find \"btn.png\"\n").contains("into"));
        assert!(
            first_error("screen.find \"btn.png\" threshold=1.5 into $hit\n").contains("threshold")
        );
        assert!(parse("screen.shot \"a.png\" region=1,2,3\n").is_err());
        assert!(first_error("screen.shot \"a.png\" region=\"1,2,3\"\n").contains("region"));
    }

    #[test]
    fn rejects_bad_browser_session_commands() {
        assert!(first_error("web.tabs\n").contains("into"));
        assert!(first_error("web.tab\n").contains("web.tab expects"));
        assert!(first_error("web.dialog\n").contains("accept or dismiss"));
        assert!(first_error("web.upload \"#file\"\n").contains("file path"));
        assert!(first_error("web.download\n").contains("into"));
        assert!(first_error("web.frame\n").contains("selector"));
    }

    #[test]
    fn rejects_empty_env_name() {
        let message = first_error("$name = $env.\n");
        assert!(
            message.contains("$env.NAME") || message.contains("identifier"),
            "{message}"
        );
        parse("$name = \"$env.\"\n").expect("a dollar sign is literal text");
    }

    #[test]
    fn rejects_bad_duration_unknown_option_and_missing_argument() {
        assert!(
            first_error("sleep 500xs\n")
                .to_lowercase()
                .contains("found")
        );
        assert!(first_error("web.click \"#ok\" nope=1\n").contains("unknown option"));
        assert!(first_error("web.click\n").contains("selector"));
    }

    #[test]
    fn rejects_missing_into_and_unknown_command() {
        assert!(first_error("web.read \"h1\"\n").contains("into"));
        assert!(first_error("dance\n").contains("unknown command"));
    }

    #[test]
    fn comment_and_secret_flag() {
        let script = parse("# hello\nweb.fill \"#p\" \"s3cret\" secret\n").unwrap();
        match &script.stmts[0].kind {
            crate::StmtKind::WebFill(fill) => assert!(fill.secret),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn happy_commands_parse() {
        let source = r##"
$name = "Ada"
$n = 3
$ok = true
$who = $env.USER
sleep 500ms
log "hi $name"
exit 1
web.open headless=true
web.goto "https://example.test" wait=idle
web.click "#ok" button=right count=2 timeout=1s
web.fill "#p" $who secret
web.wait_for "#ok" state=hidden
web.read "h1" attr=id into $title
web.select "#c" "RSD" by=label
web.type "#q" "hi"
web.press enter
web.screenshot "shot.png"
web.eval "1+1" into $n
web.move "#q" human offset="1,2"
web.bring_to_front
mouse.move 1 2 rel dur=10ms
mouse.drag 1 2 3 4 human
mouse.scroll 2 1
mouse.click
mouse.double_click 3 4
mouse.right_click
kb.type "ab" delay=1ms
kb.key enter
kb.hotkey ctrl+shift+t
web.close
"##;
        let script = parse(source).unwrap();
        assert_eq!(script.stmts.len(), 30);
    }

    #[test]
    fn sad_commands_explain_themselves() {
        let cases = [
            ("if $ok\n", "unclosed if"),
            ("else\n", "else without if"),
            ("repeat 1\nelse\nend\n", "else is not allowed inside repeat"),
            ("repeat while true\n", "unclosed repeat"),
            ("save.text \"a\"\n", "missing"),
            ("win.find \"a\"\n", "into"),
            ("mouse.drag 1 2\n", "both corners"),
            ("mouse.scroll\n", "distance"),
            ("web.type\n", "missing selector"),
            ("web.type \"#a\"\n", "missing text"),
            ("web.press\n", "missing key"),
            ("web.screenshot\n", "missing path"),
            ("web.eval\n", "missing javascript"),
            ("web.move \"#a\" offset=nope\n", "offset"),
            ("win.guard \"Notes\" mode=nope\n", "mode"),
            ("web.click \"#ok\" human\n", "unexpected flag"),
            ("web.click \"#ok\" button=other\n", "button"),
            ("mouse.click 1\n", "both x and y"),
            ("mouse.down button=other\n", "button"),
            ("mouse.down 1 2\n", "no coordinates"),
            ("mouse.up 1\n", "no coordinates"),
            ("@shell\necho Hi\n", "unclosed @shell"),
            ("@endshell\n", "@endshell without @shell"),
            ("@shell\n@shell\necho Hi\n@endshell\n", "nested @shell"),
            ("exit \"no\"\n", "integer"),
            ("web.open browser=firefox\n", "chromium"),
            ("sleep\n", "duration"),
            ("kb.key\n", "missing key"),
            ("fn greet($name\n", ")"),
            ("fn greet()\n", "unclosed fn"),
            ("$n = \"hi {{$name\"\n", "}"),
            ("$n = \"hi\n", "\""),
            ("append $items 1\n", "append expects &$variable"),
            ("try\nprint 1\nend\n", "try needs else"),
            ("for item in $list\nend\n", "for"),
            (
                "@shell\necho hi\n@endshell foo\n",
                "shell takes no arguments",
            ),
            ("read.text\n", "missing"),
            ("read.text \"a.txt\"\n", "into"),
            ("read.lines \"a.txt\"\n", "into"),
            ("read.json \"a.json\"\n", "into"),
            ("read.csv \"a.csv\"\n", "into"),
            ("parse.json \"{}\"\n", "into"),
            ("http.get \"https://example.test\"\n", "into"),
            ("clip.get\n", "into"),
            (
                "http.get \"https://example.test\" body=\"x\" into $resp\n",
                "body",
            ),
            (
                "http.post \"https://example.test\" body=\"a\" json_body=$v into $resp\n",
                "body",
            ),
            ("read.text \"a.txt\" floats=error into $text\n", "floats="),
            ("web.eval \"1\" json\n", "into"),
            ("win.exists \"Save\"\n", "into"),
            ("web.exists \"#x\"\n", "into"),
            ("try\nprint 1\n", "unclosed try"),
            (
                "try\nprint 1\nelse\nprint 2\nelse\nprint 3\nend\n",
                "two else",
            ),
            (
                "@shell\necho hi\n@endshell status=code\n",
                "shell takes no arguments",
            ),
            (
                "@shell\necho hi\n@endshell into out\n",
                "shell takes no arguments",
            ),
            ("for $item in $list\n", "unclosed for"),
            ("win.maximize\n", "missing"),
            ("win.workspace \"Notes\"\n", "missing"),
            ("ui.wait \"Save\" timeout=nope into $el\n", "timeout"),
        ];
        for (source, needle) in cases {
            let message = first_error(source);
            assert!(
                message.contains(needle),
                "{source:?} produced {message:?}, expected {needle:?}"
            );
        }
    }
}
