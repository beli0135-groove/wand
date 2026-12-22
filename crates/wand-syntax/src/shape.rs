use std::collections::BTreeMap;

use crate::Span;
use crate::ast::{
    Button, CodeExpr, DurationMs, ElementState, Expr, GuardMode, HttpMethod, HttpReq, KbType,
    LoadWait, MouseButton, MouseClick, MouseDrag, MouseMove, MouseScroll, Param, SelectBy,
    StmtKind, WebClick, WebEval, WebFill, WebGoto, WebMove, WebOpen, WebPress, WebRead,
    WebScreenshot, WebSelect, WebType, WebWait, WinGuard,
};
use crate::error::SyntaxError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptVal {
    Dur(DurationMs),
    Expr(Expr),
    Word(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemKind {
    Expr(Expr),
    Word(String),
    Dur(DurationMs),
    Opt { name: String, value: OptVal },
    Ref(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub span: Span,
    pub kind: ItemKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
pub enum LineKind {
    Stmt(StmtKind),
    If(Expr),
    Else,
    End,
    RepeatCount {
        count: Expr,
        index: Option<String>,
    },
    RepeatWhile(Expr),
    For {
        first: String,
        second: Option<String>,
        iterable: Expr,
    },
    Try,
    Fn {
        name: String,
        params: Vec<Param>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub span: Span,
    pub kind: LineKind,
}

pub enum RawLine {
    Assign {
        span: Span,
        name: String,
        expr: Expr,
    },
    Command {
        span: Span,
        path: String,
        items: Vec<Item>,
    },
    Fn {
        span: Span,
        name: String,
        params: Vec<Param>,
    },
    Local {
        span: Span,
        name: String,
        expr: Option<Expr>,
    },
    Call {
        span: Span,
        name: String,
        args: Vec<Expr>,
    },
}

pub fn shift_raw(line: RawLine, offset: usize) -> RawLine {
    match line {
        RawLine::Assign { span, name, expr } => RawLine::Assign {
            span: shift_span(span, offset),
            name,
            expr: shift_expr(expr, offset),
        },
        RawLine::Command { span, path, items } => RawLine::Command {
            span: shift_span(span, offset),
            path,
            items: items
                .into_iter()
                .map(|item| shift_item(item, offset))
                .collect(),
        },
        RawLine::Fn { span, name, params } => RawLine::Fn {
            span: shift_span(span, offset),
            name,
            params: params
                .into_iter()
                .map(|param| shift_param(param, offset))
                .collect(),
        },
        RawLine::Local { span, name, expr } => RawLine::Local {
            span: shift_span(span, offset),
            name,
            expr: expr.map(|expr| shift_expr(expr, offset)),
        },
        RawLine::Call { span, name, args } => RawLine::Call {
            span: shift_span(span, offset),
            name,
            args: args
                .into_iter()
                .map(|arg| shift_expr(arg, offset))
                .collect(),
        },
    }
}

fn shift_param(param: Param, offset: usize) -> Param {
    Param {
        name: param.name,
        by_ref: param.by_ref,
        optional: param.optional,
        default: param.default.map(|expr| shift_expr(expr, offset)),
    }
}

fn shift_span(span: Span, offset: usize) -> Span {
    span.start + offset..span.end + offset
}

pub(crate) fn shift_expr(expr: Expr, offset: usize) -> Expr {
    match expr {
        Expr::String { span, parts } => Expr::String {
            span: shift_span(span, offset),
            parts: parts
                .into_iter()
                .map(|part| match part {
                    crate::Part::Lit(text) => crate::Part::Lit(text),
                    crate::Part::Var { span, name } => crate::Part::Var {
                        span: shift_span(span, offset),
                        name,
                    },
                    crate::Part::Env { span, name } => crate::Part::Env {
                        span: shift_span(span, offset),
                        name,
                    },
                    crate::Part::Group(expr) => {
                        crate::Part::Group(Box::new(shift_expr(*expr, offset)))
                    }
                })
                .collect(),
        },
        Expr::Int { span, value } => Expr::Int {
            span: shift_span(span, offset),
            value,
        },
        Expr::Bool { span, value } => Expr::Bool {
            span: shift_span(span, offset),
            value,
        },
        Expr::Var { span, name } => Expr::Var {
            span: shift_span(span, offset),
            name,
        },
        Expr::Env { span, name } => Expr::Env {
            span: shift_span(span, offset),
            name,
        },
        Expr::List { span, items } => Expr::List {
            span: shift_span(span, offset),
            items: items
                .into_iter()
                .map(|item| shift_expr(item, offset))
                .collect(),
        },
        Expr::Map { span, entries } => Expr::Map {
            span: shift_span(span, offset),
            entries: entries
                .into_iter()
                .map(|(key, value)| (key, shift_expr(value, offset)))
                .collect(),
        },
        Expr::Now { span } => Expr::Now {
            span: shift_span(span, offset),
        },
        Expr::Field { span, base, field } => Expr::Field {
            span: shift_span(span, offset),
            base: Box::new(shift_expr(*base, offset)),
            field,
        },
        Expr::Index { span, base, index } => Expr::Index {
            span: shift_span(span, offset),
            base: Box::new(shift_expr(*base, offset)),
            index: Box::new(shift_expr(*index, offset)),
        },
        Expr::Unary { span, op, expr } => Expr::Unary {
            span: shift_span(span, offset),
            op,
            expr: Box::new(shift_expr(*expr, offset)),
        },
        Expr::Binary {
            span,
            op,
            left,
            right,
        } => Expr::Binary {
            span: shift_span(span, offset),
            op,
            left: Box::new(shift_expr(*left, offset)),
            right: Box::new(shift_expr(*right, offset)),
        },
        Expr::Null { span } => Expr::Null {
            span: shift_span(span, offset),
        },
        Expr::Call { span, name, args } => Expr::Call {
            span: shift_span(span, offset),
            name,
            args: args
                .into_iter()
                .map(|arg| shift_expr(arg, offset))
                .collect(),
        },
        Expr::Builtin { span, name, args } => Expr::Builtin {
            span: shift_span(span, offset),
            name,
            args: args
                .into_iter()
                .map(|arg| shift_expr(arg, offset))
                .collect(),
        },
        Expr::Param { span, index } => Expr::Param {
            span: shift_span(span, offset),
            index,
        },
    }
}

fn shift_item(item: Item, offset: usize) -> Item {
    Item {
        span: shift_span(item.span, offset),
        kind: match item.kind {
            ItemKind::Expr(expr) => ItemKind::Expr(shift_expr(expr, offset)),
            ItemKind::Word(word) => ItemKind::Word(word),
            ItemKind::Ref(name) => ItemKind::Ref(name),
            ItemKind::Dur(dur) => ItemKind::Dur(dur),
            ItemKind::Opt { name, value } => ItemKind::Opt {
                name,
                value: match value {
                    OptVal::Dur(dur) => OptVal::Dur(dur),
                    OptVal::Word(word) => OptVal::Word(word),
                    OptVal::Expr(expr) => OptVal::Expr(shift_expr(expr, offset)),
                },
            },
        },
    }
}

const DEFAULT_TIMEOUT: DurationMs = DurationMs::from_millis(10_000);
const DEFAULT_MOVE: DurationMs = DurationMs::from_millis(300);
const DEFAULT_TYPE_DELAY: DurationMs = DurationMs::from_millis(12);
const DEFAULT_WEB_TYPE: DurationMs = DurationMs::from_millis(50);
const DEFAULT_DRAG: DurationMs = DurationMs::from_millis(500);
const DEFAULT_GUARD: DurationMs = DurationMs::from_millis(30_000);

pub fn lower_line(line: RawLine) -> Result<Line, SyntaxError> {
    match line {
        RawLine::Assign { span, name, expr } => Ok(Line {
            span,
            kind: LineKind::Stmt(StmtKind::Assign { name, expr }),
        }),
        RawLine::Command { span, path, items } => {
            let kind = lower_command(&path, span.clone(), &items)?;
            Ok(Line { span, kind })
        }
        RawLine::Fn { span, name, params } => Ok(Line {
            span,
            kind: LineKind::Fn { name, params },
        }),
        RawLine::Local { span, name, expr } => Ok(Line {
            span,
            kind: LineKind::Stmt(StmtKind::Local { name, expr }),
        }),
        RawLine::Call { span, name, args } => Ok(Line {
            span,
            kind: LineKind::Stmt(StmtKind::Call { name, args }),
        }),
    }
}

pub fn is_builtin(name: &str) -> bool {
    matches!(
        name,
        "if" | "else"
            | "end"
            | "break"
            | "repeat"
            | "include"
            | "import"
            | "assert"
            | "sleep"
            | "log"
            | "print"
            | "printf"
            | "input"
            | "exit"
            | "local"
            | "return"
            | "fn"
            | "web.open"
            | "web.close"
            | "web.goto"
            | "web.click"
            | "web.fill"
            | "web.wait_for"
            | "web.read"
            | "web.select"
            | "web.type"
            | "web.press"
            | "web.screenshot"
            | "web.eval"
            | "web.move"
            | "web.bring_to_front"
            | "mouse.move"
            | "mouse.drag"
            | "mouse.scroll"
            | "mouse.click"
            | "mouse.double_click"
            | "mouse.right_click"
            | "mouse.down"
            | "mouse.up"
            | "kb.type"
            | "kb.key"
            | "kb.hotkey"
            | "save.text"
            | "save.csv"
            | "save.json"
            | "win.find"
            | "win.activate"
            | "win.wait"
            | "win.active"
            | "win.list"
            | "win.close"
            | "win.minimize"
            | "win.move"
            | "win.resize"
            | "win.maximize"
            | "win.workspace"
            | "screen.shot"
            | "screen.pixel"
            | "screen.find"
            | "ui.find"
            | "ui.exists"
            | "ui.wait"
            | "ui.click"
            | "ui.type"
            | "ui.read"
            | "ui.list"
            | "win.guard"
            | "win.guard_off"
            | "try"
            | "for"
            | "append"
            | "read.text"
            | "read.lines"
            | "read.json"
            | "read.csv"
            | "parse.json"
            | "win.exists"
            | "web.exists"
            | "web.tabs"
            | "web.tab"
            | "web.frame"
            | "web.dialog"
            | "web.upload"
            | "web.download"
            | "http.get"
            | "http.post"
            | "http.put"
            | "http.patch"
            | "http.delete"
            | "http.head"
            | "clip.get"
            | "clip.set"
            | "clip.clear"
    )
}

pub fn is_builtin_fn(name: &str) -> bool {
    matches!(
        name,
        "len"
            | "keys"
            | "has"
            | "trim"
            | "trim_start"
            | "trim_end"
            | "split"
            | "join"
            | "contains"
            | "starts_with"
            | "ends_with"
            | "replace"
            | "lower"
            | "upper"
            | "substr"
            | "int"
            | "str"
            | "regex_match"
            | "regex_find"
            | "regex_groups"
            | "regex_find_all"
            | "regex_replace"
    )
}

fn lower_command(path: &str, span: Span, items: &[Item]) -> Result<LineKind, SyntaxError> {
    let repeatable = if path.starts_with("http.") {
        &["header"][..]
    } else {
        &[]
    };
    let mut bag = Bag::collect_with(items, repeatable)?;
    let kind = match path {
        "if" => return if_cmd(&mut bag, span),
        "else" => {
            bag.empty(span.clone())?;
            return Ok(LineKind::Else);
        }
        "end" => {
            bag.empty(span)?;
            return Ok(LineKind::End);
        }
        "break" => {
            bag.empty(span)?;
            return Ok(LineKind::Stmt(StmtKind::Break));
        }
        "repeat" => return repeat_cmd(&mut bag, span),
        "include" => return include_cmd(&mut bag, span),
        "import" => return import_cmd(&mut bag, span),
        "assert" => assert_cmd(&mut bag, span)?,
        "sleep" => sleep(&mut bag, span)?,
        "log" => log_cmd(&mut bag, span)?,
        "print" => print_cmd(&mut bag, span)?,
        "printf" => printf_cmd(&mut bag, span)?,
        "input" => input_cmd(&mut bag, span)?,
        "return" => return_cmd(&mut bag, span)?,
        "exit" => exit_cmd(&mut bag, span)?,
        "web.open" => web_open(&mut bag, span)?,
        "web.close" => {
            bag.empty(span)?;
            StmtKind::WebClose
        }
        "web.goto" => web_goto(&mut bag, span)?,
        "web.click" => web_click(&mut bag, span)?,
        "web.fill" => web_fill(&mut bag, span)?,
        "web.wait_for" => web_wait(&mut bag, span)?,
        "web.read" => web_read(&mut bag, span)?,
        "web.select" => web_select(&mut bag, span)?,
        "web.type" => web_type(&mut bag, span)?,
        "web.press" => web_press(&mut bag, span)?,
        "web.screenshot" => web_screenshot(&mut bag, span)?,
        "web.eval" => web_eval(&mut bag, span)?,
        "web.move" => web_move(&mut bag, span)?,
        "web.bring_to_front" => {
            bag.empty(span)?;
            StmtKind::WebBringToFront
        }
        "mouse.move" => mouse_move(&mut bag, span)?,
        "mouse.drag" => mouse_drag(&mut bag, span)?,
        "mouse.scroll" => mouse_scroll(&mut bag, span)?,
        "mouse.click" => mouse_click(&mut bag, span, Button::Left, 1)?,
        "mouse.double_click" => mouse_click(&mut bag, span, Button::Left, 2)?,
        "mouse.right_click" => mouse_click(&mut bag, span, Button::Right, 1)?,
        "mouse.down" => mouse_button(&mut bag, span, true)?,
        "mouse.up" => mouse_button(&mut bag, span, false)?,
        "kb.type" => kb_type(&mut bag, span)?,
        "kb.key" => kb_key(&mut bag, span)?,
        "kb.hotkey" => kb_hotkey(&mut bag, span)?,
        "save.text" => save_text(&mut bag, span)?,
        "save.csv" => save_csv(&mut bag, span)?,
        "save.json" => save_json(&mut bag, span)?,
        "win.find" => win_find(&mut bag, span)?,
        "win.activate" => win_activate(&mut bag, span)?,
        "win.wait" => win_wait(&mut bag, span)?,
        "win.active" => win_active(&mut bag, span)?,
        "win.list" => win_list(&mut bag, span)?,
        "win.close" => win_close(&mut bag, span)?,
        "win.minimize" => win_minimize(&mut bag, span)?,
        "win.move" => win_move(&mut bag, span)?,
        "win.resize" => win_resize(&mut bag, span)?,
        "win.maximize" => win_maximize(&mut bag, span)?,
        "win.workspace" => win_workspace(&mut bag, span)?,
        "screen.shot" => screen_shot(&mut bag, span)?,
        "screen.pixel" => screen_pixel(&mut bag, span)?,
        "screen.find" => screen_find(&mut bag, span)?,
        "ui.find" => ui_find(&mut bag, span)?,
        "ui.exists" => ui_exists(&mut bag, span)?,
        "ui.wait" => ui_wait(&mut bag, span)?,
        "ui.click" => ui_click(&mut bag, span)?,
        "ui.type" => ui_type(&mut bag, span)?,
        "ui.read" => ui_read(&mut bag, span)?,
        "ui.list" => ui_list(&mut bag, span)?,
        "win.guard" => return win_guard(&mut bag, span),
        "try" => {
            bag.empty(span)?;
            return Ok(LineKind::Try);
        }
        "for" => return for_cmd(&mut bag, span),
        "append" => append_cmd(&mut bag, span)?,
        "read.text" => read_file(&mut bag, span, ReadKind::Text)?,
        "read.lines" => read_file(&mut bag, span, ReadKind::Lines)?,
        "read.json" => read_file(&mut bag, span, ReadKind::Json)?,
        "read.csv" => read_csv(&mut bag, span)?,
        "parse.json" => parse_json(&mut bag, span)?,
        "win.exists" => win_exists(&mut bag, span)?,
        "web.exists" => web_exists(&mut bag, span)?,
        "web.tabs" => web_tabs(&mut bag, span)?,
        "web.tab" => web_tab(&mut bag, span)?,
        "web.frame" => web_frame(&mut bag, span)?,
        "web.dialog" => web_dialog(&mut bag, span)?,
        "web.upload" => web_upload(&mut bag, span)?,
        "web.download" => web_download(&mut bag, span)?,
        "http.get" => http_cmd(&mut bag, span, HttpMethod::Get)?,
        "http.post" => http_cmd(&mut bag, span, HttpMethod::Post)?,
        "http.put" => http_cmd(&mut bag, span, HttpMethod::Put)?,
        "http.patch" => http_cmd(&mut bag, span, HttpMethod::Patch)?,
        "http.delete" => http_cmd(&mut bag, span, HttpMethod::Delete)?,
        "http.head" => http_cmd(&mut bag, span, HttpMethod::Head)?,
        "clip.get" => clip_get(&mut bag, span)?,
        "clip.set" => clip_set(&mut bag, span)?,
        "clip.clear" => {
            bag.empty(span)?;
            StmtKind::ClipClear
        }
        _ => return Err(SyntaxError::new(span, format!("unknown command {path}"))),
    };
    Ok(LineKind::Stmt(kind))
}

struct Bag<'a> {
    exprs: Vec<&'a Expr>,
    words: Vec<(&'a str, Span)>,
    durs: Vec<DurationMs>,
    into_var: Option<String>,
    refs: Vec<(String, Span)>,
    opts: BTreeMap<&'a str, (&'a OptVal, Span)>,
    repeated: Vec<(&'a str, &'a OptVal, Span)>,
    flags: BTreeMap<&'a str, Span>,
}

impl<'a> Bag<'a> {
    fn collect_with(items: &'a [Item], repeatable: &[&str]) -> Result<Self, SyntaxError> {
        let mut exprs = Vec::new();
        let mut words = Vec::new();
        let mut durs = Vec::new();
        let mut into_var = None;
        let mut refs = Vec::new();
        let mut opts = BTreeMap::new();
        let mut repeated = Vec::new();
        let mut flags = BTreeMap::new();
        let mut index = 0;
        while index < items.len() {
            match &items[index].kind {
                ItemKind::Dur(dur) => {
                    durs.push(*dur);
                    index += 1;
                }
                ItemKind::Word(word) if word == "into" => {
                    let marker = items[index].span.clone();
                    let next = items.get(index + 1);
                    let name = match next.map(|item| &item.kind) {
                        Some(ItemKind::Expr(Expr::Var { name, .. })) => name.clone(),
                        _ => {
                            return Err(SyntaxError::new(marker, "into expects $variable"));
                        }
                    };
                    if into_var.is_some() {
                        return Err(SyntaxError::new(marker, "into is repeated"));
                    }
                    into_var = Some(name);
                    index += 2;
                }
                ItemKind::Word(word)
                    if matches!(
                        word.as_str(),
                        "secret" | "rel" | "human" | "append" | "json" | "exact"
                    ) =>
                {
                    let span = items[index].span.clone();
                    if flags.insert(word.as_str(), span.clone()).is_some() {
                        return Err(SyntaxError::new(span, format!("repeated flag {word}")));
                    }
                    index += 1;
                }
                ItemKind::Word(word) => {
                    words.push((word.as_str(), items[index].span.clone()));
                    index += 1;
                }
                ItemKind::Opt { name, value } => {
                    let span = items[index].span.clone();
                    if opts.contains_key(name.as_str()) {
                        if repeatable.contains(&name.as_str()) {
                            repeated.push((name.as_str(), value, span));
                        } else {
                            return Err(SyntaxError::new(span, format!("repeated option {name}")));
                        }
                    } else {
                        opts.insert(name.as_str(), (value, span));
                    }
                    index += 1;
                }
                ItemKind::Ref(name) => {
                    refs.push((name.clone(), items[index].span.clone()));
                    index += 1;
                }
                ItemKind::Expr(expr) => {
                    exprs.push(expr);
                    index += 1;
                }
            }
        }
        Ok(Self {
            exprs,
            words,
            durs,
            into_var,
            refs,
            opts,
            repeated,
            flags,
        })
    }

    fn empty(&self, span: Span) -> Result<(), SyntaxError> {
        if self.exprs.is_empty()
            && self.words.is_empty()
            && self.durs.is_empty()
            && self.opts.is_empty()
            && self.repeated.is_empty()
            && self.flags.is_empty()
            && self.into_var.is_none()
        {
            Ok(())
        } else {
            Err(SyntaxError::new(span, "this command takes no arguments"))
        }
    }

    fn take_expr(&mut self, what: &str, span: &Span) -> Result<&'a Expr, SyntaxError> {
        if self.exprs.is_empty() {
            Err(SyntaxError::new(span.clone(), format!("missing {what}")))
        } else {
            Ok(self.exprs.remove(0))
        }
    }

    fn finish(&self, span: &Span) -> Result<(), SyntaxError> {
        if let Some(expr) = self.exprs.first() {
            return Err(SyntaxError::new(expr.span(), "unexpected argument"));
        }
        if let Some((word, word_span)) = self.words.first() {
            return Err(SyntaxError::new(
                word_span.clone(),
                format!("unexpected {word}"),
            ));
        }
        if !self.durs.is_empty() {
            return Err(SyntaxError::new(span.clone(), "unexpected duration"));
        }
        if let Some(name) = self.into_var.as_ref() {
            return Err(SyntaxError::new(
                span.clone(),
                format!("into ${name} is not used by this command"),
            ));
        }
        if let Some((_, ref_span)) = self.refs.first() {
            return Err(SyntaxError::new(ref_span.clone(), "unexpected reference"));
        }
        Ok(())
    }

    fn take_word(&mut self, what: &str, span: &Span) -> Result<String, SyntaxError> {
        if self.words.is_empty() {
            Err(SyntaxError::new(span.clone(), format!("missing {what}")))
        } else {
            Ok(self.words.remove(0).0.to_owned())
        }
    }

    fn flag(&mut self, name: &str) -> bool {
        self.flags.remove(name).is_some()
    }

    fn reject_unknown_flags(&self, allowed: &[&str], span: &Span) -> Result<(), SyntaxError> {
        for (name, flag_span) in &self.flags {
            if !allowed.contains(name) {
                return Err(SyntaxError::new(
                    flag_span.clone(),
                    format!("unexpected flag {name}"),
                ));
            }
        }
        let _ = span;
        Ok(())
    }

    fn opt(&mut self, name: &str) -> Option<(&'a OptVal, Span)> {
        self.opts.remove(name)
    }

    fn reject_unknown_opts(&self) -> Result<(), SyntaxError> {
        if let Some((name, (_, span))) = self.opts.iter().next() {
            Err(SyntaxError::new(
                span.clone(),
                format!("unknown option {name}"),
            ))
        } else if let Some((name, _, span)) = self.repeated.first() {
            Err(SyntaxError::new(
                span.clone(),
                format!("unknown option {name}"),
            ))
        } else {
            Ok(())
        }
    }
}

fn sleep(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    if bag.durs.len() != 1 || !bag.exprs.is_empty() || !bag.words.is_empty() {
        return Err(SyntaxError::new(
            span,
            "sleep expects one duration, such as 500ms, 2s, or 1m",
        ));
    }
    let dur = bag.durs.remove(0);
    bag.finish(&span)?;
    Ok(StmtKind::Sleep { dur })
}

fn log_cmd(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let file = match bag.opt("file") {
        Some((value, opt_span)) => Some(text_opt(value, opt_span)?),
        None => None,
    };
    bag.reject_unknown_opts()?;
    let expr = bag.take_expr("text", &span)?.clone();
    bag.finish(&span)?;
    Ok(StmtKind::Log { expr, file })
}

fn print_cmd(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let expr = bag.take_expr("text", &span)?.clone();
    bag.finish(&span)?;
    Ok(StmtKind::Print { expr })
}

fn input_cmd(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let prompt = bag.take_expr("prompt", &span)?.clone();
    let into = take_into(bag, &span, "input")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::Input { prompt, into })
}

fn printf_cmd(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let format = bag.take_expr("format", &span)?.clone();
    let args = bag.exprs.drain(..).cloned().collect();
    bag.finish(&span)?;
    Ok(StmtKind::Printf { format, args })
}

fn return_cmd(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let expr = bag.take_expr("value", &span)?.clone();
    bag.finish(&span)?;
    Ok(StmtKind::Return { expr })
}

fn import_cmd(bag: &mut Bag<'_>, span: Span) -> Result<LineKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let path = match bag.take_expr("path", &span)? {
        Expr::String { parts, span } => plain_string(parts, span.clone())?,
        other => {
            return Err(SyntaxError::new(
                other.span(),
                "import path must be a plain string",
            ));
        }
    };
    bag.finish(&span)?;
    Ok(LineKind::Stmt(StmtKind::Import { path }))
}

fn text_opt(value: &OptVal, span: Span) -> Result<Expr, SyntaxError> {
    match value {
        OptVal::Expr(expr) => Ok(expr.clone()),
        OptVal::Word(word) => Ok(Expr::String {
            span,
            parts: vec![crate::Part::Lit(word.clone())],
        }),
        OptVal::Dur(_) => Err(SyntaxError::new(span, "file expects a path")),
    }
}

fn exit_cmd(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let code = if bag.exprs.is_empty() {
        CodeExpr::Lit(0)
    } else {
        match bag.take_expr("exit code", &span)? {
            Expr::Int { value, .. } => {
                let code = i32::try_from(*value).map_err(|_| {
                    SyntaxError::new(span.clone(), "exit code does not fit in an integer")
                })?;
                CodeExpr::Lit(code)
            }
            Expr::Var { span, name } => CodeExpr::Var {
                span: span.clone(),
                name: name.clone(),
            },
            other => {
                return Err(SyntaxError::new(
                    other.span(),
                    "exit code must be an integer",
                ));
            }
        }
    };
    bag.finish(&span)?;
    Ok(StmtKind::Exit { code })
}

fn web_open(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let browser = match bag.opt("browser") {
        None => "chromium".to_owned(),
        Some((OptVal::Word(word), opt_span)) => {
            if word != "chromium" {
                return Err(SyntaxError::new(
                    opt_span,
                    "only chromium is supported in this version",
                ));
            }
            word.clone()
        }
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(opt_span, "browser expects chromium"));
        }
    };
    let headless_was_set = bag.opts.contains_key("headless");
    let headless = match bag.opt("headless") {
        None => false,
        Some((OptVal::Expr(Expr::Bool { value, .. }), _)) => *value,
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(opt_span, "headless expects true or false"));
        }
    };
    let profile = match bag.opt("profile") {
        None => None,
        Some((OptVal::Expr(expr), _)) => Some(expr.clone()),
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(opt_span, "profile expects a string"));
        }
    };
    let attach = match bag.opt("attach") {
        None => None,
        Some((OptVal::Expr(expr), _)) => Some(expr.clone()),
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(opt_span, "attach expects a url"));
        }
    };
    if attach.is_some() && (profile.is_some() || headless_was_set) {
        return Err(SyntaxError::new(
            span,
            "attach cannot be combined with profile or headless",
        ));
    }
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebOpen(WebOpen {
        browser,
        headless,
        profile,
        attach,
    }))
}

