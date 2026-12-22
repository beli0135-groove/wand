use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use wand_ir::Expr;
use wand_syntax::{BinOp, UnaryOp};

use crate::error::RuntimeError;

type Span = wand_syntax::Span;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Int(i64),
    Bool(bool),
    Str(String),
    List(Vec<Value>),
    Map(BTreeMap<String, Value>),
}

impl Value {
    pub fn as_text(&self) -> String {
        match self {
            Self::Null => "null".to_owned(),
            Self::Int(value) => value.to_string(),
            Self::Bool(value) => value.to_string(),
            Self::Str(value) => value.clone(),
            Self::List(items) => {
                let parts: Vec<_> = items.iter().map(Value::as_text).collect();
                format!("[{}]", parts.join(", "))
            }
            Self::Map(entries) => {
                let parts: Vec<_> = entries
                    .iter()
                    .map(|(key, value)| format!("{key}: {}", value.as_text()))
                    .collect();
                format!("{{{}}}", parts.join(", "))
            }
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Null => serde_json::Value::Null,
            Self::Int(value) => serde_json::json!(value),
            Self::Bool(value) => serde_json::json!(value),
            Self::Str(value) => serde_json::Value::String(value.clone()),
            Self::List(items) => {
                serde_json::Value::Array(items.iter().map(Value::to_json).collect())
            }
            Self::Map(entries) => serde_json::Value::Object(
                entries
                    .iter()
                    .map(|(key, value)| (key.clone(), value.to_json()))
                    .collect(),
            ),
        }
    }
}

/// Prints as `***` so a secret cannot leak through formatting.
pub struct SecretDisplay;

impl fmt::Display for SecretDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

pub struct Slots {
    values: Vec<Value>,
    scopes: Vec<HashMap<String, usize>>,
    file_locals: HashSet<String>,
    params: Vec<Value>,
}

impl Slots {
    pub fn new() -> Self {
        Self {
            values: Vec::new(),
            scopes: vec![HashMap::new()],
            file_locals: HashSet::new(),
            params: Vec::new(),
        }
    }

    pub fn set_params(&mut self, params: Vec<Value>) {
        self.params = params;
    }

    pub fn param(&self, index: u16) -> Option<&Value> {
        self.params.get(usize::from(index))
    }

    pub fn mark_local(&mut self, name: &str) {
        self.file_locals.insert(name.to_owned());
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        for scope in self.scopes.iter().rev() {
            if let Some(index) = scope.get(name) {
                return self.values.get(*index);
            }
        }
        None
    }

    pub fn assign(&mut self, name: &str, value: Value, in_fn: bool) {
        if let Some(index) = self
            .scopes
            .last()
            .and_then(|scope| scope.get(name))
            .copied()
        {
            self.values[index] = value;
            return;
        }
        if in_fn && !self.file_locals.contains(name) {
            self.bind_current(name, value);
            return;
        }
        if let Some(index) = self
            .scopes
            .first()
            .and_then(|scope| scope.get(name))
            .copied()
        {
            self.values[index] = value;
        } else {
            self.bind_root(name, value);
        }
    }

    pub fn bind_current(&mut self, name: &str, value: Value) {
        let index = self.values.len();
        self.values.push(value);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), index);
        }
    }

    fn bind_root(&mut self, name: &str, value: Value) {
        let index = self.values.len();
        self.values.push(value);
        if let Some(scope) = self.scopes.first_mut() {
            scope.insert(name.to_owned(), index);
        }
    }

    pub fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    pub fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    pub fn alias(&mut self, name: &str, target: &str) -> bool {
        let Some(index) = self.index_of(target) else {
            return false;
        };
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), index);
        }
        true
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        for scope in self.scopes.iter().rev() {
            if let Some(index) = scope.get(name) {
                return Some(*index);
            }
        }
        None
    }
}

impl Default for Slots {
    fn default() -> Self {
        Self::new()
    }
}

