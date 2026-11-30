//! `page`, `text` and `par` settings in a Markdown file's front matter, as
//! Typst set rules:
//!
//! ```yaml
//! page:
//!   paper: a4
//!   margin: 2cm
//! ```

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde_yaml::Value;
use typst::syntax::{parse_code, SyntaxKind, SyntaxNode};

use crate::constructs::string_literal;

/// The elements that can be set.
const ELEMENTS: [&str; 3] = ["page", "text", "par"];

/// Names a value may use, beside which any other word is a piece of text.
const CONSTANTS: &[&str] = &[
    "left", "center", "right", "start", "end", "top", "horizon", "bottom", "ltr", "rtl", "ttb",
    "btt", "black", "gray", "silver", "white", "navy", "blue", "aqua", "teal", "eastern",
    "purple", "fuchsia", "maroon", "red", "orange", "yellow", "olive", "green", "lime",
];

/// Functions a value may call.
const COLORS: [&str; 5] = ["rgb", "luma", "cmyk", "oklab", "oklch"];

/// Parameters that take text which can look like something else: the paper
/// `a4`, the numbering `1`, a font called `Red`.
const TEXTUAL: [&str; 6] = ["paper", "numbering", "font", "lang", "region", "script"];

#[derive(Debug, PartialEq)]
pub struct Setting {
    /// Such as `page.margin`, to say which one is at fault.
    pub name: String,
    /// The set rule, one line of Typst.
    pub rule: String,
}

#[derive(Debug, Default)]
pub struct Settings {
    pub settings: Vec<Setting>,
    /// What was asked for but cannot be done, and why.
    pub problems: Vec<String>,
}

/// The text of the front matter a file begins with.
fn front_matter(markdown: &str) -> Option<String> {
    let markdown = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let mut events =
        Parser::new_ext(markdown, Options::ENABLE_YAML_STYLE_METADATA_BLOCKS).into_offset_iter();
    match events.next()? {
        (Event::Start(Tag::MetadataBlock(_)), range) if range.start == 0 => {}
        _ => return None,
    }
    let mut text = String::new();
    for (event, _) in events {
        match event {
            Event::Text(piece) => text.push_str(&piece),
            Event::End(TagEnd::MetadataBlock(_)) => break,
            _ => {}
        }
    }
    Some(text)
}

/// The settings a Markdown file asks for. Other front matter is not ours.
pub fn read(markdown: &str) -> Settings {
    let mut found = Settings::default();
    let Some(text) = front_matter(markdown) else {
        return found;
    };
    let yaml: Value = match serde_yaml::from_str(&text) {
        Ok(yaml) => yaml,
        Err(error) => {
            // Only worth saying if settings were meant.
            let meant = text.lines().any(|line| {
                ELEMENTS
                    .iter()
                    .any(|e| line.strip_prefix(e).is_some_and(|r| r.starts_with(':')))
            });
            if meant {
                found.problems.push(format!(
                    "settings ignored, because the front matter is not valid YAML: {error}"
                ));
            }
            return found;
        }
    };
    for element in ELEMENTS {
        let Some(section) = yaml.get(element) else {
            continue;
        };
        let parameters = match section {
            Value::Null => continue,
            Value::Mapping(map) => map
                .iter()
                .map(|(key, value)| {
                    let key = key.as_str().unwrap_or_default();
                    (key.to_string(), typst_value(value, TEXTUAL.contains(&key)))
                })
                .collect(),
            // Or written as in Typst: `text: (size: 11pt)`.
            Value::String(source) => match typst_parameters(source) {
                Some(parameters) => parameters,
                None => {
                    found.problems.push(format!(
                        "`{element}` ignored: give it settings such as `{element}:` followed by \
                         indented `name: value` lines"
                    ));
                    continue;
                }
            },
            _ => {
                found
                    .problems
                    .push(format!("`{element}` ignored: it is not a list of settings"));
                continue;
            }
        };
        for (key, value) in parameters {
            let name = format!("{element}.{key}");
            if !is_name(&key) {
                found
                    .problems
                    .push(format!("`{name}` ignored: that is not a setting's name"));
                continue;
            }
            match value {
                Ok(value) => {
                    // `#333` is how colors are written outside Typst.
                    let value = match hex_color(&key, &value) {
                        Some(color) => color,
                        None => value,
                    };
                    found.settings.push(Setting {
                        rule: format!("#set {element}({key}: {value})"),
                        name,
                    });
                }
                Err(why) => found.problems.push(format!("`{name}` ignored: {why}")),
            }
        }
    }
    found
}

