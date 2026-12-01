use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

impl Value {
    pub fn object<'a>(entries: impl IntoIterator<Item = (&'a str, Value)>) -> Self {
        Self::Object(entries.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        if let Self::Object(fields) = self {
            fields.get(key)
        } else {
            None
        }
    }

    pub fn text(&self) -> Option<&str> {
        if let Self::Text(text) = self {
            Some(text)
        } else {
            None
        }
    }

    pub fn number(&self) -> Option<f64> {
        if let Self::Number(number) = self {
            Some(*number)
        } else {
            None
        }
    }

    pub fn encode(&self) -> String {
        let mut out = String::new();
        self.append(&mut out);
        out
    }

    #[cfg(target_os = "macos")]
    pub fn encode_pretty(&self) -> String {
        fn line(out: &mut String, depth: usize) {
            out.push('\n');
            out.extend(std::iter::repeat_n(' ', depth * 2));
        }
        fn write(value: &Value, out: &mut String, depth: usize) {
            match value {
                Value::Object(fields) if !fields.is_empty() => {
                    out.push('{');
                    for (index, (key, entry)) in fields.iter().enumerate() {
                        if index > 0 {
                            out.push(',');
                        }
                        line(out, depth + 1);
                        quote(key, out);
                        out.push_str(": ");
                        write(entry, out, depth + 1);
                    }
                    line(out, depth);
                    out.push('}');
                }
                Value::Array(entries) if !entries.is_empty() => {
                    out.push('[');
                    for (index, entry) in entries.iter().enumerate() {
                        if index > 0 {
                            out.push(',');
                        }
                        line(out, depth + 1);
                        write(entry, out, depth + 1);
                    }
                    line(out, depth);
                    out.push(']');
                }
                _ => value.append(out),
            }
        }
        let mut out = String::new();
        write(self, &mut out, 0);
        out
    }

    fn append(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(true) => out.push_str("true"),
            Self::Bool(false) => out.push_str("false"),
            Self::Number(x) if x.is_finite() => write!(out, "{x}").unwrap(),
            Self::Number(_) => out.push_str("null"),
            Self::Text(text) => quote(text, out),
            Self::Array(values) => {
                out.push('[');
                for (index, item) in values.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.append(out);
                }
                out.push(']');
            }
            Self::Object(fields) => {
                out.push('{');
                for (index, (key, item)) in fields.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    quote(key, out);
                    out.push(':');
                    item.append(out);
                }
                out.push('}');
            }
        }
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}
impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}
impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