pub fn eval(
    expr: &Expr,
    vars: &Slots,
    env: &HashMap<String, String>,
    span: &Span,
    source: &str,
) -> Result<Value, RuntimeError> {
    match expr {
        Expr::Null => Ok(Value::Null),
        Expr::Int(value) => Ok(Value::Int(*value)),
        Expr::Bool(value) => Ok(Value::Bool(*value)),
        Expr::Call { .. } => Err(RuntimeError::new(
            span.clone(),
            "call is not evaluated here",
        )),
        Expr::Builtin { name, args } => {
            let mut values = Vec::with_capacity(args.len());
            for arg in args {
                values.push(eval(arg, vars, env, span, source)?);
            }
            apply_builtin(name, &values, span)
        }
        Expr::Var(name) => vars
            .get(name)
            .cloned()
            .ok_or_else(|| RuntimeError::new(span.clone(), format!("unknown variable ${name}"))),
        Expr::Env(name) => env_value(name, span, source, env).map(Value::Str),
        Expr::Param(index) => vars.param(*index).cloned().ok_or_else(|| {
            RuntimeError::new(span.clone(), format!("parameter {index} is not set"))
        }),
        Expr::String(parts) => {
            let mut text = String::new();
            for part in parts {
                match part {
                    wand_ir::Part::Lit(lit) => text.push_str(lit),
                    wand_ir::Part::Var(name) => {
                        text.push_str(&lookup(name, vars, span)?.as_text());
                    }
                    wand_ir::Part::Env(name) => {
                        text.push_str(&env_value(name, span, source, env)?);
                    }
                    wand_ir::Part::Group(inner) => {
                        text.push_str(&eval(inner, vars, env, span, source)?.as_text());
                    }
                }
            }
            Ok(Value::Str(text))
        }
        Expr::List(items) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                values.push(eval(item, vars, env, span, source)?);
            }
            Ok(Value::List(values))
        }
        Expr::Map(entries) => {
            let mut values = BTreeMap::new();
            for (key, value) in entries {
                values.insert(key.clone(), eval(value, vars, env, span, source)?);
            }
            Ok(Value::Map(values))
        }
        Expr::Now => Ok(Value::Str(now_text())),
        Expr::Field { base, field } => {
            let value = eval(base, vars, env, span, source)?;
            match value {
                Value::Map(map) => map.get(field).cloned().ok_or_else(|| {
                    RuntimeError::new(span.clone(), format!("map has no field {field}"))
                }),
                _ => Err(RuntimeError::new(span.clone(), "field access needs a map")),
            }
        }
        Expr::Index { base, index } => {
            let value = eval(base, vars, env, span, source)?;
            let Value::List(items) = value else {
                return Err(RuntimeError::new(span.clone(), "index needs a list"));
            };
            let index = match eval(index, vars, env, span, source)? {
                Value::Int(index) => index,
                _ => {
                    return Err(RuntimeError::new(
                        span.clone(),
                        "non-integer value used where a number is required",
                    ));
                }
            };
            let Some(index) = usize::try_from(index)
                .ok()
                .filter(|index| *index < items.len())
            else {
                return Err(RuntimeError::new(
                    span.clone(),
                    "list index is out of range",
                ));
            };
            Ok(items[index].clone())
        }
        Expr::Unary { op, expr } => {
            let value = eval(expr, vars, env, span, source)?;
            match op {
                UnaryOp::Not => match value {
                    Value::Bool(flag) => Ok(Value::Bool(!flag)),
                    _ => Err(RuntimeError::new(span.clone(), "not expects a bool")),
                },
            }
        }
        Expr::Binary { op, left, right } => binary(*op, left, right, vars, env, span, source),
    }
}

