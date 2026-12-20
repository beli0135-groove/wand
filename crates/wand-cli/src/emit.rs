use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use wand_ir::lower;
use wand_syntax::{Button, Expr, Part, Stmt, StmtKind, parse};

pub fn emit_python(source: &str, desktop: &str) -> Result<String, String> {
    let script = parse(source).map_err(|errors| {
        errors
            .into_iter()
            .map(|err| err.message)
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    lower(&script).map_err(|err| err.message)?;
    let mut used = BTreeSet::new();
    let mut body = String::new();
    for stmt in &script.stmts {
        push_stmt(&mut body, &mut used, stmt, 0);
    }
    Ok(render(desktop, &used, &body))
}

pub fn write_python(source: &str, desktop: &str, output: &Path) -> Result<(), String> {
    let text = emit_python(source, desktop)?;
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| {
            format!(
                "could not create output directory {}: {err}",
                parent.display()
            )
        })?;
    }
    fs::write(output, text).map_err(|err| format!("could not write {}: {err}", output.display()))
}

fn render(desktop: &str, used: &BTreeSet<&str>, body: &str) -> String {
    let tool = window_tool(desktop);
    let mut out = String::from("import os\nimport subprocess\n");
    if used.iter().any(|name| name.starts_with("web_")) {
        out.push_str("from playwright.sync_api import sync_playwright\n");
        out.push_str("page = None\n_play = None\n");
    }
    for name in used {
        out.push_str(&helper(name, tool));
    }
    out.push('\n');
    out.push_str(body);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn window_tool(desktop: &str) -> &'static str {
    let desktop = desktop.to_ascii_lowercase();
    let named = |needle: &str| desktop.split(':').any(|part| part == needle);
    if named("kde") {
        "kdotool"
    } else if named("gnome") {
        "gdbus"
    } else if named("sway") {
        "swaymsg"
    } else if named("hyprland") {
        "hyprctl"
    } else {
        "wmctrl"
    }
}

