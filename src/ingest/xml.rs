//! Bounded reader for geographic XML. Only built-in XML entities are expanded.

use std::collections::BTreeMap;

pub(super) struct Element<'a> {
    pub(super) name: &'a str,
    pub(super) text: String,
    pub(super) children: Vec<Element<'a>>,
    attributes: BTreeMap<&'a str, String>,
}

impl<'a> Element<'a> {
    pub(super) fn child(&self, name: &str) -> Option<&Element<'a>> {
        self.children.iter().find(|node| node.name == name)
    }

    pub(super) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }

    pub(super) fn collect<'b>(&'b self, name: &str, result: &mut Vec<&'b Element<'a>>) {
        if self.name == name {
            result.push(self);
        }
        for child in &self.children {
            child.collect(name, result);
        }
    }
}

fn entities(mut text: &str) -> Result<String, String> {
    let mut out = String::new();
    while let Some((before, entity)) = text.split_once('&') {
        out.push_str(before);
        let (name, rest) = entity.split_once(';').ok_or("Unclosed XML entity.")?;
        let value = match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "apos" => '\'',
            "quot" => '"',
            _ => {
                let scalar = if let Some(hex) = name.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()
                } else {
                    name.strip_prefix('#').and_then(|raw| raw.parse().ok())
                };
                scalar
                    .and_then(char::from_u32)
                    .filter(|&ch| ch >= '\u{20}' || matches!(ch, '\n' | '\r' | '\t'))
                    .ok_or("Unknown or invalid XML entity.")?
            }
        };
        out.push(value);
        text = rest;
    }
    out.push_str(text);
    Ok(out)
}

struct Reader<'a> {
    input: &'a str,
    nodes: usize,
}

impl<'a> Reader<'a> {
    fn trivia(&mut self) -> Result<(), String> {
        loop {
            self.input = self.input.trim_start();
            if let Some(comment) = self.input.strip_prefix("<!--") {
                self.input = comment.split_once("-->").ok_or("Unclosed XML comment.")?.1;
            } else if let Some(instruction) = self.input.strip_prefix("<?") {
                self.input = instruction
                    .split_once("?>")
                    .ok_or("Unclosed XML instruction.")?
                    .1;
            } else {
                return Ok(());
            }
        }
    }

    fn name(&mut self) -> Result<&'a str, String> {
        let length = self
            .input
            .find(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '_' | '-' | ':' | '.')))
            .unwrap_or(self.input.len());
        let (name, rest) = self.input.split_at(length);
        if name.is_empty() {
            return Err("Expected an XML name. Use XML without declarations of document types or custom entities.".into());
        }
        self.input = rest;
        Ok(name)
    }

    fn element(&mut self, depth: usize) -> Result<Element<'a>, String> {
        self.nodes += 1;
        if depth > 64 || self.nodes > 200_000 {
            return Err("Geographic XML exceeds the nesting or element budget.".into());
        }
        self.input = self
            .input
            .strip_prefix('<')
            .ok_or("Expected an XML opening tag.")?;
        let qualified = self.name()?;
        let name = qualified.rsplit(':').next().unwrap_or(qualified);
        let mut element = Element {
            name,
            text: String::new(),
            children: Vec::new(),
            attributes: BTreeMap::new(),
        };
        loop {
            self.input = self.input.trim_start();
            if let Some(rest) = self.input.strip_prefix("/>") {
                self.input = rest;
                return Ok(element);
            }
            if let Some(rest) = self.input.strip_prefix('>') {
                self.input = rest;
                break;
            }
            let attribute = self.name()?;
            self.input = self
                .input
                .trim_start()
                .strip_prefix('=')
                .ok_or("Expected an XML attribute assignment.")?
                .trim_start();
            let quote = self
                .input
                .chars()
                .next()
                .filter(|ch| matches!(ch, '"' | '\''))
                .ok_or("Quote XML attribute values.")?;
            let (value, rest) = self.input[1..]
                .split_once(quote)
                .ok_or("Unclosed XML attribute.")?;
            if value.contains('<')
                || element
                    .attributes
                    .insert(attribute, entities(value)?)
                    .is_some()
            {
                return Err("Invalid or repeated XML attribute.".into());
            }
            self.input = rest;
        }
        loop {
            if let Some(rest) = self.input.strip_prefix("</") {
                self.input = rest;
                if self.name()? != qualified {
                    return Err("Mismatched XML closing tag.".into());
                }
                self.input = self
                    .input
                    .trim_start()
                    .strip_prefix('>')
                    .ok_or("Expected the end of an XML closing tag.")?;
                return Ok(element);
            }
            if let Some(rest) = self.input.strip_prefix("<![CDATA[") {
                let (text, rest) = rest.split_once("]]>").ok_or("Unclosed XML CDATA.")?;
                element.text.push_str(text);
                self.input = rest;
            } else if self.input.starts_with("<!--") || self.input.starts_with("<?") {
                self.trivia()?;
            } else if self.input.starts_with('<') {
                element.children.push(self.element(depth + 1)?);
            } else {
                let (text, _) = self.input.split_once('<').ok_or("Unclosed XML element.")?;
                element.text.push_str(&entities(text)?);
                self.input = &self.input[text.len()..];
            }
        }
    }
}

pub(super) fn parse(input: &str) -> Result<Element<'_>, String> {
    let mut reader = Reader { input, nodes: 0 };
    reader.trivia()?;
    let root = reader.element(0)?;
    reader.trivia()?;
    if !reader.input.is_empty() {
        return Err("XML contains content after the root element.".into());
    }
    Ok(root)
}
