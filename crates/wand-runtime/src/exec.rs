use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::time::Duration;

use wand_a11y::{A11yControl, A11yElement, A11yQuery, ClickResult, ClickVia};
use wand_browser::{
    Browser, Button as WebButton, ElementState, LoadWait, OpenOptions, SelectBy, TabInfo,
};
use wand_desktop::{
    Button as DeskButton, DesktopInput, parse_chord, parse_key, sample_curve, sample_line,
};
use wand_ir::{CodeExpr, Expr, Function, GuardMode, HttpReq, Op, OpKind, Program};
use wand_screen::{ScreenCapture, find_template, pixel_color};
use wand_syntax::Button;
use wand_window::{WindowControl, WindowInfo, WindowTarget};

use crate::error::RuntimeError;
use crate::read;
use crate::value::{SecretDisplay, Slots, Value, apply_builtin, argument_value, eval};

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
    screen: &mut impl ScreenCapture,
    a11y: &mut impl A11yControl,
    args: &[String],
    input: &mut dyn BufRead,
    file: &str,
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
        screen,
        a11y,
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
        file,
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
    screen: &'a mut impl ScreenCapture,
    a11y: &'a mut impl A11yControl,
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
    file: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<Halt>, RuntimeError>> + 'a>> {
    Box::pin(async move {
        for op in ops {
            match &op.kind {
                OpKind::Assign { name, expr } => {
                    let value = match eval_call(
                        expr, op, source, env, dry_run, desktop, browser, windows, screen, a11y,
                        vars, logs, trace, guard, pointer, held, functions, depth, input, file,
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
                        expr, op, source, env, dry_run, desktop, browser, windows, screen, a11y,
                        vars, logs, trace, guard, pointer, held, functions, depth, input, file,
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
                        expr, op, source, env, dry_run, desktop, browser, windows, screen, a11y,
                        vars, logs, trace, guard, pointer, held, functions, depth, input, file,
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
                        name, args, op, source, env, dry_run, desktop, browser, windows, screen,
                        a11y, vars, logs, trace, guard, pointer, held, functions, depth, input,
                        file,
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
                        if evaled.json {
                            let raw = browser
                                .eval_json_value(&source_js)
                                .await
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                            let value = read::from_json(&raw, false, 0)
                                .map_err(|err| RuntimeError::new(op.span.clone(), err))?;
                            if let Some(name) = &evaled.into {
                                vars.assign(name, value, in_fn);
                            }
                        } else {
                            let value = browser
                                .eval(&source_js)
                                .await
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                            if let Some(name) = &evaled.into {
                                vars.assign(name, Value::Str(value), in_fn);
                            }
                        }
                    } else if let Some(name) = &evaled.into {
                        if evaled.json {
                            vars.assign(name, Value::Null, in_fn);
                        } else {
                            vars.assign(name, Value::Str(String::new()), in_fn);
                        }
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
                OpKind::WebTabs { into } => {
                    trace.push(format!("web.tabs into ${into}"));
                    let tabs = if dry_run {
                        vec![TabInfo {
                            index: 0,
                            title: "<dry-run>".to_owned(),
                            url: String::new(),
                            active: true,
                        }]
                    } else {
                        browser
                            .tabs()
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    vars.assign(
                        into,
                        Value::List(tabs.into_iter().map(tab_value).collect()),
                        in_fn,
                    );
                }
                OpKind::WebTab(tab) => {
                    match tab {
                        wand_ir::WebTab::Index(index) => {
                            let index = i64::from(eval_int(index, vars, env, &op.span, source)?);
                            trace.push(format!("web.tab {index}"));
                            if !dry_run {
                                browser.switch_tab_index(index).await.map_err(|err| {
                                    RuntimeError::new(op.span.clone(), err.message)
                                })?;
                            }
                        }
                        wand_ir::WebTab::Title(title) => {
                            let title = eval(title, vars, env, &op.span, source)?.as_text();
                            trace.push(format!("web.tab title={title}"));
                            if !dry_run {
                                browser.switch_tab_title(&title).await.map_err(|err| {
                                    RuntimeError::new(op.span.clone(), err.message)
                                })?;
                            }
                        }
                        wand_ir::WebTab::Url(url) => {
                            let url = eval(url, vars, env, &op.span, source)?.as_text();
                            trace.push(format!("web.tab url={url}"));
                            if !dry_run {
                                browser.switch_tab_url(&url).await.map_err(|err| {
                                    RuntimeError::new(op.span.clone(), err.message)
                                })?;
                            }
                        }
                        wand_ir::WebTab::New(url) => {
                            let url = eval(url, vars, env, &op.span, source)?.as_text();
                            trace.push(format!("web.tab new {url}"));
                            if !dry_run {
                                browser.new_tab(&url).await.map_err(|err| {
                                    RuntimeError::new(op.span.clone(), err.message)
                                })?;
                            }
                        }
                        wand_ir::WebTab::Close => {
                            trace.push("web.tab close".to_owned());
                            if !dry_run {
                                browser.close_tab().await.map_err(|err| {
                                    RuntimeError::new(op.span.clone(), err.message)
                                })?;
                            }
                        }
                    }
                }
                OpKind::WebFrame { main, selector } => {
                    if *main {
                        trace.push("web.frame main".to_owned());
                        if !dry_run {
                            browser
                                .frame(None)
                                .await
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        }
                    } else if let Some(selector) = selector {
                        let selector = eval(selector, vars, env, &op.span, source)?.as_text();
                        trace.push(format!("web.frame {selector}"));
                        if !dry_run {
                            browser
                                .frame(Some(&selector))
                                .await
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        }
                    }
                }
                OpKind::WebDialog { accept, prompt } => {
                    let prompt = match prompt {
                        Some(prompt) => Some(eval(prompt, vars, env, &op.span, source)?.as_text()),
                        None => None,
                    };
                    trace.push(if *accept {
                        "web.dialog accept".to_owned()
                    } else {
                        "web.dialog dismiss".to_owned()
                    });
                    if !dry_run {
                        browser
                            .set_dialog_policy(*accept, prompt.as_deref())
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebUpload { selector, paths } => {
                    let selector = eval(selector, vars, env, &op.span, source)?.as_text();
                    let mut files = Vec::new();
                    for path in paths {
                        let path = eval(path, vars, env, &op.span, source)?.as_text();
                        let absolute = absolute_path(&path)
                            .map_err(|err| RuntimeError::new(op.span.clone(), err))?;
                        if !absolute.is_file() {
                            return Err(RuntimeError::new(
                                op.span.clone(),
                                format!("cannot read {}", absolute.display()),
                            ));
                        }
                        files.push(absolute.display().to_string());
                    }
                    trace.push(format!("web.upload {selector}"));
                    if !dry_run {
                        browser
                            .upload(&selector, &files)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WebDownload { dir, timeout, into } => {
                    let dir = match dir {
                        Some(dir) => Some(eval(dir, vars, env, &op.span, source)?.as_text()),
                        None => None,
                    };
                    trace.push(format!("web.download into ${into}"));
                    let path = if dry_run {
                        "<dry-run>".to_owned()
                    } else {
                        browser
                            .wait_download(
                                dir.as_deref(),
                                Duration::from_millis(timeout.as_millis()),
                            )
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    vars.assign(into, Value::Str(path), in_fn);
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
                OpKind::Shell {
                    lines,
                    into,
                    status,
                } => {
                    if into.is_some() {
                        trace.push(format!("shell into ${}", into.as_deref().unwrap_or("")));
                    } else {
                        trace.push("shell".to_owned());
                    }
                    if shell_lines_blank(lines) && into.is_none() && status.is_none() {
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
                            line, op, source, env, dry_run, desktop, browser, windows, screen,
                            a11y, vars, logs, trace, guard, pointer, held, functions, depth, input,
                            file, fish,
                        )
                        .await?
                        {
                            CallEnd::Value(value) => script.push(value.as_text()),
                            CallEnd::Exit(code) => return Ok(Some(Halt::Exit(code))),
                        }
                    }
                    if dry_run {
                        if let Some(name) = into {
                            vars.assign(name, Value::Str(String::new()), in_fn);
                        }
                        if let Some(name) = status {
                            vars.assign(name, Value::Int(0), in_fn);
                        }
                        continue;
                    }
                    let (captured, code) = run_shell(&script, env, &op.span, into.is_some())?;
                    if let Some(name) = into {
                        vars.assign(name, Value::Str(captured.unwrap_or_default()), in_fn);
                    }
                    if let Some(name) = status {
                        vars.assign(name, Value::Int(i64::from(code)), in_fn);
                    } else if code != 0 {
                        return Err(RuntimeError::new(
                            op.span.clone(),
                            format!("shell exited with status {code}"),
                        ));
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
                        body, source, env, dry_run, desktop, browser, windows, screen, a11y, vars,
                        logs, trace, guard, pointer, held, functions, in_fn, depth, input, file,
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
                            body, source, env, dry_run, desktop, browser, windows, screen, a11y,
                            vars, logs, trace, guard, pointer, held, functions, in_fn, depth,
                            input, file,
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
                            body, source, env, dry_run, desktop, browser, windows, screen, a11y,
                            vars, logs, trace, guard, pointer, held, functions, in_fn, depth,
                            input, file,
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
                OpKind::For {
                    first,
                    second,
                    iterable,
                    body,
                } => {
                    let value = eval(iterable, vars, env, &op.span, source)?;
                    trace.push("for".to_owned());
                    let steps = for_steps(value, second.is_some(), &op.span)?;
                    for (left, right) in steps {
                        vars.assign(first, left, in_fn);
                        if let (Some(name), Some(item)) = (second, right) {
                            vars.assign(name, item, in_fn);
                        }
                        if let Some(halt) = run_ops(
                            body, source, env, dry_run, desktop, browser, windows, screen, a11y,
                            vars, logs, trace, guard, pointer, held, functions, in_fn, depth,
                            input, file,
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
                OpKind::Try { body, else_body } => {
                    trace.push("try".to_owned());
                    match run_ops(
                        body, source, env, dry_run, desktop, browser, windows, screen, a11y, vars,
                        logs, trace, guard, pointer, held, functions, in_fn, depth, input, file,
                    )
                    .await
                    {
                        Ok(halt) => {
                            if halt.is_some() {
                                return Ok(halt);
                            }
                        }
                        Err(err) => {
                            vars.assign("error", error_value(&err, source, file), in_fn);
                            if let Some(halt) = run_ops(
                                else_body, source, env, dry_run, desktop, browser, windows, screen,
                                a11y, vars, logs, trace, guard, pointer, held, functions, in_fn,
                                depth, input, file,
                            )
                            .await?
                            {
                                return Ok(Some(halt));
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
                OpKind::WinMove { target, x, y } => {
                    let value = eval(target, vars, env, &op.span, source)?;
                    let x = eval_int(x, vars, env, &op.span, source)?;
                    let y = eval_int(y, vars, env, &op.span, source)?;
                    trace.push(format!("win.move {x} {y}"));
                    if !dry_run {
                        let target = window_target(&value, &op.span)?;
                        windows
                            .move_to(&target, x, y)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WinResize { target, w, h } => {
                    let value = eval(target, vars, env, &op.span, source)?;
                    let w = eval_int(w, vars, env, &op.span, source)?;
                    let h = eval_int(h, vars, env, &op.span, source)?;
                    trace.push(format!("win.resize {w} {h}"));
                    if !dry_run {
                        let target = window_target(&value, &op.span)?;
                        windows
                            .resize(&target, w, h)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WinMaximize { target, on } => {
                    let value = eval(target, vars, env, &op.span, source)?;
                    trace.push(if *on {
                        "win.maximize".to_owned()
                    } else {
                        "win.maximize off".to_owned()
                    });
                    if !dry_run {
                        let target = window_target(&value, &op.span)?;
                        windows
                            .maximize(&target, *on)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::WinWorkspace { target, workspace } => {
                    let value = eval(target, vars, env, &op.span, source)?;
                    let workspace = eval(workspace, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("win.workspace {workspace}"));
                    if !dry_run {
                        let target = window_target(&value, &op.span)?;
                        windows
                            .set_workspace(&target, &workspace)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::ScreenShot { path, region } => {
                    let path = eval(path, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("screen.shot {path}"));
                    if !dry_run {
                        let mut frame = screen
                            .capture()
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        if let Some((x, y, w, h)) = region {
                            frame = frame
                                .crop_logical(
                                    eval_int(x, vars, env, &op.span, source)?,
                                    eval_int(y, vars, env, &op.span, source)?,
                                    eval_int(w, vars, env, &op.span, source)?,
                                    eval_int(h, vars, env, &op.span, source)?,
                                )
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        }
                        let bytes = wand_screen::encode_png(&frame)
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        if let Some(parent) = std::path::Path::new(&path).parent()
                            && !parent.as_os_str().is_empty()
                        {
                            std::fs::create_dir_all(parent).map_err(|err| {
                                RuntimeError::new(
                                    op.span.clone(),
                                    format!("cannot write {path}: {err}"),
                                )
                            })?;
                        }
                        std::fs::write(&path, bytes).map_err(|err| {
                            RuntimeError::new(
                                op.span.clone(),
                                format!("cannot write {path}: {err}"),
                            )
                        })?;
                    }
                }
                OpKind::ScreenPixel { x, y, into } => {
                    let x = eval_int(x, vars, env, &op.span, source)?;
                    let y = eval_int(y, vars, env, &op.span, source)?;
                    trace.push(format!("screen.pixel {x} {y} into ${into}"));
                    let color = if dry_run {
                        "#000000".to_owned()
                    } else {
                        let frame = screen
                            .capture()
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        pixel_color(&frame, x, y)
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    vars.assign(into, Value::Str(color), in_fn);
                }
                OpKind::ScreenFind {
                    path,
                    region,
                    threshold,
                    timeout,
                    exact,
                    into,
                } => {
                    let path = eval(path, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("screen.find {path} into ${into}"));
                    let hit = if dry_run {
                        Value::Null
                    } else {
                        let needle_bytes = std::fs::read(&path).map_err(|err| {
                            RuntimeError::new(op.span.clone(), format!("cannot read {path}: {err}"))
                        })?;
                        let needle = wand_screen::decode_png(&needle_bytes)
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        let deadline =
                            std::time::Instant::now() + Duration::from_millis(timeout.as_millis());
                        loop {
                            let mut frame = screen
                                .capture()
                                .await
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                            if let Some((x, y, w, h)) = region {
                                frame = frame
                                    .crop_logical(
                                        eval_int(x, vars, env, &op.span, source)?,
                                        eval_int(y, vars, env, &op.span, source)?,
                                        eval_int(w, vars, env, &op.span, source)?,
                                        eval_int(h, vars, env, &op.span, source)?,
                                    )
                                    .map_err(|err| {
                                        RuntimeError::new(op.span.clone(), err.message)
                                    })?;
                            }
                            match find_template(&frame, &needle, *threshold, *exact)
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                            {
                                Some(found) => {
                                    break hit_value(found);
                                }
                                None if std::time::Instant::now() >= deadline => {
                                    break Value::Null;
                                }
                                None => {
                                    tokio::time::sleep(Duration::from_millis(250)).await;
                                }
                            }
                        }
                    };
                    vars.assign(into, hit, in_fn);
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
                OpKind::Http(req) => {
                    run_http(req, vars, env, source, &op.span, dry_run, trace, in_fn)?;
                }
                OpKind::ClipGet { into } => {
                    trace.push(format!("clip.get into ${into}"));
                    let text = if dry_run {
                        String::new()
                    } else {
                        wand_desktop::clipboard_get()
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    vars.assign(into, Value::Str(text), in_fn);
                }
                OpKind::ClipSet { text } => {
                    let text = eval(text, vars, env, &op.span, source)?.as_text();
                    trace.push("clip.set".to_owned());
                    if !dry_run {
                        wand_desktop::clipboard_set(&text)
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::ClipClear => {
                    trace.push("clip.clear".to_owned());
                    if !dry_run {
                        wand_desktop::clipboard_clear()
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                    }
                }
                OpKind::ReadText { path, into } => {
                    let path = eval(path, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("read.text {path} into ${into}"));
                    let text = read::read_text(&path)
                        .map_err(|err| RuntimeError::new(op.span.clone(), err))?;
                    vars.assign(into, Value::Str(text), in_fn);
                }
                OpKind::ReadLines { path, into } => {
                    let path = eval(path, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("read.lines {path} into ${into}"));
                    let lines = read::read_lines(&path)
                        .map_err(|err| RuntimeError::new(op.span.clone(), err))?;
                    vars.assign(into, Value::List(lines), in_fn);
                }
                OpKind::ReadJson {
                    path,
                    into,
                    floats_error,
                } => {
                    let path = eval(path, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("read.json {path} into ${into}"));
                    let value = read::read_json(&path, *floats_error)
                        .map_err(|err| RuntimeError::new(op.span.clone(), err))?;
                    vars.assign(into, value, in_fn);
                }
                OpKind::ReadCsv {
                    path,
                    into,
                    header,
                    delimiter,
                } => {
                    let path = eval(path, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("read.csv {path} into ${into}"));
                    let rows = read::read_csv(&path, *header, *delimiter)
                        .map_err(|err| RuntimeError::new(op.span.clone(), err))?;
                    vars.assign(into, Value::List(rows), in_fn);
                }
                OpKind::ParseJson {
                    text,
                    into,
                    floats_error,
                } => {
                    let text = eval(text, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("parse.json into ${into}"));
                    let value = read::parse_json(&text, *floats_error)
                        .map_err(|err| RuntimeError::new(op.span.clone(), err))?;
                    vars.assign(into, value, in_fn);
                }
                OpKind::Append { list, value } => {
                    let item = eval(value, vars, env, &op.span, source)?;
                    trace.push(format!("append ${list}"));
                    let Some(Value::List(items)) = vars.get(list).cloned() else {
                        return Err(RuntimeError::new(op.span.clone(), "append needs a list"));
                    };
                    let mut items = items;
                    items.push(item);
                    vars.assign(list, Value::List(items), in_fn);
                }
                OpKind::WinExists { title, class, into } => {
                    let title = eval(title, vars, env, &op.span, source)?.as_text();
                    let class = optional_text(class, vars, env, &op.span, source)?;
                    trace.push(format!("win.exists {title} into ${into}"));
                    let found = if dry_run {
                        true
                    } else {
                        windows
                            .list()
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                            .iter()
                            .any(|window| {
                                window.title.contains(&title)
                                    && class.as_deref().is_none_or(|class| window.class == class)
                            })
                    };
                    vars.assign(into, Value::Bool(found), in_fn);
                }
                OpKind::WebExists {
                    selector,
                    state,
                    timeout,
                    into,
                } => {
                    let selector = eval(selector, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("web.exists {selector} into ${into}"));
                    let found = if dry_run {
                        true
                    } else {
                        let state = match state {
                            wand_syntax::ElementState::Visible => ElementState::Visible,
                            wand_syntax::ElementState::Hidden => ElementState::Hidden,
                            wand_syntax::ElementState::Attached => ElementState::Attached,
                        };
                        browser
                            .exists(&selector, state, Duration::from_millis(timeout.as_millis()))
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    vars.assign(into, Value::Bool(found), in_fn);
                }
                OpKind::UiFind {
                    name,
                    role,
                    app,
                    index,
                    exact,
                    into,
                } => {
                    let query =
                        ui_query(name, role, app, index, *exact, vars, env, &op.span, source)?;
                    trace.push(format!("ui.find {} into ${into}", query.name));
                    let element = if dry_run {
                        dry_element(&query.name)
                    } else {
                        a11y.find(&query)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                            .ok_or_else(|| {
                                RuntimeError::new(
                                    op.span.clone(),
                                    format!("no element matching {}", query.name),
                                )
                            })?
                    };
                    vars.assign(into, element_value(&element), in_fn);
                }
                OpKind::UiExists {
                    name,
                    role,
                    app,
                    index,
                    exact,
                    into,
                } => {
                    let query =
                        ui_query(name, role, app, index, *exact, vars, env, &op.span, source)?;
                    trace.push(format!("ui.exists {} into ${into}", query.name));
                    let found = if dry_run {
                        true
                    } else {
                        a11y.find(&query)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                            .is_some()
                    };
                    vars.assign(into, Value::Bool(found), in_fn);
                }
                OpKind::UiWait {
                    name,
                    role,
                    app,
                    index,
                    exact,
                    timeout,
                    into,
                } => {
                    let query =
                        ui_query(name, role, app, index, *exact, vars, env, &op.span, source)?;
                    trace.push(format!("ui.wait {} into ${into}", query.name));
                    let element =
                        if dry_run {
                            dry_element(&query.name)
                        } else {
                            let deadline = std::time::Instant::now()
                                + Duration::from_millis(timeout.as_millis());
                            loop {
                                if let Some(found) = a11y.find(&query).await.map_err(|err| {
                                    RuntimeError::new(op.span.clone(), err.message)
                                })? {
                                    break found;
                                }
                                if std::time::Instant::now() >= deadline {
                                    return Err(RuntimeError::new(
                                        op.span.clone(),
                                        format!("timed out waiting for {}", query.name),
                                    ));
                                }
                                tokio::time::sleep(Duration::from_millis(100)).await;
                            }
                        };
                    vars.assign(into, element_value(&element), in_fn);
                }
                OpKind::UiClick {
                    target,
                    role,
                    app,
                    index,
                    exact,
                    via,
                } => {
                    let value = eval(target, vars, env, &op.span, source)?;
                    trace.push("ui.click".to_owned());
                    if !dry_run {
                        let element = resolve_ui_element(
                            &value, role, app, index, *exact, a11y, vars, env, &op.span, source,
                        )
                        .await?;
                        ui_click_element(
                            &element,
                            click_via(*via),
                            a11y,
                            desktop,
                            windows,
                            guard,
                            vars,
                            env,
                            source,
                            &op.span,
                            pointer,
                        )
                        .await?;
                    }
                }
                OpKind::UiType {
                    name,
                    text,
                    role,
                    app,
                    index,
                    exact,
                } => {
                    let query =
                        ui_query(name, role, app, index, *exact, vars, env, &op.span, source)?;
                    let text = eval(text, vars, env, &op.span, source)?.as_text();
                    trace.push(format!("ui.type {} {text}", query.name));
                    if !dry_run {
                        let element = a11y
                            .find(&query)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                            .ok_or_else(|| {
                                RuntimeError::new(
                                    op.span.clone(),
                                    format!("no element matching {}", query.name),
                                )
                            })?;
                        let set = a11y
                            .set_text(&element, &text)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        if !set {
                            ui_click_element(
                                &element,
                                ClickVia::Auto,
                                a11y,
                                desktop,
                                windows,
                                guard,
                                vars,
                                env,
                                source,
                                &op.span,
                                pointer,
                            )
                            .await?;
                            check_guard(guard, windows, vars, env, source, &op.span).await?;
                            let keys = parse_chord("ctrl+a")
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                            desktop
                                .hotkey(&keys)
                                .await
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                            desktop
                                .type_text(&text, Duration::from_millis(0))
                                .await
                                .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?;
                        }
                    }
                }
                OpKind::UiRead {
                    name,
                    role,
                    app,
                    index,
                    exact,
                    into,
                } => {
                    let query =
                        ui_query(name, role, app, index, *exact, vars, env, &op.span, source)?;
                    trace.push(format!("ui.read {} into ${into}", query.name));
                    let text = if dry_run {
                        query.name.clone()
                    } else {
                        let element = a11y
                            .find(&query)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                            .ok_or_else(|| {
                                RuntimeError::new(
                                    op.span.clone(),
                                    format!("no element matching {}", query.name),
                                )
                            })?;
                        a11y.read(&element)
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    vars.assign(into, Value::Str(text), in_fn);
                }
                OpKind::UiList { app, into } => {
                    let app = optional_text(app, vars, env, &op.span, source)?;
                    trace.push(format!("ui.list into ${into}"));
                    let items = if dry_run {
                        Vec::new()
                    } else {
                        a11y.list(app.as_deref())
                            .await
                            .map_err(|err| RuntimeError::new(op.span.clone(), err.message))?
                    };
                    vars.assign(
                        into,
                        Value::List(items.iter().map(element_value).collect()),
                        in_fn,
                    );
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
    screen: &'a mut impl ScreenCapture,
    a11y: &'a mut impl A11yControl,
    vars: &'a mut Slots,
    logs: &'a mut Vec<String>,
    trace: &'a mut Vec<String>,
    guard: &'a mut Option<ActiveGuard>,
    pointer: &'a mut (i32, i32),
    held: &'a mut Held,
    functions: &'a HashMap<String, &'a Function>,
    depth: usize,
    input: &'a mut dyn BufRead,
    file: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<CallEnd, RuntimeError>> + 'a>> {
    Box::pin(async move {
        match expr {
            Expr::Call { name, args } => {
                invoke(
                    name, args, op, source, env, dry_run, desktop, browser, windows, screen, a11y,
                    vars, logs, trace, guard, pointer, held, functions, depth, input, file,
                )
                .await
            }
            Expr::String(parts) => {
                let mut text = String::new();
                for part in parts {
                    let value = match part {
                        wand_ir::Part::Group(inner) => {
                            match eval_call(
                                inner, op, source, env, dry_run, desktop, browser, windows, screen,
                                a11y, vars, logs, trace, guard, pointer, held, functions, depth,
                                input, file,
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
                        item, op, source, env, dry_run, desktop, browser, windows, screen, a11y,
                        vars, logs, trace, guard, pointer, held, functions, depth, input, file,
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
                        expr, op, source, env, dry_run, desktop, browser, windows, screen, a11y,
                        vars, logs, trace, guard, pointer, held, functions, depth, input, file,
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
                    base, op, source, env, dry_run, desktop, browser, windows, screen, a11y, vars,
                    logs, trace, guard, pointer, held, functions, depth, input, file,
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
                    base, op, source, env, dry_run, desktop, browser, windows, screen, a11y, vars,
                    logs, trace, guard, pointer, held, functions, depth, input, file,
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
                    index, op, source, env, dry_run, desktop, browser, windows, screen, a11y, vars,
                    logs, trace, guard, pointer, held, functions, depth, input, file,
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
                    expr, op, source, env, dry_run, desktop, browser, windows, screen, a11y, vars,
                    logs, trace, guard, pointer, held, functions, depth, input, file,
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
                    left, op, source, env, dry_run, desktop, browser, windows, screen, a11y, vars,
                    logs, trace, guard, pointer, held, functions, depth, input, file,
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
                        right, op, source, env, dry_run, desktop, browser, windows, screen, a11y,
                        vars, logs, trace, guard, pointer, held, functions, depth, input, file,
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
                    right, op, source, env, dry_run, desktop, browser, windows, screen, a11y, vars,
                    logs, trace, guard, pointer, held, functions, depth, input, file,
                )
                .await?
                {
                    CallEnd::Value(value) => value,
                    CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                };
                crate::value::combine(*binary, left, right, &op.span).map(CallEnd::Value)
            }
            Expr::Builtin { name, args } => {
                let mut values = Vec::with_capacity(args.len());
                for arg in args {
                    match eval_call(
                        arg, op, source, env, dry_run, desktop, browser, windows, screen, a11y,
                        vars, logs, trace, guard, pointer, held, functions, depth, input, file,
                    )
                    .await?
                    {
                        CallEnd::Value(value) => values.push(value),
                        CallEnd::Exit(code) => return Ok(CallEnd::Exit(code)),
                    }
                }
                apply_builtin(name, &values, &op.span).map(CallEnd::Value)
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
    screen: &'a mut impl ScreenCapture,
    a11y: &'a mut impl A11yControl,
    vars: &'a mut Slots,
    logs: &'a mut Vec<String>,
    trace: &'a mut Vec<String>,
    guard: &'a mut Option<ActiveGuard>,
    pointer: &'a mut (i32, i32),
    held: &'a mut Held,
    functions: &'a HashMap<String, &'a Function>,
    depth: usize,
    input: &'a mut dyn BufRead,
    file: &'a str,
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
                arg, op, source, env, dry_run, desktop, browser, windows, screen, a11y, vars, logs,
                trace, guard, pointer, held, functions, depth, input, file,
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
            screen,
            a11y,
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
            file,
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

fn tab_value(tab: TabInfo) -> Value {
    let mut map = std::collections::BTreeMap::new();
    map.insert("index".to_owned(), Value::Int(tab.index));
    map.insert("title".to_owned(), Value::Str(tab.title));
    map.insert("url".to_owned(), Value::Str(tab.url));
    map.insert("active".to_owned(), Value::Bool(tab.active));
    Value::Map(map)
}

fn absolute_path(path: &str) -> Result<std::path::PathBuf, String> {
    let path = std::path::Path::new(path);
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|dir| dir.join(path))
            .map_err(|err| format!("cannot resolve {}: {err}", path.display()))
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
        geometry: Some(wand_window::Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        }),
        focused: None,
        minimized: None,
        maximized: None,
        workspace: None,
        tiled: None,
    }
}

fn window_value(info: &WindowInfo) -> Value {
    let mut map = std::collections::BTreeMap::new();
    map.insert("title".to_owned(), Value::Str(info.title.clone()));
    map.insert("class".to_owned(), Value::Str(info.class.clone()));
    map.insert("pid".to_owned(), Value::Int(i64::from(info.pid)));
    map.insert("handle".to_owned(), Value::Str(info.handle.clone()));
    match info.geometry {
        Some(rect) => {
            map.insert("x".to_owned(), Value::Int(i64::from(rect.x)));
            map.insert("y".to_owned(), Value::Int(i64::from(rect.y)));
            map.insert("w".to_owned(), Value::Int(i64::from(rect.w)));
            map.insert("h".to_owned(), Value::Int(i64::from(rect.h)));
        }
        None => {
            map.insert("x".to_owned(), Value::Null);
            map.insert("y".to_owned(), Value::Null);
            map.insert("w".to_owned(), Value::Null);
            map.insert("h".to_owned(), Value::Null);
        }
    }
    map.insert(
        "focused".to_owned(),
        info.focused.map(Value::Bool).unwrap_or(Value::Null),
    );
    map.insert(
        "minimized".to_owned(),
        info.minimized.map(Value::Bool).unwrap_or(Value::Null),
    );
    map.insert(
        "maximized".to_owned(),
        info.maximized.map(Value::Bool).unwrap_or(Value::Null),
    );
    map.insert(
        "workspace".to_owned(),
        info.workspace
            .clone()
            .map(Value::Str)
            .unwrap_or(Value::Null),
    );
    Value::Map(map)
}

#[allow(clippy::too_many_arguments)]
fn ui_query(
    name: &Expr,
    role: &Option<Expr>,
    app: &Option<Expr>,
    index: &Option<Expr>,
    exact: bool,
    vars: &Slots,
    env: &Env,
    span: &wand_syntax::Span,
    source: &str,
) -> Result<A11yQuery, RuntimeError> {
    Ok(A11yQuery {
        name: eval(name, vars, env, span, source)?.as_text(),
        role: optional_text(role, vars, env, span, source)?,
        app: optional_text(app, vars, env, span, source)?,
        index: ui_index(index, vars, env, span, source)?,
        exact,
    })
}

fn ui_index(
    index: &Option<Expr>,
    vars: &Slots,
    env: &Env,
    span: &wand_syntax::Span,
    source: &str,
) -> Result<usize, RuntimeError> {
    let Some(index) = index else {
        return Ok(0);
    };
    let value = eval_int(index, vars, env, span, source)?;
    usize::try_from(value)
        .map_err(|_| RuntimeError::new(span.clone(), "index must not be negative"))
}

fn click_via(via: wand_syntax::UiVia) -> ClickVia {
    match via {
        wand_syntax::UiVia::Auto => ClickVia::Auto,
        wand_syntax::UiVia::Action => ClickVia::Action,
        wand_syntax::UiVia::Mouse => ClickVia::Mouse,
    }
}

fn dry_element(name: &str) -> A11yElement {
    A11yElement {
        name: name.to_owned(),
        role: String::new(),
        app: String::new(),
        x: 0,
        y: 0,
        w: 0,
        h: 0,
        enabled: true,
        focused: false,
        actions: Vec::new(),
        text: name.to_owned(),
        bus_name: String::new(),
        path: String::new(),
    }
}

fn element_value(element: &A11yElement) -> Value {
    let mut map = std::collections::BTreeMap::new();
    map.insert("name".to_owned(), Value::Str(element.name.clone()));
    map.insert("role".to_owned(), Value::Str(element.role.clone()));
    map.insert("app".to_owned(), Value::Str(element.app.clone()));
    map.insert("x".to_owned(), Value::Int(i64::from(element.x)));
    map.insert("y".to_owned(), Value::Int(i64::from(element.y)));
    map.insert("w".to_owned(), Value::Int(i64::from(element.w)));
    map.insert("h".to_owned(), Value::Int(i64::from(element.h)));
    map.insert("cx".to_owned(), Value::Int(i64::from(element.cx())));
    map.insert("cy".to_owned(), Value::Int(i64::from(element.cy())));
    map.insert("enabled".to_owned(), Value::Bool(element.enabled));
    map.insert("focused".to_owned(), Value::Bool(element.focused));
    map.insert(
        "actions".to_owned(),
        Value::List(
            element
                .actions
                .iter()
                .map(|name| Value::Str(name.clone()))
                .collect(),
        ),
    );
    map.insert("bus_name".to_owned(), Value::Str(element.bus_name.clone()));
    map.insert("path".to_owned(), Value::Str(element.path.clone()));
    Value::Map(map)
}

fn element_from_value(
    value: &Value,
    span: &wand_syntax::Span,
) -> Result<A11yElement, RuntimeError> {
    let Value::Map(map) = value else {
        return Err(RuntimeError::new(
            span.clone(),
            "ui.click expects a name or an element map",
        ));
    };
    let text = |key: &str| map.get(key).map(Value::as_text).unwrap_or_default();
    let number = |key: &str| match map.get(key) {
        Some(Value::Int(value)) => i32::try_from(*value).unwrap_or(0),
        Some(other) => other.as_text().parse().unwrap_or(0),
        None => 0,
    };
    let flag = |key: &str| matches!(map.get(key), Some(Value::Bool(true)));
    let actions = match map.get("actions") {
        Some(Value::List(items)) => items.iter().map(Value::as_text).collect(),
        _ => Vec::new(),
    };
    Ok(A11yElement {
        name: text("name"),
        role: text("role"),
        app: text("app"),
        x: number("x"),
        y: number("y"),
        w: number("w"),
        h: number("h"),
        enabled: flag("enabled"),
        focused: flag("focused"),
        actions,
        text: text("name"),
        bus_name: text("bus_name"),
        path: text("path"),
    })
}

#[allow(clippy::too_many_arguments)]
async fn resolve_ui_element(
    value: &Value,
    role: &Option<Expr>,
    app: &Option<Expr>,
    index: &Option<Expr>,
    exact: bool,
    a11y: &mut impl A11yControl,
    vars: &Slots,
    env: &Env,
    span: &wand_syntax::Span,
    source: &str,
) -> Result<A11yElement, RuntimeError> {
    if matches!(value, Value::Map(_)) {
        return element_from_value(value, span);
    }
    let query = A11yQuery {
        name: value.as_text(),
        role: optional_text(role, vars, env, span, source)?,
        app: optional_text(app, vars, env, span, source)?,
        index: ui_index(index, vars, env, span, source)?,
        exact,
    };
    a11y.find(&query)
        .await
        .map_err(|err| RuntimeError::new(span.clone(), err.message))?
        .ok_or_else(|| {
            RuntimeError::new(span.clone(), format!("no element matching {}", query.name))
        })
}

#[allow(clippy::too_many_arguments)]
async fn ui_click_element(
    element: &A11yElement,
    via: ClickVia,
    a11y: &mut impl A11yControl,
    desktop: &mut impl DesktopInput,
    windows: &mut impl WindowControl,
    guard: &Option<ActiveGuard>,
    vars: &Slots,
    env: &Env,
    source: &str,
    span: &wand_syntax::Span,
    pointer: &mut (i32, i32),
) -> Result<(), RuntimeError> {
    match a11y
        .click(element, via)
        .await
        .map_err(|err| RuntimeError::new(span.clone(), err.message))?
    {
        ClickResult::Action => Ok(()),
        ClickResult::NeedMouse { x, y } => {
            check_guard(guard, windows, vars, env, source, span).await?;
            desktop
                .move_pointer(x, y, false, Duration::from_millis(0))
                .await
                .map_err(|err| RuntimeError::new(span.clone(), err.message))?;
            desktop
                .click(DeskButton::Left, 1)
                .await
                .map_err(|err| RuntimeError::new(span.clone(), err.message))?;
            *pointer = (x, y);
            Ok(())
        }
    }
}

fn hit_value(hit: wand_screen::MatchHit) -> Value {
    let mut map = std::collections::BTreeMap::new();
    let x = hit.x;
    let y = hit.y;
    map.insert("x".to_owned(), Value::Int(i64::from(x)));
    map.insert("y".to_owned(), Value::Int(i64::from(y)));
    map.insert("w".to_owned(), Value::Int(i64::from(hit.w)));
    map.insert("h".to_owned(), Value::Int(i64::from(hit.h)));
    map.insert("cx".to_owned(), Value::Int(i64::from(x + hit.w / 2)));
    map.insert("cy".to_owned(), Value::Int(i64::from(y + hit.h / 2)));
    map.insert("score".to_owned(), Value::Int(i64::from(hit.score)));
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
    screen: &mut impl ScreenCapture,
    a11y: &mut impl A11yControl,
    vars: &mut Slots,
    logs: &mut Vec<String>,
    trace: &mut Vec<String>,
    guard: &mut Option<ActiveGuard>,
    pointer: &mut (i32, i32),
    held: &mut Held,
    functions: &HashMap<String, &Function>,
    depth: usize,
    input: &mut dyn BufRead,
    file: &str,
    fish: bool,
) -> Result<CallEnd, RuntimeError> {
    let mut text = String::new();
    for part in parts {
        match part {
            wand_ir::Part::Lit(lit) => text.push_str(lit),
            wand_ir::Part::Group(inner) => {
                match eval_call(
                    inner, op, source, env, dry_run, desktop, browser, windows, screen, a11y, vars,
                    logs, trace, guard, pointer, held, functions, depth, input, file,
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

fn run_shell(
    lines: &[String],
    env: &Env,
    span: &wand_syntax::Span,
    capture: bool,
) -> Result<(Option<String>, i32), RuntimeError> {
    let Some(shell) = env.get("SHELL").filter(|shell| !shell.is_empty()) else {
        return Err(RuntimeError::new(span.clone(), "cannot run shell"));
    };
    let mut script = lines.join("\n");
    script.push('\n');
    let mut command = std::process::Command::new(shell);
    command.stdin(std::process::Stdio::piped());
    if capture {
        command.stdout(std::process::Stdio::piped());
    }
    let mut child = command
        .spawn()
        .map_err(|_| RuntimeError::new(span.clone(), "cannot run shell"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| RuntimeError::new(span.clone(), "cannot run shell"))?;
    use std::io::{Read, Write};
    stdin
        .write_all(script.as_bytes())
        .map_err(|_| RuntimeError::new(span.clone(), "cannot run shell"))?;
    drop(stdin);
    let captured = if capture {
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| RuntimeError::new(span.clone(), "cannot run shell"))?;
        let mut bytes = Vec::new();
        stdout
            .read_to_end(&mut bytes)
            .map_err(|_| RuntimeError::new(span.clone(), "cannot run shell"))?;
        let mut text = String::from_utf8_lossy(&bytes).into_owned();
        if text.ends_with('\n') {
            text.pop();
        }
        Some(text)
    } else {
        None
    };
    let status = child
        .wait()
        .map_err(|_| RuntimeError::new(span.clone(), "cannot run shell"))?;
    Ok((captured, exit_status_code(status)))
}

#[allow(clippy::too_many_arguments)]
fn run_http(
    req: &HttpReq,
    vars: &mut Slots,
    env: &Env,
    source: &str,
    span: &wand_syntax::Span,
    dry_run: bool,
    trace: &mut Vec<String>,
    in_fn: bool,
) -> Result<(), RuntimeError> {
    let url = eval(&req.url, vars, env, span, source)?.as_text();
    let mut headers = Vec::new();
    for header in &req.headers {
        let line = eval(header, vars, env, span, source)?.as_text();
        headers.push(
            crate::http::parse_header_line(&line)
                .map_err(|err| RuntimeError::new(span.clone(), err))?,
        );
    }
    if let Some(map_expr) = &req.headers_map {
        match eval(map_expr, vars, env, span, source)? {
            Value::Map(map) => {
                for (key, value) in map {
                    headers.push((key, value.as_text()));
                }
            }
            _ => {
                return Err(RuntimeError::new(span.clone(), "headers expects a map"));
            }
        }
    }
    let mut query = Vec::new();
    if let Some(query_expr) = &req.query {
        match eval(query_expr, vars, env, span, source)? {
            Value::Map(map) => {
                for (key, value) in map {
                    query.push((key, value.as_text()));
                }
            }
            _ => {
                return Err(RuntimeError::new(span.clone(), "query expects a map"));
            }
        }
    }
    let body = match &req.body {
        Some(expr) => Some(eval(expr, vars, env, span, source)?.as_text()),
        None => None,
    };
    let json_body = match &req.json_body {
        Some(expr) => Some(eval(expr, vars, env, span, source)?),
        None => None,
    };
    if dry_run {
        let mut shown = format!("http.{} {url}", req.method.as_str());
        for (name, value) in &headers {
            shown.push_str(&format!(" {name}: {value}"));
        }
        shown.push_str(&format!(" into ${}", req.into));
        trace.push(crate::http::mask_text(&shown, env, &headers));
        vars.assign(&req.into, crate::http::dry_response(&url, req.json), in_fn);
        return Ok(());
    }
    let outcome = crate::http::request(
        req,
        &url,
        &headers,
        &query,
        body.as_deref(),
        json_body.as_ref(),
        env,
    )
    .map_err(|err| RuntimeError::new(span.clone(), err))?;
    trace.push(outcome.trace);
    vars.assign(&req.into, outcome.value, in_fn);
    Ok(())
}

fn exit_status_code(status: std::process::ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    1
}

fn for_steps(
    value: Value,
    paired: bool,
    span: &wand_syntax::Span,
) -> Result<Vec<(Value, Option<Value>)>, RuntimeError> {
    match value {
        Value::List(items) => {
            if paired {
                Ok(items
                    .into_iter()
                    .enumerate()
                    .map(|(index, item)| (Value::Int(index as i64), Some(item)))
                    .collect())
            } else {
                Ok(items.into_iter().map(|item| (item, None)).collect())
            }
        }
        Value::Map(map) if paired => Ok(map
            .into_iter()
            .map(|(key, value)| (Value::Str(key), Some(value)))
            .collect()),
        Value::Map(_) => Err(RuntimeError::new(span.clone(), "for needs a list")),
        _ if paired => Err(RuntimeError::new(span.clone(), "for needs a list or a map")),
        _ => Err(RuntimeError::new(span.clone(), "for needs a list")),
    }
}

fn error_value(err: &RuntimeError, source: &str, file: &str) -> Value {
    let mut map = std::collections::BTreeMap::new();
    map.insert("message".to_owned(), Value::Str(err.message.clone()));
    map.insert("line".to_owned(), Value::Int(line_of(source, &err.span)));
    map.insert("file".to_owned(), Value::Str(file.to_owned()));
    Value::Map(map)
}

fn line_of(source: &str, span: &wand_syntax::Span) -> i64 {
    let end = span.start.min(source.len());
    source[..end].bytes().filter(|byte| *byte == b'\n').count() as i64 + 1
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
                &mut wand_screen::MockScreen::default(),
                &mut wand_a11y::MockA11y::default(),
                &[],
                &mut std::io::empty(),
                "script.wand",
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
                ..wand_window::WindowInfo::default()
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
                &mut wand_screen::MockScreen::default(),
                &mut wand_a11y::MockA11y::default(),
                &[],
                &mut std::io::empty(),
                "script.wand",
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
                ..wand_window::WindowInfo::default()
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
                    ..wand_window::WindowInfo::default()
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
                    ..wand_window::WindowInfo::default()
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
                    ..wand_window::WindowInfo::default()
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
                    ..wand_window::WindowInfo::default()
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
                    ..wand_window::WindowInfo::default()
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
                &mut wand_screen::MockScreen::default(),
                &mut wand_a11y::MockA11y::default(),
                &args,
                &mut input,
                "script.wand",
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

    #[test]
    fn v11_reads_lists_try_and_shell_capture() {
        let dir = std::env::temp_dir().join(format!("wand-v11-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let text = dir.join("note.txt");
        std::fs::write(&text, "one\ntwo\n").unwrap();
        let json = dir.join("data.json");
        std::fs::write(&json, "{\"n\":1,\"f\":1.5}").unwrap();
        let csv = dir.join("rows.csv");
        std::fs::write(&csv, "name,qty\nAda,2\n").unwrap();
        let source = format!(
            "read.text \"{}\" into $text\nread.lines \"{}\" into $lines\nread.json \"{}\" into $data\nread.csv \"{}\" into $rows\nprint $text\nprint len($lines)\nprint $data.f\nprint $rows[0].name\n$items = [\"a\"]\nappend &$items \"b\"\n$seen = \"\"\nfor $item in $items\n  $seen = $seen + $item\n  append &$items \"c\"\nend\nprint $seen\nprint len($items)\ntry\n  assert false \"nope\"\nelse\n  print $error.message\n  print $error.file\nend\n",
            text.display(),
            text.display(),
            json.display(),
            csv.display()
        );
        let (outcome, _, _) = run(&source, Env::new(), false).unwrap();
        assert_eq!(
            outcome.logs,
            vec![
                "one\ntwo\n".to_owned(),
                "2".to_owned(),
                "1.5".to_owned(),
                "Ada".to_owned(),
                "ab".to_owned(),
                "4".to_owned(),
                "nope".to_owned(),
                "script.wand".to_owned(),
            ]
        );
        let err = run(
            "read.text \"/no/such/wand-file\" into $text\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("cannot read"));
        let err = run("parse.json \"{\" into $data\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("invalid JSON"));
        let mut env = Env::new();
        env.insert("SHELL".to_owned(), "/bin/sh".to_owned());
        let (outcome, _, _) = run(
            "@shell\nprintf 'hi\\n'\n@endshell into $out\nprint $out\n@shell\nexit 7\n@endshell status=$code\nprint $code\n",
            env.clone(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["hi".to_owned(), "7".to_owned()]);
        let err = run("@shell\nexit 7\n@endshell\n", env.clone(), false).unwrap_err();
        assert!(err.message.contains("shell exited with status 7"));
        let (outcome, _, _) = run(
            "try\n  @shell\n  exit 3\n  @endshell\nelse\n  print $error.message\nend\n",
            env,
            false,
        )
        .unwrap();
        assert!(outcome.logs[0].contains("shell exited"));
        let err = run(
            "repeat 1\n  try\n    break\n  else\n    print \"caught\"\n  end\nend\nprint \"after\"\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(err.0.logs, vec!["after".to_owned()]);
        let (outcome, _, _) = run(
            "fn stop()\n  try\n    return 4\n  else\n    return 0\n  end\nend\nprint stop()\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["4".to_owned()]);
        let (outcome, _, _) = run(
            "try\n  exit 9\nelse\n  print \"caught\"\nend\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.code, 9);
        assert!(outcome.logs.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v11_browser_session_commands_record_mock_calls() {
        let dir = std::env::temp_dir().join(format!("wand-upload-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("doc.txt");
        std::fs::write(&file, "hi").unwrap();
        let source = format!(
            "web.open\nweb.goto \"https://example.test\"\nweb.tabs into $tabs\nprint $tabs[0].title\nweb.tab 0\nweb.tab title=\"Mock\"\nweb.tab url=\"about\"\nweb.tab new \"https://example.test/2\"\nweb.tab close\nweb.frame \"#pay\"\nweb.frame main\nweb.dialog accept prompt=\"hi\"\nweb.upload \"#file\" \"{}\"\nweb.download into $path\nprint $path\n",
            file.display()
        );
        let (outcome, _, browser) = run(&source, Env::new(), false).unwrap();
        assert_eq!(
            outcome.logs,
            vec!["Mock".to_owned(), "/tmp/wand-download".to_owned()]
        );
        assert!(
            browser
                .calls
                .iter()
                .any(|call| matches!(call, wand_browser::BrowserCall::Tabs))
        );
        assert!(browser.calls.iter().any(|call| matches!(call, wand_browser::BrowserCall::Frame { selector: Some(sel) } if sel == "#pay")));
        assert!(browser.calls.iter().any(|call| matches!(call, wand_browser::BrowserCall::Dialog { accept: true, prompt: Some(text) } if text == "hi")));
        assert!(browser.calls.iter().any(|call| matches!(call, wand_browser::BrowserCall::Upload { selector, .. } if selector == "#file")));
        assert!(
            browser
                .calls
                .iter()
                .any(|call| matches!(call, wand_browser::BrowserCall::Download { .. }))
        );
        let err = run(
            "web.open\nweb.upload \"#file\" \"/no/such/wand-upload\"\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("cannot read"));
        let (outcome, _, _) = run(
            "web.open\nweb.tabs into $tabs\nprint $tabs[0].title\nweb.download into $path\nprint $path\n",
            Env::new(),
            true,
        )
        .unwrap();
        assert_eq!(
            outcome.logs,
            vec!["<dry-run>".to_owned(), "<dry-run>".to_owned()]
        );
        let err = run(
            "web.open\nweb.goto \"https://example.test\"\nweb.tab 9\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("no tab matching"), "{}", err.message);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dry_run_window_maps_include_geometry_and_screen_placeholders() {
        let (outcome, _, _) = run(
            "win.find \"Editor\" into $w\nprint $w.x\nprint $w.focused\nscreen.shot \"shot.png\"\nscreen.pixel 1 2 into $color\nprint $color\nscreen.find \"btn.png\" into $hit\nprint $hit\n",
            Env::new(),
            true,
        )
        .unwrap();
        assert_eq!(
            outcome.logs,
            vec![
                "0".to_owned(),
                "null".to_owned(),
                "#000000".to_owned(),
                "null".to_owned()
            ]
        );
        assert!(
            outcome
                .trace
                .iter()
                .any(|line| line.contains("screen.shot"))
        );
    }

    #[test]
    fn mock_screen_finds_a_template_and_reports_a_miss() {
        let dir = std::env::temp_dir().join(format!("wand-screen-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut hay = wand_screen::Frame {
            width: 12,
            height: 10,
            rgb: vec![8; 12 * 10 * 3],
            outputs: vec![wand_screen::OutputMap {
                logical_x: 0,
                logical_y: 0,
                logical_w: 12,
                logical_h: 10,
                physical_x: 0,
                physical_y: 0,
                scale: 1.0,
            }],
        };
        let needle = wand_screen::Frame {
            width: 3,
            height: 2,
            rgb: [200, 10, 10].repeat(6),
            outputs: vec![wand_screen::image_output()],
        };
        for y in 0..2 {
            for x in 0..3 {
                let dst = (((4 + y) * 12 + (5 + x)) * 3) as usize;
                hay.rgb[dst..dst + 3].copy_from_slice(&[200, 10, 10]);
            }
        }
        let template = dir.join("btn.png");
        std::fs::write(&template, wand_screen::encode_png(&needle).unwrap()).unwrap();
        let program = lower(
            &parse(&format!(
                "screen.find \"{}\" into $hit\nprint $hit.x\nprint $hit.y\nprint $hit.score\nscreen.pixel 0 0 into $color\nprint $color\n",
                template.display()
            ))
            .expect("syntax"),
        )
        .expect("check");
        let mut desktop = MockDesktop::default();
        let mut browser = MockBrowser::default();
        let mut windows = wand_window::MockWindow::default();
        let mut screen = wand_screen::MockScreen::with_frame(hay);
        let outcome = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime")
            .block_on(execute(
                "script",
                &program,
                &Env::new(),
                false,
                &mut desktop,
                &mut browser,
                &mut windows,
                &mut screen,
                &mut wand_a11y::MockA11y::default(),
                &[],
                &mut std::io::empty(),
                "script.wand",
            ))
            .unwrap();
        assert_eq!(outcome.logs[0], "5");
        assert_eq!(outcome.logs[1], "4");
        assert!(outcome.logs[2].parse::<i32>().unwrap() >= 900);
        assert_eq!(outcome.logs[3], "#080808");
        let miss = dir.join("miss.png");
        let other = wand_screen::Frame {
            width: 3,
            height: 2,
            rgb: [0, 255, 0].repeat(6),
            outputs: vec![wand_screen::image_output()],
        };
        std::fs::write(&miss, wand_screen::encode_png(&other).unwrap()).unwrap();
        let program = lower(
            &parse(&format!(
                "screen.find \"{}\" threshold=990 into $hit\nprint $hit\n",
                miss.display()
            ))
            .expect("syntax"),
        )
        .expect("check");
        let mut screen = wand_screen::MockScreen::with_frame(wand_screen::Frame {
            width: 12,
            height: 10,
            rgb: vec![8; 12 * 10 * 3],
            outputs: vec![wand_screen::OutputMap {
                logical_x: 0,
                logical_y: 0,
                logical_w: 12,
                logical_h: 10,
                physical_x: 0,
                physical_y: 0,
                scale: 1.0,
            }],
        });
        let outcome = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime")
            .block_on(execute(
                "script",
                &program,
                &Env::new(),
                false,
                &mut desktop,
                &mut browser,
                &mut windows,
                &mut screen,
                &mut wand_a11y::MockA11y::default(),
                &[],
                &mut std::io::empty(),
                "script.wand",
            ))
            .unwrap();
        assert_eq!(outcome.logs, vec!["null".to_owned()]);
        let err = run(
            "screen.find \"/no/such/wand-template.png\" into $hit\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("cannot read"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn placement_commands_record_mock_window_calls() {
        let windows = wand_window::MockWindow {
            windows: vec![wand_window::WindowInfo {
                title: "Notes".to_owned(),
                class: "notes".to_owned(),
                pid: 3,
                handle: "n1".to_owned(),
                geometry: Some(wand_window::Rect {
                    x: 1,
                    y: 2,
                    w: 3,
                    h: 4,
                }),
                focused: Some(true),
                ..wand_window::WindowInfo::default()
            }],
            ..wand_window::MockWindow::default()
        };
        let ran = run_all(
            "win.find \"Notes\" into $w\nprint $w.x\nprint $w.w\nwin.move $w 10 20\nwin.resize $w 30 40\nwin.maximize $w\nwin.maximize $w off\nwin.workspace $w 2\n",
            Env::new(),
            false,
            "",
            windows,
        )
        .unwrap();
        assert_eq!(ran.outcome.logs, vec!["1".to_owned(), "3".to_owned()]);
        assert!(
            ran.windows
                .calls
                .iter()
                .any(|call| matches!(call, wand_window::WindowCall::Move { x: 10, y: 20 }))
        );
        assert!(
            ran.windows
                .calls
                .iter()
                .any(|call| matches!(call, wand_window::WindowCall::Resize { w: 30, h: 40 }))
        );
        assert!(
            ran.windows
                .calls
                .iter()
                .any(|call| matches!(call, wand_window::WindowCall::Maximize { on: true }))
        );
        assert!(
            ran.windows
                .calls
                .iter()
                .any(|call| matches!(call, wand_window::WindowCall::Maximize { on: false }))
        );
        assert!(ran.windows.calls.iter().any(|call| matches!(
            call,
            wand_window::WindowCall::Workspace { workspace } if workspace == "2"
        )));
    }

    fn kate_tree() -> Vec<wand_a11y::A11yNode> {
        let button = |name: &str, actions: Vec<String>| wand_a11y::A11yNode {
            element: wand_a11y::A11yElement {
                name: name.to_owned(),
                role: "button".to_owned(),
                app: "Kate".to_owned(),
                x: 10,
                y: 20,
                w: 40,
                h: 16,
                enabled: true,
                focused: false,
                actions,
                text: name.to_owned(),
                bus_name: String::new(),
                path: String::new(),
            },
            children: Vec::new(),
        };
        vec![wand_a11y::A11yNode {
            element: wand_a11y::A11yElement {
                name: "Kate".to_owned(),
                role: "application".to_owned(),
                app: "Kate".to_owned(),
                x: 0,
                y: 0,
                w: 100,
                h: 100,
                enabled: true,
                focused: true,
                actions: Vec::new(),
                text: "Kate".to_owned(),
                bus_name: String::new(),
                path: String::new(),
            },
            children: vec![
                button("Save", vec!["click".to_owned()]),
                button("Save As", vec!["click".to_owned()]),
                button("Canvas", Vec::new()),
            ],
        }]
    }

    fn run_ui(
        source: &str,
        dry_run: bool,
        mut a11y: wand_a11y::MockA11y,
    ) -> Result<(Outcome, MockDesktop, wand_a11y::MockA11y), RuntimeError> {
        let program = lower(&parse(source).expect("syntax")).expect("check");
        let mut desktop = MockDesktop::default();
        let mut browser = MockBrowser::default();
        let mut windows = wand_window::MockWindow::default();
        let outcome = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime")
            .block_on(execute(
                source,
                &program,
                &Env::new(),
                dry_run,
                &mut desktop,
                &mut browser,
                &mut windows,
                &mut wand_screen::MockScreen::default(),
                &mut a11y,
                &[],
                &mut std::io::empty(),
                "script.wand",
            ))?;
        Ok((outcome, desktop, a11y))
    }

    #[test]
    fn ui_commands_use_the_recorded_tree() {
        let (outcome, desktop, a11y) = run_ui(
            "ui.find \"Save\" role=button app=\"Kate\" exact into $el\nprint $el.name\nprint $el.cx\nui.exists \"Print\" into $ok\nprint $ok\nui.read \"Save\" exact into $text\nprint $text\nui.list app=\"Kate\" into $els\nprint len($els)\nui.click \"Save\" exact\nui.click \"Canvas\" exact\nui.type \"Save\" \"hello\" exact\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap();
        assert_eq!(outcome.logs[0], "Save");
        assert_eq!(outcome.logs[1], "30");
        assert_eq!(outcome.logs[2], "false");
        assert_eq!(outcome.logs[3], "Save");
        assert_eq!(outcome.logs[4], "4");
        assert_eq!(a11y.clicks, vec!["Save".to_owned(), "Canvas".to_owned()]);
        assert_eq!(a11y.typed, vec![("Save".to_owned(), "hello".to_owned())]);
        assert!(
            desktop
                .calls
                .iter()
                .any(|call| matches!(call, wand_desktop::DesktopCall::Move { x: 30, y: 28, .. }))
        );
        assert!(
            desktop
                .calls
                .iter()
                .any(|call| matches!(call, wand_desktop::DesktopCall::Click { .. }))
        );
    }

    #[test]
    fn ui_click_map_and_type_fallback_and_misses() {
        let (outcome, _, _) = run_ui(
            "ui.find \"Save\" exact into $el\nui.click $el\nprint $el.role\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["button".to_owned()]);

        let mut a11y = wand_a11y::MockA11y::with_tree(kate_tree());
        a11y.editable = false;
        let (_, desktop, typed) =
            run_ui("ui.type \"Save\" \"hello\" exact\n", false, a11y).unwrap();
        assert_eq!(typed.typed, vec![("Save".to_owned(), "hello".to_owned())]);
        assert!(
            desktop
                .calls
                .iter()
                .any(|call| matches!(call, wand_desktop::DesktopCall::Hotkey { .. }))
        );
        assert!(desktop.calls.iter().any(|call| matches!(
            call,
            wand_desktop::DesktopCall::Type { text, .. } if text == "hello"
        )));

        let err = run_ui(
            "ui.find \"Print\" into $el\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap_err();
        assert!(err.message.contains("no element matching Print"));

        let err = run_ui(
            "ui.wait \"Print\" timeout=0s into $el\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap_err();
        assert!(err.message.contains("timed out waiting for Print"));

        let err = run_ui(
            "ui.click \"Save\" exact via=action\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        );
        assert!(err.is_ok());
        let err = run_ui(
            "ui.click \"Canvas\" exact via=action\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap_err();
        assert!(err.message.contains("no click action"));

        let err = run_ui(
            "ui.find \"Save\" index=-1 into $el\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap_err();
        assert!(err.message.contains("index must not be negative"));
    }

    #[test]
    fn ui_dry_run_stores_placeholders() {
        let (outcome, desktop, a11y) = run_ui(
            "ui.find \"Save\" into $el\nprint $el.name\nui.exists \"Save\" into $ok\nprint $ok\nui.wait \"Save\" into $el\nui.read \"Save\" into $text\nprint $text\nui.list into $els\nprint len($els)\nui.click \"Save\"\nui.type \"Save\" \"hello\"\n",
            true,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap();
        assert_eq!(
            outcome.logs,
            vec![
                "Save".to_owned(),
                "true".to_owned(),
                "Save".to_owned(),
                "0".to_owned()
            ]
        );
        assert!(desktop.calls.is_empty());
        assert!(a11y.clicks.is_empty());
        assert!(a11y.typed.is_empty());
    }

    fn run_browser(
        source: &str,
        mut browser: MockBrowser,
    ) -> Result<(Outcome, MockBrowser), RuntimeError> {
        let program = lower(&parse(source).expect("syntax")).expect("check");
        let mut desktop = MockDesktop::default();
        let mut windows = wand_window::MockWindow::default();
        let outcome = tokio::runtime::Builder::new_current_thread()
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
                &mut wand_screen::MockScreen::default(),
                &mut wand_a11y::MockA11y::default(),
                &[],
                &mut std::io::empty(),
                "script.wand",
            ))?;
        Ok((outcome, browser))
    }

    fn run_screen(
        source: &str,
        mut screen: wand_screen::MockScreen,
    ) -> Result<Outcome, RuntimeError> {
        let program = lower(&parse(source).expect("syntax")).expect("check");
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
                &mut screen,
                &mut wand_a11y::MockA11y::default(),
                &[],
                &mut std::io::empty(),
                "script.wand",
            ))
    }

    #[test]
    fn v11_sad_paths_fail_with_named_errors() {
        let dir = std::env::temp_dir().join(format!("wand-v11-sad-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);

        let bad = dir.join("bad.txt");
        std::fs::write(&bad, [0xff, 0xfe]).unwrap();
        let err = run(
            &format!("read.text \"{}\" into $text\n", bad.display()),
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("not valid UTF-8"), "{}", err.message);

        let err = run(
            "read.json \"/no/such/wand.json\" into $data\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("cannot read"));
        let err = run(
            "read.csv \"/no/such/wand.csv\" into $rows\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("cannot read"));
        let err = run(
            "read.lines \"/no/such/wand.txt\" into $lines\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("cannot read"));

        let json = dir.join("float.json");
        std::fs::write(&json, "1.5").unwrap();
        let err = run(
            &format!("read.json \"{}\" floats=error into $n\n", json.display()),
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("float"), "{}", err.message);
        let err = run(
            "parse.json \"1.5\" floats=error into $n\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("float"), "{}", err.message);

        let extra = dir.join("extra.csv");
        std::fs::write(&extra, "name,qty\nAda,2,extra\n").unwrap();
        let err = run(
            &format!("read.csv \"{}\" into $rows\n", extra.display()),
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("extra fields"), "{}", err.message);
        let quote = dir.join("quote.csv");
        std::fs::write(&quote, "name\n\"Ada\n").unwrap();
        let err = run(
            &format!("read.csv \"{}\" into $rows\n", quote.display()),
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("unclosed quote"), "{}", err.message);

        let err = run(
            "read.text \"/no/such/wand-file\" into $text\n",
            Env::new(),
            true,
        )
        .unwrap_err();
        assert!(err.message.contains("cannot read"));

        let err = run_io(" $x = $param[0]\nappend &$x 1\n", &["no"], "").unwrap_err();
        assert!(
            err.message.contains("append needs a list"),
            "{}",
            err.message
        );
        let err = run_io(" $x = $param[0]\nfor $item in $x\nend\n", &["no"], "").unwrap_err();
        assert!(err.message.contains("for needs a list"), "{}", err.message);
        let err = run_io(
            " $x = $param[0]\nfor $key, $value in $x\nend\n",
            &["no"],
            "",
        )
        .unwrap_err();
        assert!(
            err.message.contains("for needs a list or a map"),
            "{}",
            err.message
        );

        let (outcome, _, _) = run(
            "win.exists \"Missing\" into $ok\nprint $ok\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["false".to_owned()]);
        let (outcome, _, _) = run(
            "win.exists \"Notes\" into $ok\nprint $ok\n",
            Env::new(),
            true,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["true".to_owned()]);

        let mut browser = MockBrowser {
            exists_value: false,
            ..MockBrowser::default()
        };
        let (outcome, _) = run_browser(
            "web.open\nweb.goto \"https://example.test\"\nweb.exists \"#gone\" into $ok\nprint $ok\n",
            browser,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["false".to_owned()]);
        let err = run("web.exists \"#gone\" into $ok\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("no page is open"), "{}", err.message);
        let err = run("web.frame \"#pay\"\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("no page is open"), "{}", err.message);
        let err = run("web.download into $path\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("no page is open"), "{}", err.message);
        let err = run("web.dialog dismiss\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("no page is open"), "{}", err.message);
        let err = run("web.eval \"1\" json into $n\n", Env::new(), false).unwrap_err();
        assert!(err.message.contains("no page is open"), "{}", err.message);

        browser = MockBrowser {
            frame_error: Some("frame is cross-origin".to_owned()),
            ..MockBrowser::default()
        };
        let err = run_browser(
            "web.open\nweb.goto \"https://example.test\"\nweb.frame \"#pay\"\n",
            browser,
        )
        .unwrap_err();
        assert!(
            err.message.contains("frame is cross-origin"),
            "{}",
            err.message
        );
        browser = MockBrowser {
            download_error: Some("download timed out".to_owned()),
            ..MockBrowser::default()
        };
        let err = run_browser(
            "web.open\nweb.goto \"https://example.test\"\nweb.download into $path\n",
            browser,
        )
        .unwrap_err();
        assert!(
            err.message.contains("download timed out"),
            "{}",
            err.message
        );
        browser = MockBrowser {
            eval_json: serde_json::json!({"n": 1, "f": 1.5}),
            ..MockBrowser::default()
        };
        let (outcome, browser) = run_browser(
            "web.open\nweb.goto \"https://example.test\"\nweb.eval \"x\" json into $data\nprint $data.n\nprint $data.f\nweb.dialog dismiss\n",
            browser,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["1".to_owned(), "1.5".to_owned()]);
        assert!(browser.calls.iter().any(|call| matches!(
            call,
            wand_browser::BrowserCall::Dialog {
                accept: false,
                prompt: None
            }
        )));
        let err = run(
            "web.open\nweb.goto \"https://example.test\"\nweb.tab title=\"Nope\"\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("no tab matching"), "{}", err.message);

        let err = run("screen.pixel 99 99 into $color\n", Env::new(), false).unwrap_err();
        assert!(
            err.message.contains("outside the screen"),
            "{}",
            err.message
        );
        let blocked = dir.join("shot-dir");
        std::fs::create_dir_all(&blocked).unwrap();
        let err = run(
            &format!("screen.shot \"{}\"\n", blocked.display()),
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("cannot write"), "{}", err.message);
        let err = run(
            "screen.shot \"out.png\" region=\"99,99,1,1\"\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(
            err.message.contains("region is outside the screen"),
            "{}",
            err.message
        );
        let err = run(
            "screen.shot \"out.png\" region=\"0,0,0,1\"\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("region expects"), "{}", err.message);

        let needle = wand_screen::Frame {
            width: 1,
            height: 1,
            rgb: vec![1, 2, 3],
            outputs: vec![wand_screen::image_output()],
        };
        let template = dir.join("dot.png");
        std::fs::write(&template, wand_screen::encode_png(&needle).unwrap()).unwrap();
        let huge = wand_screen::Frame {
            width: 200_000,
            height: 200_000,
            rgb: Vec::new(),
            outputs: vec![wand_screen::OutputMap {
                logical_x: 0,
                logical_y: 0,
                logical_w: 200_000,
                logical_h: 200_000,
                physical_x: 0,
                physical_y: 0,
                scale: 1.0,
            }],
        };
        let err = run_screen(
            &format!("screen.find \"{}\" into $hit\n", template.display()),
            wand_screen::MockScreen::with_frame(huge),
        )
        .unwrap_err();
        assert!(
            err.message.contains("search area too large"),
            "{}",
            err.message
        );

        let err = run_all(
            "win.move \"Missing\" 1 2\n",
            Env::new(),
            false,
            "",
            wand_window::MockWindow::default(),
        )
        .unwrap_err();
        assert!(
            err.message.contains("no window to control"),
            "{}",
            err.message
        );
        let windows = wand_window::MockWindow {
            windows: vec![wand_window::WindowInfo {
                title: "Notes".to_owned(),
                class: "notes".to_owned(),
                pid: 3,
                handle: "n1".to_owned(),
                ..wand_window::WindowInfo::default()
            }],
            placement_error: Some("window is tiled; float it first".to_owned()),
            ..wand_window::MockWindow::default()
        };
        let err = run_all("win.move \"Notes\" 1 2\n", Env::new(), false, "", windows).unwrap_err();
        assert!(
            err.message.contains("window is tiled; float it first"),
            "{}",
            err.message
        );

        let (outcome, _, _) = run_ui(
            "ui.exists \"Save\" exact into $ok\nprint $ok\nui.exists \"Print\" into $gone\nprint $gone\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["true".to_owned(), "false".to_owned()]);
        let err = run_ui(
            "ui.read \"Print\" into $text\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap_err();
        assert!(err.message.contains("no element matching Print"));
        let err = run_ui(
            "ui.type \"Print\" \"hello\"\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap_err();
        assert!(err.message.contains("no element matching Print"));
        let err = run_ui(
            "ui.click \"Print\"\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap_err();
        assert!(err.message.contains("no element matching Print"));
        let err = run_ui(
            "ui.find \"Save\" index=9 into $el\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap_err();
        assert!(err.message.contains("no element matching Save"));
        let err = run_ui(
            "ui.find \"Save\" role=label into $el\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap_err();
        assert!(err.message.contains("no element matching Save"));
        let (_, desktop, a11y) = run_ui(
            "ui.click \"Save\" exact via=mouse\n",
            false,
            wand_a11y::MockA11y::with_tree(kate_tree()),
        )
        .unwrap();
        assert_eq!(a11y.clicks, vec!["Save".to_owned()]);
        assert!(
            desktop
                .calls
                .iter()
                .any(|call| matches!(call, wand_desktop::DesktopCall::Click { .. }))
        );

        let (outcome, _, _) = run(
            "try\n  parse.json \"{\" into $data\nelse\n  print $error.message\nend\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert!(
            outcome.logs[0].contains("invalid JSON"),
            "{:?}",
            outcome.logs
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn serve_http(body: &'static str, status: u16) -> (String, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                use std::io::{Read, Write};
                let mut buf = [0_u8; 2048];
                let _ = stream.read(&mut buf);
                let reason = if status == 200 { "OK" } else { "ERR" };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        (format!("http://{addr}/item"), handle)
    }

    #[test]
    fn regex_builtins_cover_match_groups_and_replace() {
        let (outcome, _, _) = run(
            "print regex_match(\"abc\", \"b.\")\nprint regex_find(\"abc\", \"b.\")\nprint regex_find(\"abc\", \"z\")\nprint regex_groups(\"ab\", \"(a)(b)\")\nprint regex_groups(\"a\", \"(a)(b)?\")\nprint regex_find_all(\"aba\", \"a\")\nprint regex_replace(\"a1b2\", \"[0-9]\", \"x\")\nprint regex_replace(\"ab\", \"(a)(b)\", \"$2$1\")\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(
            outcome.logs,
            vec![
                "true".to_owned(),
                "bc".to_owned(),
                "null".to_owned(),
                "[ab, a, b]".to_owned(),
                "[a, a, null]".to_owned(),
                "[a, a]".to_owned(),
                "axbx".to_owned(),
                "ba".to_owned(),
            ]
        );
        let err = run(
            "$pat = \"(\"\n$x = regex_match(\"a\", $pat)\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("invalid regex"), "{}", err.message);
        let (caught, _, _) = run(
            "$pat = \"(\"\ntry\n  print regex_find(\"a\", $pat)\nelse\n  print $error.line\nend\n",
            Env::new(),
            false,
        )
        .unwrap();
        assert_eq!(caught.logs, vec!["3".to_owned()]);
        let checked =
            wand_ir::lower(&wand_syntax::parse("$x = regex_match([1], \"a\")\n").unwrap());
        assert!(checked.unwrap_err().message.contains("needs a string"));
    }

    #[test]
    fn http_get_reads_a_local_server_and_masks_secrets() {
        let (url, handle) = serve_http("{\"n\":1,\"f\":1.5}", 200);
        let source = format!(
            "http.get \"{url}\" header=\"Authorization: Bearer tokensecret\" json into $resp\nprint $resp.status\nprint $resp.ok\nprint $resp.json.n\nprint $resp.json.f\n"
        );
        let (outcome, _, _) = run(&source, Env::new(), false).unwrap();
        handle.join().unwrap();
        assert_eq!(
            outcome.logs,
            vec![
                "200".to_owned(),
                "true".to_owned(),
                "1".to_owned(),
                "1.5".to_owned(),
            ]
        );

        let (url, handle) = serve_http("nope", 404);
        let source = format!("http.get \"{url}\" into $resp\nprint $resp.status\nprint $resp.ok\n");
        let (outcome, _, _) = run(&source, Env::new(), false).unwrap();
        handle.join().unwrap();
        assert_eq!(outcome.logs, vec!["404".to_owned(), "false".to_owned()]);

        let (url, handle) = serve_http("nope", 404);
        let source = format!(
            "try\n  http.get \"{url}\" fail=true into $resp\nelse\n  print $error.message\nend\n"
        );
        let (outcome, _, _) = run(&source, Env::new(), false).unwrap();
        handle.join().unwrap();
        assert!(
            outcome.logs[0].contains("http status 404"),
            "{:?}",
            outcome.logs
        );

        let mut env = Env::new();
        env.insert("TOKEN".to_owned(), "tokensecret".to_owned());
        let (dry, _, _) = run(
            "http.get \"http://127.0.0.1:9/\" header=\"Authorization: Bearer {{$env.TOKEN}}\" into $resp\n",
            env,
            true,
        )
        .unwrap();
        let trace = dry.trace.join("\n");
        assert!(trace.contains("***"), "{trace}");
        assert!(!trace.contains("tokensecret"), "{trace}");

        let err = run(
            "http.get \"http://127.0.0.1:1/\" timeout=1s into $resp\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(
            err.message.contains("http request failed"),
            "{}",
            err.message
        );
        let err = run(
            "http.get \"http://127.0.0.1:9/\" header=\"nocolon\" into $resp\n",
            Env::new(),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("header expects"), "{}", err.message);
        let checked = wand_ir::lower(
            &wand_syntax::parse(
                "$h = \"no\"\nhttp.get \"http://127.0.0.1:9/\" headers=$h into $resp\n",
            )
            .unwrap(),
        );
        assert!(
            checked
                .unwrap_err()
                .message
                .contains("headers expects a map")
        );
    }

    #[test]
    fn clip_dry_run_does_not_touch_the_clipboard() {
        let (outcome, _, _) = run(
            "clip.set \"secret-clip\"\nclip.get into $text\nprint $text\nclip.clear\n",
            Env::new(),
            true,
        )
        .unwrap();
        assert_eq!(outcome.logs, vec!["".to_owned()]);
        assert!(outcome.trace.iter().any(|line| line.contains("clip.set")));
        assert!(outcome.trace.iter().any(|line| line.contains("clip.get")));
        assert!(outcome.trace.iter().any(|line| line.contains("clip.clear")));
    }
}