fn helper(name: &str, tool: &str) -> String {
    match name {
        "web_open" => "def web_open(headless=True):\n    global page, _play\n    _play = sync_playwright().start()\n    page = _play.chromium.launch(headless=headless).new_page()\n".to_owned(),
        "web_close" => "def web_close():\n    global page, _play\n    if page is not None:\n        page.context.browser.close()\n    if _play is not None:\n        _play.stop()\n".to_owned(),
        "web_goto" => "def web_goto(url):\n    page.goto(url)\n".to_owned(),
        "web_click" => "def web_click(selector):\n    page.click(selector)\n".to_owned(),
        "web_fill" => "def web_fill(selector, text):\n    page.fill(selector, text)\n".to_owned(),
        "web_type" => "def web_type(selector, text):\n    page.click(selector)\n    for ch in text:\n        page.keyboard.type(ch)\n".to_owned(),
        "web_press" => "def web_press(key):\n    page.keyboard.press(key)\n".to_owned(),
        "web_screenshot" => "def web_screenshot(path, selector=None):\n    if selector:\n        page.locator(selector).screenshot(path=path)\n    else:\n        page.screenshot(path=path)\n".to_owned(),
        "web_eval" => "def web_eval(source):\n    return page.evaluate(source)\n".to_owned(),
        "web_move" => "def web_move(selector, human=False):\n    box = page.locator(selector).bounding_box()\n    points = [(box['x'], box['y'])]\n    if human:\n        points = [(round(box['x'] * step / 8), round(box['y'] * step / 8)) for step in range(9)]\n    for x, y in points:\n        page.mouse.move(x, y)\n".to_owned(),
        "web_front" => "def web_bring_to_front():\n    page.bring_to_front()\n".to_owned(),
        "mouse_move" => "def mouse_move(x, y, human=False):\n    points = [(x, y)]\n    if human:\n        points = [(round(x * step / 8), round(y * step / 8)) for step in range(9)]\n    for px, py in points:\n        subprocess.run(['xdotool', 'mousemove', str(px), str(py)], check=False)\n".to_owned(),
        "mouse_click" => "def mouse_click():\n    subprocess.run(['xdotool', 'click', '1'], check=False)\n".to_owned(),
        "mouse_down" => "def mouse_down(button):\n    code = {'left': '1', 'middle': '2', 'right': '3'}[button]\n    subprocess.run(['xdotool', 'mousedown', code], check=False)\n".to_owned(),
        "mouse_up" => "def mouse_up(button):\n    code = {'left': '1', 'middle': '2', 'right': '3'}[button]\n    subprocess.run(['xdotool', 'mouseup', code], check=False)\n".to_owned(),
        "mouse_drag" => "def mouse_drag(x1, y1, x2, y2, human=False):\n    mouse_move(x1, y1)\n    subprocess.run(['xdotool', 'mousedown', '1'], check=False)\n    mouse_move(x2, y2, human)\n    subprocess.run(['xdotool', 'mouseup', '1'], check=False)\n".to_owned(),
        "mouse_scroll" => "def mouse_scroll(dy, dx=0):\n    subprocess.run(['xdotool', 'click', '--repeat', str(abs(dy)), '5' if dy > 0 else '4'], check=False)\n".to_owned(),
        "kb_type" => "def kb_type(text):\n    subprocess.run(['xdotool', 'type', '--', text], check=False)\n".to_owned(),
        "kb_key" => "def kb_key(key):\n    subprocess.run(['xdotool', 'key', key], check=False)\n".to_owned(),
        "win_activate" => format!("def win_activate(title):\n    subprocess.run(['{tool}', 'search', title], check=False)\n"),
        "win_close" => format!("def win_close(title):\n    subprocess.run(['{tool}', 'close', title], check=False)\n"),
        "win_minimize" => format!("def win_minimize(title):\n    subprocess.run(['{tool}', 'minimize', title], check=False)\n"),
        "shell_quote" => "def shell_quote(value):\n    if value is None:\n        text = 'null'\n    elif value is True:\n        text = 'true'\n    elif value is False:\n        text = 'false'\n    else:\n        text = str(value)\n    shell = os.environ['SHELL']\n    if shell.endswith('fish'):\n        return \"'\" + text.replace('\\\\', '\\\\\\\\').replace(\"'\", \"\\\\'\") + \"'\"\n    return \"'\" + text.replace(\"'\", \"'\\\\''\") + \"'\"\n".to_owned(),
        _ => String::new(),
    }
}

