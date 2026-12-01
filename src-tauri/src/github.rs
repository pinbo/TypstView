//! Exporting a Markdown file as GitHub-flavored Markdown, with its Typst
//! evaluated.
//!
//! The source is kept as written, so that comments, HTML and layout survive.
//! Only what GitHub cannot show is replaced: `typ` code by what it produces,
//! Typst math by LaTeX, `x^2^` and `H~2~O` by tags, and the front matter
//! settings by nothing.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};

use crate::engine::{Diagnostic, Engine};
use crate::markdown::{self, Dialect};
use crate::to_markdown::{self, Markdown};

/// Something in the source to be replaced.
struct Edit {
    range: Range<usize>,
    text: String,
}

enum Found {
    /// The `index`-th piece of Typst code to be run.
    Run { index: usize, block: bool },
    Math { text: String, block: bool },
}

pub fn export(
    engine: &mut Engine,
    path: Option<&Path>,
    source: &str,
    assets_folder: &str,
) -> Result<(Markdown, Vec<Diagnostic>), Vec<Diagnostic>> {
    let source = markdown::clean(source);
    let (found, forced) = find(&source);

    // Run the code as the preview does: in one document, in order.
    let mut results = BTreeMap::new();
    let mut footnotes = String::new();
    let mut assets = Vec::new();
    let mut warnings = Vec::new();
    let mut notes = Vec::new();
    if found.iter().any(|(_, f)| matches!(f, Found::Run { .. })) {
        let (settings, problems) = engine.usable_settings(path, &source);
        let document = markdown::to_evaluation_document(&source, &settings);
        let (html, found_warnings) = engine.markdown_html(path, document)?;
        warnings.extend(problems);
        warnings.extend(found_warnings);
        let converted = to_markdown::convert(&html, assets_folder);
        notes = converted.notes;
        for (_, item) in &found {
            if let Found::Run { index, .. } = item {
                match fragment(&converted.text, *index) {
                    Some(result) => {
                        results.insert(*index, result);
                    }
                    None => notes.push(
                        "a piece of Typst code produced nothing that could be found, and was left \
                         as written"
                            .into(),
                    ),
                }
            }
        }
        footnotes = take_footnotes(&mut results, &converted.text);
        // Only the images that code produced; the file's own stay where they are.
        assets = converted
            .assets
            .into_iter()
            .filter(|(name, _)| {
                let link = to_markdown::encode_url(&format!("{assets_folder}/{name}"));
                results.values().any(|r| r.text.contains(&link)) || footnotes.contains(&link)
            })
            .collect();
        if results.values().any(|r| r.text.contains("](#")) {
            notes.push(
                "links within the document that code made, such as an outline's, may not work"
                    .into(),
            );
        }
    }

    let mut edits = Vec::new();
    if let Some(edit) = front_matter(&source) {
        edits.push(edit);
    }
    for (at, tag) in markdown::short_forms(&source) {
        edits.push(Edit {
            range: at..at + 1,
            text: tag.to_string(),
        });
    }
    for (place, item) in found {
        let in_table = place.in_table;
        let range = place.range;
        match item {
            Found::Run { index, block } => {
                let Some(result) = results.get(&index) else {
                    continue;
                };
                edits.push(if block {
                    replace_block(&source, range, &result.text)
                } else {
                    replace_inline(&source, range, result)
                });
            }
            Found::Math { text, block } => {
                let choices = forced.unwrap_or_else(|| markdown::dialects(&text));
                // What is or may well be LaTeX stays as written.
                if choices.first() != Some(&Dialect::Typst) {
                    continue;
                }
                match engine.latex_of_typst_math(path, &text, block) {
                    Ok(mut latex) => {
                        if in_table {
                            latex = latex.replace("\\|", "\\Vert ").replace('|', "\\vert ");
                        }
                        let text = if block {
                            let lines = if source[range.clone()].contains('\n') {
                                format!("$$\n{latex}\n$$")
                            } else {
                                format!("$${latex}$$")
                            };
                            indent_like(&source, range.start, &lines)
                        } else {
                            format!("${latex}$")
                        };
                        edits.push(Edit { range, text });
                    }
                    Err(why) if !choices.contains(&Dialect::Latex) => {
                        warnings.push(Diagnostic::warning(format!(
                            "an equation was left as written, because Typst could not read it: \
                             {} ({why})",
                            text.trim()
                        )));
                    }
                    Err(_) => {}
                }
            }
        }
    }

    let mut text = apply(&source, edits);
    if !footnotes.is_empty() {
        text = format!("{}\n\n{footnotes}\n", text.trim_end());
    }
    Ok((
        Markdown {
            text,
            assets,
            notes,
        },
        warnings,
    ))
}

