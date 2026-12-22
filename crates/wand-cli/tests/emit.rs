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

fn fixtures() -> [&'static str; 9] {
    [
        "read", "lang", "try", "screen", "ui", "win", "web", "combined", "plain",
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
        dir.join("fnerr.wand"),
        "fn boom()\n  assert false \"nope\"\nend\ntry\n  boom()\nelse\n  print $error.line\nend\n",
    )
    .unwrap();
    for name in ["plain", "lang", "numbers", "notes", "fnerr"] {
        let script = if matches!(name, "numbers" | "notes" | "fnerr") {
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
