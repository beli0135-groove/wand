use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use wand_ir::Expr;
use wand_syntax::{BinOp, UnaryOp};

use crate::error::RuntimeError;

type Span = wand_syntax::Span;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Bool(bool),
    Str(String),
    List(Vec<Value>),
    Map(BTreeMap<String, Value>),
}

impl Value {
    pub fn as_text(&self) -> String {
        match self {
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

pub fn eval(
    expr: &Expr,
    vars: &HashMap<String, Value>,
    env: &HashMap<String, String>,
    span: &Span,
    source: &str,
) -> Result<Value, RuntimeError> {
    match expr {
        Expr::Int(value) => Ok(Value::Int(*value)),
        Expr::Bool(value) => Ok(Value::Bool(*value)),
        Expr::Var(name) => vars
            .get(name)
            .cloned()
            .ok_or_else(|| RuntimeError::new(span.clone(), format!("unknown variable ${name}"))),
        Expr::Env(name) => env_value(name, span, source, env).map(Value::Str),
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

fn binary(
    op: BinOp,
    left: &Expr,
    right: &Expr,
    vars: &HashMap<String, Value>,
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
    match op {
        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
            let (Value::Int(left), Value::Int(right)) = (&left, &right) else {
                return Err(RuntimeError::new(span.clone(), "arithmetic needs integers"));
            };
            let value = match op {
                BinOp::Add => left.checked_add(*right),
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

fn lookup<'a>(
    name: &str,
    vars: &'a HashMap<String, Value>,
    span: &Span,
) -> Result<&'a Value, RuntimeError> {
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
