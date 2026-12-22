use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::Script;
use crate::Span;
use crate::ast::{Expr, Stmt, StmtKind};
use crate::error::SyntaxError;
use crate::fmt::format_script;
use crate::parser::parse;

#[derive(Debug)]
pub struct ExpandError {
    pub name: String,
    pub source: String,
    pub errors: Vec<SyntaxError>,
}

/// Splice `include` files into `source`.
///
/// A script with no include is returned unchanged, so later spans still match
/// the file the user wrote. Included paths are relative to the file that
/// names them.
pub fn expand_includes(source: &str, file: &Path) -> Result<String, ExpandError> {
    let mut stack = Vec::new();
    expand_file(source, file, &mut stack)
}

fn expand_file(source: &str, file: &Path, stack: &mut Vec<PathBuf>) -> Result<String, ExpandError> {
    let script = match parse(source) {
        Ok(script) => script,
        Err(errors) => {
            return Err(ExpandError {
                name: file.display().to_string(),
                source: source.to_owned(),
                errors,
            });
        }
    };
    let includes = collect(&script);
    if includes.is_empty() {
        return Ok(source.to_owned());
    }
    let here = normalize(file);
    if stack.iter().any(|item| item == &here) {
        let (span, _) = &includes[0];
        return Err(ExpandError {
            name: file.display().to_string(),
            source: source.to_owned(),
            errors: vec![SyntaxError::new(
                span.clone(),
                format!("include cycle on {}", here.display()),
            )],
        });
    }
    stack.push(here);
    let mut replacements = Vec::new();
    for (span, path) in includes {
        let resolved = resolve(file, &path);
        let text = match fs::read_to_string(&resolved) {
            Ok(text) => text,
            Err(err) => {
                stack.pop();
                return Err(ExpandError {
                    name: file.display().to_string(),
                    source: source.to_owned(),
                    errors: vec![SyntaxError::new(span, format!("cannot read {path}: {err}"))],
                });
            }
        };
        match expand_file(&text, &resolved, stack) {
            Ok(expanded) => replacements.push((span, expanded)),
            Err(err) => {
                stack.pop();
                return Err(err);
            }
        }
    }
    stack.pop();
    Ok(splice(source, replacements))
}

/// Replace each top-level `import` with that file's functions.
///
/// File locals stay private by renaming them before the splice. A script with
/// no import is returned unchanged.
pub fn expand_imports(source: &str, file: &Path) -> Result<String, ExpandError> {
    let mut stack = Vec::new();
    let mut next_id = 0usize;
    rewrite_imports(source, file, &mut stack, &mut next_id)
}

fn rewrite_imports(
    source: &str,
    file: &Path,
    stack: &mut Vec<PathBuf>,
    next_id: &mut usize,
) -> Result<String, ExpandError> {
    let script = match parse(source) {
        Ok(script) => script,
        Err(errors) => {
            return Err(ExpandError {
                name: file.display().to_string(),
                source: source.to_owned(),
                errors,
            });
        }
    };
    let imports = top_imports(&script);
    if imports.is_empty() {
        return Ok(source.to_owned());
    }
    let here = normalize(file);
    if stack.iter().any(|item| item == &here) {
        let (span, _) = &imports[0];
        return Err(ExpandError {
            name: file.display().to_string(),
            source: source.to_owned(),
            errors: vec![SyntaxError::new(
                span.clone(),
                format!("import cycle on {}", here.display()),
            )],
        });
    }
    stack.push(here);
    let mut replacements = Vec::new();
    for (span, path) in imports {
        let resolved = resolve(file, &path);
        let text = match fs::read_to_string(&resolved) {
            Ok(text) => text,
            Err(err) => {
                stack.pop();
                return Err(ExpandError {
                    name: file.display().to_string(),
                    source: source.to_owned(),
                    errors: vec![SyntaxError::new(span, format!("cannot read {path}: {err}"))],
                });
            }
        };
        let text = match expand_includes(&text, &resolved) {
            Ok(text) => text,
            Err(err) => {
                stack.pop();
                return Err(err);
            }
        };
        let text = match rewrite_imports(&text, &resolved, stack, next_id) {
            Ok(text) => text,
            Err(err) => {
                stack.pop();
                return Err(err);
            }
        };
        let imported = match parse(&text) {
            Ok(script) => script,
            Err(errors) => {
                stack.pop();
                return Err(ExpandError {
                    name: resolved.display().to_string(),
                    source: text,
                    errors,
                });
            }
        };
        let id = *next_id;
        *next_id += 1;
        match render_import(&imported, id) {
            Ok(chunk) => replacements.push((span, chunk)),
            Err(err) => {
                stack.pop();
                return Err(ExpandError {
                    name: file.display().to_string(),
                    source: source.to_owned(),
                    errors: vec![SyntaxError::new(span, err.message)],
                });
            }
        }
    }
    stack.pop();
    Ok(splice(source, replacements))
}

