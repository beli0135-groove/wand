use crate::Script;
use crate::ast::{
    BinOp, Button, CodeExpr, DurationMs, ElementState, Expr, GuardMode, HttpReq, LoadWait,
    MouseClick, Part, SelectBy, Stmt, StmtKind, UnaryOp, WebClick, WebFill, WebGoto, WebOpen,
    WebRead, WebSelect, WebTab, WebWait,
};
use crate::error::SyntaxError;
use crate::parser::parse;

const DEFAULT_TIMEOUT: DurationMs = DurationMs::from_millis(10_000);
const DEFAULT_ACTIVATE: DurationMs = DurationMs::from_millis(2_000);
const DEFAULT_MOVE: DurationMs = DurationMs::from_millis(300);
const DEFAULT_TYPE_DELAY: DurationMs = DurationMs::from_millis(12);
const DEFAULT_WEB_TYPE: DurationMs = DurationMs::from_millis(50);
const DEFAULT_DRAG: DurationMs = DurationMs::from_millis(500);
const DEFAULT_GUARD: DurationMs = DurationMs::from_millis(30_000);

pub fn format_source(source: &str) -> Result<String, Vec<SyntaxError>> {
    Ok(format_script(&parse(source)?))
}

pub fn format_script(script: &Script) -> String {
    let mut out = String::new();
    for stmt in &script.stmts {
        push_stmt(&mut out, stmt, 0);
    }
    for line in &script.trailing {
        push_comment(&mut out, line, 0);
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn push_stmt(out: &mut String, stmt: &Stmt, indent: usize) {
    for line in &stmt.leading {
        push_comment(out, line, indent);
    }
    match &stmt.kind {
        StmtKind::If {
            cond,
            then_body,
            else_body,
            else_leading,
            else_trailing,
            end_leading,
            end_trailing,
        } => {
            push_indent(out, indent);
            out.push_str("if ");
            push_expr(out, cond, 0, false);
            push_trailing(out, &stmt.trailing);
            out.push('\n');
            for child in then_body {
                push_stmt(out, child, indent + 1);
            }
            let has_else =
                !else_body.is_empty() || !else_leading.is_empty() || else_trailing.is_some();
            if has_else {
                for line in else_leading {
                    push_comment(out, line, indent);
                }
                push_indent(out, indent);
                out.push_str("else");
                push_trailing(out, else_trailing);
                out.push('\n');
                for child in else_body {
                    push_stmt(out, child, indent + 1);
                }
            }
            push_end(out, indent, end_leading, end_trailing);
        }
        StmtKind::RepeatCount {
            count,
            index,
            body,
            end_leading,
            end_trailing,
        } => {
            push_indent(out, indent);
            out.push_str("repeat ");
            push_expr(out, count, 0, false);
            if let Some(name) = index {
                out.push_str(" as $");
                out.push_str(name);
            }
            push_trailing(out, &stmt.trailing);
            out.push('\n');
            for child in body {
                push_stmt(out, child, indent + 1);
            }
            push_end(out, indent, end_leading, end_trailing);
        }
        StmtKind::Fn {
            name,
            params,
            body,
            end_leading,
            end_trailing,
        } => {
            push_indent(out, indent);
            out.push_str("fn ");
            out.push_str(name);
            out.push('(');
            for (index, param) in params.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                if param.optional {
                    out.push('?');
                }
                if param.by_ref {
                    out.push('&');
                }
                out.push('$');
                out.push_str(&param.name);
                if let Some(default) = &param.default {
                    out.push_str(" = ");
                    push_expr(out, default, 0, false);
                }
            }
            out.push(')');
            push_trailing(out, &stmt.trailing);
            out.push('\n');
            for child in body {
                push_stmt(out, child, indent + 1);
            }
            push_end(out, indent, end_leading, end_trailing);
        }
        StmtKind::RepeatWhile {
            cond,
            body,
            end_leading,
            end_trailing,
        } => {
            push_indent(out, indent);
            out.push_str("repeat while ");
            push_expr(out, cond, 0, false);
            push_trailing(out, &stmt.trailing);
            out.push('\n');
            for child in body {
                push_stmt(out, child, indent + 1);
            }
            push_end(out, indent, end_leading, end_trailing);
        }
        StmtKind::For {
            first,
            second,
            iterable,
            body,
            end_leading,
            end_trailing,
        } => {
            push_indent(out, indent);
            out.push_str("for $");
            out.push_str(first);
            if let Some(name) = second {
                out.push_str(", $");
                out.push_str(name);
            }
            out.push_str(" in ");
            push_expr(out, iterable, 0, false);
            push_trailing(out, &stmt.trailing);
            out.push('\n');
            for child in body {
                push_stmt(out, child, indent + 1);
            }
            push_end(out, indent, end_leading, end_trailing);
        }
        StmtKind::Try {
            body,
            else_body,
            else_leading,
            else_trailing,
            end_leading,
            end_trailing,
            ..
        } => {
            push_indent(out, indent);
            out.push_str("try");
            push_trailing(out, &stmt.trailing);
            out.push('\n');
            for child in body {
                push_stmt(out, child, indent + 1);
            }
            for line in else_leading {
                push_comment(out, line, indent);
            }
            push_indent(out, indent);
            out.push_str("else");
            push_trailing(out, else_trailing);
            out.push('\n');
            for child in else_body {
                push_stmt(out, child, indent + 1);
            }
            push_end(out, indent, end_leading, end_trailing);
        }
        StmtKind::Shell {
            lines,
            into,
            status,
            end_trailing,
        } => {
            push_indent(out, indent);
            out.push_str("@shell");
            push_trailing(out, &stmt.trailing);
            out.push('\n');
            for line in lines {
                if shell_line_blank(line) {
                    out.push('\n');
                } else {
                    push_indent(out, indent + 1);
                    push_shell_line(out, line);
                    out.push('\n');
                }
            }
            push_indent(out, indent);
            out.push_str("@endshell");
            if let Some(name) = into {
                out.push_str(" into $");
                out.push_str(name);
            }
            if let Some(name) = status {
                out.push_str(" status=$");
                out.push_str(name);
            }
            push_trailing(out, end_trailing);
            out.push('\n');
        }
        other => {
            push_indent(out, indent);
            push_simple(out, other);
            push_trailing(out, &stmt.trailing);
            out.push('\n');
        }
    }
}

fn push_end(out: &mut String, indent: usize, leading: &[String], trailing: &Option<String>) {
    for line in leading {
        push_comment(out, line, indent);
    }
    push_indent(out, indent);
    out.push_str("end");
    push_trailing(out, trailing);
    out.push('\n');
}

fn push_comment(out: &mut String, line: &str, indent: usize) {
    if line.is_empty() {
        out.push('\n');
        return;
    }
    push_indent(out, indent);
    out.push_str(line);
    out.push('\n');
}

fn push_trailing(out: &mut String, comment: &Option<String>) {
    if let Some(comment) = comment {
        out.push(' ');
        out.push_str(comment);
    }
}

fn push_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push_str("  ");
    }
}

