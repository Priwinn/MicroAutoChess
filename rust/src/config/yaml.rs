//! Minimal YAML subset parser for the repository's Hydra YAML configuration
//! files (block mappings/sequences, inline `[]`/`{}`, quoted/plain scalars,
//! comments). Produces `serde_json::Value` so existing GameParams JSON
//! deserialization/default merging can consume YAML configs unchanged.

use serde_json::{Map, Number, Value};

#[derive(Clone, Debug)]
struct Line {
    indent: usize,
    text: String,
}

fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;
    for i in 0..bytes.len() {
        let c = bytes[i] as char;
        if in_double {
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            continue;
        }
        match c {
            '"' => in_double = true,
            '\'' => {
                if i > 0 && bytes[i - 1] == b' ' {
                    in_single = true;
                }
            }
            '#' if i == 0 || bytes[i - 1].is_ascii_whitespace() => return &line[..i],
            _ => {}
        }
    }
    line
}

fn preprocess(input: &str) -> Result<Vec<Line>, String> {
    let mut lines = Vec::new();
    for (idx, raw) in input.lines().enumerate() {
        let raw = raw.trim_end_matches('\r');
        let cleaned = strip_comment(raw).trim_end();
        if cleaned.trim().is_empty() {
            continue;
        }
        let trimmed = cleaned.trim_start();
        if trimmed == "---" || trimmed == "..." {
            continue;
        }
        let indent = cleaned.len() - trimmed.len();
        if trimmed.contains('\t') {
            return Err(format!("yaml line {}: tabs are not supported for indentation", idx + 1));
        }
        lines.push(Line { indent, text: trimmed.to_string() });
    }
    Ok(lines)
}

fn split_key_rest(text: &str) -> Option<(&str, &str)> {
    let bytes = text.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;
    let mut depth = 0i32;
    for i in 0..bytes.len() {
        let c = bytes[i] as char;
        if in_double {
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            continue;
        }
        match c {
            '"' => in_double = true,
            '\'' if i == 0 => in_single = true,
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            ':' if depth == 0 => {
                let rest = &text[i + 1..];
                if rest.is_empty() || rest.starts_with(' ') {
                    return Some((text[..i].trim(), rest.trim()));
                }
            }
            _ => {}
        }
    }
    None
}