pub fn apply_builtin(name: &str, args: &[Value], span: &Span) -> Result<Value, RuntimeError> {
    let text = |index: usize| -> Result<String, RuntimeError> {
        match args.get(index) {
            Some(Value::Str(value)) => Ok(value.clone()),
            Some(value) => Ok(value.as_text()),
            None => Err(RuntimeError::new(
                span.clone(),
                format!("{name} expects more arguments"),
            )),
        }
    };
    let need_str = |index: usize| -> Result<&str, RuntimeError> {
        match args.get(index) {
            Some(Value::Str(value)) => Ok(value),
            Some(_) => Err(RuntimeError::new(
                span.clone(),
                format!("{name} needs a string"),
            )),
            None => Err(RuntimeError::new(
                span.clone(),
                format!("{name} expects more arguments"),
            )),
        }
    };
    match name {
        "len" => match args.first() {
            Some(Value::List(items)) => Ok(Value::Int(items.len() as i64)),
            Some(Value::Map(map)) => Ok(Value::Int(map.len() as i64)),
            Some(Value::Str(text)) => Ok(Value::Int(text.chars().count() as i64)),
            _ => Err(RuntimeError::new(
                span.clone(),
                "len needs a list, map or string",
            )),
        },
        "keys" => match args.first() {
            Some(Value::Map(map)) => Ok(Value::List(map.keys().cloned().map(Value::Str).collect())),
            _ => Err(RuntimeError::new(span.clone(), "keys needs a map")),
        },
        "has" => match (args.first(), args.get(1)) {
            (Some(Value::Map(map)), Some(key)) => Ok(Value::Bool(map.contains_key(&key.as_text()))),
            (Some(Value::List(items)), Some(value)) => Ok(Value::Bool(items.contains(value))),
            _ => Err(RuntimeError::new(span.clone(), "has needs a map or a list")),
        },
        "trim" => Ok(Value::Str(need_str(0)?.trim().to_owned())),
        "trim_start" => Ok(Value::Str(need_str(0)?.trim_start().to_owned())),
        "trim_end" => Ok(Value::Str(need_str(0)?.trim_end().to_owned())),
        "split" => {
            let source = need_str(0)?;
            let sep = need_str(1)?;
            if sep.is_empty() {
                return Err(RuntimeError::new(span.clone(), "split separator is empty"));
            }
            Ok(Value::List(
                source
                    .split(sep)
                    .map(|part| Value::Str(part.to_owned()))
                    .collect(),
            ))
        }
        "join" => match args.first() {
            Some(Value::List(items)) => {
                let sep = need_str(1)?;
                Ok(Value::Str(
                    items
                        .iter()
                        .map(Value::as_text)
                        .collect::<Vec<_>>()
                        .join(sep),
                ))
            }
            _ => Err(RuntimeError::new(span.clone(), "join needs a list")),
        },
        "contains" => Ok(Value::Bool(need_str(0)?.contains(need_str(1)?))),
        "starts_with" => Ok(Value::Bool(need_str(0)?.starts_with(need_str(1)?))),
        "ends_with" => Ok(Value::Bool(need_str(0)?.ends_with(need_str(1)?))),
        "replace" => Ok(Value::Str(need_str(0)?.replace(need_str(1)?, need_str(2)?))),
        "lower" => Ok(Value::Str(need_str(0)?.to_lowercase())),
        "upper" => Ok(Value::Str(need_str(0)?.to_uppercase())),
        "substr" => {
            let source = need_str(0)?;
            let start = match args.get(1) {
                Some(Value::Int(value)) => *value,
                _ => {
                    return Err(RuntimeError::new(
                        span.clone(),
                        "substr start must be an integer",
                    ));
                }
            };
            let len = match args.get(2) {
                Some(Value::Int(value)) => *value,
                _ => {
                    return Err(RuntimeError::new(
                        span.clone(),
                        "substr length must be an integer",
                    ));
                }
            };
            if len < 0 {
                return Err(RuntimeError::new(
                    span.clone(),
                    "substr length must not be negative",
                ));
            }
            let chars: Vec<char> = source.chars().collect();
            let count = chars.len() as i64;
            let mut from = if start < 0 { count + start } else { start };
            if from < 0 {
                from = 0;
            }
            if from > count {
                from = count;
            }
            let mut to = from + len;
            if to > count {
                to = count;
            }
            Ok(Value::Str(
                chars[from as usize..to as usize].iter().collect(),
            ))
        }
        "int" => {
            let raw = text(0)?;
            raw.parse::<i64>()
                .map(Value::Int)
                .map_err(|_| RuntimeError::new(span.clone(), format!("cannot parse integer {raw}")))
        }
        "str" => match args.first() {
            Some(value) => Ok(Value::Str(value.as_text())),
            None => Err(RuntimeError::new(
                span.clone(),
                "str expects more arguments",
            )),
        },
        "regex_match" | "regex_find" | "regex_groups" | "regex_find_all" | "regex_replace" => {
            apply_regex(name, args, span)
        }
        _ => Err(RuntimeError::new(
            span.clone(),
            format!("unknown function {name}"),
        )),
    }
}

