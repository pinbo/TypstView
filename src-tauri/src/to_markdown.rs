//! Markdown export: GitHub-flavored Markdown made from the document tree of
//! Typst's HTML export. Typst has by then run templates, includes and scripts,
//! and numbered headings, references and citations.

use std::collections::{HashMap, HashSet};

use base64::Engine as _;
use typst_html::{HtmlDocument, HtmlElement, HtmlNode};

use crate::latex;

pub struct Markdown {
    pub text: String,
    /// Images, as file names in the assets folder and their contents.
    pub assets: Vec<(String, Vec<u8>)>,
    /// What could not be carried over.
    pub notes: Vec<String>,
}

/// `assets_folder` is where the images will be, relative to the Markdown file.
pub fn convert(document: &HtmlDocument, assets_folder: &str) -> Markdown {
    let root = document.root();
    let mut writer = Writer {
        assets_folder: assets_folder.to_string(),
        // `#title` is the only source of a first-level heading. Without one,
        // headings move up so the text starts at `#`.
        heading_shift: usize::from(!contains(root, &|e| tag_name(e) == "h1")),
        ..Writer::default()
    };
    writer.survey(root);
    let body = elements(root).find(|e| tag_name(e) == "body").unwrap_or(root);
    let mut text = writer.blocks(&body.children).join("\n\n");
    if !text.is_empty() {
        text.push('\n');
    }
    Markdown { text, assets: writer.assets, notes: writer.notes }
}

pub fn tag_name(element: &HtmlElement) -> &'static str {
    // Tag names are interned for the life of the program.
    let name = element.tag.resolve();
    NAMES.iter().find(|n| **n == &*name).copied().unwrap_or("")
}

/// The elements the converters treat specially.
const NAMES: &[&str] = &[
    "a", "aside", "b", "blockquote", "body", "br", "caption", "code", "dd", "del", "div", "dl",
    "dt", "em", "figcaption", "figure", "footer", "h1", "h2", "h3", "h4", "h5", "h6", "header",
    "hr", "i", "img", "li", "main", "mark", "math", "mfrac", "mi", "mn", "mo", "mover",
    "mphantom", "mroot", "mrow", "mspace", "msqrt", "msub", "msubsup", "msup", "mtable", "mtd",
    "mtext", "mtr", "munder", "munderover", "nav", "ol", "p", "pre", "s", "section", "span",
    "strong", "sub", "summary", "sup", "table", "tbody", "td", "tfoot", "th", "thead", "tr", "u",
    "ul",
];

/// The first `<math>` element below `element`.
pub fn math_in(element: &HtmlElement) -> Option<&HtmlElement> {
    elements(element).find_map(|child| {
        if tag_name(child) == "math" {
            Some(child)
        } else {
            math_in(child)
        }
    })
}

pub fn attribute<'a>(element: &'a HtmlElement, name: &str) -> Option<&'a str> {
    element
        .attrs
        .0
        .iter()
        .find(|(key, _)| &*key.resolve() == name)
        .map(|(_, value)| value.as_str())
}

pub fn elements(element: &HtmlElement) -> impl Iterator<Item = &HtmlElement> {
    element.children.iter().filter_map(|node| match node {
        HtmlNode::Element(child) => Some(child),
        _ => None,
    })
}

/// The text inside an element, with line breaks as `\n`.
pub fn text_content(element: &HtmlElement) -> String {
    let mut out = String::new();
    for node in &element.children {
        match node {
            HtmlNode::Text(text, _) => out.push_str(text),
            HtmlNode::Element(child) if tag_name(child) == "br" => out.push('\n'),
            HtmlNode::Element(child) => out.push_str(&text_content(child)),
            _ => {}
        }
    }
    out
}

fn contains(element: &HtmlElement, test: &dyn Fn(&HtmlElement) -> bool) -> bool {
    elements(element).any(|child| test(child) || contains(child, test))
}

fn role(element: &HtmlElement) -> &str {
    attribute(element, "role").unwrap_or_default()
}

fn is_block(element: &HtmlElement) -> bool {
    match tag_name(element) {
        "aside" | "blockquote" | "div" | "dl" | "figcaption" | "figure" | "footer" | "h1" | "h2"
        | "h3" | "h4" | "h5" | "h6" | "header" | "hr" | "main" | "nav" | "ol" | "p" | "pre"
        | "section" | "table" | "ul" | "li" | "summary" => true,
        // An image inside a paragraph is reached through the paragraph.
        "img" => true,
        "math" => attribute(element, "display") == Some("block"),
        _ => false,
    }
}

