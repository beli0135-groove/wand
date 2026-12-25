#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod doctor;
mod emit;
mod render;

use std::fs;
use std::path::Path;

use clap::{Parser, Subcommand, ValueEnum};
use wand_a11y::{LiveA11y, MockA11y};
use wand_browser::{Browser, CdpBrowser, MockBrowser, find_chromium};
use wand_desktop::{
    BackendKind, DesktopInput, MockDesktop, SessionKind, SessionSnapshot, UinputDesktop,
    XTestDesktop, select_backend,
};
use wand_ir::lower;
use wand_runtime::{Env, execute};
use wand_screen::{CaptureKind, LiveScreen, MockScreen};
use wand_syntax::{expand_imports, expand_includes, format_source, parse};
use wand_window::{
    EwmhWindow, GnomeWindow, HyprlandWindow, KwinWindow, MockWindow, SwayWindow, WindowBackendKind,
    WindowSession, select_window_backend,
};

pub use doctor::{DoctorReport, diagnose};
pub use render::render_error;

#[derive(Debug, Parser)]
#[command(
    name = "wand",
    version,
    about = "Automation scripting for Linux desktops and browsers"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run a script.
    Run {
        file: std::path::PathBuf,
        /// Input backend. `auto` follows the session.
        #[arg(long, value_enum, default_value_t = BackendArg::Auto)]
        backend: BackendArg,
        /// Screen capture backend. `auto` follows the session.
        #[arg(long, value_enum, default_value_t = CaptureArg::Auto)]
        capture: CaptureArg,
        /// Print the actions and do not touch the desktop or the browser.
        #[arg(long)]
        dry_run: bool,
        /// Values available as $param[0], $param[1], and so on.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Parse and check a script.
    Check { file: std::path::PathBuf },
    /// Report the session and missing dependencies.
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Write a standalone Python script.
    Emit {
        file: std::path::PathBuf,
        /// Output path. Defaults to the script name with a `.py` suffix.
        #[arg(short, long)]
        output: Option<std::path::PathBuf>,
    },
    /// Rewrite a script in the canonical layout.
    Fmt {
        file: std::path::PathBuf,
        /// Exit non-zero when the file would change, and do not write it.
        #[arg(long)]
        check: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum BackendArg {
    Auto,
    Uinput,
    Xtest,
    Portal,
    Wlroots,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CaptureArg {
    Auto,
    Portal,
    X11,
    Grim,
}

pub fn dispatch(cli: Cli) -> Result<i32, String> {
    match cli.command {
        Command::Check { file } => {
            let (source, _) = load_checked(&file)?;
            let _ = source;
            Ok(0)
        }
        Command::Doctor { json } => {
            let report = live_report();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).map_err(|err| err.to_string())?
                );
            } else {
                print!("{}", report.text());
            }
            Ok(0)
        }
        Command::Run {
            file,
            backend,
            capture,
            dry_run,
            args,
        } => {
            if args.len() > 255 {
                return Err("too many parameters".to_owned());
            }
            run_file(&file, backend, capture, dry_run, &args)
        }
        Command::Emit { file, output } => emit_file(&file, output.as_deref()),
        Command::Fmt { file, check } => format_file(&file, check),
    }
}

