//! Where the scripts of a `package.json` are: the line of each name inside
//! the top-level `"scripts"` object, found with the JSON grammar. The text
//! may be unsaved and half typed; whatever still parses is reported.

use tree_sitter::{Node, Parser};

/// A script name and the zero-based line it is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptMark {
    /// Zero-based line of the name.
    pub line: u32,
    /// The name, with JSON escapes resolved.
    pub name: String,
}

/// The scripts of `text`, a `package.json`, in file order. Empty when the
/// text has no top-level `"scripts"` object (or is not JSON at all).
pub fn package_script_marks(text: &str) -> Vec<ScriptMark> {
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_json::LANGUAGE.into())
        .is_err()
    {
        return Vec::new();
    }
    let Some(tree) = parser.parse(text, None) else {
        return Vec::new();
    };
    let Some(object) = tree
        .root_node()
        .named_child(0)
        .filter(|n| n.kind() == "object")
    else {
        return Vec::new();
    };
    // JSON readers keep the last of two equal keys.
    let mut scripts = None;
    for pair in pairs(object) {
        let (Some(key), Some(value)) = (
            pair.child_by_field_name("key"),
            pair.child_by_field_name("value"),
        ) else {
            continue;
        };
        if value.kind() == "object" && string_value(key, text).as_deref() == Some("scripts") {
            scripts = Some(value);
        }
    }
    let Some(scripts) = scripts else {
        return Vec::new();
    };
    pairs(scripts)
        .filter_map(|pair| {
            let key = pair.child_by_field_name("key")?;
            Some(ScriptMark {
                line: u32::try_from(key.start_position().row).ok()?,
                name: string_value(key, text)?,
            })
        })
        .collect()
}

/// The `pair` children of an object node.
fn pairs(object: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    let mut cursor = object.walk();
    let children: Vec<Node<'_>> = object.named_children(&mut cursor).collect();
    children.into_iter().filter(|n| n.kind() == "pair")
}

/// The value of a JSON string node, escapes resolved (`None`: not a string).
fn string_value(node: Node<'_>, text: &str) -> Option<String> {
    if node.kind() != "string" {
        return None;
    }
    let raw = text.get(node.start_byte()..node.end_byte())?;
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    unescape(inner)
}

/// Resolves the escapes of a JSON string's content (`None` if malformed).
fn unescape(inner: &str) -> Option<String> {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            '/' => out.push('/'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'u' => {
                let mut units = vec![hex4(&mut chars)?];
                // A high surrogate is followed by `\uXXXX` with the low one.
                if (0xD800..0xDC00).contains(&units[0]) {
                    if chars.next()? != '\\' || chars.next()? != 'u' {
                        return None;
                    }
                    units.push(hex4(&mut chars)?);
                }
                out.extend(char::decode_utf16(units).map(|r| r.unwrap_or('\u{fffd}')));
            }
            _ => return None,
        }
    }
    Some(out)
}

fn hex4(chars: &mut std::str::Chars<'_>) -> Option<u16> {
    let mut value = 0u16;
    for _ in 0..4 {
        value = value * 16 + u16::try_from(chars.next()?.to_digit(16)?).ok()?;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(text: &str) -> Vec<(u32, String)> {
        package_script_marks(text)
            .into_iter()
            .map(|m| (m.line, m.name))
            .collect()
    }

    #[test]
    fn each_script_name_is_on_its_own_line() {
        let text = "{\n  \"name\": \"x\",\n  \"scripts\": {\n    \"build\": \"tsc\",\n    \"test\": \"vitest\"\n  }\n}\n";
        assert_eq!(
            marks(text),
            [(3, "build".to_owned()), (4, "test".to_owned())]
        );
    }

    #[test]
    fn escapes_in_names_are_resolved() {
        let text = r#"{ "scripts": {
  "say \"hi\"": "echo",
  "back\\slash": "echo",
  "café": "echo",
  "emoji😀": "echo"
} }"#;
        assert_eq!(
            marks(text),
            [
                (1, "say \"hi\"".to_owned()),
                (2, "back\\slash".to_owned()),
                (3, "café".to_owned()),
                (4, "emoji😀".to_owned()),
            ]
        );
    }

    #[test]
    fn a_name_that_looks_like_the_key_is_not_confused_with_it() {
        let text = "{\n  \"scripts\": {\n    \"a\": \"b\",\n    \"scripts\": \"c\"\n  },\n  \"config\": { \"scripts\": { \"nested\": \"x\" } }\n}";
        assert_eq!(
            marks(text),
            [(2, "a".to_owned()), (3, "scripts".to_owned())]
        );
    }

    #[test]
    fn nothing_without_scripts_or_with_other_shapes() {
        assert!(marks("{ \"name\": \"x\" }").is_empty());
        assert!(marks("{ \"scripts\": [] }").is_empty());
        assert!(marks("{ \"scripts\": {} }").is_empty());
        assert!(marks("[ { \"scripts\": { \"a\": \"b\" } } ]").is_empty());
        assert!(marks("").is_empty());
        assert!(marks("not json at all").is_empty());
    }

    #[test]
    fn a_line_being_typed_does_not_hide_the_scripts_around_it() {
        let text = "{\n  \"scripts\": {\n    \"build\": \"tsc\",\n    \"wip\": ,\n    \"test\": \"vitest\"\n  }\n}";
        let names: Vec<String> = marks(text).into_iter().map(|(_, n)| n).collect();
        assert!(names.contains(&"build".to_owned()), "{names:?}");
        assert!(names.contains(&"test".to_owned()), "{names:?}");
    }

    #[test]
    fn crlf_line_endings_count_one_line_each() {
        let text = "{\r\n  \"scripts\": {\r\n    \"a\": \"b\"\r\n  }\r\n}";
        assert_eq!(marks(text), [(2, "a".to_owned())]);
    }
}