fn web_goto(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let url = bag.take_expr("url", &span)?.clone();
    let wait = match bag.opt("wait") {
        None => LoadWait::Load,
        Some((OptVal::Word(word), opt_span)) => match word.as_str() {
            "load" => LoadWait::Load,
            "idle" => LoadWait::Idle,
            _ => {
                return Err(SyntaxError::new(opt_span, "wait expects load or idle"));
            }
        },
        Some((_, opt_span)) => return Err(SyntaxError::new(opt_span, "wait expects load or idle")),
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebGoto(WebGoto { url, wait }))
}

fn web_click(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let selector = bag.take_expr("selector", &span)?.clone();
    let button = match bag.opt("button") {
        None => Button::Left,
        Some((OptVal::Word(word), opt_span)) => parse_button(word, opt_span)?,
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(
                opt_span,
                "button expects left, right, or middle",
            ));
        }
    };
    let count = match bag.opt("count") {
        None => 1,
        Some((
            OptVal::Expr(Expr::Int {
                value,
                span: expr_span,
            }),
            _,
        )) => u8::try_from(*value)
            .ok()
            .filter(|count| *count >= 1)
            .ok_or_else(|| SyntaxError::new(expr_span.clone(), "count must be from 1 to 255"))?,
        Some((_, opt_span)) => return Err(SyntaxError::new(opt_span, "count expects a number")),
    };
    let timeout = timeout_opt(bag)?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebClick(WebClick {
        selector,
        button,
        count,
        timeout,
    }))
}