fn push_stmt(out: &mut String, used: &mut BTreeSet<&'static str>, stmt: &Stmt, indent: usize) {
    let pad = "    ".repeat(indent);
    match &stmt.kind {
        StmtKind::WebOpen(_) => {
            used.insert("web_open");
            out.push_str(&pad);
            out.push_str("web_open()\n");
        }
        StmtKind::WebClose => {
            used.insert("web_close");
            out.push_str(&pad);
            out.push_str("web_close()\n");
        }
        StmtKind::WebGoto(goto) => {
            used.insert("web_goto");
            out.push_str(&format!("{pad}web_goto({})\n", py_expr(&goto.url, false)));
        }
        StmtKind::WebClick(click) => {
            used.insert("web_click");
            out.push_str(&format!(
                "{pad}web_click({})\n",
                py_expr(&click.selector, false)
            ));
        }
        StmtKind::WebFill(fill) => {
            used.insert("web_fill");
            out.push_str(&format!(
                "{pad}web_fill({}, {})\n",
                py_expr(&fill.selector, false),
                py_expr(&fill.text, fill.secret)
            ));
        }
        StmtKind::WebType(typed) => {
            used.insert("web_type");
            out.push_str(&format!(
                "{pad}web_type({}, {})\n",
                py_expr(&typed.selector, false),
                py_expr(&typed.text, false)
            ));
        }
        StmtKind::WebPress(press) => {
            used.insert("web_press");
            out.push_str(&format!("{pad}web_press({})\n", py_quote(&press.key)));
        }
        StmtKind::WebScreenshot(shot) => {
            used.insert("web_screenshot");
            out.push_str(&format!(
                "{pad}web_screenshot({})\n",
                py_expr(&shot.path, false)
            ));
        }
        StmtKind::WebEval(eval) => {
            used.insert("web_eval");
            let call = format!("web_eval({})", py_expr(&eval.source, false));
            out.push_str(&pad);
            if let Some(name) = &eval.into {
                out.push_str(name);
                out.push_str(" = ");
            }
            out.push_str(&call);
            out.push('\n');
        }
        StmtKind::WebMove(mv) => {
            used.insert("web_move");
            out.push_str(&format!(
                "{pad}web_move({}, human={})\n",
                py_expr(&mv.selector, false),
                if mv.human { "True" } else { "False" }
            ));
        }
        StmtKind::WebBringToFront => {
            used.insert("web_front");
            out.push_str(&pad);
            out.push_str("web_bring_to_front()\n");
        }
        StmtKind::MouseMove(mv) => {
            used.insert("mouse_move");
            out.push_str(&format!(
                "{pad}mouse_move({}, {}, human={})\n",
                py_expr(&mv.x, false),
                py_expr(&mv.y, false),
                if mv.human { "True" } else { "False" }
            ));
        }
        StmtKind::MouseDrag(drag) => {
            used.insert("mouse_drag");
            used.insert("mouse_move");
            out.push_str(&format!(
                "{pad}mouse_drag({}, {}, {}, {}, human={})\n",
                py_expr(&drag.x1, false),
                py_expr(&drag.y1, false),
                py_expr(&drag.x2, false),
                py_expr(&drag.y2, false),
                if drag.human { "True" } else { "False" }
            ));
        }
        StmtKind::MouseScroll(scroll) => {
            used.insert("mouse_scroll");
            let dx = match &scroll.dx {
                Some(dx) => py_expr(dx, false),
                None => "0".to_owned(),
            };
            out.push_str(&format!(
                "{pad}mouse_scroll({}, {})\n",
                py_expr(&scroll.dy, false),
                dx
            ));
        }
        StmtKind::MouseClick(_) => {
            used.insert("mouse_click");
            out.push_str(&pad);
            out.push_str("mouse_click()\n");
        }
        StmtKind::MouseDown(hold) => {
            used.insert("mouse_down");
            out.push_str(&format!(
                "{pad}mouse_down({})\n",
                py_quote(button_word(hold.button))
            ));
        }
        StmtKind::Shell { lines, .. } => {
            let input = py_shell_script(lines, used);
            out.push_str(&format!(
                "{pad}subprocess.run([os.environ['SHELL']], input={input}, text=True, check=True)\n",
            ));
        }
        StmtKind::MouseUp(hold) => {
            used.insert("mouse_up");
            out.push_str(&format!(
                "{pad}mouse_up({})\n",
                py_quote(button_word(hold.button))
            ));
        }
        StmtKind::KbType(typed) => {
            used.insert("kb_type");
            out.push_str(&format!("{pad}kb_type({})\n", py_expr(&typed.text, false)));
        }
        StmtKind::KbKey { key } => {
            used.insert("kb_key");
            out.push_str(&format!("{pad}kb_key({})\n", py_quote(key)));
        }
        StmtKind::KbHotkey { combo } => {
            used.insert("kb_key");
            out.push_str(&format!("{pad}kb_key({})\n", py_quote(combo)));
        }
        StmtKind::WinActivate { target, .. }
        | StmtKind::WinClose { target }
        | StmtKind::WinMinimize { target } => {
            let name = match &stmt.kind {
                StmtKind::WinClose { .. } => "win_close",
                StmtKind::WinMinimize { .. } => "win_minimize",
                _ => "win_activate",
            };
            used.insert(name);
            out.push_str(&format!("{pad}{name}({})\n", py_expr(target, false)));
        }
        StmtKind::WinGuard(_) | StmtKind::WinGuardOff => {
            out.push_str(&pad);
            out.push_str("pass\n");
        }
        StmtKind::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            out.push_str(&format!("{pad}if {}:\n", py_expr(cond, false)));
            if then_body.is_empty() {
                out.push_str(&pad);
                out.push_str("    pass\n");
            }
            for stmt in then_body {
                push_stmt(out, used, stmt, indent + 1);
            }
            if !else_body.is_empty() {
                out.push_str(&pad);
                out.push_str("else:\n");
                for stmt in else_body {
                    push_stmt(out, used, stmt, indent + 1);
                }
            }
        }
        StmtKind::RepeatCount { count, body, .. } => {
            out.push_str(&format!(
                "{pad}for _ in range({}):\n",
                py_expr(count, false)
            ));
            if body.is_empty() {
                out.push_str(&pad);
                out.push_str("    pass\n");
            }
            for stmt in body {
                push_stmt(out, used, stmt, indent + 1);
            }
        }
        StmtKind::RepeatWhile { cond, body, .. } => {
            out.push_str(&format!("{pad}while {}:\n", py_expr(cond, false)));
            if body.is_empty() {
                out.push_str(&pad);
                out.push_str("    pass\n");
            }
            for stmt in body {
                push_stmt(out, used, stmt, indent + 1);
            }
        }
        StmtKind::Log { expr, file } => {
            let path = match file {
                Some(file) => py_expr(file, false),
                None => "\"wand.log\"".to_owned(),
            };
            out.push_str(&format!(
                "{pad}open({path}, \"a\", encoding=\"utf-8\").write({} + \"\\n\")\n",
                py_expr(expr, false)
            ));
        }
        StmtKind::Print { expr } => {
            out.push_str(&format!("{pad}print({})\n", py_expr(expr, false)));
        }
        StmtKind::Input { prompt, into } => {
            out.push_str(&format!(
                "{pad}{into} = input({})\n",
                py_expr(prompt, false)
            ));
        }
        StmtKind::Printf { format, args } => {
            let mut values = py_expr(format, false);
            for arg in args {
                values.push_str(", ");
                values.push_str(&py_expr(arg, false));
            }
            out.push_str(&format!("{pad}print({values})\n"));
        }
        StmtKind::Local { name, expr } => {
            let value = match expr {
                Some(expr) => py_expr(expr, false),
                None => "None".to_owned(),
            };
            out.push_str(&format!("{pad}{name} = {value}\n"));
        }
        StmtKind::Return { expr } => {
            out.push_str(&format!("{pad}return {}\n", py_expr(expr, false)));
        }
        StmtKind::Call { name, args } => {
            out.push_str(&format!("{pad}{name}({})\n", py_args(args)));
        }
        StmtKind::Import { .. } => {}
        StmtKind::Fn {
            name, params, body, ..
        } => {
            let mut formals = Vec::new();
            for param in params {
                if let Some(default) = &param.default {
                    formals.push(format!("{}={}", param.name, py_expr(default, false)));
                } else if param.optional {
                    formals.push(format!("{}=None", param.name));
                } else {
                    formals.push(param.name.clone());
                }
            }
            out.push_str(&format!("{pad}def {name}({}):\n", formals.join(", ")));
            if body.is_empty() {
                out.push_str(&pad);
                out.push_str("    pass\n");
            }
            for stmt in body {
                push_stmt(out, used, stmt, indent + 1);
            }
        }
        StmtKind::Assign { name, expr } => {
            out.push_str(&format!("{pad}{name} = {}\n", py_expr(expr, false)));
        }
        StmtKind::Exit { .. } => {
            out.push_str(&pad);
            out.push_str("raise SystemExit\n");
        }
        StmtKind::Sleep { .. }
        | StmtKind::Break
        | StmtKind::Include { .. }
        | StmtKind::Assert { .. }
        | StmtKind::SaveText { .. }
        | StmtKind::SaveCsv { .. }
        | StmtKind::SaveJson { .. }
        | StmtKind::WinFind { .. }
        | StmtKind::WinWait { .. }
        | StmtKind::WinActive { .. }
        | StmtKind::WinList { .. }
        | StmtKind::WebWait(_)
        | StmtKind::WebRead(_)
        | StmtKind::WebSelect(_) => {
            out.push_str(&pad);
            out.push_str("pass\n");
        }
    }
}