fn split_top_level(text: &str, sep: char) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;
    let mut depth = 0i32;
    for i in 0..bytes.len() {
        let c = bytes[i] as char;
        if in_double {
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            continue;
        }
        match c {
            '"' => in_double = true,
            '\'' => in_single = true,
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            _ if c == sep && depth == 0 => {
                parts.push(text[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim().to_string());
    parts
}

fn parse_scalar(text: &str) -> Result<Value, String> {
    let s = text.trim();
    if s.is_empty() || s == "null" || s == "~" {
        return Ok(Value::Null);
    }
    if s.starts_with('[') && s.ends_with(']') {
        let inner = s[1..s.len() - 1].trim();
        if inner.is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        let mut out = Vec::new();
        for part in split_top_level(inner, ',') {
            out.push(parse_scalar(&part)?);
        }
        return Ok(Value::Array(out));
    }
    if s.starts_with('{') && s.ends_with('}') {
        let inner = s[1..s.len() - 1].trim();
        let mut map = Map::new();
        if inner.is_empty() {
            return Ok(Value::Object(map));
        }
        for part in split_top_level(inner, ',') {
            let Some((k, v)) = split_key_rest(&part) else {
                return Err(format!("invalid inline mapping entry: {part}"));
            };
            let key = unquote_key(k)?;
            map.insert(key, parse_scalar(v)?);
        }
        return Ok(Value::Object(map));
    }
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
        let v: String = serde_json::from_str(s).map_err(|e| format!("invalid quoted string: {e}"))?;
        return Ok(Value::String(v));
    }
    if s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2 {
        return Ok(Value::String(s[1..s.len() - 1].replace("''", "'")));
    }
    match s {
        "true" | "True" | "TRUE" => return Ok(Value::Bool(true)),
        "false" | "False" | "FALSE" => return Ok(Value::Bool(false)),
        _ => {}
    }
    if let Ok(i) = s.parse::<i64>() {
        return Ok(Value::Number(Number::from(i)));
    }
    if let Ok(f) = s.parse::<f64>() {
        if f.is_finite() {
            if let Some(n) = Number::from_f64(f) {
                return Ok(Value::Number(n));
            }
        }
    }
    Ok(Value::String(s.to_string()))
}

fn unquote_key(k: &str) -> Result<String, String> {
    let k = k.trim();
    if k.starts_with('"') && k.ends_with('"') && k.len() >= 2 {
        return serde_json::from_str(k).map_err(|e| format!("invalid quoted key: {e}"));
    }
    if k.starts_with('\'') && k.ends_with('\'') && k.len() >= 2 {
        return Ok(k[1..k.len() - 1].replace("''", "'"));
    }
    Ok(k.to_string())
}

struct Parser {
    lines: Vec<Line>,
    pos: usize,
}

impl Parser {
    fn parse_node(&mut self, indent: usize) -> Result<Value, String> {
        let Some(line) = self.lines.get(self.pos) else {
            return Ok(Value::Null);
        };
        if line.indent != indent {
            return Err(format!(
                "yaml indentation mismatch: expected {indent}, got {} at '{}'",
                line.indent, line.text
            ));
        }
        if line.text == "-" || line.text.starts_with("- ") {
            self.parse_sequence(indent)
        } else {
            self.parse_mapping(indent)
        }
    }

    fn parse_mapping_into(&mut self, indent: usize, map: &mut Map<String, Value>) -> Result<(), String> {
        while let Some(line) = self.lines.get(self.pos).cloned() {
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return Err(format!("unexpected indentation at '{}'", line.text));
            }
            if line.text == "-" || line.text.starts_with("- ") {
                break;
            }
            let Some((k, rest)) = split_key_rest(&line.text) else {
                return Err(format!("expected key: value at '{}'", line.text));
            };
            let key = unquote_key(k)?;
            self.pos += 1;
            let value = if rest.is_empty() {
                if let Some(next) = self.lines.get(self.pos) {
                    if next.indent > indent {
                        let child_indent = next.indent;
                        self.parse_node(child_indent)?
                    } else {
                        Value::Null
                    }
                } else {
                    Value::Null
                }
            } else {
                parse_scalar(rest)?
            };
            map.insert(key, value);
        }
        Ok(())
    }

    fn parse_mapping(&mut self, indent: usize) -> Result<Value, String> {
        let mut map = Map::new();
        self.parse_mapping_into(indent, &mut map)?;
        Ok(Value::Object(map))
    }

    fn parse_sequence(&mut self, indent: usize) -> Result<Value, String> {
        let mut out = Vec::new();
        while let Some(line) = self.lines.get(self.pos).cloned() {
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return Err(format!("unexpected indentation in sequence at '{}'", line.text));
            }
            if !(line.text == "-" || line.text.starts_with("- ")) {
                break;
            }
            let rest = line.text[1..].trim_start().to_string();
            self.pos += 1;
            if rest.is_empty() {
                if let Some(next) = self.lines.get(self.pos) {
                    if next.indent > indent {
                        let child_indent = next.indent;
                        out.push(self.parse_node(child_indent)?);
                    } else {
                        out.push(Value::Null);
                    }
                } else {
                    out.push(Value::Null);
                }
                continue;
            }
            if let Some((k, v_rest)) = split_key_rest(&rest) {
                // Mapping sequence item: first key inline after `- `, so its
                // column is where the content begins (typically indent + 2).
                // Subsequent sibling keys align to that column; nested values
                // are indented further (or use an indentless sequence under
                // an empty-valued key).
                let after_dash = &line.text[1..];
                let leading_spaces = after_dash.len() - after_dash.trim_start().len();
                let map_indent = indent + 1 + leading_spaces;
                let mut map = Map::new();
                let key = unquote_key(k)?;
                let value = if v_rest.is_empty() {
                    if let Some(next) = self.lines.get(self.pos) {
                        if next.indent > map_indent {
                            let child_indent = next.indent;
                            self.parse_node(child_indent)?
                        } else if next.indent == map_indent
                            && (next.text.starts_with("- ") || next.text == "-")
                        {
                            self.parse_sequence(map_indent)?
                        } else {
                            Value::Null
                        }
                    } else {
                        Value::Null
                    }
                } else {
                    parse_scalar(v_rest)?
                };
                map.insert(key, value);
                self.parse_mapping_into(map_indent, &mut map)?;
                out.push(Value::Object(map));
            } else {
                out.push(parse_scalar(&rest)?);
            }
        }
        Ok(Value::Array(out))
    }
}

/// Parse a YAML document in the subset used by this repo's config files.
pub fn parse_yaml_value(input: &str) -> Result<Value, String> {
    let lines = preprocess(input)?;
    if lines.is_empty() {
        return Ok(Value::Null);
    }
    let root_indent = lines[0].indent;
    let mut parser = Parser { lines, pos: 0 };
    let value = parser.parse_node(root_indent)?;
    if parser.pos < parser.lines.len() {
        return Err(format!(
            "unexpected trailing yaml content at '{}'",
            parser.lines[parser.pos].text
        ));
    }
    Ok(value)
}

#[cfg(test)]
mod tests;
