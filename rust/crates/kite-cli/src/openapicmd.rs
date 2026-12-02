//! `kite openapi`: print the API description.
//!
//! The document itself is the one `GET /api/v1/openapi.json` serves, kept as
//! this crate's asset and stamped with this build's version -- see
//! [`crate::openapi`]. What differs between the two doors is the shape: a
//! client generating from an HTTP response reads compact JSON, and a person
//! reading a terminal wants it indented. Go's side writes the difference down
//! as `json.Marshal` on one door and `json.MarshalIndent` on the other.
//!
//! So this file does not build the document again. It indents the bytes that
//! are already the Go side's own output, and re-indenting is the one operation
//! that can be done here without reordering anything: a `serde_json` round trip
//! through `Value` would sort the keys of every object, and Go writes structs
//! in declaration order and maps in sorted order, so the two would agree on
//! some objects and disagree on others. Here the bytes are walked once and
//! whitespace is added where Go adds it, which leaves the order the Go side
//! chose exactly where it was.

use std::process::ExitCode;

use clap::Args;

use crate::openapi;

/// `kite openapi`: print the API description.
#[derive(Debug, Args)]
pub struct Openapi {}

pub fn run(_cmd: Openapi, _json: bool) -> ExitCode {
    // `-j` changes nothing here: the answer is JSON because the command's
    // whole purpose is a machine-readable document, and a `--json` that
    // changed its shape would be the one flag in this CLI that made output
    // less useful by being passed.
    match indent(&openapi::body()) {
        Ok(text) => {
            // Go writes the document and a newline, which `printf` adds.
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("kite: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Indents a compact JSON document the way `json.MarshalIndent` does: two
/// spaces per level, `{` and `[` opening a line, `}` and `]` closing one, and
/// a comma followed by a newline -- but no space after a colon.
///
/// The order of every token is the input's order: this adds whitespace and
/// changes nothing else, which is what makes it reproduce Go's `MarshalIndent`
/// byte for byte from Go's `Marshal` output.
pub fn indent(compact: &str) -> Result<String, String> {
    let mut out = String::with_capacity(compact.len() * 2);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    // The container opened on the current line, which says whether a closing
    // bracket owns a line of its own: `{}` was written in one and must close in
    // one.
    let mut opened_empty = false;

    for c in compact.chars() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
                opened_empty = false;
            }
            continue;
        }

        match c {
            '"' => {
                in_string = true;
                opened_empty = false;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                depth += 1;
                opened_empty = true;
                out.push('\n');
                push_indent(&mut out, depth);
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                if opened_empty {
                    // `{}` and `[]` stay on one line, and the newline and
                    // indent the opening bracket wrote are taken back.
                    pop_blank_line(&mut out);
                } else {
                    out.push('\n');
                    push_indent(&mut out, depth);
                }
                out.push(c);
                opened_empty = false;
            }
            ',' => {
                out.push(',');
                out.push('\n');
                push_indent(&mut out, depth);
                opened_empty = false;
            }
            ':' => {
                out.push(':');
                // Go's indent writes no space after a colon.
                out.push(' ');
                opened_empty = false;
            }
            c if c.is_whitespace() => {
                // Compact input has none between tokens; one that does is
                // normalised rather than passed through.
            }
            c => {
                out.push(c);
                opened_empty = false;
            }
        }
    }

    if in_string {
        return Err("the document ends inside a string".to_owned());
    }
    Ok(out)
}

/// Takes back the newline and indentation an opening bracket wrote, for the
/// container it opened and closes on the same line.
fn pop_blank_line(out: &mut String) {
    while let Some(last) = out.pop() {
        if last == '\n' {
            return;
        }
    }
}

fn push_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

#[cfg(test)]
mod tests {
    use super::indent;

    #[test]
    fn an_empty_container_stays_on_one_line() {
        assert_eq!(indent("{}").unwrap(), "{}");
        assert_eq!(indent("[]").unwrap(), "[]");
        assert_eq!(indent("[{},[]]").unwrap(), "[\n  {},\n  []\n]");
    }

    #[test]
    fn members_are_one_per_line_and_a_colon_keeps_its_space() {
        assert_eq!(
            indent(r#"{"a":1,"b":[1,2]}"#).unwrap(),
            "{\n  \"a\": 1,\n  \"b\": [\n    1,\n    2\n  ]\n}"
        );
    }

    #[test]
    fn what_a_string_holds_is_not_layout() {
        // Braces, colons and commas inside a string are the string.
        assert_eq!(
            indent(r#"{"a":"{,:}"}"#).unwrap(),
            "{\n  \"a\": \"{,:}\"\n}"
        );
    }

    #[test]
    fn an_escaped_quote_does_not_end_a_string() {
        assert_eq!(
            indent(r#"{"a":"x\"y"}"#).unwrap(),
            "{\n  \"a\": \"x\\\"y\"\n}"
        );
    }

    #[test]
    fn the_order_of_members_is_the_inputs() {
        // The whole reason this is not a `serde_json` round trip: `b` before
        // `a` stays that way.
        assert_eq!(
            indent(r#"{"b":1,"a":2}"#).unwrap(),
            "{\n  \"b\": 1,\n  \"a\": 2\n}"
        );
    }
}