fn py_atom(expr: &Expr) -> String {
    match expr {
        Expr::Binary { .. } | Expr::Unary { .. } => format!("({})", py_expr(expr, false)),
        other => py_expr(other, false),
    }
}

fn py_expr(expr: &Expr, secret: bool) -> String {
    if secret {
        if let Some(name) = env_name(expr) {
            return format!("os.environ[{}]", py_quote(name));
        }
        return "os.environ['WAND_SECRET']".to_owned();
    }
    match expr {
        Expr::Int { value, .. } => value.to_string(),
        Expr::Null { .. } => "None".to_owned(),
        Expr::Call { name, args, .. } => format!("{name}({})", py_args(args)),
        Expr::Bool { value, .. } => {
            if *value {
                "True".to_owned()
            } else {
                "False".to_owned()
            }
        }
        Expr::Var { name, .. } => name.clone(),
        Expr::Param { index, .. } => format!("param[{index}]"),
        Expr::Index { base, index, .. } => {
            format!("{}[{}]", py_atom(base), py_expr(index, false))
        }
        Expr::Field { base, field, .. } => format!("{}[{}]", py_atom(base), py_quote(field)),
        Expr::String { parts, .. } => {
            if let Some(name) = env_name(expr) {
                format!("os.environ[{}]", py_quote(name))
            } else {
                py_quote(&plain(parts))
            }
        }
        _ => "None".to_owned(),
    }
}

