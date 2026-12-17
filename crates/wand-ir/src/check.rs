use std::collections::HashMap;

use wand_desktop::{parse_chord, parse_key};
use wand_syntax::{BinOp, Expr as AstExpr, Part as AstPart, Script, Stmt, StmtKind, UnaryOp};

use crate::Span;
use crate::error::CheckError;
use crate::op::{
    CodeExpr, Expr, KbType, MouseClick, MouseDrag, MouseMove, MouseScroll, Op, OpKind, Part,
    Program, WebClick, WebEval, WebFill, WebGoto, WebMove, WebOpen, WebPress, WebRead,
    WebScreenshot, WebSelect, WebType, WebWait, WinGuard,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ty {
    Int,
    Bool,
    Str,
    List,
    Map,
    Any,
}

pub fn lower(script: &Script) -> Result<Program, CheckError> {
    let mut env = HashMap::<String, Ty>::new();
    let ops = lower_stmts(&script.stmts, &mut env, false)?;
    Ok(Program { ops })
}

fn lower_stmts(
    stmts: &[Stmt],
    env: &mut HashMap<String, Ty>,
    in_loop: bool,
) -> Result<Vec<Op>, CheckError> {
    let mut ops = Vec::with_capacity(stmts.len());
    for stmt in stmts {
        let kind = lower_stmt(stmt, env, in_loop)?;
        ops.push(Op {
            span: stmt.span.clone(),
            kind,
        });
    }
    Ok(ops)
}

fn lower_stmt(
    stmt: &Stmt,
    env: &mut HashMap<String, Ty>,
    in_loop: bool,
) -> Result<OpKind, CheckError> {
    Ok(match &stmt.kind {
        StmtKind::Assign { name, expr } => {
            let ty = expr_ty(expr, env)?;
            let lowered = lower_expr(expr)?;
            env.insert(name.clone(), ty);
            OpKind::Assign {
                name: name.clone(),
                expr: lowered,
            }
        }
        StmtKind::Sleep { dur } => OpKind::Sleep { dur: *dur },
        StmtKind::Log { expr } => {
            let _ = expr_ty(expr, env)?;
            OpKind::Log {
                expr: lower_expr(expr)?,
            }
        }
        StmtKind::Exit { code } => OpKind::Exit {
            code: match code {
                wand_syntax::CodeExpr::Lit(value) => CodeExpr::Lit(*value),
                wand_syntax::CodeExpr::Var { span, name } => {
                    require_ty(name, span.clone(), Ty::Int, env)?;
                    CodeExpr::Var(name.clone())
                }
            },
        },
        StmtKind::WebOpen(open) => OpKind::WebOpen(WebOpen {
            browser: open.browser.clone(),
            headless: open.headless,
            profile: optional_text(open.profile.as_ref(), env)?,
            attach: optional_text(open.attach.as_ref(), env)?,
        }),
        StmtKind::WebClose => OpKind::WebClose,
        StmtKind::WebGoto(goto) => OpKind::WebGoto(WebGoto {
            url: text_expr(&goto.url, env)?,
            wait: goto.wait,
        }),
        StmtKind::WebClick(click) => OpKind::WebClick(WebClick {
            selector: text_expr(&click.selector, env)?,
            button: click.button,
            count: click.count,
            timeout: click.timeout,
        }),
        StmtKind::WebFill(fill) => OpKind::WebFill(WebFill {
            selector: text_expr(&fill.selector, env)?,
            text: text_expr(&fill.text, env)?,
            secret: fill.secret,
            timeout: fill.timeout,
        }),
        StmtKind::WebWait(wait) => OpKind::WebWait(WebWait {
            selector: text_expr(&wait.selector, env)?,
            state: wait.state,
            timeout: wait.timeout,
        }),
        StmtKind::WebRead(read) => {
            let selector = text_expr(&read.selector, env)?;
            env.insert(read.into.clone(), Ty::Str);
            OpKind::WebRead(WebRead {
                selector,
                attr: read.attr.clone(),
                into: read.into.clone(),
                timeout: read.timeout,
            })
        }
        StmtKind::WebSelect(select) => OpKind::WebSelect(WebSelect {
            selector: text_expr(&select.selector, env)?,
            value: text_expr(&select.value, env)?,
            by: select.by,
            timeout: select.timeout,
        }),
        StmtKind::WebType(typed) => OpKind::WebType(WebType {
            selector: text_expr(&typed.selector, env)?,
            text: text_expr(&typed.text, env)?,
            delay: typed.delay,
        }),
        StmtKind::WebPress(press) => {
            if press.key.contains('+') {
                parse_chord(&press.key)
                    .map_err(|err| CheckError::new(stmt.span.clone(), err.message))?;
            } else {
                parse_key(&press.key)
                    .map_err(|err| CheckError::new(stmt.span.clone(), err.message))?;
            }
            OpKind::WebPress(WebPress {
                key: press.key.clone(),
                selector: optional_text(press.selector.as_ref(), env)?,
            })
        }
        StmtKind::WebScreenshot(shot) => OpKind::WebScreenshot(WebScreenshot {
            path: text_expr(&shot.path, env)?,
            selector: optional_text(shot.selector.as_ref(), env)?,
        }),
        StmtKind::WebEval(eval) => {
            if let Some(name) = &eval.into {
                env.insert(name.clone(), Ty::Str);
            }
            OpKind::WebEval(WebEval {
                source: text_expr(&eval.source, env)?,
                into: eval.into.clone(),
            })
        }
        StmtKind::WebMove(mv) => OpKind::WebMove(WebMove {
            selector: text_expr(&mv.selector, env)?,
            human: mv.human,
            offset: match &mv.offset {
                Some((x, y)) => Some((number_expr(x, env)?, number_expr(y, env)?)),
                None => None,
            },
        }),
        StmtKind::WebBringToFront => OpKind::WebBringToFront,
        StmtKind::MouseMove(mv) => OpKind::MouseMove(MouseMove {
            x: number_expr(&mv.x, env)?,
            y: number_expr(&mv.y, env)?,
            relative: mv.relative,
            human: mv.human,
            dur: mv.dur,
        }),
        StmtKind::MouseDrag(drag) => OpKind::MouseDrag(MouseDrag {
            x1: number_expr(&drag.x1, env)?,
            y1: number_expr(&drag.y1, env)?,
            x2: number_expr(&drag.x2, env)?,
            y2: number_expr(&drag.y2, env)?,
            dur: drag.dur,
            human: drag.human,
        }),
        StmtKind::MouseScroll(scroll) => OpKind::MouseScroll(MouseScroll {
            dy: number_expr(&scroll.dy, env)?,
            dx: scroll
                .dx
                .as_ref()
                .map(|dx| number_expr(dx, env))
                .transpose()?,
        }),
        StmtKind::MouseClick(click) => OpKind::MouseClick(MouseClick {
            at: match &click.at {
                Some((x, y)) => Some((number_expr(x, env)?, number_expr(y, env)?)),
                None => None,
            },
            button: click.button,
            count: click.count,
        }),
        StmtKind::KbType(typed) => OpKind::KbType(KbType {
            text: text_expr(&typed.text, env)?,
            delay: typed.delay,
        }),
        StmtKind::KbKey { key } => {
            parse_key(key).map_err(|err| CheckError::new(stmt.span.clone(), err.message))?;
            OpKind::KbKey { key: key.clone() }
        }
        StmtKind::KbHotkey { combo } => {
            parse_chord(combo).map_err(|err| CheckError::new(stmt.span.clone(), err.message))?;
            OpKind::KbHotkey {
                combo: combo.clone(),
            }
        }
        StmtKind::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expect_ty(cond, env, Ty::Bool, "condition must be a bool")?;
            let mut then_env = env.clone();
            let then_ops = lower_stmts(then_body, &mut then_env, in_loop)?;
            let mut else_env = env.clone();
            let else_ops = lower_stmts(else_body, &mut else_env, in_loop)?;
            merge_envs(env, &then_env, &else_env, stmt.span.clone())?;
            OpKind::If {
                cond: lower_expr(cond)?,
                then_body: then_ops,
                else_body: else_ops,
            }
        }
        StmtKind::RepeatCount {
            count, index, body, ..
        } => {
            expect_ty(count, env, Ty::Int, "repeat count must be an integer")?;
            let mut body_env = env.clone();
            if let Some(name) = index {
                body_env.insert(name.clone(), Ty::Int);
            }
            let body_ops = lower_stmts(body, &mut body_env, true)?;
            adopt_new(env, &body_env);
            OpKind::RepeatCount {
                count: lower_expr(count)?,
                index: index.clone(),
                body: body_ops,
            }
        }
        StmtKind::RepeatWhile { cond, body, .. } => {
            expect_ty(cond, env, Ty::Bool, "condition must be a bool")?;
            let mut body_env = env.clone();
            let body_ops = lower_stmts(body, &mut body_env, true)?;
            adopt_new(env, &body_env);
            OpKind::RepeatWhile {
                cond: lower_expr(cond)?,
                body: body_ops,
            }
        }
        StmtKind::Break => {
            if !in_loop {
                return Err(CheckError::new(
                    stmt.span.clone(),
                    "break is outside a loop",
                ));
            }
            OpKind::Break
        }
        StmtKind::Include { .. } => {
            return Err(CheckError::new(
                stmt.span.clone(),
                "include could not be read",
            ));
        }
        StmtKind::Assert { cond, message } => {
            expect_ty(cond, env, Ty::Bool, "condition must be a bool")?;
            let message = match message {
                Some(message) => Some(text_expr(message, env)?),
                None => None,
            };
            OpKind::Assert {
                cond: lower_expr(cond)?,
                message,
            }
        }
        StmtKind::SaveText { path, text, append } => OpKind::SaveText {
            path: text_expr(path, env)?,
            text: text_expr(text, env)?,
            append: *append,
        },
        StmtKind::SaveCsv {
            path,
            row,
            header,
            append,
        } => {
            expect_ty(row, env, Ty::List, "csv row must be a list")?;
            if let Some(header) = header {
                expect_ty(header, env, Ty::List, "csv header must be a list")?;
            }
            OpKind::SaveCsv {
                path: text_expr(path, env)?,
                row: lower_expr(row)?,
                header: header.as_ref().map(lower_expr).transpose()?,
                append: *append,
            }
        }
        StmtKind::SaveJson {
            path,
            value,
            append,
        } => {
            let _ = expr_ty(value, env)?;
            OpKind::SaveJson {
                path: text_expr(path, env)?,
                value: lower_expr(value)?,
                append: *append,
            }
        }
        StmtKind::WinFind {
            title,
            class,
            pid,
            into,
        } => {
            let title = text_expr(title, env)?;
            let class = optional_text(class.as_ref(), env)?;
            let pid = match pid {
                Some(pid) => Some(number_expr(pid, env)?),
                None => None,
            };
            env.insert(into.clone(), Ty::Map);
            OpKind::WinFind {
                title,
                class,
                pid,
                into: into.clone(),
            }
        }
        StmtKind::WinActivate { target, timeout } => {
            let ty = expr_ty(target, env)?;
            if !matches!(ty, Ty::Str | Ty::Map | Ty::Any) {
                return Err(CheckError::new(
                    target.span(),
                    "window target must be a title or a window",
                ));
            }
            OpKind::WinActivate {
                target: lower_expr(target)?,
                timeout: *timeout,
            }
        }
        StmtKind::WinWait {
            title,
            class,
            timeout,
            into,
        } => {
            let title = text_expr(title, env)?;
            let class = optional_text(class.as_ref(), env)?;
            if let Some(name) = into {
                env.insert(name.clone(), Ty::Map);
            }
            OpKind::WinWait {
                title,
                class,
                timeout: *timeout,
                into: into.clone(),
            }
        }
        StmtKind::WinActive { into } => {
            env.insert(into.clone(), Ty::Map);
            OpKind::WinActive { into: into.clone() }
        }
        StmtKind::WinList { into } => {
            if let Some(name) = into {
                env.insert(name.clone(), Ty::List);
            }
            OpKind::WinList { into: into.clone() }
        }
        StmtKind::WinClose { target } => {
            expect_window(target, env)?;
            OpKind::WinClose {
                target: lower_expr(target)?,
            }
        }
        StmtKind::WinMinimize { target } => {
            expect_window(target, env)?;
            OpKind::WinMinimize {
                target: lower_expr(target)?,
            }
        }
        StmtKind::WinGuard(guard) => {
            expect_window(&guard.target, env)?;
            OpKind::WinGuard(WinGuard {
                target: lower_expr(&guard.target)?,
                mode: match guard.mode {
                    wand_syntax::GuardMode::Refocus => crate::GuardMode::Refocus,
                    wand_syntax::GuardMode::Pause => crate::GuardMode::Pause,
                    wand_syntax::GuardMode::Fail => crate::GuardMode::Fail,
                },
                timeout: guard.timeout,
            })
        }
        StmtKind::WinGuardOff => OpKind::WinGuardOff,
    })
}

