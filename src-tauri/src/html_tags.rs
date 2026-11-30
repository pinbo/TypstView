//! Reading the few HTML tags that the Markdown converter understands.

use std::collections::HashMap;

#[derive(Debug, PartialEq)]
pub struct Tag {
    /// In lower case.
    pub name: String,
    /// `</name>`.
    pub closing: bool,
    /// By name in lower case, with entities decoded.
    pub attributes: HashMap<String, String>,
}

#[derive(Debug, PartialEq)]
pub enum Piece {
    /// With entities decoded.
    Text(String),
    Tag(Tag),
}

/// Split HTML into tags and text, leaving out comments. `None` if something
/// opens like a tag but is not one.
pub fn pieces(html: &str) -> Option<Vec<Piece>> {
    let mut pieces = Vec::new();
    let mut rest = html;
    while !rest.is_empty() {
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = &comment[comment.find("-->")? + 3..];
        } else if rest.starts_with('<') {
            let (tag, after) = tag(rest)?;
            pieces.push(Piece::Tag(tag));
            rest = after;
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            pieces.push(Piece::Text(decode(&rest[..end])));
            rest = &rest[end..];
        }
    }
    Some(pieces)
}

/// The tag at the start of `html`, and what follows it.
fn tag(html: &str) -> Option<(Tag, &str)> {
    let mut rest = html.strip_prefix('<')?;
    let closing = rest.starts_with('/');
    if closing {
        rest = &rest[1..];
    }
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(rest.len());
    if end == 0 || !rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let name = rest[..end].to_ascii_lowercase();
    rest = &rest[end..];
    let mut attributes = HashMap::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if let Some(after) = rest.strip_prefix('>') {
            let tag = Tag {
                name,
                closing,
                attributes,
            };
            return Some((tag, after));
        }
        let end = rest
            .find(|c: char| c.is_ascii_whitespace() || "=/>".contains(c))
            .unwrap_or(rest.len());
        if end == 0 {
            return None;
        }
        let key = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            match after.chars().next()? {
                quote @ ('"' | '\'') => {
                    let length = after[1..].find(quote)?;
                    value = &after[1..1 + length];
                    rest = &after[length + 2..];
                }
                _ => {
                    let length = after
                        .find(|c: char| c.is_ascii_whitespace() || c == '>')
                        .unwrap_or(after.len());
                    value = &after[..length];
                    rest = &after[length..];
                }
            }
        }
        // As in HTML, the first of two attributes with one name counts.
        attributes.entry(key).or_insert_with(|| decode(value));
    }
}

/// Numbered character references, and the few named ones in common use.
fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let decoded = rest.find(';').and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code).filter(|&c| c != '\0')?
                }
            };
            Some((c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tags_attributes_and_text() {
        let found = pieces("<IMG src='a b.png' alt=\"x > y &amp; z\" width=40 hidden/>&lt;t&#x41;<!-- c --></sub >")
            .unwrap();
        let [Piece::Tag(img), Piece::Text(text), Piece::Tag(end)] = &found[..] else {
            panic!("{found:?}");
        };
        assert_eq!(img.name, "img");
        assert_eq!(img.attributes["src"], "a b.png");
        assert_eq!(img.attributes["alt"], "x > y & z");
        assert_eq!(img.attributes["width"], "40");
        assert_eq!(img.attributes["hidden"], "");
        assert_eq!(text, "<tA");
        assert!(end.closing && end.name == "sub");
        assert_eq!(decode("a & b &unknown; &#0; é&"), "a & b &unknown; &#0; é&");
        for broken in ["<", "< a>", "<a b='c>", "<!-- open", "<a =b>"] {
            assert_eq!(pieces(broken), None, "{broken}");
        }
    }
}