fn push_simple(out: &mut String, kind: &StmtKind) {
    match kind {
        StmtKind::Fn { .. } => {}
        StmtKind::Assign { name, expr } => {
            out.push('$');
            out.push_str(name);
            out.push_str(" = ");
            push_expr(out, expr, 0, false);
        }
        StmtKind::Sleep { dur } => {
            out.push_str("sleep ");
            push_dur(out, *dur);
        }
        StmtKind::Log { expr, file } => {
            out.push_str("log ");
            push_expr(out, expr, 0, false);
            if let Some(file) = file {
                out.push_str(" file=");
                push_expr(out, file, 0, false);
            }
        }
        StmtKind::Print { expr } => {
            out.push_str("print ");
            push_expr(out, expr, 0, false);
        }
        StmtKind::Input { prompt, into } => {
            out.push_str("input ");
            push_expr(out, prompt, 0, false);
            out.push_str(" into $");
            out.push_str(into);
        }
        StmtKind::Printf { format, args } => {
            out.push_str("printf ");
            push_expr(out, format, 0, false);
            for arg in args {
                out.push(' ');
                push_expr(out, arg, 0, false);
            }
        }
        StmtKind::Local { name, expr } => {
            out.push_str("local $");
            out.push_str(name);
            if let Some(expr) = expr {
                out.push_str(" = ");
                push_expr(out, expr, 0, false);
            }
        }
        StmtKind::Return { expr } => {
            out.push_str("return ");
            push_expr(out, expr, 0, false);
        }
        StmtKind::Call { name, args } => {
            out.push_str(name);
            push_call_args(out, args);
        }
        StmtKind::Import { path } => {
            out.push_str("import ");
            push_expr(
                out,
                &Expr::String {
                    span: 0..0,
                    parts: vec![Part::Lit(path.clone())],
                },
                0,
                false,
            );
        }
        StmtKind::Exit { code } => {
            out.push_str("exit");
            match code {
                CodeExpr::Lit(0) => {}
                CodeExpr::Lit(value) => {
                    out.push(' ');
                    out.push_str(&value.to_string());
                }
                CodeExpr::Var { name, .. } => {
                    out.push_str(" $");
                    out.push_str(name);
                }
            }
        }
        StmtKind::WebOpen(open) => push_open(out, open),
        StmtKind::WebClose => out.push_str("web.close"),
        StmtKind::WebGoto(goto) => push_goto(out, goto),
        StmtKind::WebClick(click) => push_click(out, click),
        StmtKind::WebFill(fill) => push_fill(out, fill),
        StmtKind::WebWait(wait) => push_wait(out, wait),
        StmtKind::WebRead(read) => push_read(out, read),
        StmtKind::WebSelect(select) => push_select(out, select),
        StmtKind::MouseMove(move_) => {
            out.push_str("mouse.move ");
            push_expr(out, &move_.x, 0, false);
            out.push(' ');
            push_expr(out, &move_.y, 0, false);
            push_dur_opt(out, "dur", move_.dur, DEFAULT_MOVE);
            if move_.relative {
                out.push_str(" rel");
            }
            if move_.human {
                out.push_str(" human");
            }
        }
        StmtKind::MouseDrag(drag) => {
            out.push_str("mouse.drag ");
            push_expr(out, &drag.x1, 0, false);
            out.push(' ');
            push_expr(out, &drag.y1, 0, false);
            out.push(' ');
            push_expr(out, &drag.x2, 0, false);
            out.push(' ');
            push_expr(out, &drag.y2, 0, false);
            push_dur_opt(out, "dur", drag.dur, DEFAULT_DRAG);
            if drag.human {
                out.push_str(" human");
            }
        }
        StmtKind::MouseScroll(scroll) => {
            out.push_str("mouse.scroll ");
            push_expr(out, &scroll.dy, 0, false);
            if let Some(dx) = &scroll.dx {
                out.push(' ');
                push_expr(out, dx, 0, false);
            }
        }
        StmtKind::WebType(typed) => {
            out.push_str("web.type ");
            push_expr(out, &typed.selector, 0, false);
            out.push(' ');
            push_expr(out, &typed.text, 0, false);
            push_dur_opt(out, "delay", typed.delay, DEFAULT_WEB_TYPE);
        }
        StmtKind::WebPress(press) => {
            out.push_str("web.press ");
            push_word(out, &press.key);
            if let Some(selector) = &press.selector {
                out.push(' ');
                push_expr(out, selector, 0, false);
            }
        }
        StmtKind::WebScreenshot(shot) => {
            out.push_str("web.screenshot ");
            push_expr(out, &shot.path, 0, false);
            if let Some(selector) = &shot.selector {
                out.push(' ');
                push_expr(out, selector, 0, false);
            }
        }
        StmtKind::WebEval(eval) => {
            out.push_str("web.eval ");
            push_expr(out, &eval.source, 0, false);
            if eval.json {
                out.push_str(" json");
            }
            if let Some(into) = &eval.into {
                push_into(out, into);
            }
        }
        StmtKind::WebMove(mv) => {
            out.push_str("web.move ");
            push_expr(out, &mv.selector, 0, false);
            if mv.human {
                out.push_str(" human");
            }
            if let Some((Expr::Int { value: x, .. }, Expr::Int { value: y, .. })) = &mv.offset {
                out.push_str(" offset=");
                push_lit(out, &format!("{x},{y}"));
            }
        }
        StmtKind::WebBringToFront => out.push_str("web.bring_to_front"),
        StmtKind::WebTabs { into } => {
            out.push_str("web.tabs");
            push_into(out, into);
        }
        StmtKind::WebTab(tab) => {
            out.push_str("web.tab");
            match tab {
                WebTab::Index(index) => {
                    out.push(' ');
                    push_expr(out, index, 0, false);
                }
                WebTab::Title(title) => {
                    out.push_str(" title=");
                    push_expr(out, title, 0, false);
                }
                WebTab::Url(url) => {
                    out.push_str(" url=");
                    push_expr(out, url, 0, false);
                }
                WebTab::New(url) => {
                    out.push_str(" new ");
                    push_expr(out, url, 0, false);
                }
                WebTab::Close => out.push_str(" close"),
            }
        }
        StmtKind::WebFrame { main, selector } => {
            out.push_str("web.frame");
            if *main {
                out.push_str(" main");
            } else if let Some(selector) = selector {
                out.push(' ');
                push_expr(out, selector, 0, false);
            }
        }
        StmtKind::WebDialog { accept, prompt } => {
            out.push_str(if *accept {
                "web.dialog accept"
            } else {
                "web.dialog dismiss"
            });
            if let Some(prompt) = prompt {
                out.push_str(" prompt=");
                push_expr(out, prompt, 0, false);
            }
        }
        StmtKind::WebUpload { selector, paths } => {
            out.push_str("web.upload ");
            push_expr(out, selector, 0, false);
            for path in paths {
                out.push(' ');
                push_expr(out, path, 0, false);
            }
        }
        StmtKind::WebDownload { dir, timeout, into } => {
            out.push_str("web.download");
            if let Some(dir) = dir {
                out.push_str(" dir=");
                push_expr(out, dir, 0, false);
            }
            push_dur_opt(out, "timeout", *timeout, DurationMs::from_millis(60_000));
            push_into(out, into);
        }
        StmtKind::MouseClick(click) => push_mouse(out, click),
        StmtKind::MouseDown(hold) => push_hold(out, "mouse.down", hold.button),
        StmtKind::MouseUp(hold) => push_hold(out, "mouse.up", hold.button),
        StmtKind::KbType(typing) => {
            out.push_str("kb.type ");
            push_expr(out, &typing.text, 0, false);
            push_dur_opt(out, "delay", typing.delay, DEFAULT_TYPE_DELAY);
        }
        StmtKind::KbKey { key } => {
            out.push_str("kb.key ");
            push_word(out, key);
        }
        StmtKind::KbHotkey { combo } => {
            out.push_str("kb.hotkey ");
            push_word(out, combo);
        }
        StmtKind::Break => out.push_str("break"),
        StmtKind::Include { path } => {
            out.push_str("include ");
            push_lit(out, path);
        }
        StmtKind::Assert { cond, message } => {
            out.push_str("assert ");
            push_expr(out, cond, 0, false);
            if let Some(message) = message {
                out.push(' ');
                push_expr(out, message, 0, false);
            }
        }
        StmtKind::SaveText { path, text, append } => {
            out.push_str("save.text ");
            push_expr(out, path, 0, false);
            out.push(' ');
            push_expr(out, text, 0, false);
            if *append {
                out.push_str(" append");
            }
        }
        StmtKind::SaveCsv {
            path,
            row,
            header,
            append,
        } => {
            out.push_str("save.csv ");
            push_expr(out, path, 0, false);
            out.push(' ');
            push_expr(out, row, 0, false);
            if let Some(header) = header {
                out.push_str(" header=");
                push_expr(out, header, 0, false);
            }
            if *append {
                out.push_str(" append");
            }
        }
        StmtKind::SaveJson {
            path,
            value,
            append,
        } => {
            out.push_str("save.json ");
            push_expr(out, path, 0, false);
            out.push(' ');
            push_expr(out, value, 0, false);
            if *append {
                out.push_str(" append");
            }
        }
        StmtKind::WinFind {
            title,
            class,
            pid,
            into,
        } => {
            out.push_str("win.find ");
            push_expr(out, title, 0, false);
            if let Some(class) = class {
                out.push_str(" class=");
                push_expr(out, class, 0, false);
            }
            if let Some(pid) = pid {
                out.push_str(" pid=");
                push_expr(out, pid, 0, false);
            }
            push_into(out, into);
        }
        StmtKind::WinActivate { target, timeout } => {
            out.push_str("win.activate ");
            push_expr(out, target, 0, false);
            push_dur_opt(out, "timeout", *timeout, DEFAULT_ACTIVATE);
        }
        StmtKind::WinWait {
            title,
            class,
            timeout,
            into,
        } => {
            out.push_str("win.wait ");
            push_expr(out, title, 0, false);
            if let Some(class) = class {
                out.push_str(" class=");
                push_expr(out, class, 0, false);
            }
            push_dur_opt(out, "timeout", *timeout, DEFAULT_TIMEOUT);
            if let Some(into) = into {
                push_into(out, into);
            }
        }
        StmtKind::WinActive { into } => {
            out.push_str("win.active");
            push_into(out, into);
        }
        StmtKind::WinList { into } => {
            out.push_str("win.list");
            if let Some(into) = into {
                push_into(out, into);
            }
        }
        StmtKind::WinClose { target } => {
            out.push_str("win.close ");
            push_expr(out, target, 0, false);
        }
        StmtKind::WinMinimize { target } => {
            out.push_str("win.minimize ");
            push_expr(out, target, 0, false);
        }
        StmtKind::WinMove { target, x, y } => {
            out.push_str("win.move ");
            push_expr(out, target, 0, false);
            out.push(' ');
            push_expr(out, x, 0, false);
            out.push(' ');
            push_expr(out, y, 0, false);
        }
        StmtKind::WinResize { target, w, h } => {
            out.push_str("win.resize ");
            push_expr(out, target, 0, false);
            out.push(' ');
            push_expr(out, w, 0, false);
            out.push(' ');
            push_expr(out, h, 0, false);
        }
        StmtKind::WinMaximize { target, on } => {
            out.push_str("win.maximize ");
            push_expr(out, target, 0, false);
            if !*on {
                out.push_str(" off");
            }
        }
        StmtKind::WinWorkspace { target, workspace } => {
            out.push_str("win.workspace ");
            push_expr(out, target, 0, false);
            out.push(' ');
            push_expr(out, workspace, 0, false);
        }
        StmtKind::ScreenShot { path, region } => {
            out.push_str("screen.shot ");
            push_expr(out, path, 0, false);
            push_region(out, region);
        }
        StmtKind::ScreenPixel { x, y, into } => {
            out.push_str("screen.pixel ");
            push_expr(out, x, 0, false);
            out.push(' ');
            push_expr(out, y, 0, false);
            push_into(out, into);
        }
        StmtKind::ScreenFind {
            path,
            region,
            threshold,
            timeout,
            exact,
            into,
        } => {
            out.push_str("screen.find ");
            push_expr(out, path, 0, false);
            push_region(out, region);
            if *threshold != 900 {
                out.push_str(" threshold=");
                out.push_str(&threshold.to_string());
            }
            push_dur_opt(out, "timeout", *timeout, DurationMs::from_millis(0));
            if *exact {
                out.push_str(" exact");
            }
            push_into(out, into);
        }
        StmtKind::UiFind {
            name,
            role,
            app,
            index,
            exact,
            into,
        } => {
            out.push_str("ui.find ");
            push_expr(out, name, 0, false);
            push_ui_opts(out, role, app, index, *exact);
            push_into(out, into);
        }
        StmtKind::UiExists {
            name,
            role,
            app,
            index,
            exact,
            into,
        } => {
            out.push_str("ui.exists ");
            push_expr(out, name, 0, false);
            push_ui_opts(out, role, app, index, *exact);
            push_into(out, into);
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
            out.push_str("ui.wait ");
            push_expr(out, name, 0, false);
            push_ui_opts(out, role, app, index, *exact);
            push_dur_opt(out, "timeout", *timeout, DurationMs::from_millis(10_000));
            push_into(out, into);
        }
        StmtKind::UiClick {
            target,
            role,
            app,
            index,
            exact,
            via,
        } => {
            out.push_str("ui.click ");
            push_expr(out, target, 0, false);
            push_ui_opts(out, role, app, index, *exact);
            match via {
                crate::UiVia::Action => out.push_str(" via=action"),
                crate::UiVia::Mouse => out.push_str(" via=mouse"),
                crate::UiVia::Auto => {}
            }
        }
        StmtKind::UiType {
            name,
            text,
            role,
            app,
            index,
            exact,
        } => {
            out.push_str("ui.type ");
            push_expr(out, name, 0, false);
            out.push(' ');
            push_expr(out, text, 0, false);
            push_ui_opts(out, role, app, index, *exact);
        }
        StmtKind::UiRead {
            name,
            role,
            app,
            index,
            exact,
            into,
        } => {
            out.push_str("ui.read ");
            push_expr(out, name, 0, false);
            push_ui_opts(out, role, app, index, *exact);
            push_into(out, into);
        }
        StmtKind::UiList { app, into } => {
            out.push_str("ui.list");
            if let Some(app) = app {
                out.push_str(" app=");
                push_expr(out, app, 0, false);
            }
            push_into(out, into);
        }
        StmtKind::WinGuard(guard) => {
            out.push_str("win.guard ");
            push_expr(out, &guard.target, 0, false);
            if guard.mode != GuardMode::Refocus {
                out.push_str(" mode=");
                out.push_str(match guard.mode {
                    GuardMode::Refocus => "refocus",
                    GuardMode::Pause => "pause",
                    GuardMode::Fail => "fail",
                });
            }
            push_dur_opt(out, "timeout", guard.timeout, DEFAULT_GUARD);
        }
        StmtKind::WinGuardOff => out.push_str("win.guard off"),
        StmtKind::Http(req) => push_http(out, req),
        StmtKind::ClipGet { into } => {
            out.push_str("clip.get");
            push_into(out, into);
        }
        StmtKind::ClipSet { text } => {
            out.push_str("clip.set ");
            push_expr(out, text, 0, false);
        }
        StmtKind::ClipClear => out.push_str("clip.clear"),
        StmtKind::ReadText { path, into } => {
            out.push_str("read.text ");
            push_expr(out, path, 0, false);
            push_into(out, into);
        }
        StmtKind::ReadLines { path, into } => {
            out.push_str("read.lines ");
            push_expr(out, path, 0, false);
            push_into(out, into);
        }
        StmtKind::ReadJson {
            path,
            into,
            floats_error,
        } => {
            out.push_str("read.json ");
            push_expr(out, path, 0, false);
            push_into(out, into);
            if *floats_error {
                out.push_str(" floats=error");
            }
        }
        StmtKind::ReadCsv {
            path,
            into,
            header,
            delimiter,
        } => {
            out.push_str("read.csv ");
            push_expr(out, path, 0, false);
            push_into(out, into);
            if !*header {
                out.push_str(" header=false");
            }
            if *delimiter != ',' {
                out.push_str(" delimiter=");
                if *delimiter == '\t' {
                    push_lit(out, "\\t");
                } else {
                    push_lit(out, &delimiter.to_string());
                }
            }
        }
        StmtKind::ParseJson {
            text,
            into,
            floats_error,
        } => {
            out.push_str("parse.json ");
            push_expr(out, text, 0, false);
            push_into(out, into);
            if *floats_error {
                out.push_str(" floats=error");
            }
        }
        StmtKind::Append { list, value } => {
            out.push_str("append &$");
            out.push_str(list);
            out.push(' ');
            push_expr(out, value, 0, false);
        }
        StmtKind::WinExists { title, class, into } => {
            out.push_str("win.exists ");
            push_expr(out, title, 0, false);
            if let Some(class) = class {
                out.push_str(" class=");
                push_expr(out, class, 0, false);
            }
            push_into(out, into);
        }
        StmtKind::WebExists {
            selector,
            state,
            timeout,
            into,
        } => {
            out.push_str("web.exists ");
            push_expr(out, selector, 0, false);
            if *state != ElementState::Attached {
                out.push_str(" state=");
                out.push_str(match state {
                    ElementState::Visible => "visible",
                    ElementState::Hidden => "hidden",
                    ElementState::Attached => "attached",
                });
            }
            push_dur_opt(out, "timeout", *timeout, DurationMs::from_millis(0));
            push_into(out, into);
        }
        StmtKind::Shell { .. }
        | StmtKind::If { .. }
        | StmtKind::RepeatCount { .. }
        | StmtKind::RepeatWhile { .. }
        | StmtKind::For { .. }
        | StmtKind::Try { .. } => {}
    }
}