fn py_args(args: &[Expr]) -> String {
    args.iter()
        .map(|arg| py_expr(arg, false))
        .collect::<Vec<_>>()
        .join(", ")
}

fn env_name(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Env { name, .. } => Some(name.as_str()),
        Expr::String { parts, .. } => match parts.as_slice() {
            [Part::Env { name, .. }] => Some(name.as_str()),
            _ => None,
        },
        _ => None,
    }
}

fn plain(parts: &[Part]) -> String {
    let mut text = String::new();
    for part in parts {
        if let Part::Lit(lit) = part {
            text.push_str(lit);
        }
    }
    text
}

fn button_word(button: Button) -> &'static str {
    match button {
        Button::Left => "left",
        Button::Right => "right",
        Button::Middle => "middle",
    }
}

fn py_shell_script(lines: &[Vec<Part>], used: &mut BTreeSet<&'static str>) -> String {
    let mut pieces = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            pieces.push(py_quote("\n"));
        }
        for part in line {
            match part {
                Part::Lit(lit) => {
                    if !lit.is_empty() {
                        pieces.push(py_quote(lit));
                    }
                }
                Part::Var { name, .. } => {
                    used.insert("shell_quote");
                    pieces.push(format!("shell_quote({name})"));
                }
                Part::Env { name, .. } => {
                    used.insert("shell_quote");
                    pieces.push(format!("shell_quote(os.environ[{}])", py_quote(name)));
                }
                Part::Group(expr) => {
                    used.insert("shell_quote");
                    pieces.push(format!("shell_quote({})", py_expr(expr, false)));
                }
            }
        }
    }
    if !lines.is_empty() {
        pieces.push(py_quote("\n"));
    }
    if pieces.is_empty() {
        py_quote("")
    } else {
        pieces.join(" + ")
    }
}

