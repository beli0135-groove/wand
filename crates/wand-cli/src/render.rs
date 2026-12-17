use std::io::Write;
use std::ops::Range;

use ariadne::{Label, Report, ReportKind, Source};

pub fn render_error(path: &str, source: &str, span: Range<usize>, message: &str) -> String {
    let span = clamp(source, span);
    let mut buffer = Vec::new();
    let report = Report::build(ReportKind::Error, span.clone())
        .with_message(message)
        .with_label(Label::new(span).with_message(message))
        .finish();
    if report.write(Source::from(source), &mut buffer).is_err() {
        let _ = write!(buffer, "{path}: {message}");
    }
    String::from_utf8(buffer).unwrap_or_else(|_| format!("{path}: {message}"))
}

fn clamp(source: &str, span: Range<usize>) -> Range<usize> {
    let len = source.len();
    let start = span.start.min(len);
    let mut end = span.end.max(start).min(len);
    if start == end && start < len {
        end = (start + 1).min(len);
    }
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_includes_the_source_line() {
        let text = render_error("invoice.wand", "web.click\n", 0..9, "missing selector");
        assert!(text.contains("missing selector"));
        assert!(text.contains("web.click"));
    }
}