struct Place {
    range: Range<usize>,
    in_table: bool,
}

/// The code to be run and the equations, in order, and the math syntax the
/// front matter insists on.
fn find(source: &str) -> (Vec<(Place, Found)>, Option<&'static [Dialect]>) {
    let mut found = Vec::new();
    let mut forced = None;
    let mut runs = 0;
    let (mut images, mut tables) = (0, 0);
    let mut metadata = false;
    // The `typ` block being read.
    let mut block: Option<Range<usize>> = None;
    for (event, range) in Parser::new_ext(source, markdown::options()).into_offset_iter() {
        let place = |range| Place {
            range,
            in_table: tables > 0,
        };
        match event {
            Event::Start(Tag::MetadataBlock(_)) => metadata = true,
            Event::End(TagEnd::MetadataBlock(_)) => metadata = false,
            Event::Text(text) if metadata => forced = markdown::forced_dialect(&text).or(forced),
            Event::Start(Tag::Image { .. }) => images += 1,
            Event::End(TagEnd::Image) => images -= 1,
            Event::Start(Tag::Table(_)) => tables += 1,
            Event::End(TagEnd::Table) => tables -= 1,
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))
                if markdown::language(&info) == markdown::RUN_LANGUAGE =>
            {
                block = Some(range);
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(range) = block.take() {
                    let item = Found::Run {
                        index: runs,
                        block: true,
                    };
                    found.push((place(range), item));
                    runs += 1;
                }
            }
            Event::Code(code) if images == 0 && markdown::inline_run(&code).is_some() => {
                let item = Found::Run {
                    index: runs,
                    block: false,
                };
                found.push((place(range), item));
                runs += 1;
            }
            Event::InlineMath(text) | Event::DisplayMath(text) => {
                let block = source[range.clone()].starts_with("$$");
                let text = text.into_string();
                found.push((place(range), Found::Math { text, block }));
            }
            _ => {}
        }
    }
    (found, forced)
}

/// What one piece of code produced.
struct Produced {
    text: String,
    /// It stands by itself, as a list or several paragraphs do.
    standalone: bool,
}

/// What is between the two markers around the `index`-th piece of code.
fn fragment(converted: &str, index: usize) -> Option<Produced> {
    let (open, close) = markdown::run_markers(index);
    let start = converted.find(&open)?;
    let end = start + converted[start..].find(&close)?;
    let inner = &converted[start + open.len()..end];
    // Inside a quote or list item, every line carries its prefix.
    let line = converted[..start].rfind('\n').map_or(0, |i| i + 1);
    let depth = converted[line..start]
        .chars()
        .take_while(|&c| c == '>' || c == ' ')
        .count();
    let lines: Vec<&str> = inner
        .split('\n')
        .enumerate()
        .map(|(i, text)| {
            if i == 0 {
                return text;
            }
            let strip = text
                .char_indices()
                .take(depth)
                .take_while(|&(_, c)| c == '>' || c == ' ')
                .count();
            &text[strip..]
        })
        .collect();
    let text = lines.join("\n");
    // The closing marker may have left its line's prefix behind.
    let mut text = text.trim_end();
    while let Some(shorter) = text.strip_suffix("\n>") {
        text = shorter.trim_end();
    }
    Some(Produced {
        standalone: text.starts_with('\n'),
        text: text.trim_matches('\n').trim_end().to_string(),
    })
}

