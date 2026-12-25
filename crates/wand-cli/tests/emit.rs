#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn wand() -> Command {
    Command::new(env!("CARGO_BIN_EXE_wand"))
}

fn emit_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/emit")
}

fn fixtures() -> [&'static str; 10] {
    [
        "read", "lang", "try", "screen", "ui", "win", "web", "combined", "plain", "v12",
    ]
}

fn emit_fixture(name: &str, output: &Path) -> String {
    let source = emit_dir().join(format!("{name}.wand"));
    let result = wand()
        .env("XDG_CURRENT_DESKTOP", "KDE")
        .arg("emit")
        .arg(&source)
        .arg("-o")
        .arg(output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    fs::read_to_string(output).unwrap()
}

fn normalize(text: &str, source: &Path) -> String {
    text.replace(&source.display().to_string(), &file_name(source))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap()
        .to_owned()
}

fn python3_available() -> bool {
    Command::new("python3")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[test]
fn emit_goldens_match_and_compile() {
    let dir = std::env::temp_dir().join(format!("wand-emit-gold-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for name in fixtures() {
        let source = emit_dir().join(format!("{name}.wand"));
        let output = dir.join(format!("{name}.py"));
        let emitted = normalize(&emit_fixture(name, &output), &source);
        let golden = fs::read_to_string(emit_dir().join(format!("{name}.py"))).unwrap();
        assert_eq!(emitted, golden, "{name} golden drifted");
        assert!(
            !emitted.contains("\npass\n"),
            "{name} still has a pass stub"
        );
        if python3_available() {
            let status = Command::new("python3")
                .args(["-m", "py_compile"])
                .arg(&output)
                .status()
                .unwrap();
            assert!(status.success(), "{name} failed py_compile");
        } else {
            eprintln!("skipping py_compile for {name}: python3 is not available");
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn emit_imports_only_what_the_script_uses() {
    let dir = std::env::temp_dir().join(format!("wand-emit-scope-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let plain = emit_fixture("plain", &dir.join("plain.py"));
    assert!(!plain.contains("import os"));
    assert!(!plain.contains("import subprocess"));
    assert!(!plain.contains("import csv"));
    assert!(!plain.contains("pip install pillow"));
    assert!(!plain.contains("python3-atspi"));

    let read = emit_fixture("read", &dir.join("read.py"));
    assert!(read.contains("import csv"));
    assert!(read.contains("import json"));
    assert!(read.contains("import pathlib"));
    assert!(!read.contains("pip install pillow"));
    assert!(!read.contains("python3-atspi"));
    assert!(read.contains("wand_json_loads"));
    assert!(read.contains(", True)"));

    let screen = emit_fixture("screen", &dir.join("screen.py"));
    assert!(screen.contains("# requires: pip install pillow"));
    assert!(screen.contains("org.freedesktop.portal.Screenshot"));
    assert!(screen.contains("gdbus"));
    assert!(!screen.contains("python3-atspi"));
    assert!(screen.contains("search area too large"));

    let ui = emit_fixture("ui", &dir.join("ui.py"));
    assert!(ui.contains("# requires: python3-atspi (pyatspi)"));
    assert!(!ui.contains("pip install pillow"));

    let web = emit_fixture("web", &dir.join("web.py"));
    assert!(web.contains("context.on('page'"));
    assert!(web.contains("stem + '-' + str(index)"));
    assert!(!web.contains("import csv"));

    let win = emit_fixture("win", &dir.join("win.py"));
    assert!(win.contains("kdotool"));
    assert!(!win.contains("wmctrl"));
    assert!(win.contains("item['class'] == cls"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn emitted_language_scripts_match_wand_run() {
    if !python3_available() {
        eprintln!("skipping emit behaviour check: python3 is not available");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wand-emit-run-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("note.txt"), "{\"sci\":2e3,\"pad\":1.50}\n").unwrap();
    fs::write(dir.join("data.json"), "{\"sci\":2e3,\"pad\":1.50}\n").unwrap();
    fs::write(dir.join("rows.csv"), "name,note\nAda,\"hello\r\nworld\"\n").unwrap();

    fs::write(
        dir.join("numbers.wand"),
        "read.json \"data.json\" into $data\nprint $data.sci\nprint $data.pad\n",
    )
    .unwrap();
    fs::write(
        dir.join("notes.wand"),
        "read.csv \"rows.csv\" into $rows\nprint $rows[0].note\n",
    )
    .unwrap();
    fs::write(
        dir.join("interp.wand"),
        r#"$name = "Ada"
$n = 3
$ok = true
$nothing = null
$items = ["a", "b"]
$m = {k: "v"}
print "hi {{$name}}"
print "n={{$n}} ok={{$ok}} nothing={{$nothing}}"
print "items={{$items}} m={{$m}}"
print "sum={{$n + 1}} it's {{$name}}"
print "home={{$env.HOME}}"
print "{{$env.HOME}}"
print $env.HOME
$msg = "hello {{$name}}, {{$n}}"
print $msg
print "plain"
print "cost is $5"
"#,
    )
    .unwrap();
    fs::write(
        dir.join("fnerr.wand"),
        "fn boom()\n  assert false \"nope\"\nend\ntry\n  boom()\nelse\n  print $error.line\nend\n",
    )
    .unwrap();
    for name in ["plain", "lang", "numbers", "notes", "fnerr", "interp"] {
        let script = if matches!(name, "numbers" | "notes" | "fnerr" | "interp") {
            dir.join(format!("{name}.wand"))
        } else {
            let source = emit_dir().join(format!("{name}.wand"));
            let script = dir.join(format!("{name}.wand"));
            fs::copy(&source, &script).unwrap();
            script
        };
        let python = dir.join(format!("{name}.py"));
        let emitted = wand()
            .env("XDG_CURRENT_DESKTOP", "KDE")
            .arg("emit")
            .arg(&script)
            .arg("-o")
            .arg(&python)
            .output()
            .unwrap();
        assert!(
            emitted.status.success(),
            "{}",
            String::from_utf8_lossy(&emitted.stderr)
        );
        let ran = wand()
            .arg("run")
            .arg(&script)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        let py = Command::new("python3")
            .arg(&python)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            py.status.success(),
            "{}",
            String::from_utf8_lossy(&py.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            String::from_utf8_lossy(&py.stdout),
            "{name} stdout drifted"
        );
    }

    let strict = dir.join("strict.wand");
    fs::write(
        &strict,
        "read.json \"data.json\" into $data floats=error\nprint $data.sci\n",
    )
    .unwrap();
    let strict_py = dir.join("strict.py");
    let emitted = wand()
        .env("XDG_CURRENT_DESKTOP", "KDE")
        .arg("emit")
        .arg(&strict)
        .arg("-o")
        .arg(&strict_py)
        .output()
        .unwrap();
    assert!(emitted.status.success());
    let ran = wand()
        .arg("run")
        .arg(&strict)
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(!ran.status.success());
    let py = Command::new("python3")
        .arg(&strict_py)
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(!py.status.success());

    fs::write(dir.join("bad.csv"), "name,qty\nAda,2,extra\n").unwrap();
    fs::write(
        dir.join("badcsv.wand"),
        "read.csv \"bad.csv\" into $rows\nprint len($rows)\n",
    )
    .unwrap();
    let bad_py = dir.join("badcsv.py");
    let emitted = wand()
        .env("XDG_CURRENT_DESKTOP", "KDE")
        .arg("emit")
        .arg(dir.join("badcsv.wand"))
        .arg("-o")
        .arg(&bad_py)
        .output()
        .unwrap();
    assert!(emitted.status.success());
    let ran = wand()
        .arg("run")
        .arg(dir.join("badcsv.wand"))
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(!ran.status.success());
    let py = Command::new("python3")
        .arg(&bad_py)
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(!py.status.success());
    let _ = fs::remove_dir_all(&dir);
}

fn write_clip_tool(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).unwrap();
    }
}

fn serve_http() -> (String, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        for _ in 0..4 {
            if let Ok((mut stream, _)) = listener.accept() {
                use std::io::{Read, Write};
                let mut buf = [0_u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.starts_with("POST ") {
                    "{\"posted\":true}"
                } else {
                    "{\"n\":1,\"f\":1.5}"
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        }
    });
    (format!("http://{addr}/item"), handle)
}

#[test]
fn emit_v12_matches_wand_run_for_http_regex_and_clipboard() {
    if !python3_available() {
        eprintln!("skipping v12 emit parity: python3 is not available");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wand-emit-v12-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let store = dir.join("store");
    write_clip_tool(
        &dir.join("wl-copy"),
        &format!("#!/bin/sh\ncat > '{}'\n", store.display()),
    );
    write_clip_tool(
        &dir.join("wl-paste"),
        &format!(
            "#!/bin/sh\nif [ -f '{}' ]; then cat '{}'; else exit 1; fi\n",
            store.display(),
            store.display()
        ),
    );
    write_clip_tool(
        &dir.join("xclip"),
        &format!(
            "#!/bin/sh\nfor arg in \"$@\"; do\n  if [ \"$arg\" = \"-o\" ]; then\n    if [ -f '{0}' ]; then cat '{0}'; else exit 1; fi\n    exit 0\n  fi\ndone\ncat > '{0}'\n",
            store.display()
        ),
    );
    let path = format!(
        "{}:{}",
        dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    let regex = emit_dir().join("v12.wand");
    let regex_py = dir.join("v12.py");
    fs::copy(&regex, dir.join("v12.wand")).unwrap();
    let emitted = wand()
        .env("PATH", &path)
        .env("WAYLAND_DISPLAY", "wand-test")
        .env_remove("DISPLAY")
        .arg("emit")
        .arg(dir.join("v12.wand"))
        .arg("-o")
        .arg(&regex_py)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let ran = wand()
        .env("PATH", &path)
        .env("WAYLAND_DISPLAY", "wand-test")
        .env_remove("DISPLAY")
        .arg("run")
        .arg(dir.join("v12.wand"))
        .output()
        .unwrap();
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let py = Command::new("python3")
        .env("PATH", &path)
        .env("WAYLAND_DISPLAY", "wand-test")
        .env_remove("DISPLAY")
        .arg(&regex_py)
        .output()
        .unwrap();
    assert!(
        py.status.success(),
        "{}",
        String::from_utf8_lossy(&py.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&py.stdout)
    );
    let stdout = String::from_utf8_lossy(&ran.stdout);
    assert!(stdout.contains("true"), "{stdout}");
    assert!(stdout.contains("hello-clip"), "{stdout}");
    assert!(stdout.contains("17"), "{stdout}");

    let (url, handle) = serve_http();
    let http = dir.join("fetch.wand");
    fs::write(
        &http,
        format!(
            "http.get \"{url}\" json into $resp\nprint $resp.status\nprint str($resp.ok)\nprint $resp.json.n\nprint $resp.json.f\nhttp.post \"{url}\" json_body=$resp.json json into $posted\nprint str($posted.json.posted)\n"
        ),
    )
    .unwrap();
    let http_py = dir.join("fetch.py");
    let emitted = wand()
        .arg("emit")
        .arg(&http)
        .arg("-o")
        .arg(&http_py)
        .output()
        .unwrap();
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let ran = wand().arg("run").arg(&http).output().unwrap();
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let py = Command::new("python3").arg(&http_py).output().unwrap();
    handle.join().unwrap();
    assert!(
        py.status.success(),
        "{}",
        String::from_utf8_lossy(&py.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&py.stdout)
    );
    let stdout = String::from_utf8_lossy(&ran.stdout);
    assert!(stdout.contains("200"), "{stdout}");
    assert!(stdout.contains("1.5"), "{stdout}");

    let bad = dir.join("badre.wand");
    fs::write(
        &bad,
        "$pat = \"(\"\ntry\n  print regex_find(\"a\", $pat)\nelse\n  print $error.line\nend\n",
    )
    .unwrap();
    let bad_py = dir.join("badre.py");
    wand()
        .arg("emit")
        .arg(&bad)
        .arg("-o")
        .arg(&bad_py)
        .output()
        .unwrap();
    let ran = wand().arg("run").arg(&bad).output().unwrap();
    let py = Command::new("python3").arg(&bad_py).output().unwrap();
    assert!(ran.status.success());
    assert!(py.status.success());
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&py.stdout)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn emit_rejects_missing_files_parse_errors_and_type_errors() {
    let dir = std::env::temp_dir().join(format!("wand-emit-sad-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let missing = wand()
        .arg("emit")
        .arg(dir.join("gone.wand"))
        .output()
        .unwrap();
    assert!(!missing.status.success());

    let broken = dir.join("broken.wand");
    fs::write(&broken, "web.open (\n").unwrap();
    let parse = wand().arg("emit").arg(&broken).output().unwrap();
    assert!(!parse.status.success());

    let typed = dir.join("typed.wand");
    fs::write(&typed, "mouse.move \"no\" 1\n").unwrap();
    let types = wand().arg("emit").arg(&typed).output().unwrap();
    assert!(!types.status.success());
    let stderr = String::from_utf8_lossy(&types.stderr);
    assert!(stderr.contains("non-integer"), "{stderr}");

    let blocked = dir.join("not-a-dir");
    fs::write(&blocked, "x").unwrap();
    let source = dir.join("ok.wand");
    fs::write(&source, "print 1\n").unwrap();
    let output = wand()
        .arg("emit")
        .arg(&source)
        .arg("-o")
        .arg(blocked.join("out.py"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("output directory"), "{stderr}");

    let _ = fs::remove_dir_all(&dir);
}