fn expect_window(target: &AstExpr, env: &mut HashMap<String, Ty>) -> Result<(), CheckError> {
    let ty = expr_ty(target, env)?;
    if !matches!(ty, Ty::Str | Ty::Map | Ty::Any) {
        return Err(CheckError::new(
            target.span(),
            "window target must be a title or a window",
        ));
    }
    Ok(())
}

fn merge_envs(
    env: &mut HashMap<String, Ty>,
    then_env: &HashMap<String, Ty>,
    else_env: &HashMap<String, Ty>,
    span: Span,
) -> Result<(), CheckError> {
    let mut names: Vec<_> = then_env.keys().chain(else_env.keys()).collect();
    names.sort();
    names.dedup();
    for name in names {
        if env.contains_key(name)
            && then_env.get(name) == env.get(name)
            && else_env.get(name) == env.get(name)
        {
            continue;
        }
        match (then_env.get(name), else_env.get(name)) {
            (Some(left), Some(right)) if left == right => {
                env.insert(name.clone(), *left);
            }
            (Some(left), Some(right)) if *left != *right => {
                return Err(CheckError::new(
                    span,
                    format!("${name} has different types in the if branches"),
                ));
            }
            (Some(ty), None) | (None, Some(ty)) => {
                env.insert(name.clone(), *ty);
            }
            _ => {}
        }
    }
    Ok(())
}

