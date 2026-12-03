use std::collections::BTreeMap;
use std::fmt::Write;

const MAX_INTEGER_DIGITS: usize = 1024;
const MAX_SAFE_INTEGER: u64 = (1_u64 << f64::MANTISSA_DIGITS) - 1;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    // Keep large integer tokens exact while scientific quantities use f64.
    ExactInteger(String),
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

    /// Returns the original digits, including any sign, for a preserved large integer.
    pub fn exact_integer(&self) -> Option<&str> {
        if let Self::ExactInteger(digits) = self {
            Some(digits)
        } else {
            None
        }
    }

    /// Reads a signed integer without rounding a preserved token or saturating a float.
    pub fn i64(&self) -> Option<i64> {
        if let Some(digits) = self.exact_integer() {
            return digits.parse().ok();
        }
        let number = self.number()?;
        if number.abs() <= MAX_SAFE_INTEGER as f64 && number.fract() == 0.0 {
            Some(number as i64)
        } else {
            None
        }
    }

    /// Reads an unsigned integer without rounding a preserved token or saturating a float.
    pub fn u64(&self) -> Option<u64> {
        if let Some(digits) = self.exact_integer() {
            return digits.parse().ok();
        }
        u64::try_from(self.i64()?).ok()
    }

    pub fn encode(&self) -> String {
        let mut out = String::new();
        self.append(&mut out);
        out
    }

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
            Self::Number(x) if x.is_finite() => {
                let start = out.len();
                let _ = write!(out, "{x}");
                if x.abs() > MAX_SAFE_INTEGER as f64 && !out[start..].contains(['.', 'e', 'E']) {
                    out.push_str(".0");
                }
            }
            Self::Number(_) => out.push_str("null"),
            Self::ExactInteger(digits) => out.push_str(digits),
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
            c if c <= '\u{1f}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn parse(input: &str) -> Result<Value, String> {
    let mut parser = Parser {
        input,
        remaining: input,
    };
    let value = parser.value(0)?;
    parser.space();
    if !parser.remaining.is_empty() {
        return Err(parser.error("Unexpected data after the JSON document."));
    }
    Ok(value)
}

struct Parser<'a> {
    input: &'a str,
    remaining: &'a str,
}