fn run_file(
    file: &Path,
    backend: BackendArg,
    capture: CaptureArg,
    dry_run: bool,
    args: &[String],
) -> Result<i32, String> {
    let (source, program) = load_checked(file)?;
    let forced = match backend {
        BackendArg::Auto => None,
        BackendArg::Uinput => Some(BackendKind::Uinput),
        BackendArg::Xtest => Some(BackendKind::XTest),
        BackendArg::Portal => Some(BackendKind::Portal),
        BackendArg::Wlroots => Some(BackendKind::Wlroots),
    };
    let snapshot = SessionSnapshot::detect();
    let choice = if program.needs_desktop() && !dry_run {
        Some(
            select_backend(&snapshot, forced).map_err(|err| match err.hint {
                Some(hint) => format!("{}\n{hint}", err.message),
                None => err.message,
            })?,
        )
    } else {
        None
    };

    let env = std::env::vars().collect::<Env>();
    let script_path = file.display().to_string();
    let outcome = if dry_run || choice.is_none() {
        let mut desktop = MockDesktop::default();
        run_with_desktop(
            &source,
            &program,
            &env,
            dry_run,
            &snapshot,
            args,
            &mut desktop,
            capture,
            &script_path,
        )
    } else {
        match choice.map(|choice| choice.kind) {
            Some(BackendKind::Uinput) => {
                let mut desktop = UinputDesktop::open().map_err(|err| err.message)?;
                run_with_desktop(
                    &source,
                    &program,
                    &env,
                    dry_run,
                    &snapshot,
                    args,
                    &mut desktop,
                    capture,
                    &script_path,
                )
            }
            Some(BackendKind::XTest) => {
                let mut desktop = XTestDesktop::connect().map_err(|err| err.message)?;
                run_with_desktop(
                    &source,
                    &program,
                    &env,
                    dry_run,
                    &snapshot,
                    args,
                    &mut desktop,
                    capture,
                    &script_path,
                )
            }
            Some(BackendKind::Portal) => {
                let devices = wand_desktop::PortalDevices {
                    pointer: snapshot.portal_pointer,
                    keyboard: snapshot.portal_keyboard,
                    eis: snapshot.portal_eis,
                };
                let mut desktop =
                    wand_desktop::PortalDesktop::connect(&devices).map_err(|err| err.message)?;
                run_with_desktop(
                    &source,
                    &program,
                    &env,
                    dry_run,
                    &snapshot,
                    args,
                    &mut desktop,
                    capture,
                    &script_path,
                )
            }
            Some(BackendKind::Wlroots) => {
                let mut desktop = wand_desktop::WlrootsDesktop::from_flags(
                    snapshot.wlroots_pointer,
                    snapshot.wlroots_keyboard,
                )
                .map_err(|err| err.message)?;
                run_with_desktop(
                    &source,
                    &program,
                    &env,
                    dry_run,
                    &snapshot,
                    args,
                    &mut desktop,
                    capture,
                    &script_path,
                )
            }
            None => return Err("internal: desktop backend was not chosen".to_owned()),
        }
    }
    .map_err(|err| render_error(&file.display().to_string(), &source, err.span, &err.message))?;
    for line in &outcome.logs {
        println!("{line}");
    }
    if dry_run {
        for line in &outcome.trace {
            println!("{line}");
        }
    }
    Ok(outcome.code)
}

