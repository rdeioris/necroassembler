//! Just enough JSON writing for the debugger's state and events (no serde in this crate).

pub fn str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// An object from (key, already-written JSON value) pairs.
pub fn obj(fields: &[(&str, String)]) -> String {
    let inner: Vec<String> = fields.iter().map(|(k, v)| format!("{}:{}", str(k), v)).collect();
    format!("{{{}}}", inner.join(","))
}

pub fn arr(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(","))
}

/// A 32-bit value as an 8-digit hex string.
pub fn hex(v: u32) -> String {
    format!("\"{v:08X}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_objects() {
        let o = obj(&[("a", "1".into()), ("b", str("x\"y\n")), ("c", arr(["1".to_string(), "2".into()]))]);
        assert_eq!(o, r#"{"a":1,"b":"x\"y\n","c":[1,2]}"#);
        assert_eq!(hex(0x1F), "\"0000001F\"");
    }
}
