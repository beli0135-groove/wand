use std::collections::BTreeMap;
use std::time::Duration;

use wand_ir::HttpReq;

use crate::read;
use crate::value::Value;

const SECRET_HEADERS: [&str; 3] = ["authorization", "cookie", "x-api-key"];

pub struct HttpOutcome {
    pub value: Value,
    pub trace: String,
}

pub fn dry_response(url: &str, json: bool) -> Value {
    response_map(0, url, BTreeMap::new(), String::new(), json, None)
}

pub fn request(
    req: &HttpReq,
    url: &str,
    headers: &[(String, String)],
    query: &[(String, String)],
    body: Option<&str>,
    json_body: Option<&Value>,
    env: &std::collections::HashMap<String, String>,
) -> Result<HttpOutcome, String> {
    let target = with_query(url, query);
    let mut payload = body.map(str::to_owned);
    let mut header_pairs = headers.to_vec();
    if let Some(value) = json_body {
        payload = Some(value.to_json().to_string());
        if !header_pairs
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        {
            header_pairs.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
    }
    let trace = mask_text(
        &format!("http.{} {} into ${}", req.method.as_str(), target, req.into),
        env,
        &header_pairs,
    );
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_millis(req.timeout.as_millis()))
        .redirects(if req.follow { 8 } else { 0 })
        .build();
    let mut call = agent.request(method_name(req.method), &target);
    for (name, value) in &header_pairs {
        call = call.set(name, value);
    }
    let result = match payload.as_deref() {
        Some(text) => call.send_string(text),
        None => call.call(),
    };
    let response = match result {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(err)) => {
            return Err(mask_text(
                &format!("http request failed: {err}"),
                env,
                &header_pairs,
            ));
        }
    };
    let status = i64::from(response.status());
    let final_url = response.get_url().to_owned();
    let mut header_map = BTreeMap::new();
    for name in response.headers_names() {
        if let Some(value) = response.header(&name) {
            header_map.insert(name.to_ascii_lowercase(), Value::Str(value.to_owned()));
        }
    }
    let body_text = response.into_string().map_err(|err| {
        mask_text(
            &format!("http response is not readable: {err}"),
            env,
            &header_pairs,
        )
    })?;
    let json_value = if req.json {
        Some(
            read::parse_json(&body_text, req.floats_error)
                .map_err(|err| mask_text(&err, env, &header_pairs))?,
        )
    } else {
        None
    };
    if req.fail && !(200..300).contains(&status) {
        return Err(mask_text(
            &format!("http status {status}"),
            env,
            &header_pairs,
        ));
    }
    Ok(HttpOutcome {
        value: response_map(
            status, &final_url, header_map, body_text, req.json, json_value,
        ),
        trace,
    })
}

pub fn parse_header_line(line: &str) -> Result<(String, String), String> {
    let Some((name, value)) = line.split_once(':') else {
        return Err(format!("header expects Name: Value, got {line}"));
    };
    let name = name.trim();
    if name.is_empty() {
        return Err("header name is empty".to_owned());
    }
    Ok((name.to_owned(), value.trim().to_owned()))
}

pub fn mask_text(
    text: &str,
    env: &std::collections::HashMap<String, String>,
    headers: &[(String, String)],
) -> String {
    let mut out = text.to_owned();
    for (name, value) in headers {
        if SECRET_HEADERS
            .iter()
            .any(|secret| name.eq_ignore_ascii_case(secret))
            && !value.is_empty()
        {
            out = out.replace(value, "***");
        }
    }
    let mut secrets: Vec<&String> = env.values().filter(|value| value.len() >= 4).collect();
    secrets.sort_by_key(|value| std::cmp::Reverse(value.len()));
    for secret in secrets {
        if !secret.is_empty() {
            out = out.replace(secret, "***");
        }
    }
    out
}

fn method_name(method: wand_syntax::HttpMethod) -> &'static str {
    match method {
        wand_syntax::HttpMethod::Get => "GET",
        wand_syntax::HttpMethod::Post => "POST",
        wand_syntax::HttpMethod::Put => "PUT",
        wand_syntax::HttpMethod::Patch => "PATCH",
        wand_syntax::HttpMethod::Delete => "DELETE",
        wand_syntax::HttpMethod::Head => "HEAD",
    }
}

fn with_query(url: &str, query: &[(String, String)]) -> String {
    if query.is_empty() {
        return url.to_owned();
    }
    let mut out = url.to_owned();
    out.push(if url.contains('?') { '&' } else { '?' });
    for (index, (key, value)) in query.iter().enumerate() {
        if index > 0 {
            out.push('&');
        }
        out.push_str(&encode(key));
        out.push('=');
        out.push_str(&encode(value));
    }
    out
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn response_map(
    status: i64,
    url: &str,
    headers: BTreeMap<String, Value>,
    body: String,
    json: bool,
    json_value: Option<Value>,
) -> Value {
    let mut map = BTreeMap::new();
    map.insert("status".to_owned(), Value::Int(status));
    map.insert("ok".to_owned(), Value::Bool((200..300).contains(&status)));
    map.insert("url".to_owned(), Value::Str(url.to_owned()));
    map.insert("headers".to_owned(), Value::Map(headers));
    map.insert("body".to_owned(), Value::Str(body));
    if json {
        map.insert("json".to_owned(), json_value.unwrap_or(Value::Null));
    }
    Value::Map(map)
}