fn is_name(key: &str) -> bool {
    key.starts_with(|c: char| c.is_ascii_lowercase())
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn hex_color(key: &str, literal: &str) -> Option<String> {
    let digits = literal.strip_prefix("\"#")?.strip_suffix('"')?;
    let hex = matches!(digits.len(), 3 | 4 | 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit());
    (key == "fill" && hex).then(|| format!("rgb({literal})"))
}

/// A YAML value as Typst source. `textual` says that words and numbers are
/// meant as text.
fn typst_value(value: &Value, textual: bool) -> Result<String, String> {
    Ok(match value {
        Value::Null => "none".into(),
        Value::Bool(bool) => bool.to_string(),
        Value::Number(number) => {
            if number.as_f64().is_some_and(|n| !n.is_finite()) {
                return Err("the number is not finite".into());
            }
            if textual {
                string_literal(&number.to_string())
            } else {
                number.to_string()
            }
        }
        Value::String(text) => {
            let text = text.trim();
            let source = expression(text);
            let as_written = match &source {
                _ if matches!(text, "none" | "auto") => true,
                Some(node) if textual => {
                    matches!(node.kind(), SyntaxKind::Str | SyntaxKind::Array)
                }
                Some(_) => true,
                None => false,
            };
            if as_written {
                text.to_string()
            } else {
                string_literal(text)
            }
        }
        Value::Sequence(items) => {
            let mut out = String::from("(");
            for item in items {
                out.push_str(&typst_value(item, textual)?);
                // A single item needs the comma to be a list.
                out.push_str(", ");
            }
            out.push(')');
            out
        }
        Value::Mapping(map) if map.is_empty() => "(:)".into(),
        Value::Mapping(map) => {
            let mut entries = Vec::new();
            for (key, value) in map {
                let key = key.as_str().ok_or("a name is not text")?;
                let key = if is_name(key) {
                    key.to_string()
                } else {
                    string_literal(key)
                };
                entries.push(format!("{key}: {}", typst_value(value, false)?));
            }
            format!("({})", entries.join(", "))
        }
        Value::Tagged(_) => return Err("YAML tags are not supported".into()),
    })
}

/// `source` parsed, if it is one Typst value that does nothing but be a value.
/// Anything that could run other code is turned down.
fn expression(source: &str) -> Option<SyntaxNode> {
    let root = parse_code(source);
    let (errors, _) = root.errors_and_warnings();
    if !errors.is_empty() {
        return None;
    }
    let mut parts = root.children().filter(|n| n.kind() != SyntaxKind::Space);
    let node = parts.next()?;
    (parts.next().is_none() && is_plain(node)).then(|| node.clone())
}

fn is_plain(node: &SyntaxNode) -> bool {
    use SyntaxKind as K;
    match node.kind() {
        K::Space | K::Int | K::Float | K::Numeric | K::Str | K::Bool | K::None | K::Auto => true,
        K::Comma | K::Colon | K::LeftParen | K::RightParen => true,
        K::Plus | K::Minus | K::Star | K::Slash => true,
        K::Ident => CONSTANTS.contains(&node.leaf_text().as_str()),
        K::Array | K::Dict | K::Keyed | K::Parenthesized | K::Unary | K::Binary | K::Args => {
            node.children().all(is_plain)
        }
        // The name before the colon is only a name.
        K::Named => {
            let mut children = node.children();
            children.next().is_some_and(|key| key.kind() == K::Ident) && children.all(is_plain)
        }
        K::FuncCall => {
            let mut children = node.children();
            children.next().is_some_and(|callee| {
                callee.kind() == K::Ident && COLORS.contains(&callee.leaf_text().as_str())
            }) && children.all(is_plain)
        }
        _ => false,
    }
}

type Parameters = Vec<(String, Result<String, String>)>;

/// The names and values in a Typst dictionary such as `(size: 11pt)`.
fn typst_parameters(source: &str) -> Option<Parameters> {
    let node = expression(source.trim())?;
    if node.kind() != SyntaxKind::Dict {
        return None;
    }
    node.children()
        .filter(|n| !matches!(n.kind(), SyntaxKind::LeftParen | SyntaxKind::RightParen))
        .filter(|n| !matches!(n.kind(), SyntaxKind::Space | SyntaxKind::Comma | SyntaxKind::Colon))
        .map(|pair| {
            if pair.kind() != SyntaxKind::Named {
                return None;
            }
            let mut parts = pair
                .children()
                .filter(|n| !matches!(n.kind(), SyntaxKind::Space | SyntaxKind::Colon));
            let key = parts.next()?.leaf_text().to_string();
            let value = parts.next()?.full_text().to_string();
            Some((key, Ok(value)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(yaml: &str) -> Vec<String> {
        let found = read(&format!("---\n{yaml}\n---\n\ntext"));
        assert!(found.problems.is_empty(), "{:?}", found.problems);
        found.settings.into_iter().map(|s| s.rule).collect()
    }

    #[test]
    fn writes_set_rules_from_front_matter() {
        let yaml = "title: ignored\nmath: typst\n\
                    page:\n  paper: a4  # a comment\n  margin:\n    x: 2cm\n    y: 1in\n  \
                    numbering: 1\n  flipped: true\n\
                    text:\n  font: New Computer Modern\n  size: 11pt\n  fill: \"#333333\"\n  lang: en\n\
                    par:\n  justify: true\n  leading: 0.8em\n  first-line-indent: 1em";
        assert_eq!(
            rules(yaml),
            [
                "#set page(paper: \"a4\")",
                "#set page(margin: (x: 2cm, y: 1in))",
                "#set page(numbering: \"1\")",
                "#set page(flipped: true)",
                "#set text(font: \"New Computer Modern\")",
                "#set text(size: 11pt)",
                "#set text(fill: rgb(\"#333333\"))",
                "#set text(lang: \"en\")",
                "#set par(justify: true)",
                "#set par(leading: 0.8em)",
                "#set par(first-line-indent: 1em)",
            ]
        );
        assert_eq!(
            rules("text: {font: [Libertinus Serif, Red], fill: navy, weight: bold}\n\
                   page: '(margin: (left: 1in + 2pt), fill: rgb(\"#fafafa\"))'"),
            [
                "#set page(margin: (left: 1in + 2pt))",
                "#set page(fill: rgb(\"#fafafa\"))",
                "#set text(font: (\"Libertinus Serif\", \"Red\", ))",
                "#set text(fill: navy)",
                "#set text(weight: \"bold\")",
            ]
        );
        assert_eq!(
            rules("page:\n  numbering: '\"(1)\"'\n  header: none\ntext:\n  font: '(\"A\", \"B\")'\npar:"),
            [
                "#set page(numbering: \"(1)\")",
                "#set page(header: none)",
                "#set text(font: (\"A\", \"B\"))",
            ]
        );
    }

    #[test]
    fn treats_code_in_front_matter_as_text() {
        for code in [
            "read(\"x\")",
            "{ panic(1) }",
            "[#panic(1)]",
            "1pt) #panic(1",
            "(a: panic(1))",
            "rgb(read(\"x\"))",
            "red.lighten(1%)",
            "context 1",
            "1pt /* c */",
            "1 == 1",
            "x = 1",
            "eval(\"1\")",
            "(..sys.inputs)",
            "() => 1",
            "1pt; panic(1)",
            "1pt\n#panic(1)",
        ] {
            assert_eq!(expression(code), None, "{code:?}");
            let value = typst_value(&Value::String(code.into()), false).unwrap();
            assert_eq!(value, string_literal(code.trim()));
        }
        // Neither a key nor a Typst-style section can carry code either.
        let found = read("---\npage:\n  \"a) #panic(1\": 1\ntext: '(size: panic(1))'\n---\n");
        assert!(found.settings.is_empty(), "{:?}", found.settings);
        assert_eq!(found.problems.len(), 2, "{:?}", found.problems);
    }

    #[test]
    fn leaves_other_front_matter_alone() {
        for markdown in [
            "page:\n  paper: a4\n",
            "text\n\n---\npage:\n  paper: a4\n---\n",
            "---\ntitle: a: b\n---\n",
            "---\ntags: [a]\n---\n",
        ] {
            let found = read(markdown);
            assert!(found.settings.is_empty() && found.problems.is_empty(), "{markdown:?}");
        }
        assert_eq!(read("---\npage:\n  paper: a4\n bad\n---\n").problems.len(), 1);
        assert_eq!(read("---\npage: 3\n---\n").problems.len(), 1);
        assert_eq!(read("\u{feff}---\npar: {justify: true}\n---\n").settings.len(), 1);
    }
}