fn web_fill(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["secret"], &span)?;
    let selector = bag.take_expr("selector", &span)?.clone();
    let text = bag.take_expr("text", &span)?.clone();
    let secret = bag.flag("secret");
    let timeout = timeout_opt(bag)?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebFill(WebFill {
        selector,
        text,
        secret,
        timeout,
    }))
}

fn web_wait(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let selector = bag.take_expr("selector", &span)?.clone();
    let state = match bag.opt("state") {
        None => ElementState::Visible,
        Some((OptVal::Word(word), opt_span)) => match word.as_str() {
            "visible" => ElementState::Visible,
            "hidden" => ElementState::Hidden,
            "attached" => ElementState::Attached,
            _ => {
                return Err(SyntaxError::new(
                    opt_span,
                    "state expects visible, hidden, or attached",
                ));
            }
        },
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(
                opt_span,
                "state expects visible, hidden, or attached",
            ));
        }
    };
    let timeout = timeout_opt(bag)?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebWait(WebWait {
        selector,
        state,
        timeout,
    }))
}

fn web_read(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let selector = bag.take_expr("selector", &span)?.clone();
    let attr = match bag.opt("attr") {
        None => None,
        Some((OptVal::Word(word), _)) => Some(word.clone()),
        Some((OptVal::Expr(Expr::String { parts, .. }), opt_span)) => {
            Some(plain_string(parts, opt_span)?)
        }
        Some((_, opt_span)) => return Err(SyntaxError::new(opt_span, "attr expects a name")),
    };
    let into = bag
        .into_var
        .clone()
        .ok_or_else(|| SyntaxError::new(span.clone(), "web.read expects into $variable"))?;
    bag.into_var = None;
    let timeout = timeout_opt(bag)?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebRead(WebRead {
        selector,
        attr,
        into,
        timeout,
    }))
}