fn adopt_new(env: &mut HashMap<String, Ty>, body: &HashMap<String, Ty>) {
    for (name, ty) in body {
        env.insert(name.clone(), *ty);
    }
}

fn optional_text(
    expr: Option<&AstExpr>,
    env: &HashMap<String, Ty>,
) -> Result<Option<Expr>, CheckError> {
    expr.map(|expr| text_expr(expr, env)).transpose()
}

fn text_expr(expr: &AstExpr, env: &HashMap<String, Ty>) -> Result<Expr, CheckError> {
    let ty = expr_ty(expr, env)?;
    if matches!(ty, Ty::Int | Ty::Bool | Ty::Str | Ty::Any) {
        lower_expr(expr)
    } else {
        Err(CheckError::new(expr.span(), "expected text"))
    }
}

fn number_expr(expr: &AstExpr, env: &HashMap<String, Ty>) -> Result<Expr, CheckError> {
    expect_ty(
        expr,
        env,
        Ty::Int,
        "non-integer value used where a number is required",
    )?;
    lower_expr(expr)
}

fn expect_ty(
    expr: &AstExpr,
    env: &HashMap<String, Ty>,
    expected: Ty,
    message: &str,
) -> Result<(), CheckError> {
    let ty = expr_ty(expr, env)?;
    if ty == expected || ty == Ty::Any {
        Ok(())
    } else {
        Err(CheckError::new(expr.span(), message))
    }
}

