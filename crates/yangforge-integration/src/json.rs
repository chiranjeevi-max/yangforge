//! A minimal JSON reader for the fields the conformance client checks.

use std::collections::BTreeMap;

/// A minimal JSON reader for the fields this client checks.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "JSON is not UTF-8".to_string())?;
        let chars: Vec<char> = text.chars().collect();
        let mut parser = Parser {
            chars: &chars,
            index: 0,
        };
        parser.skip();
        let value = parser.value()?;
        Ok(value)
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Obj(map) => map.get(key),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(text) => Some(text.as_str()),
            _ => None,
        }
    }

    pub(crate) fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Num(text) => text.parse().ok(),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Arr(items) => Some(items.as_slice()),
            _ => None,
        }
    }
}

struct Parser<'a> {
    chars: &'a [char],
    index: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let value = self.peek()?;
        self.index = self.index.saturating_add(1);
        Some(value)
    }

    fn skip(&mut self) {
        while let Some(ch) = self.peek() {
            if ch.is_whitespace() {
                self.index = self.index.saturating_add(1);
            } else {
                break;
            }
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.skip();
        match self.peek() {
            Some('{') => self.object(),
            Some('[') => self.array(),
            Some('"') => self.string().map(Json::Str),
            Some('t') => self.literal("true", Json::Bool(true)),
            Some('f') => self.literal("false", Json::Bool(false)),
            Some('n') => self.literal("null", Json::Null),
            Some(ch) if ch == '-' || ch.is_ascii_digit() => self.number(),
            other => Err(format!("unexpected JSON start {other:?}")),
        }
    }

    fn literal(&mut self, text: &str, value: Json) -> Result<Json, String> {
        for expected in text.chars() {
            if self.bump() != Some(expected) {
                return Err(format!("expected `{text}`"));
            }
        }
        Ok(value)
    }

    fn object(&mut self) -> Result<Json, String> {
        let _ = self.bump();
        self.skip();
        let mut map = BTreeMap::new();
        if self.peek() == Some('}') {
            let _ = self.bump();
            return Ok(Json::Obj(map));
        }
        loop {
            self.skip();
            let key = self.string()?;
            self.skip();
            if self.bump() != Some(':') {
                return Err("expected `:`".to_string());
            }
            let value = self.value()?;
            map.insert(key, value);
            self.skip();
            match self.bump() {
                Some(',') => continue,
                Some('}') => return Ok(Json::Obj(map)),
                other => return Err(format!("expected `,` or `}}`, found {other:?}")),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        let _ = self.bump();
        self.skip();
        let mut items = Vec::new();
        if self.peek() == Some(']') {
            let _ = self.bump();
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value()?);
            self.skip();
            match self.bump() {
                Some(',') => continue,
                Some(']') => return Ok(Json::Arr(items)),
                other => return Err(format!("expected `,` or `]`, found {other:?}")),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        if self.bump() != Some('"') {
            return Err("expected a string".to_string());
        }
        let mut out = String::new();
        loop {
            match self.bump() {
                Some('"') => return Ok(out),
                Some('\\') => match self.bump() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('/') => out.push('/'),
                    Some('b') => out.push('\u{0008}'),
                    Some('f') => out.push('\u{000c}'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('u') => {
                        let mut hex = String::new();
                        for _ in 0..4 {
                            if let Some(ch) = self.bump() {
                                hex.push(ch);
                            }
                        }
                        if let Ok(code) = u32::from_str_radix(&hex, 16)
                            && let Some(ch) = char::from_u32(code)
                        {
                            out.push(ch);
                        }
                    }
                    other => return Err(format!("bad escape {other:?}")),
                },
                Some(ch) => out.push(ch),
                None => return Err("unterminated string".to_string()),
            }
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let mut out = String::new();
        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() || matches!(ch, '-' | '+' | '.' | 'e' | 'E') {
                out.push(ch);
                self.index = self.index.saturating_add(1);
            } else {
                break;
            }
        }
        if out.is_empty() {
            return Err("empty number".to_string());
        }
        Ok(Json::Num(out))
    }
}


#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::Json;

    #[test]
    fn parses_strings_escapes_and_nested_values() {
        let value = Json::parse(br#"{"a": "x\"y", "b": [1, true, null], "c": {"d": "e"}}"#)
            .expect("valid JSON");
        assert_eq!(value.get("a").and_then(Json::as_str), Some("x\"y"));
        assert_eq!(
            value
                .get("b")
                .and_then(Json::as_array)
                .map(<[Json]>::len),
            Some(3)
        );
        assert_eq!(
            value
                .get("c")
                .and_then(|nested| nested.get("d"))
                .and_then(Json::as_str),
            Some("e")
        );
    }

    #[test]
    fn rejects_a_truncated_document() {
        assert!(Json::parse(br#"{"a": "b""#).is_err());
    }
}