fn push_open(out: &mut String, open: &WebOpen) {
    out.push_str("web.open");
    if open.browser != "chromium" {
        out.push_str(" browser=");
        push_word(out, &open.browser);
    }
    if let Some(profile) = &open.profile {
        out.push_str(" profile=");
        push_expr(out, profile, 0, false);
    }
    if let Some(attach) = &open.attach {
        out.push_str(" attach=");
        push_expr(out, attach, 0, false);
    }
    if open.headless {
        out.push_str(" headless=true");
    }
}

fn push_goto(out: &mut String, goto: &WebGoto) {
    out.push_str("web.goto ");
    push_expr(out, &goto.url, 0, false);
    if goto.wait == LoadWait::Idle {
        out.push_str(" wait=idle");
    }
}

fn push_click(out: &mut String, click: &WebClick) {
    out.push_str("web.click ");
    push_expr(out, &click.selector, 0, false);
    if click.button != Button::Left {
        out.push_str(" button=");
        out.push_str(button_name(click.button));
    }
    if click.count != 1 {
        out.push_str(" count=");
        out.push_str(&click.count.to_string());
    }
    push_dur_opt(out, "timeout", click.timeout, DEFAULT_TIMEOUT);
}

fn push_fill(out: &mut String, fill: &WebFill) {
    out.push_str("web.fill ");
    push_expr(out, &fill.selector, 0, false);
    out.push(' ');
    push_expr(out, &fill.text, 0, false);
    push_dur_opt(out, "timeout", fill.timeout, DEFAULT_TIMEOUT);
    if fill.secret {
        out.push_str(" secret");
    }
}