#[derive(Default)]
struct Writer {
    assets_folder: String,
    assets: Vec<(String, Vec<u8>)>,
    notes: Vec<String>,
    heading_shift: usize,
    /// Ids that some link points to, and so need an anchor.
    targets: HashSet<String>,
    /// The id of each footnote's text, and its number.
    footnotes: HashMap<String, usize>,
    in_table: bool,
}

impl Writer {
    fn survey(&mut self, element: &HtmlElement) {
        for child in elements(element) {
            if role(child) == "doc-endnotes" {
                for list in elements(child) {
                    for item in elements(list) {
                        if let Some(id) = attribute(item, "id") {
                            let number = self.footnotes.len() + 1;
                            self.footnotes.insert(id.to_string(), number);
                        }
                    }
                }
            }
            // Links back to where something was cited are left out.
            if role(child) != "doc-backlink" {
                if let Some(target) =
                    attribute(child, "href").and_then(|href| href.strip_prefix('#'))
                {
                    if role(child) != "doc-noteref" {
                        self.targets.insert(target.to_string());
                    }
                }
                self.survey(child);
            }
        }
    }

    fn note(&mut self, note: &str) {
        if !self.notes.iter().any(|n| n == note) {
            self.notes.push(note.to_string());
        }
    }

    /// An HTML anchor, if something links to this element.
    fn anchor(&self, element: &HtmlElement) -> String {
        match attribute(element, "id") {
            Some(id) if self.targets.contains(id) => {
                format!("<a id=\"{}\"></a>", id.replace('"', "&quot;"))
            }
            _ => String::new(),
        }
    }

    // ------------------------------------------------------------ Blocks

    /// Block elements become blocks; runs of anything between them become
    /// paragraphs.
    fn blocks(&mut self, nodes: &[HtmlNode]) -> Vec<String> {
        let mut blocks = Vec::new();
        let mut inline = String::new();
        for node in nodes {
            match node {
                HtmlNode::Element(element) if is_block(element) => {
                    flush(&mut blocks, &mut inline);
                    self.block(element, &mut blocks);
                }
                _ => self.inline_node(node, &mut inline),
            }
        }
        flush(&mut blocks, &mut inline);
        blocks
    }

