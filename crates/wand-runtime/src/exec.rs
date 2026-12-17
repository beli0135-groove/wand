use std::collections::HashMap;
use std::time::Duration;

use wand_browser::{Browser, Button as WebButton, ElementState, LoadWait, OpenOptions, SelectBy};
use wand_desktop::{
    Button as DeskButton, DesktopInput, parse_chord, parse_key, sample_curve, sample_line,
};
use wand_ir::{CodeExpr, Expr, GuardMode, Op, OpKind, Program};
use wand_syntax::Button;
use wand_window::{WindowControl, WindowInfo, WindowTarget};

use crate::error::RuntimeError;
use crate::value::{SecretDisplay, Value, eval};

pub type Env = HashMap<String, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub code: i32,
    pub logs: Vec<String>,
    pub trace: Vec<String>,
}

enum Halt {
    Break,
    Exit(i32),
}

struct ActiveGuard {
    target: Expr,
    mode: GuardMode,
    timeout_ms: u64,
}

pub async fn execute(
    source: &str,
    program: &Program,
    env: &Env,
    dry_run: bool,
    desktop: &mut impl DesktopInput,
    browser: &mut impl Browser,
    windows: &mut impl WindowControl,
) -> Result<Outcome, RuntimeError> {
    let mut vars = HashMap::new();
    let mut logs = Vec::new();
    let mut trace = Vec::new();
    let mut guard = None;
    let mut pointer = (0, 0);
    let halt = run_ops(
        &program.ops,
        source,
        env,
        dry_run,
        desktop,
        browser,
        windows,
        &mut vars,
        &mut logs,
        &mut trace,
        &mut guard,
        &mut pointer,
    )
    .await?;
    let code = match halt {
        Some(Halt::Exit(code)) => code,
        Some(Halt::Break) => {
            return Err(RuntimeError::new(0..0, "break is outside a loop"));
        }
        None => 0,
    };
    Ok(Outcome { code, logs, trace })
}