fn web_select(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let selector = bag.take_expr("selector", &span)?.clone();
    let value = bag.take_expr("value", &span)?.clone();
    let by = match bag.opt("by") {
        None => SelectBy::Value,
        Some((OptVal::Word(word), opt_span)) => match word.as_str() {
            "value" => SelectBy::Value,
            "label" => SelectBy::Label,
            _ => return Err(SyntaxError::new(opt_span, "by expects value or label")),
        },
        Some((_, opt_span)) => return Err(SyntaxError::new(opt_span, "by expects value or label")),
    };
    let timeout = timeout_opt(bag)?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebSelect(WebSelect {
        selector,
        value,
        by,
        timeout,
    }))
}

fn mouse_move(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["rel", "human"], &span)?;
    let x = bag.take_expr("x", &span)?.clone();
    let y = bag.take_expr("y", &span)?.clone();
    let relative = bag.flag("rel");
    let human = bag.flag("human");
    let dur = match bag.opt("dur") {
        None => DEFAULT_MOVE,
        Some((OptVal::Dur(dur), _)) => *dur,
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(opt_span, "dur expects a duration"));
        }
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::MouseMove(MouseMove {
        x,
        y,
        relative,
        human,
        dur,
    }))
}

fn mouse_drag(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["human"], &span)?;
    let x1 = bag.take_expr("x1", &span)?.clone();
    let y1 = bag.take_expr("y1", &span)?.clone();
    if bag.exprs.len() < 2 {
        return Err(SyntaxError::new(span, "mouse.drag needs both corners"));
    }
    let x2 = bag.take_expr("x2", &span)?.clone();
    let y2 = bag.take_expr("y2", &span)?.clone();
    let human = bag.flag("human");
    let dur = match bag.opt("dur") {
        None => DEFAULT_DRAG,
        Some((OptVal::Dur(dur), _)) => *dur,
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(opt_span, "dur expects a duration"));
        }
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::MouseDrag(MouseDrag {
        x1,
        y1,
        x2,
        y2,
        dur,
        human,
    }))
}

