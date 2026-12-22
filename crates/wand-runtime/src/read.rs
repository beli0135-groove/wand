use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::value::Value;

const MAX_JSON_DEPTH: usize = 128;

pub fn read_text(path: &str) -> Result<String, String> {
    let bytes = read_bytes(path)?;
    String::from_utf8(bytes).map_err(|_| format!("{path} is not valid UTF-8"))
}

pub fn read_lines(path: &str) -> Result<Vec<Value>, String> {
    let text = read_text(path)?;
    let mut lines: Vec<Value> = text
        .split('\n')
        .map(|line| Value::Str(line.strip_suffix('\r').unwrap_or(line).to_owned()))
        .collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    Ok(lines)
}

pub fn read_json(path: &str, floats_error: bool) -> Result<Value, String> {
    let text = read_text(path)?;
    parse_json(&text, floats_error)
}

pub fn parse_json(text: &str, floats_error: bool) -> Result<Value, String> {
    let mut parser = JsonParser {
        text,
        chars: text.char_indices().peekable(),
        floats_error,
    };
    parser.skip_ws();
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.chars.peek().is_some() {
        return Err(parser.invalid());
    }
    Ok(value)
}

struct JsonParser<'a> {
    text: &'a str,
    chars: std::iter::Peekable<std::str::CharIndices<'a>>,
    floats_error: bool,
}