fn push_ui_opts(
    out: &mut String,
    role: &Option<Expr>,
    app: &Option<Expr>,
    index: &Option<Expr>,
    exact: bool,
) {
    if let Some(role) = role {
        out.push_str(" role=");
        push_expr(out, role, 0, false);
    }
    if let Some(app) = app {
        out.push_str(" app=");
        push_expr(out, app, 0, false);
    }
    if let Some(index) = index {
        out.push_str(" index=");
        push_expr(out, index, 0, false);
    }
    if exact {
        out.push_str(" exact");
    }
}

fn push_region(out: &mut String, region: &Option<(Expr, Expr, Expr, Expr)>) {
    if let Some((x, y, w, h)) = region
        && let (
            Expr::Int { value: x, .. },
            Expr::Int { value: y, .. },
            Expr::Int { value: w, .. },
            Expr::Int { value: h, .. },
        ) = (x, y, w, h)
    {
        out.push_str(" region=");
        out.push_str(&format!("{x},{y},{w},{h}"));
    }
}

fn push_wait(out: &mut String, wait: &WebWait) {
    out.push_str("web.wait_for ");
    push_expr(out, &wait.selector, 0, false);
    if wait.state != ElementState::Visible {
        out.push_str(" state=");
        out.push_str(match wait.state {
            ElementState::Visible => "visible",
            ElementState::Hidden => "hidden",
            ElementState::Attached => "attached",
        });
    }
    push_dur_opt(out, "timeout", wait.timeout, DEFAULT_TIMEOUT);
}