fn mouse_scroll(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    if bag.exprs.is_empty() {
        return Err(SyntaxError::new(span, "mouse.scroll needs a distance"));
    }
    let dy = bag.take_expr("dy", &span)?.clone();
    let dx = if bag.exprs.is_empty() {
        None
    } else {
        Some(bag.take_expr("dx", &span)?.clone())
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::MouseScroll(MouseScroll { dy, dx }))
}

fn web_type(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let selector = bag.take_expr("selector", &span)?.clone();
    let text = bag.take_expr("text", &span)?.clone();
    let delay = match bag.opt("delay") {
        None => DEFAULT_WEB_TYPE,
        Some((OptVal::Dur(dur), _)) => *dur,
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(opt_span, "delay expects a duration"));
        }
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebType(WebType {
        selector,
        text,
        delay,
    }))
}

fn web_press(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let key = one_key(bag, &span)?;
    let selector = if bag.exprs.is_empty() {
        None
    } else {
        Some(bag.take_expr("selector", &span)?.clone())
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebPress(WebPress { key, selector }))
}

fn web_screenshot(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let path = bag.take_expr("path", &span)?.clone();
    let selector = if bag.exprs.is_empty() {
        None
    } else {
        Some(bag.take_expr("selector", &span)?.clone())
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebScreenshot(WebScreenshot { path, selector }))
}

fn web_eval(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["json"], &span)?;
    let source = bag.take_expr("javascript", &span)?.clone();
    let json = bag.flag("json");
    let into = bag.into_var.clone();
    bag.into_var = None;
    if json && into.is_none() {
        return Err(SyntaxError::new(
            span,
            "web.eval json expects into $variable",
        ));
    }
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebEval(WebEval { source, into, json }))
}

fn web_move(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["human"], &span)?;
    let selector = bag.take_expr("selector", &span)?.clone();
    let human = bag.flag("human");
    let offset = match bag.opt("offset") {
        None => None,
        Some((OptVal::Word(word), opt_span)) => Some(parse_offset(word, opt_span)?),
        Some((OptVal::Expr(Expr::String { parts, span }), _)) => Some(parse_offset(
            &plain_string(parts, span.clone())?,
            span.clone(),
        )?),
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(opt_span, "offset expects x,y"));
        }
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebMove(WebMove {
        selector,
        human,
        offset,
    }))
}

fn parse_offset(word: &str, span: Span) -> Result<(Expr, Expr), SyntaxError> {
    let Some((left, right)) = word.split_once(',') else {
        return Err(SyntaxError::new(span, "offset expects x,y"));
    };
    let x: i64 = left
        .trim()
        .parse()
        .map_err(|_| SyntaxError::new(span.clone(), "offset expects x,y"))?;
    let y: i64 = right
        .trim()
        .parse()
        .map_err(|_| SyntaxError::new(span.clone(), "offset expects x,y"))?;
    Ok((
        Expr::Int {
            span: span.clone(),
            value: x,
        },
        Expr::Int { span, value: y },
    ))
}

fn win_close(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let target = bag.take_expr("window", &span)?.clone();
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinClose { target })
}

fn win_minimize(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let target = bag.take_expr("window", &span)?.clone();
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinMinimize { target })
}

fn win_move(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let target = bag.take_expr("window", &span)?.clone();
    let x = bag.take_expr("x", &span)?.clone();
    let y = bag.take_expr("y", &span)?.clone();
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinMove { target, x, y })
}

fn win_resize(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let target = bag.take_expr("window", &span)?.clone();
    let w = bag.take_expr("width", &span)?.clone();
    let h = bag.take_expr("height", &span)?.clone();
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinResize { target, w, h })
}

fn win_maximize(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let target = bag.take_expr("window", &span)?.clone();
    let on = if bag.words.first().is_some_and(|(word, _)| *word == "off") {
        bag.words.remove(0);
        false
    } else {
        true
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinMaximize { target, on })
}

fn win_workspace(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let target = bag.take_expr("window", &span)?.clone();
    let workspace = bag.take_expr("workspace", &span)?.clone();
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinWorkspace { target, workspace })
}

fn screen_shot(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let path = bag.take_expr("path", &span)?.clone();
    let region = region_opt(bag)?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::ScreenShot { path, region })
}

fn screen_pixel(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let x = bag.take_expr("x", &span)?.clone();
    let y = bag.take_expr("y", &span)?.clone();
    let into = take_into(bag, &span, "screen.pixel")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::ScreenPixel { x, y, into })
}

fn screen_find(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["exact"], &span)?;
    let path = bag.take_expr("path", &span)?.clone();
    let region = region_opt(bag)?;
    let threshold = threshold_opt(bag)?;
    let timeout = named_timeout(bag, "timeout", DurationMs::from_millis(0))?;
    let exact = bag.flag("exact");
    let into = take_into(bag, &span, "screen.find")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::ScreenFind {
        path,
        region,
        threshold,
        timeout,
        exact,
        into,
    })
}

fn ui_find(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["exact"], &span)?;
    let name = bag.take_expr("name", &span)?.clone();
    let role = optional_text_opt(bag, "role")?;
    let app = optional_text_opt(bag, "app")?;
    let index = optional_expr_opt(bag, "index")?;
    let exact = bag.flag("exact");
    let into = take_into(bag, &span, "ui.find")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::UiFind {
        name,
        role,
        app,
        index,
        exact,
        into,
    })
}

fn ui_exists(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["exact"], &span)?;
    let name = bag.take_expr("name", &span)?.clone();
    let role = optional_text_opt(bag, "role")?;
    let app = optional_text_opt(bag, "app")?;
    let index = optional_expr_opt(bag, "index")?;
    let exact = bag.flag("exact");
    let into = take_into(bag, &span, "ui.exists")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::UiExists {
        name,
        role,
        app,
        index,
        exact,
        into,
    })
}

fn ui_wait(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["exact"], &span)?;
    let name = bag.take_expr("name", &span)?.clone();
    let role = optional_text_opt(bag, "role")?;
    let app = optional_text_opt(bag, "app")?;
    let index = optional_expr_opt(bag, "index")?;
    let timeout = named_timeout(bag, "timeout", DurationMs::from_millis(10_000))?;
    let exact = bag.flag("exact");
    let into = take_into(bag, &span, "ui.wait")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::UiWait {
        name,
        role,
        app,
        index,
        exact,
        timeout,
        into,
    })
}

fn ui_click(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["exact"], &span)?;
    let target = bag.take_expr("target", &span)?.clone();
    let role = optional_text_opt(bag, "role")?;
    let app = optional_text_opt(bag, "app")?;
    let index = optional_expr_opt(bag, "index")?;
    let via = ui_via(bag)?;
    let exact = bag.flag("exact");
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::UiClick {
        target,
        role,
        app,
        index,
        exact,
        via,
    })
}

fn ui_type(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["exact"], &span)?;
    let name = bag.take_expr("name", &span)?.clone();
    let text = bag.take_expr("text", &span)?.clone();
    let role = optional_text_opt(bag, "role")?;
    let app = optional_text_opt(bag, "app")?;
    let index = optional_expr_opt(bag, "index")?;
    let exact = bag.flag("exact");
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::UiType {
        name,
        text,
        role,
        app,
        index,
        exact,
    })
}

fn ui_read(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["exact"], &span)?;
    let name = bag.take_expr("name", &span)?.clone();
    let role = optional_text_opt(bag, "role")?;
    let app = optional_text_opt(bag, "app")?;
    let index = optional_expr_opt(bag, "index")?;
    let exact = bag.flag("exact");
    let into = take_into(bag, &span, "ui.read")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::UiRead {
        name,
        role,
        app,
        index,
        exact,
        into,
    })
}

fn ui_list(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let app = optional_text_opt(bag, "app")?;
    let into = take_into(bag, &span, "ui.list")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::UiList { app, into })
}

fn ui_via(bag: &mut Bag<'_>) -> Result<crate::UiVia, SyntaxError> {
    match bag.opt("via") {
        None => Ok(crate::UiVia::Auto),
        Some((OptVal::Word(word), span)) => match word.as_str() {
            "action" => Ok(crate::UiVia::Action),
            "mouse" => Ok(crate::UiVia::Mouse),
            _ => Err(SyntaxError::new(span, "via expects action or mouse")),
        },
        Some((OptVal::Expr(Expr::String { parts, span }), _)) => {
            if let [crate::Part::Lit(text)] = parts.as_slice() {
                match text.as_str() {
                    "action" => Ok(crate::UiVia::Action),
                    "mouse" => Ok(crate::UiVia::Mouse),
                    _ => Err(SyntaxError::new(
                        span.clone(),
                        "via expects action or mouse",
                    )),
                }
            } else {
                Err(SyntaxError::new(
                    span.clone(),
                    "via expects action or mouse",
                ))
            }
        }
        Some((_, span)) => Err(SyntaxError::new(span, "via expects action or mouse")),
    }
}

