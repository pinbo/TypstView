//! Converting Markdown into Typst markup, for pasting and for previewing and
//! exporting Markdown files.
//!
//! When previewing or exporting a file, `typ` code blocks and inline code
//! such as `` `typ #(1 + 2)` `` are run as part of the document. Math in
//! Typst syntax is typeset by Typst and LaTeX math by the mitex package. When
//! pasting, that code and math come through
//! as literal text, set as code, since its syntax is anyone's guess and a Typst
//! document should not come to depend on a package. Of HTML, the tags `sub`,
//! `sup`, `mark`, `img` and `br`, and the color of a `span`, are converted. Other things without a Typst counterpart are kept as text or as a raw
//! block. Other inline HTML tags
//! are dropped, keeping the text between them.

use std::collections::HashMap;

use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd,
};

use crate::constructs::{string_literal, write_raw};
use crate::css_color;
use crate::html_tags::{self, Piece};

/// Escape text so Typst shows it literally. `line_start` says whether it
/// begins a line, where a few more characters have a meaning.
fn escape(text: &str, line_start: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    if line_start {
        let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits > 0 && text[digits..].starts_with('.') {
            out.push_str(&text[..digits]);
            out.push_str("\\.");
            rest = &text[digits + 1..];
        } else if text.starts_with(['=', '-', '+', '/']) {
            out.push('\\');
        }
    }
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        let comment = c == '/' && matches!(chars.peek(), Some('/' | '*'));
        // A slash escaped at the start of the line must not get a second one.
        let already = out.ends_with('\\') && c == '/' && out.len() == 1;
        if (matches!(c, '\\' | '#' | '$' | '*' | '_' | '`' | '<' | '@' | '[' | ']' | '~')
            || comment)
            && !already
        {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// An HTML tag that has been opened.
struct Opened {
    /// The tag's name.
    tag: &'static str,
    /// The Typst call it stands for, such as `sub`. A `span` that sets no
    /// color stands for none, but must still be matched with its end.
    call: Option<String>,
    /// Where in `out` its contents begin.
    start: usize,
}

#[derive(Default)]
struct Frame {
    out: String,
    /// What to do with the next text, after something that could merge with it.
    after: After,
    /// HTML tags waiting to be closed.
    opened: Vec<Opened>,
}

#[derive(Default)]
enum After {
    #[default]
    Nothing,
    /// A `#function[..]` just ended; `(`, `[` or `.name` would extend it.
    Call,
    /// `*strong*` or `_emph_` just ended at this position. Typst ignores such
    /// a delimiter when a letter follows, so it may need the function form.
    Delimiter { start: usize, function: &'static str },
}

impl Frame {
    fn at_line_start(&self) -> bool {
        self.out.trim_end_matches(' ').is_empty() || self.out.trim_end_matches(' ').ends_with('\n')
    }

    /// Prepare for appending `next`.
    fn join(&mut self, next: &str) {
        let mut chars = next.chars();
        let first = chars.next();
        match std::mem::take(&mut self.after) {
            After::Call => {
                let extends = matches!(first, Some('(' | '['))
                    || (first == Some('.') && chars.next().is_some_and(char::is_alphabetic));
                if extends {
                    self.out.push(';');
                }
            }
            After::Delimiter { start, function } if first.is_some_and(char::is_alphanumeric) => {
                let inner = self.out[start + 1..self.out.len() - 1].to_string();
                self.out.truncate(start);
                self.out.push_str(&format!("#{function}[{inner}]"));
            }
            _ => {}
        }
    }

    fn inline(&mut self, piece: &str) {
        self.join(piece);
        self.out.push_str(piece);
    }

    fn call(&mut self, piece: &str) {
        self.inline(piece);
        self.after = After::Call;
    }

    /// End whatever was last written, so that nothing after it joins it.
    fn seal(&mut self) {
        // As if a letter followed, which rewrites a delimiter that needs it.
        let delimiter = matches!(self.after, After::Delimiter { .. });
        let call = matches!(self.after, After::Call);
        if delimiter {
            self.join("a");
        }
        self.after = After::Nothing;
        if delimiter && self.out.ends_with(']') || call {
            self.out.push(';');
        }
    }

    fn open_tag(&mut self, tag: &'static str, call: Option<String>) {
        if call.is_some() {
            self.seal();
        }
        self.opened.push(Opened {
            tag,
            call,
            start: self.out.len(),
        });
    }

    /// Wrap what has been written since the matching tag. A closing tag with no
    /// opening one is dropped, as is an opening tag never closed.
    fn close_tag(&mut self, tag: &str) {
        let Some(index) = self.opened.iter().rposition(|o| o.tag == tag) else {
            return;
        };
        let Opened { call, start, .. } = self.opened.swap_remove(index);
        self.opened.truncate(index);
        let Some(call) = call else {
            return;
        };
        // The bracket that follows ends whatever was last written.
        self.after = After::Nothing;
        if self.out.is_char_boundary(start) {
            let inner = self.out.split_off(start);
            self.call(&format!("#{call}[{inner}]"));
        }
    }

    /// An HTML tag within a line.
    fn tag(&mut self, tag: &html_tags::Tag) {
        let (name, call) = match tag.name.as_str() {
            "br" => return self.inline(" \\\n"),
            "img" if !tag.closing => return self.image_tag(tag),
            "sub" => ("sub", Some("sub".to_string())),
            "sup" => ("sup", Some("super".to_string())),
            "mark" => ("mark", Some("highlight".to_string())),
            "span" => {
                let color = tag
                    .attributes
                    .get("style")
                    .and_then(|style| css_color::text_color(style));
                let call = color.map(|c| format!("text(fill: rgb({}))", string_literal(&c)));
                ("span", call)
            }
            _ => return,
        };
        if tag.closing {
            self.close_tag(name);
        } else {
            self.open_tag(name, call);
        }
    }

    fn image_tag(&mut self, tag: &html_tags::Tag) {
        let attribute = |name: &str| tag.attributes.get(name).map(String::as_str);
        let Some(source) = attribute("src").filter(|s| !s.is_empty()) else {
            return;
        };
        let alt = attribute("alt").unwrap_or_default();
        if is_remote(source) {
            let shown = if alt.is_empty() { source } else { alt };
            let label = escape(shown, false);
            return self.call(&format!("#link({})[{label}]", string_literal(source)));
        }
        let mut arguments = string_literal(&percent_decode(source));
        if !alt.is_empty() {
            arguments.push_str(&format!(", alt: {}", string_literal(alt)));
        }
        let mut width = attribute("width").and_then(image_length);
        // A height in percent has nothing to be a part of.
        let mut height = match attribute("height").and_then(image_length) {
            Some(Length::Points(points)) => Some(points),
            _ => None,
        };
        // A page, unlike a window, cannot be scrolled: keep within the line,
        // in proportion.
        match width {
            Some(Length::Points(points)) if points > TEXT_WIDTH => {
                height = height.map(|h| h * TEXT_WIDTH / points);
                width = Some(Length::Points(TEXT_WIDTH));
            }
            Some(Length::Percent(percent)) if percent > 100.0 => {
                width = Some(Length::Percent(100.0));
            }
            _ => {}
        }
        // A box keeps the picture in its line, as in a browser. A percentage
        // is of the line, so it belongs to the box, which the picture fills.
        let mut outer = String::new();
        match width {
            Some(Length::Percent(percent)) => {
                outer = format!("width: {percent}%, ");
                arguments.push_str(", width: 100%");
            }
            Some(Length::Points(points)) => arguments.push_str(&format!(", width: {points}pt")),
            None => {}
        }
        if let Some(height) = height {
            arguments.push_str(&format!(", height: {height}pt"));
        }
        // As in a browser, both sizes together stretch the picture.
        if width.is_some() && height.is_some() {
            arguments.push_str(", fit: \"stretch\"");
        }
        self.call(&format!("#box({outer}image({arguments}))"));
    }

    /// A block of HTML made only of tags the converter understands, and the
    /// paragraphs around them. `false` if it holds anything else.
    fn html_block(&mut self, source: &str) -> bool {
        const KNOWN: [&str; 9] = [
            "br", "center", "div", "img", "mark", "p", "span", "sub", "sup",
        ];
        let Some(pieces) = html_tags::pieces(source) else {
            return false;
        };
        let known = |piece: &Piece| match piece {
            Piece::Tag(tag) => KNOWN.contains(&tag.name.as_str()),
            Piece::Text(_) => true,
        };
        if !pieces.iter().all(known) {
            return false;
        }
        let mut content = Frame::default();
        for piece in &pieces {
            match piece {
                Piece::Tag(tag) => content.tag(tag),
                Piece::Text(text) => {
                    // White space in HTML is only a space.
                    let mut words = text
                        .split(|c: char| c.is_ascii_whitespace())
                        .filter(|w| !w.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let space = |c: char| c.is_ascii_whitespace();
                    if words.is_empty() {
                        if !content.out.is_empty() && !content.out.ends_with([' ', '\n']) {
                            content.inline(" ");
                        }
                        continue;
                    }
                    if text.starts_with(space) && !content.out.is_empty() {
                        words.insert(0, ' ');
                    }
                    if text.ends_with(space) {
                        words.push(' ');
                    }
                    content.join(&words);
                    let escaped = escape(&words, content.at_line_start());
                    content.out.push_str(&escaped);
                }
            }
        }
        let text = content.out.trim();
        if !text.is_empty() {
            self.block(text);
        }
        true
    }

    fn block(&mut self, piece: &str) {
        self.after = After::Nothing;
        self.opened.clear();
        if !self.out.is_empty() {
            let trimmed = self.out.trim_end().len();
            self.out.truncate(trimmed);
            self.out.push_str("\n\n");
        }
        self.out.push_str(piece);
    }

    fn emphasis(&mut self, inner: &str, mark: char, function: &'static str) {
        let intraword = self.out.chars().last().is_some_and(char::is_alphanumeric);
        if intraword || inner.trim() != inner || inner.is_empty() {
            self.call(&format!("#{function}[{inner}]"));
        } else {
            self.inline("");
            let start = self.out.len();
            self.out.push_str(&format!("{mark}{inner}{mark}"));
            self.after = After::Delimiter { start, function };
        }
    }
}

struct List {
    next: Option<u64>,
    items: Vec<String>,
}

#[derive(Default)]
struct Table {
    align: Vec<Alignment>,
    header: Vec<String>,
    cells: Vec<String>,
}

/// Markdown has no page; this is the one a Markdown file is previewed and
/// exported on.
const PAGE: &str = "#set page(paper: \"us-letter\", margin: 1in)\n\n";

/// The package that typesets LaTeX math. It runs some of what it is given as
/// Typst code, so `Engine` limits what a Markdown file's compile can reach.
pub const MATH_PACKAGE: (&str, &str) = ("mitex", "0.2.7");

/// An import of the package's inline and display math functions.
pub fn math_import() -> String {
    let (name, version) = MATH_PACKAGE;
    format!("#import \"@preview/{name}:{version}\": mi, mitex\n")
}

/// The syntax an equation is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dialect {
    Latex,
    Typst,
}

use Dialect::{Latex, Typst};

/// The syntaxes an equation may be in, the likeliest first. Markdown does not
/// say, so this goes by what only one of them would write.
pub(crate) fn dialects(text: &str) -> &'static [Dialect] {
    let chars: Vec<char> = text.chars().collect();
    // `\frac`, `\,` or `\{`; and braces around a subscript or superscript.
    let command = chars
        .windows(2)
        .any(|w| w[0] == '\\' && (w[1].is_ascii_alphabetic() || ",;:!{}\\".contains(w[1])));
    if command || text.contains("_{") || text.contains("^{") {
        return &[Latex];
    }
    // Groups in parentheses, and quoted text. Trying these as LaTeX would
    // quietly typeset nonsense, so a mistake in them is better reported.
    if text.contains("_(") || text.contains("^(") || text.contains('"') {
        return &[Typst];
    }
    // Names such as `sum` or `alpha`, a fraction of a group, or an arrow. In
    // LaTeX, `mc^2` has such a "name" too; Typst rejects it.
    let word = chars
        .windows(2)
        .any(|w| w.iter().all(char::is_ascii_alphabetic));
    if word || [")/", "/(", "<=", ">=", "!=", "->", "=>"].iter().any(|s| text.contains(s)) {
        return &[Typst, Latex];
    }
    &[Latex, Typst]
}

/// The call that typesets one equation.
pub fn math_call(text: &str, block: bool, dialect: Dialect) -> String {
    match dialect {
        // As a string, the equation cannot break out into the document.
        Typst => format!(
            "#math.equation(block: {block}, eval({}, mode: \"math\"))",
            string_literal(text)
        ),
        Latex => {
            let function = if block { "mitex" } else { "mi" };
            // mitex 0.2.7 fails on this one environment, so spell it out.
            let latex = text
                .replace("\\begin{Vmatrix}", "\\left\\| \\begin{matrix}")
                .replace("\\end{Vmatrix}", "\\end{matrix} \\right\\|");
            format!("#{function}({})", string_literal(&latex))
        }
    }
}

/// An equation in a Markdown file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Equation {
    pub text: String,
    /// On its own line.
    pub block: bool,
    /// The syntaxes to try it in, best first.
    pub choices: &'static [Dialect],
}

pub struct Document {
    pub source: String,
    /// The equations to be typeset, each with the syntax it is typeset as.
    pub typeset: Vec<(Equation, Dialect)>,
}

/// A whole Markdown file as a Typst document. `settings` are set rules for it,
/// which come after the ones for the usual page. `pick` chooses the syntax to
/// typeset each equation in; those it gives none are shown as written.
pub fn to_document(
    markdown: &str,
    settings: &str,
    pick: &dyn Fn(&Equation) -> Option<Dialect>,
) -> Document {
    let mut math = Math {
        pick,
        forced: None,
        typeset: Vec::new(),
        runs: None,
    };
    let body = convert(markdown, Some(&mut math));
    let import = if math.typeset.iter().any(|(_, d)| *d == Latex) {
        math_import()
    } else {
        String::new()
    };
    Document {
        source: format!("{import}{PAGE}{settings}{body}\n"),
        typeset: math.typeset,
    }
}

/// Characters from Unicode's private use area, which mark out what each piece
/// of code produces. Documents do not use them.
const MARKER: [char; 2] = ['\u{e000}', '\u{e001}'];

/// The text put before and after the `index`-th piece of code.
pub(crate) fn run_markers(index: usize) -> (String, String) {
    let [open, close] = MARKER;
    (
        format!("{open}S{index}{close}"),
        format!("{open}E{index}{close}"),
    )
}

/// `markdown` without the characters that have a meaning of our own.
pub(crate) fn clean(markdown: &str) -> String {
    markdown.replace(|c| c == '\0' || MARKER.contains(&c), "")
}

/// A document for finding what each piece of Typst code in a Markdown file
/// produces. Equations stay as written, as code does not see them.
pub(crate) fn to_evaluation_document(markdown: &str, settings: &str) -> String {
    let mut math = Math {
        pick: &|_| None,
        forced: None,
        typeset: Vec::new(),
        runs: Some(0),
    };
    let body = convert(markdown, Some(&mut math));
    format!("{settings}{body}\n")
}

/// The math syntax a `math:` line of front matter insists on.
pub(crate) fn forced_dialect(front_matter: &str) -> Option<&'static [Dialect]> {
    let mut forced = None;
    for line in front_matter.lines() {
        let Some(value) = line.strip_prefix("math:") else {
            continue;
        };
        match value.trim().trim_matches(['"', '\'']) {
            "typst" => forced = Some(&[Typst] as &[Dialect]),
            "latex" => forced = Some(&[Latex] as &[Dialect]),
            _ => {}
        }
    }
    forced
}