fn binary(
    op: BinOp,
    left: &Expr,
    right: &Expr,
    vars: &Slots,
    env: &HashMap<String, String>,
    span: &Span,
    source: &str,
) -> Result<Value, RuntimeError> {
    if matches!(op, BinOp::And | BinOp::Or) {
        let left = eval(left, vars, env, span, source)?;
        let Value::Bool(flag) = left else {
            return Err(RuntimeError::new(span.clone(), "and and or expect bools"));
        };
        if matches!(op, BinOp::And) && !flag {
            return Ok(Value::Bool(false));
        }
        if matches!(op, BinOp::Or) && flag {
            return Ok(Value::Bool(true));
        }
        let right = eval(right, vars, env, span, source)?;
        return match right {
            Value::Bool(flag) => Ok(Value::Bool(flag)),
            _ => Err(RuntimeError::new(span.clone(), "and and or expect bools")),
        };
    }
    let left = eval(left, vars, env, span, source)?;
    let right = eval(right, vars, env, span, source)?;
    combine(op, left, right, span)
}

pub fn combine(op: BinOp, left: Value, right: Value, span: &Span) -> Result<Value, RuntimeError> {
    match op {
        BinOp::Add => add_values(&left, &right, span),
        BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
            let (Value::Int(left), Value::Int(right)) = (&left, &right) else {
                return Err(RuntimeError::new(span.clone(), "arithmetic needs integers"));
            };
            let value = match op {
                BinOp::Sub => left.checked_sub(*right),
                BinOp::Mul => left.checked_mul(*right),
                BinOp::Div => left.checked_div(*right),
                BinOp::Rem => left.checked_rem(*right),
                _ => None,
            };
            value
                .map(Value::Int)
                .ok_or_else(|| RuntimeError::new(span.clone(), "integer arithmetic failed"))
        }
        BinOp::Eq => Ok(Value::Bool(left == right)),
        BinOp::Ne => Ok(Value::Bool(left != right)),
        BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => {
            let (Value::Int(left), Value::Int(right)) = (&left, &right) else {
                return Err(RuntimeError::new(span.clone(), "comparison needs integers"));
            };
            let flag = match op {
                BinOp::Lt => left < right,
                BinOp::Gt => left > right,
                BinOp::Le => left <= right,
                BinOp::Ge => left >= right,
                _ => false,
            };
            Ok(Value::Bool(flag))
        }
        BinOp::And | BinOp::Or => unreachable!(),
    }
}