fn region_opt(bag: &mut Bag<'_>) -> Result<Option<(Expr, Expr, Expr, Expr)>, SyntaxError> {
    match bag.opt("region") {
        None => Ok(None),
        Some((OptVal::Word(word), span)) => parse_region(word, span),
        Some((OptVal::Expr(Expr::String { parts, span }), _)) => {
            if let [crate::Part::Lit(text)] = parts.as_slice() {
                parse_region(text, span.clone())
            } else {
                Err(SyntaxError::new(span.clone(), "region expects X,Y,W,H"))
            }
        }
        Some((_, span)) => Err(SyntaxError::new(span, "region expects X,Y,W,H")),
    }
}

fn parse_region(text: &str, span: Span) -> Result<Option<(Expr, Expr, Expr, Expr)>, SyntaxError> {
    let parts: Vec<&str> = text.split(',').collect();
    if parts.len() != 4 {
        return Err(SyntaxError::new(span, "region expects X,Y,W,H"));
    }
    let mut nums = Vec::new();
    for part in parts {
        let value: i64 = part
            .parse()
            .map_err(|_| SyntaxError::new(span.clone(), "region expects X,Y,W,H"))?;
        nums.push(Expr::Int {
            span: span.clone(),
            value,
        });
    }
    Ok(Some((
        nums[0].clone(),
        nums[1].clone(),
        nums[2].clone(),
        nums[3].clone(),
    )))
}

fn threshold_opt(bag: &mut Bag<'_>) -> Result<i32, SyntaxError> {
    match bag.opt("threshold") {
        None => Ok(900),
        Some((OptVal::Expr(Expr::Int { value, span }), _)) => {
            if *value >= 2 {
                i32::try_from(*value)
                    .map_err(|_| SyntaxError::new(span.clone(), "threshold is out of range"))
            } else {
                Err(SyntaxError::new(
                    span.clone(),
                    "threshold expects 0.0-1.0 or permille",
                ))
            }
        }
        Some((OptVal::Word(word), span)) => parse_threshold(word, span),
        Some((_, span)) => Err(SyntaxError::new(
            span,
            "threshold expects 0.0-1.0 or permille",
        )),
    }
}

fn parse_threshold(word: &str, span: Span) -> Result<i32, SyntaxError> {
    if let Ok(value) = word.parse::<i32>()
        && value >= 2
    {
        return Ok(value);
    }
    let value: f64 = word
        .parse()
        .map_err(|_| SyntaxError::new(span.clone(), "threshold expects 0.0-1.0 or permille"))?;
    if !(0.0..=1.0).contains(&value) {
        return Err(SyntaxError::new(
            span,
            "threshold expects 0.0-1.0 or permille",
        ));
    }
    Ok((value * 1000.0).round() as i32)
}

fn win_guard(bag: &mut Bag<'_>, span: Span) -> Result<LineKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    if bag.words.first().is_some_and(|(word, _)| *word == "off") {
        bag.words.remove(0);
        bag.reject_unknown_opts()?;
        bag.finish(&span)?;
        return Ok(LineKind::Stmt(StmtKind::WinGuardOff));
    }
    let target = bag.take_expr("window", &span)?.clone();
    let mode = match bag.opt("mode") {
        None => GuardMode::Refocus,
        Some((OptVal::Word(word), opt_span)) => match word.as_str() {
            "refocus" => GuardMode::Refocus,
            "pause" => GuardMode::Pause,
            "fail" => GuardMode::Fail,
            _ => {
                return Err(SyntaxError::new(
                    opt_span,
                    "mode expects refocus, pause, or fail",
                ));
            }
        },
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(
                opt_span,
                "mode expects refocus, pause, or fail",
            ));
        }
    };
    let timeout = named_timeout(bag, "timeout", DEFAULT_GUARD)?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(LineKind::Stmt(StmtKind::WinGuard(WinGuard {
        target,
        mode,
        timeout,
    })))
}

fn mouse_click(
    bag: &mut Bag<'_>,
    span: Span,
    button: Button,
    count: u8,
) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let at = if bag.exprs.len() >= 2 {
        let x = bag.take_expr("x", &span)?.clone();
        let y = bag.take_expr("y", &span)?.clone();
        Some((x, y))
    } else if bag.exprs.len() == 1 {
        return Err(SyntaxError::new(
            bag.exprs[0].span(),
            "a click needs both x and y, or neither",
        ));
    } else {
        None
    };
    let button = match bag.opt("button") {
        None => button,
        Some((OptVal::Word(word), opt_span)) => parse_button(word, opt_span)?,
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(
                opt_span,
                "button expects left, right, or middle",
            ));
        }
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::MouseClick(MouseClick { at, button, count }))
}

fn mouse_button(bag: &mut Bag<'_>, span: Span, down: bool) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    if let Some(expr) = bag.exprs.first() {
        let name = if down { "mouse.down" } else { "mouse.up" };
        return Err(SyntaxError::new(
            expr.span(),
            format!("{name} takes no coordinates"),
        ));
    }
    let button = match bag.opt("button") {
        None => Button::Left,
        Some((OptVal::Word(word), opt_span)) => parse_button(word, opt_span)?,
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(
                opt_span,
                "button expects left, right, or middle",
            ));
        }
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    let hold = MouseButton { button };
    Ok(if down {
        StmtKind::MouseDown(hold)
    } else {
        StmtKind::MouseUp(hold)
    })
}

fn kb_type(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let text = bag.take_expr("text", &span)?.clone();
    let delay = match bag.opt("delay") {
        None => DEFAULT_TYPE_DELAY,
        Some((OptVal::Dur(dur), _)) => *dur,
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(opt_span, "delay expects a duration"));
        }
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::KbType(KbType { text, delay }))
}

fn kb_key(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let key = one_key(bag, &span)?;
    bag.finish(&span)?;
    Ok(StmtKind::KbKey { key })
}

fn kb_hotkey(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let combo = one_key(bag, &span)?;
    bag.finish(&span)?;
    Ok(StmtKind::KbHotkey { combo })
}

fn one_key(bag: &mut Bag<'_>, span: &Span) -> Result<String, SyntaxError> {
    if !bag.words.is_empty() {
        return bag.take_word("key", span);
    }
    if let Some(expr) = bag.exprs.first() {
        let text = match expr {
            Expr::String { parts, span } => plain_string(parts, span.clone())?,
            _ => {
                return Err(SyntaxError::new(expr.span(), "expected a key name"));
            }
        };
        bag.exprs.remove(0);
        return Ok(text);
    }
    Err(SyntaxError::new(span.clone(), "missing key"))
}

fn plain_string(parts: &[crate::Part], span: Span) -> Result<String, SyntaxError> {
    let mut text = String::new();
    for part in parts {
        match part {
            crate::Part::Lit(lit) => text.push_str(lit),
            crate::Part::Var { span, .. } | crate::Part::Env { span, .. } => {
                return Err(SyntaxError::new(
                    span.clone(),
                    "this option does not allow interpolation",
                ));
            }
            crate::Part::Group(expr) => {
                return Err(SyntaxError::new(
                    expr.span(),
                    "this option does not allow interpolation",
                ));
            }
        }
    }
    let _ = span;
    Ok(text)
}

fn parse_button(word: &str, span: Span) -> Result<Button, SyntaxError> {
    match word {
        "left" => Ok(Button::Left),
        "right" => Ok(Button::Right),
        "middle" => Ok(Button::Middle),
        _ => Err(SyntaxError::new(
            span,
            "button expects left, right, or middle",
        )),
    }
}

fn timeout_opt(bag: &mut Bag<'_>) -> Result<DurationMs, SyntaxError> {
    named_timeout(bag, "timeout", DEFAULT_TIMEOUT)
}

