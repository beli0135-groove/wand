use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::Script;
use crate::Span;
use crate::ast::{Stmt, StmtKind};
use crate::error::SyntaxError;
use crate::parser::parse;

#[derive(Debug)]
pub struct ExpandError {
    pub name: String,
    pub source: String,
    pub errors: Vec<SyntaxError>,
}

/// Splice `include` files into `source`.
///
/// A script with no include is returned unchanged, so later spans still match
/// the file the user wrote. Included paths are relative to the file that
/// names them.
pub fn expand_includes(source: &str, file: &Path) -> Result<String, ExpandError> {
    let mut stack = Vec::new();
    expand_file(source, file, &mut stack)
}

fn expand_file(source: &str, file: &Path, stack: &mut Vec<PathBuf>) -> Result<String, ExpandError> {
    let script = match parse(source) {
        Ok(script) => script,
        Err(errors) => {
            return Err(ExpandError {
                name: file.display().to_string(),
                source: source.to_owned(),
                errors,
            });
        }
    };
    let includes = collect(&script);
    if includes.is_empty() {
        return Ok(source.to_owned());
    }
    let here = normalize(file);
    if stack.iter().any(|item| item == &here) {
        let (span, _) = &includes[0];
        return Err(ExpandError {
            name: file.display().to_string(),
            source: source.to_owned(),
            errors: vec![SyntaxError::new(
                span.clone(),
                format!("include cycle on {}", here.display()),
            )],
        });
    }
    stack.push(here);
    let mut replacements = Vec::new();
    for (span, path) in includes {
        let resolved = resolve(file, &path);
        let text = match fs::read_to_string(&resolved) {
            Ok(text) => text,
            Err(err) => {
                stack.pop();
                return Err(ExpandError {
                    name: file.display().to_string(),
                    source: source.to_owned(),
                    errors: vec![SyntaxError::new(span, format!("cannot read {path}: {err}"))],
                });
            }
        };
        match expand_file(&text, &resolved, stack) {
            Ok(expanded) => replacements.push((span, expanded)),
            Err(err) => {
                stack.pop();
                return Err(err);
            }
        }
    }
    stack.pop();
    Ok(splice(source, replacements))
}

fn collect(script: &Script) -> Vec<(Span, String)> {
    let mut found = Vec::new();
    collect_stmts(&script.stmts, &mut found);
    found
}

fn collect_stmts(stmts: &[Stmt], found: &mut Vec<(Span, String)>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Include { path } => found.push((stmt.span.clone(), path.clone())),
            StmtKind::If {
                then_body,
                else_body,
                ..
            } => {
                collect_stmts(then_body, found);
                collect_stmts(else_body, found);
            }
            StmtKind::RepeatCount { body, .. } | StmtKind::RepeatWhile { body, .. } => {
                collect_stmts(body, found);
            }
            _ => {}
        }
    }
}

fn splice(source: &str, mut replacements: Vec<(Span, String)>) -> String {
    replacements.sort_by_key(|(span, _)| span.start);
    let mut text = source.to_owned();
    for (span, replacement) in replacements.into_iter().rev() {
        let start = span.start.min(text.len());
        let end = span.end.min(text.len());
        let mut body = replacement;
        if !body.ends_with('\n') {
            body.push('\n');
        }
        text.replace_range(start..end, &body);
    }
    text
}

fn resolve(from: &Path, raw: &str) -> PathBuf {
    let path = Path::new(raw);
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        from.parent().unwrap_or(Path::new(".")).join(path)
    };
    normalize(&joined)
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "wand-include-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::create_dir_all(&path).expect("temp");
        path
    }

    #[test]
    fn no_include_keeps_the_original_bytes() {
        let source = "log \"a\"";
        let expanded = expand_includes(source, Path::new("script.wand")).unwrap();
        assert_eq!(expanded, source);
    }

    #[test]
    fn include_splices_a_relative_file() {
        let dir = scratch("ok");
        let inner = dir.join("lib.wand");
        fs::write(&inner, "$n = 1\n").unwrap();
        let outer = dir.join("main.wand");
        let source = "include \"lib.wand\"\nlog $n\n";
        fs::write(&outer, source).unwrap();
        let expanded = expand_includes(source, &outer).unwrap();
        assert!(expanded.contains("$n = 1"));
        assert!(expanded.contains("log $n"));
        assert!(!expanded.contains("include"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_include_uses_the_include_line() {
        let dir = scratch("missing");
        let outer = dir.join("main.wand");
        let source = "include \"gone.wand\"\n";
        let err = expand_includes(source, &outer).unwrap_err();
        assert!(err.errors[0].message.contains("cannot read gone.wand"));
        assert_eq!(err.errors[0].span.start, 0);
        assert_eq!(err.source, source);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn include_cycle_is_reported() {
        let dir = scratch("cycle");
        let a = dir.join("a.wand");
        let b = dir.join("b.wand");
        fs::write(&a, "include \"b.wand\"\n").unwrap();
        fs::write(&b, "include \"a.wand\"\n").unwrap();
        let err = expand_includes("include \"b.wand\"\n", &a).unwrap_err();
        assert!(err.errors[0].message.contains("include cycle"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nested_include_is_relative_to_its_own_file() {
        let dir = scratch("nested");
        let nested = dir.join("sub");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("leaf.wand"), "log \"leaf\"\n").unwrap();
        fs::write(dir.join("mid.wand"), "include \"sub/leaf.wand\"\n").unwrap();
        let outer = dir.join("main.wand");
        let expanded = expand_includes("include \"mid.wand\"\n", &outer).unwrap();
        assert!(expanded.contains("log \"leaf\""));
        let _ = fs::remove_dir_all(&dir);
    }
}
