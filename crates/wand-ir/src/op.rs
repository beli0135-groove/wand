use wand_syntax::{BinOp, Button, DurationMs, ElementState, LoadWait, SelectBy, Span, UnaryOp};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Lit(String),
    Var(String),
    Env(String),
    Group(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    String(Vec<Part>),
    Int(i64),
    Bool(bool),
    Var(String),
    Env(String),
    List(Vec<Expr>),
    Map(Vec<(String, Expr)>),
    Now,
    Field {
        base: Box<Expr>,
        field: String,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Null,
    Call {
        name: String,
        args: Vec<Expr>,
    },
    Param(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeExpr {
    Lit(i32),
    Var(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebOpen {
    pub browser: String,
    pub headless: bool,
    pub profile: Option<Expr>,
    pub attach: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebGoto {
    pub url: Expr,
    pub wait: LoadWait,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebClick {
    pub selector: Expr,
    pub button: Button,
    pub count: u8,
    pub timeout: DurationMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebFill {
    pub selector: Expr,
    pub text: Expr,
    pub secret: bool,
    pub timeout: DurationMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebWait {
    pub selector: Expr,
    pub state: ElementState,
    pub timeout: DurationMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebRead {
    pub selector: Expr,
    pub attr: Option<String>,
    pub into: String,
    pub timeout: DurationMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSelect {
    pub selector: Expr,
    pub value: Expr,
    pub by: SelectBy,
    pub timeout: DurationMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseMove {
    pub x: Expr,
    pub y: Expr,
    pub relative: bool,
    pub human: bool,
    pub dur: DurationMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseDrag {
    pub x1: Expr,
    pub y1: Expr,
    pub x2: Expr,
    pub y2: Expr,
    pub dur: DurationMs,
    pub human: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseScroll {
    pub dy: Expr,
    pub dx: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebType {
    pub selector: Expr,
    pub text: Expr,
    pub delay: DurationMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebPress {
    pub key: String,
    pub selector: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebScreenshot {
    pub path: Expr,
    pub selector: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebEval {
    pub source: Expr,
    pub into: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebMove {
    pub selector: Expr,
    pub human: bool,
    pub offset: Option<(Expr, Expr)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardMode {
    Refocus,
    Pause,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinGuard {
    pub target: Expr,
    pub mode: GuardMode,
    pub timeout: DurationMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseClick {
    pub at: Option<(Expr, Expr)>,
    pub button: Button,
    pub count: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseButton {
    pub button: Button,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KbType {
    pub text: Expr,
    pub delay: DurationMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpKind {
    Assign {
        name: String,
        expr: Expr,
    },
    Sleep {
        dur: DurationMs,
    },
    Log {
        expr: Expr,
        file: Option<Expr>,
    },
    Print {
        expr: Expr,
    },
    Input {
        prompt: Expr,
        into: String,
    },
    Printf {
        format: Expr,
        args: Vec<Expr>,
    },
    Local {
        name: String,
        expr: Option<Expr>,
    },
    Return {
        expr: Expr,
    },
    Call {
        name: String,
        args: Vec<Expr>,
    },
    Exit {
        code: CodeExpr,
    },
    WebOpen(WebOpen),
    WebClose,
    WebGoto(WebGoto),
    WebClick(WebClick),
    WebFill(WebFill),
    WebWait(WebWait),
    WebRead(WebRead),
    WebSelect(WebSelect),
    WebType(WebType),
    WebPress(WebPress),
    WebScreenshot(WebScreenshot),
    WebEval(WebEval),
    WebMove(WebMove),
    WebBringToFront,
    MouseMove(MouseMove),
    MouseDrag(MouseDrag),
    MouseScroll(MouseScroll),
    MouseClick(MouseClick),
    MouseDown(MouseButton),
    MouseUp(MouseButton),
    Shell {
        lines: Vec<Vec<Part>>,
    },
    KbType(KbType),
    KbKey {
        key: String,
    },
    KbHotkey {
        combo: String,
    },
    If {
        cond: Expr,
        then_body: Vec<Op>,
        else_body: Vec<Op>,
    },
    RepeatCount {
        count: Expr,
        index: Option<String>,
        body: Vec<Op>,
    },
    RepeatWhile {
        cond: Expr,
        body: Vec<Op>,
    },
    Break,
    Assert {
        cond: Expr,
        message: Option<Expr>,
    },
    SaveText {
        path: Expr,
        text: Expr,
        append: bool,
    },
    SaveCsv {
        path: Expr,
        row: Expr,
        header: Option<Expr>,
        append: bool,
    },
    SaveJson {
        path: Expr,
        value: Expr,
        append: bool,
    },
    WinFind {
        title: Expr,
        class: Option<Expr>,
        pid: Option<Expr>,
        into: String,
    },
    WinActivate {
        target: Expr,
        timeout: DurationMs,
    },
    WinWait {
        title: Expr,
        class: Option<Expr>,
        timeout: DurationMs,
        into: Option<String>,
    },
    WinActive {
        into: String,
    },
    WinList {
        into: Option<String>,
    },
    WinClose {
        target: Expr,
    },
    WinMinimize {
        target: Expr,
    },
    WinGuard(WinGuard),
    WinGuardOff,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Op {
    pub span: Span,
    pub kind: OpKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub by_ref: bool,
    pub optional: bool,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub span: Span,
    pub name: String,
    pub params: Vec<Param>,
    pub body: Vec<Op>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub ops: Vec<Op>,
    pub functions: Vec<Function>,
}

impl Program {
    fn any(&self, pred: impl Fn(&OpKind) -> bool + Copy) -> bool {
        ops_any(&self.ops, pred) || self.functions.iter().any(|func| ops_any(&func.body, pred))
    }

    pub fn needs_desktop(&self) -> bool {
        self.any(|kind| {
            matches!(
                kind,
                OpKind::MouseMove(_)
                    | OpKind::MouseDrag(_)
                    | OpKind::MouseScroll(_)
                    | OpKind::MouseClick(_)
                    | OpKind::MouseDown(_)
                    | OpKind::MouseUp(_)
                    | OpKind::KbType(_)
                    | OpKind::KbKey { .. }
                    | OpKind::KbHotkey { .. }
            )
        })
    }

    pub fn needs_browser(&self) -> bool {
        self.any(|kind| {
            matches!(
                kind,
                OpKind::WebOpen(_)
                    | OpKind::WebClose
                    | OpKind::WebGoto(_)
                    | OpKind::WebClick(_)
                    | OpKind::WebFill(_)
                    | OpKind::WebWait(_)
                    | OpKind::WebRead(_)
                    | OpKind::WebSelect(_)
                    | OpKind::WebType(_)
                    | OpKind::WebPress(_)
                    | OpKind::WebScreenshot(_)
                    | OpKind::WebEval(_)
                    | OpKind::WebMove(_)
                    | OpKind::WebBringToFront
            )
        })
    }

    pub fn needs_windows(&self) -> bool {
        self.any(|kind| {
            matches!(
                kind,
                OpKind::WinFind { .. }
                    | OpKind::WinActivate { .. }
                    | OpKind::WinWait { .. }
                    | OpKind::WinActive { .. }
                    | OpKind::WinList { .. }
                    | OpKind::WinClose { .. }
                    | OpKind::WinMinimize { .. }
                    | OpKind::WinGuard(_)
                    | OpKind::WinGuardOff
            )
        })
    }
}

fn ops_any(ops: &[Op], pred: impl Fn(&OpKind) -> bool + Copy) -> bool {
    ops.iter().any(|op| match &op.kind {
        OpKind::If {
            then_body,
            else_body,
            ..
        } => pred(&op.kind) || ops_any(then_body, pred) || ops_any(else_body, pred),
        OpKind::RepeatCount { body, .. } | OpKind::RepeatWhile { body, .. } => {
            pred(&op.kind) || ops_any(body, pred)
        }
        other => pred(other),
    })
}