fn named_timeout(
    bag: &mut Bag<'_>,
    name: &str,
    default: DurationMs,
) -> Result<DurationMs, SyntaxError> {
    match bag.opt(name) {
        None => Ok(default),
        Some((OptVal::Dur(dur), _)) => Ok(*dur),
        Some((_, span)) => Err(SyntaxError::new(span, format!("{name} expects a duration"))),
    }
}

fn if_cmd(bag: &mut Bag<'_>, span: Span) -> Result<LineKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let cond = bag.take_expr("condition", &span)?.clone();
    bag.finish(&span)?;
    Ok(LineKind::If(cond))
}

fn repeat_cmd(bag: &mut Bag<'_>, span: Span) -> Result<LineKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    if bag.words.first().is_some_and(|(word, _)| *word == "while") {
        bag.words.remove(0);
        let cond = bag.take_expr("condition", &span)?.clone();
        bag.finish(&span)?;
        return Ok(LineKind::RepeatWhile(cond));
    }
    let count = bag.take_expr("count", &span)?.clone();
    let index = if bag.words.first().is_some_and(|(word, _)| *word == "as") {
        let marker = bag.words.remove(0).1;
        match bag.exprs.first() {
            Some(Expr::Var { name, .. }) => {
                let name = name.clone();
                bag.exprs.remove(0);
                Some(name)
            }
            _ => return Err(SyntaxError::new(marker, "as expects $variable")),
        }
    } else {
        None
    };
    bag.finish(&span)?;
    Ok(LineKind::RepeatCount { count, index })
}

fn include_cmd(bag: &mut Bag<'_>, span: Span) -> Result<LineKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let expr = bag.take_expr("path", &span)?;
    let path = match expr {
        Expr::String { parts, span } => plain_string(parts, span.clone())?,
        other => {
            return Err(SyntaxError::new(
                other.span(),
                "include expects a file path",
            ));
        }
    };
    if path.is_empty() {
        return Err(SyntaxError::new(span, "include expects a file path"));
    }
    bag.finish(&span)?;
    Ok(LineKind::Stmt(StmtKind::Include { path }))
}

fn assert_cmd(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let cond = bag.take_expr("condition", &span)?.clone();
    let message = if bag.exprs.is_empty() {
        None
    } else {
        Some(bag.take_expr("message", &span)?.clone())
    };
    bag.finish(&span)?;
    Ok(StmtKind::Assert { cond, message })
}

fn save_text(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["append"], &span)?;
    let path = bag.take_expr("path", &span)?.clone();
    let text = bag.take_expr("text", &span)?.clone();
    let append = bag.flag("append");
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::SaveText { path, text, append })
}

fn save_csv(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["append"], &span)?;
    let path = bag.take_expr("path", &span)?.clone();
    let row = bag.take_expr("row", &span)?.clone();
    let header = match bag.opt("header") {
        None => None,
        Some((OptVal::Expr(expr), _)) => Some(expr.clone()),
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(opt_span, "header expects a list"));
        }
    };
    let append = bag.flag("append");
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::SaveCsv {
        path,
        row,
        header,
        append,
    })
}

fn save_json(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["append"], &span)?;
    let path = bag.take_expr("path", &span)?.clone();
    let value = bag.take_expr("value", &span)?.clone();
    let append = bag.flag("append");
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::SaveJson {
        path,
        value,
        append,
    })
}

fn win_find(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let title = bag.take_expr("title", &span)?.clone();
    let class = optional_text_opt(bag, "class")?;
    let pid = optional_expr_opt(bag, "pid")?;
    let into = take_into(bag, &span, "win.find")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinFind {
        title,
        class,
        pid,
        into,
    })
}

fn win_activate(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let target = bag.take_expr("window", &span)?.clone();
    let timeout = named_timeout(bag, "timeout", DurationMs::from_millis(2_000))?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinActivate { target, timeout })
}

fn win_wait(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let title = bag.take_expr("title", &span)?.clone();
    let class = optional_text_opt(bag, "class")?;
    let timeout = named_timeout(bag, "timeout", DEFAULT_TIMEOUT)?;
    let into = bag.into_var.clone();
    bag.into_var = None;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinWait {
        title,
        class,
        timeout,
        into,
    })
}

fn win_active(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let into = take_into(bag, &span, "win.active")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinActive { into })
}

fn win_list(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let into = bag.into_var.clone();
    bag.into_var = None;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinList { into })
}

fn take_into(bag: &mut Bag<'_>, span: &Span, command: &str) -> Result<String, SyntaxError> {
    match bag.into_var.take() {
        Some(name) => Ok(name),
        None => Err(SyntaxError::new(
            span.clone(),
            format!("{command} expects into $variable"),
        )),
    }
}

fn optional_text_opt(bag: &mut Bag<'_>, name: &str) -> Result<Option<Expr>, SyntaxError> {
    match bag.opt(name) {
        None => Ok(None),
        Some((OptVal::Word(word), span)) => Ok(Some(Expr::String {
            span,
            parts: vec![crate::Part::Lit(word.clone())],
        })),
        Some((OptVal::Expr(expr), _)) => Ok(Some(expr.clone())),
        Some((_, span)) => Err(SyntaxError::new(span, format!("{name} expects text"))),
    }
}

fn optional_expr_opt(bag: &mut Bag<'_>, name: &str) -> Result<Option<Expr>, SyntaxError> {
    match bag.opt(name) {
        None => Ok(None),
        Some((OptVal::Expr(expr), _)) => Ok(Some(expr.clone())),
        Some((OptVal::Word(word), span)) => {
            let value: i64 = word
                .parse()
                .map_err(|_| SyntaxError::new(span.clone(), format!("{name} expects a number")))?;
            Ok(Some(Expr::Int { span, value }))
        }
        Some((_, span)) => Err(SyntaxError::new(span, format!("{name} expects a number"))),
    }
}

enum ReadKind {
    Text,
    Lines,
    Json,
}

fn read_file(bag: &mut Bag<'_>, span: Span, kind: ReadKind) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let path = bag.take_expr("path", &span)?.clone();
    let into = take_into(
        bag,
        &span,
        match kind {
            ReadKind::Text => "read.text",
            ReadKind::Lines => "read.lines",
            ReadKind::Json => "read.json",
        },
    )?;
    let floats_error = floats_flag(bag)?;
    if !matches!(kind, ReadKind::Json) && floats_error {
        return Err(SyntaxError::new(span, "floats= is only valid on read.json"));
    }
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(match kind {
        ReadKind::Text => StmtKind::ReadText { path, into },
        ReadKind::Lines => StmtKind::ReadLines { path, into },
        ReadKind::Json => StmtKind::ReadJson {
            path,
            into,
            floats_error,
        },
    })
}

fn read_csv(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let path = bag.take_expr("path", &span)?.clone();
    let into = take_into(bag, &span, "read.csv")?;
    let header = match bag.opt("header") {
        None => true,
        Some((OptVal::Word(word), _)) if word == "true" => true,
        Some((OptVal::Word(word), _)) if word == "false" => false,
        Some((OptVal::Expr(Expr::Bool { value, .. }), _)) => *value,
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(opt_span, "header expects true or false"));
        }
    };
    let delimiter = match bag.opt("delimiter") {
        None => ',',
        Some((OptVal::Word(word), opt_span)) => parse_delimiter(word, opt_span)?,
        Some((OptVal::Expr(Expr::String { parts, span }), _)) => {
            parse_delimiter(&plain_string(parts, span.clone())?, span.clone())?
        }
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(
                opt_span,
                "delimiter expects one character",
            ));
        }
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::ReadCsv {
        path,
        into,
        header,
        delimiter,
    })
}

fn parse_json(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let text = bag.take_expr("text", &span)?.clone();
    let into = take_into(bag, &span, "parse.json")?;
    let floats_error = floats_flag(bag)?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::ParseJson {
        text,
        into,
        floats_error,
    })
}

fn floats_flag(bag: &mut Bag<'_>) -> Result<bool, SyntaxError> {
    match bag.opt("floats") {
        None => Ok(false),
        Some((OptVal::Word(word), _)) if word == "error" => Ok(true),
        Some((_, opt_span)) => Err(SyntaxError::new(opt_span, "floats expects error")),
    }
}

