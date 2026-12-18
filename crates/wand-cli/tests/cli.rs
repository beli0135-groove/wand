#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

fn wand() -> Command {
    Command::new(env!("CARGO_BIN_EXE_wand"))
}

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    path.to_string_lossy().into_owned()
}

#[test]
fn run_prints_the_log_and_exits_zero() {
    let output = wand().arg("run").arg(fixture("ok.wand")).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("hi Ada"), "{stdout}");
}

#[test]
fn check_rejects_a_missing_selector() {
    let output = wand()
        .arg("check")
        .arg(fixture("bad.wand"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("selector"), "{stderr}");
}

#[test]
fn dry_run_masks_a_secret_and_skips_the_browser() {
    let output = wand()
        .arg("run")
        .arg(fixture("secret.wand"))
        .arg("--dry-run")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("***"), "{stdout}");
    assert!(!stdout.contains("hunter2"), "{stdout}");
}

#[test]
fn fmt_check_fails_until_the_file_is_rewritten() {
    let dir = std::env::temp_dir().join(format!("wand-fmt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("messy.wand");
    let messy = "# keep me\n\n$n=1\nif $n>0\nprint \"yes\" # trailing\nend\n";
    std::fs::write(&file, messy).unwrap();
    let check = wand()
        .arg("fmt")
        .arg(&file)
        .arg("--check")
        .output()
        .unwrap();
    assert!(!check.status.success());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), messy);
    let write = wand().arg("fmt").arg(&file).output().unwrap();
    assert!(
        write.status.success(),
        "{}",
        String::from_utf8_lossy(&write.stderr)
    );
    let formatted = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        formatted,
        "# keep me\n\n$n = 1\nif $n > 0\n  print \"yes\" # trailing\nend\n"
    );
    let again = wand()
        .arg("fmt")
        .arg(&file)
        .arg("--check")
        .output()
        .unwrap();
    assert!(
        again.status.success(),
        "{}",
        String::from_utf8_lossy(&again.stderr)
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), formatted);
    let broken = dir.join("bad.wand");
    std::fs::write(&broken, "if $ok\n").unwrap();
    let refused = wand().arg("fmt").arg(&broken).output().unwrap();
    assert!(!refused.status.success());
    assert_eq!(std::fs::read_to_string(&broken).unwrap(), "if $ok\n");
    assert!(String::from_utf8_lossy(&refused.stderr).contains("unclosed if"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn demo_script_checks_and_runs_without_a_browser() {
    let dir = std::env::temp_dir().join(format!("wand-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("hello.wand");
    std::fs::write(
        &file,
        "$name = \"Ada\"\nif $name != \"\"\n  print \"hi {{$name}}\"\nend\nsave.text \"hello.txt\" \"hi {{$name}}\"\n",
    )
    .unwrap();
    let check = wand().arg("check").arg(&file).output().unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    let run = wand()
        .arg("run")
        .arg(&file)
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(stdout.contains("hi Ada"), "{stdout}");
    assert_eq!(
        std::fs::read_to_string(dir.join("hello.txt")).unwrap(),
        "hi Ada"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