/// Footnotes that code made: renamed, so as not to clash with the file's own,
/// and their texts gathered.
fn take_footnotes(results: &mut BTreeMap<usize, Produced>, converted: &str) -> String {
    let mut definitions = Vec::new();
    let mut waiting: Vec<usize> = Vec::new();
    let rename = |text: &str, waiting: &mut Vec<usize>| {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find("[^") {
            let digits: String = rest[at + 2..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            let end = at + 2 + digits.len();
            let escaped = rest[..at].ends_with('\\');
            match digits.parse::<usize>() {
                Ok(number) if !escaped && rest[end..].starts_with(']') => {
                    out.push_str(&rest[..at]);
                    out.push_str(&format!("[^typ-{number}]"));
                    waiting.push(number);
                    rest = &rest[end + 1..];
                }
                _ => {
                    out.push_str(&rest[..at + 2]);
                    rest = &rest[at + 2..];
                }
            }
        }
        out.push_str(rest);
        out
    };
    for result in results.values_mut() {
        result.text = rename(&result.text, &mut waiting);
    }
    let mut done = Vec::new();
    // A footnote may itself hold footnotes.
    let mut next = 0;
    while next < waiting.len() {
        let number = waiting[next];
        next += 1;
        if done.contains(&number) {
            continue;
        }
        done.push(number);
        let marker = format!("[^{number}]: ");
        let mut lines = converted
            .lines()
            .skip_while(|line| !line.starts_with(&marker));
        let Some(first) = lines.next() else { continue };
        let mut body = vec![first[marker.len()..].to_string()];
        body.extend(
            lines
                .take_while(|line| line.is_empty() || line.starts_with("    "))
                .map(str::to_string),
        );
        let body = rename(body.join("\n").trim_end(), &mut waiting);
        definitions.push((number, format!("[^typ-{number}]: {body}")));
    }
    definitions.sort();
    let texts: Vec<String> = definitions.into_iter().map(|(_, text)| text).collect();
    texts.join("\n")
}

/// What starts each further line of a replacement at `at`, so that it stays in
/// the same quote or list item.
fn continuation(source: &str, at: usize) -> String {
    let line = source[..at].rfind('\n').map_or(0, |i| i + 1);
    source[line..at]
        .chars()
        .take_while(|&c| matches!(c, '>' | ' ' | '\t' | '-' | '*' | '+' | '.' | ')') || c.is_ascii_digit())
        .map(|c| if c == '>' || c == '\t' { c } else { ' ' })
        .collect()
}

fn indent_like(source: &str, at: usize, text: &str) -> String {
    let prefix = continuation(source, at);
    let lines: Vec<String> = text
        .split('\n')
        .enumerate()
        .map(|(i, line)| match (i, line.is_empty()) {
            (0, _) => line.to_string(),
            (_, true) => prefix.trim_end().to_string(),
            (_, false) => format!("{prefix}{line}"),
        })
        .collect();
    lines.join("\n")
}

fn replace_block(source: &str, range: Range<usize>, result: &str) -> Edit {
    let line = source[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let before = &source[line..range.start];
    let plain = before.chars().all(|c| matches!(c, '>' | ' ' | '\t'));
    // The range may or may not take in the fence's own line break.
    let mut end = range.end;
    if source[..end].ends_with('\n') {
        end -= 1;
    }
    if result.is_empty() {
        if !plain {
            return Edit {
                range: range.start..end,
                text: String::new(),
            };
        }
        // Take the lines away, and a blank line that would be left over.
        let mut end = (end + 1).min(source.len());
        let blank_before = line == 0 || source[..line].ends_with("\n\n");
        if blank_before && source[end..].starts_with('\n') {
            end += 1;
        }
        return Edit {
            range: line..end,
            text: String::new(),
        };
    }
    let mut text = indent_like(source, range.start, result);
    let mut start = range.start;
    // Without its fence, the result must not run into what is around it.
    let blank = continuation(source, range.start).trim_end().to_string();
    let previous = source[..line.saturating_sub(1)]
        .rsplit('\n')
        .next()
        .unwrap_or_default();
    if line > 0 && plain && !previous.trim_matches(['>', ' ', '\t']).is_empty() {
        text = format!("{blank}\n{before}{text}");
        start = line;
    }
    let following = source[(end + 1).min(source.len())..]
        .split('\n')
        .next()
        .unwrap_or_default();
    if !following.trim_matches(['>', ' ', '\t']).is_empty() {
        text.push('\n');
        text.push_str(&blank);
    }
    Edit {
        range: start..end,
        text,
    }
}

fn replace_inline(source: &str, range: Range<usize>, result: &Produced) -> Edit {
    let line = source[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let starts_line = source[line..range.start]
        .chars()
        .all(|c| matches!(c, '>' | ' ' | '\t'));
    // At the start of a line, text must not turn into a heading or list.
    let text = if starts_line && !result.standalone {
        to_markdown::escape_line_start(&result.text)
    } else {
        result.text.clone()
    };
    let text = indent_like(source, range.start, &text);
    Edit { range, text }
}

/// Take the keys that only mean something to TypstView out of the front matter,
/// and the front matter with them if nothing is left.
fn front_matter(source: &str) -> Option<Edit> {
    let mut parser = Parser::new_ext(source, markdown::options()).into_offset_iter();
    let (Event::Start(Tag::MetadataBlock(_)), range) = parser.next()? else {
        return None;
    };
    if range.start != 0 {
        return None;
    }
    let block = source[range.clone()].trim_end_matches('\n');
    let lines: Vec<&str> = block.split('\n').collect();
    if lines.len() < 2 {
        return None;
    }
    let mut kept = Vec::new();
    let mut removing = false;
    for line in &lines[1..lines.len() - 1] {
        let nested = line.is_empty() || line.starts_with([' ', '\t']);
        if !nested {
            removing = ["page", "text", "par", "math"]
                .iter()
                .any(|key| line.strip_prefix(key).is_some_and(|r| r.starts_with(':')));
        }
        if !removing {
            kept.push(*line);
        }
    }
    if kept.len() == lines.len() - 2 {
        return None;
    }
    if kept
        .iter()
        .all(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
    {
        // With the blank lines that followed it.
        let rest = &source[range.end..];
        let end = range.end + (rest.len() - rest.trim_start_matches('\n').len());
        return Some(Edit {
            range: 0..end,
            text: String::new(),
        });
    }
    let text = format!(
        "{}\n{}\n{}",
        lines[0],
        kept.join("\n").trim_end(),
        lines[lines.len() - 1]
    );
    Some(Edit {
        range: 0..block.len(),
        text,
    })
}

fn apply(source: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|e| e.range.start);
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    for edit in edits {
        // Edits do not overlap; skip rather than garble if they ever did.
        if edit.range.start < at {
            continue;
        }
        out.push_str(&source[at..edit.range.start]);
        out.push_str(&edit.text);
        at = edit.range.end;
    }
    out.push_str(&source[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::engine;

    fn github(source: &str) -> String {
        let path = Path::new("/nowhere/notes.md");
        let (markdown, _) = export(&mut engine(), Some(path), source, "f")
            .unwrap_or_else(|e| panic!("{source:?}: {e:?}"));
        markdown.text
    }

    #[test]
    fn puts_values_in_place_of_typst_code() {
        assert_eq!(
            github(
                "# Scores\n\n```typ\n#let scores = (1, 2, 3)\n```\n\n\
                 The total is `typ #scores.sum()`.\n"
            ),
            "# Scores\n\nThe total is 6.\n"
        );
        // What a block shows takes its place, as Markdown.
        assert_eq!(
            github(
                "before\n```typ\n== Made\n\n*bold* and a_b\n\n#for n in (1, 2) [\n- item #n\n]\n```\nafter\n"
            ),
            "before\n\n## Made\n\n**bold** and a\\_b\n\n- item 1\n- item 2\n\nafter\n"
        );
        assert_eq!(
            github("```{typ}\n#table(columns: 2, [a], [b])\n```\n"),
            "|  |  |\n| --- | --- |\n| a | b |\n"
        );
        // In quotes, list items and table cells.
        assert_eq!(
            github("> ```typ\n> one\n>\n> two\n> ```\n\n- item\n\n  ```typ\n  - a\n  - b\n  ```\n"),
            "> one\n>\n> two\n\n- item\n\n  - a\n  - b\n"
        );
        assert_eq!(
            github("| x | y |\n|---|---|\n| `typ #(2 * 3)` | `typ #\"a\\|b\"` |\n"),
            "| x | y |\n|---|---|\n| 6 | a\\|b |\n"
        );
        // A block against the text around it does not run into it.
        assert_eq!(
            github("> before\n> ```typ\n> made\n> ```\n> after\n"),
            "> before\n>\n> made\n>\n> after\n"
        );
        // A value cannot start a list by being first on its line.
        assert_eq!(github("`typ #\"1. one\"`\n"), "1\\. one\n");
        assert_eq!(
            github("> Sum: `typ #(1 + 1)`, then\n> `typ #\"- no\"` and `typ #strong[yes]`\n"),
            "> Sum: 2, then\n> \\- no and **yes**\n"
        );
    }

    #[test]
    fn leaves_other_markdown_as_written() {
        let source = "---\ntitle: Mine\n---\n\n<!-- note -->\n\n*  odd   spacing\n\n\
                      `typst #today` and `code`\n\n```typst\n#let x = 1\n```\n\n\
                      ![](gone.png) <span style=\"color: red\">r</span> $\\alpha$ $x$ $mc^2$\n";
        assert_eq!(github(source), source);
    }

    #[test]
    fn rewrites_what_github_cannot_show() {
        assert_eq!(
            github("x^2^ and H~2~O, ~one~ but ~~gone~~ and `a^2^`\n"),
            "x<sup>2</sup> and H<sub>2</sub>O, <sub>one</sub> but ~~gone~~ and `a^2^`\n"
        );
        assert_eq!(
            github("$sum_(k=1)^n k$ and $alpha$\n\n$$\n(a)/2\n$$\n\n| m |\n|---|\n| $abs(x)$ |\n")
                .replace('\n', "~"),
            "$\\sum_{k=1}^nk$ and $\\alpha$~~$$~\\frac{a}{2}~$$~~| m |~|---|~| $\\vert x\\vert $ |~"
        );
        assert_eq!(
            github("---\nmath: typst\npage:\n  paper: a4\n\ntext:\n  size: 9pt\n---\n\n$x_1$\n"),
            "$x_1$\n"
        );
        assert_eq!(
            github("---\npar: {justify: true}\ntitle: T\ntags:\n  - a\n---\ntext\n"),
            "---\ntitle: T\ntags:\n  - a\n---\ntext\n"
        );
    }

    #[test]
    fn carries_footnotes_and_images_that_code_makes() {
        let path = Path::new("/nowhere/notes.md");
        let source = "Mine.[^1]\n\n\
                      ```typ\nTheirs.#footnote[From *code*.]\n\n\
                      #image(bytes(\"<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'/>\"))\n```\n\n\
                      [^1]: Written by hand.\n";
        let (markdown, _) = export(&mut engine(), Some(path), source, "my files").unwrap();
        assert_eq!(markdown.assets.len(), 1);
        let text = markdown.text;
        assert!(text.starts_with("Mine.[^1]\n\nTheirs.[^typ-"), "{text}");
        assert!(text.contains("![](my%20files/image-1.svg)"), "{text}");
        assert!(text.contains("[^1]: Written by hand.\n\n[^typ-"), "{text}");
        assert!(text.ends_with("]: From **code**.\n"), "{text}");
    }

    #[test]
    fn keeps_exported_code_within_limits_and_reports_mistakes() {
        let path = Path::new("/nowhere/notes.md");
        let fails = |source: &str| export(&mut engine(), Some(path), source, "f").is_err();
        assert!(fails("`typ #nope`"));
        assert!(fails("```typ\n#read(\"secret.txt\")\n```"));
        assert!(fails("```typ\n#import \"@preview/example:0.1.0\": *\n```"));
        let (markdown, warnings) =
            export(&mut engine(), Some(path), "$sum_(k=1)^n oops$", "f").unwrap();
        assert_eq!(markdown.text, "$sum_(k=1)^n oops$");
        assert!(warnings[0].message.contains("oops"), "{warnings:?}");
    }
}