struct Math<'a> {
    pick: &'a dyn Fn(&Equation) -> Option<Dialect>,
    /// Set by a `math:` line in the front matter.
    forced: Option<&'static [Dialect]>,
    typeset: Vec<(Equation, Dialect)>,
    /// Set to mark what code produces: how many pieces have been seen.
    runs: Option<usize>,
}

impl Math<'_> {
    /// The markers for the next piece of code, if they are wanted.
    fn next_markers(&mut self) -> Option<(String, String)> {
        let index = self.runs.as_mut()?;
        *index += 1;
        Some(run_markers(*index - 1))
    }

    fn read_front_matter(&mut self, text: &str) {
        self.forced = forced_dialect(text).or(self.forced);
    }

    /// The call that typesets this equation, if it is to be typeset.
    fn call(&mut self, text: &str, block: bool) -> Option<String> {
        let equation = Equation {
            text: text.to_string(),
            block,
            choices: self.forced.unwrap_or_else(|| dialects(text)),
        };
        let dialect = (self.pick)(&equation)?;
        // `\iftypst` is mitex's way of writing Typst code in LaTeX.
        if dialect == Latex && text.contains("iftypst") {
            return None;
        }
        let call = math_call(text, block, dialect);
        self.typeset.push((equation, dialect));
        Some(call)
    }
}

