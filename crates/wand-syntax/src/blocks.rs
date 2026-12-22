use crate::Span;
use crate::ast::{Stmt, StmtKind};
use crate::error::SyntaxError;
use crate::shape::{Line, LineKind};

pub struct AnnotatedLine {
    pub line: Line,
    pub leading: Vec<String>,
    pub trailing: Option<String>,
}

enum Stop {
    Else {
        leading: Vec<String>,
        trailing: Option<String>,
    },
    End {
        leading: Vec<String>,
        trailing: Option<String>,
    },
    Eof,
}

pub fn assemble(lines: Vec<AnnotatedLine>) -> Result<Vec<Stmt>, SyntaxError> {
    let mut index = 0;
    let (stmts, stop) = assemble_until(&lines, &mut index, false)?;
    match stop {
        Stop::Eof => Ok(stmts),
        Stop::Else { .. } => Err(SyntaxError::new(
            span_at(&lines, index),
            "else without if or try",
        )),
        Stop::End { .. } => Err(SyntaxError::new(
            span_at(&lines, index),
            "end without a block",
        )),
    }
}

fn assemble_until(
    lines: &[AnnotatedLine],
    index: &mut usize,
    in_block: bool,
) -> Result<(Vec<Stmt>, Stop), SyntaxError> {
    let mut stmts = Vec::new();
    let mut seen_fn = false;
    while *index < lines.len() {
        let line = &lines[*index];
        match &line.line.kind {
            LineKind::Else => {
                if !in_block {
                    return Err(SyntaxError::new(
                        line.line.span.clone(),
                        "else without if or try",
                    ));
                }
                let stop = Stop::Else {
                    leading: line.leading.clone(),
                    trailing: line.trailing.clone(),
                };
                *index += 1;
                return Ok((stmts, stop));
            }
            LineKind::End => {
                if !in_block {
                    return Err(SyntaxError::new(
                        line.line.span.clone(),
                        "end without a block",
                    ));
                }
                let stop = Stop::End {
                    leading: line.leading.clone(),
                    trailing: line.trailing.clone(),
                };
                *index += 1;
                return Ok((stmts, stop));
            }
            LineKind::If(cond) => {
                let header = line;
                let span = header.line.span.clone();
                let leading = header.leading.clone();
                let trailing = header.trailing.clone();
                let cond = cond.clone();
                *index += 1;
                let (then_body, stop) = assemble_until(lines, index, true)?;
                let (else_body, else_leading, else_trailing, end_leading, end_trailing) = match stop
                {
                    Stop::Else { leading, trailing } => {
                        let (body, stop) = assemble_until(lines, index, true)?;
                        match stop {
                            Stop::End {
                                leading: end_leading,
                                trailing: end_trailing,
                            } => (body, leading, trailing, end_leading, end_trailing),
                            Stop::Else { .. } => {
                                return Err(SyntaxError::new(span, "if has two else branches"));
                            }
                            Stop::Eof => {
                                return Err(SyntaxError::new(span, "unclosed if"));
                            }
                        }
                    }
                    Stop::End { leading, trailing } => {
                        (Vec::new(), Vec::new(), None, leading, trailing)
                    }
                    Stop::Eof => return Err(SyntaxError::new(span, "unclosed if")),
                };
                stmts.push(Stmt {
                    span,
                    leading,
                    trailing,
                    kind: StmtKind::If {
                        cond,
                        then_body,
                        else_body,
                        else_leading,
                        else_trailing,
                        end_leading,
                        end_trailing,
                    },
                });
            }
            LineKind::RepeatCount { count, index: name } => {
                let span = line.line.span.clone();
                let leading = line.leading.clone();
                let trailing = line.trailing.clone();
                let count = count.clone();
                let name = name.clone();
                *index += 1;
                let (body, stop) = assemble_until(lines, index, true)?;
                let (end_leading, end_trailing) = end_of("repeat", &span, stop)?;
                stmts.push(Stmt {
                    span,
                    leading,
                    trailing,
                    kind: StmtKind::RepeatCount {
                        count,
                        index: name,
                        body,
                        end_leading,
                        end_trailing,
                    },
                });
            }
            LineKind::For {
                first,
                second,
                iterable,
            } => {
                let span = line.line.span.clone();
                let leading = line.leading.clone();
                let trailing = line.trailing.clone();
                let first = first.clone();
                let second = second.clone();
                let iterable = iterable.clone();
                *index += 1;
                let (body, stop) = assemble_until(lines, index, true)?;
                let (end_leading, end_trailing) = end_of("for", &span, stop)?;
                stmts.push(Stmt {
                    span,
                    leading,
                    trailing,
                    kind: StmtKind::For {
                        first,
                        second,
                        iterable,
                        body,
                        end_leading,
                        end_trailing,
                    },
                });
            }
            LineKind::Try => {
                let span = line.line.span.clone();
                let leading = line.leading.clone();
                let trailing = line.trailing.clone();
                *index += 1;
                let (body, stop) = assemble_until(lines, index, true)?;
                let (else_body, else_leading, else_trailing, end_leading, end_trailing) = match stop
                {
                    Stop::Else { leading, trailing } => {
                        let (else_body, stop) = assemble_until(lines, index, true)?;
                        match stop {
                            Stop::End {
                                leading: end_leading,
                                trailing: end_trailing,
                            } => (else_body, leading, trailing, end_leading, end_trailing),
                            Stop::Else { .. } => {
                                return Err(SyntaxError::new(span, "try has two else branches"));
                            }
                            Stop::Eof => {
                                return Err(SyntaxError::new(span, "unclosed try"));
                            }
                        }
                    }
                    Stop::End { .. } => {
                        return Err(SyntaxError::new(span, "try needs else"));
                    }
                    Stop::Eof => return Err(SyntaxError::new(span, "unclosed try")),
                };
                stmts.push(Stmt {
                    span,
                    leading,
                    trailing,
                    kind: StmtKind::Try {
                        body,
                        else_body,
                        else_leading,
                        else_trailing,
                        end_leading,
                        end_trailing,
                    },
                });
            }
            LineKind::RepeatWhile(cond) => {
                let span = line.line.span.clone();
                let leading = line.leading.clone();
                let trailing = line.trailing.clone();
                let cond = cond.clone();
                *index += 1;
                let (body, stop) = assemble_until(lines, index, true)?;
                let (end_leading, end_trailing) = end_of("repeat", &span, stop)?;
                stmts.push(Stmt {
                    span,
                    leading,
                    trailing,
                    kind: StmtKind::RepeatWhile {
                        cond,
                        body,
                        end_leading,
                        end_trailing,
                    },
                });
            }
            LineKind::Fn { name, params } => {
                if in_block {
                    return Err(SyntaxError::new(
                        line.line.span.clone(),
                        "fn must be at the top level",
                    ));
                }
                let span = line.line.span.clone();
                let leading = line.leading.clone();
                let trailing = line.trailing.clone();
                let name = name.clone();
                let params = params.clone();
                *index += 1;
                let (body, stop) = assemble_until(lines, index, true)?;
                let (end_leading, end_trailing) = end_of("fn", &span, stop)?;
                seen_fn = true;
                stmts.push(Stmt {
                    span,
                    leading,
                    trailing,
                    kind: StmtKind::Fn {
                        name,
                        params,
                        body,
                        end_leading,
                        end_trailing,
                    },
                });
            }
            LineKind::Stmt(StmtKind::Local { .. }) if in_block => {
                return Err(SyntaxError::new(
                    line.line.span.clone(),
                    "local must appear before functions",
                ));
            }
            LineKind::Stmt(StmtKind::Local { .. }) if seen_fn => {
                return Err(SyntaxError::new(
                    line.line.span.clone(),
                    "local must appear before functions",
                ));
            }
            LineKind::Stmt(kind) => {
                stmts.push(Stmt {
                    span: line.line.span.clone(),
                    leading: line.leading.clone(),
                    trailing: line.trailing.clone(),
                    kind: kind.clone(),
                });
                *index += 1;
            }
        }
    }
    Ok((stmts, Stop::Eof))
}

fn end_of(
    name: &str,
    span: &Span,
    stop: Stop,
) -> Result<(Vec<String>, Option<String>), SyntaxError> {
    match stop {
        Stop::End { leading, trailing } => Ok((leading, trailing)),
        Stop::Else { .. } => Err(SyntaxError::new(
            span.clone(),
            format!("else is not allowed inside {name}"),
        )),
        Stop::Eof => Err(SyntaxError::new(span.clone(), format!("unclosed {name}"))),
    }
}

fn span_at(lines: &[AnnotatedLine], index: usize) -> Span {
    lines
        .get(index)
        .map(|line| line.line.span.clone())
        .unwrap_or(0..0)
}
