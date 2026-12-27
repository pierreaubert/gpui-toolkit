use serde::{Serialize, Serializer, ser::SerializeStruct};
use std::fmt::{self, Write as _};

/// A style token in a shape compatible with Style Dictionary export.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignToken {
    pub name: String,
    pub path: Vec<&'static str>,
    pub value: String,
    pub token_type: &'static str,
}

impl DesignToken {
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl Serialize for DesignToken {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut state = serializer.serialize_struct("DesignToken", 4)?;
        state.serialize_field("name", &self.name())?;
        state.serialize_field("path", &self.path)?;
        state.serialize_field("value", &self.value)?;
        state.serialize_field("token_type", &self.token_type)?;
        state.end()
    }
}

/// `fmt::Write` adapter that escapes JSON string characters (`\`, `"`, and
/// control characters `< 0x20`) directly into a target buffer without
/// allocating intermediate `String`s.
struct JsonStringEscaper<'a>(&'a mut String);

impl fmt::Write for JsonStringEscaper<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for ch in s.chars() {
            match ch {
                '\\' => self.0.push_str("\\\\"),
                '"' => self.0.push_str("\\\""),
                '\x08' => self.0.push_str("\\b"),
                '\x0c' => self.0.push_str("\\f"),
                '\n' => self.0.push_str("\\n"),
                '\r' => self.0.push_str("\\r"),
                '\t' => self.0.push_str("\\t"),
                c if u32::from(c) < 0x20 => {
                    write!(self.0, "\\u{:04x}", u32::from(c))?;
                }
                _ => self.0.push(ch),
            }
        }
        Ok(())
    }
}

/// Stream a single CSS custom property declaration directly into `out`.
pub(super) fn write_css_token(
    out: &mut String,
    name: &str,
    value: &dyn fmt::Display,
    token_type: &str,
) {
    out.push_str("  --");
    for ch in name.chars() {
        out.push(if ch == '.' || ch == '_' { '-' } else { ch });
    }
    out.push_str(": ");
    let _ = write!(out, "{value}");
    match token_type {
        "dimension" => out.push_str("px;\n"),
        "duration" => out.push_str("ms;\n"),
        _ => out.push_str(";\n"),
    }
}

/// Stream a single Tailwind JSON key/value entry directly into `out`.
pub(super) fn write_tailwind_token(
    out: &mut String,
    name: &str,
    value: &dyn fmt::Display,
    token_type: &str,
) {
    out.push('"');
    out.push_str(name);
    out.push_str("\": ");
    match token_type {
        "number" | "dimension" | "duration" | "boolean" => {
            let _ = write!(out, "{value}");
        }
        _ => {
            out.push('"');
            let _ = write!(JsonStringEscaper(out), "{value}");
            out.push('"');
        }
    }
}

pub(super) fn token(
    path: &'static str,
    value: impl ToString,
    token_type: &'static str,
) -> DesignToken {
    let path_vec: Vec<&'static str> = match path.split_once('.') {
        Some((head, tail)) if !tail.contains('.') => vec![head, tail],
        _ => path.split('.').collect(),
    };
    let name = path.to_owned();
    DesignToken {
        name,
        path: path_vec,
        value: value.to_string(),
        token_type,
    }
}