fn require_ty(
    name: &str,
    span: Span,
    expected: Ty,
    env: &HashMap<String, Ty>,
) -> Result<(), CheckError> {
    match env.get(name) {
        None => Err(CheckError::new(span, format!("unknown variable ${name}"))),
        Some(ty) if *ty == expected || *ty == Ty::Any => Ok(()),
        Some(_) => Err(CheckError::new(
            span,
            "non-integer value used where a number is required",
        )),
    }
}

fn expr_ty(expr: &AstExpr, env: &HashMap<String, Ty>) -> Result<Ty, CheckError> {
    match expr {
        AstExpr::Int { .. } => Ok(Ty::Int),
        AstExpr::Bool { .. } => Ok(Ty::Bool),
        AstExpr::String { parts, .. } => {
            for part in parts {
                match part {
                    AstPart::Lit(_) => {}
                    AstPart::Var { span, name } => {
                        known(name, span.clone(), env)?;
                    }
                    AstPart::Env { name, span } if name.is_empty() => {
                        return Err(CheckError::new(span.clone(), "expected $env.NAME"));
                    }
                    AstPart::Env { .. } => {}
                    AstPart::Group(inner) => {
                        let _ = expr_ty(inner, env)?;
                    }
                }
            }
            Ok(Ty::Str)
        }
        AstExpr::Var { name, span } => known(name, span.clone(), env),
        AstExpr::Env { name, span } => {
            if name.is_empty() {
                Err(CheckError::new(span.clone(), "expected $env.NAME"))
            } else {
                Ok(Ty::Str)
            }
        }
        AstExpr::List { items, .. } => {
            for item in items {
                let _ = expr_ty(item, env)?;
            }
            Ok(Ty::List)
        }
        AstExpr::Map { entries, .. } => {
            for (_, value) in entries {
                let _ = expr_ty(value, env)?;
            }
            Ok(Ty::Map)
        }
        AstExpr::Now { .. } => Ok(Ty::Str),
        AstExpr::Field { base, field, .. } => {
            let base_ty = expr_ty(base, env)?;
            if !matches!(base_ty, Ty::Map | Ty::Any) {
                return Err(CheckError::new(base.span(), "field access needs a map"));
            }
            Ok(match field.as_str() {
                "title" | "class" | "handle" => Ty::Str,
                "pid" => Ty::Int,
                _ => Ty::Any,
            })
        }
        AstExpr::Unary { op, expr, .. } => {
            let ty = expr_ty(expr, env)?;
            match op {
                UnaryOp::Not => {
                    if matches!(ty, Ty::Bool | Ty::Any) {
                        Ok(Ty::Bool)
                    } else {
                        Err(CheckError::new(expr.span(), "not expects a bool"))
                    }
                }
            }
        }
        AstExpr::Binary {
            op, left, right, ..
        } => binary_ty(*op, left, right, env),
    }
}