fn push_read(out: &mut String, read: &WebRead) {
    out.push_str("web.read ");
    push_expr(out, &read.selector, 0, false);
    if let Some(attr) = &read.attr {
        out.push_str(" attr=");
        push_word(out, attr);
    }
    push_dur_opt(out, "timeout", read.timeout, DEFAULT_TIMEOUT);
    push_into(out, &read.into);
}

fn push_select(out: &mut String, select: &WebSelect) {
    out.push_str("web.select ");
    push_expr(out, &select.selector, 0, false);
    out.push(' ');
    push_expr(out, &select.value, 0, false);
    if select.by == SelectBy::Label {
        out.push_str(" by=label");
    }
    push_dur_opt(out, "timeout", select.timeout, DEFAULT_TIMEOUT);
}

fn push_mouse(out: &mut String, click: &MouseClick) {
    let name = match (click.button, click.count) {
        (Button::Left, 2) => "mouse.double_click",
        (Button::Right, 1) => "mouse.right_click",
        _ => "mouse.click",
    };
    out.push_str(name);
    if let Some((x, y)) = &click.at {
        out.push(' ');
        push_expr(out, x, 0, false);
        out.push(' ');
        push_expr(out, y, 0, false);
    }
    if name == "mouse.click" && click.button != Button::Left {
        out.push_str(" button=");
        out.push_str(button_name(click.button));
    }
    if name == "mouse.click" && click.count != 1 {
        out.push_str(" count=");
        out.push_str(&click.count.to_string());
    }
}