    fn block(&mut self, element: &HtmlElement, blocks: &mut Vec<String>) {
        let anchor = self.anchor(element);
        match tag_name(element) {
            name @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                let level = (name[1..].parse::<usize>().unwrap_or(1) - self.heading_shift).max(1);
                let text = one_line(&self.inline(element), " ");
                blocks.push(format!("{} {anchor}{text}", "#".repeat(level.min(6))));
            }
            "p" => {
                let mut inline = anchor;
                inline.push_str(&self.inline(element));
                flush(blocks, &mut inline);
            }
            "pre" => {
                let code = elements(element).find(|e| tag_name(e) == "code");
                let language = code.and_then(|c| attribute(c, "data-lang")).unwrap_or_default();
                let text = text_content(element);
                let fence = "`".repeat((longest_run(&text, '`') + 1).max(3));
                let text = text.strip_suffix('\n').unwrap_or(&text);
                blocks.push(format!("{fence}{language}\n{text}\n{fence}"));
            }
            "math" => {
                if !anchor.is_empty() {
                    blocks.push(anchor);
                }
                blocks.push(format!("$$\n{}\n$$", latex::convert(element).trim()));
            }
            "blockquote" => {
                let mut quoted = self.blocks(&element.children).join("\n\n");
                if !anchor.is_empty() {
                    quoted.insert_str(0, &anchor);
                }
                blocks.push(prefix_lines(&quoted, "> ", "> "));
            }
            "ul" => {
                if !anchor.is_empty() {
                    blocks.push(anchor);
                }
                blocks.push(self.list(element, None));
            }
            "ol" => {
                if !anchor.is_empty() {
                    blocks.push(anchor);
                }
                // Outlines and the like write their own numbers.
                let unmarked = element.css.to_inline().to_string().contains("list-style-type: none")
                    || attribute(element, "style").is_some_and(|s| s.contains("list-style-type"));
                let start = attribute(element, "start").and_then(|s| s.parse().ok()).unwrap_or(1);
                blocks.push(self.list(element, (!unmarked).then_some(start)));
            }
            "dl" => blocks.push(self.terms(element)),
            "table" => {
                if !anchor.is_empty() {
                    blocks.push(anchor);
                }
                blocks.push(self.table(element));
            }
            "hr" => blocks.push("---".into()),
            "img" => {
                let mut image = anchor;
                self.image(element, &mut image);
                flush(blocks, &mut image);
            }
            "section" if role(element) == "doc-endnotes" => self.endnotes(element, blocks),
            _ => {
                if !anchor.is_empty() {
                    blocks.push(anchor);
                }
                blocks.extend(self.blocks(&element.children));
            }
        }
    }

    /// `number` is the first number of an ordered list.
    fn list(&mut self, element: &HtmlElement, mut number: Option<i64>) -> String {
        let items: Vec<&HtmlElement> = elements(element).filter(|e| tag_name(e) == "li").collect();
        // A list is loose if any item holds several paragraphs.
        let loose = items
            .iter()
            .any(|li| elements(li).filter(|e| tag_name(e) == "p").count() > 1);
        let rendered: Vec<String> = items
            .into_iter()
            .map(|item| {
                if let Some(value) = attribute(item, "value").and_then(|v| v.parse().ok()) {
                    number = number.map(|_| value);
                }
                let marker = match number {
                    Some(n) => format!("{n}. "),
                    None => "- ".into(),
                };
                number = number.map(|n| n + 1);
                let mut body = self.blocks(&item.children).join(if loose { "\n\n" } else { "\n" });
                body.insert_str(0, &self.anchor(item));
                prefix_lines(&body, &marker, &" ".repeat(marker.len()))
            })
            .collect();
        rendered.join(if loose { "\n\n" } else { "\n" })
    }

    fn terms(&mut self, element: &HtmlElement) -> String {
        let mut items: Vec<String> = Vec::new();
        for child in elements(element) {
            if tag_name(child) == "dt" {
                let term = one_line(&self.inline(child), " ");
                items.push(format!("**{term}**"));
            } else {
                let description = self.blocks(&child.children).join("\n\n");
                let indented = prefix_lines(&description, "", "  ");
                match items.last_mut() {
                    Some(item) => {
                        item.push_str(": ");
                        item.push_str(&indented);
                    }
                    None => items.push(indented),
                }
            }
        }
        let items: Vec<String> = items.iter().map(|i| format!("- {i}")).collect();
        items.join("\n")
    }

    fn table(&mut self, element: &HtmlElement) -> String {
        let mut rows: Vec<(&HtmlElement, bool)> = Vec::new();
        let mut captions = Vec::new();
        for child in elements(element) {
            match tag_name(child) {
                "tr" => rows.push((child, false)),
                "caption" => captions.push(child),
                section => {
                    let head = section == "thead";
                    rows.extend(elements(child).map(|row| (row, head)));
                }
            }
        }

        // Markdown has no merged cells: the text goes in the first of them.
        let mut grid: Vec<Vec<Option<String>>> = vec![Vec::new(); rows.len()];
        let was_in_table = std::mem::replace(&mut self.in_table, true);
        for (y, (row, _)) in rows.iter().enumerate() {
            let mut x = 0;
            for cell in elements(row) {
                while grid[y].get(x).is_some_and(Option::is_some) {
                    x += 1;
                }
                let span = |name| {
                    attribute(cell, name).and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).max(1)
                };
                let (width, height) = (span("colspan"), span("rowspan"));
                if width > 1 || height > 1 {
                    self.note("merged table cells were split");
                }
                let text = one_line(&self.blocks(&cell.children).join("\n\n"), "<br>");
                let mut text = Some(text);
                for line in grid.iter_mut().skip(y).take(height) {
                    if line.len() < x + width {
                        line.resize(x + width, None);
                    }
                    for slot in &mut line[x..x + width] {
                        *slot = Some(text.take().unwrap_or_default());
                    }
                }
                x += width;
            }
        }
        self.in_table = was_in_table;

        let columns = grid.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return String::new();
        }
        let line = |cells: &[Option<String>]| {
            let cells: Vec<&str> = (0..columns)
                .map(|x| cells.get(x).and_then(Option::as_deref).unwrap_or(""))
                .collect();
            format!("| {} |", cells.join(" | "))
        };
        let has_header = rows
            .first()
            .is_some_and(|(row, head)| *head || elements(row).all(|c| tag_name(c) == "th"));
        let mut lines = Vec::new();
        // Markdown requires a header row, if only an empty one.
        let body = if has_header { &grid[1..] } else { &grid[..] };
        lines.push(line(if has_header { &grid[0] } else { &[] }));
        lines.push(format!("|{}", " --- |".repeat(columns)));
        lines.extend(body.iter().map(|cells| line(cells)));
        let mut out = lines.join("\n");
        for caption in captions {
            out.push_str("\n\n");
            out.push_str(&self.inline(caption));
        }
        out
    }

    fn endnotes(&mut self, element: &HtmlElement, blocks: &mut Vec<String>) {
        for list in elements(element) {
            for item in elements(list) {
                let Some(&number) = attribute(item, "id").and_then(|id| self.footnotes.get(id))
                else {
                    continue;
                };
                // Without the number that links back.
                let nodes: Vec<HtmlNode> = item
                    .children
                    .iter()
                    .filter(|n| !matches!(n, HtmlNode::Element(e) if role(e) == "doc-backlink"))
                    .cloned()
                    .collect();
                let body = self.blocks(&nodes).join("\n\n");
                blocks.push(prefix_lines(&body, &format!("[^{number}]: "), "    "));
            }
        }
    }

    // ------------------------------------------------------------ Inline

    fn inline(&mut self, element: &HtmlElement) -> String {
        let mut out = String::new();
        for node in &element.children {
            self.inline_node(node, &mut out);
        }
        out
    }

    fn inline_node(&mut self, node: &HtmlNode, out: &mut String) {
        match node {
            HtmlNode::Text(text, _) => push_text(out, text),
            HtmlNode::Element(element) => self.inline_element(element, out),
            HtmlNode::Frame(_) => self.note("an `html.frame` drawing was left out"),
            HtmlNode::Tag(_) => {}
        }
    }

    fn inline_element(&mut self, element: &HtmlElement, out: &mut String) {
        if role(element) == "doc-noteref" {
            let target = elements(element)
                .find_map(|a| attribute(a, "href"))
                .and_then(|href| href.strip_prefix('#'));
            if let Some(number) = target.and_then(|id| self.footnotes.get(id)) {
                out.push_str(&format!("[^{number}]"));
                return;
            }
        }
        if role(element) == "doc-backlink" {
            // A bibliography's "[1]" stays; only the link goes.
            out.push_str(&self.inline(element));
            return;
        }
        let name = tag_name(element);
        if name != "a" && !is_block(element) {
            out.push_str(&self.anchor(element));
        }
        match name {
            "br" => out.push_str("\\\n"),
            "strong" | "b" => self.wrap(element, out, "**", "**"),
            "em" | "i" => self.wrap(element, out, "*", "*"),
            "s" | "del" => self.wrap(element, out, "~~", "~~"),
            "u" => self.wrap(element, out, "<u>", "</u>"),
            "mark" => self.wrap(element, out, "<mark>", "</mark>"),
            "sub" => self.wrap(element, out, "<sub>", "</sub>"),
            "sup" => self.wrap(element, out, "<sup>", "</sup>"),
            "span" if element.css.to_inline().to_string().contains("underline") => {
                self.wrap(element, out, "<u>", "</u>")
            }
            "code" => {
                let mut text = text_content(element).replace('\n', " ");
                if self.in_table {
                    text = text.replace('|', "\\|");
                }
                let fence = "`".repeat(longest_run(&text, '`') + 1);
                let pad = if text.starts_with('`') || text.ends_with('`') { " " } else { "" };
                out.push_str(&format!("{fence}{pad}{text}{pad}{fence}"));
            }
            "a" => self.link(element, out),
            "img" => self.image(element, out),
            "math" => {
                let mut math = latex::convert(element).trim().to_string();
                if self.in_table {
                    math = math.replace("\\|", "\\Vert ").replace('|', "\\vert ");
                }
                out.push_str(&format!("${math}$"));
            }
            _ => {
                // A block inside inline content still has its text.
                for child in &element.children {
                    self.inline_node(child, out);
                }
            }
        }
    }

    /// Markers must touch the text, so spaces at either end go outside them.
    fn wrap(&mut self, element: &HtmlElement, out: &mut String, open: &str, close: &str) {
        let inner = self.inline(element);
        let text = inner.trim();
        if text.is_empty() {
            out.push_str(&inner);
            return;
        }
        if inner.starts_with(char::is_whitespace) {
            out.push(' ');
        }
        out.push_str(&format!("{open}{text}{close}"));
        if inner.ends_with(char::is_whitespace) {
            out.push(' ');
        }
    }

    fn link(&mut self, element: &HtmlElement, out: &mut String) {
        let anchor = self.anchor(element);
        out.push_str(&anchor);
        let text = self.inline(element);
        // "!" followed by a link would make an image of it.
        if out.ends_with('!') && !out.ends_with("\\!") {
            out.insert(out.len() - 1, '\\');
        }
        let Some(href) = attribute(element, "href") else {
            out.push_str(&text);
            return;
        };
        let bare = text_content(element);
        let web = href.starts_with("http://") || href.starts_with("https://");
        if web && (bare == href || text.is_empty()) && !href.contains([' ', '<', '>']) {
            out.push_str(&format!("<{href}>"));
        } else {
            out.push_str(&format!("[{text}]({})", encode_url(href)));
        }
    }

    /// Typst embeds images in the HTML; they become files beside the Markdown.
    fn image(&mut self, element: &HtmlElement, out: &mut String) {
        let alt = escape(attribute(element, "alt").unwrap_or_default(), false);
        let source = attribute(element, "src").unwrap_or_default();
        let embedded = source.strip_prefix("data:").and_then(|data| {
            let (kind, encoded) = data.split_once(";base64,")?;
            let extension = match kind {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                "image/gif" => "gif",
                "image/svg+xml" => "svg",
                "image/webp" => "webp",
                "application/pdf" => "pdf",
                _ => return None,
            };
            let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).ok()?;
            Some((extension, bytes))
        });
        let target = match embedded {
            Some((extension, bytes)) => {
                // The same picture used twice is saved once.
                let name = match self.assets.iter().find(|(_, other)| *other == bytes) {
                    Some((name, _)) => name.clone(),
                    None => {
                        let name = format!("image-{}.{extension}", self.assets.len() + 1);
                        self.assets.push((name.clone(), bytes));
                        name
                    }
                };
                encode_url(&format!("{}/{name}", self.assets_folder))
            }
            None if source.starts_with("data:") => {
                self.note("an image in an unsupported format was left out");
                return;
            }
            None => encode_url(source),
        };
        out.push_str(&format!("![{alt}]({target})"));
    }
}

