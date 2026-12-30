//! Decode one bounded document without expanding YAML aliases or losing duplicate keys.
use super::*;
use serde::de::{Error, MapAccess, SeqAccess, Visitor};
use yaml_rust2::{
    parser::{Event, Parser},
    scanner::{Marker, TScalarStyle},
};

type Locations = BTreeMap<String, (usize, usize)>;

pub(super) fn decode(text: &str, json: bool) -> Result<(Value, Locations), Issue> {
    let mut points = Locations::new();
    if text.starts_with('\u{feff}') || text.len() > LIMIT {
        return Err(Issue::syntax());
    }
    let value = if json {
        serde_json::from_str::<Unique>(text)
            .map_err(|e| Issue::syntax().at(e.line(), e.column()))?
            .0
    } else {
        if text.lines().any(|l| l.starts_with('%')) {
            return Err(Issue::syntax());
        }
        let mut parser = Parser::new_from_str(text);
        for event in [Event::StreamStart, Event::DocumentStart] {
            if next(&mut parser)?.0 != event {
                return Err(Issue::syntax());
            }
        }
        let value = node(&mut parser, "", 0, &mut points)?;
        for event in [Event::DocumentEnd, Event::StreamEnd] {
            if next(&mut parser)?.0 != event {
                return Err(Issue::syntax());
            }
        }
        value
    };
    Ok((value, points))
}

// serde_json::Value alone would silently overwrite earlier keys.
struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Strict;
        impl<'de> Visitor<'de> for Strict {
            type Value = Unique;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON value without fractions or duplicate keys")
            }
            fn visit_bool<E>(self, b: bool) -> Result<Unique, E> {
                Ok(Unique(b.into()))
            }
            fn visit_unit<E>(self) -> Result<Unique, E> {
                Ok(Unique(Value::Null))
            }
            fn visit_i64<E>(self, n: i64) -> Result<Unique, E> {
                Ok(Unique(n.into()))
            }
            fn visit_u64<E>(self, n: u64) -> Result<Unique, E> {
                Ok(Unique(n.into()))
            }
            fn visit_str<E>(self, s: &str) -> Result<Unique, E> {
                Ok(Unique(s.into()))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Unique, A::Error> {
                let mut list = vec![];
                while let Some(Unique(v)) = a.next_element()? {
                    list.push(v)
                }
                Ok(Unique(Value::Array(list)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Unique, A::Error> {
                let mut map = serde_json::Map::new();
                while let Some(key) = a.next_key::<String>()? {
                    if map.contains_key(&key) {
                        return Err(A::Error::custom("duplicate field"));
                    }
                    map.insert(key, a.next_value::<Unique>()?.0);
                }
                Ok(Unique(Value::Object(map)))
            }
        }
        d.deserialize_any(Strict)
    }
}

type Reader<'a> = Parser<std::str::Chars<'a>>;
fn next(p: &mut Reader) -> Result<(Event, Marker), Issue> {
    p.next_token()
        .map_err(|e| Issue::syntax().at(e.marker().line(), e.marker().col() + 1))
}
fn node(p: &mut Reader, path: &str, depth: usize, points: &mut Locations) -> Result<Value, Issue> {
    let (event, m) = next(p)?;
    let bad = || Issue::syntax().at(m.line(), m.col() + 1).field(path);
    if depth > 24 {
        return Err(bad());
    }
    points.insert(path.into(), (m.line(), m.col() + 1));
    match event {
        Event::SequenceStart(0, None) => {
            let mut a = vec![];
            while !matches!(p.peek(), Ok((Event::SequenceEnd, _))) {
                if a.len() >= 256 {
                    return Err(bad());
                }
                a.push(node(p, &format!("{path}[{}]", a.len()), depth + 1, points)?);
            }
            next(p)?;
            Ok(Value::Array(a))
        }
        Event::MappingStart(0, None) => {
            let mut map = serde_json::Map::new();
            loop {
                let (event, k) = next(p)?;
                if event == Event::MappingEnd {
                    break;
                }
                let Event::Scalar(key, style, 0, None) = event else {
                    return Err(bad());
                };
                if !id(&key)
                    || !scalar(&key, style).is_some_and(|v| v.is_string())
                    || map.len() >= 256
                {
                    return Err(bad());
                }
                let field = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                if map.contains_key(&key) {
                    return Err(Issue::new(&field, "Duplicate field. Keep one value.")
                        .at(k.line(), k.col() + 1));
                }
                map.insert(key, node(p, &field, depth + 1, points)?);
            }
            Ok(Value::Object(map))
        }
        Event::Scalar(s, style, 0, None) => scalar(&s, style).ok_or_else(bad),
        _ => Err(bad()),
    }
}

fn scalar(s: &str, style: TScalarStyle) -> Option<Value> {
    if style != TScalarStyle::Plain {
        return Some(s.into());
    }
    match s {
        "true" | "false" | "null" => serde_json::from_str(s).ok(),
        _ if s.parse::<i64>().is_ok_and(|i| i.to_string() == s) => serde_json::from_str(s).ok(),
        _ if s.is_empty()
            || s.starts_with(['+', '-', '.', '~'])
            || s.as_bytes()[0].is_ascii_digit()
            || matches!(
                s.to_ascii_lowercase().as_str(),
                "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "y" | "n"
            ) =>
        {
            None
        }
        _ => Some(s.into()),
    }
}

/// Identify top-level legacy keys without loading values or expanding aliases.
/// Quoted keys, indentation and flow mappings have the same meaning.
pub(super) fn legacy(raw: &str) -> bool {
    let mut p = Parser::new_from_str(raw);
    let mut depth = 0usize;
    let mut key = true;
    let mut cases = false;
    while let Ok((event, _)) = p.next_token() {
        match event {
            Event::StreamEnd | Event::DocumentEnd => break,
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                if depth == 1 {
                    key = !key
                }
                depth += 1;
            }
            Event::MappingEnd | Event::SequenceEnd => depth = depth.saturating_sub(1),
            Event::Scalar(s, ..) if depth == 1 => {
                if key {
                    if s == "tests" {
                        return false;
                    }
                    cases |= s == "cases" || s == "schema_version";
                }
                key = !key
            }
            Event::Alias(_) if depth == 1 => key = !key,
            _ => {}
        }
    }
    cases
}