fn push_hold(out: &mut String, name: &str, button: Button) {
    out.push_str(name);
    if button != Button::Left {
        out.push_str(" button=");
        out.push_str(button_name(button));
    }
}

fn push_into(out: &mut String, name: &str) {
    out.push_str(" into $");
    out.push_str(name);
}

fn push_http(out: &mut String, req: &HttpReq) {
    out.push_str("http.");
    out.push_str(req.method.as_str());
    out.push(' ');
    push_expr(out, &req.url, 0, false);
    if let Some(body) = &req.body {
        out.push_str(" body=");
        push_expr(out, body, 0, false);
    }
    if let Some(json_body) = &req.json_body {
        out.push_str(" json_body=");
        push_expr(out, json_body, 0, false);
    }
    for header in &req.headers {
        out.push_str(" header=");
        push_expr(out, header, 0, false);
    }
    if let Some(headers) = &req.headers_map {
        out.push_str(" headers=");
        push_expr(out, headers, 0, false);
    }
    if let Some(query) = &req.query {
        out.push_str(" query=");
        push_expr(out, query, 0, false);
    }
    push_dur_opt(out, "timeout", req.timeout, DurationMs::from_millis(30_000));
    if !req.follow {
        out.push_str(" follow=false");
    }
    if req.json {
        out.push_str(" json");
    }
    if req.floats_error {
        out.push_str(" floats=error");
    }
    if req.fail {
        out.push_str(" fail=true");
    }
    push_into(out, &req.into);
}

fn push_dur_opt(out: &mut String, name: &str, dur: DurationMs, default: DurationMs) {
    if dur == default {
        return;
    }
    out.push(' ');
    out.push_str(name);
    out.push('=');
    push_dur(out, dur);
}

fn push_dur(out: &mut String, dur: DurationMs) {
    let ms = dur.as_millis();
    if ms != 0 && ms.is_multiple_of(60_000) {
        out.push_str(&(ms / 60_000).to_string());
        out.push('m');
    } else if ms != 0 && ms.is_multiple_of(1_000) {
        out.push_str(&(ms / 1_000).to_string());
        out.push('s');
    } else {
        out.push_str(&ms.to_string());
        out.push_str("ms");
    }
}

fn button_name(button: Button) -> &'static str {
    match button {
        Button::Left => "left",
        Button::Right => "right",
        Button::Middle => "middle",
    }
}

fn push_word(out: &mut String, word: &str) {
    if is_bare_word(word) {
        out.push_str(word);
    } else {
        push_lit(out, word);
    }
}

fn is_bare_word(word: &str) -> bool {
    let mut parts = word.split('+');
    parts.all(|part| {
        let mut chars = part.chars();
        match chars.next() {
            Some(ch) if ch.is_ascii_alphabetic() || ch == '_' => {}
            _ => return false,
        }
        chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    }) && word.split('+').any(|part| !part.is_empty())
}

fn push_expr(out: &mut String, expr: &Expr, parent: u8, right: bool) {
    if needs_paren(expr, parent, right) {
        out.push('(');
        push_expr_body(out, expr);
        out.push(')');
    } else {
        push_expr_body(out, expr);
    }
}

fn push_expr_body(out: &mut String, expr: &Expr) {
    match expr {
        Expr::String { parts, .. } => push_parts(out, parts),
        Expr::Int { value, .. } => out.push_str(&value.to_string()),
        Expr::Bool { value, .. } => out.push_str(if *value { "true" } else { "false" }),
        Expr::Var { name, .. } => {
            out.push('$');
            out.push_str(name);
        }
        Expr::Env { name, .. } => {
            out.push_str("$env.");
            out.push_str(name);
        }
        Expr::List { items, .. } => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                push_expr(out, item, 0, false);
            }
            out.push(']');
        }
        Expr::Map { entries, .. } => {
            out.push('{');
            for (index, (key, value)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                if is_ident(key) {
                    out.push_str(key);
                } else {
                    push_lit(out, key);
                }
                out.push_str(": ");
                push_expr(out, value, 0, false);
            }
            out.push('}');
        }
        Expr::Now { .. } => out.push_str("now()"),
        Expr::Builtin { name, args, .. } => {
            out.push_str(name);
            push_call_args(out, args);
        }
        Expr::Field { base, field, .. } => {
            push_expr(out, base, FIELD_PREC, false);
            out.push('.');
            out.push_str(field);
        }
        Expr::Index { base, index, .. } => {
            push_expr(out, base, FIELD_PREC, false);
            out.push('[');
            push_expr(out, index, 0, false);
            out.push(']');
        }
        Expr::Unary {
            op: UnaryOp::Not,
            expr,
            ..
        } => {
            out.push_str("not ");
            push_expr(out, expr, NOT_PREC, false);
        }
        Expr::Null { .. } => out.push_str("null"),
        Expr::Call { name, args, .. } => {
            out.push_str(name);
            push_call_args(out, args);
        }
        Expr::Param { index, .. } => {
            out.push_str("$param[");
            out.push_str(&index.to_string());
            out.push(']');
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let prec = bin_prec(*op);
            push_expr(out, left, prec, false);
            out.push(' ');
            out.push_str(bin_text(*op));
            out.push(' ');
            push_expr(out, right, prec, true);
        }
    }
}

