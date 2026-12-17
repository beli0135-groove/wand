use chumsky::prelude::*;

use crate::Script;
use crate::Span;
use crate::ast::{BinOp, DurationMs, Expr, Part, UnaryOp};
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
    for line in source.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let trimmed = body.trim();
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

fn split_comment(body: &str) -> (&str, Option<String>) {
    let mut in_string = false;
    let mut escape = false;
    for (index, ch) in body.char_indices() {
        if in_string {
            if escape {
                escape = false;
                continue;
            }
            match ch {
                '\\' => escape = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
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

fn line_parser<'src>() -> impl Parser<'src, &'src str, RawLine, Err<'src>> {
    let expression = expr();
    let ws = one_of(" \t").repeated().ignored();
    let comment = just('#')
        .then(none_of('\n').repeated())
        .ignored()
        .padded_by(ws);

    choice((assign(expression.clone()), command(expression)))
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
            name: name.to_owned(),
            expr: value,
        })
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
            Some(tail) => format!("{head}.{tail}"),
            None => head.to_owned(),
        })
}

fn item<'src, E>(expression: E) -> impl Parser<'src, &'src str, shape::Item, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    choice((
        option_item(expression.clone()),
        duration_item(),
        expr_item(expression),
        combo_item(),
        word_item(),
    ))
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
                name: name.to_owned(),
                value,
            },
        })
}

fn opt_value<'src, E>(expression: E) -> impl Parser<'src, &'src str, shape::OptVal, Err<'src>>
where
    E: Parser<'src, &'src str, Expr, Err<'src>>,
{
    choice((
        duration().map(shape::OptVal::Dur),
        expression.map(shape::OptVal::Expr),
        text::ascii::ident().map(|word: &str| shape::OptVal::Word(word.to_owned())),
    ))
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
        kind: shape::ItemKind::Word(word.to_owned()),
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
            let mut combo = head.to_owned();
            for part in rest {
                combo.push('+');
                combo.push_str(part);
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
            env_expr(),
            var_expr(),
            bool_expr(),
            int_expr(),
        ));
        let field = just('.')
            .ignore_then(text::ascii::ident())
            .map(|name: &str| name.to_owned());
        let primary = atom
            .then(field.repeated().collect::<Vec<_>>())
            .map(|(base, fields)| apply_fields(base, fields));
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
        let nots = text::ascii::keyword("not")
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
        let and = left_assoc(
            nots,
            text::ascii::keyword("and").padded_by(ws).to(BinOp::And),
        );
        left_assoc(and, text::ascii::keyword("or").padded_by(ws).to(BinOp::Or))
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

fn apply_fields(base: Expr, fields: Vec<String>) -> Expr {
    let mut expr = base;
    for field in fields {
        let mut span = expr.span();
        span.end = span.end.saturating_add(1 + field.len());
        expr = Expr::Field {
            span,
            base: Box::new(expr),
            field,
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
        text::ascii::ident().map(|name: &str| name.to_owned()),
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
    text::ascii::keyword("now")
        .then_ignore(just('('))
        .then_ignore(just(')'))
        .map_with(|_, extra| Expr::Now {
            span: span_range(extra),
        })
}

fn string_expr<'src, P>(expr: P) -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone
where
    P: Parser<'src, &'src str, Expr, Err<'src>> + Clone,
{
    let escape = just('\\').ignore_then(choice((
        just('\\').to('\\'),
        just('"').to('"'),
        just('$').to('$'),
        just('n').to('\n'),
        just('t').to('\t'),
        any().try_map(|ch: char, span| {
            Err::<char, _>(Rich::custom(span, format!("unknown escape \\{ch}")))
        }),
    )));
    let escaped = escape.map(|ch| Part::Lit(ch.to_string()));
    let plain = none_of("\"\\$")
        .repeated()
        .at_least(1)
        .to_slice()
        .map(|text: &str| Part::Lit(text.to_owned()));
    let group = just('(')
        .ignore_then(expr)
        .then_ignore(just(')'))
        .map(|inner| Part::Group(Box::new(inner)));
    let named = text::ascii::ident()
        .then(
            just('.')
                .ignore_then(text::ascii::ident())
                .repeated()
                .collect::<Vec<_>>(),
        )
        .try_map(|(name, fields): (&str, Vec<&str>), span| interpolation(name, &fields, span));
    let interpolation = just('$').ignore_then(choice((group, named)));
    choice((escaped, interpolation, plain))
        .repeated()
        .collect::<Vec<_>>()
        .delimited_by(just('"'), just('"'))
        .map_with(|parts, extra| Expr::String {
            span: span_range(extra),
            parts,
        })
}

fn interpolation<'src>(
    name: &str,
    fields: &[&str],
    span: SimpleSpan,
) -> Result<Part, Rich<'src, char>> {
    let range = span.start()..span.end();
    if name == "env" {
        return match fields {
            [env_name] => Ok(Part::Env {
                span: range,
                name: (*env_name).to_owned(),
            }),
            _ => Err(Rich::custom(span, "expected $env.NAME")),
        };
    }
    let mut expr = Expr::Var {
        span: range.clone(),
        name: name.to_owned(),
    };
    if fields.is_empty() {
        return Ok(Part::Var {
            span: range,
            name: name.to_owned(),
        });
    }
    for field in fields {
        let end = expr.span().end.saturating_add(1 + field.len());
        expr = Expr::Field {
            span: expr.span().start..end,
            base: Box::new(expr),
            field: (*field).to_owned(),
        };
    }
    Ok(Part::Group(Box::new(expr)))
}

fn env_expr<'src>() -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone {
    just("$env.")
        .ignore_then(text::ascii::ident())
        .map_with(|name: &str, extra| Expr::Env {
            span: span_range(extra),
            name: name.to_owned(),
        })
}

fn var_expr<'src>() -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone {
    just('$')
        .ignore_then(text::ascii::ident())
        .try_map(|name: &str, span: SimpleSpan| {
            if name == "env" {
                Err(Rich::custom(span, "expected $env.NAME"))
            } else {
                Ok(Expr::Var {
                    span: span.start()..span.end(),
                    name: name.to_owned(),
                })
            }
        })
}

fn bool_expr<'src>() -> impl Parser<'src, &'src str, Expr, Err<'src>> + Clone {
    choice((
        text::ascii::keyword("true").to(true),
        text::ascii::keyword("false").to(false),
    ))
    .map_with(|value, extra| Expr::Bool {
        span: span_range(extra),
        value,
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
        let script = parse("$name = \"hi $name and $env.USER\"\n").unwrap();
        assert_eq!(script.stmts.len(), 1);
    }

    #[test]
    fn rejects_empty_env_name() {
        let message = first_error("$name = $env.\n");
        assert!(
            message.contains("$env.NAME") || message.contains("identifier"),
            "{message}"
        );
        let message = first_error("$name = \"$env.\"\n");
        assert!(
            message.contains("$env.NAME") || message.contains("identifier"),
            "{message}"
        );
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
            ("exit \"no\"\n", "integer"),
            ("web.open browser=firefox\n", "chromium"),
            ("sleep\n", "duration"),
            ("kb.key\n", "missing key"),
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