fn top_imports(script: &Script) -> Vec<(Span, String)> {
    script
        .stmts
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            StmtKind::Import { path } => Some((stmt.span.clone(), path.clone())),
            _ => None,
        })
        .collect()
}

fn render_import(script: &Script, id: usize) -> Result<String, SyntaxError> {
    let mut names = HashSet::new();
    for stmt in &script.stmts {
        match &stmt.kind {
            StmtKind::Local { name, .. } => {
                names.insert(name.clone());
            }
            StmtKind::Fn { .. } => {}
            _ => {
                return Err(SyntaxError::new(
                    stmt.span.clone(),
                    "import only brings in functions",
                ));
            }
        }
    }
    let map = names
        .into_iter()
        .map(|name| {
            let mangled = format!("__w{id}_{name}");
            (name, mangled)
        })
        .collect::<HashMap<_, _>>();
    let stmts = script
        .stmts
        .iter()
        .map(|stmt| rewrite_stmt(stmt, &map))
        .collect();
    Ok(format_script(&Script {
        stmts,
        trailing: Vec::new(),
    }))
}

fn rewrite_stmt(stmt: &Stmt, map: &HashMap<String, String>) -> Stmt {
    let mut shadow = HashSet::new();
    let kind = match &stmt.kind {
        StmtKind::Local { name, expr } => StmtKind::Local {
            name: renamed(name, map, &shadow),
            expr: expr.as_ref().map(|expr| rewrite_expr(expr, map, &shadow)),
        },
        StmtKind::Fn {
            name,
            params,
            body,
            end_leading,
            end_trailing,
        } => {
            for param in params {
                shadow.insert(param.name.clone());
            }
            StmtKind::Fn {
                name: name.clone(),
                params: params.clone(),
                body: rewrite_stmts(body, map, &mut shadow),
                end_leading: end_leading.clone(),
                end_trailing: end_trailing.clone(),
            }
        }
        other => rewrite_kind(other, map, &mut shadow),
    };
    Stmt {
        span: stmt.span.clone(),
        leading: stmt.leading.clone(),
        trailing: stmt.trailing.clone(),
        kind,
    }
}

fn rewrite_stmts(
    stmts: &[Stmt],
    map: &HashMap<String, String>,
    shadow: &mut HashSet<String>,
) -> Vec<Stmt> {
    stmts
        .iter()
        .map(|stmt| {
            let kind = rewrite_kind(&stmt.kind, map, shadow);
            Stmt {
                span: stmt.span.clone(),
                leading: stmt.leading.clone(),
                trailing: stmt.trailing.clone(),
                kind,
            }
        })
        .collect()
}