const NOT_PREC: u8 = 3;
const FIELD_PREC: u8 = 9;

fn needs_paren(expr: &Expr, parent: u8, right: bool) -> bool {
    let prec = expr_prec(expr);
    if prec > parent {
        return false;
    }
    if prec < parent {
        return true;
    }
    match expr {
        Expr::Binary { op, .. } if is_comparison(*op) => true,
        Expr::Binary { .. } => right,
        _ => false,
    }
}

fn expr_prec(expr: &Expr) -> u8 {
    match expr {
        Expr::Binary { op, .. } => bin_prec(*op),
        Expr::Unary { .. } => NOT_PREC,
        Expr::Field { .. } | Expr::Index { .. } => FIELD_PREC,
        _ => 10,
    }
}

fn bin_prec(op: BinOp) -> u8 {
    match op {
        BinOp::Or => 1,
        BinOp::And => 2,
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => 4,
        BinOp::Add | BinOp::Sub => 5,
        BinOp::Mul | BinOp::Div | BinOp::Rem => 6,
    }
}

fn is_comparison(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge
    )
}

fn bin_text(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Gt => ">",
        BinOp::Le => "<=",
        BinOp::Ge => ">=",
        BinOp::And => "and",
        BinOp::Or => "or",
    }
}

fn push_call_args(out: &mut String, args: &[Expr]) {
    out.push('(');
    for (index, arg) in args.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        push_expr(out, arg, 0, false);
    }
    out.push(')');
}

fn push_parts(out: &mut String, parts: &[Part]) {
    out.push('"');
    for part in parts {
        match part {
            Part::Lit(lit) => push_escaped(out, lit),
            Part::Var { name, .. } | Part::Env { name, .. } => {
                out.push('$');
                out.push_str(name);
            }
            Part::Group(expr) => {
                out.push_str("{{");
                push_expr(out, expr, 0, false);
                out.push_str("}}");
            }
        }
    }
    out.push('"');
}

fn push_lit(out: &mut String, text: &str) {
    push_parts(out, &[Part::Lit(text.to_owned())]);
}

fn shell_line_blank(parts: &[Part]) -> bool {
    parts
        .iter()
        .all(|part| matches!(part, Part::Lit(text) if text.is_empty()))
}

fn push_shell_line(out: &mut String, parts: &[Part]) {
    for part in parts {
        match part {
            Part::Lit(lit) => {
                let chars: Vec<char> = lit.chars().collect();
                let mut index = 0;
                while index < chars.len() {
                    if chars[index] == '{' && chars.get(index + 1) == Some(&'{') {
                        out.push_str("\\{{");
                        index += 2;
                    } else {
                        out.push(chars[index]);
                        index += 1;
                    }
                }
            }
            Part::Var { name, .. } | Part::Env { name, .. } => {
                out.push_str("{{$");
                out.push_str(name);
                out.push_str("}}");
            }
            Part::Group(expr) => {
                out.push_str("{{");
                push_expr(out, expr, 0, false);
                out.push_str("}}");
            }
        }
    }
}

fn push_escaped(out: &mut String, text: &str) {
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '{' && chars.get(index + 1) == Some(&'{') {
            out.push_str("\\{{");
            index += 2;
            continue;
        }
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
        index += 1;
    }
}

