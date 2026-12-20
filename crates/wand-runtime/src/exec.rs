use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::time::Duration;

use wand_browser::{Browser, Button as WebButton, ElementState, LoadWait, OpenOptions, SelectBy};
use wand_desktop::{
    Button as DeskButton, DesktopInput, parse_chord, parse_key, sample_curve, sample_line,
};
use wand_ir::{CodeExpr, Expr, Function, GuardMode, Op, OpKind, Program};
use wand_syntax::Button;
use wand_window::{WindowControl, WindowInfo, WindowTarget};

use crate::error::RuntimeError;
use crate::value::{SecretDisplay, Slots, Value, argument_value, eval};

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
    Return(Value),
}

struct ActiveGuard {
    target: Expr,
    mode: GuardMode,
    timeout_ms: u64,
}

#[derive(Default)]
struct Held {
    left: bool,
    right: bool,
    middle: bool,
}

impl Held {
    fn get(&self, button: Button) -> bool {
        match button {
            Button::Left => self.left,
            Button::Right => self.right,
            Button::Middle => self.middle,
        }
    }

    fn set(&mut self, button: Button, down: bool) {
        match button {
            Button::Left => self.left = down,
            Button::Right => self.right = down,
            Button::Middle => self.middle = down,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn execute(
    source: &str,
    program: &Program,
    env: &Env,
    dry_run: bool,
    desktop: &mut impl DesktopInput,
    browser: &mut impl Browser,
    windows: &mut impl WindowControl,
    args: &[String],
    input: &mut dyn BufRead,
) -> Result<Outcome, RuntimeError> {
    let mut vars = Slots::new();
    vars.set_params(args.iter().map(|arg| argument_value(arg)).collect());
    let functions = program
        .functions
        .iter()
        .map(|func| (func.name.clone(), func))
        .collect::<HashMap<_, _>>();
    let mut logs = Vec::new();
    let mut trace = Vec::new();
    let mut guard = None;
    let mut pointer = (0, 0);
    let mut held = Held::default();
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
        &mut held,
        &functions,
        false,
        0,
        input,
    )
    .await;
    let released = release_held(desktop, &mut held, dry_run).await;
    let halt = halt?;
    released?;
    let code = match halt {
        Some(Halt::Exit(code)) => code,
        Some(Halt::Break) => {
            return Err(RuntimeError::new(0..0, "break is outside a loop"));
        }
        Some(Halt::Return(_)) => {
            return Err(RuntimeError::new(0..0, "return is outside a function"));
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
    vars: &'a mut Slots,
    logs: &'a mut Vec<String>,
    trace: &'a mut Vec<String>,
    guard: &'a mut Option<ActiveGuard>,
    pointer: &'a mut (i32, i32),
    held: &'a mut Held,
    functions: &'a HashMap<String, &'a Function>,
    in_fn: bool,
    depth: usize,
    input: &'a mut dyn BufRead,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<Halt>, RuntimeError>> + 'a>> {
    Box::pin(async move {
        for op in ops {
            match &op.kind {
                OpKind::Assign { name, expr } => {
                    let value = match eval_call(
                        expr, op, source, env, dry_run, desktop, browser, windows, vars, logs,
                        trace, guard, pointer, held, functions, depth, input,
                    )
                    .await?
                    {
                        CallEnd::Value(value) => value,
                        CallEnd::Exit(code) => return Ok(Some(Halt::Exit(code))),
                    };
                    trace.push(format!("assign ${name}"));
                    vars.assign(name, value, in_fn);
                }
                OpKind::Sleep { dur } => {
                    trace.push(format!("sleep {}ms", dur.as_millis()));
                    if !dry_run {
                        tokio::time::sleep(Duration::from_millis(dur.as_millis())).await;
                    }
                }
                OpKind::Print { expr } => {
                    let value = match eval_call(
                        expr, op, source, env, dry_run, desktop, browser, windows, vars, logs,
                        trace, guard, pointer, held, functions, depth, input,
                    )
                    .await?
                    {
                        CallEnd::Value(value) => value,
                        CallEnd::Exit(code) => return Ok(Some(Halt::Exit(code))),
                    };
                    let text = value.as_text();
                    trace.push(format!("print {text}"));
                    logs.push(text);
                }
                OpKind::Input { prompt, into } => {
                    let prompt = eval(prompt, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("input {prompt}"));
                    let mut stdout = std::io::stdout().lock();
                    write!(stdout, "{prompt}")
                        .map_err(|err| RuntimeError::new(op.span.clone(), err.to_string()))?;
                    stdout
                        .flush()
                        .map_err(|err| RuntimeError::new(op.span.clone(), err.to_string()))?;
                    let mut line = String::new();
                    let read = input
                        .read_line(&mut line)
                        .map_err(|err| RuntimeError::new(op.span.clone(), err.to_string()))?;
                    if read == 0 {
                        return Err(RuntimeError::new(op.span.clone(), "end of input"));
                    }
                    if line.ends_with('\n') {
                        line.pop();
                        if line.ends_with('\r') {
                            line.pop();
                        }
                    }
                    vars.assign(into, argument_value(&line), in_fn);
                }
                OpKind::Printf { format, args } => {
                    let format = eval(format, vars, env, &op.span, source)?.as_text();
                    let mut values = Vec::new();
                    for arg in args {
                        values.push(eval(arg, vars, env, &op.span, source)?.as_text());
                    }
                    let text = format_printf(&format, &values)
                        .map_err(|message| RuntimeError::new(op.span.clone(), message))?;
                    trace.push(format!("printf {text}"));
                    logs.push(text);
                }
                OpKind::Log { expr, file } => {
                    let text = eval(expr, vars, env, &op.span, source)?.as_text();
                    let path = match file {
                        Some(file) => eval(file, vars, env, &op.span, source)?.as_text(),
                        None => "wand.log".to_owned(),
                    };
                    trace.push(format!("log {text}"));
                    append_log(&path, &text)
                        .map_err(|message| RuntimeError::new(op.span.clone(), message))?;
                }
                OpKind::Local { name, expr } => {
                    let value = match expr {
                        Some(expr) => eval(expr, vars, env, &op.span, source)?,
                        None => Value::Null,
                    };
                    vars.mark_local(name);
                    vars.assign(name, value, false);
                    trace.push(format!("local ${name}"));
                }
                OpKind::Return { expr } => {
                    let value = match eval_call(
                        expr, op, source, env, dry_run, desktop, browser, windows, vars, logs,
                        trace, guard, pointer, held, functions, depth, input,
                    )
                    .await?
                    {
                        CallEnd::Value(value) => value,
                        CallEnd::Exit(code) => return Ok(Some(Halt::Exit(code))),
                    };
                    trace.push("return".to_owned());
                    return Ok(Some(Halt::Return(value)));
                }
                OpKind::Call { name, args } => {
                    match invoke(
                        name, args, op, source, env, dry_run, desktop, browser, windows, vars,
                        logs, trace, guard, pointer, held, functions, depth, input,
                    )
                    .await?
                    {
                        CallEnd::Value(_) => {}
                        CallEnd::Exit(code) => return Ok(Some(Halt::Exit(code))),
                    }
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
                    vars.assign(&read.into, Value::Str(value), in_fn);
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
                            vars.assign(name, Value::Str(value), in_fn);
                        }
                    } else if let Some(name) = &evaled.into {
                        vars.assign(name, Value::Str(String::new()), in_fn);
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
                    if held.get(Button::Left) {
                        return Err(RuntimeError::new(
                            op.span.clone(),
                            "left button is already down",
                        ));
                    }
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
                    if held.get(click.button) {
                        return Err(RuntimeError::new(
                            op.span.clone(),
                            format!("{} button is already down", button_word(click.button)),
                        ));
                    }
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
                OpKind::MouseDown(hold) => {
                    let name = button_word(hold.button);
                    trace.push(format!("mouse.down {name}"));
                    if held.get(hold.button) {
                        return Err(RuntimeError::new(
                            op.span.clone(),
                            format!("{name} button is already down"),
                        ));
                    }
                    if !dry_run {
                        check_guard(guard, windows, vars, env, source, &op.span).await?;
                        desktop
                            .press(desk_button(hold.button))
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                    held.set(hold.button, true);
                }
                OpKind::Shell { lines } => {
                    trace.push("shell".to_owned());
                    if shell_lines_blank(lines) {
                        continue;
                    }
                    let fish = env
                        .get("SHELL")
                        .is_some_and(|shell| shell.ends_with("fish"));
                    if !dry_run && env.get("SHELL").filter(|shell| !shell.is_empty()).is_none() {
                        return Err(RuntimeError::new(op.span.clone(), "cannot run shell"));
                    }
                    let mut script = Vec::with_capacity(lines.len());
                    for line in lines {
                        match interpolate_shell_line(
                            line, op, source, env, dry_run, desktop, browser, windows, vars, logs,
                            trace, guard, pointer, held, functions, depth, input, fish,
                        )
                        .await?
                        {
                            CallEnd::Value(value) => script.push(value.as_text()),
                            CallEnd::Exit(code) => return Ok(Some(Halt::Exit(code))),
                        }
                    }
                    if !dry_run {
                        run_shell(&script, env, &op.span)?;
                    }
                }
                OpKind::MouseUp(hold) => {
                    let name = button_word(hold.button);
                    trace.push(format!("mouse.up {name}"));
                    if !held.get(hold.button) {
                        return Err(RuntimeError::new(
                            op.span.clone(),
                            format!("{name} button is not down"),
                        ));
                    }
                    if !dry_run {
                        check_guard(guard, windows, vars, env, source, &op.span).await?;
                        desktop
                            .release(desk_button(hold.button))
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                    held.set(hold.button, false);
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
                        guard, pointer, held, functions, in_fn, depth, input,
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
                            vars.assign(name, Value::Int(i64::from(step)), in_fn);
                        }
                        if let Some(halt) = run_ops(
                            body, source, env, dry_run, desktop, browser, windows, vars, logs,
                            trace, guard, pointer, held, functions, in_fn, depth, input,
                        )
                        .await?
                        {
                            match halt {
                                Halt::Break => break,
                                Halt::Exit(code) => return Ok(Some(Halt::Exit(code))),
                                Halt::Return(value) => return Ok(Some(Halt::Return(value))),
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
                            trace, guard, pointer, held, functions, in_fn, depth, input,
                        )
                        .await?
                        {
                            match halt {
                                Halt::Break => break,
                                Halt::Exit(code) => return Ok(Some(Halt::Exit(code))),
                                Halt::Return(value) => return Ok(Some(Halt::Return(value))),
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
                    vars.assign(into, window_value(&info), in_fn);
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
                        vars.assign(name, window_value(&info), in_fn);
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
                    vars.assign(into, window_value(&info), in_fn);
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
                        vars.assign(
                            name,
                            Value::List(infos.iter().map(window_value).collect()),
                            in_fn,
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

enum CallEnd {
    Value(Value),
    Exit(i32),
}

#[allow(clippy::too_many_arguments)]
fn eval_call<'a>(
    expr: &'a Expr,
    op: &'a wand_ir::Op,
    source: &'a str,
    env: &'a Env,
    dry_run: bool,
    desktop: &'a mut impl DesktopInput,
    browser: &'a mut impl Browser,
    windows: &'a mut impl WindowControl,
    vars: &'a mut Slots,
    logs: &'a mut Vec<String>,
    trace: &'a mut Vec<String>,
    guard: &'a mut Option<ActiveGuard>,
    pointer: &'a mut (i32, i32),
    held: &'a mut Held,
    functions: &'a HashMap<String, &'a Function>,
    depth: usize,
    input: &'a mut dyn BufRead,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<CallEnd, RuntimeError>> + 'a>> {
    Box::pin(async move {
        match expr {
            Expr::Call { name, args } => {
                invoke(
                    name, args, op, source, env, dry_run, desktop, browser, windows, vars, logs,
                    trace, guard, pointer, held, functions, depth, input,
                )
                .await
            }
            Expr::String(parts) => {
                let mut text = String::new();
                for part in parts {
                    let value = match part {
                        wand_ir::Part::Group(inner) => {
                            match eval_call(
                                inner, op, source, env, dry_run, desktop, browser, windows, vars,
                                logs, trace, guard, pointer, held, functions, depth, input,
                            )
                            .await?
                            {
                                CallEnd::Value(value) => value,
                                CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                            }
                        }
                        _ => eval(
                            &Expr::String(vec![part.clone()]),
                            vars,
                            env,
                            &op.span,
                            source,
                        )?,
                    };
                    text.push_str(&value.as_text());
                }
                Ok(CallEnd::Value(Value::Str(text)))
            }
            Expr::List(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    match eval_call(
                        item, op, source, env, dry_run, desktop, browser, windows, vars, logs,
                        trace, guard, pointer, held, functions, depth, input,
                    )
                    .await?
                    {
                        CallEnd::Value(value) => values.push(value),
                        CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                    }
                }
                Ok(CallEnd::Value(Value::List(values)))
            }
            Expr::Map(entries) => {
                let mut values = std::collections::BTreeMap::new();
                for (key, expr) in entries {
                    match eval_call(
                        expr, op, source, env, dry_run, desktop, browser, windows, vars, logs,
                        trace, guard, pointer, held, functions, depth, input,
                    )
                    .await?
                    {
                        CallEnd::Value(value) => {
                            values.insert(key.clone(), value);
                        }
                        CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                    }
                }
                Ok(CallEnd::Value(Value::Map(values)))
            }
            Expr::Field { base, field } => {
                let value = match eval_call(
                    base, op, source, env, dry_run, desktop, browser, windows, vars, logs, trace,
                    guard, pointer, held, functions, depth, input,
                )
                .await?
                {
                    CallEnd::Value(value) => value,
                    CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                };
                match value {
                    Value::Map(map) => {
                        map.get(field).cloned().map(CallEnd::Value).ok_or_else(|| {
                            RuntimeError::new(op.span.clone(), format!("map has no field {field}"))
                        })
                    }
                    _ => Err(RuntimeError::new(
                        op.span.clone(),
                        "field access needs a map",
                    )),
                }
            }
            Expr::Index { base, index } => {
                let value = match eval_call(
                    base, op, source, env, dry_run, desktop, browser, windows, vars, logs, trace,
                    guard, pointer, held, functions, depth, input,
                )
                .await?
                {
                    CallEnd::Value(value) => value,
                    CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                };
                let Value::List(items) = value else {
                    return Err(RuntimeError::new(op.span.clone(), "index needs a list"));
                };
                let index = match eval_call(
                    index, op, source, env, dry_run, desktop, browser, windows, vars, logs, trace,
                    guard, pointer, held, functions, depth, input,
                )
                .await?
                {
                    CallEnd::Value(Value::Int(index)) => index,
                    CallEnd::Value(_) => {
                        return Err(RuntimeError::new(
                            op.span.clone(),
                            "non-integer value used where a number is required",
                        ));
                    }
                    CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                };
                let Some(index) = usize::try_from(index)
                    .ok()
                    .filter(|index| *index < items.len())
                else {
                    return Err(RuntimeError::new(
                        op.span.clone(),
                        "list index is out of range",
                    ));
                };
                Ok(CallEnd::Value(items[index].clone()))
            }
            Expr::Unary { op: unary, expr } => {
                let value = match eval_call(
                    expr, op, source, env, dry_run, desktop, browser, windows, vars, logs, trace,
                    guard, pointer, held, functions, depth, input,
                )
                .await?
                {
                    CallEnd::Value(value) => value,
                    CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                };
                match (unary, value) {
                    (wand_syntax::UnaryOp::Not, Value::Bool(flag)) => {
                        Ok(CallEnd::Value(Value::Bool(!flag)))
                    }
                    _ => Err(RuntimeError::new(op.span.clone(), "not expects a bool")),
                }
            }
            Expr::Binary {
                op: binary,
                left,
                right,
            } => {
                let left = match eval_call(
                    left, op, source, env, dry_run, desktop, browser, windows, vars, logs, trace,
                    guard, pointer, held, functions, depth, input,
                )
                .await?
                {
                    CallEnd::Value(value) => value,
                    CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                };
                if matches!(binary, wand_syntax::BinOp::And | wand_syntax::BinOp::Or) {
                    let Value::Bool(flag) = left else {
                        return Err(RuntimeError::new(
                            op.span.clone(),
                            "and and or expect bools",
                        ));
                    };
                    if (*binary == wand_syntax::BinOp::And && !flag)
                        || (*binary == wand_syntax::BinOp::Or && flag)
                    {
                        return Ok(CallEnd::Value(Value::Bool(flag)));
                    }
                    let right = match eval_call(
                        right, op, source, env, dry_run, desktop, browser, windows, vars, logs,
                        trace, guard, pointer, held, functions, depth, input,
                    )
                    .await?
                    {
                        CallEnd::Value(value) => value,
                        CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                    };
                    return match right {
                        Value::Bool(flag) => Ok(CallEnd::Value(Value::Bool(flag))),
                        _ => Err(RuntimeError::new(
                            op.span.clone(),
                            "and and or expect bools",
                        )),
                    };
                }
                let right = match eval_call(
                    right, op, source, env, dry_run, desktop, browser, windows, vars, logs, trace,
                    guard, pointer, held, functions, depth, input,
                )
                .await?
                {
                    CallEnd::Value(value) => value,
                    CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                };
                crate::value::combine(*binary, left, right, &op.span).map(CallEnd::Value)
            }
            _ => eval(expr, vars, env, &op.span, source).map(CallEnd::Value),
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn invoke<'a>(
    name: &'a str,
    args: &'a [Expr],
    op: &'a wand_ir::Op,
    source: &'a str,
    env: &'a Env,
    dry_run: bool,
    desktop: &'a mut impl DesktopInput,
    browser: &'a mut impl Browser,
    windows: &'a mut impl WindowControl,
    vars: &'a mut Slots,
    logs: &'a mut Vec<String>,
    trace: &'a mut Vec<String>,
    guard: &'a mut Option<ActiveGuard>,
    pointer: &'a mut (i32, i32),
    held: &'a mut Held,
    functions: &'a HashMap<String, &'a Function>,
    depth: usize,
    input: &'a mut dyn BufRead,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<CallEnd, RuntimeError>> + 'a>> {
    Box::pin(async move {
        if depth >= 64 {
            return Err(RuntimeError::new(
                op.span.clone(),
                "recursion depth exceeded",
            ));
        }
        let Some(func) = functions.get(name) else {
            return Err(RuntimeError::new(
                op.span.clone(),
                format!("unknown function {name}"),
            ));
        };
        let mut values = Vec::with_capacity(args.len());
        for arg in args {
            match eval_call(
                arg, op, source, env, dry_run, desktop, browser, windows, vars, logs, trace, guard,
                pointer, held, functions, depth, input,
            )
            .await?
            {
                CallEnd::Value(value) => values.push(value),
                CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
            }
        }
        vars.push_scope();
        for (index, param) in func.params.iter().enumerate() {
            if index < values.len() {
                if param.by_ref {
                    let Expr::Var(target) = &args[index] else {
                        vars.pop_scope();
                        return Err(RuntimeError::new(
                            op.span.clone(),
                            format!("reference parameter ${} needs a variable", param.name),
                        ));
                    };
                    if !vars.alias(&param.name, target) {
                        vars.pop_scope();
                        return Err(RuntimeError::new(
                            op.span.clone(),
                            format!("unknown variable ${target}"),
                        ));
                    }
                } else {
                    vars.bind_current(&param.name, values[index].clone());
                }
            } else if let Some(default) = &param.default {
                let value = eval(default, vars, env, &op.span, source)?;
                vars.bind_current(&param.name, value);
            } else {
                vars.bind_current(&param.name, Value::Null);
            }
        }
        let halt = run_ops(
            &func.body,
            source,
            env,
            dry_run,
            desktop,
            browser,
            windows,
            vars,
            logs,
            trace,
            guard,
            pointer,
            held,
            functions,
            true,
            depth + 1,
            input,
        )
        .await?;
        vars.pop_scope();
        match halt {
            Some(Halt::Return(value)) => Ok(CallEnd::Value(value)),
            Some(Halt::Exit(code)) => Ok(CallEnd::Exit(code)),
            Some(Halt::Break) => Err(RuntimeError::new(
                op.span.clone(),
                "break is outside a loop",
            )),
            None => Ok(CallEnd::Value(Value::Str(String::new()))),
        }
    })
}

fn format_printf(format: &str, args: &[String]) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = format.chars();
    let mut index = 0usize;
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some('s') => {
                let Some(arg) = args.get(index) else {
                    return Err("printf has the wrong number of arguments".to_owned());
                };
                out.push_str(arg);
                index += 1;
            }
            Some(other) => return Err(format!("unknown printf conversion %{other}")),
            None => return Err("printf ends with %".to_owned()),
        }
    }
    if index != args.len() {
        return Err("printf has the wrong number of arguments".to_owned());
    }
    Ok(out)
}

fn append_log(path: &str, text: &str) -> Result<(), String> {
    let file_path = std::path::Path::new(path);
    if let Some(parent) = file_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|_| format!("cannot create {path}"))?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file_path)
        .map_err(|_| format!("cannot open {path}"))?;
    use std::io::Write;
    writeln!(file, "{} {text}", crate::value::now_text())
        .map_err(|_| format!("cannot open {path}"))?;
    Ok(())
}

fn exit_code(code: &CodeExpr, vars: &Slots, span: &wand_syntax::Span) -> Result<i32, RuntimeError> {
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
    vars: &Slots,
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
    vars: &Slots,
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
    vars: &Slots,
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
    vars: &Slots,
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

fn shell_lines_blank(lines: &[Vec<wand_ir::Part>]) -> bool {
    lines.iter().all(|parts| {
        parts
            .iter()
            .all(|part| matches!(part, wand_ir::Part::Lit(text) if text.trim().is_empty()))
    })
}

#[allow(clippy::too_many_arguments)]
async fn interpolate_shell_line(
    parts: &[wand_ir::Part],
    op: &Op,
    source: &str,
    env: &Env,
    dry_run: bool,
    desktop: &mut impl DesktopInput,
    browser: &mut impl Browser,
    windows: &mut impl WindowControl,
    vars: &mut Slots,
    logs: &mut Vec<String>,
    trace: &mut Vec<String>,
    guard: &mut Option<ActiveGuard>,
    pointer: &mut (i32, i32),
    held: &mut Held,
    functions: &HashMap<String, &Function>,
    depth: usize,
    input: &mut dyn BufRead,
    fish: bool,
) -> Result<CallEnd, RuntimeError> {
    let mut text = String::new();
    for part in parts {
        match part {
            wand_ir::Part::Lit(lit) => text.push_str(lit),
            wand_ir::Part::Group(inner) => {
                match eval_call(
                    inner, op, source, env, dry_run, desktop, browser, windows, vars, logs, trace,
                    guard, pointer, held, functions, depth, input,
                )
                .await?
                {
                    CallEnd::Value(value) => text.push_str(&quote_shell(&value.as_text(), fish)),
                    CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                }
            }
            other => {
                let value = eval(
                    &Expr::String(vec![other.clone()]),
                    vars,
                    env,
                    &op.span,
                    source,
                )?;
                text.push_str(&quote_shell(&value.as_text(), fish));
            }
        }
    }
    Ok(CallEnd::Value(Value::Str(text)))
}

fn quote_shell(value: &str, fish: bool) -> String {
    if fish {
        let mut out = String::from("'");
        for ch in value.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '\'' => out.push_str("\\'"),
                _ => out.push(ch),
            }
        }
        out.push('\'');
        out
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

fn run_shell(lines: &[String], env: &Env, span: &wand_syntax::Span) -> Result<(), RuntimeError> {
    let Some(shell) = env.get("SHELL").filter(|shell| !shell.is_empty()) else {
        return Err(RuntimeError::new(span.clone(), "cannot run shell"));
    };
    let mut script = lines.join("\n");
    script.push('\n');
    let mut child = std::process::Command::new(shell)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|_| RuntimeError::new(span.clone(), "cannot run shell"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| RuntimeError::new(span.clone(), "cannot run shell"))?;
    use std::io::Write;
    stdin
        .write_all(script.as_bytes())
        .map_err(|_| RuntimeError::new(span.clone(), "cannot run shell"))?;
    drop(stdin);
    let status = child
        .wait()
        .map_err(|_| RuntimeError::new(span.clone(), "cannot run shell"))?;
    if status.success() {
        Ok(())
    } else {
        let code = status.code().unwrap_or(1);
        Err(RuntimeError::new(
            span.clone(),
            format!("shell exited with status {code}"),
        ))
    }
}

fn button_word(button: Button) -> &'static str {
    match button {
        Button::Left => "left",
        Button::Right => "right",
        Button::Middle => "middle",
    }
}

async fn release_held(
    desktop: &mut impl DesktopInput,
    held: &mut Held,
    dry_run: bool,
) -> Result<(), RuntimeError> {
    let mut failed = None;
    for button in [Button::Left, Button::Right, Button::Middle] {
        if !held.get(button) {
            continue;
        }
        if !dry_run
            && let Err(err) = desktop.release(desk_button(button)).await
            && failed.is_none()
        {
            failed = Some(RuntimeError::new(0..0, err.message));
        }
        held.set(button, false);
    }
    match failed {
        Some(err) => Err(err),
        None => Ok(()),
    }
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
                &[],
                &mut std::io::empty(),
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
            "web.read \"h1\" into $title\nprint $title\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["INV-1".to_owned()]);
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
            "$n = 0\nrepeat 5 as $i\n  $n = $n + 1\n  if $i == 2\n    break\n  end\nend\nprint $n\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["3".to_owned()]);
    }

    #[test]
    fn repeat_while_stops_and_assert_names_the_message() {
        let (outcome, _, _) = run(
            "$n = 0\nrepeat while $n < 3\n  $n = $n + 1\nend\nprint $n\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["3".to_owned()]);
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
        let err = run("repeat -1\nprint \"x\"\nend\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("negative"));
        let err = run("$n = 1 / 0\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("integer arithmetic failed"));
        let err = run("$n = 9223372036854775807 + 1\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("integer arithmetic failed"));
    }

    #[test]
    fn short_circuit_skips_the_unused_side() {
        let (outcome, _, _) =
            run("$ok = true or (1 / 0 == 1)\nprint $ok\n", Env::new(), false).unwrap();
        assert!(outcome.logs[0].contains("true"));
        let (outcome, _, _) = run(
            "$ok = false and (1 / 0 == 1)\nprint $ok\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert!(outcome.logs[0].contains("false"));
        let err = run("$ok = false or (1 / 0 == 1)\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("integer arithmetic failed"));
        let err = lower(&parse("$ok = true or $missing\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("unknown variable"));
    }

    #[test]
    fn list_indexes_read_numbers_text_and_fields() {
        let (outcome, _, _) = run(
            "$items = [10, \"a\", 30]\nprint $items[0]\nprint $items[1]\n$i = 2\nprint $items[$i]\n$wins = [{title: \"Ada\"}]\nprint $wins[0].title\n$grid = [[1, 2], [3, 4]]\nprint $grid[1][0]\nprint $items[0 + 2]\nrepeat $items[0]\n  print \"n\"\nend\n",
            Env::new(),
            false,
        )
        .unwrap();
        let mut expected = vec!["10", "a", "30", "Ada", "3", "30"];
        expected.extend(std::iter::repeat_n("n", 10));
        assert_eq!(
            outcome.logs,
            expected.into_iter().map(str::to_owned).collect::<Vec<_>>()
        );
        let err = lower(&parse("$n = 1\nprint $n[0]\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("index needs a list"));
        let err =
            lower(&parse("$items = [1]\nprint $items[\"a\"]\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("list index needs an integer"));
        let err = run("$items = [10]\nprint $items[1]\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("list index is out of range"));
        let err = run("$items = [10]\nprint $items[-1]\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("list index is out of range"));
        let err = run("$items = []\nprint $items[0]\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("list index is out of range"));
        let err = run(
            "fn wrapped()\n  return 1\nend\nprint wrapped()[0]\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("index needs a list"));
        let err = run(
            "fn label()\n  return \"a\"\nend\n$items = [1]\nprint $items[label()]\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("non-integer value"));
    }

    #[test]
    fn maps_lists_fields_and_now() {
        let (outcome, _, _) = run(
            "$m = {title: \"Hi\", pid: 4}\nprint $m.title\nprint \"{{$m.pid}}\"\nprint [1, 2]\nprint now()\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert!(outcome.logs[0].contains("Hi"));
        assert!(outcome.logs[1].contains("4"));
        assert!(outcome.logs[2].contains("[1, 2]"));
        assert!(outcome.logs[3].contains("2026"));
        let err = lower(&parse("$n = 1\nprint $n.title\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("field access needs a map"));
        let err = run(
            "$m = {title: \"Hi\"}\nprint $m.missing\n",
            Env::new(),
            false,
        )
        .unwrap_err();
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
            "$base = \"https://app.example.com\"\n$customer = \"ACME d.o.o.\"\nweb.open\nweb.goto \"$base/login\"\nweb.fill \"#email\" $env.APP_USER\nweb.fill \"#password\" $env.APP_PASS secret\nweb.click \"button[type=submit]\"\nweb.wait_for \"#dashboard\"\nweb.goto \"$base/invoices/new\"\nweb.fill \"input[name=customer]\" $customer\nweb.select \"#currency\" \"RSD\"\nweb.click \"#submit\"\nweb.wait_for \".toast-success\"\nweb.read \".invoice-number\" into $inv\nif $inv == \"\"\n  print \"no invoice number, aborting\"\n  exit 1\nend\nprint \"created $inv for $customer\"\nsave.csv \"{}\" [$inv, $customer, now()] append\nweb.close\n",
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
            "win.find \"Editor\" class=\"invoice-editor\" into $w\nwin.activate $w\nprint $w.title\n",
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
            "win.find \"Editor\" into $w\nprint $w.handle\n",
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
    fn shell_block_keeps_case_and_shares_one_shell() {
        let dir = std::env::temp_dir().join(format!("wand-shell-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let case_file = dir.join("case.txt");
        let pwd_file = dir.join("pwd.txt");
        let mut env = Env::new();
        env.insert("SHELL".to_owned(), "/usr/bin/bash".to_owned());
        let source = format!(
            "@shell\nprintf '%s\\n' MixedCase > {}\ncd {}\npwd > {}\n@endshell\n",
            case_file.display(),
            dir.display(),
            pwd_file.display()
        );
        run(&source, env.clone(), false).unwrap();
        assert_eq!(std::fs::read_to_string(&case_file).unwrap(), "MixedCase\n");
        assert_eq!(
            std::fs::read_to_string(&pwd_file).unwrap().trim(),
            dir.to_str().unwrap()
        );
        let dry = dir.join("dry.txt");
        let dry_source = format!("@shell\nprintf dry > {}\n@endshell\n", dry.display());
        run(&dry_source, env.clone(), true).unwrap();
        assert!(!dry.exists());
        let err = run("@shell\nexit 7\n@endshell\n", env, false).unwrap_err();
        assert!(err.message.contains("shell exited with status 7"));
        let err = run("@shell\necho Hi\n@endshell\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("cannot run shell"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shell_block_inserts_quoted_wand_values() {
        let dir = std::env::temp_dir().join(format!("wand-shell-interp-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mixed = dir.join("mixed.txt");
        let quoted = dir.join("quoted.txt");
        let bare = dir.join("bare.txt");
        let literal = dir.join("literal.txt");
        let expr = dir.join("expr.txt");
        let mut env = Env::new();
        env.insert("SHELL".to_owned(), "/usr/bin/bash".to_owned());
        env.insert("WAND_SHELL_NAME".to_owned(), "From Env".to_owned());
        let source = format!(
            "$name = \"Mixed Case\"\n$quote = \"it's\"\n$n = 2\n@shell\nprintf '%s\\n' {{{{ $name }}}} > {}\nprintf '%s\\n' {{{{$quote}}}} > {}\nname=ShellValue\nprintf '%s\\n' $name > {}\nprintf '%s\\n' '\\{{{{$name}}}}' > {}\nprintf '%s\\n' {{{{$n + 1}}}} > {}\nprintf '%s\\n' {{{{$env.WAND_SHELL_NAME}}}} >> {}\n@endshell\n",
            mixed.display(),
            quoted.display(),
            bare.display(),
            literal.display(),
            expr.display(),
            mixed.display()
        );
        run(&source, env.clone(), false).unwrap();
        assert_eq!(
            std::fs::read_to_string(&mixed).unwrap(),
            "Mixed Case\nFrom Env\n"
        );
        assert_eq!(std::fs::read_to_string(&quoted).unwrap(), "it's\n");
        assert_eq!(std::fs::read_to_string(&bare).unwrap(), "ShellValue\n");
        assert_eq!(std::fs::read_to_string(&literal).unwrap(), "{{$name}}\n");
        assert_eq!(std::fs::read_to_string(&expr).unwrap(), "3\n");
        let dry = dir.join("dry-interp.txt");
        let dry_source = format!(
            "$name = \"Mixed Case\"\n@shell\nprintf '%s\\n' {{{{$name}}}} > {}\n@endshell\n",
            dry.display()
        );
        run(&dry_source, env.clone(), true).unwrap();
        assert!(!dry.exists());
        let err = run(
            "@shell\necho {{$env.WAND_SHELL_MISSING}}\n@endshell\n",
            env.clone(),
            true,
        )
        .unwrap_err();
        assert!(err.message.contains("WAND_SHELL_MISSING"));
        if std::path::Path::new("/usr/bin/fish").exists() {
            let fish_file = dir.join("fish.txt");
            let mut fish_env = Env::new();
            fish_env.insert("SHELL".to_owned(), "/usr/bin/fish".to_owned());
            let fish_source = format!(
                "$quote = \"it's\"\n@shell\nprintf '%s\\n' {{{{$quote}}}} > {}\n@endshell\n",
                fish_file.display()
            );
            run(&fish_source, fish_env, false).unwrap();
            assert_eq!(std::fs::read_to_string(&fish_file).unwrap(), "it's\n");
        }
        let err = lower(&parse("@shell\necho {{$missing}}\n@endshell\n").unwrap()).unwrap_err();
        assert!(err.message.contains("unknown variable"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mouse_hold_overlaps_and_releases_leftovers() {
        let (_, desktop, _) = run(
            "mouse.down\nsleep 1ms\nmouse.down button=right\nmouse.move 400 300\nsleep 1ms\nmouse.up\nsleep 1ms\nmouse.up button=right\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(
            desktop.calls,
            vec![
                wand_desktop::DesktopCall::Press {
                    button: DeskButton::Left
                },
                wand_desktop::DesktopCall::Press {
                    button: DeskButton::Right
                },
                wand_desktop::DesktopCall::Move {
                    x: 400,
                    y: 300,
                    relative: false,
                    dur_ms: 300,
                },
                wand_desktop::DesktopCall::Release {
                    button: DeskButton::Left
                },
                wand_desktop::DesktopCall::Release {
                    button: DeskButton::Right
                },
            ]
        );
        let (_, desktop, _) = run("mouse.down\nmouse.up\n", Env::new(), false).unwrap();
        assert_eq!(
            desktop.calls,
            vec![
                wand_desktop::DesktopCall::Press {
                    button: DeskButton::Left
                },
                wand_desktop::DesktopCall::Release {
                    button: DeskButton::Left
                },
            ]
        );
        let (_, desktop, _) = run(
            "mouse.down button=middle\nmouse.up button=middle\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert!(matches!(
            desktop.calls.as_slice(),
            [
                wand_desktop::DesktopCall::Press {
                    button: DeskButton::Middle
                },
                wand_desktop::DesktopCall::Release {
                    button: DeskButton::Middle
                }
            ]
        ));
        let (_, desktop, _) = run("mouse.down\n", Env::new(), false).unwrap();
        assert!(matches!(
            desktop.calls.last(),
            Some(wand_desktop::DesktopCall::Release {
                button: DeskButton::Left
            })
        ));
        let err = run("mouse.up\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("left button is not down"));
        let err = run("mouse.down\nmouse.down\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("left button is already down"));
        let err = run("mouse.down\nmouse.click\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("left button is already down"));
        let err = run("mouse.down\nmouse.drag 0 0 4 0\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("left button is already down"));
        let err = run("mouse.up\n", Env::new(), true).unwrap_err();
        assert!(err.message.contains("left button is not down"));
        let program = lower(&parse("mouse.down\nassert false\n").expect("syntax")).expect("check");
        let mut desktop = MockDesktop::default();
        let mut browser = MockBrowser::default();
        let mut windows = wand_window::MockWindow::default();
        let err = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime")
            .block_on(execute(
                "mouse.down\nassert false\n",
                &program,
                &Env::new(),
                false,
                &mut desktop,
                &mut browser,
                &mut windows,
                &[],
                &mut std::io::empty(),
            ))
            .unwrap_err();
        assert!(err.message.contains("assert"));
        assert!(matches!(
            desktop.calls.as_slice(),
            [
                wand_desktop::DesktopCall::Press {
                    button: DeskButton::Left
                },
                wand_desktop::DesktopCall::Release {
                    button: DeskButton::Left
                }
            ]
        ));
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

    #[test]
    fn functions_quotes_plus_and_case_run() {
        let (outcome, _, _) = run(
            "fn greet($name, $title)\n  return $title + \" \" + $name\nend\n$out = greet(\"Ada\", \"Dr\")\nprint $out\nGreet(\"Bea\", \"Ms\")\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["Dr Ada".to_owned()]);
        let (outcome, _, _) = run(
            "$n = \"15\" + 1\n$word = \"emil\" + \"beli\"\n$mix = \"a15\" + 1\nprint $n\nprint $word\nprint $mix\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(
            outcome.logs,
            vec!["16".to_owned(), "emilbeli".to_owned(), "a151".to_owned()]
        );
        let (outcome, _, _) = run(
            "$name = 'emil'\nprint $name\nprint \"'emil'\"\nprint '\"emil\"'\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(
            outcome.logs,
            vec![
                "emil".to_owned(),
                "'emil'".to_owned(),
                "\"emil\"".to_owned()
            ]
        );
        let (outcome, _, _) = run(
            "fn inc(&$n)\n  $n = $n + 1\nend\n$x = 1\ninc($x)\nprint $x\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["2".to_owned()]);
        let (outcome, _, _) = run(
            "fn title($name, ?$title)\n  return $title\nend\nprint title(\"Ada\")\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["null".to_owned()]);
        let (outcome, _, _) = run(
            "fn foo($a = 1, $b, $c = true)\n  print $c\nend\nfoo(5, \"x\")\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["true".to_owned()]);
        let err = lower(&parse("fn foo($a = 1, $b, $c = true)\nend\nfoo(5)\n").expect("syntax"))
            .unwrap_err();
        assert!(err.message.contains("too few"));
        let err = lower(&parse("print null + 1\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("null"));
        let err = lower(&parse("return 1\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("outside a function"));
        let err = lower(&parse("fn inc(&$n)\nend\ninc(1)\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("reference"));
        let err = lower(&parse("fn add()\nend\nfn Add()\nend\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("already defined"));
        let err = lower(&parse("missing()\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("unknown function"));
        let err = lower(&parse("fn one($a)\nend\none(1, 2)\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("too many"));
        assert!(parse("local $n = 1\nfn add()\nend\nlocal $m\n").is_err());
        let err = std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                run(
                    "fn down($n)\n  if $n == 0\n    return 0\n  end\n  return down($n - 1)\nend\ndown(80)\n",
                    Env::new(),
                    false,
                )
            })
            .expect("thread")
            .join()
            .expect("stack")
            .unwrap_err();
        assert!(err.message.contains("recursion"));
    }

    #[test]
    fn printf_and_file_log() {
        let (outcome, _, _) = run("printf \"n=%s\" 3\n", Env::new(), false).unwrap();
        assert_eq!(outcome.logs, vec!["n=3".to_owned()]);
        assert!(outcome.trace.iter().any(|line| line.starts_with("printf")));
        let err = lower(&parse("printf \"n=%s %s\" 1\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains("printf"));
        let err = lower(&parse("printf \"n=%d\" 1\n").expect("syntax")).unwrap_err();
        assert!(err.message.contains('%'));
        let dir = scratch("log");
        let path = dir.join("run.log");
        let source = format!("log \"started\" file=\"{}\"\n", path.display());
        let (outcome, _, _) = run(&source, Env::new(), false).unwrap();
        assert!(outcome.logs.is_empty());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("started"));
        assert!(text.contains('T') && text.contains('Z'));
        let blocked = dir.join("blocked");
        std::fs::write(&blocked, "x").unwrap();
        let missing = blocked.join("run.log");
        let source = format!("log \"started\" file=\"{}\"\n", missing.display());
        let err = run(&source, Env::new(), false).unwrap_err();
        assert!(err.message.contains("cannot"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_keeps_file_locals_private() {
        use wand_syntax::expand_imports;
        let dir = scratch("import");
        let lib = dir.join("lib.wand");
        std::fs::write(
            &lib,
            "local $prefix = \"hi\"\nfn greet()\n  return $prefix\nend\n",
        )
        .unwrap();
        let main = dir.join("main.wand");
        let source = "import \"lib.wand\"\nprint greet()\n";
        std::fs::write(&main, source).unwrap();
        let expanded = expand_imports(source, &main).unwrap();
        let (outcome, _, _) = run(&expanded, Env::new(), false).unwrap();
        assert_eq!(outcome.logs, vec!["hi".to_owned()]);
        let leaked = format!("{expanded}print $prefix\n");
        assert!(lower(&parse(&leaked).expect("syntax")).is_err());
        std::fs::write(&lib, "print \"no\"\n").unwrap();
        let err = expand_imports(source, &main).unwrap_err();
        assert!(err.errors[0].message.contains("functions"));
        let err = expand_imports("import \"gone.wand\"\n", &main).unwrap_err();
        assert!(err.errors[0].message.contains("cannot read"));
        std::fs::write(&lib, "import \"main.wand\"\n").unwrap();
        std::fs::write(&main, "import \"lib.wand\"\n").unwrap();
        let err = expand_imports("import \"lib.wand\"\n", &main).unwrap_err();
        assert!(err.errors[0].message.contains("import cycle"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn run_io(source: &str, args: &[&str], lines: &str) -> Result<Outcome, RuntimeError> {
        let program = lower(&parse(source).expect("syntax")).expect("check");
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let mut input = std::io::Cursor::new(lines.to_owned());
        let mut desktop = MockDesktop::default();
        let mut browser = MockBrowser::default();
        let mut windows = wand_window::MockWindow::default();
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime")
            .block_on(execute(
                source,
                &program,
                &Env::new(),
                false,
                &mut desktop,
                &mut browser,
                &mut windows,
                &args,
                &mut input,
            ))
    }

    #[test]
    fn parameters_are_text_or_integers() {
        let outcome = run_io("print $param[0]\nprint $param[1]\n", &["10", "Ada"], "").unwrap();
        assert_eq!(outcome.logs, vec!["10".to_owned(), "Ada".to_owned()]);
        let outcome = run_io("repeat $param[0]\n  print \"x\"\nend\n", &["2"], "").unwrap();
        assert_eq!(outcome.logs, vec!["x".to_owned(), "x".to_owned()]);
        let outcome = run_io("print $param[0]\n", &["10a"], "").unwrap();
        assert_eq!(outcome.logs, vec!["10a".to_owned()]);
        let mut args = vec!["n"; 254];
        args.push("last");
        let outcome = run_io("print $param[254]\n", &args, "").unwrap();
        assert_eq!(outcome.logs, vec!["last".to_owned()]);
        let err = run_io("print $param[1]\n", &["only"], "").unwrap_err();
        assert!(
            err.message.contains("parameter 1 is not set"),
            "{}",
            err.message
        );
        let err = run_io("repeat $param[0]\nend\n", &["abc"], "").unwrap_err();
        assert!(err.message.contains("non-integer"), "{}", err.message);
    }

    #[test]
    fn input_reads_a_line_and_keeps_numbers() {
        let outcome = run_io(
            "input \"How many times to loop:\" into $n\nrepeat $n\n  print \"x\"\nend\n",
            &[],
            "5\n",
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["x".to_owned(); 5]);
        assert!(
            outcome
                .trace
                .iter()
                .any(|line| line.contains("How many times"))
        );
        let outcome = run_io("input \"name:\" into $n\nprint $n\n", &[], "Ada\n").unwrap();
        assert_eq!(outcome.logs, vec!["Ada".to_owned()]);
        let outcome = run_io("input \"name:\" into $n\nprint $n\n", &[], "\n").unwrap();
        assert_eq!(outcome.logs, vec!["".to_owned()]);
        let err = run_io("input \"name:\" into $n\n", &[], "").unwrap_err();
        assert!(err.message.contains("end of input"), "{}", err.message);
        let err = run_io("input \"n:\" into $n\nrepeat $n\nend\n", &[], "abc\n").unwrap_err();
        assert!(err.message.contains("non-integer"), "{}", err.message);
    }
}