#[allow(clippy::too_many_arguments)]
fn run_with_desktop(
    source: &str,
    program: &wand_ir::Program,
    env: &Env,
    dry_run: bool,
    snapshot: &SessionSnapshot,
    args: &[String],
    desktop: &mut impl DesktopInput,
    capture: CaptureArg,
    file: &str,
) -> Result<wand_runtime::Outcome, wand_runtime::RuntimeError> {
    if program.needs_browser() && !dry_run {
        let mut browser = CdpBrowser::default();
        run_with_browser(
            source,
            program,
            env,
            dry_run,
            snapshot,
            args,
            desktop,
            &mut browser,
            capture,
            file,
        )
    } else {
        let mut browser = MockBrowser::default();
        run_with_browser(
            source,
            program,
            env,
            dry_run,
            snapshot,
            args,
            desktop,
            &mut browser,
            capture,
            file,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn run_with_browser(
    source: &str,
    program: &wand_ir::Program,
    env: &Env,
    dry_run: bool,
    snapshot: &SessionSnapshot,
    args: &[String],
    desktop: &mut impl DesktopInput,
    browser: &mut impl Browser,
    capture: CaptureArg,
    file: &str,
) -> Result<wand_runtime::Outcome, wand_runtime::RuntimeError> {
    if program.needs_screen() && !dry_run {
        let mut screen = LiveScreen::open(capture_kind(capture))
            .map_err(|err| wand_runtime::RuntimeError::new(0..0, err.message))?;
        run_with_screen(
            source,
            program,
            env,
            dry_run,
            snapshot,
            args,
            desktop,
            browser,
            &mut screen,
            file,
        )
    } else {
        let mut screen = MockScreen::default();
        run_with_screen(
            source,
            program,
            env,
            dry_run,
            snapshot,
            args,
            desktop,
            browser,
            &mut screen,
            file,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn run_with_a11y(
    source: &str,
    program: &wand_ir::Program,
    env: &Env,
    dry_run: bool,
    snapshot: &SessionSnapshot,
    args: &[String],
    desktop: &mut impl DesktopInput,
    browser: &mut impl Browser,
    screen: &mut impl wand_screen::ScreenCapture,
    file: &str,
) -> Result<wand_runtime::Outcome, wand_runtime::RuntimeError> {
    if program.needs_a11y() && !dry_run {
        let mut a11y = block_on(async {
            LiveA11y::connect()
                .await
                .map_err(|err| wand_runtime::RuntimeError::new(0..0, err.message))
        })?;
        run_with_windows(
            source, program, env, dry_run, snapshot, args, desktop, browser, screen, &mut a11y,
            file,
        )
    } else {
        let mut a11y = MockA11y::default();
        run_with_windows(
            source, program, env, dry_run, snapshot, args, desktop, browser, screen, &mut a11y,
            file,
        )
    }
}

fn capture_kind(capture: CaptureArg) -> CaptureKind {
    match capture {
        CaptureArg::Auto => CaptureKind::Auto,
        CaptureArg::Portal => CaptureKind::Portal,
        CaptureArg::X11 => CaptureKind::X11,
        CaptureArg::Grim => CaptureKind::Grim,
    }
}

#[allow(clippy::too_many_arguments)]
fn run_with_screen(
    source: &str,
    program: &wand_ir::Program,
    env: &Env,
    dry_run: bool,
    snapshot: &SessionSnapshot,
    args: &[String],
    desktop: &mut impl DesktopInput,
    browser: &mut impl Browser,
    screen: &mut impl wand_screen::ScreenCapture,
    file: &str,
) -> Result<wand_runtime::Outcome, wand_runtime::RuntimeError> {
    run_with_a11y(
        source, program, env, dry_run, snapshot, args, desktop, browser, screen, file,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_with_windows(
    source: &str,
    program: &wand_ir::Program,
    env: &Env,
    dry_run: bool,
    snapshot: &SessionSnapshot,
    args: &[String],
    desktop: &mut impl DesktopInput,
    browser: &mut impl Browser,
    screen: &mut impl wand_screen::ScreenCapture,
    a11y: &mut impl wand_a11y::A11yControl,
    file: &str,
) -> Result<wand_runtime::Outcome, wand_runtime::RuntimeError> {
    if program.needs_windows() && !dry_run {
        let kind = select_window_backend(&window_session(snapshot))
            .map_err(|err| wand_runtime::RuntimeError::new(0..0, err.message))?;
        match kind {
            WindowBackendKind::Kwin => {
                let mut windows = block_on(async {
                    KwinWindow::connect()
                        .await
                        .map_err(|err| wand_runtime::RuntimeError::new(0..0, err.message))
                })?;
                block_on(execute(
                    source,
                    program,
                    env,
                    dry_run,
                    desktop,
                    browser,
                    &mut windows,
                    screen,
                    a11y,
                    args,
                    &mut std::io::stdin().lock(),
                    file,
                ))
            }
            WindowBackendKind::Ewmh => {
                let mut windows = EwmhWindow::connect()
                    .map_err(|err| wand_runtime::RuntimeError::new(0..0, err.message))?;
                block_on(execute(
                    source,
                    program,
                    env,
                    dry_run,
                    desktop,
                    browser,
                    &mut windows,
                    screen,
                    a11y,
                    args,
                    &mut std::io::stdin().lock(),
                    file,
                ))
            }
            WindowBackendKind::Gnome => {
                let mut windows = GnomeWindow::connect();
                block_on(execute(
                    source,
                    program,
                    env,
                    dry_run,
                    desktop,
                    browser,
                    &mut windows,
                    screen,
                    a11y,
                    args,
                    &mut std::io::stdin().lock(),
                    file,
                ))
            }
            WindowBackendKind::Sway => {
                let mut windows = SwayWindow::connect();
                block_on(execute(
                    source,
                    program,
                    env,
                    dry_run,
                    desktop,
                    browser,
                    &mut windows,
                    screen,
                    a11y,
                    args,
                    &mut std::io::stdin().lock(),
                    file,
                ))
            }
            WindowBackendKind::Hyprland => {
                let mut windows = HyprlandWindow::connect();
                block_on(execute(
                    source,
                    program,
                    env,
                    dry_run,
                    desktop,
                    browser,
                    &mut windows,
                    screen,
                    a11y,
                    args,
                    &mut std::io::stdin().lock(),
                    file,
                ))
            }
        }
    } else {
        let mut windows = MockWindow::default();
        block_on(execute(
            source,
            program,
            env,
            dry_run,
            desktop,
            browser,
            &mut windows,
            screen,
            a11y,
            args,
            &mut std::io::stdin().lock(),
            file,
        ))
    }
}

fn window_session(snapshot: &SessionSnapshot) -> WindowSession {
    let kind = snapshot.session_kind();
    WindowSession {
        wayland: kind == SessionKind::Wayland,
        x11: kind == SessionKind::X11,
        desktop: snapshot.desktop_name().to_owned(),
    }
}

fn format_file(file: &Path, check: bool) -> Result<i32, String> {
    let source = fs::read_to_string(file).map_err(|err| format!("{}: {err}", file.display()))?;
    let name = file.display().to_string();
    let formatted =
        format_source(&source).map_err(|errors| render_errors(&name, &source, &errors))?;
    if check {
        if formatted != source {
            eprintln!("{name} would be reformatted");
            return Ok(1);
        }
        return Ok(0);
    }
    if formatted != source {
        fs::write(file, formatted).map_err(|err| format!("{}: {err}", file.display()))?;
    }
    Ok(0)
}

fn emit_file(file: &Path, output: Option<&Path>) -> Result<i32, String> {
    let (source, _) = load_checked(file)?;
    let output = match output {
        Some(path) => path.to_path_buf(),
        None => file.with_extension("py"),
    };
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "unknown".to_owned());
    emit::write_python_file(&source, &desktop, &output, &file.display().to_string())?;
    Ok(0)
}

fn load_checked(file: &Path) -> Result<(String, wand_ir::Program), String> {
    let raw = fs::read_to_string(file).map_err(|err| format!("{}: {err}", file.display()))?;
    let included = match expand_includes(&raw, file) {
        Ok(source) => source,
        Err(err) => return Err(render_errors(&err.name, &err.source, &err.errors)),
    };
    let (name, source) = match expand_imports(&included, file) {
        Ok(source) => (file.display().to_string(), source),
        Err(err) => return Err(render_errors(&err.name, &err.source, &err.errors)),
    };
    let script = parse(&source).map_err(|errors| render_errors(&name, &source, &errors))?;
    let program =
        lower(&script).map_err(|err| render_error(&name, &source, err.span, &err.message))?;
    Ok((source, program))
}

fn render_errors(name: &str, source: &str, errors: &[wand_syntax::SyntaxError]) -> String {
    errors
        .iter()
        .map(|err| render_error(name, source, err.span.clone(), &err.message))
        .collect::<Vec<_>>()
        .join("\n")
}

fn live_report() -> DoctorReport {
    let os_release = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let browser = find_chromium().map(|path| path.display().to_string());
    diagnose(&os_release, &SessionSnapshot::detect(), browser)
}

fn block_on<T>(
    future: impl std::future::Future<Output = Result<T, wand_runtime::RuntimeError>>,
) -> Result<T, wand_runtime::RuntimeError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| wand_runtime::RuntimeError::new(0..0, err.to_string()))?;
    runtime.block_on(future)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_accepts_255_arguments_and_rejects_one_more() {
        let mut command = vec!["wand", "run", "missing.wand"];
        let mut accepted = Vec::new();
        for index in 0..255 {
            accepted.push(index.to_string());
        }
        command.extend(accepted.iter().map(String::as_str));
        let err = dispatch(Cli::try_parse_from(&command).unwrap()).unwrap_err();
        assert!(!err.contains("too many parameters"), "{err}");
        command.push("256");
        let err = dispatch(Cli::try_parse_from(&command).unwrap()).unwrap_err();
        assert!(err.contains("too many parameters"), "{err}");
    }

    #[test]
    fn unknown_backend_fails_to_parse() {
        let result = Cli::try_parse_from(["wand", "run", "a.wand", "--backend", "nope"]);
        assert!(result.is_err());
        let portal = Cli::try_parse_from(["wand", "run", "a.wand", "--backend", "portal"]);
        assert!(portal.is_ok());
        let capture = Cli::try_parse_from(["wand", "run", "a.wand", "--capture", "grim"]);
        assert!(capture.is_ok());
        let bad = Cli::try_parse_from(["wand", "run", "a.wand", "--capture", "nope"]);
        assert!(bad.is_err());
    }

    #[test]
    fn source_pkgbuild_compiles_and_the_release_pkgbuild_packages_a_binary() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let source = fs::read_to_string(root.join("packaging/aur/PKGBUILD")).unwrap();
        let release = fs::read_to_string(root.join("packaging/arch/PKGBUILD")).unwrap();
        assert!(source.contains("pkgname=wand"));
        assert!(source.contains("depends=('glibc' 'gcc-libs' 'libxkbcommon')"));
        assert!(source.contains("'chromium: web.* browser automation commands'"));
        assert!(source.contains("options=('!lto' '!debug')"));
        assert!(source.contains("cargo fetch --locked"));
        assert!(source.contains("cargo build --frozen --release -p wand-cli"));
        assert!(source.contains("cargo test --frozen --workspace"));
        assert!(release.contains("install -Dm755 wand"));
        assert!(!release.contains("cargo build"));
        assert_ne!(source, release);
    }

    #[test]
    fn emit_reports_a_missing_file() {
        let err = emit_file(Path::new("/no/such/wand-script.wand"), None).unwrap_err();
        assert!(err.contains("wand-script.wand"));
    }
}