fn py_quote(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_block_becomes_a_python_shell() {
        let python = emit_python("@shell\nprintf '%s\\n' MixedCase\n@endshell\n", "KDE").unwrap();
        assert!(python.contains("os.environ['SHELL']"));
        assert!(python.contains("MixedCase"));
        assert!(python.contains("check=True"));
        let interpolated = emit_python(
            "$name = \"Mixed Case\"\n@shell\nprintf '%s\\n' {{$name}}\n@endshell\n",
            "KDE",
        )
        .unwrap();
        assert!(interpolated.contains("shell_quote(name)"));
        assert!(interpolated.contains("def shell_quote"));
    }

    #[test]
    fn mouse_hold_becomes_a_python_press_and_release() {
        let python = emit_python(
            "mouse.down\nmouse.down button=right\nmouse.up\nmouse.up button=right\n",
            "KDE",
        )
        .unwrap();
        assert!(python.contains("mouse_down('left')"));
        assert!(python.contains("mouse_down('right')"));
        assert!(python.contains("mouse_up('left')"));
        assert!(python.contains("mouse_up('right')"));
        assert!(python.contains("xdotool', 'mousedown'"));
        assert!(python.contains("xdotool', 'mouseup'"));
    }

    #[test]
    fn list_index_becomes_a_python_index() {
        let python = emit_python(
            "$items = [10, \"a\"]\n$wins = [{title: \"Ada\"}]\n$grid = [[1, 2], [3, 4]]\nprint $items[0]\nprint $wins[0].title\nprint $grid[1][0]\n",
            "KDE",
        )
        .unwrap();
        assert!(python.contains("print(items[0])"));
        assert!(python.contains("print(wins[0]['title'])"));
        assert!(python.contains("print(grid[1][0])"));
    }

    #[test]
    fn input_becomes_a_python_input() {
        let python = emit_python(
            "input \"How many times to loop:\" into $loops\nprint $param[0]\n",
            "KDE",
        )
        .unwrap();
        assert!(python.contains("loops = input('How many times to loop:')"));
        assert!(python.contains("print(param[0])"));
    }

    #[test]
    fn a_function_becomes_a_python_def() {
        let python = emit_python(
            "fn greet($name)\n  return $name\nend\nprint greet(\"Ada\")\n",
            "KDE",
        )
        .unwrap();
        assert!(python.contains("def greet(name):"));
        assert!(python.contains("return name"));
        assert!(python.contains("print(greet('Ada'))"));
    }

    #[test]
    fn browser_desktop_and_window_scripts_emit_only_their_helpers() {
        let browser = emit_python(
            "web.open\nweb.goto \"https://example.test\"\nweb.click \"#ok\"\n",
            "KDE",
        )
        .unwrap();
        assert!(browser.contains("playwright"));
        assert!(browser.contains("web_click"));
        assert!(!browser.contains("def mouse_move"));
        assert!(!browser.contains("kdotool"));

        let desktop = emit_python("mouse.move 10 20\nkb.type \"ab\"\n", "KDE").unwrap();
        assert!(desktop.contains("def mouse_move"));
        assert!(desktop.contains("def kb_type"));
        assert!(!desktop.contains("playwright"));
        assert!(!desktop.contains("kdotool"));

        let windows = emit_python("win.activate \"Notes\"\nwin.close \"Notes\"\n", "sway").unwrap();
        assert!(windows.contains("swaymsg"));
        assert!(!windows.contains("playwright"));
        assert!(!windows.contains("def mouse_move"));
        assert!(!windows.contains("kdotool"));
    }

    #[test]
    fn a_secret_fill_reads_the_environment_and_human_is_stepped() {
        let python = emit_python(
            "web.open\nweb.fill \"#pw\" $env.API_TOKEN secret\nmouse.move 80 40 human\n",
            "GNOME",
        )
        .unwrap();
        assert!(python.contains("os.environ['API_TOKEN']"));
        assert!(!python.contains("s3cret-value"));
        assert!(python.contains("range(9)"));
        let hidden = emit_python(
            "web.open\nweb.fill \"#pw\" \"s3cret-value\" secret\n",
            "KDE",
        )
        .unwrap();
        assert!(!hidden.contains("s3cret-value"));
        assert!(hidden.contains("os.environ"));
    }

    #[test]
    fn parse_errors_type_errors_and_bad_output_directories_fail() {
        let err = emit_python("web.open (\n", "KDE").unwrap_err();
        assert!(!err.is_empty());
        let err = emit_python("mouse.move \"no\" 1\n", "KDE").unwrap_err();
        assert!(err.contains("non-integer"));
        let dir = std::env::temp_dir().join(format!("wand-emit-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("not-a-dir");
        fs::write(&file, "x").unwrap();
        let err = write_python("mouse.move 1 1\n", "KDE", &file.join("out.py")).unwrap_err();
        assert!(err.contains("output directory"));
        let _ = fs::remove_dir_all(&dir);
    }
}