fn quote(text: &str, out: &mut String) {
    out.push('"');
    for char in text.chars() {
        match char {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c <= '\u{1f}' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn parse(input: &str) -> Result<Value, String> {
    let mut parser = Parser(input);
    let value = parser.value(0)?;
    parser.space();
    if !parser.0.is_empty() {
        return Err("Unexpected data after the JSON document.".into());
    }
    Ok(value)
}

struct Parser<'a>(&'a str);

impl Parser<'_> {
    fn space(&mut self) {
        self.0 = self.0.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    fn consume(&mut self, ch: char) -> bool {
        self.space();
        if let Some(rest) = self.0.strip_prefix(ch) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn require(&mut self, ch: char) -> Result<(), String> {
        if self.consume(ch) {
            Ok(())
        } else {
            Err(format!("Expected '{ch}'."))
        }
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.0.chars().next()?;
        self.0 = &self.0[ch.len_utf8()..];
        Some(ch)
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > 48 {
            return Err("JSON nesting exceeds 48 levels.".into());
        }
        self.space();
        match self.0.as_bytes().first().copied() {
            Some(b'"') => self.string().map(Value::Text),
            Some(b'{') => {
                self.next();
                let mut fields = BTreeMap::new();
                if self.consume('}') {
                    return Ok(Value::Object(fields));
                }
                loop {
                    let key = self.string()?;
                    self.require(':')?;
                    if fields.insert(key, self.value(depth + 1)?).is_some() {
                        return Err("Duplicate JSON object key.".into());
                    }
                    if self.consume('}') {
                        return Ok(Value::Object(fields));
                    }
                    self.require(',')?;
                }
            }
            Some(b'[') => {
                self.next();
                let mut items = Vec::new();
                if self.consume(']') {
                    return Ok(Value::Array(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    if self.consume(']') {
                        return Ok(Value::Array(items));
                    }
                    self.require(',')?;
                }
            }
            Some(b't') if self.literal("true") => Ok(Value::Bool(true)),
            Some(b'f') if self.literal("false") => Ok(Value::Bool(false)),
            Some(b'n') if self.literal("null") => Ok(Value::Null),
            Some(b'-' | b'0'..=b'9') => self.numeric(),
            _ => Err("Invalid JSON value.".into()),
        }
    }

    fn literal(&mut self, text: &str) -> bool {
        self.0.strip_prefix(text).is_some_and(|rest| {
            self.0 = rest;
            true
        })
    }

    fn numeric(&mut self) -> Result<Value, String> {
        let original = self.0;
        self.literal("-");
        if !self.literal("0") && self.digits() == 0 {
            return Err("Invalid number.".into());
        }
        if self.literal(".") && self.digits() == 0 {
            return Err("Missing digits after decimal point.".into());
        }
        if self.literal("e") || self.literal("E") {
            if !self.literal("+") {
                self.literal("-");
            }
            if self.digits() == 0 {
                return Err("Missing exponent digits.".into());
            }
        }
        let numeric = original[..original.len() - self.0.len()]
            .parse::<f64>()
            .map_err(|_| "Invalid number.")?;
        if !numeric.is_finite() {
            return Err("JSON number must be finite.".into());
        }
        Ok(Value::Number(numeric))
    }

    fn digits(&mut self) -> usize {
        let count = self.0.bytes().take_while(u8::is_ascii_digit).count();
        self.0 = &self.0[count..];
        count
    }

    fn string(&mut self) -> Result<String, String> {
        self.require('"')?;
        let mut text = String::new();
        loop {
            match self.next() {
                Some('"') => return Ok(text),
                Some('\\') => match self.next() {
                    Some(c @ ('"' | '\\' | '/')) => text.push(c),
                    Some('b') => text.push('\u{08}'),
                    Some('f') => text.push('\u{0c}'),
                    Some('n') => text.push('\n'),
                    Some('r') => text.push('\r'),
                    Some('t') => text.push('\t'),
                    Some('u') => {
                        let high = self.hex4()?;
                        let code = if (0xd800..=0xdbff).contains(&high) {
                            if !self.literal("\\u") {
                                return Err("Unpaired Unicode surrogate.".into());
                            }
                            let low = self.hex4()?;
                            if !(0xdc00..=0xdfff).contains(&low) {
                                return Err("Invalid Unicode surrogate pair.".into());
                            }
                            0x1_0000 + (high - 0xd800) * 1024 + low - 0xdc00
                        } else {
                            high
                        };
                        text.push(char::from_u32(code).ok_or("Invalid Unicode value.")?);
                    }
                    _ => return Err("Invalid JSON string escape.".into()),
                },
                Some(c) if c > '\u{1f}' => text.push(c),
                _ => return Err("Unterminated or invalid JSON string.".into()),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let mut value = 0;
        for _ in 0..4 {
            value = value * 16
                + self
                    .next()
                    .and_then(|c| c.to_digit(16))
                    .ok_or("Expected four hex digits.")?;
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_unicode_and_rejects_invalid_input() {
        let input = r#"{"escaped":"\uD83C\uDF0D","nested":[true,null,-1e-4]}"#;
        let value = parse(input).unwrap();
        assert_eq!(value.get("escaped").unwrap().text(), Some("🌍"));
        assert_eq!(parse(&value.encode()).unwrap(), value);
        for input in ["01", "1e-", "\"\\ud800\"", "[2,]", r#"{"a":1,"a":2}"#] {
            assert!(parse(input).is_err(), "{input}");
        }
    }
}