/// Add document text, with runs of white space as one space.
fn push_text(out: &mut String, text: &str) {
    let mut collapsed = String::new();
    let mut space = out.ends_with([' ', '\n']);
    for c in text.chars() {
        // Not other white space: a non-breaking space is meant to stay.
        if matches!(c, ' ' | '\n' | '\t' | '\r') {
            if !space {
                collapsed.push(' ');
            }
            space = true;
        } else {
            collapsed.push(c);
            space = false;
        }
    }
    out.push_str(&escape(&collapsed, true));
}

/// Keep text from being read as Markdown. Typst may hand over a word in
/// several pieces, so what ends a piece could be followed by anything.
fn escape(text: &str, pipes: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        let special = match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '$' | '~' => true,
            // These need a following character to mean anything.
            '<' => next.is_none_or(|c| c.is_alphabetic() || "/!?".contains(c)),
            '&' => next.is_none_or(|c| c.is_alphanumeric() || c == '#'),
            '|' => pipes,
            _ => false,
        };
        if special {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// End a paragraph.
fn flush(blocks: &mut Vec<String>, inline: &mut String) {
    let paragraph: Vec<String> = inline
        .trim()
        .split('\n')
        .map(|line| escape_line_start(line.trim_start()))
        .collect();
    let paragraph = paragraph.join("\n");
    // A trailing line break has nothing to break.
    let paragraph = paragraph.strip_suffix('\\').filter(|p| !p.ends_with('\\')).unwrap_or(&paragraph);
    if !paragraph.is_empty() {
        blocks.push(paragraph.to_string());
    }
    inline.clear();
}

/// Stop text at the start of a line from becoming a heading, quote or list.
pub(crate) fn escape_line_start(line: &str) -> String {
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let after = &line[digits..];
    if digits > 0 && (after.starts_with(". ") || after.starts_with(") ")) {
        return format!("{}\\{after}", &line[..digits]);
    }
    let marker = line.starts_with('#')
        || line.starts_with('>')
        || line.starts_with("- ")
        || line.starts_with("+ ")
        || (!line.is_empty() && line.chars().all(|c| c == '-' || c == '='));
    if marker {
        format!("\\{line}")
    } else {
        line.to_string()
    }
}

fn one_line(text: &str, join: &str) -> String {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.trim().trim_end_matches('\\'))
        .filter(|line| !line.is_empty())
        .collect();
    lines.join(join)
}