fn binary_ty(
    op: BinOp,
    left: &AstExpr,
    right: &AstExpr,
    env: &HashMap<String, Ty>,
) -> Result<Ty, CheckError> {
    let left_ty = expr_ty(left, env)?;
    let right_ty = expr_ty(right, env)?;
    let numeric = matches!(left_ty, Ty::Int | Ty::Any) && matches!(right_ty, Ty::Int | Ty::Any);
    match op {
        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
            if numeric {
                Ok(Ty::Int)
            } else {
                Err(CheckError::new(
                    left.span().start..right.span().end,
                    "arithmetic needs integers",
                ))
            }
        }
        BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => {
            if numeric {
                Ok(Ty::Bool)
            } else {
                Err(CheckError::new(
                    left.span().start..right.span().end,
                    "comparison needs integers",
                ))
            }
        }
        BinOp::Eq | BinOp::Ne => {
            if left_ty == Ty::Any || right_ty == Ty::Any || left_ty == right_ty {
                Ok(Ty::Bool)
            } else {
                Err(CheckError::new(
                    left.span().start..right.span().end,
                    "cannot compare different types",
                ))
            }
        }
        BinOp::And | BinOp::Or => {
            if matches!(left_ty, Ty::Bool | Ty::Any) && matches!(right_ty, Ty::Bool | Ty::Any) {
                Ok(Ty::Bool)
            } else {
                Err(CheckError::new(
                    left.span().start..right.span().end,
                    "and and or expect bools",
                ))
            }
        }
    }
}