fn parse_delimiter(word: &str, span: Span) -> Result<char, SyntaxError> {
    let text = if word == "\\t" { "\t" } else { word };
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => Ok(ch),
        _ => Err(SyntaxError::new(span, "delimiter expects one character")),
    }
}

fn append_cmd(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let list = match bag.refs.first() {
        Some((name, _)) => name.clone(),
        None => {
            return Err(SyntaxError::new(span, "append expects &$variable"));
        }
    };
    bag.refs.clear();
    let value = bag.take_expr("value", &span)?.clone();
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::Append { list, value })
}

fn win_exists(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let title = bag.take_expr("title", &span)?.clone();
    let class = optional_text_opt(bag, "class")?;
    let into = take_into(bag, &span, "win.exists")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WinExists { title, class, into })
}

fn web_exists(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let selector = bag.take_expr("selector", &span)?.clone();
    let state = match bag.opt("state") {
        None => ElementState::Attached,
        Some((OptVal::Word(word), _)) if word == "visible" => ElementState::Visible,
        Some((OptVal::Word(word), _)) if word == "hidden" => ElementState::Hidden,
        Some((OptVal::Word(word), _)) if word == "attached" => ElementState::Attached,
        Some((_, opt_span)) => {
            return Err(SyntaxError::new(
                opt_span,
                "state expects visible, hidden, or attached",
            ));
        }
    };
    let timeout = named_timeout(bag, "timeout", DurationMs::from_millis(0))?;
    let into = take_into(bag, &span, "web.exists")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebExists {
        selector,
        state,
        timeout,
        into,
    })
}

fn for_cmd(bag: &mut Bag<'_>, span: Span) -> Result<LineKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let first = match bag.exprs.first() {
        Some(Expr::Var { name, .. }) => name.clone(),
        _ => {
            return Err(SyntaxError::new(span, "for expects $variable"));
        }
    };
    bag.exprs.remove(0);
    let second = if bag.exprs.len() >= 2 {
        match bag.exprs.first() {
            Some(Expr::Var { name, .. }) => {
                let name = name.clone();
                bag.exprs.remove(0);
                Some(name)
            }
            _ => {
                return Err(SyntaxError::new(span, "for expects $variable in value"));
            }
        }
    } else {
        None
    };
    let word = bag.take_word("in", &span)?;
    if word != "in" {
        return Err(SyntaxError::new(span, "for expects in"));
    }
    let iterable = bag.take_expr("list", &span)?.clone();
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(LineKind::For {
        first,
        second,
        iterable,
    })
}

fn web_tabs(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let into = take_into(bag, &span, "web.tabs")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebTabs { into })
}

fn web_tab(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let tab = if bag.words.first().is_some_and(|(word, _)| *word == "close") {
        bag.words.remove(0);
        crate::WebTab::Close
    } else if bag.words.first().is_some_and(|(word, _)| *word == "new") {
        bag.words.remove(0);
        crate::WebTab::New(bag.take_expr("url", &span)?.clone())
    } else if let Some(title) = optional_text_opt(bag, "title")? {
        crate::WebTab::Title(title)
    } else if let Some(url) = optional_text_opt(bag, "url")? {
        crate::WebTab::Url(url)
    } else if let Some(index) = optional_expr_opt(bag, "index")? {
        crate::WebTab::Index(index)
    } else if !bag.exprs.is_empty() {
        crate::WebTab::Index(bag.take_expr("index", &span)?.clone())
    } else {
        return Err(SyntaxError::new(
            span,
            "web.tab expects an index, title=, url=, new, or close",
        ));
    };
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebTab(tab))
}

fn web_frame(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    if bag.words.first().is_some_and(|(word, _)| *word == "main") {
        bag.words.remove(0);
        bag.reject_unknown_opts()?;
        bag.finish(&span)?;
        return Ok(StmtKind::WebFrame {
            main: true,
            selector: None,
        });
    }
    let selector = bag.take_expr("selector", &span)?.clone();
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebFrame {
        main: false,
        selector: Some(selector),
    })
}

fn web_dialog(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let accept = match bag.words.first().map(|(word, _)| *word) {
        Some("accept") => {
            bag.words.remove(0);
            true
        }
        Some("dismiss") => {
            bag.words.remove(0);
            false
        }
        _ => {
            return Err(SyntaxError::new(
                span,
                "web.dialog expects accept or dismiss",
            ));
        }
    };
    let prompt = optional_text_opt(bag, "prompt")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebDialog { accept, prompt })
}

fn web_upload(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let selector = bag.take_expr("selector", &span)?.clone();
    if bag.exprs.is_empty() {
        return Err(SyntaxError::new(span, "web.upload expects a file path"));
    }
    let paths = bag.exprs.drain(..).cloned().collect();
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebUpload { selector, paths })
}

fn clip_get(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let into = take_into(bag, &span, "clip.get")?;
    bag.finish(&span)?;
    Ok(StmtKind::ClipGet { into })
}

fn clip_set(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    bag.reject_unknown_opts()?;
    let text = bag.take_expr("text", &span)?.clone();
    bag.finish(&span)?;
    Ok(StmtKind::ClipSet { text })
}

fn http_cmd(bag: &mut Bag<'_>, span: Span, method: HttpMethod) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&["json"], &span)?;
    let url = bag.take_expr("url", &span)?.clone();
    let mut headers = Vec::new();
    if let Some((value, opt_span)) = bag.opt("header") {
        headers.push(text_opt(value, opt_span)?);
    }
    for (_, value, opt_span) in bag.repeated.drain(..) {
        headers.push(text_opt(value, opt_span)?);
    }
    let headers_map = optional_text_opt(bag, "headers")?;
    let query = optional_text_opt(bag, "query")?;
    let body = optional_text_opt(bag, "body")?;
    let json_body = optional_text_opt(bag, "json_body")?;
    if body.is_some() && json_body.is_some() {
        return Err(SyntaxError::new(
            span.clone(),
            "http request cannot use both body and json_body",
        ));
    }
    if !method.allows_body() && (body.is_some() || json_body.is_some()) {
        return Err(SyntaxError::new(
            span.clone(),
            format!("http.{} does not take a body", method.as_str()),
        ));
    }
    let timeout = named_timeout(bag, "timeout", DurationMs::from_millis(30_000))?;
    let follow = bool_opt(bag, "follow", true)?;
    let fail = bool_opt(bag, "fail", false)?;
    let json = bag.flag("json");
    let floats_error = http_floats_flag(bag)?;
    if floats_error && !json {
        return Err(SyntaxError::new(
            span.clone(),
            "floats= is only valid with the json flag",
        ));
    }
    let into = take_into(bag, &span, &format!("http.{}", method.as_str()))?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::Http(HttpReq {
        method,
        url,
        headers,
        headers_map,
        query,
        body,
        json_body,
        timeout,
        follow,
        json,
        floats_error,
        fail,
        into,
    }))
}

fn bool_opt(bag: &mut Bag<'_>, name: &str, default: bool) -> Result<bool, SyntaxError> {
    match bag.opt(name) {
        None => Ok(default),
        Some((OptVal::Word(word), _)) if word == "true" => Ok(true),
        Some((OptVal::Word(word), _)) if word == "false" => Ok(false),
        Some((OptVal::Expr(Expr::Bool { value, .. }), _)) => Ok(*value),
        Some((_, opt_span)) => Err(SyntaxError::new(
            opt_span,
            format!("{name} expects true or false"),
        )),
    }
}

fn http_floats_flag(bag: &mut Bag<'_>) -> Result<bool, SyntaxError> {
    match bag.opt("floats") {
        None => Ok(false),
        Some((OptVal::Word(word), _)) if word == "error" => Ok(true),
        Some((OptVal::Word(word), _)) if word == "string" => Ok(false),
        Some((_, opt_span)) => Err(SyntaxError::new(opt_span, "floats expects string or error")),
    }
}

fn web_download(bag: &mut Bag<'_>, span: Span) -> Result<StmtKind, SyntaxError> {
    bag.reject_unknown_flags(&[], &span)?;
    let dir = optional_text_opt(bag, "dir")?;
    let timeout = named_timeout(bag, "timeout", DurationMs::from_millis(60_000))?;
    let into = take_into(bag, &span, "web.download")?;
    bag.reject_unknown_opts()?;
    bag.finish(&span)?;
    Ok(StmtKind::WebDownload { dir, timeout, into })
}