#[allow(clippy::too_many_arguments)]
fn run_ops<'a>(
    ops: &'a [Op],
    source: &'a str,
    env: &'a Env,
    dry_run: bool,
    desktop: &'a mut impl DesktopInput,
    browser: &'a mut impl Browser,
    windows: &'a mut impl WindowControl,
    vars: &'a mut HashMap<String, Value>,
    logs: &'a mut Vec<String>,
    trace: &'a mut Vec<String>,
    guard: &'a mut Option<ActiveGuard>,
    pointer: &'a mut (i32, i32),
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<Halt>, RuntimeError>> + 'a>> {
    Box::pin(async move {
        for op in ops {
            let line = line_number(source, op.span.start);
            match &op.kind {
                OpKind::Assign { name, expr } => {
                    let value = eval(expr, vars, env, &op.span, source)?;
                    trace.push(format!("assign ${name}"));
                    vars.insert(name.clone(), value);
                }
                OpKind::Sleep { dur } => {
                    trace.push(format!("sleep {}ms", dur.as_millis()));
                    if !dry_run {
                        tokio::time::sleep(Duration::from_millis(dur.as_millis())).await;
                    }
                }
                OpKind::Log { expr } => {
                    let text = eval(expr, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("log {text}"));
                    logs.push(format!("{line}: {text}"));
                }
                OpKind::Exit { code } => {
                    let code = exit_code(code, vars, &op.span)?;
                    trace.push(format!("exit {code}"));
                    return Ok(Some(Halt::Exit(code)));
                }
                OpKind::WebOpen(open) => {
                    let profile = match &open.profile {
                        Some(expr) => {
                            Some(eval(expr, vars, env, &op.span, source)?.as_text().into())
                        }
                        None => None,
                    };
                    let attach = match &open.attach {
                        Some(expr) => Some(eval(expr, vars, env, &op.span, source)?.as_text()),
                        None => None,
                    };
                    trace.push(format!(
                        "web.open headless={} attach={}",
                        open.headless,
                        attach.as_deref().unwrap_or("-")
                    ));
                    if !dry_run {
                        browser
                            .open(OpenOptions {
                                headless: open.headless,
                                profile,
                                attach,
                            })
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebClose => {
                    trace.push("web.close".to_owned());
                    if !dry_run {
                        browser
                            .close()
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebGoto(goto) => {
                    let url = eval(&goto.url, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("web.goto {url}"));
                    if !dry_run {
                        let wait = match goto.wait {
                            wand_syntax::LoadWait::Load => LoadWait::Load,
                            wand_syntax::LoadWait::Idle => LoadWait::Idle,
                        };
                        browser
                            .goto(&url, wait)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebClick(click) => {
                    let selector = eval(&click.selector, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("web.click {selector}"));
                    if !dry_run {
                        browser
                            .click(
                                &selector,
                                web_button(click.button),
                                click.count,
                                Duration::from_millis(click.timeout.as_millis()),
                            )
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebFill(fill) => {
                    let selector = eval(&fill.selector, vars, env, &op.span, source)?.as_text();
                    let text = eval(&fill.text, vars, env, &op.span, source)?.as_text();
                    let shown = if fill.secret {
                        SecretDisplay.to_string()
                    } else {
                        text.clone()
                    };
                    trace.push(format!("web.fill {selector} {shown}"));
                    if !dry_run {
                        browser
                            .fill(
                                &selector,
                                &text,
                                Duration::from_millis(fill.timeout.as_millis()),
                            )
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebWait(wait) => {
                    let selector = eval(&wait.selector, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("web.wait_for {selector}"));
                    if !dry_run {
                        let state = match wait.state {
                            wand_syntax::ElementState::Visible => ElementState::Visible,
                            wand_syntax::ElementState::Hidden => ElementState::Hidden,
                            wand_syntax::ElementState::Attached => ElementState::Attached,
                        };
                        browser
                            .wait_for(
                                &selector,
                                state,
                                Duration::from_millis(wait.timeout.as_millis()),
                            )
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebRead(read) => {
                    trace.push(format!("web.read into ${}", read.into));
                    let value = if dry_run {
                        "<dry-run>".to_owned()
                    } else {
                        let selector = eval(&read.selector, vars, env, &op.span, source)?.as_text();
                        browser
                            .read(
                                &selector,
                                read.attr.as_deref(),
                                Duration::from_millis(read.timeout.as_millis()),
                            )
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    vars.insert(read.into.clone(), Value::Str(value));
                }
                OpKind::WebSelect(select) => {
                    let selector = eval(&select.selector, vars, env, &op.span, source)?.as_text();
                    let value = eval(&select.value, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("web.select {selector} {value}"));
                    if !dry_run {
                        let by = match select.by {
                            wand_syntax::SelectBy::Value => SelectBy::Value,
                            wand_syntax::SelectBy::Label => SelectBy::Label,
                        };
                        browser
                            .select(
                                &selector,
                                &value,
                                by,
                                Duration::from_millis(select.timeout.as_millis()),
                            )
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebType(typed) => {
                    let selector = eval(&typed.selector, vars, env, &op.span, source)?.as_text();
                    let text = eval(&typed.text, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("web.type {selector}"));
                    if !dry_run {
                        browser
                            .type_text(
                                &selector,
                                &text,
                                Duration::from_millis(typed.delay.as_millis()),
                            )
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebPress(press) => {
                    let selector = optional_text(&press.selector, vars, env, &op.span, source)?;
                    trace.push(format!("web.press {}", press.key));
                    if !dry_run {
                        browser
                            .press(&press.key, selector.as_deref())
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebScreenshot(shot) => {
                    let path = eval(&shot.path, vars, env, &op.span, source)?.as_text();
                    let selector = optional_text(&shot.selector, vars, env, &op.span, source)?;
                    trace.push(format!("web.screenshot {path}"));
                    if !dry_run {
                        browser
                            .screenshot(&path, selector.as_deref())
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebEval(evaled) => {
                    let source_js = eval(&evaled.source, vars, env, &op.span, source)?.as_text();
                    trace.push("web.eval".to_owned());
                    if !dry_run {
                        let value = browser
                            .eval(&source_js)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        if let Some(name) = &evaled.into {
                            vars.insert(name.clone(), Value::Str(value));
                        }
                    } else if let Some(name) = &evaled.into {
                        vars.insert(name.clone(), Value::Str(String::new()));
                    }
                }
                OpKind::WebMove(mv) => {
                    let selector = eval(&mv.selector, vars, env, &op.span, source)?.as_text();
                    let offset = match &mv.offset {
                        Some((x, y)) => Some((
                            eval_int(x, vars, env, &op.span, source)?,
                            eval_int(y, vars, env, &op.span, source)?,
                        )),
                        None => None,
                    };
                    trace.push(format!("web.move {selector}"));
                    if !dry_run {
                        browser
                            .move_to(&selector, mv.human, offset)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebBringToFront => {
                    trace.push("web.bring_to_front".to_owned());
                    if !dry_run {
                        browser
                            .bring_to_front()
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::MouseMove(mv) => {
                    let x = eval_int(&mv.x, vars, env, &op.span, source)?;
                    let y = eval_int(&mv.y, vars, env, &op.span, source)?;
                    trace.push(format!("mouse.move {x} {y}"));
                    if !dry_run {
                        check_guard(guard, windows, vars, env, source, &op.span).await?;
                        move_human(
                            desktop,
                            pointer,
                            x,
                            y,
                            mv.relative,
                            mv.human,
                            Duration::from_millis(mv.dur.as_millis()),
                        )
                        .await
                        .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::MouseDrag(drag) => {
                    let x1 = eval_int(&drag.x1, vars, env, &op.span, source)?;
                    let y1 = eval_int(&drag.y1, vars, env, &op.span, source)?;
                    let x2 = eval_int(&drag.x2, vars, env, &op.span, source)?;
                    let y2 = eval_int(&drag.y2, vars, env, &op.span, source)?;
                    trace.push(format!("mouse.drag {x1} {y1} {x2} {y2}"));
                    if !dry_run {
                        check_guard(guard, windows, vars, env, source, &op.span).await?;
                        desktop
                            .move_pointer(x1, y1, false, Duration::ZERO)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        desktop
                            .press(DeskButton::Left)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        let points = if drag.human {
                            sample_curve((x1, y1), (x2, y2))
                        } else {
                            sample_line((x1, y1), (x2, y2))
                        };
                        let step = Duration::from_millis(drag.dur.as_millis())
                            / u32::try_from(points.len().max(1)).unwrap_or(1);
                        for (x, y) in points {
                            desktop
                                .move_pointer(x, y, false, step)
                                .await
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        }
                        desktop
                            .release(DeskButton::Left)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        *pointer = (x2, y2);
                    }
                }
                OpKind::MouseScroll(scroll) => {
                    let dy = eval_int(&scroll.dy, vars, env, &op.span, source)?;
                    let dx = match &scroll.dx {
                        Some(dx) => eval_int(dx, vars, env, &op.span, source)?,
                        None => 0,
                    };
                    trace.push(format!("mouse.scroll {dy} {dx}"));
                    if !dry_run {
                        check_guard(guard, windows, vars, env, source, &op.span).await?;
                        desktop
                            .scroll(dy, dx)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::MouseClick(click) => {
                    trace.push("mouse.click".to_owned());
                    if !dry_run {
                        check_guard(guard, windows, vars, env, source, &op.span).await?;
                        if let Some((x, y)) = &click.at {
                            desktop
                                .move_pointer(
                                    eval_int(x, vars, env, &op.span, source)?,
                                    eval_int(y, vars, env, &op.span, source)?,
                                    false,
                                    Duration::from_millis(0),
                                )
                                .await
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        }
                        desktop
                            .click(desk_button(click.button), click.count)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::KbType(typed) => {
                    let text = eval(&typed.text, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("kb.type {text}"));
                    if !dry_run {
                        check_guard(guard, windows, vars, env, source, &op.span).await?;
                        desktop
                            .type_text(&text, Duration::from_millis(typed.delay.as_millis()))
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::KbKey { key } => {
                    trace.push(format!("kb.key {key}"));
                    if !dry_run {
                        check_guard(guard, windows, vars, env, source, &op.span).await?;
                        let code = parse_key(key)
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        desktop
                            .key(code)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::KbHotkey { combo } => {
                    trace.push(format!("kb.hotkey {combo}"));
                    if !dry_run {
                        check_guard(guard, windows, vars, env, source, &op.span).await?;
                        let keys = parse_chord(combo)
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        desktop
                            .hotkey(&keys)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::If {
                    cond,
                    then_body,
                    else_body,
                } => {
                    let flag = eval_bool(cond, vars, env, &op.span, source)?;
                    trace.push(format!("if {flag}"));
                    let body = if flag { then_body } else { else_body };
                    if let Some(halt) = run_ops(
                        body, source, env, dry_run, desktop, browser, windows, vars, logs, trace,
                        guard, pointer,
                    )
                    .await?
                    {
                        return Ok(Some(halt));
                    }
                }
                OpKind::RepeatCount { count, index, body } => {
                    let count = eval_int(count, vars, env, &op.span, source)?;
                    trace.push(format!("repeat {count}"));
                    if count < 0 {
                        return Err(RuntimeError::new(
                            op.span.clone(),
                            "repeat count must not be negative",
                        ));
                    }
                    for step in 0..count {
                        if let Some(name) = index {
                            vars.insert(name.clone(), Value::Int(i64::from(step)));
                        }
                        if let Some(halt) = run_ops(
                            body, source, env, dry_run, desktop, browser, windows, vars, logs,
                            trace, guard, pointer,
                        )
                        .await?
                        {
                            match halt {
                                Halt::Break => break,
                                Halt::Exit(code) => return Ok(Some(Halt::Exit(code))),
                            }
                        }
                    }
                }
                OpKind::RepeatWhile { cond, body } => {
                    trace.push("repeat while".to_owned());
                    loop {
                        if !eval_bool(cond, vars, env, &op.span, source)? {
                            break;
                        }
                        if let Some(halt) = run_ops(
                            body, source, env, dry_run, desktop, browser, windows, vars, logs,
                            trace, guard, pointer,
                        )
                        .await?
                        {
                            match halt {
                                Halt::Break => break,
                                Halt::Exit(code) => return Ok(Some(Halt::Exit(code))),
                            }
                        }
                    }
                }
                OpKind::Break => return Ok(Some(Halt::Break)),
                OpKind::Assert { cond, message } => {
                    let flag = eval_bool(cond, vars, env, &op.span, source)?;
                    if !flag {
                        let text = match message {
                            Some(message) => eval(message, vars, env, &op.span, source)?.as_text(),
                            None => "assertion failed".to_owned(),
                        };
                        return Err(RuntimeError::new(op.span.clone(), text));
                    }
                    trace.push("assert".to_owned());
                }
                OpKind::SaveText { path, text, append } => {
                    let path = eval(path, vars, env, &op.span, source)?.as_text();
                    let text = eval(text, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("save.text {path}"));
                    if !dry_run {
                        crate::save::write_text(&path, &text, *append)
                            .map_err(|err| RuntimeError::new(op.span.clone(), err))?;
                    }
                }
                OpKind::SaveCsv {
                    path,
                    row,
                    header,
                    append,
                } => {
                    let path = eval(path, vars, env, &op.span, source)?.as_text();
                    let row = eval(row, vars, env, &op.span, source)?;
                    let header = match header {
                        Some(header) => Some(eval(header, vars, env, &op.span, source)?),
                        None => None,
                    };
                    trace.push(format!("save.csv {path}"));
                    if !dry_run {
                        crate::save::write_csv(&path, &row, header.as_ref(), *append)
                            .map_err(|err| RuntimeError::new(op.span.clone(), err))?;
                    }
                }
                OpKind::SaveJson {
                    path,
                    value,
                    append,
                } => {
                    let path = eval(path, vars, env, &op.span, source)?.as_text();
                    let value = eval(value, vars, env, &op.span, source)?;
                    trace.push(format!("save.json {path}"));
                    if !dry_run {
                        crate::save::write_json(&path, &value, *append)
                            .map_err(|err| RuntimeError::new(op.span.clone(), err))?;
                    }
                }
                OpKind::WinFind {
                    title,
                    class,
                    pid,
                    into,
                } => {
                    let title = eval(title, vars, env, &op.span, source)?.as_text();
                    let class = optional_text(class, vars, env, &op.span, source)?;
                    let pid = match pid {
                        Some(pid) => Some(eval_int(pid, vars, env, &op.span, source)?),
                        None => None,
                    };
                    trace.push(format!("win.find {title} into ${into}"));
                    let info = if dry_run {
                        dry_window()
                    } else {
                        windows
                            .find(&title, class.as_deref(), pid)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    vars.insert(into.clone(), window_value(&info));
                }
                OpKind::WinActivate { target, timeout } => {
                    let value = eval(target, vars, env, &op.span, source)?;
                    trace.push("win.activate".to_owned());
                    if !dry_run {
                        let target = window_target(&value, &op.span)?;
                        windows
                            .activate(&target, Duration::from_millis(timeout.as_millis()))
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WinWait {
                    title,
                    class,
                    timeout,
                    into,
                } => {
                    let title = eval(title, vars, env, &op.span, source)?.as_text();
                    let class = optional_text(class, vars, env, &op.span, source)?;
                    trace.push(format!("win.wait {title}"));
                    let info = if dry_run {
                        dry_window()
                    } else {
                        windows
                            .wait(
                                &title,
                                class.as_deref(),
                                Duration::from_millis(timeout.as_millis()),
                            )
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    if let Some(name) = into {
                        vars.insert(name.clone(), window_value(&info));
                    }
                }
                OpKind::WinActive { into } => {
                    trace.push(format!("win.active into ${into}"));
                    let info = if dry_run {
                        dry_window()
                    } else {
                        windows
                            .active()
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    vars.insert(into.clone(), window_value(&info));
                }
                OpKind::WinList { into } => {
                    trace.push("win.list".to_owned());
                    let infos = if dry_run {
                        vec![dry_window()]
                    } else {
                        windows
                            .list()
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    if let Some(name) = into {
                        vars.insert(
                            name.clone(),
                            Value::List(infos.iter().map(window_value).collect()),
                        );
                    }
                }
                OpKind::WinClose { target } => {
                    let value = eval(target, vars, env, &op.span, source)?;
                    trace.push("win.close".to_owned());
                    if !dry_run {
                        let target = window_target(&value, &op.span)?;
                        windows
                            .close(&target)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WinMinimize { target } => {
                    let value = eval(target, vars, env, &op.span, source)?;
                    trace.push("win.minimize".to_owned());
                    if !dry_run {
                        let target = window_target(&value, &op.span)?;
                        windows
                            .minimize(&target)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WinGuard(guarded) => {
                    trace.push("win.guard".to_owned());
                    *guard = Some(ActiveGuard {
                        target: guarded.target.clone(),
                        mode: guarded.mode,
                        timeout_ms: guarded.timeout.as_millis(),
                    });
                }
                OpKind::WinGuardOff => {
                    trace.push("win.guard off".to_owned());
                    *guard = None;
                }
            }
        }
        Ok(None)
    })
}

fn exit_code(
    code: &CodeExpr,
    vars: &HashMap<String, Value>,
    span: &wand_syntax::Span,
) -> Result<i32, RuntimeError> {
    match code {
        CodeExpr::Lit(value) => Ok(*value),
        CodeExpr::Var(name) => match vars.get(name) {
            Some(Value::Int(value)) => i32::try_from(*value).map_err(|_| {
                RuntimeError::new(span.clone(), "exit code does not fit in an integer")
            }),
            Some(_) => Err(RuntimeError::new(
                span.clone(),
                "non-integer value used where a number is required",
            )),
            None => Err(RuntimeError::new(
                span.clone(),
                format!("unknown variable ${name}"),
            )),
        },
    }
}

async fn check_guard(
    guard: &Option<ActiveGuard>,
    windows: &mut impl WindowControl,
    vars: &HashMap<String, Value>,
    env: &Env,
    source: &str,
    span: &wand_syntax::Span,
) -> Result<(), RuntimeError> {
    let Some(guard) = guard else {
        return Ok(());
    };
    let value = eval(&guard.target, vars, env, span, source)?;
    let target = window_target(&value, span)?;
    let focused = match windows.active().await {
        Ok(info) => match &target {
            WindowTarget::Title(title) => info.title.contains(title.as_str()),
            WindowTarget::Handle(handle) => info.handle == *handle,
        },
        Err(_) => false,
    };
    if focused {
        return Ok(());
    }
    match guard.mode {
        GuardMode::Fail => Err(RuntimeError::new(
            span.clone(),
            "guarded window is not focused",
        )),
        GuardMode::Refocus => windows
            .activate(&target, Duration::from_millis(guard.timeout_ms))
            .await
            .map_err(|err| RuntimeError::new(span.clone(), err.message)),
        GuardMode::Pause => {
            let deadline = std::time::Instant::now() + Duration::from_millis(guard.timeout_ms);
            loop {
                let focused = match windows.active().await {
                    Ok(info) => match &target {
                        WindowTarget::Title(title) => info.title.contains(title.as_str()),
                        WindowTarget::Handle(handle) => info.handle == *handle,
                    },
                    Err(_) => false,
                };
                if focused {
                    return Ok(());
                }
                if std::time::Instant::now() >= deadline {
                    return Err(RuntimeError::new(
                        span.clone(),
                        "guard timed out waiting for the window to focus",
                    ));
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }
}

async fn move_human(
    desktop: &mut impl DesktopInput,
    pointer: &mut (i32, i32),
    x: i32,
    y: i32,
    relative: bool,
    human: bool,
    dur: Duration,
) -> Result<(), wand_desktop::DesktopError> {
    if human && !relative {
        let points = sample_curve(*pointer, (x, y));
        let step = dur / u32::try_from(points.len().max(1)).unwrap_or(1);
        for (px, py) in points {
            desktop.move_pointer(px, py, false, step).await?;
        }
        *pointer = (x, y);
        Ok(())
    } else {
        desktop.move_pointer(x, y, relative, dur).await?;
        if !relative {
            *pointer = (x, y);
        }
        Ok(())
    }
}

fn eval_int(
    expr: &Expr,
    vars: &HashMap<String, Value>,
    env: &Env,
    span: &wand_syntax::Span,
    source: &str,
) -> Result<i32, RuntimeError> {
    match eval(expr, vars, env, span, source)? {
        Value::Int(value) => i32::try_from(value)
            .map_err(|_| RuntimeError::new(span.clone(), "number does not fit in an integer")),
        _ => Err(RuntimeError::new(
            span.clone(),
            "non-integer value used where a number is required",
        )),
    }
}

fn eval_bool(
    expr: &Expr,
    vars: &HashMap<String, Value>,
    env: &Env,
    span: &wand_syntax::Span,
    source: &str,
) -> Result<bool, RuntimeError> {
    match eval(expr, vars, env, span, source)? {
        Value::Bool(flag) => Ok(flag),
        _ => Err(RuntimeError::new(span.clone(), "condition must be a bool")),
    }
}

fn optional_text(
    expr: &Option<Expr>,
    vars: &HashMap<String, Value>,
    env: &Env,
    span: &wand_syntax::Span,
    source: &str,
) -> Result<Option<String>, RuntimeError> {
    match expr {
        Some(expr) => Ok(Some(eval(expr, vars, env, span, source)?.as_text())),
        None => Ok(None),
    }
}

fn dry_window() -> WindowInfo {
    WindowInfo {
        title: "<dry-run>".to_owned(),
        class: String::new(),
        pid: 0,
        handle: "<dry-run>".to_owned(),
    }
}

fn window_value(info: &WindowInfo) -> Value {
    let mut map = std::collections::BTreeMap::new();
    map.insert("title".to_owned(), Value::Str(info.title.clone()));
    map.insert("class".to_owned(), Value::Str(info.class.clone()));
    map.insert("pid".to_owned(), Value::Int(i64::from(info.pid)));
    map.insert("handle".to_owned(), Value::Str(info.handle.clone()));
    Value::Map(map)
}

fn window_target(value: &Value, span: &wand_syntax::Span) -> Result<WindowTarget, RuntimeError> {
    match value {
        Value::Str(title) => Ok(WindowTarget::Title(title.clone())),
        Value::Map(map) => {
            let handle = map.get("handle").and_then(|value| match value {
                Value::Str(handle) => Some(handle.clone()),
                _ => None,
            });
            match handle {
                Some(handle) => Ok(WindowTarget::Handle(handle)),
                None => Err(RuntimeError::new(span.clone(), "window map has no handle")),
            }
        }
        _ => Err(RuntimeError::new(
            span.clone(),
            "window target must be a title or a window",
        )),
    }
}

fn web_button(button: Button) -> WebButton {
    match button {
        Button::Left => WebButton::Left,
        Button::Right => WebButton::Right,
        Button::Middle => WebButton::Middle,
    }
}

fn desk_button(button: Button) -> DeskButton {
    match button {
        Button::Left => DeskButton::Left,
        Button::Right => DeskButton::Right,
        Button::Middle => DeskButton::Middle,
    }
}

fn line_number(source: &str, offset: usize) -> usize {
    source[..offset.min(source.len())]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count()
        + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use wand_browser::MockBrowser;
    use wand_desktop::MockDesktop;
    use wand_ir::lower;
    use wand_syntax::parse;

    #[derive(Debug)]
    struct Ran {
        outcome: Outcome,
        desktop: MockDesktop,
        browser: MockBrowser,
        windows: wand_window::MockWindow,
    }

    fn run(
        source: &str,
        env: Env,
        dry_run: bool,
    ) -> Result<(Outcome, MockDesktop, MockBrowser), RuntimeError> {
        let ran = run_all(
            source,
            env,
            dry_run,
            "INV-1",
            wand_window::MockWindow::default(),
        )?;
        Ok((ran.outcome, ran.desktop, ran.browser))
    }

    fn run_all(
        source: &str,
        env: Env,
        dry_run: bool,
        read_value: &str,
        mut windows: wand_window::MockWindow,
    ) -> Result<Ran, RuntimeError> {
        let program = lower(&parse(source).expect("syntax")).expect("check");
        let mut desktop = MockDesktop::default();
        let mut browser = MockBrowser {
            read_value: read_value.to_owned(),
            ..MockBrowser::default()
        };
        let outcome = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime")
            .block_on(execute(
                source,
                &program,
                &env,
                dry_run,
                &mut desktop,
                &mut browser,
                &mut windows,
            ))?;
        Ok(Ran {
            outcome,
            desktop,
            browser,
            windows,
        })
    }

    #[test]
    fn read_binds_and_later_log_sees_it() {
        let (outcome, _, _) = run(
            "web.read \"h1\" into $title\nlog $title\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["2: INV-1".to_owned()]);
    }

    #[test]
    fn missing_env_names_the_source_line() {
        let err = run("web.fill \"#p\" $env.APP_PASS secret\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("APP_PASS"));
        assert!(err.message.contains("line 1"));
    }

    #[test]
    fn exit_stops_before_later_commands() {
        let (outcome, desktop, _) = run("exit 2\nmouse.click 1 2\n", Env::new(), false).unwrap();
        assert_eq!(outcome.code, 2);
        assert!(desktop.calls.is_empty());
    }

    #[test]
    fn secret_is_masked_and_dry_run_touches_nothing() {
        let mut env = Env::new();
        env.insert("APP_PASS".to_owned(), "hunter2".to_owned());
        let (outcome, desktop, browser) = run(
            "web.fill \"#p\" $env.APP_PASS secret\nmouse.move 1 2\n",
            env,
            true,
        )
        .unwrap();
        let joined = outcome.trace.join("\n");
        assert!(joined.contains("***"));
        assert!(!joined.contains("hunter2"));
        assert!(desktop.calls.is_empty());
        assert!(browser.calls.is_empty());
    }

    #[test]
    fn op_order_is_preserved() {
        let (outcome, desktop, browser) = run(
            "web.open headless=true\nweb.goto \"https://example.test\"\nmouse.click\nkb.key enter\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert!(outcome.code == 0);
        assert_eq!(browser.calls.len(), 2);
        assert_eq!(desktop.calls.len(), 2);
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "wand-run-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).expect("temp");
        path
    }

    #[test]
    fn if_repeat_break_and_arithmetic_run() {
        let (outcome, _, _) = run(
            "$n = 0\nrepeat 5 as $i\n  $n = $n + 1\n  if $i == 2\n    break\n  end\nend\nlog $n\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["8: 3".to_owned()]);
    }

    #[test]
    fn repeat_while_stops_and_assert_names_the_message() {
        let (outcome, _, _) = run(
            "$n = 0\nrepeat while $n < 3\n  $n = $n + 1\nend\nlog $n\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["5: 3".to_owned()]);
        let err = run("assert false \"nope\"\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("nope"));
        let err = run("assert false\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("assertion failed"));
        run("assert true\n", Env::new(), false).unwrap();
    }

    #[test]
    fn break_outside_a_loop_and_bad_arithmetic_fail() {
        let err = lower(&parse("break\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("outside a loop"));
        let err = run("repeat -1\nlog \"x\"\nend\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("negative"));
        let err = run("$n = 1 / 0\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("integer arithmetic failed"));
        let err = run("$n = 9223372036854775807 + 1\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("integer arithmetic failed"));
    }

    #[test]
    fn short_circuit_skips_the_unused_side() {
        let (outcome, _, _) =
            run("$ok = true or (1 / 0 == 1)\nlog $ok\n", Env::new(), false).unwrap();
        assert!(outcome.logs[0].contains("true"));
        let (outcome, _, _) =
            run("$ok = false and (1 / 0 == 1)\nlog $ok\n", Env::new(), false).unwrap();
        assert!(outcome.logs[0].contains("false"));
        let err = run("$ok = false or (1 / 0 == 1)\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("integer arithmetic failed"));
        let err = lower(&parse("$ok = true or $missing\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("unknown variable"));
    }

    #[test]
    fn maps_lists_fields_and_now() {
        let (outcome, _, _) = run(
            "$m = {title: \"Hi\", pid: 4}\nlog $m.title\nlog \"$($m.pid)\"\nlog [1, 2]\nlog now()\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert!(outcome.logs[0].contains("Hi"));
        assert!(outcome.logs[1].contains("4"));
        assert!(outcome.logs[2].contains("[1, 2]"));
        assert!(outcome.logs[3].contains("2026"));
        let err = lower(&parse("$n = 1\nlog $n.title\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("field access needs a map"));
        let err = run("$m = {title: \"Hi\"}\nlog $m.missing\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("no field"));
    }

    #[test]
    fn save_text_csv_and_json_cover_append_and_headers() {
        let dir = scratch("save");
        let text = dir.join("note.txt");
        let csv = dir.join("rows.csv");
        let json = dir.join("rows.json");
        let source = format!(
            "save.text \"{}\" \"ab\"\nsave.text \"{}\" \"c\" append\nsave.csv \"{}\" [\"a,b\", \"say \\\"hi\\\"\"] header=[\"h\"]\nsave.csv \"{}\" [\"c\", \"d\"] header=[\"h\"] append\nsave.json \"{}\" {{k: \"v\"}}\nsave.json \"{}\" {{n: 1}} append\n",
            text.display(),
            text.display(),
            csv.display(),
            csv.display(),
            json.display(),
            json.display()
        );
        run(&source, Env::new(), false).unwrap();
        assert_eq!(std::fs::read_to_string(&text).unwrap(), "abc");
        let rows = std::fs::read_to_string(&csv).unwrap();
        assert_eq!(rows, "h\n\"a,b\",\"say \"\"hi\"\"\"\nc,d\n");
        let lines = std::fs::read_to_string(&json).unwrap();
        let mut parts = lines.lines();
        assert_eq!(parts.next(), Some("{\"k\":\"v\"}"));
        assert_eq!(parts.next(), Some("{\"n\":1}"));
        let nested = dir.join("sub").join("out.txt");
        let source = format!("save.text \"{}\" \"z\"\n", nested.display());
        run(&source, Env::new(), false).unwrap();
        assert_eq!(std::fs::read_to_string(&nested).unwrap(), "z");
        let err = crate::save::write_csv(csv.to_str().unwrap(), &Value::Int(1), None, false);
        assert!(err.unwrap_err().contains("must be a list"));
        let source = format!("save.text \"{}\" \"no\"\n", text.display());
        run(&source, Env::new(), true).unwrap();
        assert_eq!(std::fs::read_to_string(&text).unwrap(), "abc");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invoice_empty_number_exits_and_a_number_is_appended() {
        let dir = scratch("invoice");
        let csv = dir.join("invoices.csv");
        let source = format!(
            "$base = \"https://app.example.com\"\n$customer = \"ACME d.o.o.\"\nweb.open\nweb.goto \"$base/login\"\nweb.fill \"#email\" $env.APP_USER\nweb.fill \"#password\" $env.APP_PASS secret\nweb.click \"button[type=submit]\"\nweb.wait_for \"#dashboard\"\nweb.goto \"$base/invoices/new\"\nweb.fill \"input[name=customer]\" $customer\nweb.select \"#currency\" \"RSD\"\nweb.click \"#submit\"\nweb.wait_for \".toast-success\"\nweb.read \".invoice-number\" into $inv\nif $inv == \"\"\n  log \"no invoice number, aborting\"\n  exit 1\nend\nlog \"created $inv for $customer\"\nsave.csv \"{}\" [$inv, $customer, now()] append\nweb.close\n",
            csv.display()
        );
        let mut env = Env::new();
        env.insert("APP_USER".to_owned(), "ada@example.com".to_owned());
        env.insert("APP_PASS".to_owned(), "secret".to_owned());
        let ran = run_all(
            &source,
            env.clone(),
            false,
            "",
            wand_window::MockWindow::default(),
        )
        .unwrap();
        assert_eq!(ran.outcome.code, 1);
        assert!(
            ran.outcome
                .logs
                .iter()
                .any(|line| line.contains("no invoice number"))
        );
        assert!(!csv.exists());
        let ran = run_all(
            &source,
            env.clone(),
            false,
            "INV-9",
            wand_window::MockWindow::default(),
        )
        .unwrap();
        assert_eq!(ran.outcome.code, 0);
        let first = std::fs::read_to_string(&csv).unwrap();
        assert!(first.contains("INV-9"));
        assert!(first.contains("ACME d.o.o."));
        assert!(first.contains("2026"));
        run_all(
            &source,
            env,
            false,
            "INV-10",
            wand_window::MockWindow::default(),
        )
        .unwrap();
        let lines: Vec<_> = std::fs::read_to_string(&csv)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[1].contains("INV-10"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_find_activates_and_a_miss_fails() {
        let windows = wand_window::MockWindow {
            windows: vec![wand_window::WindowInfo {
                title: "Invoice Editor".to_owned(),
                class: "invoice-editor".to_owned(),
                pid: 9,
                handle: "w1".to_owned(),
            }],
            ..wand_window::MockWindow::default()
        };
        let ran = run_all(
            "win.find \"Editor\" class=\"invoice-editor\" into $w\nwin.activate $w\nlog $w.title\n",
            Env::new(),
            false,
            "",
            windows,
        )
        .unwrap();
        assert_eq!(ran.windows.active.as_deref(), Some("w1"));
        assert!(ran.outcome.logs[0].contains("Invoice Editor"));
        assert_eq!(ran.windows.calls.len(), 2);
        let err = run_all(
            "win.find \"Missing\" into $w\n",
            Env::new(),
            false,
            "",
            wand_window::MockWindow::default(),
        )
        .unwrap_err();
        assert!(err.message.contains("no window"));
        let ran = run_all(
            "win.find \"Editor\" into $w\nlog $w.handle\n",
            Env::new(),
            true,
            "",
            wand_window::MockWindow::default(),
        )
        .unwrap();
        assert!(ran.windows.calls.is_empty());
        assert!(ran.outcome.logs[0].contains("<dry-run>"));
    }

    #[test]
    fn new_browser_commands_run_in_order_and_fail_without_a_page() {
        let (outcome, _, browser) = run(
            "web.open\nweb.goto \"https://example.test\"\nweb.type \"#q\" \"hi\"\nweb.press enter\nweb.screenshot \"shot.png\"\nweb.eval \"1+1\" into $n\nweb.move \"#q\" human\nweb.bring_to_front\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert!(outcome.trace.iter().any(|line| line.contains("web.type")));
        let kinds: Vec<_> = browser
            .calls
            .iter()
            .map(|call| match call {
                wand_browser::BrowserCall::Type { .. } => "type",
                wand_browser::BrowserCall::Press { .. } => "press",
                wand_browser::BrowserCall::Screenshot { .. } => "screenshot",
                wand_browser::BrowserCall::Eval { .. } => "eval",
                wand_browser::BrowserCall::Move { human: true, .. } => "move",
                wand_browser::BrowserCall::BringToFront => "front",
                _ => "",
            })
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(
            kinds,
            ["type", "press", "screenshot", "eval", "move", "front"]
        );
        for source in [
            "web.type \"#q\" \"hi\"\n",
            "web.press enter\n",
            "web.screenshot \"shot.png\"\n",
            "web.eval \"1\"\n",
            "web.move \"#q\"\n",
            "web.bring_to_front\n",
        ] {
            let err = run(source, Env::new(), false).unwrap_err();
            assert!(err.message.contains("no page is open"), "{source}");
        }
        let dir = std::env::temp_dir().join(format!("wand-shot-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("not-a-dir");
        std::fs::write(&file, "x").unwrap();
        let blocked = file.join("shot.png");
        let err = run(
            &format!(
                "web.open\nweb.goto \"https://example.test\"\nweb.screenshot \"{}\"\n",
                blocked.display()
            ),
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("screenshot directory"));
        let _ = std::fs::remove_dir_all(&dir);
        let err = lower(&parse("web.press notakey\n").unwrap()).unwrap_err();
        assert!(err.message.contains("unknown key"));
    }

    #[test]
    fn drag_scroll_and_human_moves_record_the_pointer() {
        let (_, desktop, _) = run("mouse.drag 0 0 40 0\n", Env::new(), false).unwrap();
        assert!(matches!(
            desktop.calls.first(),
            Some(wand_desktop::DesktopCall::Move { .. })
        ));
        assert!(
            desktop
                .calls
                .iter()
                .any(|call| matches!(call, wand_desktop::DesktopCall::Press { .. }))
        );
        assert!(
            desktop
                .calls
                .iter()
                .any(|call| matches!(call, wand_desktop::DesktopCall::Release { .. }))
        );
        assert!(
            desktop
                .calls
                .iter()
                .filter(|call| matches!(call, wand_desktop::DesktopCall::Move { .. }))
                .count()
                > 2
        );
        let (_, desktop, _) = run("mouse.scroll 3\nmouse.scroll 3 1\n", Env::new(), false).unwrap();
        assert!(matches!(
            desktop.calls.first(),
            Some(wand_desktop::DesktopCall::Scroll { dy: 3, dx: 0 })
        ));
        assert!(matches!(
            desktop.calls.get(1),
            Some(wand_desktop::DesktopCall::Scroll { dy: 3, dx: 1 })
        ));
        let (_, desktop, _) = run("mouse.move 100 40 human\n", Env::new(), false).unwrap();
        let moves = desktop
            .calls
            .iter()
            .filter(|call| {
                matches!(
                    call,
                    wand_desktop::DesktopCall::Move {
                        relative: false,
                        ..
                    }
                )
            })
            .count();
        assert!(moves > 2);
        let (_, desktop, _) = run("mouse.move 10 0 rel human\n", Env::new(), false).unwrap();
        assert_eq!(desktop.calls.len(), 1);
        assert!(matches!(
            desktop.calls.first(),
            Some(wand_desktop::DesktopCall::Move { relative: true, .. })
        ));
        let err = lower(&parse("mouse.move \"no\" 1\n").unwrap()).unwrap_err();
        assert!(err.message.contains("non-integer"));
    }

    #[test]
    fn window_guard_refocuses_pointer_actions_and_ignores_the_browser() {
        let windows = wand_window::MockWindow {
            windows: vec![wand_window::WindowInfo {
                title: "Notes".to_owned(),
                class: "notes".to_owned(),
                pid: 4,
                handle: "n1".to_owned(),
            }],
            active: Some("other".to_owned()),
            ..wand_window::MockWindow::default()
        };
        let ran = run_all(
            "win.guard \"Notes\"\nmouse.move 1 1\n",
            Env::new(),
            false,
            "",
            windows,
        )
        .unwrap();
        assert!(
            ran.windows
                .calls
                .iter()
                .any(|call| matches!(call, wand_window::WindowCall::Activate))
        );
        assert_eq!(ran.windows.active.as_deref(), Some("n1"));
        let ran = run_all(
            "win.minimize \"Notes\"\nwin.close \"Notes\"\n",
            Env::new(),
            false,
            "",
            wand_window::MockWindow {
                windows: vec![wand_window::WindowInfo {
                    title: "Notes".to_owned(),
                    class: "notes".to_owned(),
                    pid: 4,
                    handle: "n1".to_owned(),
                }],
                ..wand_window::MockWindow::default()
            },
        )
        .unwrap();
        assert!(
            ran.windows
                .calls
                .iter()
                .any(|call| matches!(call, wand_window::WindowCall::Close))
        );
        assert!(
            ran.windows
                .calls
                .iter()
                .any(|call| matches!(call, wand_window::WindowCall::Minimize))
        );

        let err = run_all(
            "win.guard \"Notes\" mode=fail timeout=0ms\nmouse.move 1 1\n",
            Env::new(),
            false,
            "",
            wand_window::MockWindow {
                windows: vec![wand_window::WindowInfo {
                    title: "Notes".to_owned(),
                    class: "notes".to_owned(),
                    pid: 4,
                    handle: "n1".to_owned(),
                }],
                active: Some("other".to_owned()),
                ..wand_window::MockWindow::default()
            },
        )
        .unwrap_err();
        assert!(err.message.contains("not focused"));

        let err = run_all(
            "win.guard \"Notes\" mode=pause timeout=0ms\nmouse.move 1 1\n",
            Env::new(),
            false,
            "",
            wand_window::MockWindow {
                windows: vec![wand_window::WindowInfo {
                    title: "Notes".to_owned(),
                    class: "notes".to_owned(),
                    pid: 4,
                    handle: "n1".to_owned(),
                }],
                active: Some("other".to_owned()),
                ..wand_window::MockWindow::default()
            },
        )
        .unwrap_err();
        assert!(err.message.contains("timed out"));

        let ran = run_all(
            "win.guard \"Notes\"\nwin.guard off\nmouse.move 1 1\n",
            Env::new(),
            false,
            "",
            wand_window::MockWindow {
                windows: vec![wand_window::WindowInfo {
                    title: "Notes".to_owned(),
                    class: "notes".to_owned(),
                    pid: 4,
                    handle: "n1".to_owned(),
                }],
                ..wand_window::MockWindow::default()
            },
        )
        .unwrap();
        assert!(ran.windows.calls.iter().all(|call| !matches!(
            call,
            wand_window::WindowCall::Activate | wand_window::WindowCall::Active
        )));

        let ran = run_all(
            "web.open\nweb.goto \"https://example.test\"\nwin.guard \"Notes\" mode=fail\nweb.click \"#ok\"\n",
            Env::new(),
            false,
            "",
            wand_window::MockWindow {
                windows: vec![wand_window::WindowInfo {
                    title: "Notes".to_owned(),
                    class: "notes".to_owned(),
                    pid: 4,
                    handle: "n1".to_owned(),
                }],
                ..wand_window::MockWindow::default()
            },
        )
        .unwrap();
        assert!(ran.windows.calls.is_empty());
        assert!(
            ran.browser
                .calls
                .iter()
                .any(|call| matches!(call, wand_browser::BrowserCall::Click { .. }))
        );
    }
}