#[derive(Default)]
struct Footnotes {
    /// Labels in the order first referred to. The N-th is marked in the output
    /// by N between two NUL characters until its definition has been read.
    names: Vec<String>,
    definitions: HashMap<String, String>,
}

impl Footnotes {
    fn marker(&mut self, name: &str) -> String {
        let index = self.names.iter().position(|n| n == name).unwrap_or_else(|| {
            self.names.push(name.to_string());
            self.names.len() - 1
        });
        format!("\0{index}\0")
    }

    /// Put each footnote's text where it is first referred to. Later
    /// references point back to it.
    fn place(&self, mut text: String) -> String {
        let mut placed = vec![false; self.names.len()];
        // A footnote may itself refer to footnotes, so look again after each.
        while let Some(start) = text.find('\0') {
            let Some(length) = text[start + 1..].find('\0') else {
                break;
            };
            let end = start + length + 2;
            let Ok(index) = text[start + 1..end - 1].parse::<usize>() else {
                break;
            };
            let call = if std::mem::replace(&mut placed[index], true) {
                format!("#footnote(<markdown-note-{index}>)")
            } else {
                let name = &self.names[index];
                let body = self.definitions.get(name).map_or("", String::as_str);
                // A label is only needed if something points back.
                let label = if text.matches(&text[start..end]).count() > 1 {
                    format!("<markdown-note-{index}>")
                } else {
                    String::new()
                };
                format!("#footnote[{body}]{label}")
            };
            text.replace_range(start..end, &call);
        }
        text
    }
}

/// The width of a line on `PAGE`, in points.
const TEXT_WIDTH: f64 = 468.0;

#[derive(Debug, Clone, Copy)]
enum Length {
    Points(f64),
    Percent(f64),
}

/// An image's `width` or `height`: CSS pixels, or a percentage.
fn image_length(value: &str) -> Option<Length> {
    let value = value.trim();
    let (number, percent) = match value.strip_suffix('%') {
        Some(number) => (number, true),
        None => (value.strip_suffix("px").unwrap_or(value), false),
    };
    let number: f64 = number.trim().parse().ok()?;
    if !(number.is_finite() && number > 0.0 && number < 100_000.0) {
        return None;
    }
    Some(if percent {
        Length::Percent(number)
    } else {
        // There are 96 CSS pixels to an inch, and 72 points.
        Length::Points(number * 0.75)
    })
}

/// Typst cannot load these.
fn is_remote(url: &str) -> bool {
    url.contains("://") || url.starts_with("data:") || url.starts_with("//")
}