fn known(name: &str, span: Span, env: &HashMap<String, Ty>) -> Result<Ty, CheckError> {
    env.get(name)
        .copied()
        .ok_or_else(|| CheckError::new(span, format!("unknown variable ${name}")))
}

fn lower_expr(expr: &AstExpr) -> Result<Expr, CheckError> {
    Ok(match expr {
        AstExpr::Int { value, .. } => Expr::Int(*value),
        AstExpr::Bool { value, .. } => Expr::Bool(*value),
        AstExpr::Var { name, .. } => Expr::Var(name.clone()),
        AstExpr::Env { name, .. } => Expr::Env(name.clone()),
        AstExpr::String { parts, .. } => {
            let mut lowered = Vec::with_capacity(parts.len());
            for part in parts {
                lowered.push(match part {
                    AstPart::Lit(text) => Part::Lit(text.clone()),
                    AstPart::Var { name, .. } => Part::Var(name.clone()),
                    AstPart::Env { name, .. } => Part::Env(name.clone()),
                    AstPart::Group(inner) => Part::Group(Box::new(lower_expr(inner)?)),
                });
            }
            Expr::String(lowered)
        }
        AstExpr::List { items, .. } => {
            let mut lowered = Vec::with_capacity(items.len());
            for item in items {
                lowered.push(lower_expr(item)?);
            }
            Expr::List(lowered)
        }
        AstExpr::Map { entries, .. } => {
            let mut lowered = Vec::with_capacity(entries.len());
            for (key, value) in entries {
                lowered.push((key.clone(), lower_expr(value)?));
            }
            Expr::Map(lowered)
        }
        AstExpr::Now { .. } => Expr::Now,
        AstExpr::Field { base, field, .. } => Expr::Field {
            base: Box::new(lower_expr(base)?),
            field: field.clone(),
        },
        AstExpr::Unary { op, expr, .. } => Expr::Unary {
            op: *op,
            expr: Box::new(lower_expr(expr)?),
        },
        AstExpr::Binary {
            op, left, right, ..
        } => Expr::Binary {
            op: *op,
            left: Box::new(lower_expr(left)?),
            right: Box::new(lower_expr(right)?),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wand_syntax::parse;

    fn program(source: &str) -> Result<Program, CheckError> {
        lower(&parse(source).expect("syntax"))
    }

    #[test]
    fn unknown_variable_and_non_integer() {
        let err = program("$name = \"hi\"\nexit $name\n").unwrap_err();
        assert!(err.message.contains("non-integer"));
        let err = program("log $missing\n").unwrap_err();
        assert!(err.message.contains("unknown variable"));
    }

    #[test]
    fn read_binds_a_string_for_later_use() {
        let program = program("web.read \"h1\" into $title\nlog $title\n").unwrap();
        assert!(program.needs_browser());
        assert!(!program.needs_desktop());
    }

    #[test]
    fn mouse_coordinate_from_an_integer_variable() {
        let program = program("$x = 10\nmouse.move $x 20\n").unwrap();
        assert!(program.needs_desktop());
    }

    #[test]
    fn arithmetic_comparison_and_branches() {
        let checked = program(
            "$n = 1 + 2 * 3\nif $n > 3 and not false\n  $label = \"ok\"\nelse\n  exit 1\nend\nlog $label\n",
        )
        .unwrap();
        assert!(!checked.needs_windows());
        let err = program("if 1\n  log \"x\"\nend\n").unwrap_err();
        assert!(err.message.contains("bool"));
        let err = program("break\n").unwrap_err();
        assert!(err.message.contains("outside a loop"));
    }

    #[test]
    fn csv_row_must_be_a_list() {
        let err = program("save.csv \"out.csv\" \"nope\"\n").unwrap_err();
        assert!(err.message.contains("list"));
        program("save.csv \"out.csv\" [\"a\", now()] header=[\"h\"] append\n").unwrap();
    }
}
