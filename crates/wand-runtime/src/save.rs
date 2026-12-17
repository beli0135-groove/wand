use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use crate::value::Value;

pub fn write_text(path: &str, text: &str, append: bool) -> Result<(), String> {
    let file = open_file(path, append)?;
    let mut file = file;
    file.write_all(text.as_bytes())
        .map_err(|err| format!("cannot write {path}: {err}"))
}

pub fn write_csv(
    path: &str,
    row: &Value,
    header: Option<&Value>,
    append: bool,
) -> Result<(), String> {
    let row = list_fields(row, "csv row")?;
    let header = match header {
        Some(header) => Some(list_fields(header, "csv header")?),
        None => None,
    };
    let existing = Path::new(path);
    let write_header = match &header {
        None => false,
        Some(_) if !append => true,
        Some(_) => {
            !existing.is_file()
                || existing
                    .metadata()
                    .map(|meta| meta.len() == 0)
                    .unwrap_or(true)
        }
    };
    let mut file = open_file(path, append && existing.is_file())?;
    if write_header && let Some(header) = header {
        writeln!(file, "{}", csv_line(&header))
            .map_err(|err| format!("cannot write {path}: {err}"))?;
    }
    writeln!(file, "{}", csv_line(&row)).map_err(|err| format!("cannot write {path}: {err}"))
}

pub fn write_json(path: &str, value: &Value, append: bool) -> Result<(), String> {
    let json = value.to_json();
    let mut file = open_file(path, append && Path::new(path).is_file())?;
    file.write_all(format!("{json}\n").as_bytes())
        .map_err(|err| format!("cannot write {path}: {err}"))
}

fn open_file(path: &str, append: bool) -> Result<std::fs::File, String> {
    if let Some(parent) = Path::new(path).parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| format!("cannot create {path}: {err}"))?;
    }
    OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(path)
        .map_err(|err| format!("cannot open {path}: {err}"))
}

fn list_fields(value: &Value, what: &str) -> Result<Vec<String>, String> {
    match value {
        Value::List(items) => Ok(items.iter().map(Value::as_text).collect()),
        _ => Err(format!("{what} must be a list")),
    }
}

fn csv_line(fields: &[String]) -> String {
    fields
        .iter()
        .map(|field| {
            if field.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", field.replace('"', "\"\""))
            } else {
                field.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}
