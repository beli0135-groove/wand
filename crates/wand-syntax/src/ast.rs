use crate::Span;

/// A duration that has already been converted to milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DurationMs(u64);

impl DurationMs {
    pub const fn from_millis(ms: u64) -> Self {
        Self(ms)
    }

    pub const fn as_millis(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadWait {
    Load,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementState {
    Visible,
    Hidden,
    Attached,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectBy {
    Value,
    Label,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Lit(String),
    Var { span: Span, name: String },
    Env { span: Span, name: String },
    Group(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    String {
        span: Span,
        parts: Vec<Part>,
    },
    Int {
        span: Span,
        value: i64,
    },
    Bool {
        span: Span,
        value: bool,
    },
    Var {
        span: Span,
        name: String,
    },
    Env {
        span: Span,
        name: String,
    },
    List {
        span: Span,
        items: Vec<Expr>,
    },
    Map {
        span: Span,
        entries: Vec<(String, Expr)>,
    },
    Now {
        span: Span,
    },
    Field {
        span: Span,
        base: Box<Expr>,
        field: String,
    },
    Index {
        span: Span,
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Unary {
        span: Span,
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        span: Span,
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Null {
        span: Span,
    },
    Call {
        span: Span,
        name: String,
        args: Vec<Expr>,
    },
    Builtin {
        span: Span,
        name: String,
        args: Vec<Expr>,
    },
    Param {
        span: Span,
        index: u16,
    },
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Self::String { span, .. }
            | Self::Int { span, .. }
            | Self::Bool { span, .. }
            | Self::Var { span, .. }
            | Self::Env { span, .. }
            | Self::List { span, .. }
            | Self::Map { span, .. }
            | Self::Now { span }
            | Self::Field { span, .. }
            | Self::Index { span, .. }
            | Self::Unary { span, .. }
            | Self::Binary { span, .. }
            | Self::Null { span }
            | Self::Call { span, .. }
            | Self::Builtin { span, .. }
            | Self::Param { span, .. } => span.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub by_ref: bool,
    pub optional: bool,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeExpr {
    Lit(i32),
    Var { span: Span, name: String },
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardMode {
    Refocus,
    Pause,
    Fail,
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
    pub json: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebTab {
    Index(Expr),
    Title(Expr),
    Url(Expr),
    New(Expr),
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebMove {
    pub selector: Expr,
    pub human: bool,
    pub offset: Option<(Expr, Expr)>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
}

impl HttpMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Post => "post",
            Self::Put => "put",
            Self::Patch => "patch",
            Self::Delete => "delete",
            Self::Head => "head",
        }
    }

    pub fn allows_body(self) -> bool {
        matches!(self, Self::Post | Self::Put | Self::Patch | Self::Delete)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpReq {
    pub method: HttpMethod,
    pub url: Expr,
    pub headers: Vec<Expr>,
    pub headers_map: Option<Expr>,
    pub query: Option<Expr>,
    pub body: Option<Expr>,
    pub json_body: Option<Expr>,
    pub timeout: DurationMs,
    pub follow: bool,
    pub json: bool,
    pub floats_error: bool,
    pub fail: bool,
    pub into: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StmtKind {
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
    Import {
        path: String,
    },
    Fn {
        name: String,
        params: Vec<Param>,
        body: Vec<Stmt>,
        end_leading: Vec<String>,
        end_trailing: Option<String>,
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
    WebTabs {
        into: String,
    },
    WebTab(WebTab),
    WebFrame {
        main: bool,
        selector: Option<Expr>,
    },
    WebDialog {
        accept: bool,
        prompt: Option<Expr>,
    },
    WebUpload {
        selector: Expr,
        paths: Vec<Expr>,
    },
    WebDownload {
        dir: Option<Expr>,
        timeout: DurationMs,
        into: String,
    },
    MouseMove(MouseMove),
    MouseDrag(MouseDrag),
    MouseScroll(MouseScroll),
    MouseClick(MouseClick),
    MouseDown(MouseButton),
    MouseUp(MouseButton),
    Shell {
        lines: Vec<Vec<Part>>,
        into: Option<String>,
        status: Option<String>,
        end_trailing: Option<String>,
    },
    ReadText {
        path: Expr,
        into: String,
    },
    ReadLines {
        path: Expr,
        into: String,
    },
    ReadJson {
        path: Expr,
        into: String,
        floats_error: bool,
    },
    ReadCsv {
        path: Expr,
        into: String,
        header: bool,
        delimiter: char,
    },
    ParseJson {
        text: Expr,
        into: String,
        floats_error: bool,
    },
    Append {
        list: String,
        value: Expr,
    },
    WinExists {
        title: Expr,
        class: Option<Expr>,
        into: String,
    },
    WebExists {
        selector: Expr,
        state: ElementState,
        timeout: DurationMs,
        into: String,
    },
    For {
        first: String,
        second: Option<String>,
        iterable: Expr,
        body: Vec<Stmt>,
        end_leading: Vec<String>,
        end_trailing: Option<String>,
    },
    Try {
        body: Vec<Stmt>,
        else_body: Vec<Stmt>,
        else_leading: Vec<String>,
        else_trailing: Option<String>,
        end_leading: Vec<String>,
        end_trailing: Option<String>,
    },
    KbType(KbType),
    Http(HttpReq),
    ClipGet {
        into: String,
    },
    ClipSet {
        text: Expr,
    },
    ClipClear,
    KbKey {
        key: String,
    },
    KbHotkey {
        combo: String,
    },
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
        else_leading: Vec<String>,
        else_trailing: Option<String>,
        end_leading: Vec<String>,
        end_trailing: Option<String>,
    },
    RepeatCount {
        count: Expr,
        index: Option<String>,
        body: Vec<Stmt>,
        end_leading: Vec<String>,
        end_trailing: Option<String>,
    },
    RepeatWhile {
        cond: Expr,
        body: Vec<Stmt>,
        end_leading: Vec<String>,
        end_trailing: Option<String>,
    },
    Break,
    Include {
        path: String,
    },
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
    WinMove {
        target: Expr,
        x: Expr,
        y: Expr,
    },
    WinResize {
        target: Expr,
        w: Expr,
        h: Expr,
    },
    WinMaximize {
        target: Expr,
        on: bool,
    },
    WinWorkspace {
        target: Expr,
        workspace: Expr,
    },
    ScreenShot {
        path: Expr,
        region: Option<(Expr, Expr, Expr, Expr)>,
    },
    ScreenPixel {
        x: Expr,
        y: Expr,
        into: String,
    },
    ScreenFind {
        path: Expr,
        region: Option<(Expr, Expr, Expr, Expr)>,
        threshold: i32,
        timeout: DurationMs,
        exact: bool,
        into: String,
    },
    UiFind {
        name: Expr,
        role: Option<Expr>,
        app: Option<Expr>,
        index: Option<Expr>,
        exact: bool,
        into: String,
    },
    UiExists {
        name: Expr,
        role: Option<Expr>,
        app: Option<Expr>,
        index: Option<Expr>,
        exact: bool,
        into: String,
    },
    UiWait {
        name: Expr,
        role: Option<Expr>,
        app: Option<Expr>,
        index: Option<Expr>,
        exact: bool,
        timeout: DurationMs,
        into: String,
    },
    UiClick {
        target: Expr,
        role: Option<Expr>,
        app: Option<Expr>,
        index: Option<Expr>,
        exact: bool,
        via: UiVia,
    },
    UiType {
        name: Expr,
        text: Expr,
        role: Option<Expr>,
        app: Option<Expr>,
        index: Option<Expr>,
        exact: bool,
    },
    UiRead {
        name: Expr,
        role: Option<Expr>,
        app: Option<Expr>,
        index: Option<Expr>,
        exact: bool,
        into: String,
    },
    UiList {
        app: Option<Expr>,
        into: String,
    },
    WinGuard(WinGuard),
    WinGuardOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiVia {
    Auto,
    Action,
    Mouse,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stmt {
    pub span: Span,
    pub leading: Vec<String>,
    pub trailing: Option<String>,
    pub kind: StmtKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub stmts: Vec<Stmt>,
    /// Comment and blank lines after the last statement.
    pub trailing: Vec<String>,
}