impl JsonParser<'_> {
    fn skip_ws(&mut self) {
        while matches!(self.chars.peek(), Some((_, ch)) if ch.is_ascii_whitespace()) {
            self.chars.next();
        }
    }

    fn invalid(&mut self) -> String {
        let offset = self
            .chars
            .peek()
            .map(|(index, _)| *index)
            .unwrap_or(self.text.len());
        let mut line = 1usize;
        let mut column = 1usize;
        for ch in self.text[..offset.min(self.text.len())].chars() {
            if ch == '\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        format!("invalid JSON at line {line} column {column}")
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("JSON is nested too deeply".to_owned());
        }
        self.skip_ws();
        match self.chars.peek().map(|(_, ch)| *ch) {
            Some('n') => self.parse_literal("null", Value::Null),
            Some('t') => self.parse_literal("true", Value::Bool(true)),
            Some('f') => self.parse_literal("false", Value::Bool(false)),
            Some('"') => Ok(Value::Str(self.parse_string()?)),
            Some('[') => self.parse_array(depth),
            Some('{') => self.parse_object(depth),
            Some('-' | '0'..='9') => self.parse_number(),
            _ => Err(self.invalid()),
        }
    }

    fn parse_literal(&mut self, word: &str, value: Value) -> Result<Value, String> {
        for expected in word.chars() {
            match self.chars.next() {
                Some((_, ch)) if ch == expected => {}
                _ => return Err(self.invalid()),
            }
        }
        Ok(value)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.chars.next();
        let mut out = String::new();
        loop {
            let Some((_, ch)) = self.chars.next() else {
                return Err(self.invalid());
            };
            match ch {
                '"' => return Ok(out),
                '\\' => {
                    let Some((_, escaped)) = self.chars.next() else {
                        return Err(self.invalid());
                    };
                    match escaped {
                        '"' | '\\' | '/' => out.push(escaped),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => out.push(self.parse_hex()?),
                        _ => return Err(self.invalid()),
                    }
                }
                ch if ch.is_control() => return Err(self.invalid()),
                ch => out.push(ch),
            }
        }
    }

    fn parse_hex(&mut self) -> Result<char, String> {
        let mut value = 0u32;
        for _ in 0..4 {
            let Some((_, ch)) = self.chars.next() else {
                return Err(self.invalid());
            };
            let digit = ch.to_digit(16).ok_or_else(|| self.invalid())?;
            value = (value << 4) | digit;
        }
        char::from_u32(value).ok_or_else(|| self.invalid())
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, String> {
        self.chars.next();
        self.skip_ws();
        let mut items = Vec::new();
        if matches!(self.chars.peek(), Some((_, ']'))) {
            self.chars.next();
            return Ok(Value::List(items));
        }
        loop {
            items.push(self.parse_value(depth + 1)?);
            self.skip_ws();
            match self.chars.next() {
                Some((_, ',')) => {
                    self.skip_ws();
                    if matches!(self.chars.peek(), Some((_, ']'))) {
                        return Err(self.invalid());
                    }
                }
                Some((_, ']')) => return Ok(Value::List(items)),
                _ => return Err(self.invalid()),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, String> {
        self.chars.next();
        self.skip_ws();
        let mut entries = BTreeMap::new();
        if matches!(self.chars.peek(), Some((_, '}'))) {
            self.chars.next();
            return Ok(Value::Map(entries));
        }
        loop {
            self.skip_ws();
            if !matches!(self.chars.peek(), Some((_, '"'))) {
                return Err(self.invalid());
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if !matches!(self.chars.next(), Some((_, ':'))) {
                return Err(self.invalid());
            }
            entries.insert(key, self.parse_value(depth + 1)?);
            self.skip_ws();
            match self.chars.next() {
                Some((_, ',')) => {
                    self.skip_ws();
                    if matches!(self.chars.peek(), Some((_, '}'))) {
                        return Err(self.invalid());
                    }
                }
                Some((_, '}')) => return Ok(Value::Map(entries)),
                _ => return Err(self.invalid()),
            }
        }
    }

    fn parse_number(&mut self) -> Result<Value, String> {
        let start = self
            .chars
            .peek()
            .map(|(index, _)| *index)
            .ok_or_else(|| self.invalid())?;
        if matches!(self.chars.peek(), Some((_, '-'))) {
            self.chars.next();
        }
        match self.chars.peek().map(|(_, ch)| *ch) {
            Some('0') => {
                self.chars.next();
            }
            Some('1'..='9') => {
                self.chars.next();
                while matches!(self.chars.peek(), Some((_, '0'..='9'))) {
                    self.chars.next();
                }
            }
            _ => return Err(self.invalid()),
        }
        let mut float = false;
        if matches!(self.chars.peek(), Some((_, '.'))) {
            float = true;
            self.chars.next();
            if !matches!(self.chars.peek(), Some((_, '0'..='9'))) {
                return Err(self.invalid());
            }
            while matches!(self.chars.peek(), Some((_, '0'..='9'))) {
                self.chars.next();
            }
        }
        if matches!(self.chars.peek(), Some((_, 'e' | 'E'))) {
            float = true;
            self.chars.next();
            if matches!(self.chars.peek(), Some((_, '+' | '-'))) {
                self.chars.next();
            }
            if !matches!(self.chars.peek(), Some((_, '0'..='9'))) {
                return Err(self.invalid());
            }
            while matches!(self.chars.peek(), Some((_, '0'..='9'))) {
                self.chars.next();
            }
        }
        let end = self
            .chars
            .peek()
            .map(|(index, _)| *index)
            .unwrap_or(self.text.len());
        let raw = &self.text[start..end];
        if float {
            if self.floats_error {
                return Err("JSON float is not allowed".to_owned());
            }
            return Ok(Value::Str(raw.to_owned()));
        }
        if let Ok(value) = raw.parse::<i64>() {
            return Ok(Value::Int(value));
        }
        Ok(Value::Str(raw.to_owned()))
    }
}

pub fn from_json(
    value: &serde_json::Value,
    floats_error: bool,
    depth: usize,
) -> Result<Value, String> {
    if depth > MAX_JSON_DEPTH {
        return Err("JSON is nested too deeply".to_owned());
    }
    match value {
        serde_json::Value::Null => Ok(Value::Null),
        serde_json::Value::Bool(flag) => Ok(Value::Bool(*flag)),
        serde_json::Value::Number(number) => number_value(number, floats_error),
        serde_json::Value::String(text) => Ok(Value::Str(text.clone())),
        serde_json::Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(from_json(item, floats_error, depth + 1)?);
            }
            Ok(Value::List(out))
        }
        serde_json::Value::Object(entries) => {
            let mut out = BTreeMap::new();
            for (key, item) in entries {
                out.insert(key.clone(), from_json(item, floats_error, depth + 1)?);
            }
            Ok(Value::Map(out))
        }
    }
}

fn number_value(number: &serde_json::Number, floats_error: bool) -> Result<Value, String> {
    if let Some(value) = number.as_i64() {
        return Ok(Value::Int(value));
    }
    if let Some(value) = number.as_u64() {
        return Ok(Value::Str(value.to_string()));
    }
    if floats_error {
        return Err("JSON float is not allowed".to_owned());
    }
    Ok(Value::Str(number.as_str().to_owned()))
}

pub fn read_csv(path: &str, header: bool, delimiter: char) -> Result<Vec<Value>, String> {
    let mut text = read_text(path)?;
    if let Some(stripped) = text.strip_prefix('\u{feff}') {
        text = stripped.to_owned();
    }
    let records = parse_csv(&text, delimiter)?;
    if header {
        csv_maps(records)
    } else {
        Ok(records
            .into_iter()
            .map(|row| Value::List(row.into_iter().map(Value::Str).collect()))
            .collect())
    }
}

fn csv_maps(records: Vec<Vec<String>>) -> Result<Vec<Value>, String> {
    let Some(headers) = records.first() else {
        return Ok(Vec::new());
    };
    let mut rows = Vec::new();
    for (index, record) in records.iter().enumerate().skip(1) {
        if record.len() > headers.len() {
            return Err(format!("csv row {} has extra fields", index + 1));
        }
        let mut map = BTreeMap::new();
        for (col, key) in headers.iter().enumerate() {
            let cell = record.get(col).cloned().unwrap_or_default();
            map.insert(key.clone(), Value::Str(cell));
        }
        rows.push(Value::Map(map));
    }
    Ok(rows)
}

fn parse_csv(text: &str, delimiter: char) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    let mut started = false;
    while let Some(ch) = chars.next() {
        started = true;
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else if ch == '\r' && chars.peek() == Some(&'\n') {
                continue;
            } else {
                field.push(ch);
            }
            continue;
        }
        if ch == '"' && field.is_empty() {
            quoted = true;
            continue;
        }
        if ch == delimiter {
            row.push(std::mem::take(&mut field));
            continue;
        }
        if ch == '\n' {
            if field.ends_with('\r') {
                field.pop();
            }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
            started = false;
            continue;
        }
        if ch == '\r' && chars.peek() == Some(&'\n') {
            continue;
        }
        field.push(ch);
    }
    if quoted {
        return Err("csv has an unclosed quote".to_owned());
    }
    if started || !field.is_empty() || !row.is_empty() {
        if field.ends_with('\r') {
            field.pop();
        }
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

fn read_bytes(path: &str) -> Result<Vec<u8>, String> {
    fs::read(Path::new(path)).map_err(|err| format!("cannot read {path}: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_maps_floats_and_big_ints_to_strings() {
        let value = parse_json(r#"{"n":1,"f":1.5,"big":18446744073709551615}"#, false).unwrap();
        let Value::Map(map) = value else {
            panic!("map");
        };
        assert_eq!(map.get("n"), Some(&Value::Int(1)));
        assert_eq!(map.get("f"), Some(&Value::Str("1.5".to_owned())));
        let raw = parse_json(r#"{"sci":2e3,"pad":1.50}"#, false).unwrap();
        let Value::Map(raw) = raw else {
            panic!("map");
        };
        assert_eq!(raw.get("sci"), Some(&Value::Str("2e3".to_owned())));
        assert_eq!(raw.get("pad"), Some(&Value::Str("1.50".to_owned())));
        assert_eq!(
            map.get("big"),
            Some(&Value::Str("18446744073709551615".to_owned()))
        );
    }

    #[test]
    fn json_floats_error_rejects_a_float() {
        let err = parse_json("1.5", true).unwrap_err();
        assert!(err.contains("float"));
    }

    #[test]
    fn json_rejects_invalid_text_and_trailing_junk() {
        let err = parse_json("{", false).unwrap_err();
        assert!(err.contains("invalid JSON"));
        let err = parse_json("1 2", false).unwrap_err();
        assert!(err.contains("invalid JSON"));
        let err = parse_json("\"\\x\"", false).unwrap_err();
        assert!(err.contains("invalid JSON"));
        let err = parse_json("[1,]", false).unwrap_err();
        assert!(err.contains("invalid JSON"));
        let err = parse_json("{\"a\":1,}", false).unwrap_err();
        assert!(err.contains("invalid JSON"));
        let value = parse_json("  [true, null, \"a\\n\"]  ", false).unwrap();
        let Value::List(items) = value else {
            panic!("list");
        };
        assert_eq!(items[0], Value::Bool(true));
        assert_eq!(items[1], Value::Null);
        assert_eq!(items[2], Value::Str("a\n".to_owned()));
    }

    #[test]
    fn json_rejects_deep_nesting() {
        let mut text = String::new();
        for _ in 0..130 {
            text.push('[');
        }
        text.push('1');
        for _ in 0..130 {
            text.push(']');
        }
        let err = parse_json(&text, false).unwrap_err();
        assert!(err.contains("nested too deeply"));
    }

    #[test]
    fn csv_reads_quotes_and_headers() {
        let dir = std::env::temp_dir().join("wand-csv-test");
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("rows.csv");
        fs::write(&path, "name,note\nAda,\"hello, \"\"world\"\"\"\n").unwrap();
        let rows = read_csv(path.to_str().unwrap(), true, ',').unwrap();
        let Value::Map(row) = &rows[0] else {
            panic!("row");
        };
        assert_eq!(row.get("name"), Some(&Value::Str("Ada".to_owned())));
        assert_eq!(
            row.get("note"),
            Some(&Value::Str("hello, \"world\"".to_owned()))
        );
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn read_rejects_missing_files_invalid_utf8_and_bad_csv() {
        let dir = std::env::temp_dir().join(format!("wand-read-sad-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let missing = dir.join("gone.txt");
        let err = read_text(missing.to_str().unwrap()).unwrap_err();
        assert!(err.contains("cannot read"));
        let err = read_json(missing.to_str().unwrap(), false).unwrap_err();
        assert!(err.contains("cannot read"));
        let err = read_csv(missing.to_str().unwrap(), true, ',').unwrap_err();
        assert!(err.contains("cannot read"));

        let bad = dir.join("bad.txt");
        fs::write(&bad, [0xff, 0xfe, 0xfd]).unwrap();
        let err = read_text(bad.to_str().unwrap()).unwrap_err();
        assert!(err.contains("not valid UTF-8"));

        let extra = dir.join("extra.csv");
        fs::write(&extra, "name,qty\nAda,2,extra\n").unwrap();
        let err = read_csv(extra.to_str().unwrap(), true, ',').unwrap_err();
        assert!(err.contains("extra fields"));

        let quote = dir.join("quote.csv");
        fs::write(&quote, "name\n\"Ada\n").unwrap();
        let err = read_csv(quote.to_str().unwrap(), true, ',').unwrap_err();
        assert!(err.contains("unclosed quote"));

        let headerless = dir.join("plain.csv");
        fs::write(&headerless, "Ada;2\n").unwrap();
        let rows = read_csv(headerless.to_str().unwrap(), false, ';').unwrap();
        assert_eq!(rows.len(), 1);

        let quoted = dir.join("crlf.csv");
        fs::write(&quoted, "name,note\nAda,\"hello\r\nworld\"\n").unwrap();
        let rows = read_csv(quoted.to_str().unwrap(), true, ',').unwrap();
        let Value::Map(row) = &rows[0] else {
            panic!("row");
        };
        assert_eq!(
            row.get("note"),
            Some(&Value::Str("hello\nworld".to_owned()))
        );

        let bom = dir.join("bom.csv");
        fs::write(&bom, "\u{feff}name\nAda\n").unwrap();
        let rows = read_csv(bom.to_str().unwrap(), true, ',').unwrap();
        let Value::Map(row) = &rows[0] else {
            panic!("row");
        };
        assert_eq!(row.get("name"), Some(&Value::Str("Ada".to_owned())));
        let _ = fs::remove_dir_all(&dir);
    }
}