/// Undo `%20` and the like, which Markdown paths use and file names do not.
fn percent_decode(url: &str) -> String {
    let bytes = url.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%')
            .then(|| url.get(i + 1..i + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(bytes[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| url.to_string())
}

pub fn to_typst(markdown: &str) -> String {
    convert(markdown, None)
}

/// The extensions to Markdown that are understood.
pub(crate) fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_MATH
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
}

/// Where `x^2^` and `H~2~O` have a sign that stands for a tag, and which tag.
pub(crate) fn short_forms(markdown: &str) -> Vec<(usize, &'static str)> {
    events_and_signs(markdown, options()).1
}

/// A `^` or `~` in ordinary text.
struct Mark {
    /// Where it is in the source, and in which event.
    at: usize,
    event: usize,
    sign: u8,
}

/// The parser's events, with `x^2^` and `H~2~O` turned into `sup` and `sub`
/// tags. The parser's own versions do not work inside a word.
///
/// As in Pandoc, nothing between a pair of these signs may be a space.
fn events(markdown: &str, options: Options) -> Vec<Event<'_>> {
    events_and_signs(markdown, options).0
}

/// `events`, and for each sign that became a tag, where it is and the tag.
fn events_and_signs(
    markdown: &str,
    options: Options,
) -> (Vec<Event<'_>>, Vec<(usize, &'static str)>) {
    let parsed: Vec<_> = Parser::new_ext(markdown, options)
        .into_offset_iter()
        .collect();
    let bytes = markdown.as_bytes();
    let mut marks = Vec::new();
    // For each event, what it is replaced with if it is a lone-tilde pair.
    let mut subscripts = HashMap::new();
    // The same tildes, by where they are in the source.
    let mut signs = Vec::new();
    // Inside code, front matter, an image's description or a written-out
    // address, signs are only themselves.
    let mut verbatim = Vec::new();
    for (index, (event, range)) in parsed.iter().enumerate() {
        match event {
            Event::Start(tag) => {
                verbatim.push(matches!(
                    tag,
                    Tag::CodeBlock(_)
                        | Tag::MetadataBlock(_)
                        | Tag::Image { .. }
                        | Tag::Link {
                            link_type: LinkType::Autolink | LinkType::Email,
                            ..
                        }
                ));
                // `~x~` on its own comes through as strikethrough.
                let source = &markdown[range.clone()];
                if matches!(tag, Tag::Strikethrough)
                    && !source.starts_with("~~")
                    && !source.contains(char::is_whitespace)
                {
                    subscripts.insert(index, "<sub>");
                    let mut depth = 0;
                    let end = parsed[index..].iter().position(|(e, _)| {
                        match e {
                            Event::Start(_) => depth += 1,
                            Event::End(_) => depth -= 1,
                            _ => {}
                        }
                        depth == 0
                    });
                    if let Some(end) = end {
                        subscripts.insert(index + end, "</sub>");
                        signs.push((range.start, "<sub>"));
                        signs.push((range.end - 1, "</sub>"));
                    }
                }
            }
            Event::End(_) => {
                verbatim.pop();
            }
            // Only text that is as written: not a decoded `&..;`.
            Event::Text(text)
                if !verbatim.contains(&true) && markdown.get(range.clone()) == Some(&**text) =>
            {
                for at in range.clone() {
                    let sign = bytes[at];
                    if !matches!(sign, b'^' | b'~') {
                        continue;
                    }
                    let escapes = bytes[..at].iter().rev().take_while(|&&b| b == b'\\').count();
                    // Two together are something else, and `[^` is a footnote.
                    let doubled = bytes.get(at + 1) == Some(&sign)
                        || (at > 0 && bytes[at - 1] == sign);
                    let footnote = sign == b'^' && at > 0 && bytes[at - 1] == b'[';
                    if escapes % 2 == 0 && !doubled && !footnote {
                        marks.push(Mark {
                            at,
                            event: index,
                            sign,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    // Whether the two can be a pair.
    let pair = |open: &Mark, close: &Mark| {
        let inside = &markdown[open.at + 1..close.at];
        if inside.is_empty() || inside.contains(|c: char| c.is_whitespace() || c == '|') {
            return false;
        }
        // Not two signs from one bare web address.
        let word = markdown[..open.at]
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or_default();
        if word.contains("://") || inside.contains("://") {
            return false;
        }
        // Formatting that starts between them must end between them.
        let mut depth = 0i32;
        parsed[open.event + 1..close.event.max(open.event + 1)]
            .iter()
            .all(|(event, _)| {
                match event {
                    Event::Start(_) => depth += 1,
                    Event::End(_) => depth -= 1,
                    _ => {}
                }
                depth >= 0
            })
            && depth == 0
    };
    // Where tags go, and which: `(at, tag)`.
    let mut tags: Vec<(usize, &'static str)> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut used = vec![false; marks.len()];
    for (i, open) in marks.iter().enumerate() {
        if used[i] {
            continue;
        }
        let next = (i + 1..marks.len()).find(|&j| marks[j].sign == open.sign);
        let Some(j) = next.filter(|&j| !used[j] && pair(open, &marks[j])) else {
            continue;
        };
        let (from, to) = (open.at, marks[j].at);
        // One pair may hold another, but they may not cross.
        if pairs
            .iter()
            .any(|&(a, b)| (a < from && from < b) != (a < to && to < b))
        {
            continue;
        }
        pairs.push((from, to));
        used[i] = true;
        used[j] = true;
        let (before, after) = match open.sign {
            b'^' => ("<sup>", "</sup>"),
            _ => ("<sub>", "</sub>"),
        };
        tags.push((from, before));
        tags.push((to, after));
    }
    tags.sort_unstable_by_key(|&(at, _)| at);
    signs.extend_from_slice(&tags);
    signs.sort_unstable_by_key(|&(at, _)| at);

    let mut tags = tags.into_iter().peekable();
    let mut events = Vec::with_capacity(parsed.len());
    for (index, (event, range)) in parsed.into_iter().enumerate() {
        if let Some(tag) = subscripts.get(&index) {
            events.push(Event::InlineHtml((*tag).into()));
            continue;
        }
        let split = matches!(event, Event::Text(_))
            && tags.peek().is_some_and(|(at, _)| range.contains(at));
        if !split {
            events.push(event);
            continue;
        }
        let mut start = range.start;
        while let Some((at, tag)) = tags.next_if(|(at, _)| range.contains(at)) {
            if at > start {
                events.push(Event::Text(markdown[start..at].into()));
            }
            events.push(Event::InlineHtml(tag.into()));
            start = at + 1;
        }
        if range.end > start {
            events.push(Event::Text(markdown[start..range.end].into()));
        }
    }
    (events, signs)
}

/// The language of a fenced code block, given what follows its opening fence.
/// `{typ}`, as R Markdown writes it, is `typ`.
pub(crate) fn language(info: &str) -> String {
    let info = info.trim();
    let info = info.strip_prefix('{').unwrap_or(info);
    info.split([' ', ',', '{', '}'])
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Typst blocks in this language are run; to only show code, write `typst`.
pub(crate) const RUN_LANGUAGE: &str = "typ";

/// The markup in inline code such as `` `typ #today` ``. Anything without the
/// `#` is ordinary code.
pub(crate) fn inline_run(code: &str) -> Option<&str> {
    let rest = code.strip_prefix(RUN_LANGUAGE)?;
    let markup = rest.strip_prefix(' ')?.trim();
    markup.starts_with('#').then_some(markup)
}

/// Without `math`, which is for previewing and exporting, equations are shown
/// as written and Typst code is not run.
fn convert(markdown: &str, mut math: Option<&mut Math>) -> String {
    let options = options();
    // The NUL character marks footnotes, and has no place in a document.
    let markdown = clean(markdown);
    let mut footnotes = Footnotes::default();
    // Names of the footnote definitions being read.
    let mut defining: Vec<String> = Vec::new();
    let mut metadata = false;
    let mut stack = vec![Frame::default()];
    let mut lists: Vec<List> = Vec::new();
    let mut table = Table::default();
    // Link and image destinations, and code block languages.
    let mut targets: Vec<String> = Vec::new();
    let mut code: Option<String> = None;
    let mut html = String::new();
    // Plain text of the image being read, for its alternative text.
    let mut alt: Option<String> = None;

    for event in events(&markdown, options) {
        // Front matter describes the file; it is not part of the text.
        match &event {
            Event::Start(Tag::MetadataBlock(_)) => metadata = true,
            Event::End(TagEnd::MetadataBlock(_)) => {
                metadata = false;
                continue;
            }
            _ => {}
        }
        if metadata {
            if let (Some(math), Event::Text(text)) = (math.as_mut(), &event) {
                math.read_front_matter(text);
            }
            continue;
        }
        let top = stack.last_mut().expect("the root frame stays");
        match event {
            Event::Start(tag) => {
                match &tag {
                    Tag::List(start) => lists.push(List {
                        next: *start,
                        items: Vec::new(),
                    }),
                    Tag::Table(align) => {
                        table = Table {
                            align: align.clone(),
                            ..Table::default()
                        }
                    }
                    Tag::CodeBlock(kind) => {
                        let lang = match kind {
                            CodeBlockKind::Fenced(info) => language(info),
                            CodeBlockKind::Indented => String::new(),
                        };
                        targets.push(lang);
                        code = Some(String::new());
                    }
                    Tag::FootnoteDefinition(name) => defining.push(name.to_string()),
                    Tag::Link { dest_url, .. } => targets.push(dest_url.to_string()),
                    Tag::Image { dest_url, .. } => {
                        targets.push(dest_url.to_string());
                        alt = Some(String::new());
                    }
                    _ => {}
                }
                stack.push(Frame::default());
            }
            Event::End(end) => {
                let frame = stack.pop().expect("every end has a start");
                let inner = frame.out;
                let top = stack.last_mut().expect("the root frame stays");
                match end {
                    TagEnd::Paragraph => top.block(inner.trim_end()),
                    TagEnd::Heading(level) => {
                        top.block(&format!("{} {inner}", "=".repeat(level as usize)))
                    }
                    TagEnd::FootnoteDefinition => {
                        if let Some(name) = defining.pop() {
                            footnotes
                                .definitions
                                .insert(name, inner.trim().to_string());
                        }
                    }
                    TagEnd::Strong => top.emphasis(&inner, '*', "strong"),
                    TagEnd::Emphasis => top.emphasis(&inner, '_', "emph"),
                    TagEnd::Strikethrough => top.call(&format!("#strike[{inner}]")),
                    TagEnd::BlockQuote(_) => top.block(&format!(
                        "#quote(block: true)[\n  {}\n]",
                        inner.trim().replace('\n', "\n  ")
                    )),
                    TagEnd::CodeBlock => {
                        let lang = targets.pop().unwrap_or_default();
                        let text = code.take().unwrap_or_default();
                        let text = text.strip_suffix('\n').unwrap_or(&text);
                        if math.is_some() && lang == RUN_LANGUAGE {
                            let markers = math.as_mut().and_then(|m| m.next_markers());
                            if let Some((open, _)) = &markers {
                                top.block(open);
                            }
                            // As it is, so that what it defines and sets
                            // holds for the rest of the document.
                            if !text.trim().is_empty() {
                                top.block(text);
                            }
                            if let Some((_, close)) = &markers {
                                top.block(close);
                            }
                        } else {
                            top.block(&write_raw(&lang, text, true));
                        }
                    }
                    TagEnd::HtmlBlock => {
                        let source = std::mem::take(&mut html);
                        let source = source.trim();
                        // Comments alone leave nothing behind.
                        if !top.html_block(source) {
                            top.block(&write_raw("html", source, true));
                        }
                    }
                    TagEnd::Link => {
                        let url = targets.pop().unwrap_or_default();
                        if url.is_empty() || url.starts_with('#') {
                            top.inline(&inner);
                        } else if inner == url || inner == escape(&url, false) {
                            top.call(&format!("#link({})", string_literal(&url)));
                        } else {
                            top.call(&format!("#link({})[{inner}]", string_literal(&url)));
                        }
                    }
                    TagEnd::Image => {
                        let url = targets.pop().unwrap_or_default();
                        let text = alt.take().unwrap_or_default();
                        if is_remote(&url) {
                            // Typst cannot load remote images.
                            let label = if inner.is_empty() {
                                escape(&url, false)
                            } else {
                                inner
                            };
                            top.call(&format!("#link({})[{label}]", string_literal(&url)));
                        } else if text.is_empty() {
                            let file = percent_decode(&url);
                            top.call(&format!("#image({})", string_literal(&file)));
                        } else {
                            top.call(&format!(
                                "#image({}, alt: {})",
                                string_literal(&percent_decode(&url)),
                                string_literal(&text)
                            ));
                        }
                    }
                    TagEnd::Item => {
                        if let Some(list) = lists.last_mut() {
                            list.items.push(inner.trim().to_string());
                        }
                    }
                    TagEnd::List(_) => {
                        let Some(list) = lists.pop() else { continue };
                        let mut number = list.next;
                        let lines: Vec<String> = list
                            .items
                            .iter()
                            .map(|item| {
                                let marker = match number {
                                    None => "- ".to_string(),
                                    // Typst numbers `+` items from one by itself.
                                    Some(_) if list.next == Some(1) => "+ ".to_string(),
                                    Some(n) => format!("{n}. "),
                                };
                                number = number.map(|n| n + 1);
                                let indent = " ".repeat(marker.len());
                                format!("{marker}{}", item.replace('\n', &format!("\n{indent}")))
                            })
                            .collect();
                        let text = lines.join("\n");
                        if lists.is_empty() {
                            top.block(&text);
                        } else {
                            // A nested list goes on its own line inside the item.
                            if !top.out.is_empty() {
                                let trimmed = top.out.trim_end().len();
                                top.out.truncate(trimmed);
                                top.out.push('\n');
                            }
                            top.after = After::Nothing;
                            top.out.push_str(&text);
                        }
                    }
                    TagEnd::TableCell => table.cells.push(format!("[{inner}]")),
                    TagEnd::TableHead => table.header = std::mem::take(&mut table.cells),
                    TagEnd::TableRow => {}
                    TagEnd::Table => {
                        let width = table.align.len().max(1);
                        let mut lines = vec![format!("columns: {width}")];
                        if table.align.iter().any(|a| *a != Alignment::None) {
                            let names: Vec<&str> = table
                                .align
                                .iter()
                                .map(|a| match a {
                                    Alignment::None => "auto",
                                    Alignment::Left => "left",
                                    Alignment::Center => "center",
                                    Alignment::Right => "right",
                                })
                                .collect();
                            lines.push(format!("align: ({},)", names.join(", ")));
                        }
                        lines.push(format!("table.header({})", table.header.join(", ")));
                        lines.extend(table.cells.chunks(width).map(|row| row.join(", ")));
                        top.block(&format!("#table(\n  {},\n)", lines.join(",\n  ")));
                    }
                    _ => top.inline(&inner),
                }
            }
            Event::Text(text) => {
                if let Some(alt) = alt.as_mut() {
                    alt.push_str(&text);
                }
                match code.as_mut() {
                    Some(code) => code.push_str(&text),
                    None => {
                        top.join(&text);
                        // The parser may split `1.` into two pieces, so look
                        // at what the line holds so far.
                        let line = top.out.rsplit('\n').next().unwrap_or_default().trim_start();
                        if text.starts_with('.')
                            && !line.is_empty()
                            && line.chars().all(|c| c.is_ascii_digit())
                        {
                            top.out.push('\\');
                        }
                        let escaped = escape(&text, top.at_line_start());
                        top.out.push_str(&escaped);
                    }
                }
            }
            Event::Code(text) => {
                // In an image's description it is only text.
                let run = (math.is_some() && alt.is_none())
                    .then(|| inline_run(&text))
                    .flatten();
                if let Some(markup) = run {
                    // The brackets keep it apart from the text around it.
                    match math.as_mut().and_then(|m| m.next_markers()) {
                        Some((open, close)) => {
                            top.inline(&open);
                            top.call(&format!("#[{markup}]"));
                            top.inline(&close);
                        }
                        None => top.call(&format!("#[{markup}]")),
                    }
                } else if text.contains('`') || text.is_empty() {
                    top.call(&format!("#raw({})", string_literal(&text)));
                } else {
                    top.inline(&format!("`{text}`"));
                }
            }
            Event::SoftBreak => top.inline("\n"),
            Event::HardBreak => top.inline(" \\\n"),
            Event::Rule => top.block("#line(length: 100%)"),
            Event::Html(source) => html.push_str(&source),
            Event::InlineHtml(source) => {
                // Comments and tags without a counterpart are dropped; the
                // text between tags stays.
                for piece in html_tags::pieces(&source).unwrap_or_default() {
                    if let Piece::Tag(tag) = piece {
                        top.tag(&tag);
                    }
                }
            }
            Event::TaskListMarker(done) => top.inline(if done { "☒ " } else { "☐ " }),
            Event::InlineMath(text) => {
                let typeset = math.as_mut().and_then(|m| m.call(&text, false));
                top.call(&typeset.unwrap_or_else(|| {
                    format!("#raw({})", string_literal(&format!("${text}$")))
                }));
            }
            Event::DisplayMath(text) => {
                let typeset = math.as_mut().and_then(|m| m.call(&text, true));
                top.call(&typeset.unwrap_or_else(|| {
                    format!(
                        "#raw(block: true, lang: \"latex\", {})",
                        string_literal(&format!("$${text}$$"))
                    )
                }));
            }
            Event::FootnoteReference(name) => {
                let marker = footnotes.marker(&name);
                top.call(&marker);
            }
        }
    }
    let text = stack
        .pop()
        .map(|f| f.out.trim_end().to_string())
        .unwrap_or_default();
    footnotes.place(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::engine;

    #[test]
    fn converts_the_common_structures() {
        let markdown = "# Title\n\nSome **bold**, *soft* and ~~gone~~ `code`.\n\n\
                        - one\n- two\n    1. inner\n\n3. three\n4. four\n\n\
                        > quoted\n\n```rust\nfn main() {}\n```\n\n\
                        [site](https://typst.app) ![alt](a.png)\n\n---\n\n\
                        | A | B |\n|:--|--:|\n| 1 | 2 |\n\n- [x] done\n";
        let typst = to_typst(markdown);
        for expected in [
            "= Title",
            "*bold*, _soft_ and #strike[gone] `code`.",
            "- one\n- two\n  + inner",
            "3. three\n4. four",
            "#quote(block: true)[\n  quoted\n]",
            "```rust\nfn main() {}\n```",
            "#link(\"https://typst.app\")[site] #image(\"a.png\", alt: \"alt\")",
            "#line(length: 100%)",
            "align: (left, right,)",
            "table.header([A], [B])",
            "- ☒ done",
        ] {
            assert!(typst.contains(expected), "missing {expected:?} in:\n{typst}");
        }
    }

    #[test]
    fn keeps_special_characters_literal() {
        assert_eq!(to_typst("cost $5 #1 a@b.org"), "cost \\$5 \\#1 a\\@b.org");
        assert_eq!(to_typst("1\\. not a list"), "1\\. not a list");
        assert_eq!(to_typst("\\= not a heading"), "\\= not a heading");
        assert_eq!(to_typst("a // b"), "a \\// b");
    }

    #[test]
    fn avoids_markup_that_typst_would_read_differently() {
        assert_eq!(to_typst("in**tra**word"), "in#strong[tra]word");
        assert_eq!(to_typst("~~a~~(b)"), "#strike[a];(b)");
        assert_eq!(to_typst("~~a~~.then"), "#strike[a];.then");
        assert_eq!(to_typst("~~a~~. Then"), "#strike[a]. Then");
    }

    #[test]
    fn tells_typst_math_from_latex() {
        for latex in [r"\sum_{k=1}^n k", r"a \le b", r"x_{12}", r"e^{-x}", r"a\,b"] {
            assert_eq!(dialects(latex), [Latex], "{latex}");
        }
        for typst in ["sum_(k=1)^n k = (n(n+1))/2", "x^(2n)", "v \"if\" x"] {
            assert_eq!(dialects(typst), [Typst], "{typst}");
        }
        for likely_typst in ["alpha + beta", "mc^2", "(a)/2", "a <= b", "x -> 0"] {
            assert_eq!(dialects(likely_typst), [Typst, Latex], "{likely_typst}");
        }
        for either in ["x", "a_1 + b^2", "f(x) = 2x", "n/2"] {
            assert_eq!(dialects(either), [Latex, Typst], "{either}");
        }
    }

    #[test]
    fn front_matter_can_say_which_math_syntax() {
        let pick = |e: &Equation| e.choices.first().copied();
        for (setting, expected) in [("typst", Typst), ("\"latex\"", Latex)] {
            let source = format!("---\nmath: {setting}\n---\n\n$x$ and $alpha$ and $a_{{1}}$");
            let document = to_document(&source, "", &pick);
            assert_eq!(document.typeset.len(), 3);
            assert!(document.typeset.iter().all(|(_, d)| *d == expected), "{setting}");
        }
        // Only LaTeX needs the package.
        assert!(!to_document("$alpha$", "", &pick).source.contains("mitex:"));
        assert!(to_document(r"$\alpha$", "", &pick).source.contains("mitex:"));
        // Pasting keeps math as written.
        assert_eq!(to_typst("$alpha$"), "#raw(\"$alpha$\")");
    }

    #[test]
    fn handles_what_markdown_files_hold() {
        let markdown = "---\ntitle: skipped\n---\n\n\
                        A[^1] B[^long] again[^1] undefined[^no].\n\n\
                        Cost $x_1 * y_2$ here.\n\n$$\n\\sum_i a_i\n$$\n\n![p](my%20pic.png)\n\n\
                        [^1]: First *note*.\n\n[^long]: Refers on[^2].\n\n[^2]: Nested.\n";
        let typst = to_typst(markdown);
        for expected in [
            "A#footnote[First _note_.]<markdown-note-0> B#footnote[Refers on#footnote[Nested.].] \
             again#footnote(<markdown-note-0>) undefined\\[^no\\].",
            "#raw(\"$x_1 * y_2$\")",
            "#raw(block: true, lang: \"latex\", ",
            "#image(\"my pic.png\", alt: \"p\")",
        ] {
            assert!(typst.contains(expected), "missing {expected:?} in:\n{typst}");
        }
        assert!(!typst.contains("skipped") && !typst.contains('\0'), "{typst}");
        let without_image = typst.replace("#image(\"my pic.png\", alt: \"p\")", "");
        let result = engine().compile(None, without_image.clone(), &[]);
        assert!(result.diagnostics.is_empty(), "{:?}\n{without_image}", result.diagnostics);
    }

    #[test]
    fn converts_sub_sup_mark_and_img() {
        for (markdown, typst) in [
            ("H<sub>2</sub>O", "H#sub[2]O"),
            ("x<SUP>2</SUP>.", "x#super[2]."),
            ("<mark>**all** of *it*</mark>(b)", "#highlight[*all* of _it_];(b)"),
            ("a <mark>b<sub>c</sub></mark> d", "a #highlight[b#sub[c]] d"),
            // What a call or delimiter is followed by must stay apart from it.
            ("~~a~~<sub>(b)</sub>", "#strike[a];#sub[(b)]"),
            ("~~a~~<sub>(b)", "#strike[a];(b)"),
            ("**a**<sup>b</sup>", "#strong[a];#super[b]"),
            ("<sub>x</sub>.y", "#sub[x];.y"),
            // Unmatched and crossed tags leave their text.
            ("a</sub> <sub>b", "a b"),
            ("*<mark>a* b</mark>", "_a_ b"),
            ("a <img src=\"my%20pic.png\"> b", "a #box(image(\"my pic.png\")) b"),
            (
                "<img src='a.png' alt='A \"b\"' width=\"200\" height='40px'>",
                "#box(image(\"a.png\", alt: \"A \\\"b\\\"\", width: 150pt, height: 30pt, fit: \"stretch\"))",
            ),
            (
                "<img src=a.png width=50%>",
                "#box(width: 50%, image(\"a.png\", width: 100%))",
            ),
            (
                "<img src=a.png width=1248 height=400>",
                "#box(image(\"a.png\", width: 468pt, height: 150pt, fit: \"stretch\"))",
            ),
            ("<img src=a.png width=huge height=-1>", "#box(image(\"a.png\"))"),
            (
                "x <img src=\"https://a.example/b.png\" alt=\"logo\">",
                "x #link(\"https://a.example/b.png\")[logo]",
            ),
            ("x <img alt=none>", "x "),
            // On lines of their own, tags make a block of HTML.
            (
                "<p align=\"center\">\n  <img src=\"a.png\" width=\"40\">\n</p>",
                "#box(image(\"a.png\", width: 30pt))",
            ),
            ("<mark>\n= not a heading &amp; #x\n</mark>", "#highlight[\\= not a heading & \\#x ]"),
        ] {
            assert_eq!(to_typst(markdown), typst.trim_end(), "{markdown:?}");
        }
        // Other blocks of HTML still show as written.
        assert!(to_typst("<table>\n<tr><td><img src=a.png></td></tr>\n</table>").starts_with("```html"));

        let everything = "H<sub>2</sub>O, x<sup>2</sup>, <mark>**m**</mark>(x) ~~s~~<sub>[y]</sub>.z\n\n\
                          - <sub>one\n- two</sub>\n\n| <mark>a</mark> | b<sup>#</sup> |\n|---|---|\n\n\
                          <sub>\n]] #panic(1) [[ // \"\n</sub>\n";
        let typst = to_typst(everything);
        let result = engine().compile(None, typst.clone(), &[]);
        assert!(result.diagnostics.is_empty(), "{:?}\n{typst}", result.diagnostics);
    }

    #[test]
    fn colors_the_text_of_spans() {
        let red = "#text(fill: rgb(\"#ff0000\"))";
        for (markdown, typst) in [
            ("a <span style=\"color: red\">b</span> c", format!("a {red}[b] c")),
            ("<span style='color:#F00'>**b**</span>(x)", format!("{red}[*b*];(x)")),
            (
                "<span style=\"color: red\">a <span class=x>b</span> c</span>",
                format!("{red}[a b c]"),
            ),
            (
                "<span>a <span style=\"color: red\">b</span></span> c",
                format!("a {red}[b] c"),
            ),
            // Without a color, or an end, only the text is left.
            ("<span style=\"background-color: red\">a</span>", "a".into()),
            ("<span class=\"x\">~~a~~</span>(b)", "#strike[a];(b)".into()),
            ("<span style=\"color: red\">a", "a".into()),
            ("a</span>", "a".into()),
            // On a line of its own.
            (
                "<span style=\"color: red\">\nb\n</span>",
                format!("{red}[b ]"),
            ),
            (
                "<p>\n<span style=\"color: red\">b</span>\n</p>",
                format!("{red}[b]"),
            ),
        ] {
            assert_eq!(to_typst(markdown), typst, "{markdown:?}");
        }
        let everything = "<span style=\"color: rgb(1,2,3)\">H~2~O $x$ [l](u) `c`</span>.y\n\n\
                          | <span style=\"color: navy\">a</span> | b |\n|-|-|\n\n\
                          # <span style=\"color: teal\">T</span>\n\n\
                          <span style=\"color: red\">]] #panic(1) [[</span>";
        let result = engine().compile(None, to_typst(everything), &[]);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    }

    #[test]
    fn converts_carets_and_tildes() {
        for (markdown, typst) in [
            ("x^2^", "x#super[2]"),
            ("H~2~O", "H#sub[2]O"),
            ("x^2^ + y^2^ = H~2~O~2~", "x#super[2] + y#super[2] = H#sub[2]O#sub[2]"),
            ("the 1^st^, CO~2~.", "the 1#super[st], CO#sub[2]."),
            ("^a^ and ~b~", "#super[a] and #sub[b]"),
            ("x^**2**^ and a~*i*~", "x#super[#strong[2]] and a#sub[#emph[i]]"),
            ("x^a~i~^", "x#super[a#sub[i]]"),
            ("x^2^(a) H~2~.b", "x#super[2];(a) H#sub[2];.b"),
            ("[H~2~O](u)", "#link(\"u\")[H#sub[2]O]"),
            // Strikethrough is as it was.
            ("~~gone~~", "#strike[gone]"),
            ("~two words~", "#strike[two words]"),
            // Spaces, a lone sign, an escape or code leave signs as they are.
            ("a^two words^", "a^two words^"),
            ("2^10 and 2^20", "2^10 and 2^20"),
            ("about ~5 or ~10", "about \\~5 or \\~10"),
            ("x\\^2\\^ H\\~2\\~O", "x^2^ H\\~2\\~O"),
            ("`x^2^ H~2~O`", "`x^2^ H~2~O`"),
            ("a^^b", "a^^b"),
            ("*a^*.b^", "_a^_.b^"),
        ] {
            assert_eq!(to_typst(markdown), typst, "{markdown:?}");
        }
        for kept in [
            "```\nx^2^\n```",
            "see http://a.example/~me/x~y here",
            "<http://a.example/~me~>",
            "![x^2^](a.png)",
            "undefined[^a]b[^c]",
        ] {
            let typst = to_typst(kept);
            assert!(!typst.contains("#super") && !typst.contains("#sub"), "{kept}: {typst}");
        }
        // A pair cannot reach from one table cell into the next.
        let table = to_typst("|a^|b^|\n|-|-|\n|1|2|");
        assert!(!table.contains("#super"), "{table}");
        let everything = "x^2^~i~ *a*^b^ ~~c~d~~~ 2^10 and 2^20 H~2~O^+^[l](u_v)\n\n\
                          | e^x^ | y~0~ |\n|---|---|\n\n# T^m^\n\nn[^1] ^#^ ~]~\n\n[^1]: z^2^\n";
        let typst = to_typst(everything);
        let result = engine().compile(None, typst.clone(), &[]);
        assert!(result.diagnostics.is_empty(), "{:?}\n{typst}", result.diagnostics);
    }

    #[test]
    fn runs_typst_code() {
        let pick = |e: &Equation| e.choices.first().copied();
        let run = |markdown: &str| to_document(markdown, "", &pick).source;

        let source = run("```typ\n#let total = (1, 2, 3).sum()\n```\n\n\
                          ```{typ}\n#set page(footer: context [CV #h(1fr) \
                          #counter(page).display(\"1/1\", both: true)])\n```\n\n\
                          Sum: `typ #total`(all).\n");
        for expected in [
            "\n\n#let total = (1, 2, 3).sum()\n\n#set page(footer: context [CV",
            "Sum: #[#total];(all).",
        ] {
            assert!(source.contains(expected), "missing {expected:?} in:\n{source}");
        }
        assert!(!source.contains('`'), "{source}");
        let mut engine = engine();
        engine.set_markdown_for_test(None, source.clone());
        assert!(!engine.compile_current_fails(""), "{source}");

        // Other code only shows.
        // Were any of these run, the panic would show.
        for shown in [
            "```typst\n#panic()\n```",
            "```{typst}\n#panic()\n```",
            "```rust\n#panic()\n```",
            "    #panic()",
            "`typst compile a.typ`",
            "`typst`",
            "`typst #panic()`",
            "![`typ #panic()`](a.png)",
        ] {
            let source = run(shown);
            engine.set_markdown_for_test(None, source.clone());
            assert!(!engine.compile_current_fails("panicked"), "{source}");
        }
        engine.set_markdown_for_test(None, run("```typ\n#panic()\n```"));
        assert!(engine.compile_current_fails("panicked"));

        // Pasting keeps the code as code.
        assert_eq!(to_typst("```{typ}\n#a\n```"), "```typ\n#a\n```");
        assert_eq!(to_typst("`typ #a`"), "`typ #a`");
    }

    #[test]
    fn typst_code_cannot_read_other_files() {
        let pick = |e: &Equation| e.choices.first().copied();
        let path = std::env::temp_dir().join("typstview-run.md");
        let mut engine = engine();
        for code in [
            "```typ\n#read(\"secret.txt\")\n```",
            "`typ #read(\"secret.txt\")`",
        ] {
            let source = to_document(code, "", &pick).source;
            engine.set_markdown_for_test(Some(&path), source);
            assert!(engine.compile_current_fails("access denied"), "{code}");
        }
    }

    #[test]
    fn hostile_text_still_compiles() {
        let markdown = "= + - / \\\\ # $ * _ ` < > @ [ ] ~ /* // \" ' { } ( ) ^ & % ;\n\n\
                        /term: x\n\n- - nested dash\n\n+ plus\n\n12. twelve\n\n\
                        <div>block html</div>\n\n<!-- hidden -->\n\ninline <b>tag</b><br>next\n\n\
                        `` a ` b `` and $x^2$ and [^1] and http://example.com/*x*\n\n\
                        **a **b** c** __d__e *f*g ***h***\n\n[x [y] z](u_(v)) # trailing\n\n\
                        | *a* | `|` |\n|---|---|\n| #x | ] |\n\n~~~\n```\n~~~\n";
        let typst = to_typst(markdown);
        let result = engine().compile(None, typst.clone(), &[]);
        assert!(result.pages.is_some(), "{:?}\n{typst}", result.diagnostics);
    }
}