fn rewrite_kind(
    kind: &StmtKind,
    map: &HashMap<String, String>,
    shadow: &mut HashSet<String>,
) -> StmtKind {
    match kind {
        StmtKind::Assign { name, expr } => {
            let expr = rewrite_expr(expr, map, shadow);
            let name = renamed(name, map, shadow);
            if !map.contains_key(name.as_str()) && !shadow.contains(name.as_str()) {
                shadow.insert(name.clone());
            }
            if map.contains_key(name.as_str()) {
                shadow.insert(name.clone());
            }
            StmtKind::Assign { name, expr }
        }
        StmtKind::Local { name, expr } => StmtKind::Local {
            name: renamed(name, map, shadow),
            expr: expr.as_ref().map(|expr| rewrite_expr(expr, map, shadow)),
        },
        StmtKind::Return { expr } => StmtKind::Return {
            expr: rewrite_expr(expr, map, shadow),
        },
        StmtKind::Call { name, args } => StmtKind::Call {
            name: name.clone(),
            args: args
                .iter()
                .map(|arg| rewrite_expr(arg, map, shadow))
                .collect(),
        },
        StmtKind::Print { expr } => StmtKind::Print {
            expr: rewrite_expr(expr, map, shadow),
        },
        StmtKind::Input { prompt, into } => {
            let prompt = rewrite_expr(prompt, map, shadow);
            let into = renamed(into, map, shadow);
            if !map.contains_key(into.as_str()) && !shadow.contains(into.as_str()) {
                shadow.insert(into.clone());
            }
            if map.contains_key(into.as_str()) {
                shadow.insert(into.clone());
            }
            StmtKind::Input { prompt, into }
        }
        StmtKind::Printf { format, args } => StmtKind::Printf {
            format: rewrite_expr(format, map, shadow),
            args: args
                .iter()
                .map(|arg| rewrite_expr(arg, map, shadow))
                .collect(),
        },
        StmtKind::Log { expr, file } => StmtKind::Log {
            expr: rewrite_expr(expr, map, shadow),
            file: file.as_ref().map(|expr| rewrite_expr(expr, map, shadow)),
        },
        StmtKind::If {
            cond,
            then_body,
            else_body,
            else_leading,
            else_trailing,
            end_leading,
            end_trailing,
        } => {
            let cond = rewrite_expr(cond, map, shadow);
            let mut then_shadow = shadow.clone();
            let mut else_shadow = shadow.clone();
            StmtKind::If {
                cond,
                then_body: rewrite_stmts(then_body, map, &mut then_shadow),
                else_body: rewrite_stmts(else_body, map, &mut else_shadow),
                else_leading: else_leading.clone(),
                else_trailing: else_trailing.clone(),
                end_leading: end_leading.clone(),
                end_trailing: end_trailing.clone(),
            }
        }
        StmtKind::RepeatCount {
            count,
            index,
            body,
            end_leading,
            end_trailing,
        } => {
            let count = rewrite_expr(count, map, shadow);
            let mut body_shadow = shadow.clone();
            if let Some(name) = index {
                body_shadow.insert(name.clone());
            }
            StmtKind::RepeatCount {
                count,
                index: index.clone(),
                body: rewrite_stmts(body, map, &mut body_shadow),
                end_leading: end_leading.clone(),
                end_trailing: end_trailing.clone(),
            }
        }
        StmtKind::RepeatWhile {
            cond,
            body,
            end_leading,
            end_trailing,
        } => {
            let cond = rewrite_expr(cond, map, shadow);
            let mut body_shadow = shadow.clone();
            StmtKind::RepeatWhile {
                cond,
                body: rewrite_stmts(body, map, &mut body_shadow),
                end_leading: end_leading.clone(),
                end_trailing: end_trailing.clone(),
            }
        }
        StmtKind::Fn {
            name,
            params,
            body,
            end_leading,
            end_trailing,
        } => {
            let mut inner = shadow.clone();
            for param in params {
                inner.insert(param.name.clone());
            }
            StmtKind::Fn {
                name: name.clone(),
                params: params.clone(),
                body: rewrite_stmts(body, map, &mut inner),
                end_leading: end_leading.clone(),
                end_trailing: end_trailing.clone(),
            }
        }
        StmtKind::Assert { cond, message } => StmtKind::Assert {
            cond: rewrite_expr(cond, map, shadow),
            message: message.as_ref().map(|expr| rewrite_expr(expr, map, shadow)),
        },
        StmtKind::SaveText { path, text, append } => StmtKind::SaveText {
            path: rewrite_expr(path, map, shadow),
            text: rewrite_expr(text, map, shadow),
            append: *append,
        },
        StmtKind::Exit { code } => StmtKind::Exit {
            code: match code {
                crate::CodeExpr::Lit(value) => crate::CodeExpr::Lit(*value),
                crate::CodeExpr::Var { span, name } => crate::CodeExpr::Var {
                    span: span.clone(),
                    name: renamed(name, map, shadow),
                },
            },
        },
        StmtKind::Sleep { dur } => StmtKind::Sleep { dur: *dur },
        StmtKind::Break => StmtKind::Break,
        StmtKind::Include { path } => StmtKind::Include { path: path.clone() },
        StmtKind::Import { path } => StmtKind::Import { path: path.clone() },
        StmtKind::WebClose => StmtKind::WebClose,
        StmtKind::WebBringToFront => StmtKind::WebBringToFront,
        StmtKind::WebTabs { into } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::WebTabs {
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::WebTab(tab) => StmtKind::WebTab(match tab {
            crate::WebTab::Index(index) => crate::WebTab::Index(rewrite_expr(index, map, shadow)),
            crate::WebTab::Title(title) => crate::WebTab::Title(rewrite_expr(title, map, shadow)),
            crate::WebTab::Url(url) => crate::WebTab::Url(rewrite_expr(url, map, shadow)),
            crate::WebTab::New(url) => crate::WebTab::New(rewrite_expr(url, map, shadow)),
            crate::WebTab::Close => crate::WebTab::Close,
        }),
        StmtKind::WebFrame { main, selector } => StmtKind::WebFrame {
            main: *main,
            selector: selector
                .as_ref()
                .map(|expr| rewrite_expr(expr, map, shadow)),
        },
        StmtKind::WebDialog { accept, prompt } => StmtKind::WebDialog {
            accept: *accept,
            prompt: prompt.as_ref().map(|expr| rewrite_expr(expr, map, shadow)),
        },
        StmtKind::WebUpload { selector, paths } => StmtKind::WebUpload {
            selector: rewrite_expr(selector, map, shadow),
            paths: paths
                .iter()
                .map(|path| rewrite_expr(path, map, shadow))
                .collect(),
        },
        StmtKind::WebDownload { dir, timeout, into } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::WebDownload {
                dir: dir.as_ref().map(|expr| rewrite_expr(expr, map, shadow)),
                timeout: *timeout,
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::WinGuardOff => StmtKind::WinGuardOff,
        StmtKind::Http(req) => StmtKind::Http(crate::HttpReq {
            method: req.method,
            url: rewrite_expr(&req.url, map, shadow),
            headers: req
                .headers
                .iter()
                .map(|header| rewrite_expr(header, map, shadow))
                .collect(),
            headers_map: rewrite_opt(&req.headers_map, map, shadow),
            query: rewrite_opt(&req.query, map, shadow),
            body: rewrite_opt(&req.body, map, shadow),
            json_body: rewrite_opt(&req.json_body, map, shadow),
            timeout: req.timeout,
            follow: req.follow,
            json: req.json,
            floats_error: req.floats_error,
            fail: req.fail,
            into: {
                if !map.contains_key(&req.into) {
                    shadow.insert(req.into.clone());
                }
                renamed(&req.into, map, shadow)
            },
        }),
        StmtKind::ClipGet { into } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::ClipGet {
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::ClipSet { text } => StmtKind::ClipSet {
            text: rewrite_expr(text, map, shadow),
        },
        StmtKind::ClipClear => StmtKind::ClipClear,
        StmtKind::KbKey { key } => StmtKind::KbKey { key: key.clone() },
        StmtKind::KbHotkey { combo } => StmtKind::KbHotkey {
            combo: combo.clone(),
        },
        StmtKind::WebOpen(open) => StmtKind::WebOpen(crate::WebOpen {
            browser: open.browser.clone(),
            headless: open.headless,
            profile: open
                .profile
                .as_ref()
                .map(|expr| rewrite_expr(expr, map, shadow)),
            attach: open
                .attach
                .as_ref()
                .map(|expr| rewrite_expr(expr, map, shadow)),
        }),
        StmtKind::WebGoto(goto) => StmtKind::WebGoto(crate::WebGoto {
            url: rewrite_expr(&goto.url, map, shadow),
            wait: goto.wait,
        }),
        StmtKind::WebClick(click) => StmtKind::WebClick(crate::WebClick {
            selector: rewrite_expr(&click.selector, map, shadow),
            button: click.button,
            count: click.count,
            timeout: click.timeout,
        }),
        StmtKind::WebFill(fill) => StmtKind::WebFill(crate::WebFill {
            selector: rewrite_expr(&fill.selector, map, shadow),
            text: rewrite_expr(&fill.text, map, shadow),
            secret: fill.secret,
            timeout: fill.timeout,
        }),
        StmtKind::WebWait(wait) => StmtKind::WebWait(crate::WebWait {
            selector: rewrite_expr(&wait.selector, map, shadow),
            state: wait.state,
            timeout: wait.timeout,
        }),
        StmtKind::WebRead(read) => {
            let into = renamed(&read.into, map, shadow);
            if !map.contains_key(&read.into) {
                shadow.insert(read.into.clone());
            }
            StmtKind::WebRead(crate::WebRead {
                selector: rewrite_expr(&read.selector, map, shadow),
                attr: read.attr.clone(),
                into,
                timeout: read.timeout,
            })
        }
        StmtKind::WebSelect(select) => StmtKind::WebSelect(crate::WebSelect {
            selector: rewrite_expr(&select.selector, map, shadow),
            value: rewrite_expr(&select.value, map, shadow),
            by: select.by,
            timeout: select.timeout,
        }),
        StmtKind::WebType(typed) => StmtKind::WebType(crate::WebType {
            selector: rewrite_expr(&typed.selector, map, shadow),
            text: rewrite_expr(&typed.text, map, shadow),
            delay: typed.delay,
        }),
        StmtKind::WebPress(press) => StmtKind::WebPress(crate::WebPress {
            key: press.key.clone(),
            selector: press
                .selector
                .as_ref()
                .map(|expr| rewrite_expr(expr, map, shadow)),
        }),
        StmtKind::WebScreenshot(shot) => StmtKind::WebScreenshot(crate::WebScreenshot {
            path: rewrite_expr(&shot.path, map, shadow),
            selector: shot
                .selector
                .as_ref()
                .map(|expr| rewrite_expr(expr, map, shadow)),
        }),
        StmtKind::WebEval(eval) => {
            if let Some(name) = &eval.into
                && !map.contains_key(name)
            {
                shadow.insert(name.clone());
            }
            StmtKind::WebEval(crate::WebEval {
                source: rewrite_expr(&eval.source, map, shadow),
                into: eval.into.as_ref().map(|name| renamed(name, map, shadow)),
                json: eval.json,
            })
        }
        StmtKind::WebMove(mv) => StmtKind::WebMove(crate::WebMove {
            selector: rewrite_expr(&mv.selector, map, shadow),
            human: mv.human,
            offset: mv
                .offset
                .as_ref()
                .map(|(x, y)| (rewrite_expr(x, map, shadow), rewrite_expr(y, map, shadow))),
        }),
        StmtKind::MouseMove(mv) => StmtKind::MouseMove(crate::MouseMove {
            x: rewrite_expr(&mv.x, map, shadow),
            y: rewrite_expr(&mv.y, map, shadow),
            relative: mv.relative,
            human: mv.human,
            dur: mv.dur,
        }),
        StmtKind::MouseDrag(drag) => StmtKind::MouseDrag(crate::MouseDrag {
            x1: rewrite_expr(&drag.x1, map, shadow),
            y1: rewrite_expr(&drag.y1, map, shadow),
            x2: rewrite_expr(&drag.x2, map, shadow),
            y2: rewrite_expr(&drag.y2, map, shadow),
            dur: drag.dur,
            human: drag.human,
        }),
        StmtKind::MouseScroll(scroll) => StmtKind::MouseScroll(crate::MouseScroll {
            dy: rewrite_expr(&scroll.dy, map, shadow),
            dx: scroll.dx.as_ref().map(|dx| rewrite_expr(dx, map, shadow)),
        }),
        StmtKind::MouseClick(click) => StmtKind::MouseClick(crate::MouseClick {
            at: click
                .at
                .as_ref()
                .map(|(x, y)| (rewrite_expr(x, map, shadow), rewrite_expr(y, map, shadow))),
            button: click.button,
            count: click.count,
        }),
        StmtKind::MouseDown(hold) => StmtKind::MouseDown(*hold),
        StmtKind::MouseUp(hold) => StmtKind::MouseUp(*hold),
        StmtKind::Shell {
            lines,
            into,
            status,
            end_trailing,
        } => {
            if let Some(name) = into
                && !map.contains_key(name)
            {
                shadow.insert(name.clone());
            }
            if let Some(name) = status
                && !map.contains_key(name)
            {
                shadow.insert(name.clone());
            }
            StmtKind::Shell {
                lines: lines
                    .iter()
                    .map(|parts| {
                        parts
                            .iter()
                            .map(|part| match part {
                                crate::Part::Group(inner) => {
                                    crate::Part::Group(Box::new(rewrite_expr(inner, map, shadow)))
                                }
                                other => other.clone(),
                            })
                            .collect()
                    })
                    .collect(),
                into: into.as_ref().map(|name| renamed(name, map, shadow)),
                status: status.as_ref().map(|name| renamed(name, map, shadow)),
                end_trailing: end_trailing.clone(),
            }
        }
        StmtKind::KbType(typed) => StmtKind::KbType(crate::KbType {
            text: rewrite_expr(&typed.text, map, shadow),
            delay: typed.delay,
        }),
        StmtKind::SaveCsv {
            path,
            row,
            header,
            append,
        } => StmtKind::SaveCsv {
            path: rewrite_expr(path, map, shadow),
            row: rewrite_expr(row, map, shadow),
            header: header.as_ref().map(|expr| rewrite_expr(expr, map, shadow)),
            append: *append,
        },
        StmtKind::SaveJson {
            path,
            value,
            append,
        } => StmtKind::SaveJson {
            path: rewrite_expr(path, map, shadow),
            value: rewrite_expr(value, map, shadow),
            append: *append,
        },
        StmtKind::WinFind {
            title,
            class,
            pid,
            into,
        } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::WinFind {
                title: rewrite_expr(title, map, shadow),
                class: class.as_ref().map(|expr| rewrite_expr(expr, map, shadow)),
                pid: pid.as_ref().map(|expr| rewrite_expr(expr, map, shadow)),
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::WinActivate { target, timeout } => StmtKind::WinActivate {
            target: rewrite_expr(target, map, shadow),
            timeout: *timeout,
        },
        StmtKind::WinWait {
            title,
            class,
            timeout,
            into,
        } => {
            if let Some(name) = into
                && !map.contains_key(name)
            {
                shadow.insert(name.clone());
            }
            StmtKind::WinWait {
                title: rewrite_expr(title, map, shadow),
                class: class.as_ref().map(|expr| rewrite_expr(expr, map, shadow)),
                timeout: *timeout,
                into: into.as_ref().map(|name| renamed(name, map, shadow)),
            }
        }
        StmtKind::WinActive { into } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::WinActive {
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::WinList { into } => {
            if let Some(name) = into
                && !map.contains_key(name)
            {
                shadow.insert(name.clone());
            }
            StmtKind::WinList {
                into: into.as_ref().map(|name| renamed(name, map, shadow)),
            }
        }
        StmtKind::WinClose { target } => StmtKind::WinClose {
            target: rewrite_expr(target, map, shadow),
        },
        StmtKind::WinMinimize { target } => StmtKind::WinMinimize {
            target: rewrite_expr(target, map, shadow),
        },
        StmtKind::WinMove { target, x, y } => StmtKind::WinMove {
            target: rewrite_expr(target, map, shadow),
            x: rewrite_expr(x, map, shadow),
            y: rewrite_expr(y, map, shadow),
        },
        StmtKind::WinResize { target, w, h } => StmtKind::WinResize {
            target: rewrite_expr(target, map, shadow),
            w: rewrite_expr(w, map, shadow),
            h: rewrite_expr(h, map, shadow),
        },
        StmtKind::WinMaximize { target, on } => StmtKind::WinMaximize {
            target: rewrite_expr(target, map, shadow),
            on: *on,
        },
        StmtKind::WinWorkspace { target, workspace } => StmtKind::WinWorkspace {
            target: rewrite_expr(target, map, shadow),
            workspace: rewrite_expr(workspace, map, shadow),
        },
        StmtKind::ScreenShot { path, region } => StmtKind::ScreenShot {
            path: rewrite_expr(path, map, shadow),
            region: rewrite_region(region, map, shadow),
        },
        StmtKind::ScreenPixel { x, y, into } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::ScreenPixel {
                x: rewrite_expr(x, map, shadow),
                y: rewrite_expr(y, map, shadow),
                into: renamed(into, map, shadow),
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
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::ScreenFind {
                path: rewrite_expr(path, map, shadow),
                region: rewrite_region(region, map, shadow),
                threshold: *threshold,
                timeout: *timeout,
                exact: *exact,
                into: renamed(into, map, shadow),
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
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::UiFind {
                name: rewrite_expr(name, map, shadow),
                role: rewrite_opt(role, map, shadow),
                app: rewrite_opt(app, map, shadow),
                index: rewrite_opt(index, map, shadow),
                exact: *exact,
                into: renamed(into, map, shadow),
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
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::UiExists {
                name: rewrite_expr(name, map, shadow),
                role: rewrite_opt(role, map, shadow),
                app: rewrite_opt(app, map, shadow),
                index: rewrite_opt(index, map, shadow),
                exact: *exact,
                into: renamed(into, map, shadow),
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
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::UiWait {
                name: rewrite_expr(name, map, shadow),
                role: rewrite_opt(role, map, shadow),
                app: rewrite_opt(app, map, shadow),
                index: rewrite_opt(index, map, shadow),
                exact: *exact,
                timeout: *timeout,
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::UiClick {
            target,
            role,
            app,
            index,
            exact,
            via,
        } => StmtKind::UiClick {
            target: rewrite_expr(target, map, shadow),
            role: rewrite_opt(role, map, shadow),
            app: rewrite_opt(app, map, shadow),
            index: rewrite_opt(index, map, shadow),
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
        } => StmtKind::UiType {
            name: rewrite_expr(name, map, shadow),
            text: rewrite_expr(text, map, shadow),
            role: rewrite_opt(role, map, shadow),
            app: rewrite_opt(app, map, shadow),
            index: rewrite_opt(index, map, shadow),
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
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::UiRead {
                name: rewrite_expr(name, map, shadow),
                role: rewrite_opt(role, map, shadow),
                app: rewrite_opt(app, map, shadow),
                index: rewrite_opt(index, map, shadow),
                exact: *exact,
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::UiList { app, into } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::UiList {
                app: rewrite_opt(app, map, shadow),
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::WinGuard(guard) => StmtKind::WinGuard(crate::WinGuard {
            target: rewrite_expr(&guard.target, map, shadow),
            mode: guard.mode,
            timeout: guard.timeout,
        }),
        StmtKind::ReadText { path, into } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::ReadText {
                path: rewrite_expr(path, map, shadow),
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::ReadLines { path, into } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::ReadLines {
                path: rewrite_expr(path, map, shadow),
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::ReadJson {
            path,
            into,
            floats_error,
        } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::ReadJson {
                path: rewrite_expr(path, map, shadow),
                into: renamed(into, map, shadow),
                floats_error: *floats_error,
            }
        }
        StmtKind::ReadCsv {
            path,
            into,
            header,
            delimiter,
        } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::ReadCsv {
                path: rewrite_expr(path, map, shadow),
                into: renamed(into, map, shadow),
                header: *header,
                delimiter: *delimiter,
            }
        }
        StmtKind::ParseJson {
            text,
            into,
            floats_error,
        } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::ParseJson {
                text: rewrite_expr(text, map, shadow),
                into: renamed(into, map, shadow),
                floats_error: *floats_error,
            }
        }
        StmtKind::Append { list, value } => StmtKind::Append {
            list: renamed(list, map, shadow),
            value: rewrite_expr(value, map, shadow),
        },
        StmtKind::WinExists { title, class, into } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::WinExists {
                title: rewrite_expr(title, map, shadow),
                class: class.as_ref().map(|expr| rewrite_expr(expr, map, shadow)),
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::WebExists {
            selector,
            state,
            timeout,
            into,
        } => {
            if !map.contains_key(into) {
                shadow.insert(into.clone());
            }
            StmtKind::WebExists {
                selector: rewrite_expr(selector, map, shadow),
                state: *state,
                timeout: *timeout,
                into: renamed(into, map, shadow),
            }
        }
        StmtKind::For {
            first,
            second,
            iterable,
            body,
            end_leading,
            end_trailing,
        } => {
            let iterable = rewrite_expr(iterable, map, shadow);
            let mut body_shadow = shadow.clone();
            body_shadow.insert(first.clone());
            if let Some(name) = second {
                body_shadow.insert(name.clone());
            }
            StmtKind::For {
                first: first.clone(),
                second: second.clone(),
                iterable,
                body: rewrite_stmts(body, map, &mut body_shadow),
                end_leading: end_leading.clone(),
                end_trailing: end_trailing.clone(),
            }
        }
        StmtKind::Try {
            body,
            else_body,
            else_leading,
            else_trailing,
            end_leading,
            end_trailing,
        } => {
            let mut try_shadow = shadow.clone();
            let mut else_shadow = shadow.clone();
            else_shadow.insert("error".to_owned());
            StmtKind::Try {
                body: rewrite_stmts(body, map, &mut try_shadow),
                else_body: rewrite_stmts(else_body, map, &mut else_shadow),
                else_leading: else_leading.clone(),
                else_trailing: else_trailing.clone(),
                end_leading: end_leading.clone(),
                end_trailing: end_trailing.clone(),
            }
        }
    }
}

fn renamed(name: &str, map: &HashMap<String, String>, shadow: &HashSet<String>) -> String {
    if shadow.contains(name) {
        name.to_owned()
    } else {
        map.get(name).cloned().unwrap_or_else(|| name.to_owned())
    }
}

fn rewrite_expr(expr: &Expr, map: &HashMap<String, String>, shadow: &HashSet<String>) -> Expr {
    match expr {
        Expr::Var { span, name } => Expr::Var {
            span: span.clone(),
            name: renamed(name, map, shadow),
        },
        Expr::String { span, parts } => Expr::String {
            span: span.clone(),
            parts: parts
                .iter()
                .map(|part| match part {
                    crate::Part::Group(inner) => {
                        crate::Part::Group(Box::new(rewrite_expr(inner, map, shadow)))
                    }
                    other => other.clone(),
                })
                .collect(),
        },
        Expr::List { span, items } => Expr::List {
            span: span.clone(),
            items: items
                .iter()
                .map(|item| rewrite_expr(item, map, shadow))
                .collect(),
        },
        Expr::Map { span, entries } => Expr::Map {
            span: span.clone(),
            entries: entries
                .iter()
                .map(|(key, value)| (key.clone(), rewrite_expr(value, map, shadow)))
                .collect(),
        },
        Expr::Field { span, base, field } => Expr::Field {
            span: span.clone(),
            base: Box::new(rewrite_expr(base, map, shadow)),
            field: field.clone(),
        },
        Expr::Index { span, base, index } => Expr::Index {
            span: span.clone(),
            base: Box::new(rewrite_expr(base, map, shadow)),
            index: Box::new(rewrite_expr(index, map, shadow)),
        },
        Expr::Unary { span, op, expr } => Expr::Unary {
            span: span.clone(),
            op: *op,
            expr: Box::new(rewrite_expr(expr, map, shadow)),
        },
        Expr::Binary {
            span,
            op,
            left,
            right,
        } => Expr::Binary {
            span: span.clone(),
            op: *op,
            left: Box::new(rewrite_expr(left, map, shadow)),
            right: Box::new(rewrite_expr(right, map, shadow)),
        },
        Expr::Call { span, name, args } => Expr::Call {
            span: span.clone(),
            name: name.clone(),
            args: args
                .iter()
                .map(|arg| rewrite_expr(arg, map, shadow))
                .collect(),
        },
        Expr::Builtin { span, name, args } => Expr::Builtin {
            span: span.clone(),
            name: name.clone(),
            args: args
                .iter()
                .map(|arg| rewrite_expr(arg, map, shadow))
                .collect(),
        },
        other => other.clone(),
    }
}

fn rewrite_opt(
    expr: &Option<Expr>,
    map: &HashMap<String, String>,
    shadow: &HashSet<String>,
) -> Option<Expr> {
    expr.as_ref().map(|expr| rewrite_expr(expr, map, shadow))
}

fn rewrite_region(
    region: &Option<(Expr, Expr, Expr, Expr)>,
    map: &HashMap<String, String>,
    shadow: &HashSet<String>,
) -> Option<(Expr, Expr, Expr, Expr)> {
    region.as_ref().map(|(x, y, w, h)| {
        (
            rewrite_expr(x, map, shadow),
            rewrite_expr(y, map, shadow),
            rewrite_expr(w, map, shadow),
            rewrite_expr(h, map, shadow),
        )
    })
}

fn collect(script: &Script) -> Vec<(Span, String)> {
    let mut found = Vec::new();
    collect_stmts(&script.stmts, &mut found);
    found
}

fn collect_stmts(stmts: &[Stmt], found: &mut Vec<(Span, String)>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Include { path } => found.push((stmt.span.clone(), path.clone())),
            StmtKind::If {
                then_body,
                else_body,
                ..
            } => {
                collect_stmts(then_body, found);
                collect_stmts(else_body, found);
            }
            StmtKind::RepeatCount { body, .. }
            | StmtKind::RepeatWhile { body, .. }
            | StmtKind::For { body, .. } => {
                collect_stmts(body, found);
            }
            StmtKind::Try {
                body, else_body, ..
            } => {
                collect_stmts(body, found);
                collect_stmts(else_body, found);
            }
            StmtKind::Fn { body, .. } => collect_stmts(body, found),
            _ => {}
        }
    }
}

fn splice(source: &str, mut replacements: Vec<(Span, String)>) -> String {
    replacements.sort_by_key(|(span, _)| span.start);
    let mut text = source.to_owned();
    for (span, replacement) in replacements.into_iter().rev() {
        let start = span.start.min(text.len());
        let end = span.end.min(text.len());
        let mut body = replacement;
        if !body.ends_with('\n') {
            body.push('\n');
        }
        text.replace_range(start..end, &body);
    }
    text
}

fn resolve(from: &Path, raw: &str) -> PathBuf {
    let path = Path::new(raw);
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        from.parent().unwrap_or(Path::new(".")).join(path)
    };
    normalize(&joined)
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "wand-include-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::create_dir_all(&path).expect("temp");
        path
    }

    #[test]
    fn no_include_keeps_the_original_bytes() {
        let source = "log \"a\"";
        let expanded = expand_includes(source, Path::new("script.wand")).unwrap();
        assert_eq!(expanded, source);
    }

    #[test]
    fn include_splices_a_relative_file() {
        let dir = scratch("ok");
        let inner = dir.join("lib.wand");
        fs::write(&inner, "$n = 1\n").unwrap();
        let outer = dir.join("main.wand");
        let source = "include \"lib.wand\"\nlog $n\n";
        fs::write(&outer, source).unwrap();
        let expanded = expand_includes(source, &outer).unwrap();
        assert!(expanded.contains("$n = 1"));
        assert!(expanded.contains("log $n"));
        assert!(!expanded.contains("include"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_include_uses_the_include_line() {
        let dir = scratch("missing");
        let outer = dir.join("main.wand");
        let source = "include \"gone.wand\"\n";
        let err = expand_includes(source, &outer).unwrap_err();
        assert!(err.errors[0].message.contains("cannot read gone.wand"));
        assert_eq!(err.errors[0].span.start, 0);
        assert_eq!(err.source, source);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn include_cycle_is_reported() {
        let dir = scratch("cycle");
        let a = dir.join("a.wand");
        let b = dir.join("b.wand");
        fs::write(&a, "include \"b.wand\"\n").unwrap();
        fs::write(&b, "include \"a.wand\"\n").unwrap();
        let err = expand_includes("include \"b.wand\"\n", &a).unwrap_err();
        assert!(err.errors[0].message.contains("include cycle"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nested_include_is_relative_to_its_own_file() {
        let dir = scratch("nested");
        let nested = dir.join("sub");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("leaf.wand"), "log \"leaf\"\n").unwrap();
        fs::write(dir.join("mid.wand"), "include \"sub/leaf.wand\"\n").unwrap();
        let outer = dir.join("main.wand");
        let expanded = expand_includes("include \"mid.wand\"\n", &outer).unwrap();
        assert!(expanded.contains("log \"leaf\""));
        let _ = fs::remove_dir_all(&dir);
    }
}