fn prefix_lines(text: &str, first: &str, rest: &str) -> String {
    let lines: Vec<String> = text
        .split('\n')
        .enumerate()
        .map(|(i, line)| {
            let prefix = if i == 0 { first } else { rest };
            if line.is_empty() {
                prefix.trim_end().to_string()
            } else {
                format!("{prefix}{line}")
            }
        })
        .collect();
    lines.join("\n")
}

fn longest_run(text: &str, wanted: char) -> usize {
    text.split(|c| c != wanted).map(str::len).max().unwrap_or(0)
}

/// Escape what would end a Markdown link destination early.
pub fn encode_url(url: &str) -> String {
    url.chars()
        .map(|c| match c {
            ' ' => "%20".into(),
            '(' => "%28".into(),
            ')' => "%29".into(),
            '<' => "%3C".into(),
            '>' => "%3E".into(),
            _ => c.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::engine::tests::engine;

    fn markdown(source: &str) -> String {
        let (markdown, _) = engine().markdown(None, source.into(), "doc_files").unwrap();
        markdown.text
    }

    #[test]
    fn converts_text_headings_and_lists() {
        assert_eq!(
            markdown("= One\n== Two\n*bold* _and_ #strike[gone] #underline[under] H#sub[2]O"),
            "# One\n\n## Two\n\n**bold** *and* ~~gone~~ <u>under</u> H<sub>2</sub>O\n"
        );
        // With a title, which takes the first level, headings move down.
        assert_eq!(
            markdown("#set document(title: [T])\n#title()\n= One"),
            "# T\n\n## One\n"
        );
        assert_eq!(
            markdown("- a\n  - b\n- c\n\n#enum(start: 3)[x][y]\n\n/ Term: meaning"),
            "- a\n  - b\n- c\n\n3. x\n4. y\n\n- **Term**: meaning\n"
        );
        assert_eq!(
            markdown("#quote(block: true)[one\n\ntwo]\n\nfirst \\ second"),
            "> one\n>\n> two\n\nfirst\\\nsecond\n"
        );
    }

    #[test]
    fn keeps_text_from_becoming_markdown() {
        assert_eq!(
            markdown("\\# not \\- a *\\** \\[x\\] a\\_b \\_c\\_ \\<tag> 3 < 4 \\$5 snake_case"),
            "\\# not - a **\\*** \\[x\\] a\\_b \\_c\\_ \\<tag> 3 < 4 \\$5 snake\\_case\n"
        );
        assert_eq!(markdown("1\\. one"), "1\\. one\n");
        assert_eq!(markdown("\\- dash"), "\\- dash\n");
        assert_eq!(markdown("#text[> mark]"), "\\> mark\n");
        assert_eq!(
            markdown("Look!#link(\"https://a.example\")[here]"),
            "Look\\![here](https://a.example)\n"
        );
    }

    #[test]
    fn fences_code_around_backticks() {
        assert_eq!(
            markdown("````py\nx = \"```\"\n\n    y\n````"),
            "````py\nx = \"```\"\n\n    y\n````\n"
        );
        assert_eq!(markdown("#raw(\"a`b\")"), "``a`b``\n");
    }

    #[test]
    fn writes_math_as_latex() {
        for (typst, latex) in [
            ("a_1^2 <= alpha", "a_1^2\\le\\alpha"),
            ("integral_0^oo e^(-x) dif x", "\\int_0^{\\infty}e^{-x}\\, dx"),
            ("sqrt(x) / 2 + root(3, y)", "\\frac{\\sqrt{x}}{2}+\\sqrt[3]{y}"),
            ("sum_(i=1)^n i", "\\sum_{i=1}^ni"),
            ("lim_(x->0) sin x", "\\lim_{x\\to0}\\sin x"),
            ("hat(x) + underbrace(a b, \"two\")", "\\hat{x}+\\underbrace{ab}_{\\text{two}}"),
            ("RR bold(v) cal(A) f'", "\\mathbb{R}\\boldsymbol{v}\\mathcal{A}f'"),
            ("upright(d) {x}", "\\mathrm{d}\\{x\\}"),
            ("binom(n, k)", "\\binom{n}{k}"),
        ] {
            assert_eq!(markdown(&format!("${typst}$")), format!("${latex}$\n"), "{typst}");
        }
        assert_eq!(
            markdown("$ mat(1, 2; 3, 4) vec(a, b) $"),
            "$$\n\\begin{pmatrix}1 & 2 \\\\ 3 & 4\\end{pmatrix}\\begin{pmatrix}a \\\\ b\\end{pmatrix}\n$$\n"
        );
        assert!(markdown("$ f(x) = cases(1 \"if\" x, 0) $").contains("\\begin{cases}"));
        assert!(markdown("$ a &= b \\ &= c $").contains("\\begin{aligned}a & =b \\\\  & =c\\end{aligned}"));
        let tall = markdown("$ (a / b) $");
        assert!(tall.contains("\\left(\\frac{a}{b}\\right)"), "{tall}");
    }

    #[test]
    fn writes_tables_footnotes_and_references() {
        assert_eq!(
            markdown("#table(columns: 2, table.header[A][B], [1], [x | $abs(y)$])"),
            "| A | B |\n| --- | --- |\n| 1 | x \\| $\\vert y\\vert $ |\n"
        );
        let (merged, _) = engine()
            .markdown(None, "#table(columns: 2, table.cell(colspan: 2)[w], [c], [d])".into(), "f")
            .unwrap();
        assert_eq!(merged.text, "|  |  |\n| --- | --- |\n| w |  |\n| c | d |\n");
        assert_eq!(merged.notes, ["merged table cells were split"]);
        assert_eq!(
            markdown("A#footnote[first] B#footnote[*second*]"),
            "A[^1] B[^2]\n\n[^1]: first\n\n[^2]: **second**\n"
        );
        assert_eq!(
            markdown("#set heading(numbering: \"1.\")\n= Start <s>\nSee @s and #link(\"https://a.example/x y\")[this]."),
            "# <a id=\"s\"></a>1. Start\n\nSee [Section\u{a0}1](#s) and [this](https://a.example/x%20y).\n"
        );
    }

    #[test]
    fn keeps_what_layout_elements_hold() {
        let source = "#align(center)[aligned]\n#pad(1em)[padded]\n#place[placed]\n\
                      #grid(columns: 2, [g1], [g2])\n#stack([s1], 1em, [s2])\n\
                      #columns(2)[col]\n#rotate(9deg)[turned]\n#move(dx: 1pt)[moved]\n\
                      #scale(50%)[small]";
        let words = [
            "aligned", "padded", "placed", "g1", "g2", "s1", "s2", "col", "turned", "moved", "small",
        ];
        assert_eq!(markdown(source), format!("{}\n", words.join("\n\n")));
        let (html, warnings) = engine().html(None, source.into()).unwrap();
        assert!(words.iter().all(|w| html.contains(w)), "{html}");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }

    #[test]
    fn saves_embedded_images_as_files() {
        let source = "#let red = bytes(\"<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'/>\")\n\
                      #image(red, alt: \"A [square]\") #image(red)";
        let (markdown, _) = engine().markdown(None, source.into(), "my doc_files").unwrap();
        assert_eq!(markdown.assets.len(), 1);
        assert_eq!(markdown.assets[0].0, "image-1.svg");
        assert!(markdown.assets[0].1.starts_with(b"<svg"));
        assert_eq!(
            markdown.text,
            "![A \\[square\\]](my%20doc_files/image-1.svg)\n\n![](my%20doc_files/image-1.svg)\n"
        );
    }
}