impl Parser<'_> {
    fn error(&self, message: &str) -> String {
        self.error_at(self.remaining, message)
    }

    fn error_at(&self, remaining: &str, message: &str) -> String {
        let prefix = &self.input[..self.input.len() - remaining.len()];
        let line = prefix.bytes().filter(|&byte| byte == b'\n').count() + 1;
        let column = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        format!("Line {line}, column {column}. {message}")
    }

    fn space(&mut self) {
        self.remaining = self.remaining.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    fn consume(&mut self, ch: char) -> bool {
        self.space();
        if let Some(rest) = self.remaining.strip_prefix(ch) {
            self.remaining = rest;
            true
        } else {
            false
        }
    }

    fn require(&mut self, ch: char) -> Result<(), String> {
        if self.consume(ch) {
            Ok(())
        } else {
            Err(self.error(&format!("Expected '{ch}'.")))
        }
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.remaining.chars().next()?;
        self.remaining = &self.remaining[ch.len_utf8()..];
        Some(ch)
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > 48 {
            return Err(self.error("JSON nesting exceeds 48 levels."));
        }
        self.space();
        match self.remaining.as_bytes().first().copied() {
            Some(b'"') => self.string().map(Value::Text),
            Some(b'{') => {
                self.next();
                let mut fields = BTreeMap::new();
                if self.consume('}') {
                    return Ok(Value::Object(fields));
                }
                loop {
                    self.space();
                    let key_start = self.remaining;
                    let key = self.string()?;
                    self.require(':')?;
                    if fields.insert(key, self.value(depth + 1)?).is_some() {
                        return Err(self.error_at(key_start, "Duplicate JSON object key."));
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
            _ => Err(self.error("Invalid JSON value.")),
        }
    }

    fn literal(&mut self, text: &str) -> bool {
        self.remaining.strip_prefix(text).is_some_and(|rest| {
            self.remaining = rest;
            true
        })
    }

    fn numeric(&mut self) -> Result<Value, String> {
        let original = self.remaining;
        self.literal("-");
        if !self.literal("0") && self.digits() == 0 {
            return Err(self.error("Invalid number."));
        }
        let fraction = self.literal(".");
        if fraction && self.digits() == 0 {
            return Err(self.error("Missing digits after decimal point."));
        }
        let exponent = self.literal("e") || self.literal("E");
        if exponent {
            if !self.literal("+") {
                self.literal("-");
            }
            if self.digits() == 0 {
                return Err(self.error("Missing exponent digits."));
            }
        }
        let token = &original[..original.len() - self.remaining.len()];
        if !fraction && !exponent {
            let digits = token.strip_prefix('-').unwrap_or(token);
            if digits.len() > MAX_INTEGER_DIGITS {
                return Err(self.error_at(
                    original,
                    &format!("JSON integer exceeds {MAX_INTEGER_DIGITS} decimal digits."),
                ));
            }
            if token
                .parse::<i64>()
                .map_or(true, |n| n.unsigned_abs() > MAX_SAFE_INTEGER)
            {
                return Ok(Value::ExactInteger(token.to_owned()));
            }
        }
        let numeric = token
            .parse::<f64>()
            .map_err(|_| self.error_at(original, "Invalid number."))?;
        if !numeric.is_finite() {
            return Err(self.error_at(original, "JSON number must be finite."));
        }
        Ok(Value::Number(numeric))
    }

    fn digits(&mut self) -> usize {
        let count = self
            .remaining
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        self.remaining = &self.remaining[count..];
        count
    }

    fn string(&mut self) -> Result<String, String> {
        self.require('"')?;
        let mut text = String::new();
        loop {
            let position = self.remaining;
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
                                return Err(self.error("Unpaired Unicode surrogate."));
                            }
                            let low = self.hex4()?;
                            if !(0xdc00..=0xdfff).contains(&low) {
                                return Err(self.error("Invalid Unicode surrogate pair."));
                            }
                            0x1_0000 + (high - 0xd800) * 1024 + low - 0xdc00
                        } else {
                            high
                        };
                        text.push(
                            char::from_u32(code)
                                .ok_or_else(|| self.error("Invalid Unicode value."))?,
                        );
                    }
                    _ => return Err(self.error_at(position, "Invalid JSON string escape.")),
                },
                Some(c) if c > '\u{1f}' => text.push(c),
                _ => return Err(self.error_at(position, "Unterminated or invalid JSON string.")),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let mut value = 0;
        for _ in 0..4 {
            let position = self.remaining;
            value = value * 16
                + self
                    .next()
                    .and_then(|c| c.to_digit(16))
                    .ok_or_else(|| self.error_at(position, "Expected four hex digits."))?;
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

    #[test]
    fn retains_publisher_ids_and_locates_invalid_tokens() {
        let ids = r#"{"id":18446744073709551615,"next":18446744073709551616,"signed":-9223372036854775808}"#;
        let parsed = parse(ids).unwrap();
        assert_eq!(parsed.encode(), ids);
        assert_ne!(parsed.get("id"), parsed.get("next"));
        assert_eq!(parsed.get("id").unwrap().number(), None);
        assert_eq!(
            parsed.get("id").and_then(Value::exact_integer),
            Some("18446744073709551615")
        );
        assert_eq!(parse("9007199254740991").unwrap().exact_integer(), None);
        let error = parse("{\n  \"🌍\": [1, @]\n}").unwrap_err();
        assert_eq!(error, "Line 2, column 12. Invalid JSON value.");
    }

    #[test]
    fn checked_integer_accessors_respect_sign_and_range() {
        for (token, signed, unsigned) in [
            ("-9223372036854775809", None, None),
            ("-9223372036854775808", Some(i64::MIN), None),
            ("-1", Some(-1), None),
            ("-0", Some(0), Some(0)),
            ("6e1", Some(60), Some(60)),
            (
                "9007199254740991",
                Some(9_007_199_254_740_991),
                Some(9_007_199_254_740_991),
            ),
            (
                "9007199254740993",
                Some(9_007_199_254_740_993),
                Some(9_007_199_254_740_993),
            ),
            ("9223372036854775807", Some(i64::MAX), Some(i64::MAX as u64)),
            ("9223372036854775808", None, Some(1_u64 << 63)),
            ("18446744073709551615", None, Some(u64::MAX)),
            ("18446744073709551616", None, None),
            ("9007199254740993.0", None, None),
            ("1.25", None, None),
            ("\"1\"", None, None),
            ("true", None, None),
        ] {
            let value = parse(token).unwrap();
            assert_eq!(value.i64(), signed, "{token}");
            assert_eq!(value.u64(), unsigned, "{token}");
        }
        for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(Value::Number(number).i64(), None);
            assert_eq!(Value::Number(number).u64(), None);
        }
    }

    #[test]
    fn bounds_integer_tokens_without_counting_the_sign() {
        let largest = format!("-{}", "9".repeat(MAX_INTEGER_DIGITS));
        assert_eq!(
            parse(&largest).unwrap().exact_integer(),
            Some(largest.as_str())
        );
        assert_eq!(
            parse(&format!("{largest}9")).unwrap_err(),
            format!("Line 1, column 1. JSON integer exceeds {MAX_INTEGER_DIGITS} decimal digits.")
        );
    }

    #[test]
    fn roundtrips_large_scientific_floats_without_reclassifying_as_exact_integers() {
        let doc = parse(r#"{"id":18446744073709551615,"m_rr":1.0e17,"m_tt":-1.0e17,"big":1.0e22}"#)
            .unwrap();
        let encoded = doc.encode();
        let reparsed = parse(&encoded).unwrap();
        assert_eq!(reparsed.get("id").and_then(Value::number), None);
        assert_eq!(
            reparsed.get("id").and_then(Value::exact_integer),
            Some("18446744073709551615")
        );
        assert_eq!(reparsed.get("m_rr").and_then(Value::number), Some(1.0e17));
        assert_eq!(reparsed.get("m_tt").and_then(Value::number), Some(-1.0e17));
        assert_eq!(reparsed.get("big").and_then(Value::number), Some(1.0e22));
    }
}