fn apply_regex(name: &str, args: &[Value], span: &Span) -> Result<Value, RuntimeError> {
    let text = regex_arg(name, args, 0, span)?;
    let pattern = regex_arg(name, args, 1, span)?;
    let compiled = regex::Regex::new(&pattern).map_err(|err| {
        RuntimeError::new(span.clone(), format!("{name} has an invalid regex: {err}"))
    })?;
    match name {
        "regex_match" => Ok(Value::Bool(compiled.is_match(&text))),
        "regex_find" => Ok(match compiled.find(&text) {
            Some(found) => Value::Str(found.as_str().to_owned()),
            None => Value::Null,
        }),
        "regex_groups" => Ok(match compiled.captures(&text) {
            None => Value::Null,
            Some(caps) => {
                let mut items = Vec::with_capacity(caps.len());
                for index in 0..caps.len() {
                    items.push(match caps.get(index) {
                        Some(found) => Value::Str(found.as_str().to_owned()),
                        None => Value::Null,
                    });
                }
                Value::List(items)
            }
        }),
        "regex_find_all" => Ok(Value::List(
            compiled
                .find_iter(&text)
                .map(|found| Value::Str(found.as_str().to_owned()))
                .collect(),
        )),
        "regex_replace" => {
            let replacement = regex_arg(name, args, 2, span)?;
            Ok(Value::Str(
                compiled
                    .replace_all(&text, replacement.as_str())
                    .into_owned(),
            ))
        }
        _ => Err(RuntimeError::new(
            span.clone(),
            format!("unknown function {name}"),
        )),
    }
}

fn regex_arg(
    name: &str,
    args: &[Value],
    index: usize,
    span: &Span,
) -> Result<String, RuntimeError> {
    match args.get(index) {
        Some(Value::List(_) | Value::Map(_)) => Err(RuntimeError::new(
            span.clone(),
            format!("{name} needs a string"),
        )),
        Some(value) => Ok(value.as_text()),
        None => Err(RuntimeError::new(
            span.clone(),
            format!("{name} expects more arguments"),
        )),
    }
}

fn add_values(left: &Value, right: &Value, span: &Span) -> Result<Value, RuntimeError> {
    if matches!(
        left,
        Value::Bool(_) | Value::Null | Value::List(_) | Value::Map(_)
    ) || matches!(
        right,
        Value::Bool(_) | Value::Null | Value::List(_) | Value::Map(_)
    ) {
        let message = if matches!(left, Value::Bool(_) | Value::Null)
            || matches!(right, Value::Bool(_) | Value::Null)
        {
            "null, true, and false cannot be used with +"
        } else {
            "+ expects a number or text"
        };
        return Err(RuntimeError::new(span.clone(), message));
    }
    if let (Some(left), Some(right)) = (as_number(left), as_number(right)) {
        return left
            .checked_add(right)
            .map(Value::Int)
            .ok_or_else(|| RuntimeError::new(span.clone(), "integer arithmetic failed"));
    }
    Ok(Value::Str(format!("{}{}", left.as_text(), right.as_text())))
}

fn as_number(value: &Value) -> Option<i64> {
    match value {
        Value::Int(value) => Some(*value),
        Value::Str(text) => numeric_text(text),
        _ => None,
    }
}

pub fn argument_value(text: &str) -> Value {
    match numeric_text(text) {
        Some(value) => Value::Int(value),
        None => Value::Str(text.to_owned()),
    }
}

fn numeric_text(text: &str) -> Option<i64> {
    let (neg, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let value: i64 = digits.parse().ok()?;
    if neg {
        value.checked_neg()
    } else {
        Some(value)
    }
}

fn lookup<'a>(name: &str, vars: &'a Slots, span: &Span) -> Result<&'a Value, RuntimeError> {
    vars.get(name)
        .ok_or_else(|| RuntimeError::new(span.clone(), format!("unknown variable ${name}")))
}

pub fn now_text() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|dur| dur.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    let time = secs % 86_400;
    let hour = time / 3600;
    let minute = (time % 3600) / 60;
    let second = time % 60;
    let (year, month, day) = civil_date(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn civil_date(days: u64) -> (i32, u32, u32) {
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    (year as i32, month as u32, day as u32)
}

fn env_value(
    name: &str,
    span: &Span,
    source: &str,
    env: &HashMap<String, String>,
) -> Result<String, RuntimeError> {
    env.get(name).cloned().ok_or_else(|| {
        let line = source[..span.start.min(source.len())]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count()
            + 1;
        RuntimeError::new(
            span.clone(),
            format!("environment variable {name} is not set (line {line})"),
        )
    })
}