fn is_ident(text: &str) -> bool {
    let mut chars = text.chars();
    match chars.next() {
        Some(ch) if ch.is_ascii_alphabetic() || ch == '_' => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messy_script_becomes_canonical_and_stays_there() {
        let source = "# keep me\n\n$n=1+2*3\nif $n>0 # yes\nprint \"hi {{$n}}\" # trailing\nelse # other\nprint \"no\"\nend # done\n\nrepeat 2 as $i\nprint $i\nend\n";
        let expected = "# keep me\n\n$n = 1 + 2 * 3\nif $n > 0 # yes\n  print \"hi {{$n}}\" # trailing\nelse # other\n  print \"no\"\nend # done\n\nrepeat 2 as $i\n  print $i\nend\n";
        let once = format_source(source).unwrap();
        assert_eq!(once, expected);
        assert_eq!(format_source(&once).unwrap(), once);
    }

    #[test]
    fn parentheses_follow_precedence() {
        let source = "$a = ($n + 2) * 3\n$b = not $ok == true\n$c = \"hi {{$n + 1}}\"\n";
        let formatted = format_source(source).unwrap();
        assert!(formatted.contains("$a = ($n + 2) * 3"));
        assert!(formatted.contains("$b = not $ok == true"));
        assert!(formatted.contains("$c = \"hi {{$n + 1}}\""));
        assert_eq!(format_source(&formatted).unwrap(), formatted);
    }

    #[test]
    fn defaults_are_omitted_and_words_stay_tight() {
        let source = "web.open headless=false\nweb.click \"#ok\" timeout=10s button=left count=1\nmouse.move 1 2 dur=300ms\nexit 0\nkb.hotkey ctrl+shift+t\n";
        let formatted = format_source(source).unwrap();
        assert_eq!(
            formatted,
            "web.open\nweb.click \"#ok\"\nmouse.move 1 2\nexit\nkb.hotkey ctrl+shift+t\n"
        );
        let placed = format_source(
            "win.move \"Notes\" 1 2\nwin.maximize \"Notes\" off\nscreen.find \"a.png\" threshold=900 timeout=0s into $hit\n",
        )
        .unwrap();
        assert_eq!(
            placed,
            "win.move \"Notes\" 1 2\nwin.maximize \"Notes\" off\nscreen.find \"a.png\" into $hit\n"
        );
        let ui = format_source(
            "ui.find \"Save\" role=button into $el\nui.wait \"Save\" timeout=10s into $el\nui.click \"Save\" via=action\nui.list into $els\n",
        )
        .unwrap();
        assert_eq!(
            ui,
            "ui.find \"Save\" role=\"button\" into $el\nui.wait \"Save\" into $el\nui.click \"Save\" via=action\nui.list into $els\n"
        );
    }

    #[test]
    fn functions_format_like_other_blocks() {
        let source = "fn greet(&$name, ?$title, $n = 1)\nreturn $name\nend\ngreet($name, null)\n";
        let formatted = format_source(source).unwrap();
        assert_eq!(
            formatted,
            "fn greet(&$name, ?$title, $n = 1)\n  return $name\nend\ngreet($name, null)\n"
        );
        assert_eq!(format_source(&formatted).unwrap(), formatted);
    }

    #[test]
    fn shell_block_formats_with_indented_body() {
        let source = "@SHELL\nprintf '%s\\n' MixedCase\n\n# Keep Case\n@endshell\nrepeat 1\n@shell\nls\n@endshell\nend\n";
        let formatted = format_source(source).unwrap();
        assert_eq!(
            formatted,
            "@shell\n  printf '%s\\n' MixedCase\n\n  # Keep Case\n@endshell\nrepeat 1\n  @shell\n    ls\n  @endshell\nend\n"
        );
        assert_eq!(format_source(&formatted).unwrap(), formatted);
        let interpolated = format_source(
            "@shell\nprintf '%s\\n' {{$name}}\nprintf '%s\\n' \\{{$name}}\n@endshell\n",
        )
        .unwrap();
        assert_eq!(
            interpolated,
            "@shell\n  printf '%s\\n' {{$name}}\n  printf '%s\\n' \\{{$name}}\n@endshell\n"
        );
        assert_eq!(format_source(&interpolated).unwrap(), interpolated);
    }

    #[test]
    fn mouse_hold_formats_the_button_only_when_needed() {
        let source = "mouse.down\nmouse.down button=right\nmouse.up button=middle\n";
        let formatted = format_source(source).unwrap();
        assert_eq!(
            formatted,
            "mouse.down\nmouse.down button=right\nmouse.up button=middle\n"
        );
    }

    #[test]
    fn list_indexes_format_without_spaces() {
        let source = "print $items[ 0 ]\nprint $wins[ 0 ].title\n";
        let formatted = format_source(source).unwrap();
        assert_eq!(formatted, "print $items[0]\nprint $wins[0].title\n");
    }

    #[test]
    fn input_and_parameters_format_in_place() {
        let source = "input \"How many times to loop:\" into $loops\nprint $param[ 12 ]\n";
        let formatted = format_source(source).unwrap();
        assert_eq!(
            formatted,
            "input \"How many times to loop:\" into $loops\nprint $param[12]\n"
        );
    }

    #[test]
    fn a_script_that_does_not_parse_is_not_rewritten() {
        let err = format_source("if $ok\n").unwrap_err();
        assert!(err[0].message.contains("unclosed if"));
    }

    #[test]
    fn v11_forms_format_canonically() {
        let source = "read.csv \"a.csv\" into $rows header=true delimiter=\",\"\n@shell\necho hi\n@endshell into $out status=$code\nfor $i,$item in $items\nappend &$items $item\nend\ntry\nassert false\nelse\nend\n$len=len($items)\n";
        let formatted = format_source(source).unwrap();
        assert!(formatted.contains("read.csv \"a.csv\" into $rows\n"));
        assert!(formatted.contains("@endshell into $out status=$code\n"));
        assert!(formatted.contains("for $i, $item in $items\n"));
        assert!(formatted.contains("  append &$items $item\n"));
        assert!(formatted.contains("try\n  assert false\nelse\nend\n"));
        assert!(formatted.contains("$len = len($items)\n"));
        assert_eq!(format_source(&formatted).unwrap(), formatted);
        let browser = format_source("web.tabs into $tabs\nweb.tab title=\"Inbox\"\nweb.frame main\nweb.dialog accept prompt=\"hi\"\nweb.upload \"#file\" \"a.pdf\"\nweb.download timeout=60s into $path\n").unwrap();
        assert!(browser.contains("web.tabs into $tabs\n"));
        assert!(browser.contains("web.tab title=\"Inbox\"\n"));
        assert!(browser.contains("web.frame main\n"));
        assert!(browser.contains("web.dialog accept prompt=\"hi\"\n"));
        assert!(browser.contains("web.download into $path\n"));
        let v12 = format_source("http.get \"https://example.test\" timeout=30s follow=true fail=false into $resp\nhttp.post \"https://example.test\" json_body=$data header=\"Accept: application/json\" into $resp\nclip.get into $text\nclip.set \"hi\"\nclip.clear\n$ok=regex_match(\"a\",\"a\")\n").unwrap();
        assert!(v12.contains("http.get \"https://example.test\" into $resp\n"));
        assert!(v12.contains("http.post \"https://example.test\" json_body=$data header=\"Accept: application/json\" into $resp\n"));
        assert!(v12.contains("clip.get into $text\n"));
        assert!(v12.contains("clip.set \"hi\"\n"));
        assert!(v12.contains("clip.clear\n"));
        assert!(v12.contains("$ok = regex_match(\"a\", \"a\")\n"));
        assert_eq!(format_source(&v12).unwrap(), v12);
    }
}
