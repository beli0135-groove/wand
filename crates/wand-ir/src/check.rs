use std::collections::HashMap;

use wand_desktop::{parse_chord, parse_key};
use wand_syntax::{
    BinOp, Expr as AstExpr, Part as AstPart, Script, Stmt, StmtKind, UnaryOp, is_builtin,
};

use crate::Span;
use crate::error::CheckError;
use crate::op::{
    CodeExpr, Expr, Function, HttpReq, KbType, MouseButton, MouseClick, MouseDrag, MouseMove,
    MouseScroll, Op, OpKind, Param, Part, Program, WebClick, WebEval, WebFill, WebGoto, WebMove,
    WebOpen, WebPress, WebRead, WebScreenshot, WebSelect, WebTab, WebType, WebWait, WinGuard,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ty {
    Int,
    Bool,
    Str,
    List,
    Map,
    Null,
    Any,
}

struct Sigs {
    params: HashMap<String, Vec<Param>>,
}

pub fn lower(script: &Script) -> Result<Program, CheckError> {
    let mut sigs = Sigs {
        params: HashMap::new(),
    };
    for stmt in &script.stmts {
        if let StmtKind::Fn { name, params, .. } = &stmt.kind {
            register_fn(stmt.span.clone(), name, params, &mut sigs)?;
        }
    }
    let mut env = HashMap::<String, Ty>::new();
    let mut locals = Vec::new();
    let mut ops = Vec::new();
    let mut functions = Vec::new();
    for stmt in &script.stmts {
        match &stmt.kind {
            StmtKind::Local { name, expr } => {
                let ty = match expr {
                    Some(expr) => expr_ty(expr, &env, &sigs)?,
                    None => Ty::Null,
                };
                let lowered = expr.as_ref().map(lower_expr).transpose()?;
                env.insert(name.clone(), ty);
                locals.push(Op {
                    span: stmt.span.clone(),
                    kind: OpKind::Local {
                        name: name.clone(),
                        expr: lowered,
                    },
                });
            }
            StmtKind::Fn {
                name, params, body, ..
            } => {
                let mut fn_env = env.clone();
                for param in params {
                    fn_env.insert(param.name.clone(), Ty::Any);
                }
                let mut returns = None;
                let body = lower_stmts(body, &mut fn_env, false, true, &sigs, &mut returns)?;
                let _ = returns;
                functions.push(Function {
                    span: stmt.span.clone(),
                    name: name.clone(),
                    params: sigs.params[name].clone(),
                    body,
                });
                let _ = params;
            }
            _ => {
                let kind = lower_stmt(stmt, &mut env, false, false, &sigs, &mut None)?;
                ops.push(Op {
                    span: stmt.span.clone(),
                    kind,
                });
            }
        }
    }
    locals.append(&mut ops);
    Ok(Program {
        ops: locals,
        functions,
    })
}

fn register_fn(
    span: Span,
    name: &str,
    params: &[wand_syntax::Param],
    sigs: &mut Sigs,
) -> Result<(), CheckError> {
    if is_builtin(name)
        || wand_syntax::is_builtin_fn(name)
        || matches!(name, "true" | "false" | "null" | "now")
    {
        return Err(CheckError::new(
            span,
            format!("{name} is not a function name"),
        ));
    }
    if sigs.params.contains_key(name) {
        return Err(CheckError::new(
            span,
            format!("function {name} is already defined"),
        ));
    }
    let mut seen = HashMap::<String, ()>::new();
    let mut lowered = Vec::new();
    for param in params {
        if seen.insert(param.name.clone(), ()).is_some() {
            return Err(CheckError::new(
                span.clone(),
                format!("parameter ${} is repeated", param.name),
            ));
        }
        if let Some(default) = &param.default {
            require_literal(default)?;
        }
        let default = param.default.as_ref().map(lower_expr).transpose()?;
        lowered.push(Param {
            name: param.name.clone(),
            by_ref: param.by_ref,
            optional: param.optional,
            default,
        });
    }
    sigs.params.insert(name.to_owned(), lowered);
    Ok(())
}

fn require_literal(expr: &AstExpr) -> Result<(), CheckError> {
    let ok = match expr {
        AstExpr::Int { .. } | AstExpr::Bool { .. } | AstExpr::Null { .. } => true,
        AstExpr::String { parts, .. } => parts.iter().all(|part| matches!(part, AstPart::Lit(_))),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(CheckError::new(expr.span(), "default must be a literal"))
    }
}

fn lower_stmts(
    stmts: &[Stmt],
    env: &mut HashMap<String, Ty>,
    in_loop: bool,
    in_fn: bool,
    sigs: &Sigs,
    returns: &mut Option<Ty>,
) -> Result<Vec<Op>, CheckError> {
    let mut ops = Vec::with_capacity(stmts.len());
    for stmt in stmts {
        let kind = lower_stmt(stmt, env, in_loop, in_fn, sigs, returns)?;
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
    in_fn: bool,
    sigs: &Sigs,
    returns: &mut Option<Ty>,
) -> Result<OpKind, CheckError> {
    Ok(match &stmt.kind {
        StmtKind::Assign { name, expr } => {
            let ty = expr_ty(expr, env, sigs)?;
            let lowered = lower_expr(expr)?;
            env.insert(name.clone(), ty);
            OpKind::Assign {
                name: name.clone(),
                expr: lowered,
            }
        }
        StmtKind::Sleep { dur } => OpKind::Sleep { dur: *dur },
        StmtKind::Log { expr, file } => {
            let _ = expr_ty(expr, env, sigs)?;
            let file = file
                .as_ref()
                .map(|expr| text_expr(expr, env, sigs))
                .transpose()?;
            OpKind::Log {
                expr: lower_expr(expr)?,
                file,
            }
        }
        StmtKind::Print { expr } => {
            let _ = expr_ty(expr, env, sigs)?;
            OpKind::Print {
                expr: lower_expr(expr)?,
            }
        }
        StmtKind::Input { prompt, into } => {
            let prompt = text_expr(prompt, env, sigs)?;
            env.insert(into.clone(), Ty::Any);
            OpKind::Input {
                prompt,
                into: into.clone(),
            }
        }
        StmtKind::Printf { format, args } => {
            check_printf(format, args, env, sigs)?;
            OpKind::Printf {
                format: text_expr(format, env, sigs)?,
                args: args.iter().map(lower_expr).collect::<Result<Vec<_>, _>>()?,
            }
        }
        StmtKind::Local { .. } => {
            return Err(CheckError::new(
                stmt.span.clone(),
                "local must appear before functions",
            ));
        }
        StmtKind::Return { expr } => {
            if !in_fn {
                return Err(CheckError::new(
                    stmt.span.clone(),
                    "return is outside a function",
                ));
            }
            let ty = expr_ty(expr, env, sigs)?;
            match returns {
                None => *returns = Some(ty),
                Some(prev) if *prev == ty || *prev == Ty::Any || ty == Ty::Any => {
                    if *prev == Ty::Any {
                        *returns = Some(ty);
                    }
                }
                Some(_) => {
                    return Err(CheckError::new(stmt.span.clone(), "return types differ"));
                }
            }
            OpKind::Return {
                expr: lower_expr(expr)?,
            }
        }
        StmtKind::Call { name, args } => {
            let lowered = call_args(name, args, stmt.span.clone(), env, sigs)?;
            OpKind::Call {
                name: name.clone(),
                args: lowered,
            }
        }
        StmtKind::Import { .. } => {
            return Err(CheckError::new(
                stmt.span.clone(),
                "import must be at the top level",
            ));
        }
        StmtKind::Fn { .. } => {
            return Err(CheckError::new(
                stmt.span.clone(),
                "fn must be at the top level",
            ));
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
            profile: optional_text(open.profile.as_ref(), env, sigs)?,
            attach: optional_text(open.attach.as_ref(), env, sigs)?,
        }),
        StmtKind::WebClose => OpKind::WebClose,
        StmtKind::WebGoto(goto) => OpKind::WebGoto(WebGoto {
            url: text_expr(&goto.url, env, sigs)?,
            wait: goto.wait,
        }),
        StmtKind::WebClick(click) => OpKind::WebClick(WebClick {
            selector: text_expr(&click.selector, env, sigs)?,
            button: click.button,
            count: click.count,
            timeout: click.timeout,
        }),
        StmtKind::WebFill(fill) => OpKind::WebFill(WebFill {
            selector: text_expr(&fill.selector, env, sigs)?,
            text: text_expr(&fill.text, env, sigs)?,
            secret: fill.secret,
            timeout: fill.timeout,
        }),
        StmtKind::WebWait(wait) => OpKind::WebWait(WebWait {
            selector: text_expr(&wait.selector, env, sigs)?,
            state: wait.state,
            timeout: wait.timeout,
        }),
        StmtKind::WebRead(read) => {
            let selector = text_expr(&read.selector, env, sigs)?;
            env.insert(read.into.clone(), Ty::Str);
            OpKind::WebRead(WebRead {
                selector,
                attr: read.attr.clone(),
                into: read.into.clone(),
                timeout: read.timeout,
            })
        }
        StmtKind::WebSelect(select) => OpKind::WebSelect(WebSelect {
            selector: text_expr(&select.selector, env, sigs)?,
            value: text_expr(&select.value, env, sigs)?,
            by: select.by,
            timeout: select.timeout,
        }),
        StmtKind::WebType(typed) => OpKind::WebType(WebType {
            selector: text_expr(&typed.selector, env, sigs)?,
            text: text_expr(&typed.text, env, sigs)?,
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
                selector: optional_text(press.selector.as_ref(), env, sigs)?,
            })
        }
        StmtKind::WebScreenshot(shot) => OpKind::WebScreenshot(WebScreenshot {
            path: text_expr(&shot.path, env, sigs)?,
            selector: optional_text(shot.selector.as_ref(), env, sigs)?,
        }),
        StmtKind::WebEval(eval) => {
            if let Some(name) = &eval.into {
                env.insert(name.clone(), if eval.json { Ty::Any } else { Ty::Str });
            }
            OpKind::WebEval(WebEval {
                source: text_expr(&eval.source, env, sigs)?,
                into: eval.into.clone(),
                json: eval.json,
            })
        }
        StmtKind::WebMove(mv) => OpKind::WebMove(WebMove {
            selector: text_expr(&mv.selector, env, sigs)?,
            human: mv.human,
            offset: match &mv.offset {
                Some((x, y)) => Some((number_expr(x, env, sigs)?, number_expr(y, env, sigs)?)),
                None => None,
            },
        }),
        StmtKind::WebBringToFront => OpKind::WebBringToFront,
        StmtKind::WebTabs { into } => {
            env.insert(into.clone(), Ty::List);
            OpKind::WebTabs { into: into.clone() }
        }
        StmtKind::WebTab(tab) => OpKind::WebTab(match tab {
            wand_syntax::WebTab::Index(index) => WebTab::Index(number_expr(index, env, sigs)?),
            wand_syntax::WebTab::Title(title) => WebTab::Title(text_expr(title, env, sigs)?),
            wand_syntax::WebTab::Url(url) => WebTab::Url(text_expr(url, env, sigs)?),
            wand_syntax::WebTab::New(url) => WebTab::New(text_expr(url, env, sigs)?),
            wand_syntax::WebTab::Close => WebTab::Close,
        }),
        StmtKind::WebFrame { main, selector } => OpKind::WebFrame {
            main: *main,
            selector: optional_text(selector.as_ref(), env, sigs)?,
        },
        StmtKind::WebDialog { accept, prompt } => OpKind::WebDialog {
            accept: *accept,
            prompt: optional_text(prompt.as_ref(), env, sigs)?,
        },
        StmtKind::WebUpload { selector, paths } => OpKind::WebUpload {
            selector: text_expr(selector, env, sigs)?,
            paths: paths
                .iter()
                .map(|path| text_expr(path, env, sigs))
                .collect::<Result<Vec<_>, _>>()?,
        },
        StmtKind::WebDownload { dir, timeout, into } => {
            env.insert(into.clone(), Ty::Str);
            OpKind::WebDownload {
                dir: optional_text(dir.as_ref(), env, sigs)?,
                timeout: *timeout,
                into: into.clone(),
            }
        }
        StmtKind::MouseMove(mv) => OpKind::MouseMove(MouseMove {
            x: number_expr(&mv.x, env, sigs)?,
            y: number_expr(&mv.y, env, sigs)?,
            relative: mv.relative,
            human: mv.human,
            dur: mv.dur,
        }),
        StmtKind::MouseDrag(drag) => OpKind::MouseDrag(MouseDrag {
            x1: number_expr(&drag.x1, env, sigs)?,
            y1: number_expr(&drag.y1, env, sigs)?,
            x2: number_expr(&drag.x2, env, sigs)?,
            y2: number_expr(&drag.y2, env, sigs)?,
            dur: drag.dur,
            human: drag.human,
        }),
        StmtKind::MouseScroll(scroll) => OpKind::MouseScroll(MouseScroll {
            dy: number_expr(&scroll.dy, env, sigs)?,
            dx: scroll
                .dx
                .as_ref()
                .map(|dx| number_expr(dx, env, sigs))
                .transpose()?,
        }),
        StmtKind::MouseClick(click) => OpKind::MouseClick(MouseClick {
            at: match &click.at {
                Some((x, y)) => Some((number_expr(x, env, sigs)?, number_expr(y, env, sigs)?)),
                None => None,
            },
            button: click.button,
            count: click.count,
        }),
        StmtKind::MouseDown(hold) => OpKind::MouseDown(MouseButton {
            button: hold.button,
        }),
        StmtKind::MouseUp(hold) => OpKind::MouseUp(MouseButton {
            button: hold.button,
        }),
        StmtKind::Shell {
            lines,
            into,
            status,
            ..
        } => {
            let mut lowered = Vec::with_capacity(lines.len());
            for line in lines {
                check_parts(line, env, sigs)?;
                lowered.push(lower_parts(line)?);
            }
            if let Some(name) = into {
                env.insert(name.clone(), Ty::Str);
            }
            if let Some(name) = status {
                env.insert(name.clone(), Ty::Int);
            }
            OpKind::Shell {
                lines: lowered,
                into: into.clone(),
                status: status.clone(),
            }
        }
        StmtKind::KbType(typed) => OpKind::KbType(KbType {
            text: text_expr(&typed.text, env, sigs)?,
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
            expect_ty(cond, env, sigs, Ty::Bool, "condition must be a bool")?;
            let mut then_env = env.clone();
            let then_ops = lower_stmts(then_body, &mut then_env, in_loop, in_fn, sigs, returns)?;
            let mut else_env = env.clone();
            let else_ops = lower_stmts(else_body, &mut else_env, in_loop, in_fn, sigs, returns)?;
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
            expect_ty(count, env, sigs, Ty::Int, "repeat count must be an integer")?;
            let mut body_env = env.clone();
            if let Some(name) = index {
                body_env.insert(name.clone(), Ty::Int);
            }
            let body_ops = lower_stmts(body, &mut body_env, true, in_fn, sigs, returns)?;
            adopt_new(env, &body_env);
            OpKind::RepeatCount {
                count: lower_expr(count)?,
                index: index.clone(),
                body: body_ops,
            }
        }
        StmtKind::RepeatWhile { cond, body, .. } => {
            expect_ty(cond, env, sigs, Ty::Bool, "condition must be a bool")?;
            let mut body_env = env.clone();
            let body_ops = lower_stmts(body, &mut body_env, true, in_fn, sigs, returns)?;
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
            expect_ty(cond, env, sigs, Ty::Bool, "condition must be a bool")?;
            let message = match message {
                Some(message) => Some(text_expr(message, env, sigs)?),
                None => None,
            };
            OpKind::Assert {
                cond: lower_expr(cond)?,
                message,
            }
        }
        StmtKind::SaveText { path, text, append } => OpKind::SaveText {
            path: text_expr(path, env, sigs)?,
            text: text_expr(text, env, sigs)?,
            append: *append,
        },
        StmtKind::SaveCsv {
            path,
            row,
            header,
            append,
        } => {
            expect_ty(row, env, sigs, Ty::List, "csv row must be a list")?;
            if let Some(header) = header {
                expect_ty(header, env, sigs, Ty::List, "csv header must be a list")?;
            }
            OpKind::SaveCsv {
                path: text_expr(path, env, sigs)?,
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
            let _ = expr_ty(value, env, sigs)?;
            OpKind::SaveJson {
                path: text_expr(path, env, sigs)?,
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
            let title = text_expr(title, env, sigs)?;
            let class = optional_text(class.as_ref(), env, sigs)?;
            let pid = match pid {
                Some(pid) => Some(number_expr(pid, env, sigs)?),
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
            let ty = expr_ty(target, env, sigs)?;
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
            let title = text_expr(title, env, sigs)?;
            let class = optional_text(class.as_ref(), env, sigs)?;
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
            expect_window(target, env, sigs)?;
            OpKind::WinClose {
                target: lower_expr(target)?,
            }
        }
        StmtKind::WinMinimize { target } => {
            expect_window(target, env, sigs)?;
            OpKind::WinMinimize {
                target: lower_expr(target)?,
            }
        }
        StmtKind::WinMove { target, x, y } => {
            expect_window(target, env, sigs)?;
            OpKind::WinMove {
                target: lower_expr(target)?,
                x: number_expr(x, env, sigs)?,
                y: number_expr(y, env, sigs)?,
            }
        }
        StmtKind::WinResize { target, w, h } => {
            expect_window(target, env, sigs)?;
            OpKind::WinResize {
                target: lower_expr(target)?,
                w: number_expr(w, env, sigs)?,
                h: number_expr(h, env, sigs)?,
            }
        }
        StmtKind::WinMaximize { target, on } => {
            expect_window(target, env, sigs)?;
            OpKind::WinMaximize {
                target: lower_expr(target)?,
                on: *on,
            }
        }
        StmtKind::WinWorkspace { target, workspace } => {
            expect_window(target, env, sigs)?;
            OpKind::WinWorkspace {
                target: lower_expr(target)?,
                workspace: text_expr(workspace, env, sigs)?,
            }
        }
        StmtKind::ScreenShot { path, region } => OpKind::ScreenShot {
            path: text_expr(path, env, sigs)?,
            region: lower_region(region, env, sigs)?,
        },
        StmtKind::ScreenPixel { x, y, into } => {
            env.insert(into.clone(), Ty::Str);
            OpKind::ScreenPixel {
                x: number_expr(x, env, sigs)?,
                y: number_expr(y, env, sigs)?,
                into: into.clone(),
            }
        }
        StmtKind::ScreenFind {
            path,
            region,
            threshold,
            timeout,
            exact,
            into,
        } => {
            env.insert(into.clone(), Ty::Any);
            OpKind::ScreenFind {
                path: text_expr(path, env, sigs)?,
                region: lower_region(region, env, sigs)?,
                threshold: *threshold,
                timeout: *timeout,
                exact: *exact,
                into: into.clone(),
            }
        }
        StmtKind::UiFind {
            name,
            role,
            app,
            index,
            exact,
            into,
        } => {
            env.insert(into.clone(), Ty::Any);
            OpKind::UiFind {
                name: text_expr(name, env, sigs)?,
                role: optional_text(role.as_ref(), env, sigs)?,
                app: optional_text(app.as_ref(), env, sigs)?,
                index: optional_number(index.as_ref(), env, sigs)?,
                exact: *exact,
                into: into.clone(),
            }
        }
        StmtKind::UiExists {
            name,
            role,
            app,
            index,
            exact,
            into,
        } => {
            env.insert(into.clone(), Ty::Bool);
            OpKind::UiExists {
                name: text_expr(name, env, sigs)?,
                role: optional_text(role.as_ref(), env, sigs)?,
                app: optional_text(app.as_ref(), env, sigs)?,
                index: optional_number(index.as_ref(), env, sigs)?,
                exact: *exact,
                into: into.clone(),
            }
        }
        StmtKind::UiWait {
            name,
            role,
            app,
            index,
            exact,
            timeout,
            into,
        } => {
            env.insert(into.clone(), Ty::Any);
            OpKind::UiWait {
                name: text_expr(name, env, sigs)?,
                role: optional_text(role.as_ref(), env, sigs)?,
                app: optional_text(app.as_ref(), env, sigs)?,
                index: optional_number(index.as_ref(), env, sigs)?,
                exact: *exact,
                timeout: *timeout,
                into: into.clone(),
            }
        }
        StmtKind::UiClick {
            target,
            role,
            app,
            index,
            exact,
            via,
        } => OpKind::UiClick {
            target: lower_expr(target)?,
            role: optional_text(role.as_ref(), env, sigs)?,
            app: optional_text(app.as_ref(), env, sigs)?,
            index: optional_number(index.as_ref(), env, sigs)?,
            exact: *exact,
            via: *via,
        },
        StmtKind::UiType {
            name,
            text,
            role,
            app,
            index,
            exact,
        } => OpKind::UiType {
            name: text_expr(name, env, sigs)?,
            text: text_expr(text, env, sigs)?,
            role: optional_text(role.as_ref(), env, sigs)?,
            app: optional_text(app.as_ref(), env, sigs)?,
            index: optional_number(index.as_ref(), env, sigs)?,
            exact: *exact,
        },
        StmtKind::UiRead {
            name,
            role,
            app,
            index,
            exact,
            into,
        } => {
            env.insert(into.clone(), Ty::Str);
            OpKind::UiRead {
                name: text_expr(name, env, sigs)?,
                role: optional_text(role.as_ref(), env, sigs)?,
                app: optional_text(app.as_ref(), env, sigs)?,
                index: optional_number(index.as_ref(), env, sigs)?,
                exact: *exact,
                into: into.clone(),
            }
        }
        StmtKind::UiList { app, into } => {
            env.insert(into.clone(), Ty::List);
            OpKind::UiList {
                app: optional_text(app.as_ref(), env, sigs)?,
                into: into.clone(),
            }
        }
        StmtKind::WinGuard(guard) => {
            expect_window(&guard.target, env, sigs)?;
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
        StmtKind::ReadText { path, into } => {
            env.insert(into.clone(), Ty::Str);
            OpKind::ReadText {
                path: text_expr(path, env, sigs)?,
                into: into.clone(),
            }
        }
        StmtKind::ReadLines { path, into } => {
            env.insert(into.clone(), Ty::List);
            OpKind::ReadLines {
                path: text_expr(path, env, sigs)?,
                into: into.clone(),
            }
        }
        StmtKind::ReadJson {
            path,
            into,
            floats_error,
        } => {
            env.insert(into.clone(), Ty::Any);
            OpKind::ReadJson {
                path: text_expr(path, env, sigs)?,
                into: into.clone(),
                floats_error: *floats_error,
            }
        }
        StmtKind::ReadCsv {
            path,
            into,
            header,
            delimiter,
        } => {
            env.insert(into.clone(), Ty::List);
            OpKind::ReadCsv {
                path: text_expr(path, env, sigs)?,
                into: into.clone(),
                header: *header,
                delimiter: *delimiter,
            }
        }
        StmtKind::ParseJson {
            text,
            into,
            floats_error,
        } => {
            env.insert(into.clone(), Ty::Any);
            OpKind::ParseJson {
                text: text_expr(text, env, sigs)?,
                into: into.clone(),
                floats_error: *floats_error,
            }
        }
        StmtKind::Append { list, value } => {
            let ty = known(list, stmt.span.clone(), env)?;
            if !matches!(ty, Ty::List | Ty::Any) {
                return Err(CheckError::new(stmt.span.clone(), "append needs a list"));
            }
            let _ = expr_ty(value, env, sigs)?;
            OpKind::Append {
                list: list.clone(),
                value: lower_expr(value)?,
            }
        }
        StmtKind::WinExists { title, class, into } => {
            env.insert(into.clone(), Ty::Bool);
            OpKind::WinExists {
                title: text_expr(title, env, sigs)?,
                class: optional_text(class.as_ref(), env, sigs)?,
                into: into.clone(),
            }
        }
        StmtKind::WebExists {
            selector,
            state,
            timeout,
            into,
        } => {
            env.insert(into.clone(), Ty::Bool);
            OpKind::WebExists {
                selector: text_expr(selector, env, sigs)?,
                state: *state,
                timeout: *timeout,
                into: into.clone(),
            }
        }
        StmtKind::For {
            first,
            second,
            iterable,
            body,
            ..
        } => {
            let ty = expr_ty(iterable, env, sigs)?;
            if second.is_some() {
                if !matches!(ty, Ty::List | Ty::Map | Ty::Any) {
                    return Err(CheckError::new(
                        iterable.span(),
                        "for needs a list or a map",
                    ));
                }
            } else if !matches!(ty, Ty::List | Ty::Any) {
                return Err(CheckError::new(iterable.span(), "for needs a list"));
            }
            let mut body_env = env.clone();
            body_env.insert(first.clone(), Ty::Any);
            if let Some(name) = second {
                body_env.insert(name.clone(), Ty::Any);
            }
            let body_ops = lower_stmts(body, &mut body_env, true, in_fn, sigs, returns)?;
            adopt_new(env, &body_env);
            OpKind::For {
                first: first.clone(),
                second: second.clone(),
                iterable: lower_expr(iterable)?,
                body: body_ops,
            }
        }
        StmtKind::Try {
            body, else_body, ..
        } => {
            let mut try_env = env.clone();
            let body_ops = lower_stmts(body, &mut try_env, in_loop, in_fn, sigs, returns)?;
            let mut else_env = env.clone();
            else_env.insert("error".to_owned(), Ty::Map);
            let else_ops = lower_stmts(else_body, &mut else_env, in_loop, in_fn, sigs, returns)?;
            merge_try_envs(env, &try_env, &else_env, stmt.span.clone())?;
            env.insert("error".to_owned(), Ty::Map);
            OpKind::Try {
                body: body_ops,
                else_body: else_ops,
            }
        }
        StmtKind::Http(req) => {
            env.insert(req.into.clone(), Ty::Map);
            if let Some(headers) = &req.headers_map {
                let ty = expr_ty(headers, env, sigs)?;
                if !matches!(ty, Ty::Map | Ty::Any) {
                    return Err(CheckError::new(headers.span(), "headers expects a map"));
                }
            }
            if let Some(query) = &req.query {
                let ty = expr_ty(query, env, sigs)?;
                if !matches!(ty, Ty::Map | Ty::Any) {
                    return Err(CheckError::new(query.span(), "query expects a map"));
                }
            }
            if let Some(json_body) = &req.json_body {
                let _ = expr_ty(json_body, env, sigs)?;
            }
            OpKind::Http(HttpReq {
                method: req.method,
                url: text_expr(&req.url, env, sigs)?,
                headers: {
                    let mut headers = Vec::new();
                    for header in &req.headers {
                        headers.push(text_expr(header, env, sigs)?);
                    }
                    headers
                },
                headers_map: optional_lower(req.headers_map.as_ref())?,
                query: optional_lower(req.query.as_ref())?,
                body: optional_text(req.body.as_ref(), env, sigs)?,
                json_body: optional_lower(req.json_body.as_ref())?,
                timeout: req.timeout,
                follow: req.follow,
                json: req.json,
                floats_error: req.floats_error,
                fail: req.fail,
                into: req.into.clone(),
            })
        }
        StmtKind::ClipGet { into } => {
            env.insert(into.clone(), Ty::Str);
            OpKind::ClipGet { into: into.clone() }
        }
        StmtKind::ClipSet { text } => OpKind::ClipSet {
            text: text_expr(text, env, sigs)?,
        },
        StmtKind::ClipClear => OpKind::ClipClear,
    })
}

fn expect_window(
    target: &AstExpr,
    env: &mut HashMap<String, Ty>,
    sigs: &Sigs,
) -> Result<(), CheckError> {
    let ty = expr_ty(target, env, sigs)?;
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

fn merge_try_envs(
    env: &mut HashMap<String, Ty>,
    try_env: &HashMap<String, Ty>,
    else_env: &HashMap<String, Ty>,
    span: Span,
) -> Result<(), CheckError> {
    let mut names: Vec<_> = try_env.keys().chain(else_env.keys()).cloned().collect();
    names.sort();
    names.dedup();
    for name in names {
        if name == "error" {
            continue;
        }
        let before = env.get(&name).copied();
        let in_try = try_env.get(&name).copied();
        let in_else = else_env.get(&name).copied();
        match (in_try, in_else) {
            (Some(left), Some(right)) if left == right && before == Some(left) => {}
            (Some(left), Some(right)) if left == right => {
                env.insert(name, left);
            }
            (Some(left), Some(right)) if left != right => {
                return Err(CheckError::new(
                    span,
                    format!("${name} has different types in the if branches"),
                ));
            }
            (Some(_), None) | (None, Some(_)) if before.is_none() => {
                env.insert(name, Ty::Any);
            }
            (Some(ty), None) | (None, Some(ty)) if before != Some(ty) => {
                env.insert(name, Ty::Any);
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

fn lower_region(
    region: &Option<(
        wand_syntax::Expr,
        wand_syntax::Expr,
        wand_syntax::Expr,
        wand_syntax::Expr,
    )>,
    env: &HashMap<String, Ty>,
    sigs: &Sigs,
) -> Result<Option<(Expr, Expr, Expr, Expr)>, CheckError> {
    match region {
        None => Ok(None),
        Some((x, y, w, h)) => Ok(Some((
            number_expr(x, env, sigs)?,
            number_expr(y, env, sigs)?,
            number_expr(w, env, sigs)?,
            number_expr(h, env, sigs)?,
        ))),
    }
}

fn optional_text(
    expr: Option<&AstExpr>,
    env: &HashMap<String, Ty>,
    sigs: &Sigs,
) -> Result<Option<Expr>, CheckError> {
    expr.map(|expr| text_expr(expr, env, sigs)).transpose()
}

fn optional_number(
    expr: Option<&AstExpr>,
    env: &HashMap<String, Ty>,
    sigs: &Sigs,
) -> Result<Option<Expr>, CheckError> {
    expr.map(|expr| number_expr(expr, env, sigs)).transpose()
}

fn optional_lower(expr: Option<&AstExpr>) -> Result<Option<Expr>, CheckError> {
    expr.map(lower_expr).transpose()
}

fn text_expr(expr: &AstExpr, env: &HashMap<String, Ty>, sigs: &Sigs) -> Result<Expr, CheckError> {
    let ty = expr_ty(expr, env, sigs)?;
    if matches!(ty, Ty::Int | Ty::Bool | Ty::Str | Ty::Null | Ty::Any) {
        lower_expr(expr)
    } else {
        Err(CheckError::new(expr.span(), "expected text"))
    }
}

fn number_expr(expr: &AstExpr, env: &HashMap<String, Ty>, sigs: &Sigs) -> Result<Expr, CheckError> {
    expect_ty(
        expr,
        env,
        sigs,
        Ty::Int,
        "non-integer value used where a number is required",
    )?;
    lower_expr(expr)
}

fn expect_ty(
    expr: &AstExpr,
    env: &HashMap<String, Ty>,
    sigs: &Sigs,
    expected: Ty,
    message: &str,
) -> Result<(), CheckError> {
    let ty = expr_ty(expr, env, sigs)?;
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

fn expr_ty(expr: &AstExpr, env: &HashMap<String, Ty>, sigs: &Sigs) -> Result<Ty, CheckError> {
    match expr {
        AstExpr::Int { .. } => Ok(Ty::Int),
        AstExpr::Bool { .. } => Ok(Ty::Bool),
        AstExpr::String { parts, .. } => {
            check_parts(parts, env, sigs)?;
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
                let _ = expr_ty(item, env, sigs)?;
            }
            Ok(Ty::List)
        }
        AstExpr::Map { entries, .. } => {
            for (_, value) in entries {
                let _ = expr_ty(value, env, sigs)?;
            }
            Ok(Ty::Map)
        }
        AstExpr::Now { .. } => Ok(Ty::Str),
        AstExpr::Builtin { name, args, span } => builtin_ty(name, args, span.clone(), env, sigs),
        AstExpr::Null { .. } => Ok(Ty::Null),
        AstExpr::Call { name, args, span } => {
            let _ = call_args(name, args, span.clone(), env, sigs)?;
            Ok(Ty::Any)
        }
        AstExpr::Param { index, .. } => {
            if *index > 254 {
                return Err(CheckError::new(
                    expr.span(),
                    "parameter index must be 0 through 254",
                ));
            }
            Ok(Ty::Any)
        }
        AstExpr::Field { base, field, .. } => {
            let base_ty = expr_ty(base, env, sigs)?;
            if !matches!(base_ty, Ty::Map | Ty::Any) {
                return Err(CheckError::new(base.span(), "field access needs a map"));
            }
            Ok(match field.as_str() {
                "title" | "class" | "handle" => Ty::Str,
                "pid" => Ty::Int,
                _ => Ty::Any,
            })
        }
        AstExpr::Index { base, index, .. } => {
            let base_ty = expr_ty(base, env, sigs)?;
            if !matches!(base_ty, Ty::List | Ty::Any) {
                return Err(CheckError::new(base.span(), "index needs a list"));
            }
            let index_ty = expr_ty(index, env, sigs)?;
            if !matches!(index_ty, Ty::Int | Ty::Any) {
                return Err(CheckError::new(index.span(), "list index needs an integer"));
            }
            Ok(Ty::Any)
        }
        AstExpr::Unary { op, expr, .. } => {
            let ty = expr_ty(expr, env, sigs)?;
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
        } => binary_ty(*op, left, right, env, sigs),
    }
}

fn binary_ty(
    op: BinOp,
    left: &AstExpr,
    right: &AstExpr,
    env: &HashMap<String, Ty>,
    sigs: &Sigs,
) -> Result<Ty, CheckError> {
    let left_ty = expr_ty(left, env, sigs)?;
    let right_ty = expr_ty(right, env, sigs)?;
    let numeric = matches!(left_ty, Ty::Int | Ty::Any) && matches!(right_ty, Ty::Int | Ty::Any);
    match op {
        BinOp::Add => add_ty(left, right, left_ty, right_ty),
        BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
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

fn add_ty(left: &AstExpr, right: &AstExpr, left_ty: Ty, right_ty: Ty) -> Result<Ty, CheckError> {
    let span = left.span().start..right.span().end;
    let bad = |ty: Ty| matches!(ty, Ty::Bool | Ty::Null | Ty::List | Ty::Map);
    if bad(left_ty) || bad(right_ty) {
        let message =
            if matches!(left_ty, Ty::Bool | Ty::Null) || matches!(right_ty, Ty::Bool | Ty::Null) {
                "null, true, and false cannot be used with +"
            } else {
                "+ expects a number or text"
            };
        return Err(CheckError::new(span, message));
    }
    if matches!(left_ty, Ty::Int) && matches!(right_ty, Ty::Int) {
        return Ok(Ty::Int);
    }
    if let (Some(_), Some(_)) = (literal_number(left), literal_number(right)) {
        return Ok(Ty::Int);
    }
    if non_numeric_text(left) || non_numeric_text(right) {
        return Ok(Ty::Str);
    }
    if matches!(left_ty, Ty::Int | Ty::Str | Ty::Any)
        && matches!(right_ty, Ty::Int | Ty::Str | Ty::Any)
    {
        Ok(Ty::Any)
    } else {
        Err(CheckError::new(span, "+ expects a number or text"))
    }
}

fn literal_number(expr: &AstExpr) -> Option<i64> {
    match expr {
        AstExpr::Int { value, .. } => Some(*value),
        AstExpr::String { parts, .. } => {
            let text = literal_text(parts)?;
            numeric_text(&text)
        }
        _ => None,
    }
}

fn non_numeric_text(expr: &AstExpr) -> bool {
    match expr {
        AstExpr::String { parts, .. } => match literal_text(parts) {
            Some(text) => numeric_text(&text).is_none(),
            None => false,
        },
        _ => false,
    }
}

fn literal_text(parts: &[AstPart]) -> Option<String> {
    let mut text = String::new();
    for part in parts {
        match part {
            AstPart::Lit(lit) => text.push_str(lit),
            _ => return None,
        }
    }
    Some(text)
}

fn numeric_text(text: &str) -> Option<i64> {
    let (neg, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let value: i64 = digits.parse().ok()?;
    if neg {
        value.checked_neg()
    } else {
        Some(value)
    }
}

fn call_args(
    name: &str,
    args: &[AstExpr],
    span: Span,
    env: &HashMap<String, Ty>,
    sigs: &Sigs,
) -> Result<Vec<Expr>, CheckError> {
    let Some(params) = sigs.params.get(name) else {
        return Err(CheckError::new(span, format!("unknown function {name}")));
    };
    let min = params
        .iter()
        .rposition(|param| param.default.is_none() && !param.optional)
        .map(|index| index + 1)
        .unwrap_or(0);
    if args.len() < min {
        return Err(CheckError::new(span, "too few arguments"));
    }
    if args.len() > params.len() {
        return Err(CheckError::new(span, "too many arguments"));
    }
    let mut lowered = Vec::new();
    for (arg, param) in args.iter().zip(params.iter()) {
        if param.by_ref && !matches!(arg, AstExpr::Var { .. }) {
            return Err(CheckError::new(
                arg.span(),
                format!("reference parameter ${} needs a variable", param.name),
            ));
        }
        let _ = expr_ty(arg, env, sigs)?;
        lowered.push(lower_expr(arg)?);
    }
    Ok(lowered)
}

fn check_printf(
    format: &AstExpr,
    args: &[AstExpr],
    env: &HashMap<String, Ty>,
    sigs: &Sigs,
) -> Result<(), CheckError> {
    for arg in args {
        let _ = expr_ty(arg, env, sigs)?;
    }
    let AstExpr::String { parts, span } = format else {
        let _ = expr_ty(format, env, sigs)?;
        return Ok(());
    };
    let Some(text) = literal_text(parts) else {
        let _ = expr_ty(format, env, sigs)?;
        return Ok(());
    };
    let mut needed = 0usize;
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            continue;
        }
        match chars.next() {
            Some('%') => {}
            Some('s') => needed += 1,
            Some(other) => {
                return Err(CheckError::new(
                    span.clone(),
                    format!("unknown printf conversion %{other}"),
                ));
            }
            None => {
                return Err(CheckError::new(span.clone(), "printf ends with %"));
            }
        }
    }
    if needed != args.len() {
        return Err(CheckError::new(
            span.clone(),
            "printf has the wrong number of arguments",
        ));
    }
    Ok(())
}

fn check_parts(
    parts: &[AstPart],
    env: &HashMap<String, Ty>,
    sigs: &Sigs,
) -> Result<(), CheckError> {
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
                let _ = expr_ty(inner, env, sigs)?;
            }
        }
    }
    Ok(())
}

fn lower_parts(parts: &[AstPart]) -> Result<Vec<Part>, CheckError> {
    let mut lowered = Vec::with_capacity(parts.len());
    for part in parts {
        lowered.push(match part {
            AstPart::Lit(text) => Part::Lit(text.clone()),
            AstPart::Var { name, .. } => Part::Var(name.clone()),
            AstPart::Env { name, .. } => Part::Env(name.clone()),
            AstPart::Group(inner) => Part::Group(Box::new(lower_expr(inner)?)),
        });
    }
    Ok(lowered)
}

fn builtin_ty(
    name: &str,
    args: &[AstExpr],
    span: Span,
    env: &HashMap<String, Ty>,
    sigs: &Sigs,
) -> Result<Ty, CheckError> {
    let mut types = Vec::with_capacity(args.len());
    for arg in args {
        types.push(expr_ty(arg, env, sigs)?);
    }
    let arity = match name {
        "len" | "keys" | "trim" | "trim_start" | "trim_end" | "lower" | "upper" | "int" | "str" => {
            1
        }
        "has" | "split" | "join" | "contains" | "starts_with" | "ends_with" | "regex_match"
        | "regex_find" | "regex_groups" | "regex_find_all" => 2,
        "replace" | "substr" | "regex_replace" => 3,
        _ => {
            return Err(CheckError::new(span, format!("unknown function {name}")));
        }
    };
    if types.len() != arity {
        return Err(CheckError::new(
            span,
            format!("{name} expects {arity} arguments"),
        ));
    }
    if name.starts_with("regex_") {
        for (index, ty) in types.iter().enumerate() {
            if !matches!(ty, Ty::Str | Ty::Int | Ty::Bool | Ty::Null | Ty::Any) {
                return Err(CheckError::new(
                    span.clone(),
                    format!("{name} argument {} needs a string", index + 1),
                ));
            }
        }
    }
    let known_ty = |index: usize| types.get(index).copied().unwrap_or(Ty::Any);
    match name {
        "len" => {
            if !matches!(known_ty(0), Ty::List | Ty::Map | Ty::Str | Ty::Any) {
                return Err(CheckError::new(span, "len needs a list, map or string"));
            }
            Ok(Ty::Int)
        }
        "keys" => {
            if !matches!(known_ty(0), Ty::Map | Ty::Any) {
                return Err(CheckError::new(span, "keys needs a map"));
            }
            Ok(Ty::List)
        }
        "has" => Ok(Ty::Bool),
        "trim" | "trim_start" | "trim_end" | "lower" | "upper" | "replace" | "substr" => {
            Ok(Ty::Str)
        }
        "split" | "join" => {
            if name == "split" {
                Ok(Ty::List)
            } else {
                Ok(Ty::Str)
            }
        }
        "contains" | "starts_with" | "ends_with" => Ok(Ty::Bool),
        "regex_match" => {
            check_regex_literal(name, args, span)?;
            Ok(Ty::Bool)
        }
        "int" => Ok(Ty::Int),
        "str" => Ok(Ty::Str),
        "regex_replace" => {
            check_regex_literal(name, args, span)?;
            Ok(Ty::Str)
        }
        "regex_find" | "regex_groups" => {
            check_regex_literal(name, args, span)?;
            Ok(Ty::Any)
        }
        "regex_find_all" => {
            check_regex_literal(name, args, span)?;
            Ok(Ty::List)
        }
        _ => Ok(Ty::Any),
    }
}

fn check_regex_literal(name: &str, args: &[AstExpr], span: Span) -> Result<(), CheckError> {
    let Some(AstExpr::String {
        parts,
        span: pat_span,
    }) = args.get(1)
    else {
        return Ok(());
    };
    let mut pattern = String::new();
    for part in parts {
        match part {
            AstPart::Lit(lit) => pattern.push_str(lit),
            _ => return Ok(()),
        }
    }
    regex::Regex::new(&pattern).map_err(|err| {
        CheckError::new(
            pat_span.clone(),
            format!("{name} has an invalid regex: {err}"),
        )
    })?;
    let _ = (name, span);
    Ok(())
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
        AstExpr::String { parts, .. } => Expr::String(lower_parts(parts)?),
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
        AstExpr::Builtin { name, args, .. } => Expr::Builtin {
            name: name.clone(),
            args: args.iter().map(lower_expr).collect::<Result<Vec<_>, _>>()?,
        },
        AstExpr::Null { .. } => Expr::Null,
        AstExpr::Call { name, args, .. } => Expr::Call {
            name: name.clone(),
            args: args.iter().map(lower_expr).collect::<Result<Vec<_>, _>>()?,
        },
        AstExpr::Param { index, .. } => Expr::Param(*index),
        AstExpr::Field { base, field, .. } => Expr::Field {
            base: Box::new(lower_expr(base)?),
            field: field.clone(),
        },
        AstExpr::Index { base, index, .. } => Expr::Index {
            base: Box::new(lower_expr(base)?),
            index: Box::new(lower_expr(index)?),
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
        let err = program("@shell\necho {{$missing}}\n@endshell\n").unwrap_err();
        assert!(err.message.contains("unknown variable"));
        program("$name = \"hi\"\n@shell\necho {{$name}}\n@endshell\n").unwrap();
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
    }

    #[test]
    fn v11_builtins_for_try_and_reserved_names() {
        program("$items = [1]\n$len = len($items)\n").unwrap();
        let err = program("fn len($x)\nreturn $x\nend\n").unwrap_err();
        assert!(err.message.contains("not a function name"));
        let err = program("$n = len(3)\n").unwrap_err();
        assert!(err.message.contains("len needs"));
        program("$items = [1]\nfor $item in $items\nbreak\nend\n").unwrap();
        let err = program("try\nbreak\nelse\nend\n").unwrap_err();
        assert!(err.message.contains("break is outside a loop"));
        program("try\n$x = 1\nelse\n$x = 2\nend\nprint $x\n").unwrap();
        let err = program("try\n$x = 1\nelse\n$x = \"a\"\nend\n").unwrap_err();
        assert!(err.message.contains("different types"));
        program("read.json \"a.json\" into $data\nprint $data\n").unwrap();
        let checked =
            program("win.exists \"Save\" into $ok\nweb.exists \"#x\" into $ok\n").unwrap();
        assert!(checked.needs_windows());
        assert!(checked.needs_browser());
        let browser = program("web.tabs into $tabs\nweb.tab 0\nweb.frame main\nweb.dialog accept\nweb.upload \"#f\" \"a.txt\"\nweb.download into $path\nprint $tabs\nprint $path\n").unwrap();
        assert!(browser.needs_browser());
        let err = program("web.tab \"no\"\n").unwrap_err();
        assert!(err.message.contains("non-integer"));
        let err = program("if 1\n  log \"x\"\nend\n").unwrap_err();
        assert!(err.message.contains("bool"));
        let err = program("break\n").unwrap_err();
        assert!(err.message.contains("outside a loop"));
        let ui = program("ui.find \"Save\" into $el\nui.exists \"Save\" into $ok\nui.click $el\nui.list into $els\nprint $el\nprint $ok\nprint $els\n").unwrap();
        assert!(ui.needs_a11y());
        assert!(ui.needs_desktop());
        let err = program("ui.find \"Save\" index=\"x\" into $el\n").unwrap_err();
        assert!(err.message.contains("non-integer"));
        let err = program("$text = \"no\"\nappend &$text 1\n").unwrap_err();
        assert!(err.message.contains("append needs a list"));
        let err = program("$text = \"no\"\nfor $item in $text\nend\n").unwrap_err();
        assert!(err.message.contains("for needs a list"));
        let err = program("$n = 1\nfor $key, $value in $n\nend\n").unwrap_err();
        assert!(err.message.contains("for needs a list or a map"));
        program("$ok = regex_match(\"abc\", \"a.\")\n").unwrap();
        let err = program("$ok = regex_match(\"abc\", \"(\")\n").unwrap_err();
        assert!(err.message.contains("invalid regex"));
        let err = program("$ok = regex_match(\"abc\")\n").unwrap_err();
        assert!(err.message.contains("expects 2"));
        program("http.get \"https://example.test\" into $resp\nprint $resp.status\n").unwrap();
        program("clip.get into $text\nclip.set $text\nclip.clear\n").unwrap();
        let err = program("$h = \"no\"\nhttp.get \"https://example.test\" headers=$h into $resp\n")
            .unwrap_err();
        assert!(err.message.contains("headers expects a map"));
        let err = program("read.text \"a.txt\" into $text\nprint $missing\n").unwrap_err();
        assert!(err.message.contains("unknown variable"));
    }

    #[test]
    fn csv_row_must_be_a_list() {
        let err = program("save.csv \"out.csv\" \"nope\"\n").unwrap_err();
        assert!(err.message.contains("list"));
        program("save.csv \"out.csv\" [\"a\", now()] header=[\"h\"] append\n").unwrap();
    }
}
